use markup5ever_rcdom::{Handle, Node, NodeData, RcDom};
use std::collections::HashMap;
use std::rc::Rc;

use crate::html::{
    create_html_element, create_text_node, find_nodes, get_node_attr, get_node_name,
    get_parent_node, is_favicon, retain_node_attrs, set_node_attr,
};

/// Anything shorter than this isn't considered to be an article
const MIN_ARTICLE_LENGTH: usize = 250;
/// Anything shorter than this isn't considered to be a paragraph
const MIN_PARAGRAPH_LENGTH: usize = 25;
/// Ancestors of a paragraph that get credit for it
const SCORED_ANCESTORS: usize = 5;
/// Ancestors scoring this much of what the best element got take its place
const PROMOTION_RATIO: f64 = 0.75;
const SIBLING_MIN_SCORE: f64 = 10.0;
const SIBLING_SCORE_RATIO: f64 = 0.2;
const SIBLING_MIN_PARAGRAPH_LENGTH: usize = 80;
const SIBLING_MAX_LINK_DENSITY: f64 = 0.25;
/// Pages whose overall link density reaches this are listings/feeds, not prose articles
const PROSE_MAX_LINK_DENSITY: f64 = 0.45;
/// Short blocks made up mostly of links are lists of related articles and such
const CLUTTER_MAX_LENGTH: usize = 500;
const CLUTTER_MIN_LINK_DENSITY: f64 = 0.5;

/// Elements that never make it into the simplified document
const REMOVED_ELEMENTS: [&str; 22] = [
    "aside", "button", "canvas", "dialog", "embed", "footer", "form", "frame", "frameset",
    "iframe", "input", "link", "menu", "meta", "nav", "noscript", "object", "script", "select",
    "style", "template", "textarea",
];
const REMOVED_ROLES: [&str; 8] = [
    "alert",
    "alertdialog",
    "banner",
    "complementary",
    "contentinfo",
    "dialog",
    "menu",
    "navigation",
];
/// Words in class names and IDs that suggest the element isn't a part of the article
const UNLIKELY_WORDS: [&str; 37] = [
    "ad",
    "advert",
    "advertisement",
    "banner",
    "breadcrumb",
    "citation",
    "comment",
    "cookie",
    "disqus",
    "downvote",
    "downvoter",
    "footer",
    "header",
    "masthead",
    "menu",
    "modal",
    "nav",
    "navbar",
    "navigation",
    "newsletter",
    "pagination",
    "popup",
    "promo",
    "related",
    "share",
    "sharing",
    "sidebar",
    "social",
    "sponsor",
    "sponsored",
    "subscribe",
    "subscription",
    "tag",
    "toolbar",
    "upvote",
    "upvoter",
    "widget",
];
/// Words in class names and IDs that suggest the element is (a part of) the article
const LIKELY_WORDS: [&str; 10] = [
    "article", "blog", "body", "content", "entry", "main", "markdown", "post", "prose", "story",
];
/// Words in class names and IDs of site-branding headings that aren't the page's real title
const BRANDING_WORDS: [&str; 3] = ["brand", "logo", "masthead"];
/// Characters that give away utility classes, like the ones of Tailwind, e.g. "md:p-4", "w-1/2",
/// or "[--top:var(--header-h)]": those describe looks, and say nothing about what the element is
const UTILITY_CLASS_CHARS: [char; 8] = ['!', '(', '.', '/', ':', '=', '@', '['];
/// Elements that contain a paragraph's worth of text on their own
const TEXT_BLOCKS: [&str; 4] = ["blockquote", "p", "pre", "td"];
/// Elements that stop a DIV from being treated as a paragraph
const BLOCK_ELEMENTS: [&str; 12] = [
    "article",
    "blockquote",
    "div",
    "dl",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
    "h1",
    "h2",
];
/// Elements that cannot validly appear directly inside BODY without their enclosing container
const STRUCTURAL_CHILDREN: [&str; 12] = [
    "caption", "col", "colgroup", "dd", "dt", "li", "tbody", "td", "tfoot", "th", "thead", "tr",
];
const MEDIA_ELEMENTS: [&str; 6] = ["audio", "img", "picture", "pre", "svg", "video"];
/// Elements that are of no use once they end up with nothing in them
const REMOVED_IF_EMPTY: [&str; 28] = [
    "a",
    "b",
    "blockquote",
    "center",
    "dd",
    "div",
    "dl",
    "dt",
    "em",
    "figcaption",
    "figure",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "i",
    "li",
    "main",
    "ol",
    "p",
    "section",
    "small",
    "span",
    "strong",
    "ul",
];
const HEADINGS: [&str; 6] = ["h1", "h2", "h3", "h4", "h5", "h6"];
const CLUTTER_CANDIDATES: [&str; 5] = ["div", "ol", "section", "table", "ul"];
/// What's left of widgets that were supposed to get brought to life by JavaScript
const PLACEHOLDER_TEXTS: [&str; 3] = ["loading", "loading...", "loading\u{2026}"];
/// Labels of blocks with links to other articles, which outlive their links getting removed
const LEFTOVER_LABELS: [&str; 9] = [
    "from your site articles",
    "keep reading",
    "more from this author",
    "read more",
    "read next",
    "recommended",
    "related articles",
    "related articles around the web",
    "you may also like",
];
/// Words in class names and IDs of what's right below the title, summing up the article
const SUBTITLE_WORDS: [&str; 7] = [
    "dek",
    "deck",
    "standfirst",
    "subhead",
    "subheadline",
    "subheading",
    "subtitle",
];
const BYLINE_WORDS: [&str; 2] = ["author", "byline"];
const MAX_BYLINE_LENGTH: usize = 100;
const MAX_SUBTITLE_LENGTH: usize = 300;
/// How many elements away from the title a subtitle can be
const MAX_SUBTITLE_DISTANCE: usize = 12;
/// What usually separates the title of a page from the name of the website
const TITLE_SEPARATORS: [&str; 5] = [" - ", " | ", " \u{b7} ", " \u{2013} ", " \u{2014} "];
const KEPT_ATTRIBUTES: [&str; 12] = [
    "alt", "cite", "colspan", "datetime", "dir", "href", "id", "lang", "rowspan", "src", "srcset",
    "title",
];
const LAZY_SRC_ATTRS: [&str; 3] = ["data-src", "data-lazy-src", "data-original"];
const LAZY_SRCSET_ATTRS: [&str; 2] = ["data-srcset", "data-lazy-srcset"];

