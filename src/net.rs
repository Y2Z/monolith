use std::collections::{HashMap, HashSet};
#[cfg(feature = "http")]
use std::error::Error;
#[cfg(feature = "http")]
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
#[cfg(feature = "threads")]
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
#[cfg(feature = "threads")]
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use chrono::Utc;
use cssparser::{ParseError, Parser, Token};
use encoding_rs::Encoding;
use markup5ever_rcdom::{Handle, NodeData};
#[cfg(feature = "threads")]
use rayon::{Scope, ThreadPoolBuilder};
#[cfg(feature = "http")]
use reqwest::Version;
#[cfg(feature = "http")]
use reqwest::blocking::{Client, Response};
#[cfg(feature = "http")]
use reqwest::header::{
    CONTENT_ENCODING, CONTENT_TYPE, COOKIE, HeaderMap, HeaderName, HeaderValue, LOCATION, REFERER,
};

use crate::cache::Exchange;
use crate::cookies::Cookie;
use crate::core::{
    MonolithError, MonolithOptions, declared_encoding, parse_media_type, print_error_message,
    print_info_message,
};
use crate::cors::{CorsRequest, PageOrigin, RequestMode};
#[cfg(feature = "threads")]
use crate::css::decode_css;
use crate::css::{
    NAMESPACE_RULE, is_image_set_function, is_image_url_prop, preferred_font_face_urls,
    preferred_image_set_url, read_nested_block,
};
#[cfg(feature = "threads")]
use crate::html::document_policies;
use crate::html::{
    LinkType, get_base_url, get_charset, get_node_attr, get_node_name, html_to_dom,
    is_preloaded_stylesheet, parse_link_type, preferred_media_urls, preferred_picture_urls,
    preferred_srcset_url, script_source_attr, source_request_mode, strip_elements,
};
use crate::mhtml::percent_decode;
#[cfg(feature = "threads")]
use crate::session::MAX_EXPANSION_DEPTH;
use crate::session::{EventObserver, MonolithEvent};
use crate::url::{
    Url, clean_url, domain_is_within_domain, get_referer_url, is_windows_drive_path, resolve_url,
};

/// Request passed to a custom [`Fetcher`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct FetchRequest {
    pub url: Url,
    pub headers: Vec<(String, String)>,
    pub basic_auth: Option<(String, Option<String>)>,
    /// Per-request timeout from [`MonolithOptions::timeout`], or `None` when unlimited (`0`)
    pub timeout: Option<Duration>,
    /// Whether TLS certificate verification should be skipped ([`MonolithOptions::insecure`])
    pub insecure: bool,
    /// Maximum number of response body bytes allowed for this request, taking both
    /// [`MonolithOptions::max_asset_size`] and any remaining [`MonolithOptions::max_total_size`]
    /// budget into account
    pub max_bytes: Option<u64>,
    /// Cooperative cancellation flag installed via [`crate::session::Session::set_cancel`]
    pub cancel: Option<Arc<AtomicBool>>,
}

impl FetchRequest {
    /// Creates a minimal request with default (unlimited) per-request settings.
    pub fn new(url: Url) -> Self {
        FetchRequest {
            url,
            headers: vec![],
            basic_auth: None,
            timeout: None,
            insecure: false,
            max_bytes: None,
            cancel: None,
        }
    }

    /// Whether cooperative cancellation has been requested for this fetch.
    pub fn is_cancelled(&self) -> bool {
        self.cancel
            .as_deref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    }
}

/// Response returned by a custom [`Fetcher`].
#[derive(Clone, Debug)]
pub struct FetchResponse {
    /// Final URL of the response (usually `request.url` unless the fetcher followed redirects)
    pub url: Url,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Pluggable HTTP(S) transport for environments that supply their own networking
/// (such as mobile `URLSession` / `OkHttp` or a Safari Web Extension).
///
/// Mobile callers (especially Android, where `reqwest`'s `rustls-platform-verifier`
/// requires JNI initialization) should typically build with `default-features = false`
/// and implement this trait on top of the platform's native HTTP stack.
pub trait Fetcher: Send + Sync {
    fn fetch(&self, request: &FetchRequest) -> Result<FetchResponse, MonolithError>;
}

/// What Session should put into its cache.
pub struct CacheEntry {
    pub key: String,
    pub data: Vec<u8>,
    pub media_type: String,
    pub charset: String,
    /// Where requesting the key ended up, when it's not the key itself
    pub final_url: Option<String>,
    /// What it took to get it, for archives that keep that
    pub exchanges: Vec<Exchange>,
    /// What its Content-Security-Policy headers say
    pub policy: Option<String>,
}

/// How far along prefetching is; meant to be shared with whoever displays the progress.
/// The total may keep growing, since stylesheets and frames can reveal more assets.
#[derive(Default)]
pub struct PrefetchProgress {
    done: AtomicUsize,
    total: AtomicUsize,
}

impl PrefetchProgress {
    /// Number of assets processed so far, and how many have been found overall.
    pub fn counts(&self) -> (usize, usize) {
        (
            self.done.load(Ordering::SeqCst),
            self.total.load(Ordering::SeqCst),
        )
    }
}

/// Kind of subresource discovered in an HTML document or CSS stylesheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AssetKind {
    /// Stylesheet that may reference further `url(...)` / `@import` assets
    Css,
    /// Nested HTML document (`<iframe>` / `<frame>`) that may reference further assets
    Html,
    /// External SVG document (`<use href="...">`)
    Svg,
    /// Leaf asset (image, font, script, media, manifest, etc.)
    Other,
}

/// A subresource URL discovered by [`discover_html_assets`] or [`discover_css_assets`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredAsset {
    pub url: Url,
    pub kind: AssetKind,
}

struct Job {
    url: Url,
    #[cfg(feature = "threads")]
    parent_url: Url,
    kind: AssetKind,
    /// How deeply the asset is nested, the document's own assets are at depth 1
    #[cfg(feature = "threads")]
    depth: usize,
}

#[cfg(feature = "threads")]
struct Fetched {
    request_key: String,
    data: Vec<u8>,
    final_url: Url,
    media_type: String,
    charset: String,
    exchanges: Vec<Exchange>,
    policy: Option<String>,
}

/// Shared byte counter and limit-exceeded latch for enforcing `max_total_size` across threads.
#[derive(Default)]
pub(crate) struct SizeTracker {
    total_bytes: AtomicU64,
    limit_exceeded: OnceLock<String>,
}

impl SizeTracker {
    pub(crate) fn add_bytes(
        &self,
        bytes: u64,
        limit: Option<u64>,
        url: &str,
    ) -> Result<(), MonolithError> {
        let Some(limit) = limit else {
            self.total_bytes.fetch_add(bytes, Ordering::Relaxed);
            return Ok(());
        };
        if let Some(exceeded_url) = self.limit_exceeded.get() {
            return Err(MonolithError::SizeLimitExceeded {
                url: exceeded_url.clone(),
                limit,
            });
        }
        let prev = self.total_bytes.fetch_add(bytes, Ordering::Relaxed);
        if prev.saturating_add(bytes) > limit {
            let _ = self.limit_exceeded.set(url.to_string());
            return Err(MonolithError::SizeLimitExceeded {
                url: url.to_string(),
                limit,
            });
        }
        Ok(())
    }

    pub(crate) fn exceeded_url(&self) -> Option<&str> {
        self.limit_exceeded.get().map(String::as_str)
    }

    pub(crate) fn remaining(&self, limit: Option<u64>) -> Option<u64> {
        let limit = limit?;
        let used = self.total_bytes.load(Ordering::Relaxed);
        Some(limit.saturating_sub(used))
    }

    pub(crate) fn mark_exceeded(&self, url: &str) {
        let _ = self.limit_exceeded.set(url.to_string());
    }
}

fn emit(observer: Option<&EventObserver>, event: MonolithEvent) {
    if let Some(observer) = observer {
        observer(event);
    }
}

fn is_cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

/// Shared, read-only state handed to every worker.
#[cfg(feature = "threads")]
struct Ctx<'a> {
    #[cfg(feature = "http")]
    client: &'a Client,
    fetcher: Option<&'a dyn Fetcher>,
    cookies: Option<&'a [Cookie]>,
    credentials: RwLock<Credentials>,
    learned_credentials: Mutex<Credentials>,
    options: &'a MonolithOptions,
    target_origin: Option<&'a PageOrigin>,
    progress: Option<&'a PrefetchProgress>,
    done: AtomicUsize,
    total: AtomicUsize,
    cancel: Option<&'a Arc<AtomicBool>>,
    size_tracker: Option<&'a SizeTracker>,
    observer: Option<&'a EventObserver>,
    /// Whether what's requested depends on origins of documents (see cors.rs)
    checks_origins: bool,
    seen: Mutex<HashSet<String>>,
    results_tx: mpsc::Sender<Fetched>,
}

