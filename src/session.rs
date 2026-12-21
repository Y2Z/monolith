use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(feature = "http")]
use std::time::Duration;

use chrono::Utc;
use encoding_rs::Encoding;
use markup5ever_rcdom::Handle;
#[cfg(feature = "http")]
use reqwest::blocking::Client;
#[cfg(feature = "http")]
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, USER_AGENT};

use crate::cache::{Cache, Exchange};
use crate::cookies::Cookie;
use crate::core::{
    FailedAsset, MonolithError, MonolithOptions, MonolithOutputFormat, detect_media_type,
    print_error_message, print_info_message,
};
use crate::cors::{CorsRequest, PageOrigin, RequestMode};
use crate::csp::{Destination, Policies, Request, Saved};
use crate::css::AttributeSelector;
use crate::mhtml::MhtmlArchive;
use crate::net::{
    self, Credentials, Fetcher, PrefetchProgress, SizeTracker, recorded_content_security_policy,
    without_credentials,
};
use crate::url::{Url, clean_url, parse_data_url};
use crate::warc::WarcStream;

/// URLs of what has been recorded into an archive: sessions that write into the same archive
/// share them (see Session::share_records()), for nothing to get recorded more than once.
#[derive(Clone, Default)]
pub struct Records(Arc<Mutex<HashSet<String>>>);

impl Records {
    fn urls(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Whether it's new, it's what has been recorded from now on either way.
    fn insert(&self, url: &str) -> bool {
        self.urls().insert(url.to_string())
    }

    pub fn contains(&self, url: &str) -> bool {
        self.urls().contains(url)
    }
}

/// Progress and diagnostic events emitted while saving a document.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MonolithEvent {
    /// Starting to retrieve an asset
    Fetching { url: String },
    /// Successfully retrieved an asset (possibly after redirects)
    Fetched {
        url: String,
        final_url: String,
        bytes: usize,
    },
    /// Failed to retrieve or embed an asset
    Failed { url: String, reason: String },
    /// Prefetch progress update (total may grow as stylesheets/frames reveal more assets)
    Progress { done: usize, total: usize },
}

/// Callback invoked with progress and diagnostic events during a save operation.
pub type EventObserver = Arc<dyn Fn(MonolithEvent) + Send + Sync>;

/// Provides what the result gets written into, given the title of the document (if it has one).
pub type OutputOpener = Box<dyn FnOnce(Option<&str>) -> io::Result<Box<dyn Write + Send>> + Send>;

/// Where the result goes.
pub(crate) enum Output {
    Memory(Vec<u8>),
    Stream(Box<dyn Write + Send>),
}

/// How deeply assets can be nested before expansion gets cut off. Distinct URLs can always be
/// produced dynamically, so tracking what's being expanded is not enough on its own.
pub(crate) const MAX_EXPANSION_DEPTH: usize = 32;

impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Output::Memory(data) => data.write(buf),
            Output::Stream(stream) => stream.write(buf),
        }
    }

    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        match self {
            Output::Memory(data) => data.write_all(buf),
            Output::Stream(stream) => stream.write_all(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Output::Memory(_) => Ok(()),
            Output::Stream(stream) => stream.flush(),
        }
    }
}

pub struct Session {
    /// MHTML archive the document came from; when loaded, assets get retrieved from it (and only from it)
    archive: Option<MhtmlArchive>,
    /// Whether the document came from an archive that only has original responses in it
    is_offline: bool,
    pub asset_urls: Vec<String>,
    /// How logged assets get requested, for those that don't get requested the usual way
    asset_modes: HashMap<String, RequestMode>,
    cache: Option<Cache>,
    /// Cooperative cancellation flag checked before and during network/DOM work
    cancel: Option<Arc<AtomicBool>>,
    #[cfg(feature = "http")]
    client: Client,
    /// Custom HTTP(S) transport used instead of the built-in client, if set
    fetcher: Option<Arc<dyn Fetcher>>,
    /// Subresources that failed to load or were blocked while saving
    failed_assets: Mutex<Vec<FailedAsset>>,
    pub(crate) cookies: Option<Vec<Cookie>>,
    /// Credentials for HTTP authentication, given along with URLs
    pub(crate) credentials: Credentials,
    /// Where the result gets written, the result is provided as is if there's nowhere to write it
    destination: Option<OutputOpener>,
    /// Files that other documents get saved in, by their URLs (without fragments)
    linked_files: HashMap<String, Url>,
    /// File this document gets saved in, for linking to other documents relative to it
    own_file: Option<Url>,
    /// Whether links to other documents have to be absolute: relative ones wouldn't work for
    /// documents that have a base URL of their own
    pub(crate) links_are_absolute: bool,
    /// Encoding of the document (or stylesheet) currently being processed, if it declares one.
    /// Stylesheets that don't specify their own encoding get decoded using it.
    pub environment_encoding: Option<&'static Encoding>,
    /// Normalized URLs of documents, stylesheets, and SVGs that are being expanded right now;
    /// coming across one of them again means going in circles.
    expanding_urls: HashSet<String>,
    /// How deeply assets are being expanded right now.
    expansion_depth: usize,
    /// URL the document was requested by before it redirected, if it did; the document may still
    /// refer to itself by it.
    redirected_target: Option<Url>,
    /// Receives progress and diagnostic events during a save operation, if set
    observer: Option<EventObserver>,
    pub options: MonolithOptions,
    /// What the result has been written into so far, None until it's known what to call it
    output: Option<Output>,
    /// What went wrong while writing the result, if anything did
    output_error: Option<io::Error>,
    /// Contents of assets that got modified, integrity of which is yet to be checked
    original_data: HashMap<String, Vec<u8>>,
    /// Gets updated as assets are being prefetched, if set
    pub prefetch_progress: Option<Arc<PrefetchProgress>>,
    /// URLs of everything that has been recorded
    recorded_urls: Records,
    /// URL of the page to save out of an archive (the first page, if there's none)
    pub(crate) page_url: Option<String>,
    /// Archives to take everything from, instead of going online
    pub(crate) source_archives: Vec<Arc<Vec<u8>>>,
    /// Origin of the document being saved, None for documents that have none (CORS doesn't
    /// apply to those)
    pub(crate) page_origin: Option<PageOrigin>,
    /// Origin of the initial target URL: sensitive custom headers (Authorization, Cookie, Host)
    /// are only sent to this origin
    pub(crate) target_origin: Option<PageOrigin>,
    /// Whether the document has been put together by a browser (its assets are what the browser
    /// has received)
    pub(crate) is_captured: bool,
    /// Whether the browser reopened in a visible window for the user to deal with a challenge
    pub(crate) used_visible_browser: bool,
    /// What captured and archived assets have been received with, by URL (see record_headers())
    recorded_headers: HashMap<String, (Url, Vec<(String, String)>)>,
    /// Markup to put right after the opening tag of HEAD
    pub(crate) replay_markup: Option<String>,
    /// Policies the document being processed right now has to abide by (see csp.rs)
    pub(crate) content_security: Policies,
    /// What the saved document is made of, that its policies have to allow
    pub(crate) saved_content: Saved,
    /// Whether elements of the document being processed get named by nonce: the document (or
    /// what it's in) has policies
    pub(crate) names_elements: bool,
    /// What STYLE elements a browser has made out of constructed stylesheets are marked with,
    /// those aren't up to policies
    pub(crate) adopted_style_marker: Option<String>,
    /// Attribute selectors of the document being processed, along with their numbers
    pub(crate) attribute_selectors: HashMap<AttributeSelector, usize>,
    /// What Content-Security-Policy headers have said, by URL (see received_policy())
    received_policies: HashMap<String, String>,
    /// Shared byte counter for enforcing max_total_size across workers
    size_tracker: SizeTracker,
    /// Title to name the result by, instead of what the document says
    pub(crate) title: Option<String>,
    /// Records exchanges as they come, once the result has somewhere to go
    warc: Option<WarcStream>,
}