/// Code with lines shorter than this fits on paper at its usual size
const MIN_MEASURED_COLUMNS: usize = 60;

const STYLES: &str = "\
:root { color-scheme: light dark; }
body { font: 1.0625rem/1.65 system-ui, -apple-system, sans-serif; margin: 2rem auto; max-width: 44rem; padding: 0 1.25rem 8rem; }
h1, h2, h3, h4 { line-height: 1.25; }
li h2, li h3, li h4 { font-size: 1.05em; margin: 0 0 0.15rem; }
hr { border: 0; border-top: 1px solid color-mix(in srgb, currentcolor 20%, transparent); margin: 1.5rem 0; }
a { text-underline-offset: 0.15em; }
ol, ul { padding-left: 1.5rem; }
li + li { margin-top: 0.65rem; }
details ul li + li, details ol li + li { margin-top: 0.2rem; }
details { margin: 0.25rem 0; }
summary { cursor: pointer; }
img, video { height: auto; max-width: 100%; }
svg { max-width: 100%; }
svg[viewBox] { height: auto; }
video { display: block; width: 100%; }
figure img { display: block; }
figure { margin: 1rem 0; }
pre { background: color-mix(in srgb, currentcolor 6%, transparent); border-radius: 0.35rem; overflow-x: auto; padding: 0.85rem 1rem; }
pre, code { font-size: 0.9em; }
blockquote { border-left: 0.25rem solid color-mix(in srgb, currentcolor 30%, transparent); margin-left: 0; opacity: 0.85; padding-left: 1rem; }
table { border-collapse: collapse; margin: 1rem 0; }
table:has(th) { display: block; overflow-x: auto; }
table:has(th) th, table:has(th) td { border: 1px solid color-mix(in srgb, currentcolor 20%, transparent); padding: 0.35rem 0.6rem; text-align: left; vertical-align: top; }
table:has(th) th { background: color-mix(in srgb, currentcolor 6%, transparent); }
table:not(:has(th)) { width: 100%; }
table:not(:has(th)) td { padding: 0.15rem 0.5rem 0.15rem 0; vertical-align: top; }
table:not(:has(th)) td:empty { padding: 0; }
table:not(:has(th)) tr:has(+ tr:empty) td { padding-bottom: 0.9rem; }
@media print {
  pre { font-size: min(0.9em, calc(min(100vw - 2.5rem, 44rem) / (var(--columns, 1) * 0.62))); overflow: visible; }
  pre code { font-size: inherit; }
  details::details-content { content-visibility: visible; display: block; height: auto; }
}
";

/// Turns the document into a simplified version of itself, the way reader modes of browsers do:
/// just the article and its title, without anything else that surrounds it on the page.
/// Returns false if hardly any text is left, which is what pages that rely on JavaScript end up with.
pub fn simplify_document(dom: &RcDom, add_styles: bool) -> bool {
    let html_nodes = find_nodes(&dom.document, vec!["html", "body"]);
    let Some(body) = html_nodes.first() else {
        return false; // Framesets don't have any contents to work with
    };
    let head_nodes = find_nodes(&dom.document, vec!["html", "head"]);
    let Some(head) = head_nodes.first() else {
        return false;
    };

    let title: Option<String> = page_title(head, body);
    let subtitle: Option<String> = find_subtitle(body);
    let byline: Option<String> = find_byline(head, body);

    place_streamed_contents(body);
    remove_hard_distractions(body, false);
    let mut removed_unlikely: Vec<(Handle, Vec<Handle>)> = Vec::new();
    remove_unlikely_distractions(body, &mut removed_unlikely);

    // Pages with nothing that resembles an article simply get whatever is left of them;
    // if stripping unlikely class/id names left hardly any text, restore them and retry
    let article = find_article(body).or_else(|| {
        if text_length(body) < MIN_ARTICLE_LENGTH && !removed_unlikely.is_empty() {
            for (parent, children) in removed_unlikely.into_iter().rev() {
                set_children(&parent, children);
            }
            find_article(body)
        } else {
            None
        }
    });
    if let Some(article) = article {
        set_children(body, article);
    }
    for root in find_nodes(&dom.document, vec!["html"]).iter() {
        retain_node_attrs(root, &KEPT_ATTRIBUTES);
    }
    retain_node_attrs(body, &KEPT_ATTRIBUTES);

    // Link-density clutter removal only applies to prose articles; on link-heavy listings,
    // directories, and news aggregators, link blocks are the primary content
    let is_prose =
        text_length(body) >= MIN_ARTICLE_LENGTH && link_density(body) < PROSE_MAX_LINK_DENSITY;
    tidy_children(dom, body, is_prose);
    let has_text: bool = text_length(body) >= MIN_ARTICLE_LENGTH;

    let mut has_new_title = false;
    if let Some(title) = title
        && !has_descendant(body, &["h1"])
    {
        let heading = create_html_element(dom, "h1");
        set_children(&heading, vec![create_text_node(&title)]);
        let mut children = vec![heading];
        children.extend(body.children.take());
        set_children(body, children);
        has_new_title = true;
    }
    let details = if is_prose {
        [subtitle, byline]
    } else {
        [None, None]
    };
    add_below_title(dom, body, details, has_new_title);

    if add_styles {
        measure_code(body);
    }
    normalize_doctype(&dom.document);
    simplify_head(dom, head, add_styles);

    has_text
}

/// Simplified documents use modern reader CSS, so normalize any legacy quirks-mode DOCTYPE
fn normalize_doctype(document: &Handle) {
    for child in document.children.borrow_mut().iter_mut() {
        if matches!(child.data, NodeData::Doctype { .. }) {
            let doctype = Node::new(NodeData::Doctype {
                name: "html".into(),
                public_id: Default::default(),
                system_id: Default::default(),
            });
            doctype.parent.set(Some(Rc::downgrade(document)));
            *child = doctype;
        }
    }
}