#[cfg(feature = "threads")]
impl Ctx<'_> {
    fn should_stop(&self) -> bool {
        is_cancelled(self.cancel.map(AsRef::as_ref))
            || self
                .size_tracker
                .is_some_and(|tracker| tracker.exceeded_url().is_some())
    }

    fn count_job_found(&self) {
        let total = self.total.fetch_add(1, Ordering::SeqCst) + 1;
        let done = self.done.load(Ordering::SeqCst);
        if let Some(progress) = self.progress {
            progress.total.fetch_add(1, Ordering::SeqCst);
        }
        emit(self.observer, MonolithEvent::Progress { done, total });
    }

    fn count_job_done(&self) {
        let done = self.done.fetch_add(1, Ordering::SeqCst) + 1;
        let total = self.total.load(Ordering::SeqCst);
        if let Some(progress) = self.progress {
            progress.done.fetch_add(1, Ordering::SeqCst);
        }
        emit(self.observer, MonolithEvent::Progress { done, total });
    }
}

/// Credentials for HTTP authentication, by origin: once given for a site, they go along with
/// everything that gets retrieved from it, the way browsers do it. URLs never keep them,
/// they'd end up in saved documents otherwise.
#[derive(Clone, Debug, Default)]
pub struct Credentials {
    by_origin: HashMap<String, (String, Option<String>)>,
}

impl Credentials {
    fn origin_of(url: &Url) -> Option<String> {
        matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
    }

    /// Takes credentials out of given URL, keeping them for its origin.
    pub fn take_from(&mut self, url: &Url) -> Url {
        if url.username().is_empty() && url.password().is_none() {
            return url.clone();
        }
        if let Some(origin) = Credentials::origin_of(url) {
            self.by_origin.insert(
                origin,
                (
                    percent_decode(url.username()),
                    url.password().map(percent_decode),
                ),
            );
        }

        without_credentials(url)
    }

    /// Whether any credentials have been kept.
    pub fn is_empty(&self) -> bool {
        self.by_origin.is_empty()
    }

    /// Adds credentials from another store, keeping newer ones for the same origin.
    pub fn extend_from(&mut self, other: &Credentials) {
        for (origin, credentials) in &other.by_origin {
            self.by_origin.insert(origin.clone(), credentials.clone());
        }
    }

    /// User name and password to authenticate with, for given URL.
    pub fn of(&self, url: &Url) -> Option<&(String, Option<String>)> {
        self.by_origin.get(&Credentials::origin_of(url)?)
    }

    /// What given URL gets cached under: what's retrieved as someone isn't what's retrieved
    /// as someone else (or as nobody), user names keep them apart; passwords stay out of it.
    pub fn cache_key(&self, url: &Url) -> String {
        // Credentials the URL comes with are for its origin as well
        let identity = (!url.username().is_empty() || url.password().is_some())
            .then(|| {
                (
                    percent_decode(url.username()),
                    url.password().map(percent_decode),
                )
            })
            .or_else(|| self.of(url).cloned());

        let mut url = clean_url(without_credentials(url));
        match identity {
            // Password alone is still someone, URLs can't show that
            Some((user, _)) if user.is_empty() => format!("(password) {}", url),
            Some((user, _)) => {
                let _ = url.set_username(&user);
                url.to_string()
            }
            None => url.to_string(),
        }
    }
}

/// URL without user name and password.
pub fn without_credentials(url: &Url) -> Url {
    let mut url = url.clone();
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url
}

pub fn is_domain_allowed(url: &Url, options: &MonolithOptions) -> bool {
    match (&options.domains, url.host_str()) {
        (Some(domains), Some(host)) => {
            let matches = domains
                .iter()
                .any(|d| domain_is_within_domain(host, d.trim()));
            matches == options.whitelist_domains
        }
        _ => true,
    }
}

const MAX_REDIRECTS: usize = 10;

/// Validates an HTTP header name (RFC 7230 token characters).
pub(crate) fn is_valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

/// Validates an HTTP header value (visible ASCII + space/HTAB, no CR/LF/control chars).
pub(crate) fn is_valid_header_value(value: &str) -> bool {
    value
        .bytes()
        .all(|b| b == b'\t' || (0x20..=0x7e).contains(&b))
}

/// Parses a `Name: Value` HTTP header string (as passed to `-H` / `--header`).
pub fn parse_header(header: &str) -> Result<(String, String), String> {
    let Some((name, value)) = header.split_once(':') else {
        return Err(format!(
            "invalid header \"{}\", expected \"Name: Value\"",
            header
        ));
    };
    let name = name.trim();
    let value = value.trim();
    if !is_valid_header_name(name) {
        return Err(format!("invalid header name \"{}\"", name));
    }
    if !is_valid_header_value(value) {
        return Err(format!("invalid header value for \"{}\"", name));
    }

    Ok((name.to_string(), value.to_string()))
}

/// Headers that must only be sent to the target's own origin (never to third-party subresources
/// or cross-origin redirects).
pub(crate) fn is_origin_scoped_header(name: &str) -> bool {
    name.eq_ignore_ascii_case("authorization")
        || name.eq_ignore_ascii_case("cookie")
        || name.eq_ignore_ascii_case("host")
}

/// Cache key suffix distinguishing requests that carry origin-scoped custom headers
/// (`Authorization`, `Cookie`, `Host`) from anonymous requests to the same URL.
pub(crate) fn scoped_headers_cache_key_suffix(
    options: &MonolithOptions,
    target_origin: Option<&PageOrigin>,
    url: &Url,
    sends_credentials: bool,
) -> &'static str {
    if sends_credentials
        && options
            .headers
            .iter()
            .any(|(name, _)| is_origin_scoped_header(name))
        && target_origin.is_some_and(|origin| origin.is_same_origin(url))
    {
        " [scoped-headers]"
    } else {
        ""
    }
}

/// Combines two `Cookie` header values, preserving all entries from `base` except those whose
/// cookie name is overridden by `override_header`.
pub(crate) fn merge_cookie_headers(base: &str, override_header: &str) -> String {
    let parse_entries = |header: &str| -> Vec<(String, String)> {
        header
            .split(';')
            .filter_map(|part| {
                let trimmed = part.trim();
                if trimmed.is_empty() {
                    return None;
                }
                let name = trimmed
                    .split_once('=')
                    .map_or(trimmed, |(name, _)| name)
                    .trim();
                (!name.is_empty()).then(|| (name.to_string(), trimmed.to_string()))
            })
            .collect()
    };

    let mut overrides: Vec<(String, String)> = Vec::new();
    for (name, entry) in parse_entries(override_header) {
        if let Some(existing) = overrides
            .iter_mut()
            .find(|(existing_name, _)| existing_name == &name)
        {
            existing.1 = entry;
        } else {
            overrides.push((name, entry));
        }
    }

    let mut result: Vec<String> = Vec::new();
    let mut placed: HashSet<String> = HashSet::new();
    for (name, entry) in parse_entries(base) {
        if let Some((_, override_entry)) = overrides.iter().find(|(n, _)| n == &name) {
            if placed.insert(name) {
                result.push(override_entry.clone());
            }
        } else {
            result.push(entry);
        }
    }
    for (name, entry) in overrides {
        if !placed.contains(&name) {
            result.push(entry);
        }
    }

    result.join("; ")
}

fn request_header_pairs(
    cookies: Option<&[Cookie]>,
    parent_url: &Url,
    url: &Url,
) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    if let Some(cookies) = cookies {
        let cookie_values: Vec<String> = cookies
            .iter()
            .filter(|cookie| !cookie.is_expired() && cookie.matches_url(url.as_str()))
            .map(|cookie| format!("{}={}", cookie.name, cookie.value))
            .collect();
        if !cookie_values.is_empty() {
            let joined = cookie_values.join("; ");
            if is_valid_header_value(&joined) {
                headers.push(("cookie".to_string(), joined));
            }
        }
    }
    // Add referer header for page resource requests, but never send where secure pages are over
    // connections that aren't
    let is_downgrade = parent_url.scheme() == "https" && url.scheme() != "https";
    if ["https", "http"].contains(&parent_url.scheme()) && parent_url != url && !is_downgrade {
        let referer = get_referer_url(parent_url.clone()).to_string();
        if is_valid_header_value(&referer) {
            headers.push(("referer".to_string(), referer));
        }
    }

    headers
}

#[cfg(feature = "http")]
#[doc(hidden)]
pub fn request_headers(cookies: Option<&[Cookie]>, parent_url: &Url, url: &Url) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in request_header_pairs(cookies, parent_url, url) {
        if let Ok(value) = HeaderValue::from_str(&value) {
            if name == "cookie" {
                headers.insert(COOKIE, value);
            } else if name == "referer" {
                headers.insert(REFERER, value);
            }
        }
    }
    headers
}

