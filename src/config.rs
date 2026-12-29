use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::str::FromStr;

#[cfg(feature = "browser")]
use monolith::browser::ColorScheme;
#[cfg(feature = "browser")]
use monolith::core::MonolithOptions;
use monolith::core::MonolithOutputFormat;
use monolith::net::parse_header;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Config {
    pub(crate) base_url: Option<String>,
    #[cfg_attr(not(any(feature = "cli", feature = "browser")), allow(dead_code))]
    pub(crate) browser: Option<bool>,
    #[cfg_attr(not(feature = "browser"), allow(dead_code))]
    pub(crate) browser_color_scheme: Option<Option<ColorSchemeSetting>>,
    #[cfg_attr(not(feature = "browser"), allow(dead_code))]
    pub(crate) browser_disable_js: Option<bool>,
    #[cfg_attr(not(feature = "browser"), allow(dead_code))]
    pub(crate) browser_no_window: Option<bool>,
    #[cfg_attr(not(feature = "browser"), allow(dead_code))]
    pub(crate) browser_scroll_limit: Option<u32>,
    #[cfg_attr(not(feature = "browser"), allow(dead_code))]
    pub(crate) browser_unsafe_replay: Option<bool>,
    #[cfg_attr(not(feature = "browser"), allow(dead_code))]
    pub(crate) browser_viewport: Option<(u32, u32)>,
    #[cfg_attr(not(feature = "browser"), allow(dead_code))]
    pub(crate) browser_wait: Option<u64>,
    pub(crate) cookie_file: Option<String>,
    pub(crate) domains: Option<Vec<String>>,
    pub(crate) encoding: Option<String>,
    pub(crate) headers: Option<Vec<String>>,
    pub(crate) ignore_errors: Option<bool>,
    pub(crate) insecure: Option<bool>,
    pub(crate) interlink: Option<bool>,
    pub(crate) isolate: Option<bool>,
    pub(crate) output: Option<String>,
    pub(crate) output_format: Option<MonolithOutputFormat>,
    #[cfg_attr(not(feature = "cli"), allow(dead_code))]
    pub(crate) quiet: Option<bool>,
    pub(crate) remove_elements: Option<Vec<String>>,
    pub(crate) remove_fonts: Option<bool>,
    pub(crate) remove_images: Option<bool>,
    pub(crate) remove_js: Option<bool>,
    pub(crate) remove_styles: Option<bool>,
    pub(crate) simplify: Option<bool>,
    pub(crate) timeout: Option<u64>,
    pub(crate) unwrap_noscript: Option<bool>,
    pub(crate) user_agent: Option<String>,
    pub(crate) whitelist: Option<bool>,
    pub(crate) wipe_elements: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(feature = "browser"), allow(dead_code))]
pub(crate) enum ColorSchemeSetting {
    Light,
    Dark,
}

#[cfg(feature = "browser")]
impl Config {
    pub(crate) fn apply_browser_options(&self, options: &mut MonolithOptions) {
        if env::var_os("MONOLITH_BROWSER_COLOR_SCHEME").is_none()
            && let Some(scheme) = self.browser_color_scheme
        {
            options.browser_color_scheme = scheme.map(|value| match value {
                ColorSchemeSetting::Light => ColorScheme::Light,
                ColorSchemeSetting::Dark => ColorScheme::Dark,
            });
        }
        if env::var_os("MONOLITH_BROWSER_DISABLE_JS").is_none()
            && let Some(disable_js) = self.browser_disable_js
        {
            options.browser_disable_js = Some(disable_js);
        }
        if env::var_os("MONOLITH_BROWSER_NO_WINDOW").is_none()
            && let Some(no_window) = self.browser_no_window
        {
            options.browser_no_window = Some(no_window);
        }
        if env::var_os("MONOLITH_BROWSER_SCROLL_LIMIT").is_none()
            && let Some(scroll_limit) = self.browser_scroll_limit
        {
            options.browser_scroll_limit = Some(scroll_limit);
        }
        if env::var_os("MONOLITH_BROWSER_UNSAFE_REPLAY").is_none()
            && let Some(unsafe_replay) = self.browser_unsafe_replay
        {
            options.browser_unsafe_replay = Some(unsafe_replay);
        }
        if env::var_os("MONOLITH_BROWSER_VIEWPORT").is_none()
            && let Some(viewport) = self.browser_viewport
        {
            options.browser_viewport = Some(viewport);
        }
        if env::var_os("MONOLITH_BROWSER_WAIT").is_none()
            && let Some(wait) = self.browser_wait
        {
            options.browser_wait = Some(wait);
        }
    }
}

/// Default location of `monolith.conf`:
/// - Linux, BSD, macOS: `$XDG_CONFIG_HOME/monolith/monolith.conf`
///   (fallback `~/.config/monolith/monolith.conf`)
/// - Windows: `%LOCALAPPDATA%\Monolith\monolith.conf`
pub(crate) fn default_config_path() -> Option<PathBuf> {
    if cfg!(windows) {
        env::var_os("LOCALAPPDATA")
            .filter(|dir| !dir.is_empty())
            .map(|dir| PathBuf::from(dir).join("Monolith").join("monolith.conf"))
    } else {
        let base = env::var_os("XDG_CONFIG_HOME")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                env::var_os("HOME")
                    .filter(|dir| !dir.is_empty())
                    .map(|home| PathBuf::from(home).join(".config"))
            })?;
        Some(base.join("monolith").join("monolith.conf"))
    }
}

