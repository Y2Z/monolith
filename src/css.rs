use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashMap;

use cssparser::{
    ParseError, Parser, SourcePosition, Token, serialize_identifier, serialize_string,
};
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};

use crate::core::{MonolithOutputFormat, declared_encoding, print_error_message};
use crate::cors::RequestMode;
use crate::csp::{Destination, Request};
use crate::session::Session;
use crate::source_maps::is_source_map_comment;
use crate::url::{EMPTY_IMAGE_DATA_URL, Url, create_data_url, resolve_url};

const CHARSET_RULE_PREFIX: &str = "@charset \"";
const CHARSET_RULE_SUFFIX: &str = "\";";
const CSS_PROPS_WITH_IMAGE_URLS: &[&str] = &[
    // Universal
    "background",
    "background-image",
    "border-image",
    "border-image-source",
    "content",
    "cursor",
    "list-style",
    "list-style-image",
    "mask",
    "mask-image",
    "shape-outside",
    "-webkit-border-image",
    "-webkit-mask",
    "-webkit-mask-box-image",
    "-webkit-mask-box-image-source",
    "-webkit-mask-image",
    // Specific to @counter-style
    "additive-symbols",
    "negative",
    "pad",
    "prefix",
    "suffix",
    "symbols",
];

/// Attributes that don't keep their values: those become data URLs, absolute URLs, or have
/// what they point at embedded (see AttributeSelector)
pub(crate) const REWRITTEN_ATTRIBUTES: [&str; 10] = [
    "action",
    "background",
    "data",
    "formaction",
    "href",
    "poster",
    "src",
    "srcdoc",
    "srcset",
    "style",
];
/// Attribute that elements get the numbers of attribute selectors they match in
/// (see AttributeSelector)
pub(crate) const MATCHES_ATTRIBUTE: &str = "data-monolith-matches";

#[derive(PartialEq, Eq, Hash)]
enum AttributeOperator {
    /// =
    Equal,
    /// ~=
    Includes,
    /// |=
    DashMatch,
    /// ^=
    Prefix,
    /// $=
    Suffix,
    /// *=
    Substring,
}

/// Attribute selector that tests the value of an attribute that gets rewritten,
/// e.g. [src$="logo.png"]. Once the attribute has a data URL or an absolute URL in it, the test
/// would come out different, so elements also get marked with the selector's number if what
/// they had in the attribute matches (see html::walk_contents()). The selector then matches
/// either one: elements that scripts add later only have what they have.
#[derive(PartialEq, Eq, Hash)]
pub(crate) struct AttributeSelector {
    /// As written, names of attributes are only case-insensitive for HTML elements
    name: String,
    operator: AttributeOperator,
    /// In lowercase if the selector is case-insensitive
    value: String,
    is_case_insensitive: bool,
}

impl AttributeSelector {
    /// Parses what's in [], if it tests the value of an attribute that gets rewritten
    fn parse(parser: &mut Parser) -> Result<Self, ParseError<()>> {
        let name = parser.expect_ident()?.to_string();
        if !REWRITTEN_ATTRIBUTES
            .iter()
            .any(|rewritten| name.eq_ignore_ascii_case(rewritten))
        {
            return Err(ParseError::unexpected_token());
        }
        let operator = match parser.next()? {
            Token::Delim('=') => AttributeOperator::Equal,
            Token::IncludeMatch => AttributeOperator::Includes,
            Token::DashMatch => AttributeOperator::DashMatch,
            Token::PrefixMatch => AttributeOperator::Prefix,
            Token::SuffixMatch => AttributeOperator::Suffix,
            Token::SubstringMatch => AttributeOperator::Substring,
            _ => return Err(ParseError::unexpected_token()),
        };
        let value = parser.expect_ident_or_string()?.to_string();
        let is_case_insensitive = match parser.try_parse(|parser| parser.expect_ident_cloned()) {
            Ok(flag) if flag.eq_ignore_ascii_case("i") => true,
            Ok(flag) if !flag.eq_ignore_ascii_case("s") => {
                return Err(ParseError::unexpected_token());
            }
            _ => false,
        };

        Ok(AttributeSelector {
            name,
            operator,
            value: match is_case_insensitive {
                true => value.to_ascii_lowercase(),
                false => value,
            },
            is_case_insensitive,
        })
    }

    /// Whether the selector matches an element that has given value in given attribute
    pub(crate) fn matches(&self, name: &str, value: &str, is_html_element: bool) -> bool {
        let is_same_name = match is_html_element {
            true => name.eq_ignore_ascii_case(&self.name),
            false => name == self.name,
        };
        if !is_same_name {
            return false;
        }

        let value: Cow<str> = match self.is_case_insensitive {
            true => Cow::Owned(value.to_ascii_lowercase()),
            false => Cow::Borrowed(value),
        };
        let wanted: &str = &self.value;
        match self.operator {
            AttributeOperator::Equal => value == wanted,
            AttributeOperator::Includes => {
                value.split_ascii_whitespace().any(|item| item == wanted)
            }
            AttributeOperator::DashMatch => value
                .strip_prefix(wanted)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('-')),
            AttributeOperator::Prefix => !wanted.is_empty() && value.starts_with(wanted),
            AttributeOperator::Suffix => !wanted.is_empty() && value.ends_with(wanted),
            AttributeOperator::Substring => !wanted.is_empty() && value.contains(wanted),
        }
    }
}

pub fn embed_css(session: &mut Session, document_url: &Url, css: &str) -> String {
    let mut parser = Parser::new(css);

    process_css(session, document_url, &mut parser, "", "", "", true).unwrap()
}

/// Same as embed_css(), for declarations on their own, like what's in STYLE attributes:
/// there are no selectors in those
pub fn embed_declarations(session: &mut Session, document_url: &Url, css: &str) -> String {
    let mut parser = Parser::new(css);

    process_css(session, document_url, &mut parser, "", "", "", false).unwrap()
}

/// Decodes a stylesheet's raw bytes into text (see `decode_stylesheet`), without knowing
/// the encoding of the document that references it.
pub fn decode_css(data: &[u8], charset: &str) -> String {
    decode_stylesheet(data, charset, None).0
}

/// Decodes a stylesheet's raw bytes into text, following the order the CSS Syntax spec uses
/// to determine a stylesheet's encoding (https://www.w3.org/TR/css-syntax-3/#input-byte-stream):
///
///   1. byte order mark;
///   2. charset given by the protocol (Content-Type header, data URL);
///   3. `@charset` rule at the very beginning of the stylesheet;
///   4. environment encoding: the encoding of whatever references the stylesheet
///      (the document for LINK elements, the importing stylesheet for @import);
///   5. fallback: UTF-8 if the bytes are valid UTF-8, Windows-1252 otherwise.
///
/// A charset of "US-ASCII" is treated the same as no charset at all, because that's what asset
/// retrieval reports when none was given (RFC 2397 default). For text that really is ASCII it
/// makes no difference, and for text that isn't the fallback mirrors what browsers do (WHATWG
/// maps "us-ascii" onto Windows-1252), while also handling the far more common case of UTF-8
/// stylesheets served without any charset.
///
/// The environment encoding is used even when the bytes happen to be valid UTF-8, the way
/// browsers do it: short runs of legacy multi-byte text are often valid UTF-8 by accident
/// (e.g. EUC-JP "両" is the same two bytes as UTF-8 "ξ"). A UTF-8 environment adds nothing
/// to the fallback, so it only matters for stylesheets that aren't valid UTF-8, and those are
/// better off read as Windows-1252 than filled with replacement characters.
///
/// Returns the text along with the encoding it was decoded from. The text no longer carries
/// a byte order mark, and its leading `@charset` rule (if any) is rewritten to say UTF-8,
/// since that's how the text will be embedded from now on.
pub fn decode_stylesheet(
    data: &[u8],
    charset: &str,
    environment_encoding: Option<&'static Encoding>,
) -> (String, &'static Encoding) {
    let environment_encoding =
        environment_encoding.filter(|encoding| ![UTF_8, UTF_16BE, UTF_16LE].contains(encoding));

    let (encoding, bom_length) = if let Some((encoding, bom_length)) = Encoding::for_bom(data) {
        (encoding, bom_length)
    } else if let Some(encoding) = declared_encoding(charset) {
        (encoding, 0)
    } else if let Some(encoding) = charset_rule_encoding(data) {
        (encoding, 0)
    } else if let Some(encoding) = environment_encoding {
        (encoding, 0)
    } else if std::str::from_utf8(data).is_ok() {
        (UTF_8, 0)
    } else {
        (WINDOWS_1252, 0)
    };

    let (text, _) = encoding.decode_without_bom_handling(&data[bom_length..]);

    (rewrite_charset_rule(&text), encoding)
}