fn set_children(parent: &Handle, children: Vec<Handle>) {
    for child in children.iter() {
        child.parent.set(Some(Rc::downgrade(parent)));
    }
    *parent.children.borrow_mut() = children;
}

fn is_element(node: &Handle, names: &[&str]) -> bool {
    get_node_name(node).is_some_and(|name| names.iter().any(|n| name.eq_ignore_ascii_case(n)))
}

fn has_descendant(node: &Handle, names: &[&str]) -> bool {
    node.children
        .borrow()
        .iter()
        .any(|child| is_element(child, names) || has_descendant(child, names))
}

fn has_media(node: &Handle) -> bool {
    is_element(node, &MEDIA_ELEMENTS) || has_descendant(node, &MEDIA_ELEMENTS)
}

fn collect_text(node: &Handle, text: &mut String) {
    if let NodeData::Text { ref contents } = node.data {
        text.push_str(&contents.borrow());
    }
    for child in node.children.borrow().iter() {
        collect_text(child, text);
    }
}

/// Text of the element, with all the whitespace being collapsed
fn inner_text(node: &Handle) -> String {
    let mut text = String::new();
    collect_text(node, &mut text);
    text.split_whitespace().collect::<Vec<&str>>().join(" ")
}

fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3040..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2A6DF
    )
}

/// Character count weighting CJK ideographs/kana/hangul as 2, since each carries more meaning
fn effective_length(text: &str) -> usize {
    text.chars().map(|c| if is_cjk(c) { 2 } else { 1 }).sum()
}

fn text_length(node: &Handle) -> usize {
    effective_length(&inner_text(node))
}

fn link_text_length(node: &Handle) -> usize {
    if is_element(node, &["a"]) {
        return text_length(node);
    }
    node.children.borrow().iter().map(link_text_length).sum()
}

/// How much of the element's text belongs to links, from 0 to 1
fn link_density(node: &Handle) -> f64 {
    match text_length(node) {
        0 => 0.0,
        length => link_text_length(node) as f64 / length as f64,
    }
}

/// Words that class names and the ID of the element are made of
fn name_words(node: &Handle) -> Vec<String> {
    let class = get_node_attr(node, "class").unwrap_or_default();
    let id = get_node_attr(node, "id").unwrap_or_default();

    split_into_words(&format!("{class} {id}"))
}

/// Words that class names of the element are made of
fn class_words(node: &Handle) -> Vec<String> {
    split_into_words(&get_node_attr(node, "class").unwrap_or_default())
}