#[cfg(feature = "http")]
fn header_pairs(headers: &HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(name, value)| {
            (
                name.to_string(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect()
}

#[cfg(feature = "http")]
fn header_map_from_pairs(pairs: &[(String, String)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        if let (Ok(header_name), Ok(header_value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            map.append(header_name, header_value);
        }
    }
    map
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(header, _)| header.trim().eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim())
}

fn status_reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "",
    }
}

fn build_fetch_request_headers(
    options: &MonolithOptions,
    sent_headers: &[(String, String)],
    allow_origin_scoped: bool,
) -> Vec<(String, String)> {
    let mut merged: Vec<(String, String)> = Vec::new();
    let set_header = |headers: &mut Vec<(String, String)>, name: String, value: String| {
        if let Some(existing) = headers
            .iter_mut()
            .find(|(existing_name, _)| existing_name.eq_ignore_ascii_case(&name))
        {
            existing.1 = value;
        } else {
            headers.push((name, value));
        }
    };

    if let Some(user_agent) = &options.user_agent {
        set_header(&mut merged, "user-agent".to_string(), user_agent.clone());
    }
    for (name, value) in sent_headers {
        if !name.eq_ignore_ascii_case("origin") {
            set_header(&mut merged, name.to_ascii_lowercase(), value.clone());
        }
    }
    for (name, value) in &options.headers {
        if is_origin_scoped_header(name) && !allow_origin_scoped {
            continue;
        }
        if name.eq_ignore_ascii_case("cookie") {
            if let Some(existing) = merged
                .iter_mut()
                .find(|(existing_name, _)| existing_name.eq_ignore_ascii_case("cookie"))
            {
                existing.1 = merge_cookie_headers(&existing.1, value);
            } else {
                let normalized = merge_cookie_headers("", value);
                if !normalized.is_empty() {
                    merged.push(("cookie".to_string(), normalized));
                }
            }
        } else {
            set_header(&mut merged, name.to_ascii_lowercase(), value.clone());
        }
    }
    for (name, value) in sent_headers {
        if name.eq_ignore_ascii_case("origin") {
            set_header(&mut merged, name.to_ascii_lowercase(), value.clone());
        }
    }
    merged
}

enum RawResponse {
    #[cfg(feature = "http")]
    Reqwest(Response),
    Custom {
        url: Url,
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
}

impl RawResponse {
    fn status(&self) -> u16 {
        match self {
            #[cfg(feature = "http")]
            RawResponse::Reqwest(response) => response.status().as_u16(),
            RawResponse::Custom { status, .. } => *status,
        }
    }

    fn status_text(&self) -> String {
        match self {
            #[cfg(feature = "http")]
            RawResponse::Reqwest(response) => response
                .status()
                .canonical_reason()
                .unwrap_or_default()
                .to_string(),
            RawResponse::Custom { status, .. } => status_reason(*status).to_string(),
        }
    }

    fn url(&self) -> &Url {
        match self {
            #[cfg(feature = "http")]
            RawResponse::Reqwest(response) => response.url(),
            RawResponse::Custom { url, .. } => url,
        }
    }

    fn location(&self) -> Option<&str> {
        match self {
            #[cfg(feature = "http")]
            RawResponse::Reqwest(response) => response.headers().get(LOCATION)?.to_str().ok(),
            RawResponse::Custom { headers, .. } => header_value(headers, "location"),
        }
    }

    fn content_type(&self) -> &str {
        match self {
            #[cfg(feature = "http")]
            RawResponse::Reqwest(response) => response
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|header| header.to_str().ok())
                .unwrap_or(""),
            RawResponse::Custom { headers, .. } => {
                header_value(headers, "content-type").unwrap_or("")
            }
        }
    }

    fn content_security_policy(&self) -> Option<String> {
        match self {
            #[cfg(feature = "http")]
            RawResponse::Reqwest(response) => content_security_policy(response.headers()),
            RawResponse::Custom { headers, .. } => recorded_content_security_policy(headers),
        }
    }

    fn cors_allows(&self, cors: &CorsRequest, url: &Url) -> bool {
        match self {
            #[cfg(feature = "http")]
            RawResponse::Reqwest(response) => cors.allows(url, response.headers()),
            RawResponse::Custom { headers, .. } => cors.allows_recorded(url, headers),
        }
    }

    fn response_header_pairs(&self) -> Vec<(String, String)> {
        match self {
            #[cfg(feature = "http")]
            RawResponse::Reqwest(response) => header_pairs(response.headers()),
            RawResponse::Custom { headers, .. } => headers.clone(),
        }
    }

    fn http_version(&self) -> &'static str {
        match self {
            #[cfg(feature = "http")]
            RawResponse::Reqwest(response) => match response.version() {
                Version::HTTP_09 => "HTTP/0.9",
                Version::HTTP_10 => "HTTP/1.0",
                Version::HTTP_2 => "HTTP/2",
                Version::HTTP_3 => "HTTP/3",
                _ => "HTTP/1.1",
            },
            RawResponse::Custom { .. } => "HTTP/1.1",
        }
    }

    fn read_body(
        self,
        cache_key: &str,
        options: &MonolithOptions,
        cancel: Option<&AtomicBool>,
        size_tracker: Option<&SizeTracker>,
    ) -> Result<Vec<u8>, MonolithError> {
        match self {
            #[cfg(feature = "http")]
            RawResponse::Reqwest(response) => {
                read_response_body(response, cache_key, options, cancel, size_tracker)
            }
            RawResponse::Custom { body, .. } => {
                if is_cancelled(cancel) {
                    return Err(MonolithError::Cancelled);
                }
                if let Some(limit) = options.max_asset_size
                    && body.len() as u64 > limit
                {
                    return Err(MonolithError::SizeLimitExceeded {
                        url: cache_key.to_string(),
                        limit,
                    });
                }
                if let Some(tracker) = size_tracker {
                    tracker.add_bytes(body.len() as u64, options.max_total_size, cache_key)?;
                }
                Ok(body)
            }
        }
    }
}

/// What was sent and received, the way archives keep it.
fn create_exchange(
    url: &Url,
    merged_headers: &[(String, String)],
    response: &RawResponse,
) -> Exchange {
    let mut request_headers: Vec<(String, String)> = vec![];
    if !merged_headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("host"))
    {
        request_headers.push((
            "Host".to_string(),
            url[::url::Position::BeforeHost..::url::Position::AfterPort].to_string(),
        ));
    }
    request_headers.extend(merged_headers.iter().cloned());
    if !merged_headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("accept"))
    {
        request_headers.push(("Accept".to_string(), "*/*".to_string()));
    }

    Exchange {
        date: Utc::now(),
        http_version: response.http_version().to_string(),
        method: "GET".to_string(),
        request_headers,
        response_headers: response.response_header_pairs(),
        status: Some(response.status()),
        status_text: response.status_text(),
        url: url.to_string(),
        ..Default::default()
    }
}

/// Performs the HTTP(S) request for an asset.
/// It doesn't touch the cache or the Session, so prefetch workers can call it concurrently.
///
/// Whatever gets exchanged ends up in exchanges, if given; redirects get followed here (so the
/// client shouldn't follow them on its own), for each hop to get its own credentials, cookies,
/// CORS headers, and record.
#[cfg(feature = "http")]
pub fn fetch_remote_asset(
    client: &Client,
    cookies: Option<&[Cookie]>,
    credentials: &Credentials,
    options: &MonolithOptions,
    parent_url: &Url,
    url: &Url,
    exchanges: Option<&mut Vec<Exchange>>,
) -> Result<(Asset, Option<String>), MonolithError> {
    let requester = Requester::new(client, cookies, credentials);

    match fetch(&requester, options, parent_url, url, exchanges, None)? {
        Outcome::Asset(data, url, media_type, charset, policy) => {
            Ok(((data, url, media_type, charset), policy))
        }
        // Only CORS requests can get blocked
        Outcome::Blocked => Err(MonolithError::Blocked(format!(
            "{} (blocked by CORS)",
            clean_url(without_credentials(url))
        ))),
    }
}

/// Same as fetch_remote_asset(), for requests made in CORS mode: None for what doesn't allow
/// the page to use it (see cors.rs), what browsers would drop.
pub fn fetch_cors_asset(
    requester: &Requester,
    options: &MonolithOptions,
    parent_url: &Url,
    url: &Url,
    exchanges: Option<&mut Vec<Exchange>>,
) -> Result<Option<(Asset, Option<String>)>, MonolithError> {
    match fetch(requester, options, parent_url, url, exchanges, None)? {
        Outcome::Asset(data, url, media_type, charset, policy) => {
            Ok(Some(((data, url, media_type, charset), policy)))
        }
        Outcome::Blocked => Ok(None),
    }
}