/// Decodes a stylesheet (see `decode_stylesheet`) and embeds all of its assets.
/// The resulting text is meant to be stored as UTF-8.
pub fn embed_stylesheet(session: &mut Session, url: &Url, data: &[u8], charset: &str) -> String {
    // A stylesheet that's being expanded already is importing itself, directly or through other
    // stylesheets; its contents are on their way into the result, so there's nothing more to add
    let Some(expansion_key) = session.enter_expansion(url) else {
        return String::new();
    };

    let (css, encoding) = decode_stylesheet(data, charset, session.environment_encoding);

    // Stylesheets imported by this one use its encoding as their environment encoding
    let environment_encoding = session.environment_encoding.replace(encoding);
    let result = embed_css(session, url, &css);
    session.environment_encoding = environment_encoding;

    session.leave_expansion(&expansion_key);

    result
}

/// Stylesheet that imports nothing, and has nothing in it.
const EMPTY_STYLESHEET: &str = "data:text/css,";

/// What an @import's URL becomes: the stylesheet embedded as a data URL, quoted.
/// Stylesheets that import stylesheets that import them (or that import themselves) get ignored
/// the way browsers ignore them: imports in such cycles become empty stylesheets, by URL, before
/// and after redirects (see Session::enter_expansion()). The same stylesheet imported more than
/// once (but not in a cycle) gets embedded each time.
fn import_stylesheet(session: &mut Session, document_url: &Url, value: &str) -> String {
    let import_url: Url = resolve_url(document_url, value);

    if session.is_expanding(&import_url) {
        if session.is_too_deep() && !session.options.silent {
            print_error_message(&format!("{} (assets are nested too deep)", import_url));
        }
        return format_quoted_string(EMPTY_STYLESHEET);
    }

    match session.retrieve_for(
        document_url,
        &import_url,
        RequestMode::NoCors,
        &Request::to(Destination::Style),
    ) {
        // What the policies don't allow doesn't get imported
        Ok(None) => format_quoted_string(EMPTY_STYLESHEET),
        Ok(Some((data, final_url, media_type, charset))) => {
            // What's in data URLs can't be named by nonce, policies have to allow them as they are
            session.saved_content.has_imports = true;
            // The stylesheet can refer to itself by the URL it was requested by, even if it
            // ended up somewhere else
            let alias = session.enter_expansion_alias(&import_url, &final_url);
            let css = embed_stylesheet(session, &final_url, &data, &charset);
            if let Some(key) = alias {
                session.leave_expansion_alias(&key);
            }

            let data_url =
                create_data_url(&media_type, "utf-8", css, &final_url, import_url.fragment());
            format_quoted_string(&data_url)
        }
        // Keep remote reference if unable to retrieve the asset
        Err(_) if import_url.scheme() == "http" || import_url.scheme() == "https" => {
            format_quoted_string(import_url.as_ref())
        }
        Err(_) => String::new(),
    }
}

/// Extracts the encoding from a leading `@charset "...";` rule.
/// Per spec, the rule has to match byte for byte (one space, double quotes, no comments).
fn charset_rule_encoding(data: &[u8]) -> Option<&'static Encoding> {
    let label = data.strip_prefix(CHARSET_RULE_PREFIX.as_bytes())?;
    let label_end = label
        .windows(CHARSET_RULE_SUFFIX.len())
        .take(1024) // Labels are short, no need to scan the whole stylesheet
        .position(|window| window == CHARSET_RULE_SUFFIX.as_bytes())?;
    let encoding = Encoding::for_label_no_replacement(&label[..label_end])?;

    // A stylesheet that declares itself UTF-16 but has no BOM is read as UTF-8
    if encoding == UTF_16BE || encoding == UTF_16LE {
        Some(UTF_8)
    } else {
        Some(encoding)
    }
}

fn rewrite_charset_rule(css: &str) -> String {
    if let Some(rest) = css.strip_prefix(CHARSET_RULE_PREFIX)
        && let Some(label_end) = rest.find(CHARSET_RULE_SUFFIX)
        && !rest[..label_end].eq_ignore_ascii_case("UTF-8")
    {
        return format!("{}UTF-8{}", CHARSET_RULE_PREFIX, &rest[label_end..]);
    }

    css.to_string()
}

pub fn format_ident(ident: &str) -> String {
    let mut res: String = "".to_string();
    let _ = serialize_identifier(ident, &mut res);
    res = res.trim_end().to_string();
    res
}

pub fn format_quoted_string(string: &str) -> String {
    let mut res: String = "".to_string();
    let _ = serialize_string(string, &mut res);
    res
}

/// Preference order for redundant image formats: AVIF > WebP > common universal formats > others.
/// Checks an explicit MIME type (e.g. `<source type="...">` or `image-set(... type("..."))`) first,
/// falling back to a `data:` URL's media type or the URL's file extension.
pub(crate) fn image_format_rank(media_type: Option<&str>, url: &str) -> u8 {
    let media_type = media_type
        .and_then(|t| t.split(';').next())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .or_else(|| {
            let trimmed = url.trim_start();
            trimmed
                .get(..5)
                .filter(|scheme| scheme.eq_ignore_ascii_case("data:"))
                .and_then(|_| trimmed[5..].split([',', ';']).next())
                .map(str::trim)
                .filter(|t| !t.is_empty())
        });

    if let Some(media_type) = media_type {
        if media_type.eq_ignore_ascii_case("image/avif") {
            return 3;
        }
        if media_type.eq_ignore_ascii_case("image/webp") {
            return 2;
        }
        if media_type.eq_ignore_ascii_case("image/png")
            || media_type.eq_ignore_ascii_case("image/jpeg")
            || media_type.eq_ignore_ascii_case("image/jpg")
            || media_type.eq_ignore_ascii_case("image/gif")
            || media_type.eq_ignore_ascii_case("image/svg+xml")
        {
            return 1;
        }
        return 0;
    }

    let path = url.split(['?', '#']).next().unwrap_or(url);
    let ext = path
        .rsplit('/')
        .next()
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, ext)| ext);

    match ext {
        Some(ext) if ext.eq_ignore_ascii_case("avif") => 3,
        Some(ext) if ext.eq_ignore_ascii_case("webp") => 2,
        Some(ext)
            if ext.eq_ignore_ascii_case("png")
                || ext.eq_ignore_ascii_case("jpg")
                || ext.eq_ignore_ascii_case("jpeg")
                || ext.eq_ignore_ascii_case("gif")
                || ext.eq_ignore_ascii_case("svg") =>
        {
            1
        }
        _ => 0,
    }
}