fn split_into_words(names: &str) -> Vec<String> {
    names
        .to_lowercase()
        .split_whitespace()
        .filter(|name| !name.contains(UTILITY_CLASS_CHARS))
        .flat_map(|name| name.split(['-', '_']))
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

/// Plurals count as well, e.g. "comments" as "comment"
fn has_any_word(words: &[String], wanted: &[&str]) -> bool {
    words.iter().any(|word| {
        let singular = word.strip_suffix('s').unwrap_or(word);
        wanted.contains(&word.as_str()) || wanted.contains(&singular)
    })
}

fn collect_all_elements(node: &Handle, elements: &mut Vec<Handle>) {
    for child in node.children.borrow().iter() {
        if get_node_name(child).is_some() {
            elements.push(child.clone());
            collect_all_elements(child, elements);
        }
    }
}

fn first_h1(node: &Handle) -> Option<Handle> {
    node.children.borrow().iter().find_map(|child| {
        if is_element(child, &["h1"]) {
            Some(child.clone())
        } else {
            first_h1(child)
        }
    })
}

/// First H1 that belongs to the page content rather than site chrome or a logo
fn first_content_h1(node: &Handle) -> Option<Handle> {
    node.children.borrow().iter().find_map(|child| {
        if get_node_name(child).is_none()
            || is_hidden(child)
            || is_element(child, &["aside", "footer", "header", "nav"])
        {
            return None;
        }
        if is_element(child, &["h1"]) {
            let words = name_words(child);
            if !has_any_word(&words, &BRANDING_WORDS) && !inner_text(child).is_empty() {
                return Some(child.clone());
            }
            return None;
        }
        first_content_h1(child)
    })
}

fn without_site_name(title: &str, site_name: &str) -> String {
    let mut title = title.to_string();
    for separator in TITLE_SEPARATORS {
        if let Some(rest) = title.strip_suffix(&format!("{separator}{site_name}")) {
            title = rest.to_string();
        }
        if let Some(rest) = title.strip_prefix(&format!("{site_name}{separator}")) {
            title = rest.to_string();
        }
    }
    title
}

fn page_title(head: &Handle, body: &Handle) -> Option<String> {
    // Unlike TITLE elements, content H1s don't tend to have the name of the website in them
    if let Some(heading) = first_content_h1(body) {
        let title = inner_text(&heading);
        if !title.is_empty() {
            return Some(title);
        }
    }

    let head_title = {
        let children = head.children.borrow();
        children
            .iter()
            .find(|n| is_element(n, &["title"]))
            .map(inner_text)
            .map(|title| {
                let site_name: Option<String> = children
                    .iter()
                    .find(|node| get_node_attr(node, "property").as_deref() == Some("og:site_name"))
                    .and_then(|node| get_node_attr(node, "content"));
                match site_name {
                    Some(site_name) => without_site_name(&title, &site_name),
                    None => title,
                }
            })
            .filter(|title| !title.is_empty())
    };
    if head_title.is_some() {
        return head_title;
    }

    first_h1(body)
        .map(|heading| inner_text(&heading))
        .filter(|title| !title.is_empty())
}

/// Top-level elements whose class names or ID contain any of the given words, with fitting text
fn collect_byline_candidates(node: &Handle, in_item: bool, out: &mut Vec<(String, bool)>) {
    for child in node.children.borrow().iter() {
        if get_node_name(child).is_none() || is_hidden(child) {
            continue;
        }
        let child_in_item = in_item || is_element(child, &["li", "tr"]);
        let names = name_words(child);
        if has_any_word(&names, &BYLINE_WORDS) && !has_any_word(&names, &["comment"]) {
            let text = inner_text(child);
            if !text.is_empty()
                && text.chars().count() <= MAX_BYLINE_LENGTH
                && !has_descendant(child, &["details"])
                && !text.contains(" | ")
            {
                out.push((text, child_in_item));
            }
            // Don't double-count nested author spans inside a single byline container
            continue;
        }
        collect_byline_candidates(child, child_in_item, out);
    }
}

/// Has to come right after the title, there's no telling what it is otherwise
fn find_subtitle(body: &Handle) -> Option<String> {
    let mut elements: Vec<Handle> = Vec::new();
    collect_all_elements(body, &mut elements);

    let title = elements.iter().position(|node| is_element(node, &["h1"]))?;
    elements
        .iter()
        .skip(title + 1)
        .take(MAX_SUBTITLE_DISTANCE)
        .find(|node| has_any_word(&name_words(node), &SUBTITLE_WORDS))
        .map(inner_text)
        .filter(|text| !text.is_empty() && text.chars().count() <= MAX_SUBTITLE_LENGTH)
}

/// What's on the page goes first, META tags tend to have the name of the company in them
fn find_byline(head: &Handle, body: &Handle) -> Option<String> {
    let mut candidates: Vec<(String, bool)> = Vec::new();
    collect_byline_candidates(body, false, &mut candidates);

    // Feeds and link aggregators repeat a byline on every item; none of them is the page author
    let dom_byline = if candidates.len() <= 2 {
        candidates
            .into_iter()
            .find(|(_, in_item)| !in_item)
            .map(|(text, _)| text)
    } else {
        None
    };

    dom_byline
        .or_else(|| {
            head.children
                .borrow()
                .iter()
                .find(|node| {
                    is_element(node, &["meta"])
                        && get_node_attr(node, "name").as_deref() == Some("author")
                })
                .and_then(|node| get_node_attr(node, "content"))
                .filter(|author| !author.trim().is_empty())
        })
        .map(|byline| {
            let lower = byline.to_lowercase();
            match lower.starts_with("by ") || lower.starts_with("via ") {
                true => byline,
                false => format!("By {byline}"),
            }
        })
}

/// Unless the article comes with them already, along with a line that sets all of that apart
/// from the article; titles that are a part of the article may be followed by more of its header
fn add_below_title<const N: usize>(
    dom: &RcDom,
    body: &Handle,
    details: [Option<String>; N],
    has_new_title: bool,
) {
    let Some(heading) = first_h1(body) else {
        return;
    };
    let parent = get_parent_node(&heading);
    let text = inner_text(body);

    let mut children: Vec<Handle> = Vec::new();
    for child in parent.children.take() {
        let is_heading = Rc::ptr_eq(&child, &heading);
        children.push(child);
        if is_heading {
            let mut needs_line = has_new_title;
            for detail in details.iter().flatten() {
                let name_only = detail.strip_prefix("By ").unwrap_or(detail);
                if !text.contains(name_only) {
                    let paragraph = create_html_element(dom, "p");
                    set_children(&paragraph, vec![create_text_node(detail)]);
                    children.push(paragraph);
                    needs_line = true;
                }
            }
            if needs_line {
                children.push(create_html_element(dom, "hr"));
            }
        }
    }
    set_children(&parent, children);
}

fn is_hidden(node: &Handle) -> bool {
    let style = get_node_attr(node, "style")
        .unwrap_or_default()
        .replace(' ', "")
        .to_lowercase();

    get_node_attr(node, "hidden").is_some()
        || get_node_attr(node, "aria-hidden").as_deref() == Some("true")
        || style.contains("display:none")
        || style.contains("visibility:hidden")
}

fn is_hard_distraction(node: &Handle) -> bool {
    if is_element(node, &REMOVED_ELEMENTS) || is_hidden(node) {
        return true;
    }

    let role = get_node_attr(node, "role").unwrap_or_default();
    REMOVED_ROLES.contains(&role.to_lowercase().as_str())
}

fn contains_main_content(node: &Handle) -> bool {
    node.children.borrow().iter().any(|child| {
        if get_node_name(child).is_none() {
            return false;
        }
        if is_element(child, &["main"])
            || get_node_attr(child, "role").is_some_and(|r| r.eq_ignore_ascii_case("main"))
        {
            return true;
        }
        if is_element(child, &["article"])
            && !has_any_word(&name_words(child), &["comment", "disqus"])
            && text_length(child) >= MIN_ARTICLE_LENGTH
            && link_density(child) < PROSE_MAX_LINK_DENSITY
        {
            return true;
        }
        contains_main_content(child)
    })
}

fn is_unlikely_distraction(node: &Handle) -> bool {
    // Never drop individual table cells by class name: it shifts colspan alignment in other rows
    if is_element(node, &["article", "body", "main", "td", "th"]) {
        return false;
    }
    if get_node_attr(node, "role").is_some_and(|r| r.eq_ignore_ascii_case("main")) {
        return false;
    }

    let words = if is_element(node, &HEADINGS) {
        // IDs of headings usually repeat their text, e.g. "related-work", and being called a header
        // doesn't make a heading the header of the website
        let mut words = class_words(node);
        words.retain(|word| word != "header");
        words
    } else {
        name_words(node)
    };
    if !has_any_word(&words, &UNLIKELY_WORDS) || has_any_word(&words, &LIKELY_WORDS) {
        return false;
    }

    // Inline SPANs labelled "comments" are links like "15 comments", not comment sections
    if is_element(node, &["span"]) {
        let non_comment = words.iter().any(|word| {
            let singular = word.strip_suffix('s').unwrap_or(word);
            singular != "comment"
                && (UNLIKELY_WORDS.contains(&word.as_str()) || UNLIKELY_WORDS.contains(&singular))
        });
        return non_comment;
    }

    if !has_any_word(&words, &["comment", "disqus"]) {
        // Site layout wrappers (e.g. "site_header", "ad-portal", "render-target-modal") sometimes
        // enclose the actual <main> or <article>; don't discard them by class/id name alone
        if contains_main_content(node) {
            return false;
        }
        // Mislabelled wrappers (e.g. a share widget wrapping article paragraphs) holding
        // substantial low-link-density direct paragraphs aren't clutter
        if is_element(node, &["div", "section"]) && link_density(node) < 0.25 {
            let direct_p_chars: usize = node
                .children
                .borrow()
                .iter()
                .filter(|child| is_element(child, &["p"]))
                .map(text_length)
                .sum();
            if direct_p_chars >= MIN_ARTICLE_LENGTH {
                return false;
            }
        }
    }

    true
}

fn remove_hard_distractions(node: &Handle, in_svg: bool) {
    node.children.borrow_mut().retain(|child| {
        get_node_name(child).is_none()
            || if in_svg {
                !is_element(child, &REMOVED_ELEMENTS) && !is_hidden(child)
            } else {
                !is_hard_distraction(child)
            }
    });

    for child in node.children.borrow().iter() {
        remove_hard_distractions(child, in_svg || is_element(child, &["svg"]));
    }
}

fn remove_unlikely_distractions(node: &Handle, saved: &mut Vec<(Handle, Vec<Handle>)>) {
    let has_unlikely = node
        .children
        .borrow()
        .iter()
        .any(|child| get_node_name(child).is_some() && is_unlikely_distraction(child));
    if has_unlikely {
        let old_children = node.children.borrow().clone();
        saved.push((node.clone(), old_children));
        node.children
            .borrow_mut()
            .retain(|child| get_node_name(child).is_none() || !is_unlikely_distraction(child));
    }

    for child in node.children.borrow().iter() {
        // Class names inside of code are about its syntax, e.g. "hljs-tag", and links that headings
        // consist of are often called "header"
        if get_node_name(child).is_some()
            && !is_element(child, &["code", "pre", "svg"])
            && !is_element(child, &HEADINGS)
        {
            remove_unlikely_distractions(child, saved);
        }
    }
}

/// Starting point for an element's score, based on what it is
fn initial_score(node: &Handle) -> f64 {
    let name = get_node_name(node).unwrap_or_default().to_ascii_lowercase();
    let by_name: f64 = match name.as_str() {
        "article" => 25.0,
        "main" => 10.0,
        "div" | "section" => 5.0,
        "blockquote" | "pre" | "td" => 3.0,
        "address" | "dl" | "ol" | "ul" => -3.0,
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "th" => -5.0,
        _ => 0.0,
    };

    let words = name_words(node);
    let by_names: f64 = if has_any_word(&words, &LIKELY_WORDS) {
        25.0
    } else if has_any_word(&words, &UNLIKELY_WORDS) {
        -25.0
    } else {
        0.0
    };

    by_name + by_names
}

/// Paragraphs and DIVs that are used as ones, since some websites go without P elements
fn is_paragraph(node: &Handle) -> bool {
    is_element(node, &TEXT_BLOCKS)
        || (is_element(node, &["div"])
            && !node
                .children
                .borrow()
                .iter()
                .any(|child| is_element(child, &BLOCK_ELEMENTS)))
}

fn paragraph_score(text: &str) -> f64 {
    let length = effective_length(text) as f64;
    let commas = text
        .matches([',', '\u{3001}', '\u{ff0c}', '\u{060c}'])
        .count() as f64;
    1.0 + commas + (length / 100.0).min(3.0)
}

/// Paragraphs give points to the elements around them, the closer the element is the more it gets
fn score_paragraphs(
    node: &Handle,
    ancestors: &mut Vec<Handle>,
    scores: &mut HashMap<*const Node, (Handle, f64, usize)>,
) {
    if is_paragraph(node) {
        let text = inner_text(node);
        if effective_length(&text) >= MIN_PARAGRAPH_LENGTH {
            let score = paragraph_score(&text);
            for (distance, ancestor) in ancestors.iter().rev().take(SCORED_ANCESTORS).enumerate() {
                let order = scores.len();
                let entry = scores
                    .entry(Rc::as_ptr(ancestor))
                    .or_insert_with(|| (ancestor.clone(), initial_score(ancestor), order));
                entry.1 += score / (distance + 1) as f64;
            }
        }
    }

    ancestors.push(node.clone());
    for child in node.children.borrow().iter() {
        if get_node_name(child).is_some() {
            score_paragraphs(child, ancestors, scores);
        }
    }
    ancestors.pop();
}

fn collect_elements(node: &Handle, name: &str, elements: &mut Vec<Handle>) {
    for child in node.children.borrow().iter() {
        if is_element(child, &[name]) {
            elements.push(child.clone());
        }
        collect_elements(child, name, elements);
    }
}

/// Takes the node out of the tree. Dropped nodes wipe all of their descendants, even the ones
/// that are still in use elsewhere, so anything worth keeping has to be taken out beforehand.
fn detach(node: &Handle) {
    get_parent_node(node)
        .children
        .borrow_mut()
        .retain(|sibling| !Rc::ptr_eq(sibling, node));
}

/// React sends parts of pages that took longer to render at the very end, hidden, and has a script
/// move them to where they belong: from <div hidden id="S:0"> to <template id="B:0">.
/// Without running that script, all of that would remain hidden, and get thrown out.
fn place_streamed_contents(body: &Handle) {
    let mut templates: Vec<Handle> = Vec::new();
    collect_elements(body, "template", &mut templates);
    let mut blocks: Vec<Handle> = Vec::new();
    collect_elements(body, "div", &mut blocks);

    for template in templates {
        let Some(number) =
            get_node_attr(&template, "id").and_then(|id| id.strip_prefix("B:").map(str::to_string))
        else {
            continue;
        };
        let Some(block) = blocks
            .iter()
            .find(|block| get_node_attr(block, "id").as_deref() == Some(&format!("S:{number}")))
        else {
            continue;
        };

        let parent = get_parent_node(&template);
        let mut children: Vec<Handle> = Vec::new();
        for sibling in parent.children.take() {
            if Rc::ptr_eq(&sibling, &template) {
                children.extend(block.children.take());
            } else {
                children.push(sibling);
            }
        }
        set_children(&parent, children);
        detach(block);
    }
}

/// Pages that have a single ARTICLE or MAIN holding most of the text have done the work for us
fn marked_up_container(body: &Handle, tag: &str) -> Option<Handle> {
    let mut containers: Vec<Handle> = Vec::new();
    collect_elements(body, tag, &mut containers);

    match containers.as_slice() {
        [container]
            if text_length(container) >= MIN_ARTICLE_LENGTH
                && text_length(container) * 2 >= text_length(body) =>
        {
            Some(container.clone())
        }
        _ => None,
    }
}

/// Walks upward from `node` to the nearest ancestor matching any tag in `targets` (before `body`).
fn enclosing_element(node: &Handle, body: &Handle, targets: &[&str]) -> Option<Handle> {
    let mut current = node.clone();
    while !Rc::ptr_eq(&current, body) {
        if is_element(&current, targets) {
            return Some(current);
        }
        current = get_parent_node(&current);
    }
    None
}

/// If `node` sits inside a single item of a multi-item list (like one story in a feed), returns
/// the enclosing list so we don't discard all the other items.
fn enclosing_multi_item_list(node: &Handle, body: &Handle) -> Option<Handle> {
    let mut current = node.clone();
    for _ in 0..=3 {
        if Rc::ptr_eq(&current, body) {
            return None;
        }
        if is_element(&current, &["li"]) {
            let list = get_parent_node(&current);
            if !Rc::ptr_eq(&list, body) && is_element(&list, &["ol", "ul"]) {
                let item_count = list
                    .children
                    .borrow()
                    .iter()
                    .filter(|child| is_element(child, &["li"]) && text_length(child) > 0)
                    .count();
                if item_count >= 3 && text_length(node) * 3 < text_length(&list) {
                    return Some(list);
                }
            }
            return None;
        }
        current = get_parent_node(&current);
    }
    None
}

fn find_article(body: &Handle) -> Option<Vec<Handle>> {
    if let Some(article) = marked_up_container(body, "article") {
        detach(&article);
        return Some(vec![article]);
    }

    let mut scores: HashMap<*const Node, (Handle, f64, usize)> = HashMap::new();
    score_paragraphs(body, &mut vec![], &mut scores);

    // Lots of links make for a poor article, no matter how much text there is
    let final_score = |node: &Handle, score: f64| score * (1.0 - link_density(node));
    let mut final_scores: HashMap<*const Node, f64> = HashMap::new();
    for (key, (node, score, _)) in scores.iter() {
        final_scores.insert(*key, final_score(node, *score));
    }

    let fallback_main = || {
        marked_up_container(body, "main").map(|main| {
            detach(&main);
            vec![main]
        })
    };

    let Some((mut best, mut best_score, _)) = scores
        .iter()
        .map(|(key, (node, _, order))| (node.clone(), final_scores[key], *order))
        .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.2.cmp(&a.2)))
    else {
        return fallback_main();
    };

    if Rc::ptr_eq(&best, body) || text_length(&best) < MIN_ARTICLE_LENGTH {
        return fallback_main();
    }

    // Articles can get split into multiple containers, which have to be taken as a whole
    loop {
        let mut promoted = false;
        let mut ancestor = get_parent_node(&best);
        for _ in 0..SCORED_ANCESTORS {
            if Rc::ptr_eq(&ancestor, body) {
                break;
            }
            if let Some(&score) = final_scores.get(&Rc::as_ptr(&ancestor))
                && score >= best_score * PROMOTION_RATIO
            {
                best = ancestor;
                best_score = best_score.max(score);
                promoted = true;
                break;
            }
            ancestor = get_parent_node(&ancestor);
        }
        if !promoted {
            break;
        }
    }

    // Don't isolate a single card out of a repeating list/feed
    if let Some(list) = enclosing_multi_item_list(&best, body) {
        best = list;
        best_score = final_scores
            .get(&Rc::as_ptr(&best))
            .copied()
            .unwrap_or(best_score);
    }

    // Never place interior table/list elements directly inside BODY
    if is_element(&best, &["td", "th"]) {
        // A single cell holding the article (classic layout table): lift its contents directly
        return Some(best.children.take());
    }
    if is_element(&best, &["tbody", "thead", "tfoot", "tr"])
        && let Some(table) = enclosing_element(&best, body, &["table"])
    {
        best = table;
        best_score = final_scores
            .get(&Rc::as_ptr(&best))
            .copied()
            .unwrap_or(best_score);
    }
    if is_element(&best, &["dt", "dd"])
        && let Some(dl) = enclosing_element(&best, body, &["dl"])
    {
        best = dl;
        best_score = final_scores
            .get(&Rc::as_ptr(&best))
            .copied()
            .unwrap_or(best_score);
    }
    if is_element(&best, &["li"]) {
        let parent = get_parent_node(&best);
        let threshold = SIBLING_MIN_SCORE.max(best_score * SIBLING_SCORE_RATIO);
        let has_scored_sibling = parent.children.borrow().iter().any(|sibling| {
            !Rc::ptr_eq(sibling, &best)
                && final_scores
                    .get(&Rc::as_ptr(sibling))
                    .is_some_and(|score| *score >= threshold)
        });
        if has_scored_sibling && is_element(&parent, &["ol", "ul"]) && !Rc::ptr_eq(&parent, body) {
            best = parent;
        } else {
            return Some(best.children.take());
        }
    }

    // Parts of the article may be sitting right next to it
    let threshold = SIBLING_MIN_SCORE.max(best_score * SIBLING_SCORE_RATIO);
    let parent = get_parent_node(&best);
    let article: Vec<Handle> = parent
        .children
        .borrow()
        .iter()
        .filter(|sibling| {
            Rc::ptr_eq(sibling, &best)
                || (!is_element(sibling, &STRUCTURAL_CHILDREN)
                    && (final_scores
                        .get(&Rc::as_ptr(sibling))
                        .is_some_and(|score| *score >= threshold)
                        || (is_element(sibling, &["blockquote", "figure", "p", "pre"])
                            && text_length(sibling) >= SIBLING_MIN_PARAGRAPH_LENGTH
                            && link_density(sibling) < SIBLING_MAX_LINK_DENSITY)))
        })
        .cloned()
        .collect();

    for node in article.iter() {
        detach(node);
    }

    Some(article)
}