/// Loads the default `monolith.conf` if it exists; returns an empty `Config` when missing.
pub(crate) fn load_default() -> Result<Config, String> {
    let Some(path) = default_config_path() else {
        return Ok(Config::default());
    };
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Config::default()),
        Err(error) => {
            return Err(format!(
                "could not read config file \"{}\": {}",
                path.display(),
                error
            ));
        }
    };
    parse(&text, &path)
}

/// Loads a config file specified explicitly via `-c` / `--config`.
/// An empty path (`-c ""`) disables loading any config file.
#[cfg(feature = "cli")]
pub(crate) fn load_from(path: &str) -> Result<Config, String> {
    if path.is_empty() {
        return Ok(Config::default());
    }
    let path = Path::new(path);
    let text = fs::read_to_string(path).map_err(|error| {
        format!(
            "could not read config file \"{}\": {}",
            path.display(),
            error
        )
    })?;
    parse(&text, path)
}

fn parse(contents: &str, path: &Path) -> Result<Config, String> {
    // Windows editors and PowerShell may save the file with a UTF-8 byte order mark
    let contents = contents.strip_prefix('\u{feff}').unwrap_or(contents);
    let mut config = Config::default();
    let lines: Vec<&str> = contents.lines().collect();
    let mut index = 0;
    let source = path.display();

    while index < lines.len() {
        let line_no = index + 1;
        let trimmed = lines[index].trim();
        index += 1;

        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        let Some((raw_key, raw_value)) = trimmed.split_once('=') else {
            let message = format!("{}:{}: expected \"key = value\"", source, line_no);
            return Err(message);
        };
        let key = raw_key.trim();
        let value_start = raw_value.trim();

        match key {
            "domains" | "headers" | "remove_elements" | "wipe_elements" => {
                let items = parse_array(value_start, &lines, &mut index, line_no, &source, key)?;
                if key == "headers" {
                    for header in &items {
                        parse_header(header)
                            .map_err(|error| format!("{}:{}: {}", source, line_no, error))?;
                    }
                }
                match key {
                    "domains" => config.domains = Some(items),
                    "headers" => config.headers = Some(items),
                    "remove_elements" => config.remove_elements = Some(items),
                    "wipe_elements" => config.wipe_elements = Some(items),
                    _ => unreachable!(),
                }
            }
            _ => {
                let value = parse_scalar(value_start)
                    .map_err(|error| format!("{}:{}: {}", source, line_no, error))?;
                set_scalar(&mut config, key, value)
                    .map_err(|error| format!("{}:{}: {}", source, line_no, error))?;
            }
        }
    }

    Ok(config)
}

fn set_scalar(config: &mut Config, key: &str, value: String) -> Result<(), String> {
    match key {
        "base_url" => config.base_url = Some(value),
        "browser" => config.browser = Some(parse_bool(&value)?),
        "browser_color_scheme" => config.browser_color_scheme = Some(parse_color_scheme(&value)?),
        "browser_disable_js" => config.browser_disable_js = Some(parse_bool(&value)?),
        "browser_no_window" => config.browser_no_window = Some(parse_bool(&value)?),
        "browser_scroll_limit" => {
            config.browser_scroll_limit = Some(
                value
                    .parse::<u32>()
                    .map_err(|_| format!("invalid browser_scroll_limit \"{}\"", value))?,
            );
        }
        "browser_unsafe_replay" => config.browser_unsafe_replay = Some(parse_bool(&value)?),
        "browser_viewport" => config.browser_viewport = Some(parse_viewport(&value)?),
        "browser_wait" => {
            config.browser_wait = Some(
                value
                    .parse::<u64>()
                    .map_err(|_| format!("invalid browser_wait \"{}\"", value))?,
            );
        }
        "cookie_file" => config.cookie_file = Some(value),
        "encoding" => config.encoding = Some(value),
        "ignore_errors" => config.ignore_errors = Some(parse_bool(&value)?),
        "insecure" => config.insecure = Some(parse_bool(&value)?),
        "interlink" => config.interlink = Some(parse_bool(&value)?),
        "isolate" => config.isolate = Some(parse_bool(&value)?),
        "output" => config.output = Some(value),
        "output_format" => config.output_format = Some(MonolithOutputFormat::from_str(&value)?),
        "quiet" => config.quiet = Some(parse_bool(&value)?),
        "remove_fonts" => config.remove_fonts = Some(parse_bool(&value)?),
        "remove_images" => config.remove_images = Some(parse_bool(&value)?),
        "remove_js" => config.remove_js = Some(parse_bool(&value)?),
        "remove_styles" => config.remove_styles = Some(parse_bool(&value)?),
        "simplify" => config.simplify = Some(parse_bool(&value)?),
        "timeout" => {
            config.timeout = Some(
                value
                    .parse::<u64>()
                    .map_err(|_| format!("invalid timeout \"{}\"", value))?,
            );
        }
        "unwrap_noscript" => config.unwrap_noscript = Some(parse_bool(&value)?),
        "user_agent" => config.user_agent = Some(value),
        "whitelist" => config.whitelist = Some(parse_bool(&value)?),
        _ => return Err(format!("unknown option \"{}\"", key)),
    }
    Ok(())
}