/// Same as fetch_cors_asset(), also recording any credentials learned from the URL or redirects.
pub(crate) fn fetch_cors_asset_with_credentials(
    requester: &Requester,
    options: &MonolithOptions,
    parent_url: &Url,
    url: &Url,
    exchanges: Option<&mut Vec<Exchange>>,
    learned_credentials: &mut Credentials,
) -> Result<Option<(Asset, Option<String>)>, MonolithError> {
    match fetch(
        requester,
        options,
        parent_url,
        url,
        exchanges,
        Some(learned_credentials),
    )? {
        Outcome::Asset(data, url, media_type, charset, policy) => {
            Ok(Some(((data, url, media_type, charset), policy)))
        }
        Outcome::Blocked => Ok(None),
    }
}

/// What's been retrieved: its data, where it has ended up being, its media type, and charset.
pub type Asset = (Vec<u8>, Url, String, String);

/// What Content-Security-Policy headers of a response say (see csp.rs), all of them together.
#[cfg(feature = "http")]
pub fn content_security_policy(headers: &HeaderMap) -> Option<String> {
    let values: Vec<&str> = headers
        .get_all("content-security-policy")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect();
    (!values.is_empty()).then(|| values.join(", "))
}

/// Same as content_security_policy(), for headers that have been recorded.
pub fn recorded_content_security_policy(headers: &[(String, String)]) -> Option<String> {
    let values: Vec<&str> = headers
        .iter()
        .filter(|(name, _)| name.trim().eq_ignore_ascii_case("content-security-policy"))
        .map(|(_, value)| value.trim())
        .collect();
    (!values.is_empty()).then(|| values.join(", "))
}

/// What a request has ended up with.
enum Outcome {
    /// Along with what Content-Security-Policy headers say
    Asset(Vec<u8>, Url, String, String, Option<String>),
    /// Not allowed to be used by the page
    Blocked,
}

fn take_credentials(
    credentials: &mut Credentials,
    learned: Option<&mut Credentials>,
    url: &Url,
) -> Url {
    if let Some(learned) = learned {
        learned.take_from(url);
    }
    credentials.take_from(url)
}

/// Error along with everything that has caused it, e.g. why a connection couldn't be made
/// (on its own, an error from reqwest only says that sending the request has failed).
#[cfg(feature = "http")]
fn describe_error(error: &dyn Error) -> String {
    let mut description = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let cause_description = cause.to_string();
        if !description.ends_with(&cause_description) {
            description.push_str(": ");
            description.push_str(&cause_description);
        }
        source = cause.source();
    }

    description
}

#[cfg(feature = "http")]
fn read_response_body(
    mut response: Response,
    cache_key: &str,
    options: &MonolithOptions,
    cancel: Option<&AtomicBool>,
    size_tracker: Option<&SizeTracker>,
) -> Result<Vec<u8>, MonolithError> {
    if is_cancelled(cancel) {
        return Err(MonolithError::Cancelled);
    }

    if response.headers().get(CONTENT_ENCODING).is_none()
        && let (Some(limit), Some(content_length)) =
            (options.max_asset_size, response.content_length())
        && content_length > limit
    {
        return Err(MonolithError::SizeLimitExceeded {
            url: cache_key.to_string(),
            limit,
        });
    }

    let mut data = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        if is_cancelled(cancel) {
            return Err(MonolithError::Cancelled);
        }
        let read = match response.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(MonolithError::Network(format!(
                    "{} ({})",
                    cache_key,
                    describe_error(&error)
                )));
            }
        };
        if let Some(limit) = options.max_asset_size
            && (data.len() + read) as u64 > limit
        {
            return Err(MonolithError::SizeLimitExceeded {
                url: cache_key.to_string(),
                limit,
            });
        }
        if let Some(tracker) = size_tracker {
            tracker.add_bytes(read as u64, options.max_total_size, cache_key)?;
        }
        data.extend_from_slice(&buf[..read]);
    }

    Ok(data)
}