fn is_placeholder(node: &Handle) -> bool {
    let text = inner_text(node).to_lowercase();
    PLACEHOLDER_TEXTS.contains(&text.as_str()) || LEFTOVER_LABELS.contains(&text.as_str())
}

fn has_no_source(node: &Handle) -> bool {
    get_node_attr(node, "src").is_none() && !has_descendant(node, &["source"])
}

fn heading_text_length(node: &Handle) -> usize {
    let mut headings: Vec<Handle> = Vec::new();
    for name in HEADINGS {
        collect_elements(node, name, &mut headings);
    }
    headings.iter().map(text_length).sum()
}

/// Wrappers of headings, no matter how many links those have in them
fn is_just_a_heading(node: &Handle) -> bool {
    let heading_length = heading_text_length(node);
    heading_length > 0 && text_length(node) <= heading_length
}

/// Sections that only link elsewhere, e.g. "Keep reading" with its link to the rest of the blog
fn is_heading_with_links(node: &Handle) -> bool {
    let heading_length = heading_text_length(node);
    let link_length = link_text_length(node);

    heading_length > 0 && link_length > 0 && text_length(node) <= heading_length + link_length
}

fn is_clutter(node: &Handle, strip_link_clutter: bool) -> bool {
    let media = has_media(node);

    if (is_element(node, &REMOVED_IF_EMPTY) && !media && text_length(node) == 0)
        || (is_element(node, &["audio", "video"]) && has_no_source(node))
        || (is_element(node, &["div", "h2", "h3", "h4", "p", "span"])
            && !media
            && is_placeholder(node))
    {
        return true;
    }

    if !strip_link_clutter {
        return false;
    }

    (is_element(node, &CLUTTER_CANDIDATES)
        && !is_just_a_heading(node)
        && is_heading_with_links(node))
        // Images don't save these: blocks of links to other articles tend to come with thumbnails
        || (is_element(node, &CLUTTER_CANDIDATES)
            && !has_descendant(node, &["pre"])
            && !is_just_a_heading(node)
            && text_length(node) < CLUTTER_MAX_LENGTH
            && link_density(node) > CLUTTER_MIN_LINK_DENSITY)
}

