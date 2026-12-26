use std::fs::{self, OpenOptions};
use std::io::{self, BufWriter, Error as IoError, Read, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

#[cfg(feature = "gui")]
use clap::CommandFactory;
use clap::Parser;
use tempfile::{Builder, NamedTempFile};

use crate::config;

#[cfg(feature = "browser")]
use monolith::browser;
use monolith::cache::Cache;
use monolith::cookies::{Cookie, parse_cookie_file_contents};
use monolith::core::{
    DEFAULT_TARGET_CONCURRENCY, MonolithOptions, MonolithOutputFormat, create_monolithic_document,
    create_monolithic_document_from_data, create_output_file, format_output_path,
    output_file_pattern, parse_target, print_error_message, probe_target, read_archives,
    run_parallel_by_host, scaled_session_threads, target_host_key, untitled_name,
};
use monolith::net::{Credentials, parse_header};
use monolith::session::{Records, Session};
use url::Url;

const ASCII: &str = " \
 _____    _____________   __________     ___________________    ___
|     \\  /             \\ |          |   |                   |  |   |
|      \\/       __      \\|    __    |   |    ___     ___    |__|   |
|              |  |          |  |   |   |   |   |   |   |          |
|   |\\    /|   |__|          |__|   |___|   |   |   |   |    __    |
|   | \\__/ |          |\\                    |   |   |   |   |  |   |
|___|      |__________| \\___________________|   |___|   |___|  |___|
";
const CACHE_ASSET_FILE_SIZE_THRESHOLD: usize = 1024 * 10; // Minimum file size for on-disk caching (in bytes)
const INTERRUPTED_EXIT_CODE: i32 = 130; // What shells report for programs ended with Ctrl+C
const DEFAULT_NETWORK_TIMEOUT: u64 = 120; // Maximum time to retrieve each remote asset (in seconds)
const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (X11; Ubuntu; Linux x86_64; rv:135.0) Gecko/20100101 Firefox/135.0";

#[derive(Parser)]
#[command(name = env!("CARGO_PKG_NAME"))]
#[command(version)] // Read version from Cargo.toml
#[command(about = ASCII.to_owned() + "\n" + env!("CARGO_PKG_NAME") + " " + env!("CARGO_PKG_VERSION") + "\n\n" + env!("CARGO_PKG_DESCRIPTION"), long_about = None)]
struct Cli {
    /// Take everything from given archive (WARC, HAR, MHTML, WebArchive), never going online:
    /// targets are URLs of pages in it; can be given more than once
    #[arg(short = 'a', long = "archive", value_name = "crawl.warc")]
    archives: Vec<String>,

    /// Set custom base URL
    #[arg(short, long, value_name = "http://localhost/")]
    base_url: Option<String>,

    /// Let a browser render the page first, it runs on its own, with a clean temporary profile
    #[arg(short = 'B', long)]
    browser: bool,

    /// Read default options from given config file (use "" or /dev/null to ignore defaults)
    #[arg(short = 'c', long, value_name = "monolith.conf")]
    config: Option<String>,

    /// Specify cookie file
    #[arg(short = 'C', long, value_name = "cookies.txt")]
    cookie_file: Option<String>,

    /// Forbid retrieving assets from specified domains, see --whitelist
    #[arg(short = 'd', long = "domain", value_name = "example.com")]
    domains: Vec<String>,

    /// Ignore network errors
    #[arg(short = 'e', long)]
    ignore_errors: bool,

    /// Enforce custom charset
    #[arg(short = 'E', long, value_name = "UTF-8")]
    encoding: Option<String>,

    /// Set output format: HTML (default), MHTML, WARC, or WARCGZ (WARC compressed record by record)
    #[arg(short = 'F', long, value_name = "HTML")]
    output_format: Option<MonolithOutputFormat>,

    /// Remove fonts
    #[arg(short = 'f', long)]
    remove_fonts: bool,

    /// Send custom HTTP header (e.g. "Accept-Language: en-US"); can be given more than once;
    /// Authorization, Cookie, and Host are only sent to the target's origin (Host is not
    /// supported with -B)
    #[arg(short = 'H', long = "header", value_name = "Name: Value")]
    headers: Vec<String>,

    /// Remove images
    #[arg(short = 'i', long)]
    remove_images: bool,

    /// Cut off document from the Internet
    #[arg(short = 'I', long)]
    isolate: bool,

    /// Remove JavaScript from the document, pages still get to run it in the browser with -B
    #[arg(short = 'j', long)]
    remove_js: bool,

    /// Allow invalid X.509 (TLS) certificates
    #[arg(short = 'k', long)]
    insecure: bool,

    /// Rewrite links between saved pages so they point to each other (multi-target HTML/MHTML)
    #[arg(short = 'l', long)]
    interlink: bool,

    /// Replace NOSCRIPT elements with their contents
    #[arg(short = 'n', long)]
    unwrap_noscript: bool,

    /// File to write to, use - for STDOUT; %title%, %url%, %timestamp% and %extension% get
    /// replaced; directories (ending with a slash, or with no file extension) get files named
    /// %title%.%extension% [default: %title%.%extension%]
    #[arg(short, long, value_name = "result.html")]
    output: Option<String>,

    /// Keep only audio/video sources of this MIME type when available
    #[arg(short, long, value_name = "video/mp4")]
    prefer_media_type: Option<String>,

    /// Suppress verbosity
    #[arg(short, long)]
    quiet: bool,

    /// Remove elements from the document, e.g. "audio,video" or "main div iframe"
    #[arg(short = 'r', long = "remove", value_name = "selector")]
    remove_elements: Vec<String>,

    /// Save a simplified version of the page, just the article and nothing around it
    #[arg(short = 'S', long)]
    simplify: bool,

    /// Remove styles
    #[arg(short = 's', long)]
    remove_styles: bool,

    /// Adjust network request timeout
    #[arg(short, long, value_name = "60")]
    timeout: Option<u64>,

    /// Set custom User-Agent string
    #[arg(short, long, value_name = "Firefox")]
    user_agent: Option<String>,

    /// Wipe elements, e.g. "a" turns links into text, "img,iframe" leaves them without sources
    #[arg(short = 'w', long = "wipe", value_name = "selector")]
    wipe_elements: Vec<String>,

    /// Only retrieve assets from domains specified with --domain
    #[arg(short = 'W', long)]
    whitelist: bool,

    /// URLs or file paths, use - for STDIN
    #[cfg_attr(not(feature = "gui"), arg(required = true))]
    #[arg(value_name = "TARGETS")]
    targets: Vec<String>,
}

const DEFAULT_OUTPUT: &str = "%title%.%extension%";

/// Whether Ctrl+C has been pressed: what fails after that fails because of it, and it's up to
/// what handles it to clean up and exit.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Exits with given code, unless interrupted (the interruption gets to exit the way it does).
fn exit_with(code: i32) -> ! {
    if INTERRUPTED.load(Ordering::SeqCst) {
        loop {
            thread::park();
        }
    }
    process::exit(code);
}

/// Whether results are meant to go to STDOUT, rather than into files.
fn is_stdout(destination: &str) -> bool {
    destination.is_empty() || destination == "-"
}

/// Creates the file for a document to be saved in, named after it (never replacing anything).
/// Provides the file, and where it is.
fn create_file(
    destination: &str,
    name: &str,
    url: Option<&Url>,
    format: MonolithOutputFormat,
) -> Result<(fs::File, String), IoError> {
    // Nothing gets replaced, files that would be get saved under names of their own, and
    // directories that aren't there get created
    create_output_file(&format_output_path(destination, name, url, format))
}

/// What a file gets named after: the document's title, or its URL if it has none.
fn name_of(title: Option<&str>, url: Option<&Url>) -> String {
    match title.filter(|title| !title.trim().is_empty()) {
        Some(title) => title.to_string(),
        None => url.map_or("Untitled".to_string(), untitled_name),
    }
}

/// Output that several sessions write into, one after another.
#[derive(Clone, Default)]
struct SharedOutput(Arc<Mutex<Option<Box<dyn Write + Send>>>>);

impl SharedOutput {
    fn is_open(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }
}

impl Write for SharedOutput {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self.0.lock().unwrap().as_mut() {
            Some(output) => output.write(buf),
            None => Ok(buf.len()),
        }
    }

    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        match self.0.lock().unwrap().as_mut() {
            Some(output) => output.write_all(buf),
            None => Ok(()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.0.lock().unwrap().as_mut() {
            Some(output) => output.flush(),
            None => Ok(()),
        }
    }
}

/// In-memory buffer shared with a session's destination callback so parallel WARC targets can
/// build complete records independently before appending atomically to the shared archive.
#[derive(Clone, Default)]
struct MemoryBuffer(Arc<Mutex<Vec<u8>>>);

impl Write for MemoryBuffer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A document to be saved, and the file it's going into.
struct Claim {
    /// What was given
    target: String,
    /// Where it has turned out to be (none for STDIN)
    url: Option<Url>,
    /// Where it was said to be, if that's different from where it's turned out to be
    original_url: Option<Url>,
    /// Credentials for HTTP authentication, given along with the target or learned from redirects
    credentials: Credentials,
    /// What it is, as who: the same page can be something else for someone who's logged in
    identity: Option<String>,
    path: String,
}

fn read_stdin() -> Vec<u8> {
    let mut buffer: Vec<u8> = vec![];

    match io::stdin().lock().read_to_end(&mut buffer) {
        Ok(_) => buffer,
        Err(_) => buffer,
    }
}

pub(crate) fn run() {
    #[cfg(target_os = "macos")]
    let cli = {
        let mut args = std::env::args_os();
        let program = args.next();
        let filtered = args.filter(|arg| arg.to_str().is_none_or(|s| !s.starts_with("-psn_")));
        Cli::parse_from(program.into_iter().chain(filtered))
    };
    #[cfg(not(target_os = "macos"))]
    let cli = Cli::parse();

    #[cfg(feature = "gui")]
    if cli.targets.is_empty() && !crate::has_display() {
        Cli::command()
            .error(
                clap::error::ErrorKind::MissingRequiredArgument,
                "the following required arguments were not provided:\n  <TARGETS>...",
            )
            .exit();
    }

    let loaded = match &cli.config {
        Some(path) => config::load_from(path),
        None => config::load_default(),
    };
    let mut cfg = match loaded {
        Ok(cfg) => cfg,
        Err(error) => {
            if !cli.quiet {
                print_error_message(&format!("Error: {}", error));
            }
            process::exit(1);
        }
    };

    let merge_list = |target: &mut Option<Vec<String>>, extra: Vec<String>| {
        if !extra.is_empty() {
            target.get_or_insert_with(Vec::new).extend(extra);
        }
    };
    if cli.base_url.is_some() {
        cfg.base_url = cli.base_url;
    }
    if cli.browser {
        cfg.browser = Some(true);
    }
    if cli.cookie_file.is_some() {
        cfg.cookie_file = cli.cookie_file;
    }
    merge_list(&mut cfg.domains, cli.domains);
    if cli.encoding.is_some() {
        cfg.encoding = cli.encoding;
    }
    if cli.output_format.is_some() {
        cfg.output_format = cli.output_format;
    }
    merge_list(&mut cfg.headers, cli.headers);
    if cli.ignore_errors {
        cfg.ignore_errors = Some(true);
    }
    if cli.insecure {
        cfg.insecure = Some(true);
    }
    if cli.interlink {
        cfg.interlink = Some(true);
    }
    if cli.isolate {
        cfg.isolate = Some(true);
    }
    if cli.output.is_some() {
        cfg.output = cli.output;
    }
    if cli.prefer_media_type.is_some() {
        cfg.prefer_media_type = cli.prefer_media_type;
    }
    if cli.quiet {
        cfg.quiet = Some(true);
    }
    merge_list(&mut cfg.remove_elements, cli.remove_elements);
    if cli.remove_fonts {
        cfg.remove_fonts = Some(true);
    }
    if cli.remove_images {
        cfg.remove_images = Some(true);
    }
    if cli.remove_js {
        cfg.remove_js = Some(true);
    }
    if cli.remove_styles {
        cfg.remove_styles = Some(true);
    }
    if cli.simplify {
        cfg.simplify = Some(true);
    }
    if cli.timeout.is_some() {
        cfg.timeout = cli.timeout;
    }
    if cli.unwrap_noscript {
        cfg.unwrap_noscript = Some(true);
    }
    if cli.user_agent.is_some() {
        cfg.user_agent = cli.user_agent;
    }
    if cli.whitelist {
        cfg.whitelist = Some(true);
    }
    merge_list(&mut cfg.wipe_elements, cli.wipe_elements);

    #[cfg(feature = "gui")]
    if cli.targets.is_empty() {
        crate::run_gui(cfg, cli.archives);
        return;
    }

    let cookie_file_path;
    let mut exit_code = 0;
    let mut options: MonolithOptions = MonolithOptions::default();
    let destination;
    let browser_enabled = cfg.browser.unwrap_or(false);
    let interlink = cfg.interlink.unwrap_or(false);

    // Process the command
    {
        #[cfg(feature = "browser")]
        {
            options.browser = browser_enabled;
            options.browser_user_agent = cfg.user_agent.clone();
            cfg.apply_browser_options(&mut options);
        }
        options.base_url = cfg.base_url;
        options.encoding = cfg.encoding;
        if let Some(domains) = cfg.domains
            && !domains.is_empty()
        {
            options.domains = Some(domains);
        }
        options.whitelist_domains = cfg.whitelist.unwrap_or(false);
        options.ignore_errors = cfg.ignore_errors.unwrap_or(false);
        options.insecure = cfg.insecure.unwrap_or(false);
        options.isolate = cfg.isolate.unwrap_or(false);
        options.prefer_media_type = cfg.prefer_media_type;
        options.remove_styles = cfg.remove_styles.unwrap_or(false);
        options.remove_fonts = cfg.remove_fonts.unwrap_or(false);
        options.remove_images = cfg.remove_images.unwrap_or(false);
        options.remove_js = cfg.remove_js.unwrap_or(false);
        options.output_format = cfg.output_format.unwrap_or_default();
        options.simplify = cfg.simplify.unwrap_or(false);
        options.remove_elements = cfg.remove_elements.unwrap_or_default();
        options.wipe_elements = cfg.wipe_elements.unwrap_or_default();
        options.silent = cfg.quiet.unwrap_or(false);
        options.timeout = cfg.timeout.unwrap_or(DEFAULT_NETWORK_TIMEOUT);
        options.threads = 30;
        options.unwrap_noscript = cfg.unwrap_noscript.unwrap_or(false);
        if cfg.user_agent.is_none() {
            options.user_agent = Some(DEFAULT_USER_AGENT.to_string());
        } else {
            options.user_agent = cfg.user_agent;
        }

        cookie_file_path = cfg.cookie_file;
        destination = cfg.output;
    }
    let raw_headers = cfg.headers.unwrap_or_default();

    // Set up cache (attempt to create temporary file)
    let temp_cache_file: Option<NamedTempFile> = Builder::new().prefix("monolith-").tempfile().ok();
    let cache = Some(Cache::new(
        CACHE_ASSET_FILE_SIZE_THRESHOLD,
        temp_cache_file
            .as_ref()
            .map(|temp_cache_file| temp_cache_file.path().display().to_string()),
    ));

    // Clean up if interrupted, none of what's been retrieved is supposed to stay behind
    let cache_file_path = temp_cache_file
        .as_ref()
        .map(|file| file.path().to_path_buf());
    let _ = ctrlc::set_handler(move || {
        // Shutting the browser down makes whatever it's doing fail, that's not what to report
        INTERRUPTED.store(true, Ordering::SeqCst);
        #[cfg(feature = "browser")]
        browser::shut_down();
        if let Some(path) = &cache_file_path {
            let _ = fs::remove_file(path);
        }
        process::exit(INTERRUPTED_EXIT_CODE);
    });

    // Read and parse cookie file
    let mut cookies: Option<Vec<Cookie>> = None;
    if let Some(opt_cookie_file) = cookie_file_path.clone() {
        match fs::read_to_string(&opt_cookie_file) {
            Ok(str) => match parse_cookie_file_contents(&str) {
                Ok(parsed_cookies_from_file) => {
                    cookies = Some(parsed_cookies_from_file);
                }
                Err(_) => {
                    if !options.silent {
                        print_error_message(&format!(
                            "could not parse specified cookie file \"{}\"",
                            opt_cookie_file
                        ));
                    }
                    drop(temp_cache_file);
                    exit_with(1);
                }
            },
            Err(_) => {
                if !options.silent {
                    print_error_message(&format!(
                        "could not read specified cookie file \"{}\"",
                        opt_cookie_file
                    ));
                }
                drop(temp_cache_file);
                exit_with(1);
            }
        }
    }

    let silent = options.silent;
    let report = |target: &str, error: &dyn std::fmt::Display| {
        if !silent && !INTERRUPTED.load(Ordering::SeqCst) {
            match cli.targets.len() {
                1 => print_error_message(&format!("Error: {}", error)),
                _ => print_error_message(&format!("Error: {}: {}", target, error)),
            }
        }
    };
    let exit = |message: &str, temp_cache_file: Option<NamedTempFile>| -> ! {
        if !silent {
            print_error_message(&format!("Error: {}", message));
        }
        drop(temp_cache_file);
        exit_with(1);
    };

    // The option is always there, builds that can't do what it asks for say so
    if browser_enabled && cfg!(not(feature = "browser")) {
        exit(
            "this build of monolith has no browser support",
            temp_cache_file,
        );
    }
    if options.whitelist_domains && options.domains.is_none() {
        exit(
            "--whitelist requires at least one domain (via -d/--domain or domains in config)",
            temp_cache_file,
        );
    }
    for raw_header in &raw_headers {
        match parse_header(raw_header) {
            Ok(header) => options.headers.push(header),
            Err(error) => exit(&error, temp_cache_file),
        }
    }
    let stdin_count = cli.targets.iter().filter(|target| *target == "-").count();
    if browser_enabled && stdin_count > 0 {
        exit("browser can't be used with STDIN", temp_cache_file);
    }
    if stdin_count > 1 {
        exit("STDIN can only be read once", temp_cache_file);
    }

    // Archives are all there is to work with, if there are any
    let mut archives: Vec<Vec<u8>> = vec![];
    for path in &cli.archives {
        match fs::read(path) {
            Ok(data) => archives.push(data),
            Err(error) => exit(
                &format!("could not read archive {}: {}", path, error),
                temp_cache_file,
            ),
        }
    }
    let archives = match read_archives(archives) {
        Ok(archives) => archives,
        Err(error) => exit(&error.to_string(), temp_cache_file),
    };
    if !archives.is_empty() {
        if browser_enabled {
            exit(
                "browser would go online, archives are all there is with -a",
                temp_cache_file,
            );
        }
        if stdin_count > 0 {
            exit(
                "targets are URLs of pages in archives with -a, STDIN can't be one",
                temp_cache_file,
            );
        }
    }

    // Saving the same thing twice wouldn't do anything
    let mut targets: Vec<String> = vec![];
    for target in &cli.targets {
        let url = parse_target(target).ok();
        let is_known = |known: &String| match &url {
            Some(url) => parse_target(known).ok().as_ref() == Some(url),
            None => known == target,
        };
        if target == "-" || !targets.iter().any(is_known) {
            targets.push(target.clone());
        }
    }

    let output_format = options.output_format.clone();
    // Directories get files named the default way
    let destination = match destination {
        Some(destination) if !is_stdout(&destination) => {
            output_file_pattern(&destination, DEFAULT_OUTPUT)
        }
        Some(destination) => destination,
        None => DEFAULT_OUTPUT.to_string(),
    };
    let concurrency = targets.len().clamp(1, DEFAULT_TARGET_CONCURRENCY);
    options.threads = scaled_session_threads(options.threads, concurrency);
    let stdin_data: Option<Vec<u8>> = (stdin_count > 0).then(read_stdin);
    let new_session = || -> Result<Session, monolith::core::MonolithError> {
        let mut session = Session::new(cache.clone(), cookies.clone(), options.clone())?;
        if !archives.is_empty() {
            session.use_archives(&archives);
        }
        Ok(session)
    };
    let save = |session: Session, target: &str| match target {
        "-" => create_monolithic_document_from_data(
            session,
            stdin_data.clone().unwrap_or_default(),
            None,
            None,
        ),
        _ => create_monolithic_document(session, target.to_string()),
    };

    if targets.len() == 1 {
        let target = &targets[0];
        let output = SharedOutput::default();
        let records = Records::default();
        match new_session() {
            Ok(mut session) => {
                session.share_records(&records);
                let shared = output.clone();
                let destination = destination.clone();
                let output_format = output_format.clone();
                let url = (target != "-").then(|| parse_target(target).ok()).flatten();
                session.set_destination(Box::new(move |title| {
                    if !shared.is_open() {
                        let opened: Box<dyn Write + Send> = match is_stdout(&destination) {
                            true => Box::new(BufWriter::new(io::stdout())),
                            false => {
                                let name = name_of(title, url.as_ref());
                                let (file, _) =
                                    create_file(&destination, &name, url.as_ref(), output_format)?;
                                Box::new(BufWriter::new(file))
                            }
                        };
                        *shared.0.lock().unwrap() = Some(opened);
                    }
                    Ok(Box::new(shared) as Box<dyn Write + Send>)
                }));

                if let Err(error) = save(session, target) {
                    report(target, &error);
                    exit_code = 1;
                }
            }
            Err(error) => {
                report(target, &error);
                exit_code = 1;
            }
        }
    } else if output_format.is_warc() {
        // One archive for everything: targets fetch and serialize records in parallel (one per
        // hostname), then write in original target order so the archive is named after the first
        // document that makes it in and records never interleave
        let records = Records::default();
        let scheduled: Vec<(Option<String>, &String)> = targets
            .iter()
            .map(|target| (target_host_key(target), target))
            .collect();
        let built = run_parallel_by_host(scheduled, concurrency, |_, target| {
            let mut session = match new_session() {
                Ok(session) => session,
                Err(error) => {
                    report(target, &error);
                    return None;
                }
            };
            session.share_records(&records);
            let buffer = MemoryBuffer::default();
            let writer = buffer.clone();
            let captured_title: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            let title_slot = Arc::clone(&captured_title);
            session.set_destination(Box::new(move |title| {
                *title_slot.lock().unwrap() = title.map(str::to_string);
                Ok(Box::new(writer.clone()) as Box<dyn Write + Send>)
            }));

            if let Err(error) = save(session, target) {
                report(target, &error);
                return None;
            }

            let bytes = std::mem::take(&mut *buffer.0.lock().unwrap());
            let title = captured_title.lock().unwrap().take();
            Some((bytes, title))
        });

        let mut writer: Option<Box<dyn Write + Send>> = None;
        for (target, item) in targets.iter().zip(built) {
            let Some((bytes, title)) = item else {
                exit_code = 1;
                continue;
            };
            if bytes.is_empty() {
                continue;
            }
            if writer.is_none() {
                let url = (target != "-").then(|| parse_target(target).ok()).flatten();
                let opened: Result<Box<dyn Write + Send>, IoError> = match is_stdout(&destination) {
                    true => Ok(Box::new(BufWriter::new(io::stdout())) as Box<dyn Write + Send>),
                    false => {
                        let name = name_of(title.as_deref(), url.as_ref());
                        create_file(&destination, &name, url.as_ref(), output_format.clone()).map(
                            |(file, _)| Box::new(BufWriter::new(file)) as Box<dyn Write + Send>,
                        )
                    }
                };
                match opened {
                    Ok(opened) => writer = Some(opened),
                    Err(error) => {
                        report(target, &error);
                        exit_code = 1;
                        continue;
                    }
                }
            }
            if let Some(out) = writer.as_mut()
                && let Err(error) = out.write_all(&bytes).and_then(|_| out.flush())
            {
                report(target, &error);
                exit_code = 1;
            }
        }
    } else if is_stdout(&destination) {
        exit(
            "several documents can't all go to STDOUT, they can as WARC",
            temp_cache_file,
        );
    } else if !interlink {
        // Save all targets in a single parallel pass (one per hostname) without probing upfront
        let scheduled: Vec<(Option<String>, &String)> = targets
            .iter()
            .map(|target| (target_host_key(target), target))
            .collect();
        let failed = run_parallel_by_host(scheduled, concurrency, |_, target| {
            let mut session = match new_session() {
                Ok(session) => session,
                Err(error) => {
                    report(target, &error);
                    return true;
                }
            };
            let destination = destination.clone();
            let output_format = output_format.clone();
            let url = (target != "-").then(|| parse_target(target).ok()).flatten();
            session.set_destination(Box::new(move |title| {
                let name = name_of(title, url.as_ref());
                let (file, _) = create_file(&destination, &name, url.as_ref(), output_format)?;
                Ok(Box::new(BufWriter::new(file)) as Box<dyn Write + Send>)
            }));

            if let Err(error) = save(session, target) {
                report(target, &error);
                return true;
            }
            false
        });
        if failed.contains(&true) {
            exit_code = 1;
        }
    } else {
        // Pass 1: probe all targets in parallel (one per hostname), then claim output files in
        // deterministic order so documents know what files they link to are called
        let probe_items: Vec<(Option<String>, &String)> = targets
            .iter()
            .map(|target| (target_host_key(target), target))
            .collect();
        let probed_results =
            run_parallel_by_host(probe_items, concurrency, |_, target| {
                match target.as_str() {
                    "-" => Ok((None, None, None, Credentials::default())),
                    _ => new_session()
                        .and_then(|session| probe_target(session, target))
                        .map(|probed| {
                            let original_url =
                                parse_target(target).ok().filter(|url| *url != probed.url);
                            (
                                probed.title,
                                Some(probed.url),
                                original_url,
                                probed.credentials,
                            )
                        }),
                }
            });

        let mut claims: Vec<Claim> = vec![];
        for (target, probed) in targets.iter().zip(probed_results) {
            let (title, url, original_url, credentials) = match probed {
                Ok(probed) => probed,
                Err(error) => {
                    report(target, &error);
                    exit_code = 1;
                    continue;
                }
            };
            let mut identity = url.as_ref().map(|url| credentials.cache_key(url));
            if let (Some(id), Some(probed_url)) = (identity.as_mut(), url.as_ref()) {
                let has_scoped = options.headers.iter().any(|(name, _)| {
                    name.eq_ignore_ascii_case("authorization")
                        || name.eq_ignore_ascii_case("cookie")
                        || name.eq_ignore_ascii_case("host")
                });
                let effective_url = original_url.as_ref().unwrap_or(probed_url);
                if has_scoped
                    && matches!(effective_url.scheme(), "http" | "https")
                    && matches!(probed_url.scheme(), "http" | "https")
                    && effective_url.origin() == probed_url.origin()
                {
                    id.push_str(" [scoped-headers]");
                }
            }
            // Same document given twice (or redirected to) gets saved once
            if identity.is_some() && claims.iter().any(|claim| claim.identity == identity) {
                continue;
            }

            // Named after where it was said to be, the way it was given
            let given_url = parse_target(target).ok();
            match create_file(
                &destination,
                &name_of(title.as_deref(), url.as_ref()),
                given_url.as_ref(),
                output_format.clone(),
            ) {
                Ok((_, path)) => claims.push(Claim {
                    target: target.clone(),
                    url,
                    original_url,
                    credentials,
                    identity,
                    path,
                }),
                Err(error) => {
                    report(target, &error);
                    exit_code = 1;
                }
            }
        }

        let files: Vec<(Url, PathBuf)> = claims
            .iter()
            .flat_map(|claim| {
                [&claim.url, &claim.original_url]
                    .into_iter()
                    .flatten()
                    .map(|url| (url.clone(), PathBuf::from(&claim.path)))
            })
            .collect();
        let save_items: Vec<(Option<String>, &Claim)> = claims
            .iter()
            .map(|claim| {
                let host = claim
                    .url
                    .as_ref()
                    .filter(|url| matches!(url.scheme(), "http" | "https"))
                    .and_then(|url| url.host_str())
                    .map(|host| host.to_ascii_lowercase())
                    .or_else(|| target_host_key(&claim.target));
                (host, claim)
            })
            .collect();
        let failed = run_parallel_by_host(save_items, concurrency, |_, claim| {
            let mut session = match new_session() {
                Ok(session) => session,
                Err(error) => {
                    report(&claim.target, &error);
                    return true;
                }
            };
            // It gets saved from where it has turned out to be, as whoever it was asked for as
            session.add_credentials(&claim.credentials);
            if let Some(original_url) = &claim.original_url {
                session.set_target_origin(original_url);
            }
            session.link_files(Path::new(&claim.path), &files);
            let path = claim.path.clone();
            session.set_destination(Box::new(move |_| {
                let file = OpenOptions::new().write(true).truncate(true).open(&path)?;
                Ok(Box::new(BufWriter::new(file)) as Box<dyn Write + Send>)
            }));

            // Where it has turned out to be is where it gets saved from
            let target = claim
                .url
                .as_ref()
                .map_or(claim.target.clone(), |url| url.to_string());
            if let Err(error) = save(session, &target) {
                report(&claim.target, &error);
                return true;
            }
            false
        });
        if failed.contains(&true) {
            exit_code = 1;
        }
    }

    // TODO: bring this back
    // Clean up (shred database file)
    //cache.unwrap().destroy_database_file();

    // Exiting doesn't run destructors
    drop(temp_cache_file);

    exit_with(exit_code);
}