fn fetch(
    requester: &Requester,
    options: &MonolithOptions,
    parent_url: &Url,
    url: &Url,
    mut exchanges: Option<&mut Vec<Exchange>>,
    mut learned_credentials: Option<&mut Credentials>,
) -> Result<Outcome, MonolithError> {
    let Requester {
        #[cfg(feature = "http")]
        client,
        fetcher,
        cookies,
        credentials,
        cors,
        target_origin,
        cancel,
        size_tracker,
        observer,
    } = *requester;
    let cancel_flag: Option<&AtomicBool> = cancel.map(AsRef::as_ref);

    if is_cancelled(cancel_flag) {
        return Err(MonolithError::Cancelled);
    }
    if let (Some(tracker), Some(limit)) = (size_tracker, options.max_total_size)
        && let Some(exceeded_url) = tracker.exceeded_url()
    {
        return Err(MonolithError::SizeLimitExceeded {
            url: exceeded_url.to_string(),
            limit,
        });
    }

    // Credentials that come with the URL itself are for that URL's origin
    let mut credentials = credentials.clone();
    let url: &Url = &take_credentials(&mut credentials, learned_credentials.as_deref_mut(), url);
    let parent_url: &Url = &without_credentials(parent_url);
    let cache_key: String = clean_url(url.clone()).as_str().to_string();

    if !is_domain_allowed(url, options) {
        if !options.silent {
            print_error_message(&format!("{} (domain not allowed)", cache_key));
        }
        emit(
            observer,
            MonolithEvent::Failed {
                url: cache_key.clone(),
                reason: "domain not allowed".to_string(),
            },
        );

        return Err(MonolithError::Blocked(format!(
            "{} (domain not allowed)",
            cache_key
        )));
    }

    emit(
        observer,
        MonolithEvent::Fetching {
            url: cache_key.clone(),
        },
    );

    let target_origin = target_origin
        .cloned()
        .or_else(|| PageOrigin::of(parent_url));
    let mut current_url: Url = url.clone();
    let mut redirects: usize = 0;
    let (response, merged_headers) = loop {
        if is_cancelled(cancel_flag) {
            return Err(MonolithError::Cancelled);
        }

        // CORS requests carry credentials only where they're meant to, and say where they're from
        let sends_credentials = cors.is_none_or(|cors| cors.sends_credentials_to(&current_url));
        let allow_origin_scoped = sends_credentials
            && target_origin
                .as_ref()
                .is_some_and(|origin| origin.is_same_origin(&current_url));
        let mut sent_headers = request_header_pairs(
            cookies.filter(|_| sends_credentials),
            parent_url,
            &current_url,
        );
        if let Some(origin) = cors.and_then(|cors| cors.origin_header_for(&current_url))
            && is_valid_header_value(origin)
        {
            sent_headers.push(("origin".to_string(), origin.to_string()));
        }
        let merged_headers =
            build_fetch_request_headers(options, &sent_headers, allow_origin_scoped);
        let basic_auth = credentials
            .of(&current_url)
            .filter(|_| sends_credentials)
            .cloned();
        let response = if let Some(fetcher) = fetcher {
            let remaining_total = match size_tracker {
                Some(tracker) => tracker.remaining(options.max_total_size),
                None => options.max_total_size,
            };
            let max_bytes = match (options.max_asset_size, remaining_total) {
                (Some(asset), Some(total)) => Some(asset.min(total)),
                (Some(asset), None) => Some(asset),
                (None, Some(total)) => Some(total),
                (None, None) => None,
            };
            let fetch_request = FetchRequest {
                url: current_url.clone(),
                headers: merged_headers.clone(),
                basic_auth,
                timeout: (options.timeout > 0).then(|| Duration::from_secs(options.timeout)),
                insecure: options.insecure,
                max_bytes,
                cancel: cancel.cloned(),
            };
            match fetcher.fetch(&fetch_request) {
                Ok(response) => RawResponse::Custom {
                    url: response.url,
                    status: response.status,
                    headers: response.headers,
                    body: response.body,
                },
                Err(MonolithError::Cancelled) => return Err(MonolithError::Cancelled),
                Err(MonolithError::SizeLimitExceeded { url, limit }) => {
                    let (error, reported_limit) = if let Some(total_limit) = options.max_total_size
                        && remaining_total.is_some_and(|rem| {
                            options.max_asset_size.is_none_or(|asset| rem <= asset) && limit >= rem
                        }) {
                        if let Some(tracker) = size_tracker {
                            tracker.mark_exceeded(&cache_key);
                        }
                        (
                            MonolithError::SizeLimitExceeded {
                                url: cache_key.clone(),
                                limit: total_limit,
                            },
                            total_limit,
                        )
                    } else {
                        (MonolithError::SizeLimitExceeded { url, limit }, limit)
                    };
                    if !options.silent {
                        print_error_message(&error.to_string());
                    }
                    emit(
                        observer,
                        MonolithEvent::Failed {
                            url: cache_key,
                            reason: format!("exceeds {} byte limit", reported_limit),
                        },
                    );

                    return Err(error);
                }
                Err(error) => {
                    if !options.silent {
                        print_error_message(&format!("{} ({})", cache_key, error));
                    }
                    emit(
                        observer,
                        MonolithEvent::Failed {
                            url: cache_key,
                            reason: error.to_string(),
                        },
                    );

                    return Err(error);
                }
            }
        } else {
            #[cfg(feature = "http")]
            {
                let mut request = client
                    .get(current_url.as_str())
                    .headers(header_map_from_pairs(&merged_headers));
                if let Some((user, password)) = basic_auth {
                    request = request.basic_auth(user, password);
                }
                match request.send() {
                    Ok(response) => RawResponse::Reqwest(response),
                    Err(error) => {
                        let reason = describe_error(&error.without_url());
                        if !options.silent {
                            print_error_message(&format!("{} ({})", cache_key, reason));
                        }
                        emit(
                            observer,
                            MonolithEvent::Failed {
                                url: cache_key.clone(),
                                reason: reason.clone(),
                            },
                        );

                        return Err(MonolithError::Network(format!(
                            "{} ({})",
                            cache_key, reason
                        )));
                    }
                }
            }
            #[cfg(not(feature = "http"))]
            {
                let reason = "no HTTP client or custom Fetcher configured";
                if !options.silent {
                    print_error_message(&format!("{} ({})", cache_key, reason));
                }
                emit(
                    observer,
                    MonolithEvent::Failed {
                        url: cache_key.clone(),
                        reason: reason.to_string(),
                    },
                );

                return Err(MonolithError::Network(format!(
                    "{} ({})",
                    cache_key, reason
                )));
            }
        };

        let status = response.status();
        let next_url: Option<Url> = (300..400)
            .contains(&status)
            .then(|| response.location())
            .flatten()
            .and_then(|location| current_url.join(location.trim()).ok());
        let Some(next_url) = next_url.filter(|_| status != 304) else {
            break (response, merged_headers);
        };

        if let Some(exchanges) = exchanges.as_deref_mut() {
            let mut exchange = create_exchange(&current_url, &merged_headers, &response);
            exchange.body = response
                .read_body(&cache_key, options, cancel_flag, size_tracker)
                .unwrap_or_default();
            exchanges.push(exchange);
        }

        redirects += 1;
        let reason = if !matches!(next_url.scheme(), "http" | "https") {
            Some("unsupported redirect target")
        } else if !is_domain_allowed(&next_url, options) {
            Some("redirect target is blocked")
        } else if redirects > MAX_REDIRECTS {
            Some("too many redirects")
        } else {
            None
        };
        if let Some(reason) = reason {
            if !options.silent {
                print_error_message(&format!("{} ({})", cache_key, reason));
            }
            emit(
                observer,
                MonolithEvent::Failed {
                    url: cache_key.clone(),
                    reason: reason.to_string(),
                },
            );

            let message = format!("{} ({})", cache_key, reason);
            return Err(match reason {
                "redirect target is blocked" => MonolithError::Blocked(message),
                _ => MonolithError::Network(message),
            });
        }
        current_url = take_credentials(
            &mut credentials,
            learned_credentials.as_deref_mut(),
            &next_url,
        );
    };

    let exchange: Option<Exchange> = exchanges
        .is_some()
        .then(|| create_exchange(&current_url, &merged_headers, &response));

    if !options.ignore_errors && response.status() != 200 {
        let status = response.status();
        let status_text = response.status_text();
        let status_label = if status_text.is_empty() {
            status.to_string()
        } else {
            format!("{} {}", status, status_text)
        };
        if !options.silent {
            print_error_message(&format!("{} ({})", cache_key, status_label));
        }
        emit(
            observer,
            MonolithEvent::Failed {
                url: cache_key.clone(),
                reason: status_label,
            },
        );

        // Archives keep what went wrong too
        if let (Some(exchanges), Some(mut exchange)) = (exchanges, exchange) {
            exchange.body = response
                .read_body(&cache_key, options, cancel_flag, size_tracker)
                .unwrap_or_default();
            exchanges.push(exchange);
        }

        return Err(MonolithError::HttpStatus {
            url: cache_key,
            status,
        });
    }

    let response_url: Url = response.url().clone();

    if response_url != current_url && !is_domain_allowed(&response_url, options) {
        if !options.silent {
            print_error_message(&format!("{} (redirect target is blocked)", cache_key));
        }
        emit(
            observer,
            MonolithEvent::Failed {
                url: cache_key.clone(),
                reason: "redirect target is blocked".to_string(),
            },
        );

        return Err(MonolithError::Blocked(format!(
            "{} (redirect target is blocked)",
            cache_key
        )));
    }

    if let Some(cors) = cors
        && !response.cors_allows(cors, &response_url)
    {
        if !options.silent {
            print_error_message(&format!("{} (blocked by CORS)", cache_key));
        }
        emit(
            observer,
            MonolithEvent::Failed {
                url: cache_key.clone(),
                reason: "blocked by CORS".to_string(),
            },
        );

        // Archives keep what has been received, even if the page didn't get to use it
        if let (Some(exchanges), Some(mut exchange)) = (exchanges, exchange) {
            exchange.body = response
                .read_body(&cache_key, options, cancel_flag, size_tracker)
                .unwrap_or_default();
            exchanges.push(exchange);
        }

        return Ok(Outcome::Blocked);
    }

    // Attempt to obtain media type and charset by reading Content-Type header
    let content_type: &str = response.content_type();

    // Leave charset empty if not given, so that the document's META can be used
    let (media_type, charset, _is_base64) = parse_media_type(content_type);
    let charset: String = charset.unwrap_or_default();
    let policy: Option<String> = response.content_security_policy();

    // Convert response into a byte array, what broke off partway is no use
    let data: Vec<u8> = match response.read_body(&cache_key, options, cancel_flag, size_tracker) {
        Ok(data) => data,
        Err(MonolithError::Cancelled) => return Err(MonolithError::Cancelled),
        Err(error) => {
            if !options.silent {
                print_error_message(&error.to_string());
            }
            let reason = match &error {
                MonolithError::SizeLimitExceeded { limit, .. } => {
                    format!("exceeds {} byte limit", limit)
                }
                other => other.to_string(),
            };
            emit(
                observer,
                MonolithEvent::Failed {
                    url: cache_key,
                    reason,
                },
            );

            return Err(error);
        }
    };

    if !options.silent {
        if url.as_str() == response_url.as_str() {
            print_info_message(&cache_key.to_string());
        } else {
            print_info_message(&format!("{} -> {}", cache_key, response_url));
        }
    }
    emit(
        observer,
        MonolithEvent::Fetched {
            url: cache_key,
            final_url: clean_url(without_credentials(&response_url)).to_string(),
            bytes: data.len(),
        },
    );

    if let (Some(exchanges), Some(mut exchange)) = (exchanges, exchange) {
        exchange.body = data.clone();
        exchanges.push(exchange);
    }

    Ok(Outcome::Asset(
        data,
        response_url,
        media_type,
        charset,
        policy,
    ))
}

/// What requests get made with.
#[derive(Clone, Copy)]
pub struct Requester<'a> {
    #[cfg(feature = "http")]
    pub client: &'a Client,
    pub(crate) fetcher: Option<&'a dyn Fetcher>,
    pub cookies: Option<&'a [Cookie]>,
    pub credentials: &'a Credentials,
    /// For requests made in CORS mode
    pub cors: Option<&'a CorsRequest>,
    pub(crate) target_origin: Option<&'a PageOrigin>,
    pub(crate) cancel: Option<&'a Arc<AtomicBool>>,
    pub(crate) size_tracker: Option<&'a SizeTracker>,
    pub(crate) observer: Option<&'a EventObserver>,
}

#[cfg(feature = "http")]
impl<'a> Requester<'a> {
    pub fn new(
        client: &'a Client,
        cookies: Option<&'a [Cookie]>,
        credentials: &'a Credentials,
    ) -> Self {
        Requester {
            client,
            fetcher: None,
            cookies,
            credentials,
            cors: None,
            target_origin: None,
            cancel: None,
            size_tracker: None,
            observer: None,
        }
    }
}

pub fn prefetch_assets(
    requester: Requester,
    options: &MonolithOptions,
    document_url: &Url,
    document: &Handle,
    origin: Option<&PageOrigin>,
    progress: Option<&PrefetchProgress>,
    is_cached: impl Fn(&str) -> bool,
) -> Vec<CacheEntry> {
    prefetch_assets_with_credentials(
        requester,
        options,
        document_url,
        document,
        origin,
        progress,
        is_cached,
    )
    .0
}

#[cfg(not(feature = "threads"))]
pub(crate) fn prefetch_assets_with_credentials(
    _requester: Requester,
    _options: &MonolithOptions,
    _document_url: &Url,
    _document: &Handle,
    _origin: Option<&PageOrigin>,
    _progress: Option<&PrefetchProgress>,
    _is_cached: impl Fn(&str) -> bool,
) -> (Vec<CacheEntry>, Credentials) {
    (vec![], Credentials::default())
}