/// Whether `table` has real data-table markers (headers or a caption) of its own.
fn has_table_headers(node: &Handle) -> bool {
    node.children.borrow().iter().any(|child| {
        if is_element(child, &["caption", "th", "thead"]) {
            return true;
        }
        if is_element(child, &["table"]) {
            return false;
        }
        has_table_headers(child)
    })
}

/// Collects direct TR rows belonging to `table` (not descending into nested tables).
fn collect_table_rows(node: &Handle, rows: &mut Vec<Handle>) {
    for child in node.children.borrow().iter() {
        if is_element(child, &["tr"]) {
            rows.push(child.clone());
        } else if is_element(child, &["tbody", "tfoot", "thead"]) {
            collect_table_rows(child, rows);
        }
    }
}

/// Whether a table is purely a 1-column layout wrapper (no headers/caption, and no row has more
/// than one non-empty cell).
fn is_single_column_layout_table(table: &Handle) -> bool {
    if has_table_headers(table) {
        return false;
    }
    let mut rows: Vec<Handle> = Vec::new();
    collect_table_rows(table, &mut rows);
    let mut non_empty_rows = 0;
    for row in &rows {
        let non_empty_cells = row
            .children
            .borrow()
            .iter()
            .filter(|cell| {
                is_element(cell, &["td", "th"]) && (text_length(cell) > 0 || has_media(cell))
            })
            .count();
        if non_empty_cells > 1 {
            return false;
        }
        if non_empty_cells == 1 {
            non_empty_rows += 1;
        }
    }
    non_empty_rows > 0
}