/// Preference order for `@font-face` formats: WOFF2 > WOFF > OpenType/TrueType > others > legacy EOT/SVG.
fn font_format_rank(format: Option<&str>, url: &str) -> u8 {
    if let Some(fmt) = format.map(str::trim).filter(|f| !f.is_empty()) {
        // Variable fonts have formats of their own, "woff2-variations" stands for
        // format(woff2) tech(variations) (https://www.w3.org/TR/css-fonts-4/#font-face-src-parsing)
        let lower = fmt.to_ascii_lowercase();
        let fmt = lower.strip_suffix("-variations").unwrap_or(&lower);
        if fmt.eq_ignore_ascii_case("woff2") {
            return 4;
        }
        if fmt.eq_ignore_ascii_case("woff") {
            return 3;
        }
        if fmt.eq_ignore_ascii_case("opentype")
            || fmt.eq_ignore_ascii_case("truetype")
            || fmt.eq_ignore_ascii_case("otf")
            || fmt.eq_ignore_ascii_case("ttf")
        {
            return 2;
        }
        if fmt.eq_ignore_ascii_case("embedded-opentype") || fmt.eq_ignore_ascii_case("svg") {
            return 0;
        }
        return 1;
    }

    let trimmed = url.trim_start();
    if trimmed
        .get(..5)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"))
        && let Some(mime) = trimmed[5..].split([',', ';']).next().map(str::trim)
    {
        if mime.eq_ignore_ascii_case("font/woff2")
            || mime.eq_ignore_ascii_case("application/font-woff2")
        {
            return 4;
        }
        if mime.eq_ignore_ascii_case("font/woff")
            || mime.eq_ignore_ascii_case("application/font-woff")
        {
            return 3;
        }
        if mime.eq_ignore_ascii_case("font/otf")
            || mime.eq_ignore_ascii_case("font/ttf")
            || mime.eq_ignore_ascii_case("font/sfnt")
            || mime.eq_ignore_ascii_case("application/font-sfnt")
            || mime.eq_ignore_ascii_case("application/x-font-ttf")
            || mime.eq_ignore_ascii_case("application/x-font-otf")
        {
            return 2;
        }
        if mime.eq_ignore_ascii_case("application/vnd.ms-fontobject")
            || mime.eq_ignore_ascii_case("image/svg+xml")
        {
            return 0;
        }
    }

    let path = url.split(['?', '#']).next().unwrap_or(url);
    let ext = path
        .rsplit('/')
        .next()
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, ext)| ext);

    match ext {
        Some(ext) if ext.eq_ignore_ascii_case("woff2") => 4,
        Some(ext) if ext.eq_ignore_ascii_case("woff") => 3,
        Some(ext) if ext.eq_ignore_ascii_case("otf") || ext.eq_ignore_ascii_case("ttf") => 2,
        Some(ext) if ext.eq_ignore_ascii_case("eot") || ext.eq_ignore_ascii_case("svg") => 0,
        _ => 1,
    }
}

fn consume_block(parser: &mut Parser) {
    while let Ok(token) = parser.next_including_whitespace_and_comments() {
        let is_block = matches!(
            token,
            Token::Function(_)
                | Token::ParenthesisBlock
                | Token::SquareBracketBlock
                | Token::CurlyBracketBlock
        );
        if is_block {
            let _ = parser.parse_nested_block(|parser| -> Result<(), ParseError<()>> {
                consume_block(parser);
                Ok(())
            });
        }
    }
}

/// Reads the raw text inside the current nested block (between its delimiters).
pub(crate) fn read_nested_block(parser: &mut Parser) -> String {
    parser
        .parse_nested_block(|parser| -> Result<String, ParseError<()>> {
            let start = parser.position();
            consume_block(parser);
            Ok(parser.slice_from(start).to_string())
        })
        .unwrap_or_default()
}

fn skip_ws_and_comments(parser: &mut Parser) {
    loop {
        let state = parser.state();
        match parser.next_including_whitespace_and_comments() {
            Ok(Token::WhiteSpace(_) | Token::Comment(_)) => {}
            _ => {
                parser.reset(&state);
                break;
            }
        }
    }
}

enum FontSrcItem {
    Local(String),
    Url {
        url: String,
        format: Option<String>,
        has_tech: bool,
        suffix: String,
    },
}

struct FontSrcDeclaration {
    prefix: String,
    items: Vec<FontSrcItem>,
    has_semicolon: bool,
}

fn split_font_face_declarations(raw_block: &str) -> Vec<String> {
    let mut declarations: Vec<String> = Vec::new();
    let mut parser = Parser::new(raw_block);
    let mut decl_start = parser.position();

    while let Ok(token) = parser.next_including_whitespace_and_comments() {
        let is_semicolon = *token == Token::Semicolon;
        let is_block = matches!(
            token,
            Token::Function(_)
                | Token::ParenthesisBlock
                | Token::SquareBracketBlock
                | Token::CurlyBracketBlock
        );
        if is_block {
            let _ = read_nested_block(&mut parser);
        }
        if is_semicolon {
            declarations.push(parser.slice_from(decl_start).to_string());
            decl_start = parser.position();
        }
    }

    let tail = parser.slice_from(decl_start);
    if !tail.is_empty() {
        declarations.push(tail.to_string());
    }

    declarations
}

fn parse_font_src_modifiers(
    parser: &mut Parser,
    has_semicolon: &mut bool,
) -> (Option<String>, bool, String) {
    let mut format: Option<String> = None;
    let mut has_tech = false;
    let suffix_start = parser.position();
    let mut suffix_end_state = parser.state();

    while let Ok(token) = parser.next_including_whitespace_and_comments() {
        let token = token.clone();
        match token {
            Token::Comma => {
                let end = parser.state();
                parser.reset(&suffix_end_state);
                let suffix = parser.slice_from(suffix_start).trim_end().to_string();
                parser.reset(&end);
                return (format, has_tech, suffix);
            }
            Token::Semicolon => {
                *has_semicolon = true;
                let end = parser.state();
                parser.reset(&suffix_end_state);
                let suffix = parser.slice_from(suffix_start).trim_end().to_string();
                parser.reset(&end);
                return (format, has_tech, suffix);
            }
            Token::Function(ref f) if f.eq_ignore_ascii_case("format") => {
                let _ = parser.parse_nested_block(|parser| -> Result<(), ParseError<()>> {
                    if let Ok(fmt) = parser.expect_ident_or_string() {
                        format = Some(fmt.to_string());
                    }
                    consume_block(parser);
                    Ok(())
                });
            }
            Token::Function(ref f) if f.eq_ignore_ascii_case("tech") => {
                has_tech = true;
                let _ = read_nested_block(parser);
            }
            Token::Function(_)
            | Token::ParenthesisBlock
            | Token::SquareBracketBlock
            | Token::CurlyBracketBlock => {
                let _ = read_nested_block(parser);
            }
            _ => {}
        }
        suffix_end_state = parser.state();
    }

    let suffix = parser.slice_from(suffix_start).trim_end().to_string();
    (format, has_tech, suffix)
}

fn parse_font_src_declaration(decl: &str) -> Option<FontSrcDeclaration> {
    let mut parser = Parser::new(decl);
    let decl_start = parser.position();

    skip_ws_and_comments(&mut parser);
    match parser.next_including_whitespace_and_comments() {
        Ok(Token::Ident(name)) if name.eq_ignore_ascii_case("src") => {}
        _ => return None,
    }

    skip_ws_and_comments(&mut parser);
    if !matches!(
        parser.next_including_whitespace_and_comments(),
        Ok(Token::Colon)
    ) {
        return None;
    }

    skip_ws_and_comments(&mut parser);
    let prefix = parser.slice_from(decl_start).to_string();

    let mut items: Vec<FontSrcItem> = Vec::new();
    let mut has_semicolon = false;

    loop {
        skip_ws_and_comments(&mut parser);
        let item_start = parser.position();
        let Ok(token) = parser.next_including_whitespace_and_comments() else {
            break;
        };
        let token = token.clone();
        match token {
            Token::Semicolon => {
                has_semicolon = true;
                break;
            }
            Token::Comma => continue,
            Token::Function(ref f) if f.eq_ignore_ascii_case("local") => {
                let _ = read_nested_block(&mut parser);
                let raw = parser.slice_from(item_start).to_string();
                let _ = parse_font_src_modifiers(&mut parser, &mut has_semicolon);
                items.push(FontSrcItem::Local(raw));
                if has_semicolon {
                    break;
                }
            }
            Token::UnquotedUrl(ref u) => {
                let url = u.to_string();
                let (format, has_tech, suffix) =
                    parse_font_src_modifiers(&mut parser, &mut has_semicolon);
                items.push(FontSrcItem::Url {
                    url,
                    format,
                    has_tech,
                    suffix,
                });
                if has_semicolon {
                    break;
                }
            }
            Token::Function(ref f) if f.eq_ignore_ascii_case("url") => {
                let url = parser
                    .parse_nested_block(|parser| -> Result<String, ParseError<()>> {
                        let s = parser.expect_string()?.to_string();
                        consume_block(parser);
                        Ok(s)
                    })
                    .unwrap_or_default();
                let (format, has_tech, suffix) =
                    parse_font_src_modifiers(&mut parser, &mut has_semicolon);
                items.push(FontSrcItem::Url {
                    url,
                    format,
                    has_tech,
                    suffix,
                });
                if has_semicolon {
                    break;
                }
            }
            _ => return None,
        }
    }

    if items.is_empty() {
        return None;
    }

    Some(FontSrcDeclaration {
        prefix,
        items,
        has_semicolon,
    })
}