#[cfg(feature = "threads")]
pub(crate) fn prefetch_assets_with_credentials(
    requester: Requester,
    options: &MonolithOptions,
    document_url: &Url,
    document: &Handle,
    origin: Option<&PageOrigin>,
    progress: Option<&PrefetchProgress>,
    is_cached: impl Fn(&str) -> bool,
) -> (Vec<CacheEntry>, Credentials) {
    let mut jobs: Vec<Job> = vec![];
    let html_ctx = HtmlCollectCtx {
        base_url: document_url,
        options,
        origin,
        include_cors: false,
    };
    collect_html(document, "", &html_ctx, &mut jobs);
    for job in &mut jobs {
        job.depth = 1;
    }
    let Requester {
        #[cfg(feature = "http")]
        client,
        fetcher,
        cookies,
        credentials,
        target_origin,
        cancel,
        size_tracker,
        observer,
        ..
    } = requester;
    if is_cancelled(cancel.map(AsRef::as_ref))
        || size_tracker.is_some_and(|tracker| tracker.exceeded_url().is_some())
    {
        return (vec![], Credentials::default());
    }
    let effective_origin = target_origin.or(origin);
    let cache_key_for = |credentials: &Credentials, url: &Url| -> String {
        credentials.cache_key(url)
            + scoped_headers_cache_key_suffix(options, effective_origin, url, true)
    };
    jobs.retain(|job| !is_cached(&cache_key_for(credentials, &job.url)));
    if jobs.is_empty() {
        return (vec![], Credentials::default());
    }

    let pool = match ThreadPoolBuilder::new()
        .num_threads(options.threads)
        .build()
    {
        Ok(pool) => pool,
        // Not fatal: the walk will just fetch everything itself
        Err(_) => return (vec![], Credentials::default()),
    };

    let (tx, rx) = mpsc::channel();
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(cache_key_for(credentials, document_url));
    let ctx = Ctx {
        #[cfg(feature = "http")]
        client,
        fetcher,
        cookies,
        credentials: RwLock::new(credentials.clone()),
        learned_credentials: Mutex::new(Credentials::default()),
        options,
        target_origin: effective_origin,
        progress,
        done: AtomicUsize::new(0),
        total: AtomicUsize::new(0),
        cancel,
        size_tracker,
        observer,
        checks_origins: origin.is_some(),
        seen: Mutex::new(seen),
        results_tx: tx,
    };

    pool.scope(|s| {
        for job in jobs {
            spawn_job(s, &ctx, job);
        }
    });

    // Drop the sender so the receiver knows when all workers are done
    let Ctx {
        credentials,
        learned_credentials,
        results_tx,
        ..
    } = ctx;
    drop(results_tx);

    let credentials = credentials.into_inner().unwrap();
    let learned = learned_credentials.into_inner().unwrap();
    let mut entries: Vec<CacheEntry> = vec![];
    for fetched in rx {
        let final_key = cache_key_for(&credentials, &fetched.final_url);
        let final_url = Some(clean_url(without_credentials(&fetched.final_url)).to_string());

        // Session::retrieve_asset() looks assets up by their *request* URL. Keeping where the
        // request ended up along with the response lets stylesheets, frames, and SVGs brought in
        // by <use> use their final URL as the base for resolving what's inside them (and for
        // detecting cycles), without having to request the redirected asset again.
        if fetched.request_key != final_key {
            entries.push(CacheEntry {
                key: fetched.request_key,
                data: fetched.data.clone(),
                media_type: fetched.media_type.clone(),
                charset: fetched.charset.clone(),
                final_url: final_url.clone(),
                exchanges: vec![],
                policy: fetched.policy.clone(),
            });
        }

        entries.push(CacheEntry {
            key: final_key,
            data: fetched.data,
            media_type: fetched.media_type,
            charset: fetched.charset,
            final_url,
            exchanges: fetched.exchanges,
            policy: fetched.policy,
        });
    }

    (entries, learned)
}

#[cfg(feature = "threads")]
fn spawn_job<'s>(s: &Scope<'s>, ctx: &'s Ctx<'s>, job: Job) {
    if ctx.should_stop() {
        return;
    }
    let request_key = ctx.credentials.read().unwrap().cache_key(&job.url)
        + scoped_headers_cache_key_suffix(ctx.options, ctx.target_origin, &job.url, true);
    if !ctx.seen.lock().unwrap().insert(request_key.clone()) {
        return; // Already fetched or in flight
    }
    ctx.count_job_found();

    s.spawn(move |s| {
        if ctx.should_stop() {
            ctx.count_job_done();
            return;
        }
        let mut exchanges: Vec<Exchange> = vec![];
        let mut learned = Credentials::default();
        let is_recording = ctx.options.output_format.is_warc();
        let snapshot = ctx.credentials.read().unwrap().clone();
        let requester = Requester {
            #[cfg(feature = "http")]
            client: ctx.client,
            fetcher: ctx.fetcher,
            cookies: ctx.cookies,
            credentials: &snapshot,
            cors: None,
            target_origin: ctx.target_origin,
            cancel: ctx.cancel,
            size_tracker: ctx.size_tracker,
            observer: ctx.observer,
        };
        let ((data, final_url, media_type, charset), policy) = match fetch(
            &requester,
            ctx.options,
            &job.parent_url,
            &job.url,
            is_recording.then_some(&mut exchanges),
            Some(&mut learned),
        ) {
            Ok(Outcome::Asset(data, url, media_type, charset, policy)) => {
                ((data, url, media_type, charset), policy)
            }
            Ok(Outcome::Blocked) | Err(_) => {
                ctx.count_job_done();
                return; // The walk will retry and report the error as usual
            }
        };
        if !learned.is_empty() {
            ctx.credentials.write().unwrap().extend_from(&learned);
            ctx.learned_credentials
                .lock()
                .unwrap()
                .extend_from(&learned);
        }

        // Discover nested assets while we're still on a worker thread
        let mut more_jobs: Vec<Job> = vec![];
        // Distinct URLs can always be produced dynamically, so nesting has to be bounded
        if job.depth < MAX_EXPANSION_DEPTH {
            match job.kind {
                AssetKind::Css => {
                    // TODO: check integrity here to avoid dealing with bad files

                    // Decode exactly the way the walk will, so both discover the same URLs
                    let stylesheet = decode_css(&data, &charset);
                    collect_css_str(&stylesheet, &final_url, ctx.options, false, &mut more_jobs);
                }
                AssetKind::Html => {
                    // RcDom is !Send, but it's created and dropped right here on this thread
                    let frame_dom = html_to_dom(&data, charset.clone());
                    strip_elements(
                        &frame_dom.document,
                        &ctx.options.remove_elements,
                        &ctx.options.wipe_elements,
                    );
                    // What the frame is allowed to load is left for when it's known
                    // exactly (see csp.rs)
                    let policies =
                        document_policies(&frame_dom.document, &final_url, policy.as_deref());
                    if !policies.restricts_anything() {
                        // Frames have origins of their own
                        let origin = ctx
                            .checks_origins
                            .then(|| PageOrigin::of(&final_url))
                            .flatten();
                        let html_ctx = HtmlCollectCtx {
                            base_url: &final_url,
                            options: ctx.options,
                            origin: origin.as_ref(),
                            include_cors: false,
                        };
                        collect_html(&frame_dom.document, "", &html_ctx, &mut more_jobs);
                    }
                }
                AssetKind::Svg | AssetKind::Other => {}
            }

            for more_job in &mut more_jobs {
                more_job.depth = job.depth + 1;
            }
        }

        let _ = ctx.results_tx.send(Fetched {
            request_key,
            data,
            final_url,
            media_type,
            charset,
            exchanges,
            policy,
        });

        // Nested jobs get counted first, so that the total can't be reached too early
        if !ctx.should_stop() {
            for more_job in more_jobs {
                spawn_job(s, ctx, more_job);
            }
        }
        ctx.count_job_done();
    });
}