fn unwrap_single_column_table(dom: &RcDom, table: &Handle) -> Vec<Handle> {
    let mut rows: Vec<Handle> = Vec::new();
    collect_table_rows(table, &mut rows);
    let mut non_empty_cells: Vec<Handle> = Vec::new();
    for row in &rows {
        for cell in row.children.borrow().iter() {
            if is_element(cell, &["td", "th"]) && (text_length(cell) > 0 || has_media(cell)) {
                non_empty_cells.push(cell.clone());
            }
        }
    }

    let multiple = non_empty_cells.len() > 1;
    let mut lifted: Vec<Handle> = Vec::new();
    for cell in non_empty_cells {
        let cell_children = cell.children.take();
        let has_block = cell_children
            .iter()
            .any(|child| is_element(child, &BLOCK_ELEMENTS) || is_element(child, &HEADINGS));
        if multiple && !has_block {
            let wrapper = create_html_element(dom, "div");
            set_children(&wrapper, cell_children);
            lifted.push(wrapper);
        } else {
            lifted.extend(cell_children);
        }
    }
    lifted
}

/// Drops empty rows from data tables, and collapses leading/trailing/consecutive spacer rows in
/// layout tables to at most one empty TR between content rows.
fn clean_table_rows(node: &Handle, is_data_table: bool) {
    let mut kept: Vec<Handle> = Vec::new();
    let mut prev_empty = true;

    for child in node.children.take() {
        if is_element(&child, &["tbody", "tfoot", "thead"]) {
            clean_table_rows(&child, is_data_table);
            if !child.children.borrow().is_empty() {
                kept.push(child);
            }
        } else if is_element(&child, &["tr"]) {
            let empty = text_length(&child) == 0 && !has_media(&child);
            if empty {
                if !is_data_table && !prev_empty {
                    child.children.borrow_mut().clear();
                    kept.push(child);
                    prev_empty = true;
                }
            } else {
                kept.push(child);
                prev_empty = false;
            }
        } else {
            kept.push(child);
        }
    }

    while kept
        .last()
        .is_some_and(|row| is_element(row, &["tr"]) && text_length(row) == 0 && !has_media(row))
    {
        kept.pop();
    }

    set_children(node, kept);
}

fn is_placeholder_src(src: Option<&str>) -> bool {
    match src.map(str::trim) {
        None | Some("") => true,
        Some(value) => value.len() <= 512 && value.to_ascii_lowercase().starts_with("data:"),
    }
}