fn rank_plain_font_indices(items: &[FontSrcItem]) -> Vec<usize> {
    let mut indices: Vec<usize> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| match item {
            FontSrcItem::Url {
                has_tech: false, ..
            } => Some(i),
            _ => None,
        })
        .collect();

    indices.sort_by(|&a, &b| {
        let FontSrcItem::Url {
            url: url_a,
            format: fmt_a,
            ..
        } = &items[a]
        else {
            return Ordering::Equal;
        };
        let FontSrcItem::Url {
            url: url_b,
            format: fmt_b,
            ..
        } = &items[b]
        else {
            return Ordering::Equal;
        };

        (!url_b.is_empty())
            .cmp(&!url_a.is_empty())
            .then_with(|| {
                font_format_rank(fmt_b.as_deref(), url_b)
                    .cmp(&font_format_rank(fmt_a.as_deref(), url_a))
            })
            .then_with(|| a.cmp(&b))
    });

    indices
}

/// Returns the URLs that `process_font_face_block()` will actually want to retrieve for a
/// `@font-face` block (from its effective `src:` declaration, picking the single best font format).
pub(crate) fn preferred_font_face_urls(raw_block: &str) -> Option<Vec<String>> {
    let declarations = split_font_face_declarations(raw_block);
    let parsed: Vec<Option<FontSrcDeclaration>> = declarations
        .iter()
        .map(|decl| parse_font_src_declaration(decl))
        .collect();
    let last_src = parsed.iter().rposition(Option::is_some)?;
    let decl = parsed[last_src].as_ref()?;

    let mut urls: Vec<String> = Vec::new();
    for item in &decl.items {
        if let FontSrcItem::Url {
            url,
            has_tech: true,
            ..
        } = item
            && !url.is_empty()
        {
            urls.push(url.clone());
        }
    }
    if let Some(&best_idx) = rank_plain_font_indices(&decl.items).first()
        && let FontSrcItem::Url { url, .. } = &decl.items[best_idx]
        && !url.is_empty()
    {
        urls.push(url.clone());
    }

    Some(urls)
}

fn embed_font_url(
    session: &mut Session,
    document_url: &Url,
    raw_url: &str,
) -> Result<Option<String>, Url> {
    let full_url: Url = resolve_url(document_url, raw_url);

    if session.options.output_format == MonolithOutputFormat::MHTML {
        if session.is_allowed(&full_url, &Request::to(Destination::Font)) {
            session.log_asset_url_as(&full_url, RequestMode::FONT);
            Ok(Some(full_url.to_string()))
        } else {
            Ok(None)
        }
    } else {
        match session.retrieve_for(
            document_url,
            &full_url,
            RequestMode::FONT,
            &Request::to(Destination::Font),
        ) {
            Ok(Some((data, final_url, media_type, charset))) => Ok(Some(create_data_url(
                &media_type,
                &charset,
                data,
                &final_url,
                full_url.fragment(),
            ))),
            Ok(None) => Ok(None),
            Err(_) => Err(full_url),
        }
    }
}

fn format_css_url(url: &str) -> String {
    format!("url({})", format_quoted_string(url))
}

/// image-set() is what images of resolutions other than 1x stay in, for them not to grow
fn format_css_image(image: &str, resolution: f64) -> String {
    if resolution == 1.0 {
        image.to_string()
    } else {
        format!("image-set({} {}x)", image, resolution)
    }
}

fn format_font_src_declaration(
    session: &mut Session,
    document_url: &Url,
    decl: &FontSrcDeclaration,
) -> String {
    let mut emitted: Vec<String> = Vec::new();

    for item in &decl.items {
        if let FontSrcItem::Local(raw) = item {
            emitted.push(raw.clone());
        }
    }

    for item in &decl.items {
        if let FontSrcItem::Url {
            url,
            has_tech: true,
            suffix,
            ..
        } = item
        {
            if url.is_empty() {
                emitted.push(format!("url(){}", suffix));
                continue;
            }
            match embed_font_url(session, document_url, url) {
                Ok(Some(embedded)) => {
                    emitted.push(format!("{}{}", format_css_url(&embedded), suffix));
                }
                Ok(None) => {
                    emitted.push(format!("{}{}", format_css_url(""), suffix));
                }
                Err(full_url) if full_url.scheme() == "http" || full_url.scheme() == "https" => {
                    emitted.push(format!("{}{}", format_css_url(full_url.as_ref()), suffix));
                }
                Err(_) => {
                    emitted.push(format!("url(){}", suffix));
                }
            }
        }
    }

    let plain_order = rank_plain_font_indices(&decl.items);
    if !plain_order.is_empty() {
        let mut fallback_remote: Option<(String, &str)> = None;
        let mut embedded_any = false;

        for &idx in &plain_order {
            let FontSrcItem::Url { url, suffix, .. } = &decl.items[idx] else {
                continue;
            };
            if url.is_empty() {
                continue;
            }
            match embed_font_url(session, document_url, url) {
                Ok(Some(embedded)) => {
                    emitted.push(format!("{}{}", format_css_url(&embedded), suffix));
                    embedded_any = true;
                    break;
                }
                Ok(None) => {}
                Err(full_url) => {
                    if fallback_remote.is_none()
                        && (full_url.scheme() == "http" || full_url.scheme() == "https")
                    {
                        fallback_remote = Some((full_url.to_string(), suffix.as_str()));
                    }
                }
            }
        }

        if !embedded_any {
            if let Some((remote, suffix)) = fallback_remote {
                emitted.push(format!("{}{}", format_css_url(&remote), suffix));
            } else if let FontSrcItem::Url { url, suffix, .. } = &decl.items[plain_order[0]] {
                if url.is_empty() {
                    emitted.push(format!("url(){}", suffix));
                } else {
                    emitted.push(format!("{}{}", format_css_url(""), suffix));
                }
            }
        }
    }

    format!(
        "{}{}{}",
        decl.prefix,
        emitted.join(", "),
        if decl.has_semicolon { ";" } else { "" }
    )
}

fn process_font_face_block(session: &mut Session, document_url: &Url, raw_block: &str) -> String {
    let declarations = split_font_face_declarations(raw_block);
    let parsed: Vec<Option<FontSrcDeclaration>> = declarations
        .iter()
        .map(|decl| parse_font_src_declaration(decl))
        .collect();
    let last_src = parsed.iter().rposition(Option::is_some);

    let mut result = String::new();
    for (idx, decl) in declarations.iter().enumerate() {
        match (&parsed[idx], last_src) {
            (Some(src_decl), Some(last)) if idx == last => {
                result.push_str(&format_font_src_declaration(
                    session,
                    document_url,
                    src_decl,
                ));
            }
            (Some(_), Some(_)) => {
                // Overridden by a later src: declaration (e.g. IE9 .eot compat declaration)
            }
            _ => {
                if decl.trim().is_empty() {
                    result.push_str(decl);
                } else {
                    let mut parser = Parser::new(decl);
                    let processed = process_css(
                        session,
                        document_url,
                        &mut parser,
                        FONT_FACE_RULE,
                        "",
                        "",
                        false,
                    )
                    .unwrap();
                    result.push_str(&processed);
                }
            }
        }
    }

    result
}

struct ImageSetCandidate {
    url: String,
    resolution: f64,
    media_type: Option<String>,
}