impl Session {
    pub fn new(
        cache: Option<Cache>,
        cookies: Option<Vec<Cookie>>,
        options: MonolithOptions,
    ) -> Result<Self, MonolithError> {
        #[cfg(feature = "http")]
        let client = {
            let mut header_map = HeaderMap::new();
            if let Some(user_agent) = &options.user_agent {
                let value = HeaderValue::from_str(user_agent).map_err(|error| {
                    MonolithError::InvalidInput(format!("invalid User-Agent header: {}", error))
                })?;
                header_map.insert(USER_AGENT, value);
            }
            for (name, value) in &options.headers {
                let _ = HeaderName::from_bytes(name.as_bytes()).map_err(|error| {
                    MonolithError::InvalidInput(format!(
                        "invalid header name \"{}\": {}",
                        name, error
                    ))
                })?;
                let _ = HeaderValue::from_str(value).map_err(|error| {
                    MonolithError::InvalidInput(format!(
                        "invalid header value for \"{}\": {}",
                        name, error
                    ))
                })?;
            }
            Client::builder()
                .timeout(Duration::from_secs(if options.timeout > 0 {
                    options.timeout
                } else {
                    // We have to specify something that eventually makes the program fail
                    // (prevent it from hanging forever)
                    600 // 10 minutes in seconds
                }))
                .danger_accept_invalid_certs(options.insecure)
                .default_headers(header_map)
                .http2_adaptive_window(true)
                // Redirects get followed by hand in net::fetch(), so that each hop gets its own
                // credentials, cookies, CORS headers, domain check, and (for archives) record
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|error| {
                    MonolithError::Network(format!("failed to initialize HTTP client: {}", error))
                })?
        };
        #[cfg(not(feature = "http"))]
        {
            if let Some(user_agent) = &options.user_agent
                && !net::is_valid_header_value(user_agent)
            {
                return Err(MonolithError::InvalidInput(
                    "invalid User-Agent header".to_string(),
                ));
            }
            for (name, value) in &options.headers {
                if !net::is_valid_header_name(name) {
                    return Err(MonolithError::InvalidInput(format!(
                        "invalid header name \"{}\"",
                        name
                    )));
                }
                if !net::is_valid_header_value(value) {
                    return Err(MonolithError::InvalidInput(format!(
                        "invalid header value for \"{}\"",
                        name
                    )));
                }
            }
        }

