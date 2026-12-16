#[cfg(feature = "browser")]
pub mod browser;
pub mod cache;
pub mod cookies;
pub mod core;
pub mod cors;
pub mod csp;
pub mod css;
pub mod har;
pub mod html;
pub mod js;
pub mod mhtml;
pub mod net;
pub mod replay;
pub mod session;
pub mod simple;
pub mod source_maps;
pub mod url;
pub mod warc;
pub mod webarchive;

#[cfg(feature = "browser")]
pub use crate::browser::ColorScheme;
pub use crate::cache::{Cache, CacheError, Exchange};
pub use crate::cookies::{Cookie, CookieFileContentsParseError, parse_cookie_file_contents};
pub use crate::core::{
    FailedAsset, HtmlInjection, HtmlInsertPosition, MonolithError, MonolithOptions,
    MonolithOutputFormat, ProbedTarget, SavedDocument, create_monolithic_document,
    create_monolithic_document_from_capture, create_monolithic_document_from_data,
    create_output_file, format_output_path, output_file_pattern, parse_target, probe_target,
    untitled_name,
};
pub use crate::net::{
    AssetKind, Credentials, DiscoveredAsset, FetchRequest, FetchResponse, Fetcher,
    PrefetchProgress, discover_css_assets, discover_html_assets, parse_header,
};
pub use crate::replay::{CapturedAsset, CapturedPage, HttpDetails, Redirect, SNAPSHOT_SCRIPT};
pub use crate::session::{EventObserver, MonolithEvent, OutputOpener, Records, Session};