fn parse_resolution_dppx(raw: &str) -> Option<f64> {
    let raw = raw.trim();
    let lower = raw.to_ascii_lowercase();
    let value = if let Some(num) = lower.strip_suffix("dppx") {
        num.parse::<f64>().ok()?
    } else if let Some(num) = lower.strip_suffix("dpcm") {
        num.parse::<f64>().ok()? * 2.54 / 96.0
    } else if let Some(num) = lower.strip_suffix("dpi") {
        num.parse::<f64>().ok()? / 96.0
    } else {
        let num = lower.strip_suffix('x')?;
        num.parse::<f64>().ok()?
    };

    (value.is_finite() && value > 0.0).then_some(value)
}

fn parse_image_set(raw_block: &str) -> Option<Vec<ImageSetCandidate>> {
    let mut parser = Parser::new(raw_block);
    let mut candidates: Vec<ImageSetCandidate> = Vec::new();

    let mut url: Option<String> = None;
    let mut resolution: f64 = 1.0;
    let mut media_type: Option<String> = None;
    let mut has_tokens = false;

    loop {
        let token_offset = parser.position();
        let Ok(token) = parser.next_including_whitespace_and_comments() else {
            break;
        };
        let token = token.clone();
        match token {
            Token::WhiteSpace(_) | Token::Comment(_) => {}
            Token::Comma => {
                if has_tokens {
                    candidates.push(ImageSetCandidate {
                        url: url.take()?,
                        resolution,
                        media_type: media_type.take(),
                    });
                    resolution = 1.0;
                    has_tokens = false;
                }
            }
            Token::QuotedString(ref s) => {
                has_tokens = true;
                url = Some(s.to_string());
            }
            Token::UnquotedUrl(ref u) => {
                has_tokens = true;
                url = Some(u.to_string());
            }
            Token::Function(ref name) if name.eq_ignore_ascii_case("url") => {
                has_tokens = true;
                let extracted = parser
                    .parse_nested_block(|parser| -> Result<String, ParseError<()>> {
                        let s = parser.expect_string()?.to_string();
                        consume_block(parser);
                        Ok(s)
                    })
                    .ok()?;
                url = Some(extracted);
            }
            Token::Function(ref name) if name.eq_ignore_ascii_case("type") => {
                has_tokens = true;
                let extracted = parser
                    .parse_nested_block(|parser| -> Result<String, ParseError<()>> {
                        let s = parser.expect_string()?.to_string();
                        consume_block(parser);
                        Ok(s)
                    })
                    .ok()?;
                media_type = Some(extracted);
            }
            Token::Dimension { .. } => {
                has_tokens = true;
                resolution = parse_resolution_dppx(parser.slice_from(token_offset))?;
            }
            _ => return None,
        }
    }

    if has_tokens {
        candidates.push(ImageSetCandidate {
            url: url?,
            resolution,
            media_type,
        });
    }

    if candidates.is_empty() {
        return None;
    }

    Some(candidates)
}

fn rank_image_set_candidates(candidates: &[ImageSetCandidate]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..candidates.len()).collect();
    order.sort_by(|&a, &b| {
        let ca = &candidates[a];
        let cb = &candidates[b];
        (!cb.url.is_empty())
            .cmp(&!ca.url.is_empty())
            .then_with(|| cb.resolution.total_cmp(&ca.resolution))
            .then_with(|| {
                image_format_rank(cb.media_type.as_deref(), &cb.url)
                    .cmp(&image_format_rank(ca.media_type.as_deref(), &ca.url))
            })
            .then_with(|| a.cmp(&b))
    });
    order
}

/// Returns `Some(Some(url))` for the winning candidate of an `image-set()`, `Some(None)` if all
/// candidates had empty URLs, or `None` if the `image-set()` contains non-URL items (e.g. gradients).
pub(crate) fn preferred_image_set_url(raw_block: &str) -> Option<Option<String>> {
    let candidates = parse_image_set(raw_block)?;
    let order = rank_image_set_candidates(&candidates);
    let best = &candidates[order[0]];
    if best.url.is_empty() {
        Some(None)
    } else {
        Some(Some(best.url.clone()))
    }
}

fn process_image_set(
    session: &mut Session,
    document_url: &Url,
    raw_block: &str,
    rule_name: &str,
    prop_name: &str,
) -> Option<String> {
    let candidates = parse_image_set(raw_block)?;

    if session.options.remove_images && is_image_url_prop(prop_name) {
        return Some(format_css_url(EMPTY_IMAGE_DATA_URL));
    }

    let order = rank_image_set_candidates(&candidates);
    let mut fallback_remote: Option<(String, f64)> = None;

    for idx in order {
        let candidate = &candidates[idx];
        if candidate.url.is_empty() {
            continue;
        }
        let resolved_url: Url = resolve_url(document_url, &candidate.url);

        if session.options.output_format == MonolithOutputFormat::MHTML {
            if session.is_allowed(&resolved_url, &url_request(rule_name)) {
                session.log_asset_url_as(&resolved_url, url_mode(rule_name));
                return Some(format_css_image(
                    &format_css_url(resolved_url.as_ref()),
                    candidate.resolution,
                ));
            }
        } else {
            match session.retrieve_for(
                document_url,
                &resolved_url,
                url_mode(rule_name),
                &url_request(rule_name),
            ) {
                Ok(Some((data, final_url, media_type, charset))) => {
                    let data_url = create_data_url(
                        &media_type,
                        &charset,
                        data,
                        &final_url,
                        resolved_url.fragment(),
                    );
                    return Some(format_css_image(
                        &format_css_url(&data_url),
                        candidate.resolution,
                    ));
                }
                Ok(None) => {}
                Err(_) => {
                    if fallback_remote.is_none()
                        && (resolved_url.scheme() == "http" || resolved_url.scheme() == "https")
                    {
                        fallback_remote = Some((resolved_url.to_string(), candidate.resolution));
                    }
                }
            }
        }
    }

    match fallback_remote {
        Some((remote, resolution)) => Some(format_css_image(&format_css_url(&remote), resolution)),
        None => Some(format_css_url("")),
    }
}

/// image-set() takes URLs as plain strings too, e.g. image-set("a.png" 1x, "b.png" 2x)
pub(crate) fn is_image_set_function(func_name: &str) -> bool {
    func_name.eq_ignore_ascii_case("image-set")
        || func_name.eq_ignore_ascii_case("-webkit-image-set")
}

pub fn is_image_url_prop(prop_name: &str) -> bool {
    CSS_PROPS_WITH_IMAGE_URLS
        .iter()
        .any(|p| prop_name.eq_ignore_ascii_case(p))
}

const FONT_FACE_RULE: &str = "font-face";
const PROPERTY_RULE: &str = "property";
pub(crate) const NAMESPACE_RULE: &str = "namespace";

/// How what url() points at gets requested: fonts in CORS mode, everything else not.
/// What url()s are for, when it comes to policies (see csp.rs).
fn url_request(rule_name: &str) -> Request<'static> {
    Request::to(match rule_name == FONT_FACE_RULE {
        true => Destination::Font,
        false => Destination::Image,
    })
}

fn url_mode(rule_name: &str) -> RequestMode {
    match rule_name == FONT_FACE_RULE {
        true => RequestMode::FONT,
        false => RequestMode::NoCors,
    }
}

/// Number of the attribute selector, the same one for the same selector
fn attribute_selector_number(session: &mut Session, selector: AttributeSelector) -> usize {
    let next_number = session.attribute_selectors.len();

    *session
        .attribute_selectors
        .entry(selector)
        .or_insert(next_number)
}

/// Parses what's in :is(), if it's an attribute selector that has been rewritten already, when the
/// page was saved before
fn parse_rewritten_attribute_selector(parser: &mut Parser) -> Result<(), ParseError<()>> {
    parser.expect_square_bracket_block()?;
    parser.parse_nested_block(AttributeSelector::parse)?;
    parser.expect_comma()?;
    parser.expect_square_bracket_block()?;
    parser.parse_nested_block(|parser| {
        parser.expect_ident_matching(MATCHES_ATTRIBUTE)?;
        if *parser.next()? != Token::IncludeMatch {
            return Err(ParseError::unexpected_token());
        }
        match parser.expect_string()?.parse::<usize>() {
            Ok(_) => Ok(()),
            Err(_) => Err(ParseError::unexpected_token()),
        }
    })
}