fn parse_bool(value: &str) -> Result<bool, String> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "yes" | "1" | "on" => Ok(true),
        "false" | "no" | "0" | "off" => Ok(false),
        _ => Err(format!(
            "invalid boolean \"{}\", expected true or false",
            value
        )),
    }
}

fn parse_color_scheme(value: &str) -> Result<Option<ColorSchemeSetting>, String> {
    match value.to_ascii_lowercase().as_str() {
        "" | "auto" => Ok(None),
        "light" => Ok(Some(ColorSchemeSetting::Light)),
        "dark" => Ok(Some(ColorSchemeSetting::Dark)),
        _ => Err(format!(
            "invalid browser_color_scheme \"{}\", expected dark, light, or auto",
            value
        )),
    }
}

fn parse_viewport(value: &str) -> Result<(u32, u32), String> {
    let parse_pair = || -> Option<(u32, u32)> {
        let (width, height) = value.split_once(['x', 'X'])?;
        let width: u32 = width.trim().parse().ok()?;
        let height: u32 = height.trim().parse().ok()?;
        (width > 0 && height > 0).then_some((width, height))
    };
    parse_pair().ok_or_else(|| {
        format!(
            "invalid browser_viewport \"{}\", expected WIDTHxHEIGHT (e.g. 1920x1080)",
            value
        )
    })
}

fn parse_scalar(raw: &str) -> Result<String, String> {
    let Some(quote) = raw.chars().next().filter(|&ch| ch == '"' || ch == '\'') else {
        return Ok(raw.to_string());
    };
    let mut chars = raw[quote.len_utf8()..].chars();
    let value = read_quoted(&mut chars, quote)?;
    let trailing = chars.as_str().trim();
    if !trailing.is_empty() && !trailing.starts_with('#') {
        return Err(format!(
            "unexpected text after closing quote: \"{}\"",
            trailing
        ));
    }
    Ok(value)
}

fn read_quoted(chars: &mut std::str::Chars<'_>, quote: char) -> Result<String, String> {
    let mut out = String::new();
    let mut escaped = false;
    for ch in chars.by_ref() {
        if escaped {
            match ch {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '\\' | '"' | '\'' => out.push(ch),
                other => {
                    out.push('\\');
                    out.push(other);
                }
            }
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == quote {
            return Ok(out);
        } else {
            out.push(ch);
        }
    }
    Err(format!("unterminated quoted string ({})", quote))
}

fn parse_array(
    first_rest: &str,
    lines: &[&str],
    index: &mut usize,
    start_line: usize,
    source: &dyn std::fmt::Display,
    key: &str,
) -> Result<Vec<String>, String> {
    let Some(mut slice) = first_rest.strip_prefix('[') else {
        return Err(format!(
            "{}:{}: expected '[' ... ']' list for \"{}\"",
            source, start_line, key
        ));
    };

    let mut items: Vec<String> = Vec::new();
    let mut current_line = start_line;

    loop {
        if parse_array_line(slice, &mut items, current_line, source)? {
            return Ok(items);
        }
        if *index >= lines.len() {
            return Err(format!(
                "{}:{}: unclosed '[' for \"{}\"",
                source, start_line, key
            ));
        }
        slice = lines[*index];
        *index += 1;
        current_line = *index;
    }
}

/// Scans one line inside `[ ... ]`; returns `Ok(true)` once the closing `]` is reached.
fn parse_array_line(
    mut tail: &str,
    items: &mut Vec<String>,
    line_no: usize,
    source: &dyn std::fmt::Display,
) -> Result<bool, String> {
    loop {
        tail = tail.trim_start();
        if tail.is_empty() || tail.starts_with('#') {
            return Ok(false);
        }
        if let Some(after) = tail.strip_prefix(']') {
            let after = after.trim();
            if !after.is_empty() && !after.starts_with('#') {
                return Err(format!(
                    "{}:{}: unexpected text after ']': \"{}\"",
                    source, line_no, after
                ));
            }
            return Ok(true);
        }
        if let Some(quote) = tail.chars().next().filter(|&ch| ch == '"' || ch == '\'') {
            let mut chars = tail[quote.len_utf8()..].chars();
            let item = read_quoted(&mut chars, quote)
                .map_err(|error| format!("{}:{}: {}", source, line_no, error))?;
            items.push(item);
            tail = chars.as_str();
            continue;
        }
        let end = tail
            .find(|c: char| c.is_whitespace() || c == '#' || c == ']' || c == '"' || c == '\'')
            .unwrap_or(tail.len());
        items.push(tail[..end].to_string());
        tail = &tail[end..];
    }
}