        Ok(Session {
            archive: None,
            asset_urls: Vec::new(),
            asset_modes: HashMap::new(),
            is_offline: false,
            cache,
            cancel: None,
            cookies,
            #[cfg(feature = "http")]
            client,
            fetcher: None,
            failed_assets: Mutex::new(Vec::new()),
            credentials: Credentials::default(),
            destination: None,
            environment_encoding: None,
            expanding_urls: HashSet::new(),
            expansion_depth: 0,
            redirected_target: None,
            linked_files: HashMap::new(),
            links_are_absolute: false,
            own_file: None,
            observer: None,
            options,
            output: None,
            output_error: None,
            original_data: HashMap::new(),
            prefetch_progress: None,
            page_url: None,
            recorded_urls: Records::default(),
            source_archives: vec![],
            page_origin: None,
            target_origin: None,
            is_captured: false,
            used_visible_browser: false,
            recorded_headers: HashMap::new(),
            replay_markup: None,
            content_security: Policies::default(),
            saved_content: Saved::new(),
            names_elements: false,
            adopted_style_marker: None,
            attribute_selectors: HashMap::new(),
            received_policies: HashMap::new(),
            size_tracker: SizeTracker::default(),
            title: None,
            warc: None,
        })
    }

    /// Installs a cooperative cancellation flag checked before and during network/DOM work.
    pub fn set_cancel(&mut self, cancel: Arc<AtomicBool>) {
        self.cancel = Some(cancel);
    }

    /// Whether cancellation has been requested for this session.
    pub fn is_cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    }

    #[cfg(feature = "browser")]
    pub(crate) fn cancel_flag(&self) -> Option<Arc<AtomicBool>> {
        self.cancel.clone()
    }

    /// Installs a callback to receive progress and diagnostic events while saving.
    pub fn set_observer(&mut self, observer: EventObserver) {
        self.observer = Some(observer);
    }

    /// Installs a custom HTTP(S) fetcher to handle network requests instead of the built-in client.
    pub fn set_fetcher(&mut self, fetcher: Arc<dyn Fetcher>) {
        self.fetcher = Some(fetcher);
    }

    pub(crate) fn emit(&self, event: MonolithEvent) {
        if let Some(observer) = &self.observer {
            observer(event);
        }
    }

    fn record_failed_asset(&self, url: &str, reason: impl Into<String>) {
        let mut failed = self
            .failed_assets
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !failed.iter().any(|item| item.url == url) {
            failed.push(FailedAsset {
                url: url.to_string(),
                reason: reason.into(),
            });
        }
    }

    pub(crate) fn emit_failed(&self, url: &str, reason: impl Into<String>) {
        let reason = reason.into();
        self.record_failed_asset(url, reason.clone());
        self.emit(MonolithEvent::Failed {
            url: url.to_string(),
            reason,
        });
    }

    pub(crate) fn failed_assets_len(&self) -> usize {
        self.failed_assets
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .len()
    }

    pub(crate) fn truncate_failed_assets(&mut self, len: usize) {
        self.failed_assets
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .truncate(len);
    }

    pub(crate) fn take_failed_assets(&mut self) -> Vec<FailedAsset> {
        std::mem::take(
            &mut *self
                .failed_assets
                .lock()
                .unwrap_or_else(|error| error.into_inner()),
        )
    }

    /// Whether this session uses cookies, HTTP credentials, auth headers, or a visible browser
    /// window where the user may have authenticated.
    pub(crate) fn has_auth_or_cookies(&self) -> bool {
        self.used_visible_browser
            || self
                .cookies
                .as_ref()
                .is_some_and(|cookies| !cookies.is_empty())
            || !self.credentials.is_empty()
            || self.options.headers.iter().any(|(name, _)| {
                name.eq_ignore_ascii_case("authorization")
                    || name.eq_ignore_ascii_case("proxy-authorization")
                    || name.eq_ignore_ascii_case("cookie")
            })
    }

    /// Whether the session should stop doing work (cancelled or exceeded max_total_size).
    pub(crate) fn should_stop(&self) -> bool {
        self.is_cancelled() || self.size_tracker.exceeded_url().is_some()
    }

    /// Returns an error if cancellation was requested or max_total_size was exceeded.
    pub(crate) fn check_abort(&self) -> Result<(), MonolithError> {
        if self.is_cancelled() {
            return Err(MonolithError::Cancelled);
        }
        if let (Some(url), Some(limit)) = (
            self.size_tracker.exceeded_url(),
            self.options.max_total_size,
        ) {
            return Err(MonolithError::SizeLimitExceeded {
                url: url.to_string(),
                limit,
            });
        }
        Ok(())
    }

    /// Accounts bytes against max_total_size, latching the limit if exceeded.
    pub(crate) fn account_bytes(&self, bytes: u64, url: &str) -> Result<(), MonolithError> {
        self.size_tracker
            .add_bytes(bytes, self.options.max_total_size, url)
    }

    /// Makes the given asset available without requesting it: pages rendered by a browser come with
    /// everything the browser has already downloaded, and that may be all it can be obtained from.
    /// Keeps what an asset was before it got modified, for checking its integrity later on.
    pub fn add_original_data(&mut self, url: &Url, data: Vec<u8>) {
        self.original_data
            .insert(clean_url(url.clone()).to_string(), data);
    }

    pub fn original_data(&self, url: &Url) -> Option<&Vec<u8>> {
        self.original_data.get(clean_url(url.clone()).as_str())
    }

    pub fn add_asset(&mut self, url: &Url, data: &Vec<u8>, media_type: String, charset: String) {
        self.add_asset_with_final_url(url, None, data, media_type, charset);
    }

    /// Makes the given asset available without requesting it, remembering the URL it ended up at
    /// if it was requested by another one (after a redirect).
    pub fn add_asset_with_final_url(
        &mut self,
        url: &Url,
        final_url: Option<&Url>,
        data: &Vec<u8>,
        media_type: String,
        charset: String,
    ) {
        let key: String = self.credentials.cache_key(url);
        let final_url: Option<String> =
            final_url.map(|final_url| clean_url(without_credentials(final_url)).to_string());

        self.cache
            .get_or_insert_with(|| Cache::new(0, None))
            .set_with_final_url(&key, data, media_type, charset, final_url);
    }

    /// What an asset is tracked by while it's being expanded: fragments don't make a different
    /// asset, and neither do credentials, which don't change what a URL points at.
    fn expansion_key(&self, url: &Url) -> String {
        clean_url(without_credentials(url)).to_string()
    }

    /// Whether assets are nested too deeply to go any deeper.
    pub(crate) fn is_too_deep(&self) -> bool {
        self.expansion_depth >= MAX_EXPANSION_DEPTH
    }

    /// Whether `url` is being expanded right now, or assets are nested too deeply already.
    pub(crate) fn is_expanding(&self, url: &Url) -> bool {
        self.expansion_depth >= MAX_EXPANSION_DEPTH
            || self.expanding_urls.contains(&self.expansion_key(url))
    }

    /// Marks `url` as being expanded until `leave_expansion` gets called with the returned key.
    /// Returns None when it's being expanded already, or assets are nested too deeply.
    /// The key is returned rather than recomputed on the way out, because taking credentials from
    /// a nested URL may change what `url` is tracked by.
    pub(crate) fn enter_expansion(&mut self, url: &Url) -> Option<String> {
        if self.is_expanding(url) {
            return None;
        }

        let key = self.expansion_key(url);
        self.expanding_urls.insert(key.clone());
        self.expansion_depth += 1;
        Some(key)
    }

    /// Marks a URL from `enter_expansion` as done being expanded.
    pub(crate) fn leave_expansion(&mut self, key: &str) {
        self.expanding_urls.remove(key);
        self.expansion_depth -= 1;
    }

    /// Keeps the URL an asset was requested by marked as being expanded, in addition to the URL
    /// it ended up at, until `leave_expansion_alias` gets called with the returned key.
    /// Returns None if both URLs are the same, or the requested one is marked already.
    pub(crate) fn enter_expansion_alias(
        &mut self,
        requested_url: &Url,
        final_url: &Url,
    ) -> Option<String> {
        let key = self.expansion_key(requested_url);
        if key == self.expansion_key(final_url) {
            return None;
        }

        self.expanding_urls.insert(key.clone()).then_some(key)
    }

    /// Marks a URL from `enter_expansion_alias` as done being expanded.
    pub(crate) fn leave_expansion_alias(&mut self, key: &str) {
        self.expanding_urls.remove(key);
    }

    /// Remembers where the document was requested from, if that's not where it ended up.
    pub(crate) fn set_redirected_target(&mut self, url: Url) {
        self.redirected_target = Some(url);
    }

    /// Takes where the document was requested from, to be kept from looking like a cycle.
    pub(crate) fn take_redirected_target(&mut self) -> Option<Url> {
        self.redirected_target.take()
    }

    /// Keeps what something was received with, under URLs it's been received for (the last one
    /// being where it ended up): what other origins allowed to be done with it depends on it.
    pub fn record_headers(
        &mut self,
        urls: &[Url],
        final_url: &Url,
        headers: Vec<(String, String)>,
    ) {
        for url in urls {
            self.recorded_headers.insert(
                clean_url(url.clone()).to_string(),
                (final_url.clone(), headers.clone()),
            );
        }
    }

    /// What Content-Security-Policy headers given URL has been received with said, wherever it
    /// has been received from.
    pub fn received_policy(&self, url: &Url) -> Option<String> {
        let key = clean_url(without_credentials(url)).to_string();
        if let Some((_, headers)) = self.recorded_headers.get(&key) {
            return recorded_content_security_policy(headers);
        }
        if let Some(archived) = self.archive.as_ref().and_then(|archive| archive.get(url)) {
            return archived
                .response_headers
                .as_deref()
                .and_then(recorded_content_security_policy);
        }
        self.received_policies.get(&key).cloned().or_else(|| {
            let effective_origin = self.target_origin.as_ref().or(self.page_origin.as_ref());
            let scoped_key = self.credentials.cache_key(url)
                + net::scoped_headers_cache_key_suffix(&self.options, effective_origin, url, true);
            self.cache.as_ref().and_then(|cache| {
                cache
                    .policy(&scoped_key)
                    .or_else(|| cache.policy(&self.credentials.cache_key(url)))
            })
        })
    }

    /// Whether the document's policies allow the request, saying so if they don't.
    pub fn is_allowed(&self, url: &Url, request: &Request) -> bool {
        let is_allowed = self.content_security.allows(
            request.destination,
            url,
            request.nonce,
            request.integrity,
            false,
        );
        if !is_allowed {
            let blocked_url = clean_url(without_credentials(url)).to_string();
            if !self.options.silent {
                print_error_message(&format!(
                    "{} (blocked by Content Security Policy)",
                    blocked_url
                ));
            }
            self.emit_failed(&blocked_url, "blocked by Content Security Policy");
        }
        is_allowed
    }

    /// Same as retrieve(), for what the document's policies have to allow (see csp.rs): None
    /// for what they don't, browsers don't load that.
    pub fn retrieve_for(
        &mut self,
        parent_url: &Url,
        url: &Url,
        mode: RequestMode,
        request: &Request,
    ) -> Result<Option<net::Asset>, MonolithError> {
        let url: Url = self.content_security.upgrade(url, request.destination);
        if !self.is_allowed(&url, request) {
            return Ok(None);
        }

        let asset = self.retrieve(parent_url, &url, mode)?;
        // Where it's been redirected to has to be allowed too
        if let Some((_, final_url, _, _)) = &asset
            && clean_url(final_url.clone()) != clean_url(url.clone())
            && !self.content_security.allows(
                request.destination,
                final_url,
                request.nonce,
                request.integrity,
                true,
            )
        {
            let blocked_url = clean_url(without_credentials(final_url)).to_string();
            if !self.options.silent {
                print_error_message(&format!(
                    "{} (blocked by Content Security Policy)",
                    blocked_url
                ));
            }
            self.emit_failed(&blocked_url, "blocked by Content Security Policy");
            return Ok(None);
        }
        if asset.is_some() {
            self.saved_content.data.insert(request.destination);
            if request.destination == Destination::Object {
                self.saved_content.data.insert(Destination::Frame);
            }
        }

        Ok(asset)
    }

    /// Same as retrieve_asset(), for what the document's policies have to allow.
    pub fn retrieve_asset_for(
        &mut self,
        parent_url: &Url,
        url: &Url,
        request: &Request,
    ) -> Result<net::Asset, MonolithError> {
        match self.retrieve_for(parent_url, url, RequestMode::NoCors, request)? {
            Some(asset) => Ok(asset),
            None => Err(MonolithError::Blocked(format!(
                "{} (blocked)",
                clean_url(without_credentials(url))
            ))),
        }
    }

    pub fn is_recording(&self) -> bool {
        self.options.output_format.is_warc()
    }

    /// Takes user name and password out of given URL, they go along with everything that gets
    /// retrieved from its origin from now on.
    pub fn take_credentials(&mut self, url: &Url) -> Url {
        self.credentials.take_from(url)
    }

    /// Adds credentials from another store, keeping newer ones for the same origin.
    pub fn add_credentials(&mut self, credentials: &Credentials) {
        self.credentials.extend_from(credentials);
    }

    /// Pins the origin that receives sensitive custom headers (`Authorization`, `Cookie`, `Host`),
    /// so saving a redirected URL does not grant those headers to the redirect destination.
    pub fn set_target_origin(&mut self, url: &Url) {
        self.target_origin = PageOrigin::of(url);
    }

    /// Makes links to other documents lead to files they get saved in: given the file this
    /// document gets saved in, and files of other documents by their URLs.
    pub fn link_files(&mut self, own_file: &Path, files: &[(Url, PathBuf)]) {
        let file_url = |path: &Path| {
            fs::canonicalize(path)
                .ok()
                .and_then(|path| Url::from_file_path(path).ok())
        };

        self.own_file = file_url(own_file);
        self.linked_files = files
            .iter()
            .filter_map(|(url, path)| {
                Some((
                    clean_url(without_credentials(url)).to_string(),
                    file_url(path)?,
                ))
            })
            .collect();
    }

    /// Where a link has to lead, if it's a link to some other document that gets saved.
    pub(crate) fn link_to(&self, url: &Url) -> Option<String> {
        let file = self
            .linked_files
            .get(clean_url(without_credentials(url)).as_str())?;
        let mut file = file.clone();
        file.set_fragment(url.fragment());

        match (&self.own_file, self.links_are_absolute) {
            (Some(own_file), false) => own_file.make_relative(&file),
            _ => Some(file.to_string()),
        }
    }

    /// Makes the session know what other sessions have recorded into the archive they write into,
    /// and the other way around: what's in there already doesn't get recorded again.
    pub fn share_records(&mut self, records: &Records) {
        self.recorded_urls = records.clone();
    }

    /// Makes the result get written as it's being made, into whatever given function provides
    /// once it's known what the document is called. Without it, the result is provided as is.
    pub fn set_destination(&mut self, open: OutputOpener) {
        self.destination = Some(open);
    }

    /// Gets the result somewhere to go, under given title. Whatever has been recorded so far
    /// goes there first.
    pub(crate) fn open_output(&mut self, title: Option<&str>) -> io::Result<()> {
        if self.output.is_some() {
            return Ok(());
        }
        self.output = Some(match self.destination.take() {
            Some(open) => Output::Stream(open(title)?),
            None => Output::Memory(vec![]),
        });

        if self.is_recording() {
            let mut warc =
                WarcStream::new(self.options.output_format == MonolithOutputFormat::WARCGZ);
            let count = self
                .cache
                .as_ref()
                .map_or(0, |cache| cache.exchange_count());
            for index in 0..count {
                if let Some(exchange) = self.cache.as_ref().and_then(|cache| cache.exchange(index))
                {
                    warc.add(&exchange);
                }
                let data = warc.take();
                self.write_output(&data);
            }
            let data = warc.take();
            self.write_output(&data);
            if let Some(cache) = self.cache.as_mut() {
                cache.clear_exchanges();
            }
            self.flush_output();
            self.warc = Some(warc);
        }

        Ok(())
    }

    /// Adds to the result, the first thing that fails to get written is what finish_output() reports.
    pub(crate) fn write_output(&mut self, data: &[u8]) {
        if self.output_error.is_some() || data.is_empty() {
            return;
        }
        if let Some(Err(error)) = self.output.as_mut().map(|output| output.write_all(data)) {
            self.output_error = Some(error);
        }
    }

    /// Makes what has been written so far show up wherever it's going.
    fn flush_output(&mut self) {
        if self.output_error.is_some() {
            return;
        }
        if let Some(Err(error)) = self.output.as_mut().map(|output| output.flush()) {
            self.output_error = Some(error);
        }
    }

    /// For writing into the result directly, put_output() has to give it back.
    pub(crate) fn take_output(&mut self, title: Option<&str>) -> io::Result<Output> {
        self.open_output(title)?;
        Ok(self.output.take().unwrap())
    }

    pub(crate) fn put_output(&mut self, output: Output) {
        self.output = Some(output);
    }

    /// Makes sure all of the result has been written, provides it if it had nowhere to go.
    pub(crate) fn finish_output(&mut self, title: Option<&str>) -> io::Result<Vec<u8>> {
        self.open_output(title)?;
        if let Some(error) = self.output_error.take() {
            return Err(error);
        }

        match self.output.take() {
            Some(Output::Memory(data)) => Ok(data),
            Some(Output::Stream(mut stream)) => {
                stream.flush()?;
                Ok(vec![])
            }
            None => Ok(vec![]),
        }
    }

    /// Keeps a record of how something was obtained, for formats that keep that.
    pub fn record_exchange(&mut self, exchange: Exchange) {
        if !self.is_recording() {
            return;
        }
        if !self.recorded_urls.insert(&exchange.url) {
            // It's in the archive already (another session may have put it there)
            return;
        }

        if let Some(warc) = self.warc.as_mut() {
            // The result has somewhere to go already, there's no need to keep it around
            warc.add(&exchange);
            let data = warc.take();
            self.write_output(&data);
            // Records are whole, and big enough to not be written any other way
            self.flush_output();
        } else {
            self.cache
                .get_or_insert_with(|| Cache::new(0, None))
                .add_exchange(exchange);
        }
    }

    /// Records something that has been obtained without asking a server for it.
    pub fn record_resource(&mut self, url: &Url, data: &[u8], media_type: &str, charset: &str) {
        let url = clean_url(url.clone()).to_string();
        if !self.is_recording() || self.has_exchange(&url) {
            return;
        }

        self.record_exchange(Exchange {
            body: data.to_vec(),
            content_type: match charset.is_empty() {
                true => media_type.to_string(),
                false => format!("{}; charset={}", media_type, charset),
            },
            date: Utc::now(),
            method: "GET".to_string(),
            url,
            ..Default::default()
        });
    }

    pub fn has_exchange(&self, url: &str) -> bool {
        self.recorded_urls.contains(url)
    }

    pub fn cache(&self) -> Option<&Cache> {
        self.cache.as_ref()
    }

    /// Makes the session retrieve assets from the given MHTML archive, instead of the network or filesystem.
    pub fn load_archive(&mut self, archive: MhtmlArchive) {
        self.archive = Some(archive);
    }

    pub fn has_archive(&self) -> bool {
        self.archive.is_some() || self.is_offline
    }

    /// Makes the session take everything from given archives (see read_archives()), and
    /// nothing from anywhere else: targets are URLs of pages in them.
    pub fn use_archives(&mut self, archives: &[Arc<Vec<u8>>]) {
        self.source_archives = archives.to_vec();
        self.go_offline();
    }

    pub fn uses_archives(&self) -> bool {
        !self.source_archives.is_empty()
    }

    /// Keeps the session from going online: what it needs has to be in the cache already.
    pub fn go_offline(&mut self) {
        self.is_offline = true;
    }

    pub fn log_asset_url(&mut self, url: &Url) {
        self.log_asset_url_as(url, RequestMode::NoCors);
    }

    /// Same as log_asset_url(), for assets that get requested in given mode (see cors.rs).
    pub fn log_asset_url_as(&mut self, url: &Url, mode: RequestMode) {
        if !self.asset_urls.contains(&url.as_str().to_string()) {
            self.asset_urls.push(url.as_str().to_string());
        }
        if mode != RequestMode::NoCors {
            self.asset_modes.insert(url.as_str().to_string(), mode);
        }
    }

    /// How a logged asset gets requested.
    pub(crate) fn asset_mode(&self, url: &str) -> RequestMode {
        self.asset_modes
            .get(url)
            .copied()
            .unwrap_or(RequestMode::NoCors)
    }

    /// Downloads every asset the walk is about to request on a thread pool and puts
    /// the results into the cache. A no-op without a cache, with fewer than 2 threads,
    /// for non-HTML output (MHTML handles assets differently, see css.rs), or with an MHTML archive loaded
    /// (everything is already in there).
    pub fn prefetch_assets(&mut self, document_url: &Url, document: &Handle) {
        if self.should_stop()
            || self.options.threads < 2
            || self.options.output_format == MonolithOutputFormat::MHTML
            || self.cache.is_none()
            || self.archive.is_some()
            || self.is_offline
        {
            return;
        }

        let cache = self.cache.as_ref().unwrap();
        let (entries, learned) = net::prefetch_assets_with_credentials(
            net::Requester {
                #[cfg(feature = "http")]
                client: &self.client,
                fetcher: self.fetcher.as_deref(),
                cookies: self.cookies.as_deref(),
                credentials: &self.credentials,
                cors: None,
                target_origin: self.target_origin.as_ref().or(self.page_origin.as_ref()),
                cancel: self.cancel.as_ref(),
                size_tracker: Some(&self.size_tracker),
                observer: self.observer.as_ref(),
            },
            &self.options,
            document_url,
            document,
            self.page_origin.as_ref(),
            self.prefetch_progress.as_deref(),
            |key| cache.contains_key(key),
        );
        if !learned.is_empty() {
            self.credentials.extend_from(&learned);
        }

        for entry in entries {
            if let Some(cache) = self.cache.as_mut() {
                cache.set_with_final_url(
                    &entry.key,
                    &entry.data,
                    entry.media_type,
                    entry.charset,
                    entry.final_url,
                );
                cache.set_policy(&entry.key, entry.policy);
            }
            for exchange in entry.exchanges {
                self.record_exchange(exchange);
            }
        }
    }

    pub fn retrieve_asset(
        &mut self,
        parent_url: &Url,
        url: &Url,
    ) -> Result<(Vec<u8>, Url, String, String), MonolithError> {
        match self.retrieve(parent_url, url, RequestMode::NoCors)? {
            Some(asset) => Ok(asset),
            // Only CORS requests get blocked
            None => Err(MonolithError::Blocked(format!(
                "{} (blocked by CORS)",
                clean_url(without_credentials(url))
            ))),
        }
    }

    /// Whether what gets retrieved has to be allowed by other origins (see cors.rs): only for
    /// documents that have an origin.
    pub(crate) fn checks_cors(&self) -> bool {
        self.page_origin.is_some()
    }

    /// Same as retrieve_asset(), for requests made in given mode: None for what the page isn't
    /// allowed to use (see cors.rs), browsers drop that.
    pub fn retrieve(
        &mut self,
        parent_url: &Url,
        url: &Url,
        mode: RequestMode,
    ) -> Result<Option<net::Asset>, MonolithError> {
        self.check_abort()?;

        // CORS is about origins, pages without one have nothing to check
        let cors: Option<CorsRequest> = match (mode, &self.page_origin) {
            (RequestMode::Cors { with_credentials }, Some(origin)) => Some(CorsRequest {
                origin: origin.clone(),
                with_credentials,
            }),
            _ => None,
        };
        // Credentials only ever go along with requests, never with URLs
        let url: &Url = &self.credentials.take_from(url);
        let parent_url: &Url = &without_credentials(parent_url);
        let cache_key: String = clean_url(url.clone()).as_str().to_string();
        let cors_suffix: String = cors
            .as_ref()
            .map(CorsRequest::cache_key_suffix)
            .unwrap_or_default();
        let effective_origin = self
            .target_origin
            .as_ref()
            .or(self.page_origin.as_ref())
            .cloned()
            .or_else(|| PageOrigin::of(parent_url));
        let sends_credentials = cors
            .as_ref()
            .is_none_or(|cors| cors.sends_credentials_to(url));
        let request_headers_suffix = net::scoped_headers_cache_key_suffix(
            &self.options,
            effective_origin.as_ref(),
            url,
            sends_credentials,
        );
        let identity_key: String =
            self.credentials.cache_key(url) + &cors_suffix + request_headers_suffix;

        if url.scheme() == "data" {
            let (media_type, charset, data) = parse_data_url(url);
            if parent_url == url {
                if let Some(limit) = self.options.max_asset_size
                    && data.len() as u64 > limit
                {
                    let reason = format!("exceeds {} byte limit", limit);
                    if !self.options.silent {
                        print_error_message(&format!("{} ({})", cache_key, reason));
                    }
                    self.emit_failed(&cache_key, reason);

                    return Err(MonolithError::SizeLimitExceeded {
                        url: cache_key,
                        limit,
                    });
                }
                if let Err(error) = self.account_bytes(data.len() as u64, &cache_key) {
                    let reason = match &error {
                        MonolithError::SizeLimitExceeded { limit, .. } => {
                            format!("exceeds {} byte limit", limit)
                        }
                        other => other.to_string(),
                    };
                    if !self.options.silent {
                        print_error_message(&format!("{} ({})", cache_key, reason));
                    }
                    self.emit_failed(&cache_key, reason);

                    return Err(error);
                }
            }
            Ok(Some((data, url.clone(), media_type, charset)))
        } else if let Some(archive) = &self.archive {
            // Documents that come from MHTML archives get assets from the archive, never from the network or filesystem
            let asset = archive.get(url).map(|asset| {
                (
                    asset.data.clone(),
                    asset.url.clone().unwrap_or_else(|| url.clone()),
                    asset.media_type.clone(),
                    asset.charset.clone(),
                )
            });
            // What other origins allowed is known only for what has been received over HTTP
            let is_blocked = match (cors.as_ref(), archive.get(url)) {
                (Some(cors), Some(archived)) => {
                    archived.response_headers.as_ref().is_some_and(|headers| {
                        !cors.allows_recorded(archived.url.as_ref().unwrap_or(url), headers)
                    })
                }
                _ => false,
            };

            match asset {
                Some(_) if is_blocked => {
                    if !self.options.silent {
                        print_error_message(&format!("{} (blocked by CORS)", cache_key));
                    }
                    self.emit_failed(&cache_key, "blocked by CORS");

                    Ok(None)
                }
                Some(asset) if net::is_domain_allowed(url, &self.options) => {
                    if !self.options.silent {
                        print_info_message(&cache_key);
                    }
                    self.emit(MonolithEvent::Fetched {
                        url: cache_key,
                        final_url: clean_url(without_credentials(&asset.1)).to_string(),
                        bytes: asset.0.len(),
                    });
                    self.record_resource(&asset.1, &asset.0, &asset.2, &asset.3);

                    Ok(Some(asset))
                }
                Some(_) => {
                    self.emit_failed(&cache_key, "domain not allowed");
                    Err(MonolithError::Blocked(format!(
                        "{} (domain not allowed)",
                        cache_key
                    )))
                }
                None => {
                    if !self.options.silent {
                        print_error_message(&format!("{} (not found in archive)", cache_key));
                    }
                    self.emit_failed(&cache_key, "not found in archive");

                    Err(MonolithError::Archive(format!(
                        "{} (not found in archive)",
                        cache_key
                    )))
                }
            }
        } else if url.scheme() == "file" && !self.is_offline {
            // Check if parent_url is also a file:// URL (if not, then we don't embed the asset)
            if parent_url.scheme() != "file" {
                if !self.options.silent {
                    print_error_message(&format!("{} (security error)", cache_key));
                }
                self.emit_failed(&cache_key, "security error");

                return Err(MonolithError::Blocked(format!(
                    "{} (security error)",
                    cache_key
                )));
            }

            // Files outside of the page's directory aren't the page's own (the way Firefox has it)
            if let Some(cors) = cors.as_ref()
                && !cors.origin.is_same_origin(url)
            {
                if !self.options.silent {
                    print_error_message(&format!("{} (blocked by CORS)", cache_key));
                }
                self.emit_failed(&cache_key, "blocked by CORS");

                return Ok(None);
            }

            let Ok(path_buf) = url.to_file_path() else {
                return Err(MonolithError::InvalidInput(format!(
                    "invalid file URL \"{}\"",
                    cache_key
                )));
            };
            let path: &Path = path_buf.as_path();
            if path.exists() {
                if path.is_dir() {
                    if !self.options.silent {
                        print_error_message(&format!("{} (is a directory)", cache_key));
                    }
                    self.emit_failed(&cache_key, "is a directory");

                    Err(MonolithError::InvalidInput(format!(
                        "{} (is a directory)",
                        cache_key
                    )))
                } else {
                    self.emit(MonolithEvent::Fetching {
                        url: cache_key.clone(),
                    });

                    // Metadata provides an early fast-path; actual bytes are enforced while reading
                    if let Some(limit) = self.options.max_asset_size
                        && let Ok(metadata) = fs::metadata(path)
                        && metadata.len() > limit
                    {
                        let reason = format!("exceeds {} byte limit", limit);
                        if !self.options.silent {
                            print_error_message(&format!("{} ({})", cache_key, reason));
                        }
                        self.emit_failed(&cache_key, reason);

                        return Err(MonolithError::SizeLimitExceeded {
                            url: cache_key,
                            limit,
                        });
                    }

                    let mut file = fs::File::open(path)?;
                    let mut file_blob: Vec<u8> = Vec::new();
                    let mut buf = [0u8; 16 * 1024];
                    loop {
                        if self.is_cancelled() {
                            return Err(MonolithError::Cancelled);
                        }
                        let read = match file.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => n,
                            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                            Err(error) => {
                                if !self.options.silent {
                                    print_error_message(&format!("{} ({})", cache_key, error));
                                }
                                self.emit_failed(&cache_key, error.to_string());
                                return Err(MonolithError::Io(error));
                            }
                        };
                        if let Some(limit) = self.options.max_asset_size
                            && (file_blob.len() + read) as u64 > limit
                        {
                            let reason = format!("exceeds {} byte limit", limit);
                            if !self.options.silent {
                                print_error_message(&format!("{} ({})", cache_key, reason));
                            }
                            self.emit_failed(&cache_key, reason);

                            return Err(MonolithError::SizeLimitExceeded {
                                url: cache_key,
                                limit,
                            });
                        }
                        if let Err(error) = self.account_bytes(read as u64, &cache_key) {
                            let reason = match &error {
                                MonolithError::SizeLimitExceeded { limit, .. } => {
                                    format!("exceeds {} byte limit", limit)
                                }
                                other => other.to_string(),
                            };
                            if !self.options.silent {
                                print_error_message(&format!("{} ({})", cache_key, reason));
                            }
                            self.emit_failed(&cache_key, reason);

                            return Err(error);
                        }
                        file_blob.extend_from_slice(&buf[..read]);
                    }
                    if !self.options.silent {
                        print_info_message(&cache_key.to_string());
                    }
                    self.emit(MonolithEvent::Fetched {
                        url: cache_key.clone(),
                        final_url: cache_key,
                        bytes: file_blob.len(),
                    });
                    let media_type = detect_media_type(&file_blob, url);
                    // Targets get recorded for what's in them, they may be archives
                    if parent_url != url {
                        self.record_resource(url, &file_blob, &media_type, "");
                    }

                    Ok(Some((file_blob, url.clone(), media_type, "".to_string())))
                }
            } else {
                if !self.options.silent {
                    print_error_message(&format!("{} (file not found)", url));
                }
                self.emit_failed(&cache_key, "file not found");

                Err(MonolithError::Io(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("{} (file not found)", url),
                )))
            }
        } else if !net::is_domain_allowed(url, &self.options) {
            self.emit_failed(&cache_key, "domain not allowed");
            Err(MonolithError::Blocked(format!(
                "{} (domain not allowed)",
                cache_key
            )))
        } else if let Some(cors) = cors.as_ref()
            && (self.is_captured || self.is_offline)
            && let Some((data, media_type, charset, final_url)) =
                self.cache.as_ref().and_then(|cache| {
                    cache
                        .get_with_final_url(&self.credentials.cache_key(url))
                        .ok()
                })
        {
            // What's been captured or archived is what was received, along with what it was
            // received with
            let is_blocked = self
                .recorded_headers
                .get(&cache_key)
                .is_some_and(|(final_url, headers)| !cors.allows_recorded(final_url, headers));
            if is_blocked {
                if !self.options.silent {
                    print_error_message(&format!("{} (blocked by CORS)", cache_key));
                }
                self.emit_failed(&cache_key, "blocked by CORS");

                return Ok(None);
            }
            let final_url = final_url
                .and_then(|final_url| Url::parse(&final_url).ok())
                .unwrap_or_else(|| url.clone());

            Ok(Some((data, final_url, media_type, charset)))
        } else if let Some((data, media_type, charset, final_url)) = self
            .cache
            .as_ref()
            .filter(|cache| cache.contains_key(&identity_key))
            .and_then(|cache| cache.get_with_final_url(&identity_key).ok())
        {
            // URL is in cache, we get and return it
            let final_url = final_url
                .and_then(|final_url| Url::parse(&final_url).ok())
                .unwrap_or_else(|| url.clone());

            Ok(Some((data, final_url, media_type, charset)))
        } else if self.is_offline {
            if !self.options.silent {
                print_error_message(&format!("{} (not found in archive)", cache_key));
            }
            self.emit_failed(&cache_key, "not found in archive");

            Err(MonolithError::Archive(format!(
                "{} (not found in archive)",
                cache_key
            )))
        } else {
            let mut exchanges: Vec<Exchange> = vec![];
            let mut learned = Credentials::default();
            let is_recording = self.is_recording();
            let result = net::fetch_cors_asset_with_credentials(
                &net::Requester {
                    #[cfg(feature = "http")]
                    client: &self.client,
                    fetcher: self.fetcher.as_deref(),
                    cookies: self.cookies.as_deref(),
                    credentials: &self.credentials,
                    cors: cors.as_ref(),
                    target_origin: self.target_origin.as_ref().or(self.page_origin.as_ref()),
                    cancel: self.cancel.as_ref(),
                    size_tracker: Some(&self.size_tracker),
                    observer: self.observer.as_ref(),
                },
                &self.options,
                parent_url,
                url,
                is_recording.then_some(&mut exchanges),
                &mut learned,
            );
            for exchange in exchanges {
                self.record_exchange(exchange);
            }
            let ((data, response_url, media_type, charset), policy) = match result {
                Ok(Some(asset)) => asset,
                Ok(None) => {
                    self.record_failed_asset(&cache_key, "blocked by CORS");
                    return Ok(None);
                }
                Err(error) => {
                    if !matches!(error, MonolithError::Cancelled) {
                        let reason = match &error {
                            MonolithError::HttpStatus { status, .. } => {
                                format!("HTTP {}", status)
                            }
                            MonolithError::SizeLimitExceeded { limit, .. } => {
                                format!("exceeds {} byte limit", limit)
                            }
                            other => other.to_string(),
                        };
                        self.record_failed_asset(&cache_key, reason);
                    }
                    return Err(error);
                }
            };
            if !learned.is_empty() {
                self.credentials.extend_from(&learned);
            }
            if let Some(policy) = &policy {
                self.received_policies.insert(
                    clean_url(without_credentials(&response_url)).to_string(),
                    policy.clone(),
                );
            }

            // Add retrieved resource to cache
            if let Some(cache) = self.cache.as_mut() {
                let response_sends_credentials = cors
                    .as_ref()
                    .is_none_or(|cors| cors.sends_credentials_to(&response_url));
                let response_headers_suffix = net::scoped_headers_cache_key_suffix(
                    &self.options,
                    effective_origin.as_ref(),
                    &response_url,
                    response_sends_credentials,
                );
                let new_cache_key: String = self.credentials.cache_key(&response_url)
                    + &cors_suffix
                    + response_headers_suffix;
                let final_url: String = clean_url(without_credentials(&response_url)).to_string();
                // What was asked for is worth keeping along with where it ended up
                if new_cache_key != identity_key {
                    cache.set_with_final_url(
                        &identity_key,
                        &data,
                        media_type.clone(),
                        charset.clone(),
                        Some(final_url.clone()),
                    );
                    cache.set_policy(&identity_key, policy.clone());
                }
                cache.set_policy(&new_cache_key, policy);
                cache.set_with_final_url(
                    &new_cache_key,
                    &data,
                    media_type.clone(),
                    charset.clone(),
                    Some(final_url),
                );
            }

            Ok(Some((data, response_url, media_type, charset)))
        }
    }
}