/// Whether a colon comes next, the way it does after names of properties
fn is_followed_by_colon(parser: &mut Parser) -> bool {
    let state = parser.state();
    let is_followed_by_colon = parser.next().is_ok_and(|token| *token == Token::Colon);
    parser.reset(&state);

    is_followed_by_colon
}

/// Embeds what given CSS refers to, and rewrites attribute selectors in it (see
/// AttributeSelector), unless rewrite_selectors is false: what's in values can't be selectors
pub fn process_css(
    session: &mut Session,
    document_url: &Url,
    parser: &mut Parser,
    rule_name: &str,
    prop_name: &str,
    func_name: &str,
    rewrite_selectors: bool,
) -> Result<String, ParseError<String>> {
    let mut result: String = "".to_string();

    let mut curr_rule: String = rule_name.to_string();
    let mut curr_prop: String = prop_name.to_string();
    // What comes after names of properties are their values, words in those aren't properties
    let mut is_value: bool = !func_name.is_empty();
    // Values of custom properties can be anything, what looks like attribute selectors included,
    // and so can what's in @property rules (initial-value)
    let mut is_custom_property_value: bool = false;
    let mut is_property_rule: bool = false;
    // Namespaces are named by URLs that aren't there to be requested
    let mut is_namespace_rule: bool = rule_name == NAMESPACE_RULE;
    let mut token: &Token;
    let mut token_offset: SourcePosition;

    loop {
        token_offset = parser.position();
        token = match parser.next_including_whitespace_and_comments() {
            Ok(token) => token,
            Err(_) => {
                break;
            }
        };
        let rewrites_selectors: bool =
            rewrite_selectors && !is_custom_property_value && !is_property_rule;

        match *token {
            Token::Comment(_) => {
                let token_slice = parser.slice_from(token_offset);
                // Source maps don't come along (see source_maps.rs)
                if !is_source_map_comment(token_slice) {
                    result.push_str(token_slice);
                }
            }
            Token::Semicolon => {
                is_custom_property_value = false;
                is_property_rule = false;
                is_namespace_rule = false;
                is_value = !func_name.is_empty();
                result.push(';')
            }
            Token::Colon => {
                is_value = true;
                result.push(':')
            }
            Token::Comma => result.push(','),
            Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                if session.options.remove_fonts && curr_rule.eq_ignore_ascii_case(FONT_FACE_RULE) {
                    continue;
                }

                let closure: &str = if token == &Token::ParenthesisBlock {
                    result.push('(');
                    ")"
                } else if token == &Token::SquareBracketBlock {
                    result.push('[');
                    "]"
                } else {
                    result.push('{');
                    "}"
                };

                // Attribute selectors that test what's about to get rewritten also match by the
                // number that elements get for having had it (see AttributeSelector)
                if closure == "]"
                    && rewrites_selectors
                    && let Ok(selector) = parser
                        .try_parse(|parser| parser.parse_nested_block(AttributeSelector::parse))
                {
                    // The selector is going in as it was, its "[" included
                    result.pop();
                    result.push_str(&format!(
                        ":is({}, [{}~=\"{}\"])",
                        parser.slice_from(token_offset),
                        MATCHES_ATTRIBUTE,
                        attribute_selector_number(session, selector)
                    ));
                    continue;
                }

                let block_css: String =
                    if closure == "}" && curr_rule.eq_ignore_ascii_case(FONT_FACE_RULE) {
                        let raw_block = read_nested_block(parser);
                        process_font_face_block(session, document_url, &raw_block)
                    } else {
                        // What's inside of @font-face blocks is about fonts, all the way down
                        let block_rule: &str = if curr_rule.eq_ignore_ascii_case(FONT_FACE_RULE) {
                            FONT_FACE_RULE
                        } else {
                            rule_name
                        };
                        parser
                            .parse_nested_block(|parser| {
                                process_css(
                                    session,
                                    document_url,
                                    parser,
                                    block_rule,
                                    curr_prop.as_str(),
                                    func_name,
                                    rewrites_selectors,
                                )
                            })
                            .unwrap()
                    };
                result.push_str(block_css.as_str());

                result.push_str(closure);
                if closure == "}" {
                    is_property_rule = false;
                    is_value = !func_name.is_empty();
                }
            }
            Token::CloseParenthesis => result.push(')'),
            Token::CloseSquareBracket => result.push(']'),
            Token::CloseCurlyBracket => result.push('}'),
            Token::IncludeMatch => result.push_str("~="),
            Token::DashMatch => result.push_str("|="),
            Token::PrefixMatch => result.push_str("^="),
            Token::SuffixMatch => result.push_str("$="),
            Token::SubstringMatch => result.push_str("*="),
            Token::CDO => result.push_str("<!--"),
            Token::CDC => result.push_str("-->"),
            Token::WhiteSpace(value) => {
                result.push_str(value);
            }
            // div...
            Token::Ident(ref value) => {
                curr_rule = "".to_string();
                if !is_value {
                    curr_prop = value.to_string();
                }
                let is_custom_prop = value.starts_with("--");
                // As written: serializing it again could lose what separates escapes from what follows
                result.push_str(parser.slice_from(token_offset));
                // Names of elements can't start with "-", this can only be a custom property
                if is_custom_prop && is_followed_by_colon(parser) {
                    is_custom_property_value = true;
                }
            }
            // @import, @font-face, @charset, @media...
            Token::AtKeyword(ref value) => {
                // Names of rules and functions are case-insensitive
                curr_rule = value.to_ascii_lowercase();
                is_property_rule = value.eq_ignore_ascii_case(PROPERTY_RULE);
                is_namespace_rule = value.eq_ignore_ascii_case(NAMESPACE_RULE);
                if session.options.remove_fonts && curr_rule == FONT_FACE_RULE {
                    continue;
                }
                result.push('@');
                result.push_str(value);
            }
            Token::Hash(_) => result.push_str(parser.slice_from(token_offset)),
            Token::QuotedString(ref value) => {
                if curr_rule == "import" {
                    // Reset current at-rule value
                    curr_rule = "".to_string();

                    // Skip empty import values
                    if value.is_empty() {
                        result.push_str("''");
                        continue;
                    }

                    result.push_str(&import_stylesheet(session, document_url, value));
                } else if is_namespace_rule || (func_name == "url" && value.starts_with('#')) {
                    // Neither names of namespaces nor references to elements of the document (such
                    // as SVG filters) are assets
                    result.push_str(format_quoted_string(value).as_str());
                } else if func_name == "url" || is_image_set_function(func_name) {
                    // Strings in image-set() are URLs, same as the ones in url()
                    // image-set() is invalid without something in the URL's place,
                    // unlike url(), which can be left empty
                    let is_image_set: bool = is_image_set_function(func_name);

                    // Skip empty url()'s
                    if value.is_empty() {
                        if is_image_set {
                            result.push_str(&format_quoted_string(""));
                        }
                        continue;
                    }

                    if session.options.remove_images && is_image_url_prop(curr_prop.as_str()) {
                        result.push_str(format_quoted_string(EMPTY_IMAGE_DATA_URL).as_str());
                    } else {
                        let resolved_url: Url = resolve_url(document_url, value);

                        if session.options.output_format != MonolithOutputFormat::MHTML {
                            match session.retrieve_for(
                                document_url,
                                &resolved_url,
                                url_mode(rule_name),
                                &url_request(rule_name),
                            ) {
                                // Fonts other origins don't allow the page to use don't get used
                                Ok(None) => result.push_str(&format_quoted_string("")),
                                Ok(Some((data, final_url, media_type, charset))) => {
                                    let data_url = create_data_url(
                                        &media_type,
                                        &charset,
                                        data,
                                        &final_url,
                                        resolved_url.fragment(),
                                    );
                                    result.push_str(format_quoted_string(&data_url).as_str());
                                }
                                Err(_) => {
                                    // Keep remote reference if unable to retrieve the asset
                                    if resolved_url.scheme() == "http"
                                        || resolved_url.scheme() == "https"
                                    {
                                        result.push_str(
                                            format_quoted_string(resolved_url.as_ref()).as_str(),
                                        );
                                    } else if is_image_set {
                                        result.push_str(&format_quoted_string(""));
                                    }
                                }
                            }
                        } else {
                            if session.is_allowed(&resolved_url, &url_request(rule_name)) {
                                result
                                    .push_str(format_quoted_string(resolved_url.as_ref()).as_str());
                                session.log_asset_url_as(&resolved_url, url_mode(rule_name));
                            } else {
                                result.push_str(&format_quoted_string(""));
                            }
                        }
                    }
                } else {
                    result.push_str(format_quoted_string(value).as_str());
                }
            }
            // As written: parsed values are of limited precision, and ones like the "1E00" of
            // "U+1E00-1E9F" aren't even meant to be numbers
            Token::Number { .. } | Token::Percentage { .. } | Token::Dimension { .. } => {
                result.push_str(parser.slice_from(token_offset));
            }
            // #selector, #id...
            Token::IDHash(_) => {
                curr_rule = "".to_string();
                result.push_str(parser.slice_from(token_offset));
            }
            // url()
            Token::UnquotedUrl(ref value) => {
                let is_import: bool = curr_rule == "import";

                if is_import {
                    // Reset current at-rule value
                    curr_rule = "".to_string();
                }

                // Skip empty url()'s
                if value.is_empty() {
                    result.push_str("url()");
                    continue;
                } else if !is_import && value.starts_with("#") {
                    result.push_str("url(");
                    result.push_str(value);
                    result.push(')');
                    continue;
                } else if is_namespace_rule {
                    result.push_str(parser.slice_from(token_offset));
                    continue;
                }

                result.push_str("url(");
                if is_import {
                    result.push_str(&import_stylesheet(session, document_url, value));
                } else if is_image_url_prop(curr_prop.as_str()) && session.options.remove_images {
                    result.push_str(format_quoted_string(EMPTY_IMAGE_DATA_URL).as_str());
                } else {
                    let full_url: Url = resolve_url(document_url, value);

                    if session.options.output_format != MonolithOutputFormat::MHTML {
                        match session.retrieve_for(
                            document_url,
                            &full_url,
                            url_mode(rule_name),
                            &url_request(rule_name),
                        ) {
                            // Fonts other origins don't allow the page to use don't get used
                            Ok(None) => result.push_str(&format_quoted_string("")),
                            Ok(Some((data, final_url, media_type, charset))) => {
                                let data_url = create_data_url(
                                    &media_type,
                                    &charset,
                                    data,
                                    &final_url,
                                    full_url.fragment(),
                                );
                                result.push_str(format_quoted_string(&data_url).as_str());
                            }
                            Err(_) => {
                                // Keep remote reference if unable to retrieve the asset
                                if full_url.scheme() == "http" || full_url.scheme() == "https" {
                                    result
                                        .push_str(format_quoted_string(full_url.as_ref()).as_str());
                                }
                            }
                        }
                    } else {
                        if session.is_allowed(&full_url, &url_request(rule_name)) {
                            result.push_str(format_quoted_string(full_url.as_ref()).as_str());
                            session.log_asset_url_as(&full_url, url_mode(rule_name));
                        } else {
                            result.push_str(&format_quoted_string(""));
                        }
                    }
                }
                result.push(')');
            }
            // =
            Token::Delim(ref value) => result.push(*value),
            Token::Function(ref name) => {
                let function_name: &str = &name.clone();

                // What's been rewritten when the page was saved before stays as it is, the
                // elements have their numbers already
                if rewrites_selectors
                    && function_name.eq_ignore_ascii_case("is")
                    && parser
                        .try_parse(|parser| {
                            parser.parse_nested_block(parse_rewritten_attribute_selector)
                        })
                        .is_ok()
                {
                    result.push_str(parser.slice_from(token_offset));
                    continue;
                }

                if is_image_set_function(function_name) {
                    let raw_block = read_nested_block(parser);
                    if let Some(embedded) = process_image_set(
                        session,
                        document_url,
                        &raw_block,
                        rule_name,
                        curr_prop.as_str(),
                    ) {
                        result.push_str(&embedded);
                        continue;
                    }

                    result.push_str(function_name);
                    result.push('(');
                    let mut fallback_parser = Parser::new(&raw_block);
                    let block_css: String = process_css(
                        session,
                        document_url,
                        &mut fallback_parser,
                        rule_name,
                        curr_prop.as_str(),
                        &function_name.to_ascii_lowercase(),
                        rewrites_selectors,
                    )
                    .unwrap();
                    result.push_str(block_css.as_str());
                    result.push(')');
                    continue;
                }

                result.push_str(function_name);
                result.push('(');

                let function_rule: &str = if rule_name == FONT_FACE_RULE {
                    FONT_FACE_RULE
                } else if is_namespace_rule {
                    NAMESPACE_RULE
                } else {
                    curr_rule.as_str()
                };
                let block_css: String = parser
                    .parse_nested_block(|parser| {
                        process_css(
                            session,
                            document_url,
                            parser,
                            function_rule,
                            curr_prop.as_str(),
                            &function_name.to_ascii_lowercase(),
                            rewrites_selectors,
                        )
                    })
                    .unwrap();
                result.push_str(block_css.as_str());

                result.push(')');
            }
            Token::BadUrl(_) | Token::BadString(_) => {}
        }
    }

    // Ensure empty CSS is really empty
    if !result.is_empty() && result.trim().is_empty() {
        result = result.trim().to_string()
    }

    Ok(result)
}