/// Parses an HTML document and returns the deduplicated HTTP(S) subresource URLs that
/// Monolith would retrieve for it under the given `options`.
///
/// Intended for WASM and async callers (such as browser extensions) that fetch assets
/// concurrently outside Monolith and supply them via `Session::add_asset` or `CapturedPage`.
/// For each returned [`AssetKind::Css`] or [`AssetKind::Html`] asset, callers can invoke
/// [`discover_css_assets`] or [`discover_html_assets`] again on the fetched bytes to discover
/// nested dependencies.
pub fn discover_html_assets(
    html: &[u8],
    encoding: Option<&str>,
    base_url: &Url,
    options: &MonolithOptions,
) -> Vec<DiscoveredAsset> {
    // Match the save path's encoding precedence: BOM > transport encoding > META charset
    let authoritative_encoding = Encoding::for_bom(html)
        .map(|(encoding, _)| encoding)
        .or_else(|| encoding.and_then(declared_encoding));
    let initial_encoding = authoritative_encoding
        .map(|encoding| encoding.name().to_string())
        .unwrap_or_else(|| "utf-8".to_string());
    let mut dom = html_to_dom(html, initial_encoding);
    if authoritative_encoding.is_none()
        && let Some(html_charset) = get_charset(&dom.document)
        && !html_charset.is_empty()
        && let Some(document_charset) = Encoding::for_label_no_replacement(html_charset.as_bytes())
    {
        dom = html_to_dom(html, document_charset.name().to_string());
    }
    strip_elements(
        &dom.document,
        &options.remove_elements,
        &options.wipe_elements,
    );
    let custom_base_url = options.base_url.as_deref().unwrap_or("");
    let effective_base = if !custom_base_url.is_empty() {
        match Url::parse(custom_base_url) {
            Ok(parsed_url) if !is_windows_drive_path(custom_base_url) => {
                if parsed_url.scheme() == "file" && base_url.scheme() != "file" {
                    base_url.clone()
                } else {
                    parsed_url
                }
            }
            _ => base_url.clone(),
        }
    } else {
        get_base_url(&dom.document)
            .map(|href| resolve_url(base_url, &href))
            .unwrap_or_else(|| base_url.clone())
    };
    let origin = PageOrigin::of(base_url);
    let html_ctx = HtmlCollectCtx {
        base_url: &effective_base,
        options,
        origin: origin.as_ref(),
        include_cors: true,
    };
    let mut jobs: Vec<Job> = vec![];
    collect_html(&dom.document, "", &html_ctx, &mut jobs);
    dedup_discovered_assets(jobs, options)
}

/// Parses a CSS stylesheet and returns the deduplicated HTTP(S) subresource URLs that
/// Monolith would retrieve for it under the given `options`.
pub fn discover_css_assets(
    css: &str,
    base_url: &Url,
    options: &MonolithOptions,
) -> Vec<DiscoveredAsset> {
    let mut jobs: Vec<Job> = vec![];
    collect_css_str(css, base_url, options, true, &mut jobs);
    dedup_discovered_assets(jobs, options)
}

fn dedup_discovered_assets(jobs: Vec<Job>, options: &MonolithOptions) -> Vec<DiscoveredAsset> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut assets: Vec<DiscoveredAsset> = Vec::new();
    for job in jobs {
        if !is_domain_allowed(&job.url, options) {
            continue;
        }
        let cleaned = clean_url(job.url);
        if seen.insert(cleaned.as_str().to_string()) {
            assets.push(DiscoveredAsset {
                url: cleaned,
                kind: job.kind,
            });
        }
    }
    assets
}

struct HtmlCollectCtx<'a> {
    base_url: &'a Url,
    options: &'a MonolithOptions,
    origin: Option<&'a PageOrigin>,
    include_cors: bool,
}

struct CssCollectCtx<'a> {
    base_url: &'a Url,
    options: &'a MonolithOptions,
    include_cors: bool,
}

fn push_job(jobs: &mut Vec<Job>, base_url: &Url, value: &str, kind: AssetKind) {
    let value = value.trim();
    if value.is_empty() || value.starts_with('#') {
        return;
    }

    let url: Url = resolve_url(base_url, value);

    // data: needs no fetching, file: is cheap and has its own security rules
    if url.scheme() == "http" || url.scheme() == "https" {
        jobs.push(Job {
            url,
            #[cfg(feature = "threads")]
            parent_url: base_url.clone(),
            kind,
            // Filled in once the jobs of a whole document or stylesheet are known
            #[cfg(feature = "threads")]
            depth: 0,
        });
    }
}

fn node_text(node: &Handle) -> Vec<String> {
    node.children
        .borrow()
        .iter()
        .filter_map(|child| match child.data {
            NodeData::Text { ref contents } => Some(contents.borrow().to_string()),
            _ => None,
        })
        .collect()
}

/// Read-only mirror of html::walk(): must request the same things.
/// If the walk learns to embed something new, add it here too (or it just won't be
/// prefetched; nothing breaks).
fn collect_html(node: &Handle, parent_name: &str, ctx: &HtmlCollectCtx<'_>, jobs: &mut Vec<Job>) {
    let HtmlCollectCtx {
        base_url,
        options,
        origin,
        include_cors,
    } = *ctx;

    match node.data {
        NodeData::Document => {
            for child in node.children.borrow().iter() {
                collect_html(child, "", ctx, jobs);
            }
        }
        NodeData::Element { ref name, .. } => {
            let name: &str = name.local.as_str();
            let skip_cors = !include_cors && has_cors_mode(node, name);

            match name {
                "link" => {
                    let types: Vec<LinkType> =
                        parse_link_type(&get_node_attr(node, "rel").unwrap_or_default());
                    if let Some(href) = get_node_attr(node, "href").filter(|_| !skip_cors) {
                        if types.contains(&LinkType::Favicon)
                            || types.contains(&LinkType::AppleTouchIcon)
                        {
                            if !options.remove_images {
                                push_job(jobs, base_url, &href, AssetKind::Other);
                            }
                        } else if (types.contains(&LinkType::Stylesheet)
                            || is_preloaded_stylesheet(node))
                            && !options.remove_styles
                        {
                            push_job(jobs, base_url, &href, AssetKind::Css);
                        } else if types.contains(&LinkType::Manifest) {
                            push_job(jobs, base_url, &href, AssetKind::Other);
                        }
                    }
                }
                "body" | "table" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th" => {
                    if !options.remove_images
                        && let Some(background) = get_node_attr(node, "background")
                    {
                        push_job(jobs, base_url, &background, AssetKind::Other);
                    }
                }
                "picture" => {
                    let skip_picture_cors = !include_cors
                        && node
                            .children
                            .borrow()
                            .iter()
                            .find(|child| get_node_name(child) == Some("img"))
                            .is_some_and(|img| has_cors_mode(img, "img"));
                    if !options.remove_images && !skip_picture_cors {
                        for url in preferred_picture_urls(node) {
                            push_job(jobs, base_url, &url, AssetKind::Other);
                        }
                    }
                }
                "img" => {
                    if parent_name != "picture" && !options.remove_images && !skip_cors {
                        let src = get_node_attr(node, "src").filter(|s| !s.is_empty());
                        let srcset = get_node_attr(node, "srcset").filter(|s| !s.is_empty());
                        if let Some(url) = match srcset {
                            Some(ref srcset) => preferred_srcset_url(srcset, src.as_deref()),
                            None => src,
                        } {
                            push_job(jobs, base_url, &url, AssetKind::Other);
                        }
                    }
                }
                "input" => {
                    if !options.remove_images
                        && get_node_attr(node, "type")
                            .unwrap_or_default()
                            .eq_ignore_ascii_case("image")
                        && let Some(src) = get_node_attr(node, "src")
                    {
                        push_job(jobs, base_url, &src, AssetKind::Other);
                    }
                }
                "image" | "feImage" => {
                    if !options.remove_images {
                        for attr_name in ["href", "xlink:href"] {
                            if let Some(href) = get_node_attr(node, attr_name) {
                                push_job(jobs, base_url, &href, AssetKind::Other);
                            }
                        }
                    }
                }
                "use" => {
                    if !options.remove_images {
                        for attr_name in ["href", "xlink:href"] {
                            if let Some(href) = get_node_attr(node, attr_name) {
                                // Browsers don't ask other origins for these at all
                                let url = resolve_url(base_url, &href);
                                if origin.is_some_and(|origin| !origin.is_same_origin(&url)) {
                                    continue;
                                }
                                // It's a document of its own whose contents get walked, and it
                                // has to be retrieved under its canonical URL so that redirects
                                // into cycles stay detectable
                                push_job(jobs, base_url, &href, AssetKind::Svg);
                            }
                        }
                    }
                }
                "source" | "track" => {
                    if name == "track" || !matches!(parent_name, "audio" | "video" | "picture") {
                        // What's requested in CORS mode is left for when it's needed (see cors.rs)
                        let skip_source_cors =
                            !include_cors && source_request_mode(node) != RequestMode::NoCors;
                        if let Some(src) = get_node_attr(node, "src").filter(|_| !skip_source_cors)
                        {
                            push_job(jobs, base_url, &src, AssetKind::Other);
                        }
                    }
                }
                "script" => {
                    if !options.remove_js
                        && !skip_cors
                        && let Some(src) = get_node_attr(node, script_source_attr(node))
                    {
                        push_job(jobs, base_url, &src, AssetKind::Other);
                    }
                }
                "style" => {
                    if !options.remove_styles {
                        for css in node_text(node) {
                            collect_css_str(&css, base_url, options, include_cors, jobs);
                        }
                    }
                }
                "iframe" if get_node_attr(node, "srcdoc").is_some() => {
                    let srcdoc = get_node_attr(node, "srcdoc").unwrap_or_default();
                    let frame_dom = html_to_dom(srcdoc.as_bytes(), "utf-8".to_string());
                    strip_elements(
                        &frame_dom.document,
                        &options.remove_elements,
                        &options.wipe_elements,
                    );
                    let frame_base = get_base_url(&frame_dom.document)
                        .map(|href| resolve_url(base_url, &href))
                        .unwrap_or_else(|| base_url.clone());
                    let frame_ctx = HtmlCollectCtx {
                        base_url: &frame_base,
                        options,
                        origin,
                        include_cors,
                    };
                    collect_html(&frame_dom.document, "", &frame_ctx, jobs);
                }
                "frame" | "iframe" => {
                    if let Some(src) = get_node_attr(node, "src") {
                        push_job(jobs, base_url, &src, AssetKind::Html);
                    }
                }
                "object" | "embed" => {
                    let attr_name = match name {
                        "object" => "data",
                        _ => "src",
                    };
                    if let Some(object_url) = get_node_attr(node, attr_name) {
                        push_job(jobs, base_url, &object_url, AssetKind::Other);
                    }
                }
                "audio" => {
                    if !skip_cors {
                        if let Some(src) =
                            get_node_attr(node, "src").filter(|s| !s.trim().is_empty())
                        {
                            push_job(jobs, base_url, &src, AssetKind::Other);
                        } else {
                            for url in preferred_media_urls(node, false) {
                                push_job(jobs, base_url, &url, AssetKind::Other);
                            }
                        }
                    }
                }
                "video" => {
                    if !skip_cors {
                        if let Some(src) =
                            get_node_attr(node, "src").filter(|s| !s.trim().is_empty())
                        {
                            push_job(jobs, base_url, &src, AssetKind::Other);
                        } else {
                            for url in preferred_media_urls(node, true) {
                                push_job(jobs, base_url, &url, AssetKind::Other);
                            }
                        }
                    }
                    if !options.remove_images
                        && let Some(poster) = get_node_attr(node, "poster")
                    {
                        push_job(jobs, base_url, &poster, AssetKind::Other);
                    }
                }
                "noscript" => {
                    for contents in node_text(node) {
                        let noscript_dom = html_to_dom(&contents.into_bytes(), "".to_string());
                        collect_html(&noscript_dom.document, "", ctx, jobs);
                    }
                }
                _ => {}
            }

            if !options.remove_styles
                && let Some(style) = get_node_attr(node, "style")
            {
                collect_css_str(&style, base_url, options, include_cors, jobs);
            }

            for child in node.children.borrow().iter() {
                collect_html(child, name, ctx, jobs);
            }
        }
        _ => {}
    }
}