fn first_lazy_url(node: &Handle, attrs: &[&str], reject_data_url: bool) -> Option<String> {
    attrs.iter().find_map(|attr| {
        let value = get_node_attr(node, attr)?;
        let trimmed = value.trim();
        let lower = trimmed.to_ascii_lowercase();
        if trimmed.is_empty()
            || lower.starts_with("javascript:")
            || lower.starts_with("about:")
            || (reject_data_url && lower.starts_with("data:"))
        {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

/// Promotes lazy-loaded media URLs before non-essential attributes are stripped
fn promote_lazy_media(node: &Handle) {
    if !is_element(node, &["audio", "img", "source", "video"]) {
        return;
    }
    let current_src = get_node_attr(node, "src");
    if is_placeholder_src(current_src.as_deref()) {
        let has_data_src = current_src
            .as_deref()
            .is_some_and(|s| s.trim().to_ascii_lowercase().starts_with("data:"));
        if let Some(real_src) = first_lazy_url(node, &LAZY_SRC_ATTRS, has_data_src) {
            set_node_attr(node, "src", Some(real_src));
        }
    }
    if is_element(node, &["img", "source"]) {
        let has_srcset = get_node_attr(node, "srcset").is_some_and(|s| !s.trim().is_empty());
        if !has_srcset && let Some(real_srcset) = first_lazy_url(node, &LAZY_SRCSET_ATTRS, true) {
            set_node_attr(node, "srcset", Some(real_srcset));
        }
    }
}

fn retain_allowed_attrs(node: &Handle) {
    let name = get_node_name(node).unwrap_or_default().to_ascii_lowercase();
    let extra: &[&str] = match name.as_str() {
        "audio" => &["controls", "loop", "muted"],
        "details" => &["open"],
        "img" => &["sizes"],
        "ol" => &["reversed", "start", "type"],
        "source" => &["media", "sizes", "type"],
        "th" => &["scope"],
        "track" => &["default", "kind", "label", "srclang"],
        "video" => &["controls", "loop", "muted", "poster"],
        _ => &[],
    };

    if let NodeData::Element { attrs, .. } = &node.data {
        attrs.borrow_mut().retain(|attr| {
            let name = attr.name.local.as_str();
            KEPT_ATTRIBUTES.contains(&name) || extra.contains(&name)
        });
    }
}

fn tidy_svg(node: &Handle) {
    if let NodeData::Element { attrs, .. } = &node.data {
        attrs.borrow_mut().retain(|attr| {
            let name = attr.name.local.as_str();
            name != "class" && !name.starts_with("data-") && !name.starts_with("on")
        });
    }

    let mut children: Vec<Handle> = Vec::new();
    for child in node.children.take() {
        if matches!(child.data, NodeData::Comment { .. }) {
            continue;
        }
        if get_node_name(&child).is_some() {
            tidy_svg(&child);
        }
        children.push(child);
    }
    set_children(node, children);
}

/// Cleans up what's left of the document, innermost elements go first
fn tidy_children(dom: &RcDom, parent: &Handle, strip_link_clutter: bool) {
    let mut children: Vec<Handle> = Vec::new();

    for child in parent.children.take() {
        if matches!(child.data, NodeData::Comment { .. }) {
            continue;
        }
        if get_node_name(&child).is_some() {
            if is_element(&child, &["svg"]) {
                tidy_svg(&child);
                children.push(child);
                continue;
            }
            promote_lazy_media(&child);
            retain_allowed_attrs(&child);
            if is_element(&child, &["audio", "video"])
                && get_node_attr(&child, "controls").is_none()
            {
                set_node_attr(&child, "controls", Some(String::new()));
            }
            tidy_children(dom, &child, strip_link_clutter);

            if is_element(&child, &["center"]) {
                children.extend(child.children.take());
                continue;
            }
            if is_element(&child, &["table"]) {
                if is_single_column_layout_table(&child) {
                    children.extend(unwrap_single_column_table(dom, &child));
                    continue;
                }
                clean_table_rows(&child, has_table_headers(&child));
                if !has_media(&child) && text_length(&child) == 0 {
                    continue;
                }
            }
            if is_clutter(&child, strip_link_clutter) {
                continue;
            }
        }
        children.push(child);
    }

    set_children(parent, children);
}

/// Printing can't scroll: this is what lets styles shrink code just enough to fit on paper
fn measure_code(body: &Handle) {
    let mut blocks: Vec<Handle> = Vec::new();
    collect_elements(body, "pre", &mut blocks);

    for block in blocks {
        let mut text = String::new();
        collect_text(&block, &mut text);

        let columns = text.lines().map(|line| line.chars().count()).max();
        if let Some(columns) = columns.filter(|columns| *columns > MIN_MEASURED_COLUMNS) {
            set_node_attr(&block, "style", Some(format!("--columns: {columns}")));
        }
    }
}

fn simplify_head(dom: &RcDom, head: &Handle, add_styles: bool) {
    head.children.borrow_mut().retain(|node| {
        let attr = |name: &str| get_node_attr(node, name).unwrap_or_default().to_lowercase();

        is_element(node, &["title"])
            || (is_element(node, &["link"]) && is_favicon(attr("rel").trim()))
            || (is_element(node, &["meta"])
                && (get_node_attr(node, "charset").is_some()
                    || attr("http-equiv") == "content-type"
                    || attr("name") == "viewport"))
    });

    if add_styles {
        if !head
            .children
            .borrow()
            .iter()
            .any(|node| get_node_attr(node, "name").as_deref() == Some("viewport"))
        {
            let viewport = create_html_element(dom, "meta");
            set_node_attr(&viewport, "name", Some("viewport".to_string()));
            set_node_attr(
                &viewport,
                "content",
                Some("width=device-width, initial-scale=1".to_string()),
            );
            viewport.parent.set(Some(Rc::downgrade(head)));
            head.children.borrow_mut().push(viewport);
        }

        let style = create_html_element(dom, "style");
        set_children(&style, vec![create_text_node(STYLES)]);
        style.parent.set(Some(Rc::downgrade(head)));
        head.children.borrow_mut().push(style);
    }
}