/// Minimum length of an embedded `data:` URL to hoist into a CSS custom property when repeated.
const MIN_DEDUP_DATA_URL_LEN: usize = 64;
const CSS_VAR_PREFIX: &str = "--monolith-";
/// Element CSS properties whose `url(...)` values can safely be replaced with `var(--monolith-N)`.
/// Excludes `@counter-style` descriptors, where `var()` is not valid CSS.
const CSS_DEDUPLICABLE_IMAGE_PROPS: &[&str] = &[
    "background",
    "background-image",
    "border-image",
    "border-image-source",
    "content",
    "cursor",
    "list-style",
    "list-style-image",
    "mask",
    "mask-image",
    "-webkit-mask",
    "-webkit-mask-image",
];

fn is_deduplicable_image_prop(prop_name: &str) -> bool {
    CSS_DEDUPLICABLE_IMAGE_PROPS
        .iter()
        .any(|p| prop_name.eq_ignore_ascii_case(p))
}

fn is_descriptor_at_rule(rule_name: &str) -> bool {
    matches!(
        rule_name,
        "font-face"
            | "counter-style"
            | "property"
            | "font-feature-values"
            | "font-palette-values"
            | "page"
            | "position-try"
    )
}

fn is_deduplicable_data_url(url: &str) -> bool {
    url.len() >= MIN_DEDUP_DATA_URL_LEN
        && url
            .get(..5)
            .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
        && !url.to_ascii_lowercase().contains("</style")
}

fn parse_single_string_url_args(parser: &mut Parser) -> Option<String> {
    parser
        .parse_nested_block(|nested| -> Result<Option<String>, ParseError<()>> {
            let Ok(s) = nested.expect_string().map(|s| s.to_string()) else {
                consume_block(nested);
                return Ok(None);
            };
            if nested.next().is_ok() {
                consume_block(nested);
                return Ok(None);
            }
            Ok(Some(s))
        })
        .unwrap_or(None)
}