/// Fonts get requested in CORS mode, and what's cached for such requests isn't what's cached for
/// others: those get left for when they're needed (see cors.rs).
fn is_requested_with_cors(rule_name: &str) -> bool {
    rule_name == "font-face"
}

/// Whether the element gets what it points at in CORS mode (crossorigin, module scripts).
fn has_cors_mode(node: &Handle, name: &str) -> bool {
    let crossorigin = get_node_attr(node, "crossorigin");
    match name {
        "script" => {
            RequestMode::of_script(
                get_node_attr(node, "type").as_deref(),
                crossorigin.as_deref(),
            ) != RequestMode::NoCors
        }
        _ => crossorigin.is_some(),
    }
}

fn collect_css_str(
    css: &str,
    base_url: &Url,
    options: &MonolithOptions,
    include_cors: bool,
    jobs: &mut Vec<Job>,
) {
    let mut parser = Parser::new(css);
    let ctx = CssCollectCtx {
        base_url,
        options,
        include_cors,
    };
    collect_css(&mut parser, &ctx, "", "", "", jobs);
}

/// Read-only mirror of css::process_css(): tracks the same rule/property/function
/// state to decide which URLs would be requested.
fn collect_css(
    parser: &mut Parser,
    ctx: &CssCollectCtx<'_>,
    rule_name: &str,
    prop_name: &str,
    func_name: &str,
    jobs: &mut Vec<Job>,
) {
    let CssCollectCtx {
        base_url,
        options,
        include_cors,
    } = *ctx;
    let mut curr_rule: String = rule_name.to_string();
    let mut curr_prop: String = prop_name.to_string();
    let mut is_namespace_rule: bool = rule_name == NAMESPACE_RULE;
    let mut is_value: bool = !func_name.is_empty();

    while let Ok(token) = parser.next_including_whitespace_and_comments() {
        let token = token.clone();

        match token {
            Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                if options.remove_fonts && curr_rule.eq_ignore_ascii_case("font-face") {
                    continue; // Unconsumed block gets skipped by the parser
                }
                if token == Token::CurlyBracketBlock && curr_rule.eq_ignore_ascii_case("font-face")
                {
                    let raw_block = read_nested_block(parser);
                    if let Some(urls) = preferred_font_face_urls(&raw_block) {
                        if include_cors || !is_requested_with_cors("font-face") {
                            for url in urls {
                                push_job(jobs, base_url, &url, AssetKind::Other);
                            }
                        }
                        is_value = !func_name.is_empty();
                        continue;
                    }
                    let mut fallback = Parser::new(&raw_block);
                    collect_css(&mut fallback, ctx, "font-face", &curr_prop, func_name, jobs);
                    is_value = !func_name.is_empty();
                    continue;
                }
                let prop = curr_prop.clone();
                // What's inside of @font-face blocks is about fonts, all the way down
                let rule = match curr_rule.eq_ignore_ascii_case("font-face") {
                    true => "font-face",
                    false => rule_name,
                };
                let _ = parser.parse_nested_block(|parser| -> Result<(), ParseError<()>> {
                    collect_css(parser, ctx, rule, &prop, func_name, jobs);
                    Ok(())
                });
                if token == Token::CurlyBracketBlock {
                    is_value = !func_name.is_empty();
                }
            }
            Token::Function(ref name) => {
                let name = name.to_ascii_lowercase();
                let rule = if rule_name.eq_ignore_ascii_case("font-face") {
                    rule_name.to_string()
                } else if is_namespace_rule {
                    NAMESPACE_RULE.to_string()
                } else {
                    curr_rule.clone()
                };
                let prop = curr_prop.clone();
                if is_image_set_function(&name) {
                    let raw_block = read_nested_block(parser);
                    if let Some(preferred) = preferred_image_set_url(&raw_block) {
                        if let Some(url) = preferred
                            && !(options.remove_images && is_image_url_prop(&prop))
                            && (include_cors || !is_requested_with_cors(&rule))
                        {
                            push_job(jobs, base_url, &url, AssetKind::Other);
                        }
                        continue;
                    }
                    let mut fallback = Parser::new(&raw_block);
                    collect_css(&mut fallback, ctx, &rule, &prop, &name, jobs);
                    continue;
                }
                let _ = parser.parse_nested_block(|parser| -> Result<(), ParseError<()>> {
                    collect_css(parser, ctx, &rule, &prop, &name, jobs);
                    Ok(())
                });
            }
            Token::Colon => is_value = true,
            Token::Semicolon => {
                is_namespace_rule = false;
                is_value = !func_name.is_empty();
            }
            Token::Ident(ref value) => {
                curr_rule = "".to_string();
                if !is_value {
                    curr_prop = value.to_string();
                }
            }
            Token::IDHash(_) => {
                curr_rule = "".to_string();
            }
            Token::AtKeyword(ref value) => {
                curr_rule = value.to_ascii_lowercase();
                is_namespace_rule = value.eq_ignore_ascii_case(NAMESPACE_RULE);
            }
            // Namespaces are named by URLs that aren't there to be requested
            Token::QuotedString(_) | Token::UnquotedUrl(_) if is_namespace_rule => {}
            Token::QuotedString(ref value) => {
                if curr_rule == "import" {
                    curr_rule = "".to_string();
                    push_job(jobs, base_url, value, AssetKind::Css);
                } else if (func_name == "url" || is_image_set_function(func_name))
                    && !(options.remove_images && is_image_url_prop(&curr_prop))
                    && (include_cors || !is_requested_with_cors(rule_name))
                {
                    push_job(jobs, base_url, value, AssetKind::Other);
                }
            }
            Token::UnquotedUrl(ref value) => {
                if curr_rule == "import" {
                    curr_rule = "".to_string();
                    push_job(jobs, base_url, value, AssetKind::Css);
                } else if !(options.remove_images && is_image_url_prop(&curr_prop))
                    && (include_cors || !is_requested_with_cors(rule_name))
                {
                    push_job(jobs, base_url, value, AssetKind::Other);
                }
            }
            _ => {}
        }
    }
}