/// Reads what's left of url() or of image-set() with a single image in it (see process_image_set()),
/// returns the URL and the resolution of the image. Goes past any other function.
fn parse_css_image_args(parser: &mut Parser, func_name: &str) -> Option<(String, f64)> {
    if func_name.eq_ignore_ascii_case("url") {
        return parse_single_string_url_args(parser).map(|url| (url, 1.0));
    }
    let raw_block = read_nested_block(parser);
    if !is_image_set_function(func_name) {
        return None;
    }
    match parse_image_set(&raw_block)?.as_slice() {
        [image] if image.media_type.is_none() => Some((image.url.clone(), image.resolution)),
        _ => None,
    }
}

#[derive(Default)]
pub(crate) struct CssImageCollector {
    counts: HashMap<String, usize>,
    order: Vec<String>,
    next_var_index: usize,
}

impl CssImageCollector {
    pub(crate) fn scan(&mut self, css: &str) {
        let mut parser = Parser::new(css);
        self.scan_parser(&mut parser);
    }

    fn record(&mut self, url: &str) {
        if !is_deduplicable_data_url(url) {
            return;
        }
        if let Some(count) = self.counts.get_mut(url) {
            *count += 1;
        } else {
            self.counts.insert(url.to_string(), 1);
            self.order.push(url.to_string());
        }
    }

    fn observe_ident(&mut self, ident: &str) {
        if let Some(suffix) = ident.strip_prefix(CSS_VAR_PREFIX)
            && let Ok(index) = suffix.parse::<usize>()
        {
            self.next_var_index = self.next_var_index.max(index.saturating_add(1));
        }
    }

    fn scan_parser(&mut self, parser: &mut Parser) {
        let mut is_descriptor_rule = false;
        let mut curr_prop = String::new();
        let mut is_value = false;

        while let Ok(token) = parser.next_including_whitespace_and_comments() {
            let token = token.clone();
            match token {
                Token::Semicolon => {
                    is_descriptor_rule = false;
                    curr_prop.clear();
                    is_value = false;
                }
                Token::Colon => {
                    is_value = true;
                }
                Token::Ident(ref value) => {
                    self.observe_ident(value);
                    if !is_value {
                        curr_prop = value.to_string();
                    }
                }
                Token::AtKeyword(ref value) => {
                    is_descriptor_rule = is_descriptor_at_rule(&value.to_ascii_lowercase());
                }
                Token::CurlyBracketBlock => {
                    if !is_descriptor_rule {
                        let _ = parser.parse_nested_block(|nested| -> Result<(), ParseError<()>> {
                            self.scan_parser(nested);
                            Ok(())
                        });
                    } else {
                        let _ = read_nested_block(parser);
                    }
                    is_descriptor_rule = false;
                    curr_prop.clear();
                    is_value = false;
                }
                Token::ParenthesisBlock | Token::SquareBracketBlock => {
                    let _ = read_nested_block(parser);
                }
                Token::UnquotedUrl(ref value) => {
                    if is_value && is_deduplicable_image_prop(&curr_prop) {
                        self.record(value);
                    }
                }
                Token::Function(ref name) => {
                    if is_value && is_deduplicable_image_prop(&curr_prop) {
                        if let Some((url_str, _)) = parse_css_image_args(parser, name) {
                            self.record(&url_str);
                        }
                    } else {
                        let _ = read_nested_block(parser);
                    }
                }
                _ => {}
            }
        }
    }

    /// Builds the deduplication table: `(url -> var_name)` plus deterministic `(var_name, url)`
    /// list in order of first appearance. Only URLs appearing 2+ times are included.
    pub(crate) fn build(self) -> (HashMap<String, String>, Vec<(String, String)>) {
        let mut vars: HashMap<String, String> = HashMap::new();
        let mut entries: Vec<(String, String)> = Vec::new();
        let mut next_index = self.next_var_index;

        for url in self.order {
            if self.counts.get(&url).copied().unwrap_or(0) < 2 {
                continue;
            }
            let var_name = format!("{}{}", CSS_VAR_PREFIX, next_index);
            next_index += 1;
            vars.insert(url.clone(), var_name.clone());
            entries.push((var_name, url));
        }

        (vars, entries)
    }
}

pub(crate) fn replace_css_image_data_urls(
    css: &str,
    vars: &HashMap<String, String>,
) -> Option<String> {
    if vars.is_empty() {
        return None;
    }
    let mut parser = Parser::new(css);
    let mut out = String::new();
    let mut changed = false;
    rewrite_css_image_urls(&mut parser, vars, &mut out, &mut changed);
    changed.then_some(out)
}

fn rewrite_css_image_urls(
    parser: &mut Parser,
    vars: &HashMap<String, String>,
    out: &mut String,
    changed: &mut bool,
) {
    let mut copied_until = parser.position();
    let mut is_descriptor_rule = false;
    let mut curr_prop = String::new();
    let mut is_value = false;

    loop {
        let before_token = parser.state();
        let Ok(token) = parser.next_including_whitespace_and_comments() else {
            break;
        };
        let token = token.clone();
        match token {
            Token::Semicolon => {
                is_descriptor_rule = false;
                curr_prop.clear();
                is_value = false;
            }
            Token::Colon => {
                is_value = true;
            }
            Token::Ident(ref value) => {
                if !is_value {
                    curr_prop = value.to_string();
                }
            }
            Token::AtKeyword(ref value) => {
                is_descriptor_rule = is_descriptor_at_rule(&value.to_ascii_lowercase());
            }
            Token::CurlyBracketBlock => {
                if !is_descriptor_rule {
                    let after_open_state = parser.state();
                    let after_open_pos = parser.position();
                    let mut inner = String::new();
                    let mut inner_changed = false;
                    let _ = parser.parse_nested_block(|nested| -> Result<(), ParseError<()>> {
                        rewrite_css_image_urls(nested, vars, &mut inner, &mut inner_changed);
                        Ok(())
                    });
                    if inner_changed {
                        let has_close = parser.slice_from(after_open_pos).ends_with('}');
                        let after_block_state = parser.state();
                        parser.reset(&after_open_state);
                        out.push_str(parser.slice_from(copied_until));
                        out.push_str(&inner);
                        if has_close {
                            out.push('}');
                        }
                        parser.reset(&after_block_state);
                        copied_until = parser.position();
                        *changed = true;
                    }
                } else {
                    let _ = read_nested_block(parser);
                }
                is_descriptor_rule = false;
                curr_prop.clear();
                is_value = false;
            }
            Token::ParenthesisBlock | Token::SquareBracketBlock => {
                let _ = read_nested_block(parser);
            }
            Token::UnquotedUrl(ref value) => {
                if is_value
                    && is_deduplicable_image_prop(&curr_prop)
                    && let Some(var_name) = vars.get(value.as_ref())
                {
                    let after_token = parser.state();
                    parser.reset(&before_token);
                    out.push_str(parser.slice_from(copied_until));
                    out.push_str("var(");
                    out.push_str(var_name);
                    out.push(')');
                    parser.reset(&after_token);
                    copied_until = parser.position();
                    *changed = true;
                }
            }
            Token::Function(ref name) => {
                let extracted = if is_value && is_deduplicable_image_prop(&curr_prop) {
                    parse_css_image_args(parser, name)
                } else {
                    let _ = read_nested_block(parser);
                    None
                };
                if let Some((url_str, resolution)) = extracted
                    && let Some(var_name) = vars.get(&url_str)
                {
                    let after_token = parser.state();
                    parser.reset(&before_token);
                    out.push_str(parser.slice_from(copied_until));
                    out.push_str(&format_css_image(&format!("var({})", var_name), resolution));
                    parser.reset(&after_token);
                    copied_until = parser.position();
                    *changed = true;
                }
            }
            _ => {}
        }
    }

    if *changed {
        out.push_str(parser.slice_from(copied_until));
    }
}

/// Formats deduplicated CSS image custom property declarations for injection into `<head>`.
/// Uses `:root` for broad browser/renderer compatibility; switching to `@property` later
/// only requires changing this function.
pub(crate) fn format_css_image_variables(entries: &[(String, String)]) -> String {
    let mut css = String::from(":root{");
    for (var_name, data_url) in entries {
        css.push_str(var_name);
        css.push_str(":url(");
        css.push_str(&format_quoted_string(data_url));
        css.push_str(");");
    }
    css.push('}');
    css
}
