use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::process::{self, Command};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context as TaskContext, Poll, Wake, Waker};
use std::thread;
use std::time::Duration;

use directories::UserDirs;
use eframe::egui;
use encoding_rs::Encoding;
use tempfile::{Builder, NamedTempFile};

#[cfg(feature = "browser")]
use monolith::browser;
use monolith::cache::Cache;
use monolith::cookies::{Cookie, parse_cookie_file_contents};
use monolith::core::{
    DEFAULT_TARGET_CONCURRENCY, MonolithError, MonolithOptions, MonolithOutputFormat,
    create_monolithic_document, create_output_file, format_output_path, output_file_pattern,
    parse_target, probe_target, read_archives, run_parallel_by_host, scaled_session_threads,
    target_host_key, untitled_name,
};
use monolith::net::{Credentials, PrefetchProgress, parse_header};
use monolith::session::{Records, Session};
use monolith::url::Url;

use crate::config::Config;

const BORDER_GRAY: u8 = 0x22;
const BUTTON_ACTIVE_GRAY: u8 = 0xBB; // Fill of pressed buttons
const BUTTON_DISABLED_GRAY: u8 = 0x22;
const BUTTON_HOVER_GRAY: u8 = 0xDD; // Fill of buttons under the mouse pointer
const INTERRUPTED_EXIT_CODE: i32 = 130; // What shells report for programs ended with Ctrl+C
const CACHE_ASSET_FILE_SIZE_THRESHOLD: usize = 1024 * 20; // Minimum file size for on-disk caching (in bytes)
const CHECKBOX_GAP: f32 = 8.0; // Distance between a checkbox and its label
const CHECKBOX_MARK_INSET: f32 = 3.5;
const CHECKBOX_OUTLINE_GRAY: u8 = 0x55;
const CHECKBOX_ROW_HEIGHT: f32 = 18.0;
const CHECKBOX_ROW_SPACING: f32 = 3.0;
const CHECKBOX_SIZE: f32 = 13.0;
const CORNER_RADIUS: u8 = 5;
const DEFAULT_OUTPUT_FILE_NAME: &str = "%title%.%extension%";
// Sorted, except for the first one; UTF-16 isn't here because encoding_rs can't write it
const ORIGINAL_ENCODING_LABEL: &str = "Original charset";
const OUTPUT_ENCODINGS: &[&str] = &[
    "Big5",
    "EUC-JP",
    "EUC-KR",
    "GB18030",
    "GBK",
    "ISO-2022-JP",
    "ISO-8859-1",
    "ISO-8859-2",
    "ISO-8859-5",
    "ISO-8859-6",
    "ISO-8859-7",
    "ISO-8859-8",
    "KOI8-R",
    "KOI8-U",
    "Shift_JIS",
    "UTF-8",
    "windows-1250",
    "windows-1251",
    "windows-1252",
    "windows-1253",
    "windows-1254",
    "windows-1255",
    "windows-1256",
    "windows-1257",
    "windows-1258",
    "windows-874",
];
const ENCODING_LIST_HEIGHT: f32 = 150.0; // Scrolls instead of leaving the fixed-size window
const FONT_SIZE: f32 = 14.0;
const FOCUS_GRAY: u8 = 0xCC; // Border of the text field that's being typed into
const FORMAT_BUTTON_WIDTH: f32 = 72.0;
const FORMAT_COLUMN_SPACING: f32 = 6.0;
const GRID_SPACING: f32 = 6.0;
const HIGHLIGHT_GRAY: u8 = 80; // Fill of selected text
const INPUT_GRAY: u8 = 0x11;
const INPUT_MARGIN: egui::Margin = egui::Margin::symmetric(6, 2);
const MIN_FIELD_WIDTH: f32 = 120.0;
const MUTED_GRAY: u8 = 0x8A; // Row labels and checkboxes that are turned off
const POINTER_CURSOR: egui::CursorIcon = egui::CursorIcon::PointingHand;
const PROGRESS_REFRESH_INTERVAL: Duration = Duration::from_millis(33);
const ROW_HEIGHT: f32 = 24.0;
const ROW_SPACING: f32 = 7.0; // Vertical gap between the rows of the window
const SAVE_TO_BUTTON: &str = "Browse";
const SAVE_TO_LABEL: &str = "Save to:";
const MARQUEE_SPEED: f32 = 28.0; // Pixels per second for active pill stripes
const MARQUEE_STRIPE_WIDTH: f32 = 12.0;
const START_BUTTON_HEIGHT: f32 = 44.0;
const TARGET_BUTTON: &str = "Open file";
const TARGET_LABEL: &str = "Target(s):";
const TARGET_HINT: &str = "Paste URLs or file paths";
const TARGET_LINES: usize = 2; // Tags wrap onto this many lines, then they scroll
const ARCHIVES_LABEL: &str = "Archive(s):";
const ARCHIVES_HINT: &str = "WARC, HAR, MHTML or WebArchive files to take pages from";
const ARCHIVES_LINES: usize = 1;
const ARCHIVE_EXTENSIONS: &[&str] = &["mht", "mhtml", "warc", "gz", "har", "webarchive"];
const ERROR_RED: egui::Color32 = egui::Color32::from_rgb(0xD0, 0x55, 0x55);
const SAVED_GREEN: egui::Color32 = egui::Color32::from_rgb(0x4C, 0xAF, 0x6A);
const ENTRY_MIN_WIDTH: f32 = 180.0; // Less than that left on the line, and it goes onto the next one
const FIELD_PADDING: f32 = 2.0; // Between the border of a field of tags and what's in it
const PILL_CLOSE_SIZE: f32 = 14.0;
const PILL_FILL_GRAY: u8 = 0x26;
const PILL_HEIGHT: f32 = 20.0;
const PILL_HOVER_GRAY: u8 = 0x36;
const PILL_MAX_TEXT_WIDTH: f32 = 260.0; // Longer text gets an ellipsis in the middle
const PILL_PADDING: f32 = 7.0;
const PILL_SPACING: f32 = 4.0;
const SCROLL_BAR_WIDTH: f32 = 4.0;
const TITLE_BAR_BUTTON_SIZE: [f32; 2] = [26.0, 24.0];
const TITLE_BAR_ICON_EXTENT: f32 = 5.5; // Half the width of the icons, stroke and blur included
const TITLE_BAR_HEIGHT: f32 = 28.0;
// Line segments that make up the title bar icons, as [x1, y1, x2, y2] offsets from their center
const CLOSE_ICON: &[[f32; 4]] = &[[-4.0, -4.0, 4.0, 4.0], [-4.0, 4.0, 4.0, -4.0]];
const MINIMIZE_ICON: &[[f32; 4]] = &[[-4.0, 3.0, 4.0, 3.0]];
// Radius of native windows; there's no way to ask the OS for it, these are the stock values
#[cfg(target_os = "macos")]
const WINDOW_CORNER_RADIUS: u8 = 10;
#[cfg(target_os = "windows")]
const WINDOW_CORNER_RADIUS: u8 = 8;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const WINDOW_CORNER_RADIUS: u8 = 12;
const TIMEOUT_DEFAULT: u64 = 60; // Pages that take longer are rare, the slider goes further
const TIMEOUT_MAX: u64 = 600; // What Session falls back to, also the most that can be typed in
const TIMEOUT_MIN: u64 = 1; // Session treats 0 as the maximum, which isn't what it looks like
const TIMEOUT_SLIDER_MAX: u64 = 120; // Anything above that is rarely needed, and can be typed in
const TIMEOUT_VALUE_WIDTH: f32 = 60.0; // Room for the value, so that it doesn't move the slider
const WINDOW_ICON: &[u8] = include_bytes!("../assets/icon/icon-128.png");
const WINDOW_MARGIN: egui::Margin = egui::Margin {
    left: 8,
    right: 8,
    top: 2,
    bottom: 6,
};
// Roughly 9:4, proportions of the monolith; it's the same height no matter what's in it
const WINDOW_SIZE: [f32; 2] = [
    716.0,
    289.0 + field_height(TARGET_LINES) - ROW_HEIGHT + field_height(ARCHIVES_LINES) + ROW_SPACING,
];

/// What saving one of the targets has come to: path of the written file, along with its title and
/// encoding (when known), or an error message
type TargetResult = Result<(String, Option<String>, Option<String>), String>;

/// What a background job lets know about, as it goes
enum JobEvent {
    /// Target of the tag with given ID is done
    Saved(u64, TargetResult),
}

/// How far a parallel background job has gotten
#[derive(Default)]
struct JobProgress {
    /// Live prefetch progress per active target tag ID
    prefetches: Mutex<HashMap<u64, Arc<PrefetchProgress>>>,
}

impl JobProgress {
    fn set_prefetch(&self, id: u64, prefetch: Arc<PrefetchProgress>) {
        self.prefetches
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(id, prefetch);
    }

    fn clear_prefetch(&self, id: u64) {
        self.prefetches
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&id);
    }
}

/// In-memory buffer shared with a session's destination callback so parallel WARC targets can
/// build complete records independently before appending atomically to the shared archive
#[derive(Clone, Default)]
struct MemoryBuffer(Arc<Mutex<Vec<u8>>>);

impl Write for MemoryBuffer {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// File that targets get written into: WARC archives hold all of them, it's one for each
/// target otherwise
#[derive(Clone, Default)]
struct SharedFile {
    writer: Arc<Mutex<Option<Box<dyn Write + Send>>>>,
    path: Arc<Mutex<Option<String>>>,
}

impl Write for SharedFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self.writer.lock().unwrap().as_mut() {
            Some(writer) => writer.write(buf),
            None => Ok(buf.len()),
        }
    }

    fn write_all(&mut self, buf: &[u8]) -> std::io::Result<()> {
        match self.writer.lock().unwrap().as_mut() {
            Some(writer) => writer.write_all(buf),
            None => Ok(()),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self.writer.lock().unwrap().as_mut() {
            Some(writer) => writer.flush(),
            None => Ok(()),
        }
    }
}

/// A document to be saved alongside others, and the file it has claimed on disk so that links
/// between them can be rewritten to lead to each other
struct Claim {
    /// Tag IDs that resolved to this document (usually one, more if targets redirected here)
    tags: Vec<u64>,
    /// Where it has turned out to be, after redirects
    url: Url,
    /// Where it was asked for (if redirected), including any duplicate tags that also led here
    original_urls: Vec<Url>,
    /// Credentials for HTTP authentication, given along with the target or learned from redirects
    credentials: Credentials,
    /// What it is, as who: the same page can be something else for someone who's logged in
    identity: String,
    /// Claimed output file path on disk
    path: String,
}

#[derive(Clone, Copy, PartialEq)]
enum OutputFormat {
    Html,
    Mhtml,
    Warc,
    WarcGz,
}

impl OutputFormat {
    const ALL: [OutputFormat; 4] = [
        OutputFormat::Html,
        OutputFormat::Mhtml,
        OutputFormat::Warc,
        OutputFormat::WarcGz,
    ];

    fn label(self) -> &'static str {
        match self {
            OutputFormat::Html => "HTML",
            OutputFormat::Mhtml => "MHTML",
            OutputFormat::Warc => "WARC",
            OutputFormat::WarcGz => "WARCGZ",
        }
    }

    fn to_monolith(self) -> MonolithOutputFormat {
        match self {
            OutputFormat::Html => MonolithOutputFormat::HTML,
            OutputFormat::Mhtml => MonolithOutputFormat::MHTML,
            OutputFormat::Warc => MonolithOutputFormat::WARC,
            OutputFormat::WarcGz => MonolithOutputFormat::WARCGZ,
        }
    }

    fn from_monolith(format: MonolithOutputFormat) -> Self {
        match format {
            MonolithOutputFormat::HTML => OutputFormat::Html,
            MonolithOutputFormat::MHTML => OutputFormat::Mhtml,
            MonolithOutputFormat::WARC => OutputFormat::Warc,
            MonolithOutputFormat::WARCGZ => OutputFormat::WarcGz,
        }
    }
}

fn match_output_encoding(label: &str) -> Option<&'static str> {
    let canonical = Encoding::for_label(label.as_bytes()).map(Encoding::name);
    OUTPUT_ENCODINGS.iter().copied().find(|&candidate| {
        candidate.eq_ignore_ascii_case(label)
            || canonical.is_some_and(|name| candidate.eq_ignore_ascii_case(name))
    })
}

/// What a file dialog is open for
enum Browsing {
    /// Tag of the given ID, new tags if there's none
    Tag(Field, Option<u64>),
    OutputPath,
}

/// Where the dialog for picking where to save opens, and what file name it suggests: directories
/// (and paths that end with a separator) are where files go, the last part of the path is only a
/// file name otherwise
fn output_dialog_location(output_path: &str) -> (Option<PathBuf>, String) {
    let output_path = output_path.trim();
    let path = Path::new(output_path);
    let is_directory =
        output_path.ends_with('/') || output_path.ends_with(MAIN_SEPARATOR) || path.is_dir();

    match (output_path.is_empty(), is_directory, path.file_name()) {
        (true, _, _) => (
            default_output_directory(),
            DEFAULT_OUTPUT_FILE_NAME.to_string(),
        ),
        (false, true, _) | (false, false, None) => (
            Some(path.to_path_buf()),
            DEFAULT_OUTPUT_FILE_NAME.to_string(),
        ),
        (false, false, Some(name)) => (
            path.parent().map(Path::to_path_buf),
            name.to_string_lossy().into_owned(),
        ),
    }
}

/// Runs a future to completion on the current thread (used for waiting on async file dialogs
/// off the UI thread)
fn block_on<F: Future>(future: F) -> F::Output {
    struct ThreadWaker(thread::Thread);

    impl Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.unpark();
        }
    }

    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut context = TaskContext::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::park(),
        }
    }
}

/// Extracts an HTTP(S) URL from a dropped browser bookmark/shortcut file (.webloc, .url,
/// .desktop), returning None for ordinary files or anything that doesn't hold a web URL
fn extract_shortcut_url(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?;
    let data = fs::read(path).ok()?;
    let raw = if ext.eq_ignore_ascii_case("webloc") {
        parse_webloc_url(&data)?
    } else if ext.eq_ignore_ascii_case("url") || ext.eq_ignore_ascii_case("desktop") {
        parse_ini_url(&data)?
    } else {
        return None;
    };
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed).ok()?;
    matches!(parsed.scheme(), "http" | "https").then(|| trimmed.to_string())
}

/// Reads `URL=...` from a Windows `.url` or Freedesktop `.desktop` file
fn parse_ini_url(data: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(data).ok()?;
    for line in text.lines() {
        if let Some((key, value)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("url")
        {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

/// Reads the `URL` entry from a macOS `.webloc` file (binary `bplist00` or XML plist)
fn parse_webloc_url(data: &[u8]) -> Option<String> {
    if data.starts_with(b"bplist00") {
        parse_bplist_url(data)
    } else {
        parse_xml_plist_url(data)
    }
}

fn parse_xml_plist_url(data: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(data).ok()?;
    let after_key = text.split_once("<key>URL</key>")?.1;
    let after_open = after_key.split_once("<string>")?.1;
    let raw = after_open.split_once("</string>")?.0.trim();
    let unescaped = raw
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'");
    (!unescaped.is_empty()).then_some(unescaped)
}

fn parse_bplist_url(data: &[u8]) -> Option<String> {
    if data.len() < 40 {
        return None;
    }
    let trailer = &data[data.len() - 32..];
    let offset_size = trailer[6] as usize;
    let ref_size = trailer[7] as usize;
    if !matches!(offset_size, 1 | 2 | 4 | 8) || !matches!(ref_size, 1 | 2 | 4 | 8) {
        return None;
    }
    let trailer_usize = |start: usize| -> Option<usize> {
        let bytes: [u8; 8] = trailer[start..start + 8].try_into().ok()?;
        usize::try_from(u64::from_be_bytes(bytes)).ok()
    };
    let num_objects = trailer_usize(8)?;
    let top_object = trailer_usize(16)?;
    let offset_table = trailer_usize(24)?;

    let read_be_uint = |bytes: &[u8]| -> Option<usize> {
        let mut value = 0u64;
        for &byte in bytes {
            value = (value << 8) | u64::from(byte);
        }
        usize::try_from(value).ok()
    };

    let object_offset = |index: usize| -> Option<usize> {
        if index >= num_objects {
            return None;
        }
        let pos = offset_table.checked_add(index.checked_mul(offset_size)?)?;
        read_be_uint(data.get(pos..pos.checked_add(offset_size)?)?)
    };

    let read_length = |pos: usize, nibble: u8| -> Option<(usize, usize)> {
        if nibble < 0x0F {
            return Some((nibble as usize, pos));
        }
        let size_marker = *data.get(pos)?;
        if (size_marker & 0xF0) != 0x10 {
            return None;
        }
        let count_bytes = 1usize.checked_shl(u32::from(size_marker & 0x0F))?;
        if count_bytes > 8 {
            return None;
        }
        let len_start = pos.checked_add(1)?;
        let len_end = len_start.checked_add(count_bytes)?;
        let len = read_be_uint(data.get(len_start..len_end)?)?;
        Some((len, len_end))
    };

    let read_string = |index: usize| -> Option<String> {
        let off = object_offset(index)?;
        let marker = *data.get(off)?;
        let (len, start) = read_length(off.checked_add(1)?, marker & 0x0F)?;
        match marker & 0xF0 {
            0x50 => std::str::from_utf8(data.get(start..start.checked_add(len)?)?)
                .ok()
                .map(str::to_string),
            0x60 => {
                let byte_len = len.checked_mul(2)?;
                let bytes = data.get(start..start.checked_add(byte_len)?)?;
                let units: Vec<u16> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                    .collect();
                String::from_utf16(&units).ok()
            }
            _ => None,
        }
    };

    let top_off = object_offset(top_object)?;
    let top_marker = *data.get(top_off)?;
    if (top_marker & 0xF0) != 0xD0 {
        return None;
    }
    let (count, keys_start) = read_length(top_off.checked_add(1)?, top_marker & 0x0F)?;
    let vals_start = keys_start.checked_add(count.checked_mul(ref_size)?)?;
    for i in 0..count {
        let key_pos = keys_start.checked_add(i.checked_mul(ref_size)?)?;
        let val_pos = vals_start.checked_add(i.checked_mul(ref_size)?)?;
        let key_ref = read_be_uint(data.get(key_pos..key_pos.checked_add(ref_size)?)?)?;
        let val_ref = read_be_uint(data.get(val_pos..val_pos.checked_add(ref_size)?)?)?;
        if read_string(key_ref).as_deref() == Some("URL") {
            return read_string(val_ref);
        }
    }
    None
}

/// Which of the fields of tags it is
#[derive(Clone, Copy, PartialEq)]
enum Field {
    Targets,
    Archives,
}

/// Height of a field of tags with given number of lines
const fn field_height(lines: usize) -> f32 {
    lines as f32 * PILL_HEIGHT + (lines - 1) as f32 * PILL_SPACING + 2.0 * FIELD_PADDING
}

/// What a tag looks like at the moment
#[derive(Clone)]
enum TagLook {
    Plain,
    /// Its turn hasn't come yet
    Waiting,
    /// Being saved, this much of it is done
    Saving(f32),
    /// Saved into this file
    Saved(Rc<SavedFile>),
    /// Couldn't be saved, this is why
    Failed(String),
}

struct Tag {
    id: u64,
    value: String,
}

/// Text field that turns what gets put into it into tags: it's the last thing in it, after the
/// tags, and tags turn back into text fields once they're clicked
#[derive(Default)]
struct TagField {
    tags: Vec<Tag>,
    entry: String,                  // What's being typed at the end
    editing: Option<(u64, String)>, // Tag that's a text field again, and what's in it
    next_id: u64,
    focus: Option<Option<u64>>, // What gets typed into next: the entry, or a tag being edited
}

/// What happened to a field of tags
#[derive(Default)]
struct TagFieldOutput {
    changed: bool,               // Tags got added, removed, or changed
    submitted: bool,             // Enter got pressed with nothing to add
    browse: Option<Option<u64>>, // Open file got clicked: for the given tag, or for new ones
    cancelled: Option<u64>,      // Close button got clicked on an in-progress or waiting tag
}

impl TagField {
    fn values(&self) -> Vec<String> {
        self.tags.iter().map(|tag| tag.value.clone()).collect()
    }

    /// Adds a tag, unless it's empty or there's one like it already
    fn add(&mut self, value: &str) -> bool {
        let value = value.trim();
        if value.is_empty() || self.tags.iter().any(|tag| tag.value == value) {
            return false;
        }
        self.tags.push(Tag {
            id: self.next_id,
            value: value.to_string(),
        });
        self.next_id += 1;
        true
    }

    /// Makes tags out of what's been typed, whitespace separates them
    fn commit_entry(&mut self) -> bool {
        let entry = std::mem::take(&mut self.entry);
        let mut changed = false;
        for value in entry.split_whitespace() {
            changed |= self.add(value);
        }
        changed
    }

    /// Changes what's in the tag, removes it if there's nothing left
    fn set(&mut self, id: u64, value: &str) -> bool {
        let value = value.trim();
        if value.is_empty() {
            return self.remove(id);
        }
        match self.tags.iter_mut().find(|tag| tag.id == id) {
            Some(tag) if tag.value != value => {
                tag.value = value.to_string();
                true
            }
            _ => false,
        }
    }

    fn remove(&mut self, id: u64) -> bool {
        let count = self.tags.len();
        self.tags.retain(|tag| tag.id != id);
        self.tags.len() != count
    }

    /// Ends editing of the tag that's being edited, keeping what's been typed into it
    fn finish_editing(&mut self) -> bool {
        match self.editing.take() {
            Some((id, value)) => self.set(id, &value),
            None => false,
        }
    }

    fn entry_id(id_salt: &str) -> egui::Id {
        egui::Id::unique((id_salt, "entry"))
    }

    fn tag_id(id_salt: &str, id: u64) -> egui::Id {
        egui::Id::unique((id_salt, "tag", id))
    }

    /// Draws the field, nothing in it can be changed while it's locked
    fn show(
        &mut self,
        ui: &mut egui::Ui,
        (id_salt, hint, lines): (&str, &str, usize),
        (locked, dialog_open, drop_hovered): (bool, bool, bool),
        looks: &HashMap<u64, TagLook>,
    ) -> TagFieldOutput {
        let mut output = TagFieldOutput::default();
        let focused = ui.ctx().memory(|memory| memory.focused());
        let has_focus = focused == Some(Self::entry_id(id_salt))
            || self
                .editing
                .as_ref()
                .is_some_and(|(id, _)| focused == Some(Self::tag_id(id_salt, *id)));
        let border = match has_focus || drop_hovered {
            true => FOCUS_GRAY,
            false => BORDER_GRAY,
        };
        let inner_height = field_height(lines) - 2.0 * FIELD_PADDING;
        // Clicking anywhere in the field that isn't a tag gets to typing; it's what's under the
        // tags, it has to be there before them
        let background = ui.interact(
            egui::Rect::from_min_size(
                ui.cursor().min,
                egui::vec2(ui.available_width(), field_height(lines)),
            ),
            egui::Id::unique((id_salt, "background")),
            egui::Sense::click(),
        );

        let frame = egui::Frame::NONE
            .fill(egui::Color32::from_gray(INPUT_GRAY))
            .stroke(egui::Stroke::new(1.0, egui::Color32::from_gray(border)))
            .corner_radius(CORNER_RADIUS)
            .inner_margin(FIELD_PADDING);
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            // A scroll bar of its own, rather than one that only shows up once it's hovered
            ui.spacing_mut().scroll = egui::style::ScrollStyle {
                bar_width: SCROLL_BAR_WIDTH,
                bar_inner_margin: FIELD_PADDING,
                bar_outer_margin: 0.0,
                ..egui::style::ScrollStyle::solid()
            };
            egui::ScrollArea::vertical()
                .id_salt((id_salt, "scroll"))
                .min_scrolled_height(inner_height)
                .max_height(inner_height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(PILL_SPACING, PILL_SPACING);
                        self.show_tags(ui, id_salt, (locked, dialog_open), looks, &mut output);
                        self.show_entry(ui, (id_salt, hint), locked, &mut output);
                    });
                });
        });

        if !locked && background.clicked() {
            self.focus = Some(None);
        }
        // What's to be focused, and tags that have just turned into text fields, get shown next time
        if self.focus.is_some() || output.changed {
            ui.ctx().request_repaint();
        }
        output
    }

    fn show_tags(
        &mut self,
        ui: &mut egui::Ui,
        id_salt: &str,
        (locked, dialog_open): (bool, bool),
        looks: &HashMap<u64, TagLook>,
        output: &mut TagFieldOutput,
    ) {
        let mut removed: Option<u64> = None;
        let mut edited = false;
        for tag in &self.tags {
            let id = Self::tag_id(id_salt, tag.id);

            // Being edited, it's a text field with a button to pick a file
            if let Some((_, value)) = self
                .editing
                .as_mut()
                .filter(|(editing, _)| *editing == tag.id)
            {
                let width = (text_width(ui, value)
                    + 2.0 * PILL_PADDING
                    + PILL_SPACING
                    + button_width(ui)
                    + 6.0)
                    .clamp(ENTRY_MIN_WIDTH, ui.available_width());
                let (field, browse) = entry_pill(ui, id, value, ("", true), width, locked);
                if self.focus == Some(Some(tag.id)) {
                    focus_at_end(ui, &field, value);
                    self.focus = None;
                }
                if browse {
                    self.editing = None;
                    output.browse = Some(Some(tag.id));
                } else if field.lost_focus() {
                    if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                        self.editing = None;
                    } else {
                        edited = true;
                    }
                    if ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                        self.focus = Some(None);
                    }
                }
                continue;
            }

            let look = looks.get(&tag.id).cloned().unwrap_or(TagLook::Plain);
            let (clicked, closed) = pill(ui, id, &tag.value, &look, locked, dialog_open);
            if closed {
                if locked {
                    output.cancelled = Some(tag.id);
                } else {
                    removed = Some(tag.id);
                }
            } else if clicked {
                match &look {
                    TagLook::Saved(file) => open_url(&file.url),
                    _ if !locked => {
                        self.editing = Some((tag.id, tag.value.clone()));
                        self.focus = Some(Some(tag.id));
                    }
                    _ => {}
                }
            }
        }

        if edited {
            output.changed |= self.finish_editing();
        }
        if let Some(id) = removed {
            output.changed |= self.remove(id);
        }
    }

    fn show_entry(
        &mut self,
        ui: &mut egui::Ui,
        (id_salt, hint): (&str, &str),
        locked: bool,
        output: &mut TagFieldOutput,
    ) {
        // It takes up the rest of the line, or the next one if there's too little left
        if ui.available_size_before_wrap().x < ENTRY_MIN_WIDTH {
            ui.end_row();
        }
        let width = ui.available_size_before_wrap().x;
        let hint = match self.tags.is_empty() {
            true => hint,
            false => "",
        };
        let (field, browse) = entry_pill(
            ui,
            Self::entry_id(id_salt),
            &mut self.entry,
            (hint, false),
            width,
            locked,
        );
        if browse {
            output.browse = Some(None);
        }
        if self.focus == Some(None) {
            focus_at_end(ui, &field, &self.entry);
            self.focus = None;
        }

        if field.changed() {
            output.changed = true;
        }
        // Whitespace separates tags: everything before the last of it becomes tags
        if field.changed() && self.entry.contains(char::is_whitespace) {
            let rest = match self.entry.ends_with(char::is_whitespace) {
                true => String::new(),
                false => self
                    .entry
                    .split_whitespace()
                    .next_back()
                    .unwrap_or("")
                    .to_string(),
            };
            let done = self.entry[..self.entry.len() - rest.len()].to_string();
            self.entry = done;
            output.changed |= self.commit_entry();
            self.entry = rest;
        }

        let pressed = |key| ui.input(|input| input.key_pressed(key));
        if field.lost_focus() && pressed(egui::Key::Enter) {
            match self.entry.trim().is_empty() {
                true => output.submitted = true,
                false => {
                    output.changed |= self.commit_entry();
                    self.focus = Some(None);
                }
            }
        } else if field.lost_focus() {
            output.changed |= self.commit_entry();
        } else if field.has_focus() && self.entry.is_empty() && pressed(egui::Key::Backspace) {
            // Backspace at the very start takes the last tag away
            if let Some(tag) = self.tags.last() {
                let id = tag.id;
                output.changed |= self.remove(id);
            }
        }
        if field.gained_focus() {
            field.scroll_to_me(None);
        }
    }
}

/// Text field with a button that picks a file at its end, outlined if it's a tag being edited;
/// returns the field, and whether the button got clicked
fn entry_pill(
    ui: &mut egui::Ui,
    id: egui::Id,
    value: &mut String,
    (hint, is_outlined): (&str, bool),
    width: f32,
    locked: bool,
) -> (egui::Response, bool) {
    let button_width = button_width(ui);
    ui.allocate_ui_with_layout(
        egui::vec2(width, PILL_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            if is_outlined {
                let rect =
                    egui::Rect::from_min_size(ui.cursor().min, egui::vec2(width, PILL_HEIGHT));
                ui.painter().rect(
                    rect,
                    CORNER_RADIUS,
                    egui::Color32::from_gray(PILL_FILL_GRAY),
                    egui::Stroke::new(1.0, egui::Color32::from_gray(CHECKBOX_OUTLINE_GRAY)),
                    egui::StrokeKind::Inside,
                );
            }
            ui.spacing_mut().item_spacing.x = PILL_SPACING;
            let field_width = (width - button_width - PILL_SPACING).max(0.0);
            let field = ui.add_sized(
                [field_width, PILL_HEIGHT],
                egui::TextEdit::singleline(value)
                    .id(id)
                    .hint_text(hint)
                    .frame(
                        egui::Frame::NONE
                            .inner_margin(egui::Margin::symmetric(PILL_PADDING as i8, 0)),
                    )
                    .interactive(!locked)
                    .text_color(egui::Color32::WHITE)
                    .desired_width(field_width),
            );
            let browse = ui
                .add_enabled_ui(!locked, |ui| {
                    ui.add_sized(
                        [button_width, PILL_HEIGHT],
                        egui::Button::new(TARGET_BUTTON),
                    )
                    .on_hover_cursor(POINTER_CURSOR)
                    .clicked()
                })
                .inner;
            (field, browse)
        },
    )
    .inner
}

fn text_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(
            text.to_string(),
            egui::TextStyle::Body.resolve(ui.style()),
            egui::Color32::WHITE,
        )
        .size()
        .x
}

fn button_width(ui: &egui::Ui) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    ui.painter()
        .layout_no_wrap(TARGET_BUTTON.to_string(), font, egui::Color32::WHITE)
        .size()
        .x
        .ceil()
        + 2.0 * ui.spacing().button_padding.x
}

/// Tag: what's in it (with an ellipsis in the middle if it's too long), and a button that takes it
/// away or cancels it while saving; returns whether it got clicked, and whether close got clicked
fn pill(
    ui: &mut egui::Ui,
    id: egui::Id,
    value: &str,
    look: &TagLook,
    locked: bool,
    dialog_open: bool,
) -> (bool, bool) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    // Always display the target value so pills never jump or resize when saved
    let shown = elide_middle(ui, value, &font, PILL_MAX_TEXT_WIDTH);
    let tooltip = (shown != value).then(|| value.to_string());
    let is_busy = matches!(look, TagLook::Waiting | TagLook::Saving(_));
    let can_cancel = is_busy && !dialog_open;
    let has_close = !dialog_open && (!locked || !matches!(look, TagLook::Plain));
    let is_clickable = !dialog_open && (!locked || matches!(look, TagLook::Saved(_)));

    // Always reserve room for the close button so pills stay the exact same width in every state
    let width =
        (text_width(ui, &shown) + 2.0 * PILL_PADDING + PILL_CLOSE_SIZE).min(ui.available_width());
    let sense = match is_clickable {
        true => egui::Sense::click(),
        false => egui::Sense::hover(),
    };
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(width, PILL_HEIGHT), sense);
    let close_rect = egui::Rect::from_center_size(
        egui::pos2(
            rect.right() - PILL_PADDING - PILL_CLOSE_SIZE / 2.0 + 3.0,
            rect.center().y,
        ),
        egui::vec2(PILL_CLOSE_SIZE, PILL_CLOSE_SIZE),
    );
    let close = has_close.then(|| {
        let mut close = ui
            .interact(close_rect, id.with("close"), egui::Sense::click())
            .on_hover_cursor(POINTER_CURSOR);
        if can_cancel {
            close = close.on_hover_text("Cancel");
        }
        close
    });
    let is_hovered = response.hovered() && !close.as_ref().is_some_and(|close| close.hovered());

    let painter = ui.painter_at(rect);
    let text_pos = egui::pos2(rect.left() + PILL_PADDING, rect.center().y);
    let draw_close = |target: &egui::Painter, color: egui::Color32| {
        let stroke = egui::Stroke::new(1.5, color);
        let center = close_rect.center();
        let extent = 3.5;
        target.line_segment(
            [
                center + egui::vec2(-extent, -extent),
                center + egui::vec2(extent, extent),
            ],
            stroke,
        );
        target.line_segment(
            [
                center + egui::vec2(-extent, extent),
                center + egui::vec2(extent, -extent),
            ],
            stroke,
        );
    };

    match look {
        TagLook::Waiting | TagLook::Saving(_) => {
            // Active pills show an animated horizontal barber-pole marquee and fill white as
            // assets finish; queued pills stay still with muted text
            let done = match look {
                TagLook::Saving(done) => *done,
                _ => 0.0,
            };
            painter.rect_filled(rect, CORNER_RADIUS, egui::Color32::from_gray(INPUT_GRAY));
            if matches!(look, TagLook::Saving(_)) {
                let time = ui.ctx().input(|input| input.time);
                let period = 2.0 * MARQUEE_STRIPE_WIDTH;
                let offset = ((time * f64::from(MARQUEE_SPEED)) % f64::from(period)) as f32;
                let track = rect.shrink(1.5);
                let slant = track.height() * 0.6;
                let stripe_painter = ui.painter_at(track);
                let mut x = track.left() - period - slant + offset;
                while x < track.right() + slant {
                    stripe_painter.add(egui::Shape::convex_polygon(
                        vec![
                            egui::pos2(x + slant, track.top()),
                            egui::pos2(x + MARQUEE_STRIPE_WIDTH + slant, track.top()),
                            egui::pos2(x + MARQUEE_STRIPE_WIDTH, track.bottom()),
                            egui::pos2(x, track.bottom()),
                        ],
                        egui::Color32::from_gray(PILL_FILL_GRAY),
                        egui::Stroke::NONE,
                    ));
                    x += period;
                }
            }
            painter.rect_stroke(
                rect,
                CORNER_RADIUS,
                egui::Stroke::new(1.0, egui::Color32::from_gray(CHECKBOX_OUTLINE_GRAY)),
                egui::StrokeKind::Inside,
            );
            // Its turn hasn't come yet
            let text_gray = match look {
                TagLook::Waiting => MUTED_GRAY,
                _ => 0xFF,
            };
            painter.text(
                text_pos,
                egui::Align2::LEFT_CENTER,
                &shown,
                font.clone(),
                egui::Color32::from_gray(text_gray),
            );
            if let Some(close) = &close {
                let gray = match close.hovered() {
                    true => 0xFF,
                    false => MUTED_GRAY,
                };
                draw_close(&painter, egui::Color32::from_gray(gray));
            }
            let filled = rect.with_max_x(rect.left() + rect.width() * done.clamp(0.0, 1.0));
            let filled_painter = ui.painter_at(filled);
            filled_painter.rect_filled(rect, CORNER_RADIUS, egui::Color32::WHITE);
            filled_painter.text(
                text_pos,
                egui::Align2::LEFT_CENTER,
                &shown,
                font,
                egui::Color32::BLACK,
            );
            if let Some(close) = &close {
                let color = match close.hovered() {
                    true => egui::Color32::BLACK,
                    false => egui::Color32::from_gray(CHECKBOX_OUTLINE_GRAY),
                };
                draw_close(&filled_painter, color);
            }
        }
        _ => {
            let fill = match is_hovered && is_clickable {
                true => PILL_HOVER_GRAY,
                false => PILL_FILL_GRAY,
            };
            painter.rect_filled(rect, CORNER_RADIUS, egui::Color32::from_gray(fill));
            let accent = match look {
                TagLook::Saved(_) => Some(SAVED_GREEN),
                TagLook::Failed(_) => Some(ERROR_RED),
                _ => None,
            };
            if let Some(color) = accent {
                painter.rect_stroke(
                    rect,
                    CORNER_RADIUS,
                    egui::Stroke::new(1.0, color),
                    egui::StrokeKind::Inside,
                );
            }
            let text_color = accent.unwrap_or(egui::Color32::WHITE);
            let galley = painter.layout_no_wrap(shown.clone(), font, text_color);
            let text_rect = egui::Align2::LEFT_CENTER.anchor_size(text_pos, galley.size());
            painter.galley(text_rect.min, galley, text_color);
            // Saved files are links
            if matches!(look, TagLook::Saved(_)) && is_hovered && is_clickable {
                painter.hline(
                    text_rect.x_range(),
                    text_rect.bottom(),
                    egui::Stroke::new(1.0, text_color),
                );
            }
            if let Some(close) = &close {
                let gray = match close.hovered() {
                    true => 0xFF,
                    false => MUTED_GRAY,
                };
                draw_close(&painter, egui::Color32::from_gray(gray));
            }
        }
    }

    if let TagLook::Failed(error) = look {
        // What went wrong, in red, under what it went wrong with
        response = response.on_hover_ui(|ui| {
            ui.label(value);
            ui.label(egui::RichText::new(error).color(ERROR_RED));
        });
    } else if let TagLook::Saved(file) = look {
        response = response.on_hover_ui(|ui| {
            if let Some(title) = &file.title {
                ui.label(title);
            }
            ui.label(&file.text);
            if let Some(encoding) = &file.encoding {
                ui.label(
                    egui::RichText::new(format!("Saved in {encoding}"))
                        .color(egui::Color32::from_gray(MUTED_GRAY)),
                );
            }
        });
    } else if let Some(tooltip) = tooltip {
        response = response.on_hover_text(tooltip);
    }
    if is_clickable {
        response = response.on_hover_cursor(POINTER_CURSOR);
    }
    let closed = close.is_some_and(|close| close.clicked());
    (response.clicked() && !closed, closed)
}

/// Page that got written to disk
struct SavedFile {
    title: Option<String>,
    encoding: Option<String>,
    text: String, // For display: same as the URL, except it's not percent-encoded
    url: String,
}

/// Snapshot of user-configurable settings other than tags, used to detect any change after a
/// completed save so results clear and Save becomes available again
#[derive(PartialEq)]
struct SettingsSnapshot {
    output_path: String,
    output_format: OutputFormat,
    output_encoding: Option<&'static str>,
    keep_media: bool,
    keep_fonts: bool,
    keep_frames: bool,
    keep_images: bool,
    keep_scripts: bool,
    keep_styles: bool,
    #[cfg(feature = "browser")]
    browser: bool,
    isolate: bool,
    unwrap_noscript: bool,
    simplify: bool,
    interlink: bool,
    ignore_errors: bool,
    insecure: bool,
    timeout: u64,
}

struct MonolithApp {
    targets: TagField,
    archives: TagField, // Pages get taken from these, never from the network (-a)
    archives_rect: egui::Rect,
    dialog: Option<(Browsing, Receiver<Vec<PathBuf>>)>, // Some while a file dialog is open
    output_path: String,
    output_format: OutputFormat,
    output_encoding: Option<&'static str>, // None keeps the document's own encoding
    keep_media: bool,
    keep_fonts: bool,
    keep_frames: bool,
    keep_images: bool,
    keep_scripts: bool,
    keep_styles: bool,
    #[cfg(feature = "browser")]
    browser: bool,
    isolate: bool,
    unwrap_noscript: bool,
    simplify: bool,
    interlink: bool,
    ignore_errors: bool,
    insecure: bool,
    timeout: u64,                                  // In seconds
    job: Option<Receiver<JobEvent>>,               // Some while pages are being saved
    cancel: Arc<AtomicBool>,                       // Set when the user clicks Stop
    target_cancels: HashMap<u64, Arc<AtomicBool>>, // Per-target cancellation flags
    cancelled_targets: HashSet<u64>,               // Targets cancelled individually
    progress: Arc<JobProgress>,                    // Of the pages being saved
    job_targets: Vec<u64>,                         // Tags of what's being saved, in order
    outcomes: HashMap<u64, TargetResult>,          // Of the targets that are done
    base_config: Config,                           // Read-only defaults from monolith.conf / CLI
}

impl Default for MonolithApp {
    fn default() -> Self {
        Self {
            targets: TagField::default(),
            archives: TagField::default(),
            archives_rect: egui::Rect::NOTHING,
            dialog: None,
            output_path: default_output_path(),
            output_format: OutputFormat::Html,
            output_encoding: None,
            keep_media: false,
            keep_fonts: false,
            keep_frames: true,
            keep_images: true,
            keep_scripts: true,
            keep_styles: true,
            #[cfg(feature = "browser")]
            browser: false,
            isolate: true,
            unwrap_noscript: false,
            simplify: false,
            interlink: false,
            ignore_errors: false,
            insecure: false,
            timeout: TIMEOUT_DEFAULT,
            job: None,
            cancel: Arc::new(AtomicBool::new(false)),
            target_cancels: HashMap::new(),
            cancelled_targets: HashSet::new(),
            progress: Arc::default(),
            job_targets: vec![],
            outcomes: HashMap::new(),
            base_config: Config::default(),
        }
    }
}

impl MonolithApp {
    fn from_config(config: Config, initial_archives: Vec<String>) -> Self {
        let mut app = Self::default();
        if let Some(output) = &config.output
            && !output.is_empty()
            && output != "-"
        {
            app.output_path = output.clone();
        }
        if let Some(format) = &config.output_format {
            app.output_format = OutputFormat::from_monolith(format.clone());
        }
        if let Some(encoding) = &config.encoding {
            app.output_encoding = match_output_encoding(encoding);
        }
        if let Some(remove_fonts) = config.remove_fonts {
            app.keep_fonts = !remove_fonts;
        }
        if let Some(remove_images) = config.remove_images {
            app.keep_images = !remove_images;
        }
        if let Some(remove_js) = config.remove_js {
            app.keep_scripts = !remove_js;
        }
        if let Some(remove_styles) = config.remove_styles {
            app.keep_styles = !remove_styles;
        }
        #[cfg(feature = "browser")]
        if let Some(browser) = config.browser {
            app.browser = browser;
        }
        if let Some(isolate) = config.isolate {
            app.isolate = isolate;
        }
        if let Some(unwrap_noscript) = config.unwrap_noscript {
            app.unwrap_noscript = unwrap_noscript;
        }
        if let Some(simplify) = config.simplify {
            app.simplify = simplify;
        }
        if let Some(interlink) = config.interlink {
            app.interlink = interlink;
        }
        if let Some(ignore_errors) = config.ignore_errors {
            app.ignore_errors = ignore_errors;
        }
        if let Some(insecure) = config.insecure {
            app.insecure = insecure;
        }
        if let Some(timeout) = config.timeout {
            app.timeout = timeout.clamp(TIMEOUT_MIN, TIMEOUT_MAX);
        }
        for archive in initial_archives {
            app.archives.add(&archive);
        }
        app.base_config = config;
        app
    }
}

// Temporary file of the document being saved, gets deleted if the program exits before that's done
static TEMP_CACHE_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

fn temp_cache_path() -> MutexGuard<'static, Option<PathBuf>> {
    TEMP_CACHE_PATH
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn clean_up() {
    #[cfg(feature = "browser")]
    browser::shut_down();
    if let Some(path) = temp_cache_path().take() {
        let _ = fs::remove_file(path);
    }
}

pub(crate) fn run(config: Config, initial_archives: Vec<String>) -> eframe::Result {
    let _ = ctrlc::set_handler(|| {
        clean_up();
        process::exit(INTERRUPTED_EXIT_CODE);
    });

    let program_name = program_name();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(program_name.clone())
        .with_inner_size(WINDOW_SIZE)
        .with_resizable(false)
        .with_decorations(false)
        .with_drag_and_drop(true)
        .with_transparent(true); // Needed for rounded window corners
    if let Ok(icon) = eframe::icon_data::from_png_bytes(WINDOW_ICON) {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        &program_name,
        options,
        Box::new(move |cc| {
            // Stick to the dark theme, otherwise a light system theme would discard these colors
            set_font_sizes(&cc.egui_ctx);
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            cc.egui_ctx
                .options_mut(|options| options.zoom_with_keyboard = false); // The window has a fixed size
            cc.egui_ctx
                .set_visuals_of(egui::Theme::Dark, black_visuals());
            Ok(Box::new(MonolithApp::from_config(config, initial_archives)))
        }),
    )
}

/// Stock fonts it is, in sizes of our own
fn set_font_sizes(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        for text_style in [egui::TextStyle::Body, egui::TextStyle::Button] {
            style
                .text_styles
                .insert(text_style, egui::FontId::proportional(FONT_SIZE));
        }
    });
}

fn program_name() -> String {
    let mut program_name: String = env!("CARGO_PKG_NAME").to_string();
    if let Some(l) = program_name.get_mut(0..1) {
        l.make_ascii_uppercase();
    }
    program_name
}

/// White on black color scheme, with solid white buttons and subtle text fields
fn black_visuals() -> egui::Visuals {
    let mut visuals = egui::Visuals::dark();
    let border = egui::Stroke::new(1.0, egui::Color32::from_gray(BORDER_GRAY));
    let corner_radius = egui::CornerRadius::same(CORNER_RADIUS);

    visuals.panel_fill = egui::Color32::BLACK;
    visuals.window_fill = egui::Color32::BLACK;
    visuals.window_stroke = border;
    visuals.window_corner_radius = corner_radius;
    visuals.menu_corner_radius = corner_radius;
    visuals.extreme_bg_color = egui::Color32::BLACK;
    visuals.faint_bg_color = egui::Color32::BLACK;
    visuals.code.bg_color = egui::Color32::BLACK;
    visuals.text_edit_bg_color = Some(egui::Color32::from_gray(INPUT_GRAY));
    visuals.text_cursor.stroke.color = egui::Color32::WHITE;
    visuals.hyperlink_color = egui::Color32::WHITE;
    visuals.selection.bg_fill = egui::Color32::from_gray(HIGHLIGHT_GRAY);
    visuals.selection.stroke = egui::Stroke::new(1.0, egui::Color32::from_gray(FOCUS_GRAY));
    visuals.interact_cursor = Some(POINTER_CURSOR); // Covers buttons, but not checkboxes

    // These mostly style buttons, the only stock widget here that relies on all of them;
    // noninteractive also applies to labels and disabled buttons, hence its white text
    let widgets = &mut visuals.widgets;
    for (state, fill, text) in [
        (
            &mut widgets.noninteractive,
            BUTTON_DISABLED_GRAY,
            egui::Color32::WHITE,
        ),
        (&mut widgets.inactive, 0xFF, egui::Color32::BLACK),
        (
            &mut widgets.hovered,
            BUTTON_HOVER_GRAY,
            egui::Color32::BLACK,
        ),
        (
            &mut widgets.active,
            BUTTON_ACTIVE_GRAY,
            egui::Color32::BLACK,
        ),
        (&mut widgets.open, BUTTON_HOVER_GRAY, egui::Color32::BLACK),
    ] {
        state.bg_fill = egui::Color32::from_gray(fill);
        state.weak_bg_fill = egui::Color32::from_gray(fill);
        state.bg_stroke = border;
        state.fg_stroke.color = text;
        state.corner_radius = corner_radius;
        state.expansion = 0.0;
    }

    visuals
}

/// Where pages get saved unless said otherwise: the downloads directory (where the system says
/// it is, or where it usually is), the home directory if there's no such thing
fn default_output_path() -> String {
    match default_output_directory() {
        Some(directory) => directory
            .join(DEFAULT_OUTPUT_FILE_NAME)
            .display()
            .to_string(),
        None => DEFAULT_OUTPUT_FILE_NAME.to_string(),
    }
}

fn default_output_directory() -> Option<PathBuf> {
    let user_dirs = UserDirs::new();
    let home = user_dirs.as_ref().map(|dirs| dirs.home_dir().to_path_buf());
    user_dirs
        .as_ref()
        .and_then(|dirs| dirs.download_dir().map(Path::to_path_buf))
        .or_else(|| {
            home.as_ref()
                .map(|home| home.join("Downloads"))
                .filter(|dir| dir.is_dir())
        })
        .or(home)
        .or_else(|| std::env::current_dir().ok())
}

/// Documents can declare their encoding in all kinds of ways, this gets rid of the variety
fn encoding_name(label: &str) -> String {
    Encoding::for_label(label.as_bytes())
        .map_or_else(|| label.to_string(), |encoding| encoding.name().to_string())
}

/// What a file gets named after: the document's title, or its URL if it has none
fn name_of(title: Option<&str>, url: Option<&Url>) -> String {
    match title.filter(|title| !title.trim().is_empty()) {
        Some(title) => title.to_string(),
        None => url.map_or("Untitled".to_string(), untitled_name),
    }
}

fn saved_file(path: &str, title: Option<String>, encoding: Option<String>) -> Option<SavedFile> {
    let path = std::path::absolute(path).ok()?;
    let url = Url::from_file_path(&path).ok()?.to_string();
    let display_path = path.display().to_string().replace(MAIN_SEPARATOR, "/");
    let text = format!("file:///{}", display_path.trim_start_matches('/'));
    Some(SavedFile {
        title,
        encoding,
        text,
        url,
    })
}

/// Opens the URL with whatever the OS uses for it, without waiting for that to finish
fn open_url(url: &str) {
    let url = url.to_string();
    thread::spawn(move || {
        let mut command = if cfg!(target_os = "windows") {
            let mut command = Command::new("rundll32");
            command.arg("url.dll,FileProtocolHandler");
            command
        } else if cfg!(target_os = "macos") {
            Command::new("open")
        } else {
            Command::new("xdg-open")
        };
        let _ = command.arg(url).status();
    });
}

/// Replaces the middle of the text with an ellipsis if it's wider than max_width
fn elide_middle(ui: &egui::Ui, text: &str, font: &egui::FontId, max_width: f32) -> String {
    let width = |text: &str| {
        ui.painter()
            .layout_no_wrap(text.to_string(), font.clone(), egui::Color32::WHITE)
            .size()
            .x
    };
    if width(text) <= max_width {
        return text.to_string();
    }

    let chars: Vec<char> = text.chars().collect();
    let elided = |kept: usize| -> String {
        let tail = kept / 2;
        let head: String = chars[..kept - tail].iter().collect();
        let tail: String = chars[chars.len() - tail..].iter().collect();
        format!("{head}\u{2026}{tail}")
    };

    // Look for the largest number of characters that still fits
    let (mut low, mut high) = (0, chars.len());
    while low < high {
        let middle = (low + high).div_ceil(2);
        if width(&elided(middle)) <= max_width {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    elided(low)
}

/// Runs on the worker thread: build the document, writing it to disk as it's being made
fn save_document(
    mut session: Session,
    target: String,
    output_path: &str,
    format: OutputFormat,
    file: SharedFile,
) -> Result<(String, Option<String>, Option<String>), String> {
    // Directories get files named the default way
    let output_path = output_file_pattern(output_path, DEFAULT_OUTPUT_FILE_NAME);
    let url = parse_target(&target).ok();
    let shared = file.clone();
    let opened = Arc::new(AtomicBool::new(false));
    let opened_flag = Arc::clone(&opened);
    session.set_destination(Box::new(move |title| {
        // It gets named after the first document that makes it in, others get added to it
        let mut writer = shared.writer.lock().unwrap();
        if writer.is_none() {
            let name = name_of(title, url.as_ref());
            let path = format_output_path(&output_path, &name, url.as_ref(), format.to_monolith());

            // Directories that aren't there get created too
            let (file, path) = create_output_file(&path)?;
            *shared.path.lock().unwrap() = Some(path);
            *writer = Some(Box::new(BufWriter::new(file)));
        }
        opened_flag.store(true, Ordering::Relaxed);
        Ok(Box::new(shared.clone()) as Box<dyn Write + Send>)
    }));

    let result = create_monolithic_document(session, target);
    // Where it's ended up, once the file has been created
    let path = file.path.lock().unwrap().clone();
    match (result, path) {
        (Ok(doc), Some(path)) => {
            let title = doc.title.filter(|title| !title.trim().is_empty());
            Ok((path, title, doc.encoding))
        }
        (Ok(_), None) => Err("nothing has been saved".to_string()),
        // The file stays, whatever made it into it may still be of use
        (Err(error), Some(path)) if opened.load(Ordering::Relaxed) => {
            Err(format!("{error} ({path} is incomplete)"))
        }
        (Err(error), _) => Err(error.to_string()),
    }
}

/// Writes a multi-target document into the file it already claimed during probing
fn save_claimed_document(
    mut session: Session,
    target: String,
    path: &str,
) -> Result<(String, Option<String>, Option<String>), String> {
    let opened = Arc::new(AtomicBool::new(false));
    let opened_flag = Arc::clone(&opened);
    let output_path = path.to_string();
    session.set_destination(Box::new(move |_| {
        let file = OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&output_path)?;
        opened_flag.store(true, Ordering::Relaxed);
        Ok(Box::new(BufWriter::new(file)) as Box<dyn Write + Send>)
    }));

    match create_monolithic_document(session, target) {
        Ok(doc) => {
            let title = doc.title.filter(|title| !title.trim().is_empty());
            Ok((path.to_string(), title, doc.encoding))
        }
        // The file stays, whatever made it into it may still be of use
        Err(error) if opened.load(Ordering::Relaxed) => {
            Err(format!("{error} ({path} is incomplete)"))
        }
        Err(error) => {
            // Nothing was written yet, don't leave an empty placeholder behind
            let _ = fs::remove_file(path);
            Err(error.to_string())
        }
    }
}

/// Widths of the label and button columns, shared by the rows that hold a path text field
fn path_row_widths(ui: &egui::Ui) -> (f32, f32) {
    let measure = |text: &str, style: egui::TextStyle| {
        let font = style.resolve(ui.style());
        ui.painter()
            .layout_no_wrap(text.to_string(), font, egui::Color32::WHITE)
            .size()
            .x
            .ceil()
    };
    let label_width = measure(TARGET_LABEL, egui::TextStyle::Body)
        .max(measure(ARCHIVES_LABEL, egui::TextStyle::Body))
        .max(measure(SAVE_TO_LABEL, egui::TextStyle::Body));
    let button_width = measure(TARGET_BUTTON, egui::TextStyle::Button)
        .max(measure(SAVE_TO_BUTTON, egui::TextStyle::Button))
        + 2.0 * ui.spacing().button_padding.x;

    (label_width, button_width)
}

/// Replacement for the native title bar: can be dragged, and it has minimize and close buttons
fn title_bar(ui: &mut egui::Ui) {
    let size = egui::vec2(ui.available_width(), TITLE_BAR_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());

    if response.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }

    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        program_name(),
        egui::TextStyle::Body.resolve(ui.style()),
        egui::Color32::WHITE,
    );

    let button_size = egui::Vec2::from(TITLE_BAR_BUTTON_SIZE);
    let close_rect = egui::Align2::RIGHT_CENTER.align_size_within_rect(button_size, rect);
    if title_bar_button(ui, close_rect, "Close", CLOSE_ICON) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
    }

    let minimize_rect = close_rect.translate(egui::vec2(-button_size.x, 0.0));
    if title_bar_button(ui, minimize_rect, "Minimize", MINIMIZE_ICON) {
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }
}

/// Button drawn on top of the title bar; returns true if it got clicked
fn title_bar_button(ui: &egui::Ui, rect: egui::Rect, label: &str, icon: &[[f32; 4]]) -> bool {
    let response = ui
        .interact(rect, ui.scope_id().with(label), egui::Sense::click())
        .on_hover_cursor(POINTER_CURSOR);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));

    let painter = ui.painter();
    let color = if response.hovered() {
        egui::Color32::WHITE
    } else {
        egui::Color32::from_gray(MUTED_GRAY)
    };
    let stroke = egui::Stroke::new(1.5, color);
    // Right-aligned within the button, so that the icon lines up with the rest of the window
    let center = egui::pos2(rect.right() - TITLE_BAR_ICON_EXTENT, rect.center().y);
    for [x1, y1, x2, y2] in icon {
        painter.line_segment(
            [center + egui::vec2(*x1, *y1), center + egui::vec2(*x2, *y2)],
            stroke,
        );
    }

    response.clicked()
}

/// Custom-drawn checkbox: outline when turned off, white square with a black one inside when on
fn checkbox(ui: &mut egui::Ui, checked: &mut bool, label: &str) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let label_width = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), egui::Color32::WHITE)
        .size()
        .x;
    let size = egui::vec2(
        CHECKBOX_SIZE + CHECKBOX_GAP + label_width,
        CHECKBOX_ROW_HEIGHT,
    );
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.clicked() {
        *checked = !*checked;
        response.mark_changed();
    }
    let is_checked = *checked;
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), is_checked, label)
    });

    // Lights up when turned off, dims the way buttons do when turned on
    let hovered = response.hovered();
    let focused = hovered || response.has_focus();
    let color = match (is_checked, hovered) {
        (true, true) => egui::Color32::from_gray(BUTTON_HOVER_GRAY),
        (true, false) => egui::Color32::WHITE,
        (false, _) if focused => egui::Color32::WHITE,
        (false, _) => egui::Color32::from_gray(MUTED_GRAY),
    };
    let painter = ui.painter();
    let check_box =
        egui::Align2::LEFT_CENTER.align_size_within_rect(egui::Vec2::splat(CHECKBOX_SIZE), rect);
    if is_checked {
        painter.rect_filled(check_box, 3, color);
        painter.rect_filled(
            check_box.shrink(CHECKBOX_MARK_INSET),
            1,
            egui::Color32::BLACK,
        );
    } else {
        let outline = if focused {
            egui::Color32::WHITE
        } else {
            egui::Color32::from_gray(CHECKBOX_OUTLINE_GRAY)
        };
        painter.rect_stroke(
            check_box,
            3,
            egui::Stroke::new(1.0, outline),
            egui::StrokeKind::Inside,
        );
    }

    painter.text(
        check_box.right_center() + egui::vec2(CHECKBOX_GAP, 0.0),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        color,
    );

    response.on_hover_cursor(POINTER_CURSOR);
}

/// Button for picking one of the output formats; returns true if it got clicked
fn format_button(ui: &mut egui::Ui, selected: bool, label: &str) -> bool {
    let (_, rect) = ui.allocate_space(egui::vec2(FORMAT_BUTTON_WIDTH, START_BUTTON_HEIGHT));
    let button = if selected {
        egui::Button::new(label) // Stock buttons are the white ones
    } else {
        let text_color = if ui.is_enabled() && ui.rect_contains_pointer(rect) {
            egui::Color32::WHITE
        } else {
            egui::Color32::from_gray(MUTED_GRAY)
        };
        egui::Button::new(egui::RichText::new(label).color(text_color))
            .fill(egui::Color32::from_gray(INPUT_GRAY))
            .stroke(egui::Stroke::new(
                1.0,
                egui::Color32::from_gray(BORDER_GRAY),
            ))
    };
    ui.put(rect, button).clicked()
}

/// Makes the dropdown match text fields, and keeps the items in its popup readable on black
fn dropdown_visuals(visuals: &mut egui::Visuals) {
    let widgets = &mut visuals.widgets;
    for (state, fill) in [
        (&mut widgets.inactive, INPUT_GRAY),
        (&mut widgets.hovered, BORDER_GRAY),
        (&mut widgets.active, BORDER_GRAY),
        (&mut widgets.open, BORDER_GRAY),
    ] {
        state.bg_fill = egui::Color32::from_gray(fill);
        state.weak_bg_fill = egui::Color32::from_gray(fill);
        state.fg_stroke.color = egui::Color32::WHITE;
    }
    visuals.selection.stroke.color = egui::Color32::WHITE;
}

/// Stock buttons reserve no room for the border when not hovered, which makes them change size
fn dropdown_item_visuals(visuals: &mut egui::Visuals) {
    dropdown_visuals(visuals);
    let widgets = &mut visuals.widgets;
    for state in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
    ] {
        state.bg_stroke = egui::Stroke::NONE;
    }
}

/// Understands plain seconds, as well as things like "90s", "2m" or "1m 30s"
fn parse_timeout(text: &str) -> Option<f64> {
    let text = text.trim().to_lowercase();
    if text.is_empty() {
        return None;
    }

    let mut seconds = 0.0;
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let number_end = rest
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(rest.len());
        let number: f64 = rest[..number_end].parse().ok()?;
        rest = rest[number_end..].trim_start();

        let unit_end = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        seconds += number
            * match &rest[..unit_end] {
                "" | "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
                "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
                _ => return None,
            };
        rest = rest[unit_end..].trim_start();
    }

    Some(
        seconds
            .round()
            .clamp(TIMEOUT_MIN as f64, TIMEOUT_MAX as f64),
    )
}

/// Label for one of the rows or groups of options, never gets wrapped
fn row_label(ui: &mut egui::Ui, text: &str) {
    let text = egui::RichText::new(text).color(egui::Color32::from_gray(MUTED_GRAY));
    ui.add(egui::Label::new(text).extend());
}

/// Full-width row made of a label, a text field and a button; returns whether the button got
/// clicked, whether Enter got pressed inside the text field, and the text field itself
fn path_row(
    ui: &mut egui::Ui,
    (label, hint, button): (&str, &str, &str),
    (label_width, button_width): (f32, f32),
    value: &mut String,
    id: egui::Id,
) -> (bool, bool, egui::Response) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GRID_SPACING;

        // Rows can do without a label (it's elsewhere)
        if label_width > 0.0 {
            label_column(ui, label, label_width);
        }

        let field_width = (ui.available_width() - button_width - GRID_SPACING).max(MIN_FIELD_WIDTH);
        let field = ui.add_sized(
            [field_width, ROW_HEIGHT],
            egui::TextEdit::singleline(value)
                .id(id)
                .hint_text(hint)
                .text_color(egui::Color32::WHITE)
                .margin(INPUT_MARGIN)
                .desired_width(field_width),
        );
        let submitted = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let text_width = ui
            .painter()
            .layout_no_wrap(
                value.clone(),
                egui::TextStyle::Body.resolve(ui.style()),
                egui::Color32::WHITE,
            )
            .size()
            .x;
        let field = match text_width > field_width - INPUT_MARGIN.sum().x {
            true => field.on_hover_text(value.as_str()),
            false => field,
        };

        let clicked = ui
            .add_sized([button_width, ROW_HEIGHT], egui::Button::new(button))
            .clicked();

        (clicked, submitted, field)
    })
    .inner
}

/// Room for a label, to the left of what it's for
fn label_column(ui: &mut egui::Ui, label: &str, label_width: f32) {
    ui.allocate_ui_with_layout(
        egui::vec2(label_width, ROW_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(label_width);
            row_label(ui, label);
        },
    );
}

/// Puts the cursor at the end of the text field, the field gets typed into from there
fn focus_at_end(ui: &egui::Ui, field: &egui::Response, text: &str) {
    let mut state = egui::TextEdit::load_state(ui.ctx(), field.id).unwrap_or_default();
    let end = egui::text::CCursor::new(text.chars().count());
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(end)));
    egui::TextEdit::store_state(ui.ctx(), field.id, state);
    field.request_focus();
    field.scroll_to_me(None);
}

impl MonolithApp {
    fn start(&mut self, ctx: &egui::Context) {
        let mut options: MonolithOptions = MonolithOptions {
            base_url: self.base_config.base_url.clone(),
            prefer_media_type: self.base_config.prefer_media_type.clone(),
            ignore_errors: self.ignore_errors,
            insecure: self.insecure,
            timeout: self.timeout,
            silent: true,
            ..Default::default()
        };
        if let Some(user_agent) = &self.base_config.user_agent {
            options.user_agent = Some(user_agent.clone());
            #[cfg(feature = "browser")]
            {
                options.browser_user_agent = Some(user_agent.clone());
            }
        }
        if let Some(domains) = &self.base_config.domains
            && !domains.is_empty()
        {
            options.domains = Some(domains.clone());
        }
        options.whitelist_domains =
            self.base_config.whitelist.unwrap_or(false) && options.domains.is_some();
        if let Some(headers) = &self.base_config.headers {
            for raw in headers {
                if let Ok(header) = parse_header(raw) {
                    options.headers.push(header);
                }
            }
        }
        if !self.keep_media {
            options.remove_elements = vec!["audio".to_string(), "video".to_string()];
        }
        if let Some(remove) = &self.base_config.remove_elements {
            options.remove_elements.extend(remove.iter().cloned());
        }
        if !self.keep_frames {
            options.wipe_elements = vec!["frame".to_string(), "iframe".to_string()];
        }
        if let Some(wipe) = &self.base_config.wipe_elements {
            options.wipe_elements.extend(wipe.iter().cloned());
        }
        options.remove_fonts = !self.keep_fonts;
        options.remove_images = !self.keep_images;
        options.remove_styles = !self.keep_styles;
        options.remove_js = !self.keep_scripts;
        // What's typed or being edited counts too
        self.clear_results();
        self.targets.finish_editing();
        self.targets.commit_entry();
        self.archives.finish_editing();
        self.archives.commit_entry();
        let targets: Vec<(u64, String)> = self
            .targets
            .tags
            .iter()
            .map(|tag| (tag.id, tag.value.clone()))
            .collect();
        if targets.is_empty() {
            return;
        }
        let archive_paths = self.archives.values();
        #[cfg(feature = "browser")]
        {
            // Browsers would go online, archives are all there is with them
            options.browser = self.browser && archive_paths.is_empty();
            self.base_config.apply_browser_options(&mut options);
        }
        let cookie_file = self.base_config.cookie_file.clone();
        let concurrency = targets.len().clamp(1, DEFAULT_TARGET_CONCURRENCY);
        options.isolate = self.isolate;
        options.threads = scaled_session_threads(30, concurrency);
        options.unwrap_noscript = self.unwrap_noscript;
        options.simplify = self.simplify;
        options.output_format = self.output_format.to_monolith();
        options.encoding = self.output_encoding.map(str::to_string);
        let chosen_encoding = self.output_encoding;

        self.job_targets = targets.iter().map(|(id, _)| *id).collect();
        let output_path = self.output_path.clone();
        let format = self.output_format;
        let interlink = self.interlink;
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Arc::clone(&cancel);
        let target_cancels: HashMap<u64, Arc<AtomicBool>> = targets
            .iter()
            .map(|(id, _)| (*id, Arc::new(AtomicBool::new(false))))
            .collect();
        self.target_cancels = target_cancels.clone();
        self.cancelled_targets.clear();
        let progress = Arc::new(JobProgress::default());
        self.progress = Arc::clone(&progress);

        thread::spawn(move || {
            let tx = Mutex::new(tx);
            let send_event = |event: JobEvent| {
                let _ = tx.lock().unwrap().send(event);
            };
            let is_target_cancelled = |id: u64| -> bool {
                cancel.load(Ordering::Relaxed)
                    || target_cancels
                        .get(&id)
                        .is_some_and(|flag| flag.load(Ordering::Relaxed))
            };
            let cancel_flag_for = |id: u64| -> Arc<AtomicBool> {
                target_cancels
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| Arc::clone(&cancel))
            };

            // Set up cache (attempt to create temporary file)
            let temp_cache_file: Option<NamedTempFile> =
                Builder::new().prefix("monolith-").tempfile().ok();
            *temp_cache_path() = temp_cache_file
                .as_ref()
                .map(|file| file.path().to_path_buf());
            let cache = Cache::new(
                CACHE_ASSET_FILE_SIZE_THRESHOLD,
                temp_cache_file
                    .as_ref()
                    .map(|file| file.path().display().to_string()),
            );

            let mut cookies: Option<Vec<Cookie>> = None;
            let mut prep_error: Option<String> = None;
            if let Some(path) = &cookie_file {
                match fs::read_to_string(path) {
                    Ok(contents) => match parse_cookie_file_contents(&contents) {
                        Ok(parsed) => cookies = Some(parsed),
                        Err(_) => {
                            prep_error = Some(format!(
                                "could not parse specified cookie file \"{}\"",
                                path
                            ));
                        }
                    },
                    Err(_) => {
                        prep_error =
                            Some(format!("could not read specified cookie file \"{}\"", path));
                    }
                }
            }

            // Pages get taken from archives, if there are any (same as -a)
            let mut raw_archives: Vec<Vec<u8>> = vec![];
            let mut archive_error: Option<String> = prep_error;
            if archive_error.is_none() {
                for path in &archive_paths {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    match fs::read(path) {
                        Ok(data) => raw_archives.push(data),
                        Err(error) => {
                            archive_error = Some(format!("could not read {path}: {error}"));
                        }
                    }
                }
            }
            let archives = match archive_error {
                Some(error) => Err(error),
                None if cancel.load(Ordering::Relaxed) => Ok(vec![]),
                None => read_archives(raw_archives).map_err(|error| error.to_string()),
            };

            let new_session = |archives: &[Arc<Vec<u8>>],
                               target_cancel: Arc<AtomicBool>|
             -> Result<Session, MonolithError> {
                let mut session =
                    Session::new(Some(cache.clone()), cookies.clone(), options.clone())?;
                session.set_cancel(target_cancel);
                if !archives.is_empty() {
                    session.use_archives(archives);
                }
                Ok(session)
            };

            let is_warc = matches!(format, OutputFormat::Warc | OutputFormat::WarcGz);
            if !cancel.load(Ordering::Relaxed) {
                match archives {
                    Err(error) => {
                        for (id, _) in targets {
                            if !is_target_cancelled(id) {
                                send_event(JobEvent::Saved(id, Err(error.clone())));
                            }
                        }
                        ctx.request_repaint();
                    }
                    Ok(archives) if targets.len() == 1 => {
                        let (id, target) = targets.into_iter().next().unwrap();
                        if !is_target_cancelled(id) {
                            let prefetch = Arc::new(PrefetchProgress::default());
                            progress.set_prefetch(id, Arc::clone(&prefetch));
                            ctx.request_repaint();

                            let records = Records::default();
                            let result = new_session(&archives, cancel_flag_for(id))
                                .map_err(|error| error.to_string())
                                .and_then(|mut session| {
                                    session.prefetch_progress = Some(prefetch);
                                    if is_warc {
                                        session.share_records(&records);
                                    }
                                    save_document(
                                        session,
                                        target,
                                        &output_path,
                                        format,
                                        SharedFile::default(),
                                    )
                                    .map(
                                        |(path, title, detected)| {
                                            let detected_encoding =
                                                detected.as_deref().map(encoding_name);
                                            let encoding = chosen_encoding
                                                .map(str::to_string)
                                                .or(detected_encoding);
                                            (path, title, encoding)
                                        },
                                    )
                                });
                            progress.clear_prefetch(id);
                            if !(is_target_cancelled(id) && result.is_err()) {
                                send_event(JobEvent::Saved(id, result));
                            }
                            ctx.request_repaint();
                        }
                    }
                    Ok(archives) if is_warc => {
                        // One WARC archive for everything: targets fetch and build complete
                        // records in parallel (one per hostname), then write in original order so
                        // the archive is named after the first target that succeeds
                        let records = Records::default();
                        let destination =
                            output_file_pattern(&output_path, DEFAULT_OUTPUT_FILE_NAME);
                        let scheduled: Vec<(Option<String>, (u64, String))> = targets
                            .into_iter()
                            .map(|(id, target)| (target_host_key(&target), (id, target)))
                            .collect();
                        let built =
                            run_parallel_by_host(scheduled, concurrency, |_, (id, target)| {
                                if is_target_cancelled(id) {
                                    return None;
                                }
                                let prefetch = Arc::new(PrefetchProgress::default());
                                progress.set_prefetch(id, Arc::clone(&prefetch));
                                ctx.request_repaint();

                                let buffer = MemoryBuffer::default();
                                let writer = buffer.clone();
                                let captured_title: Arc<Mutex<Option<String>>> =
                                    Arc::new(Mutex::new(None));
                                let title_slot = Arc::clone(&captured_title);
                                let url = parse_target(&target).ok();
                                let result = new_session(&archives, cancel_flag_for(id))
                                    .map_err(|error| error.to_string())
                                    .and_then(|mut session| {
                                        session.prefetch_progress = Some(prefetch);
                                        session.share_records(&records);
                                        session.set_destination(Box::new(move |title| {
                                            *title_slot.lock().unwrap() = title.map(str::to_string);
                                            Ok(Box::new(writer.clone()) as Box<dyn Write + Send>)
                                        }));
                                        create_monolithic_document(session, target)
                                            .map_err(|error| error.to_string())
                                    });
                                progress.clear_prefetch(id);
                                if is_target_cancelled(id) {
                                    return None;
                                }
                                match result {
                                    Ok(doc) => {
                                        let bytes = std::mem::take(&mut *buffer.0.lock().unwrap());
                                        let dest_title = captured_title.lock().unwrap().take();
                                        let title =
                                            doc.title.filter(|title| !title.trim().is_empty());
                                        let detected_encoding =
                                            doc.encoding.as_deref().map(encoding_name);
                                        let encoding = chosen_encoding
                                            .map(str::to_string)
                                            .or(detected_encoding);
                                        Some((id, bytes, dest_title, url, title, encoding))
                                    }
                                    Err(error) => {
                                        send_event(JobEvent::Saved(id, Err(error)));
                                        ctx.request_repaint();
                                        None
                                    }
                                }
                            });

                        let mut archive: Option<(BufWriter<fs::File>, String)> = None;
                        for (id, bytes, dest_title, url, title, encoding) in
                            built.into_iter().flatten()
                        {
                            if is_target_cancelled(id) {
                                continue;
                            }
                            let write_res: Result<String, String> = (|| {
                                if archive.is_none() {
                                    let name = name_of(dest_title.as_deref(), url.as_ref());
                                    let formatted = format_output_path(
                                        &destination,
                                        &name,
                                        url.as_ref(),
                                        format.to_monolith(),
                                    );
                                    let (file, path) = create_output_file(&formatted)
                                        .map_err(|error| error.to_string())?;
                                    archive = Some((BufWriter::new(file), path));
                                }
                                let (out, path) = archive.as_mut().unwrap();
                                out.write_all(&bytes)
                                    .and_then(|_| out.flush())
                                    .map_err(|error| error.to_string())?;
                                Ok(path.clone())
                            })(
                            );
                            let outcome = write_res.map(|path| (path, title, encoding));
                            send_event(JobEvent::Saved(id, outcome));
                            ctx.request_repaint();
                        }
                        // Everything that's been written gets to be in the file
                        drop(archive);
                    }
                    Ok(archives) if !interlink => {
                        // Save all targets in a single parallel pass (one per hostname) without
                        // probing upfront when interlinking is off
                        let scheduled: Vec<(Option<String>, (u64, String))> = targets
                            .into_iter()
                            .map(|(id, target)| (target_host_key(&target), (id, target)))
                            .collect();
                        run_parallel_by_host(scheduled, concurrency, |_, (id, target)| {
                            if is_target_cancelled(id) {
                                return;
                            }
                            let prefetch = Arc::new(PrefetchProgress::default());
                            progress.set_prefetch(id, Arc::clone(&prefetch));
                            ctx.request_repaint();

                            let result = new_session(&archives, cancel_flag_for(id))
                                .map_err(|error| error.to_string())
                                .and_then(|mut session| {
                                    session.prefetch_progress = Some(prefetch);
                                    save_document(
                                        session,
                                        target,
                                        &output_path,
                                        format,
                                        SharedFile::default(),
                                    )
                                    .map(
                                        |(path, title, detected)| {
                                            let detected_encoding =
                                                detected.as_deref().map(encoding_name);
                                            let encoding = chosen_encoding
                                                .map(str::to_string)
                                                .or(detected_encoding);
                                            (path, title, encoding)
                                        },
                                    )
                                });
                            progress.clear_prefetch(id);
                            if !(is_target_cancelled(id) && result.is_err()) {
                                send_event(JobEvent::Saved(id, result));
                            }
                            ctx.request_repaint();
                        });
                    }
                    Ok(archives) => {
                        // Pass 1: probe all targets in parallel (one per hostname), then claim
                        // output files sequentially so documents can rewrite links between them
                        let destination =
                            output_file_pattern(&output_path, DEFAULT_OUTPUT_FILE_NAME);
                        let probe_items: Vec<(Option<String>, (u64, String))> = targets
                            .into_iter()
                            .map(|(id, target)| (target_host_key(&target), (id, target)))
                            .collect();
                        let probed_results =
                            run_parallel_by_host(probe_items, concurrency, |_, (id, target)| {
                                if is_target_cancelled(id) {
                                    return None;
                                }
                                progress.set_prefetch(id, Arc::new(PrefetchProgress::default()));
                                ctx.request_repaint();

                                let probed = new_session(&archives, cancel_flag_for(id))
                                    .and_then(|session| probe_target(session, &target));
                                progress.clear_prefetch(id);

                                match probed {
                                    Ok(probed) if !is_target_cancelled(id) => {
                                        Some((id, target, probed))
                                    }
                                    Ok(_) => None,
                                    Err(_) if is_target_cancelled(id) => None,
                                    Err(error) => {
                                        send_event(JobEvent::Saved(id, Err(error.to_string())));
                                        ctx.request_repaint();
                                        None
                                    }
                                }
                            });

                        let mut claims: Vec<Claim> = vec![];
                        for (id, target, probed) in probed_results.into_iter().flatten() {
                            if is_target_cancelled(id) {
                                continue;
                            }
                            let given_url = parse_target(&target).ok();
                            let original_url = given_url.clone().filter(|url| *url != probed.url);
                            let identity = probed.credentials.cache_key(&probed.url);

                            // Same document given twice (or redirected to) gets saved once
                            if let Some(existing) =
                                claims.iter_mut().find(|claim| claim.identity == identity)
                            {
                                existing.tags.push(id);
                                if let Some(url) = original_url {
                                    existing.original_urls.push(url);
                                }
                                continue;
                            }

                            let name = name_of(probed.title.as_deref(), Some(&probed.url));
                            let formatted = format_output_path(
                                &destination,
                                &name,
                                given_url.as_ref(),
                                format.to_monolith(),
                            );
                            match create_output_file(&formatted) {
                                Ok((_, path)) => claims.push(Claim {
                                    tags: vec![id],
                                    url: probed.url,
                                    original_urls: original_url.into_iter().collect(),
                                    credentials: probed.credentials,
                                    identity,
                                    path,
                                }),
                                Err(error) => {
                                    send_event(JobEvent::Saved(id, Err(error.to_string())));
                                    ctx.request_repaint();
                                }
                            }
                        }

                        if cancel.load(Ordering::Relaxed) {
                            // Remove unused placeholder files claimed during probing
                            for claim in &claims {
                                let _ = fs::remove_file(&claim.path);
                            }
                        } else {
                            // Pass 2: save all claimed documents in parallel (one per hostname)
                            let files: Vec<(Url, PathBuf)> = claims
                                .iter()
                                .flat_map(|claim| {
                                    std::iter::once(&claim.url)
                                        .chain(claim.original_urls.iter())
                                        .map(|url| (url.clone(), PathBuf::from(&claim.path)))
                                })
                                .collect();
                            let save_items: Vec<(Option<String>, &Claim)> = claims
                                .iter()
                                .map(|claim| {
                                    let host = matches!(claim.url.scheme(), "http" | "https")
                                        .then(|| claim.url.host_str())
                                        .flatten()
                                        .map(|host| host.to_ascii_lowercase());
                                    (host, claim)
                                })
                                .collect();
                            run_parallel_by_host(save_items, concurrency, |_, claim| {
                                if claim.tags.iter().all(|&id| is_target_cancelled(id)) {
                                    let _ = fs::remove_file(&claim.path);
                                    return;
                                }
                                let prefetch = Arc::new(PrefetchProgress::default());
                                for &id in &claim.tags {
                                    if !is_target_cancelled(id) {
                                        progress.set_prefetch(id, Arc::clone(&prefetch));
                                    }
                                }
                                ctx.request_repaint();

                                let claim_cancel = claim
                                    .tags
                                    .iter()
                                    .copied()
                                    .find(|&id| !is_target_cancelled(id))
                                    .map(&cancel_flag_for)
                                    .unwrap_or_else(|| Arc::clone(&cancel));
                                let result = new_session(&archives, claim_cancel)
                                    .map_err(|error| error.to_string())
                                    .and_then(|mut session| {
                                        session.add_credentials(&claim.credentials);
                                        if let Some(original_url) = claim.original_urls.first() {
                                            session.set_target_origin(original_url);
                                        }
                                        session.link_files(Path::new(&claim.path), &files);
                                        session.prefetch_progress = Some(prefetch);

                                        save_claimed_document(
                                            session,
                                            claim.url.to_string(),
                                            &claim.path,
                                        )
                                        .map(
                                            |(path, title, detected)| {
                                                let detected_encoding =
                                                    detected.as_deref().map(encoding_name);
                                                let encoding = chosen_encoding
                                                    .map(str::to_string)
                                                    .or(detected_encoding);
                                                (path, title, encoding)
                                            },
                                        )
                                    });
                                for &id in &claim.tags {
                                    progress.clear_prefetch(id);
                                }
                                if result.is_err()
                                    && claim.tags.iter().all(|&id| is_target_cancelled(id))
                                {
                                    return;
                                }
                                for &id in &claim.tags {
                                    if !is_target_cancelled(id) {
                                        send_event(JobEvent::Saved(id, result.clone()));
                                    }
                                }
                                ctx.request_repaint();
                            });
                        }
                    }
                }
            }

            // The sessions (and the cache database) are gone by now,
            // so dropping the temp file removes the database from disk
            drop(cache);
            drop(temp_cache_file);

            // Wake the UI up to find out it's all done (there's no one to send anything to now)
            drop(tx);
            ctx.request_repaint();
        });

        self.job = Some(rx);
    }

    fn stop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        for flag in self.target_cancels.values() {
            flag.store(true, Ordering::SeqCst);
        }
        #[cfg(feature = "browser")]
        thread::spawn(browser::cancel_running);
    }

    fn cancel_target(&mut self, id: u64) {
        if let Some(flag) = self.target_cancels.get(&id)
            && !flag.swap(true, Ordering::SeqCst)
        {
            self.cancelled_targets.insert(id);
            self.progress.clear_prefetch(id);
            #[cfg(feature = "browser")]
            thread::spawn(browser::cancel_cancelled);
        }
        self.targets.remove(id);
        self.job_targets.retain(|&tag_id| tag_id != id);
        self.outcomes.remove(&id);
    }

    fn poll_job(&mut self) {
        loop {
            let Some(received) = self.job.as_ref().map(|rx| rx.try_recv()) else {
                return;
            };
            match received {
                Ok(JobEvent::Saved(id, result)) => {
                    if !self.cancelled_targets.contains(&id) {
                        self.outcomes.insert(id, result);
                    }
                }
                Err(TryRecvError::Empty) => return, // Still working
                // It's done, everything it had to say has been said
                Err(TryRecvError::Disconnected) => break,
            }
        }
        self.job = None;

        if self.cancel.load(Ordering::Relaxed) {
            return;
        }

        for id in &self.job_targets {
            if self.cancelled_targets.contains(id) {
                continue;
            }
            self.outcomes
                .entry(*id)
                .or_insert_with(|| Err("worker thread stopped unexpectedly".to_string()));
        }
    }

    /// Snapshot of settings other than tags, to detect edits after a completed save
    fn settings_snapshot(&self) -> SettingsSnapshot {
        SettingsSnapshot {
            output_path: self.output_path.clone(),
            output_format: self.output_format,
            output_encoding: self.output_encoding,
            keep_media: self.keep_media,
            keep_fonts: self.keep_fonts,
            keep_frames: self.keep_frames,
            keep_images: self.keep_images,
            keep_scripts: self.keep_scripts,
            keep_styles: self.keep_styles,
            #[cfg(feature = "browser")]
            browser: self.browser,
            isolate: self.isolate,
            unwrap_noscript: self.unwrap_noscript,
            simplify: self.simplify,
            interlink: self.interlink,
            ignore_errors: self.ignore_errors,
            insecure: self.insecure,
            timeout: self.timeout,
        }
    }

    /// Whether the last run produced at least one saved file (Save stays disabled until changed)
    fn has_saved_results(&self) -> bool {
        self.outcomes.values().any(Result::is_ok)
    }

    /// Tags go back to being what's to be saved, rather than what's been saved
    fn clear_results(&mut self) {
        self.job_targets.clear();
        self.outcomes.clear();
        self.target_cancels.clear();
        self.cancelled_targets.clear();
    }

    /// How tags of targets look: what's being saved, what's been saved, and what couldn't be
    fn target_looks(&self) -> HashMap<u64, TagLook> {
        let prefetches = self
            .progress
            .prefetches
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut looks = HashMap::new();
        for id in &self.job_targets {
            if self.cancelled_targets.contains(id) {
                looks.insert(*id, TagLook::Plain);
                continue;
            }
            let look = match self.outcomes.get(id) {
                Some(Ok((path, title, encoding))) => {
                    match saved_file(path, title.clone(), encoding.clone()) {
                        Some(file) => TagLook::Saved(Rc::new(file)),
                        None => TagLook::Plain,
                    }
                }
                Some(Err(error)) => TagLook::Failed(error.clone()),
                None if self.job.is_none() => TagLook::Plain,
                None => match prefetches.get(id) {
                    Some(prefetch) => {
                        let (done, total) = prefetch.counts();
                        match total > 0 {
                            true => TagLook::Saving(done as f32 / total as f32),
                            false => TagLook::Saving(0.0),
                        }
                    }
                    None => TagLook::Waiting,
                },
            };
            looks.insert(*id, look);
        }
        looks
    }

    /// Picks a file for the given tag, or any number of them for new tags
    fn browse_tags(&mut self, ctx: &egui::Context, field: Field, tag: Option<u64>) {
        let dialog = match field {
            Field::Targets => rfd::AsyncFileDialog::new().add_filter(
                "Pages and archives",
                &[
                    "html",
                    "htm",
                    "mht",
                    "mhtml",
                    "warc",
                    "gz",
                    "har",
                    "webarchive",
                ],
            ),
            Field::Archives => {
                rfd::AsyncFileDialog::new().add_filter("Archives", ARCHIVE_EXTENSIONS)
            }
        };
        match tag {
            Some(_) => self.open_dialog(ctx, Browsing::Tag(field, tag), async move {
                dialog.pick_file().await.into_iter().collect()
            }),
            None => self.open_dialog(ctx, Browsing::Tag(field, None), async move {
                dialog.pick_files().await.unwrap_or_default()
            }),
        }
    }

    fn field_mut(&mut self, field: Field) -> &mut TagField {
        match field {
            Field::Targets => &mut self.targets,
            Field::Archives => &mut self.archives,
        }
    }

    /// Shows a file dialog without keeping the window from being drawn (it'd look like it's not
    /// responding otherwise), it's done once the files it's for get picked
    fn open_dialog(
        &mut self,
        ctx: &egui::Context,
        browsing: Browsing,
        dialog: impl Future<Output = Vec<rfd::FileHandle>> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let paths: Vec<PathBuf> = block_on(dialog)
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect();
            let _ = tx.send(paths);
            ctx.request_repaint();
        });
        self.dialog = Some((browsing, rx));
    }

    /// What's been picked in the file dialog, once it's been closed
    fn poll_dialog(&mut self) {
        let Some(received) = self.dialog.as_ref().map(|(_, rx)| rx.try_recv()) else {
            return;
        };
        let paths = match received {
            Err(TryRecvError::Empty) => return,
            Ok(paths) => paths,
            Err(TryRecvError::Disconnected) => vec![],
        };
        let Some((browsing, _)) = self.dialog.take() else {
            return;
        };

        match browsing {
            Browsing::Tag(field, tag) => {
                let tags = self.field_mut(field);
                let mut changed = false;
                match tag {
                    Some(id) => {
                        if let Some(path) = paths.first() {
                            changed |= tags.set(id, &path.display().to_string());
                        }
                    }
                    None => {
                        for path in &paths {
                            changed |= tags.add(&path.display().to_string());
                        }
                    }
                }
                tags.focus = Some(None);
                if changed {
                    self.clear_results();
                }
            }
            Browsing::OutputPath => {
                if let Some(path) = paths.first() {
                    let next = path.display().to_string();
                    if self.output_path != next {
                        self.output_path = next;
                        self.clear_results();
                    }
                }
            }
        }
    }

    /// Handles files dragged and dropped onto the window: drops over Archive(s) go into archives,
    /// everything else goes into Target(s) (extracting URLs from .webloc/.url/.desktop files)
    fn handle_dropped_files(&mut self, ctx: &egui::Context, locked: bool) {
        if locked {
            return;
        }
        let dropped = ctx.input(|input| input.raw.dropped_files.clone());
        if dropped.is_empty() {
            return;
        }
        let pointer = ctx.input(|input| input.pointer.hover_pos().or(input.pointer.latest_pos()));
        let field = match pointer.is_some_and(|pos| self.archives_rect.contains(pos)) {
            true => Field::Archives,
            false => Field::Targets,
        };
        let mut changed = false;
        for file in dropped {
            let path = file.path();
            if !path.is_file() {
                continue;
            }
            let value = match field {
                Field::Targets => {
                    extract_shortcut_url(path).unwrap_or_else(|| path.display().to_string())
                }
                Field::Archives => path.display().to_string(),
            };
            changed |= self.field_mut(field).add(&value);
        }
        if changed {
            self.clear_results();
            ctx.request_repaint();
        }
    }

    /// Row with a label, and a field of tags
    fn tag_row(
        &mut self,
        ui: &mut egui::Ui,
        field: Field,
        label_width: f32,
        (locked, dialog_open, drop_hovered): (bool, bool, bool),
    ) -> TagFieldOutput {
        let (label, hint, lines) = match field {
            Field::Targets => (TARGET_LABEL, TARGET_HINT, TARGET_LINES),
            Field::Archives => (ARCHIVES_LABEL, ARCHIVES_HINT, ARCHIVES_LINES),
        };
        let looks = match field {
            Field::Targets => self.target_looks(),
            Field::Archives => HashMap::new(),
        };

        // The label is to the left of the first line, the field gets the rest of the width; the
        // way it's put together keeps the field from growing the window
        let area = egui::Rect::from_min_size(
            ui.cursor().min,
            egui::vec2(ui.available_width(), field_height(lines)),
        );
        if field == Field::Archives {
            self.archives_rect = area;
        }
        let (label_area, field_area) = area.split_left_right_at_x(area.min.x + label_width);
        let field_area = field_area.with_min_x(field_area.min.x + GRID_SPACING);
        label_column(
            &mut ui.new_child(egui::UiBuilder::new().max_rect(label_area)),
            label,
            label_width,
        );
        let output = self.field_mut(field).show(
            &mut ui.new_child(egui::UiBuilder::new().max_rect(field_area)),
            (label, hint, lines),
            (locked, dialog_open, drop_hovered),
            &looks,
        );
        ui.advance_cursor_after_rect(area);

        if let Some(tag) = output.browse {
            self.browse_tags(ui.ctx(), field, tag);
        }
        if let Some(id) = output.cancelled {
            self.cancel_target(id);
            ui.ctx().request_repaint();
        }
        if output.changed {
            self.clear_results();
        }
        output
    }

    fn browse_output_path(&mut self, ctx: &egui::Context) {
        let (directory, name) = output_dialog_location(&self.output_path);
        let mut dialog = rfd::AsyncFileDialog::new().set_file_name(name);
        if let Some(directory) = directory.filter(|directory| directory.is_dir()) {
            dialog = dialog.set_directory(directory);
        }
        self.open_dialog(ctx, Browsing::OutputPath, async move {
            dialog.save_file().await.into_iter().collect()
        });
    }

    /// Row of options, split into three columns
    fn options_row(&mut self, ui: &mut egui::Ui) {
        ui.scope(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend); // Never wrap labels here

            ui.columns_const(|[assets, behavior, network]| {
                assets.spacing_mut().item_spacing.y = CHECKBOX_ROW_SPACING;
                behavior.spacing_mut().item_spacing.y = CHECKBOX_ROW_SPACING;
                network.spacing_mut().item_spacing.y = CHECKBOX_ROW_SPACING;

                checkbox(assets, &mut self.keep_media, "Include audio & video");
                checkbox(assets, &mut self.keep_fonts, "Include fonts");
                checkbox(assets, &mut self.keep_frames, "Include (i)frames");
                checkbox(assets, &mut self.keep_images, "Include images");
                checkbox(assets, &mut self.keep_scripts, "Include scripts");
                checkbox(assets, &mut self.keep_styles, "Include styles");

                #[cfg(feature = "browser")]
                behavior
                    .add_enabled_ui(self.archives.tags.is_empty(), |ui| {
                        checkbox(ui, &mut self.browser, "Render in browser")
                    })
                    .response
                    .on_disabled_hover_text("Browsers would go online, pages come from archives");
                checkbox(behavior, &mut self.isolate, "Isolate document");
                checkbox(behavior, &mut self.unwrap_noscript, "Unwrap NOSCRIPT");
                checkbox(behavior, &mut self.simplify, "Simplify");
                let can_interlink = !matches!(
                    self.output_format,
                    OutputFormat::Warc | OutputFormat::WarcGz
                );
                behavior
                    .add_enabled_ui(can_interlink, |ui| {
                        checkbox(ui, &mut self.interlink, "Interlink pages")
                    })
                    .response
                    .on_disabled_hover_text("WARC already bundles all targets into one archive");

                checkbox(network, &mut self.ignore_errors, "Ignore network errors");
                checkbox(network, &mut self.insecure, "Accept invalid certificates");
                network.scope(|ui| self.timeout_slider(ui));
            });
        });
    }

    fn can_start(&self) -> bool {
        self.job.is_none()
            && self.dialog.is_none()
            && !self.has_saved_results()
            && !(self.targets.tags.is_empty() && self.targets.entry.trim().is_empty())
            && !self.output_path.is_empty()
    }

    /// Network request timeout, same as the -t flag of the CLI
    fn timeout_slider(&mut self, ui: &mut egui::Ui) {
        row_label(ui, "Network timeout:");

        // Stock colors are meant for buttons: the rail would be white, and so would the value
        dropdown_visuals(ui.visuals_mut());
        ui.visuals_mut().widgets.inactive.bg_fill = egui::Color32::from_gray(BORDER_GRAY);
        ui.spacing_mut().slider_width = ui.available_width() - TIMEOUT_VALUE_WIDTH;

        ui.add(
            egui::Slider::new(&mut self.timeout, TIMEOUT_MIN..=TIMEOUT_SLIDER_MAX)
                .clamping(egui::SliderClamping::Never) // Only the slider itself stops at its maximum
                .custom_parser(parse_timeout)
                .logarithmic(true)
                .trailing_fill(true)
                .suffix("s"),
        )
        .on_hover_cursor(POINTER_CURSOR);
        self.timeout = self.timeout.clamp(TIMEOUT_MIN, TIMEOUT_MAX);
    }

    /// Output format and encoding, all in one row
    fn format_controls(&mut self, ui: &mut egui::Ui) {
        for output_format in OutputFormat::ALL {
            let selected = self.output_format == output_format;
            if format_button(ui, selected, output_format.label()) {
                self.output_format = output_format;
            }
        }
        ui.scope(|ui| self.encoding_dropdown(ui));
    }

    /// Encoding to save the document with, same as the -E flag of the CLI
    fn encoding_dropdown(&mut self, ui: &mut egui::Ui) {
        dropdown_visuals(ui.visuals_mut());

        // Dropdowns grow with their padding, and that also keeps the text vertically centered
        let text_height = ui.text_style_height(&egui::TextStyle::Button);
        ui.spacing_mut().button_padding.y = (START_BUTTON_HEIGHT - text_height) / 2.0;
        ui.spacing_mut().interact_size.y = START_BUTTON_HEIGHT;

        egui::ComboBox::from_id_salt("output_encoding")
            .selected_text(self.output_encoding.unwrap_or(ORIGINAL_ENCODING_LABEL))
            .width(2.0 * FORMAT_BUTTON_WIDTH + FORMAT_COLUMN_SPACING)
            .height(ENCODING_LIST_HEIGHT)
            .show_ui(ui, |ui| {
                dropdown_item_visuals(ui.visuals_mut());
                ui.spacing_mut().button_padding = egui::style::Spacing::default().button_padding;
                ui.selectable_value(&mut self.output_encoding, None, ORIGINAL_ENCODING_LABEL);
                for encoding in OUTPUT_ENCODINGS {
                    ui.selectable_value(&mut self.output_encoding, Some(*encoding), *encoding);
                }
            })
            .response
            .on_hover_cursor(POINTER_CURSOR);
    }

    /// Row with the output format, and the button that starts or stops saving
    fn start_row(&mut self, ui: &mut egui::Ui, busy: bool, locked: bool) {
        // Stock rows center everything on a height that grows as they get filled, which
        // puts each of these lower than the previous one and pushes the next row down
        let row_size = egui::vec2(ui.available_width(), START_BUTTON_HEIGHT);
        let row_layout = egui::Layout::left_to_right(egui::Align::Min);
        ui.allocate_ui_with_layout(row_size, row_layout, |ui| {
            ui.spacing_mut().item_spacing.x = FORMAT_COLUMN_SPACING;

            let prev_format = self.output_format;
            let prev_encoding = self.output_encoding;
            ui.add_enabled_ui(!locked, |ui| self.format_controls(ui));
            if self.output_format != prev_format || self.output_encoding != prev_encoding {
                self.clear_results();
                ui.ctx().request_repaint();
            }

            let size = [ui.available_width(), START_BUTTON_HEIGHT];
            let stopping = busy && self.cancel.load(Ordering::Relaxed);
            let label = match (busy, stopping) {
                (false, _) => "Save",
                (true, true) => "Stopping...",
                (true, false) => "Stop",
            };
            let enabled = match busy {
                true => !stopping,
                false => self.can_start(),
            };
            let clicked = ui
                .add_enabled_ui(enabled, |ui| {
                    ui.add_sized(size, egui::Button::new(label)).clicked()
                })
                .inner;
            if clicked {
                if busy {
                    self.stop();
                } else {
                    let ctx = ui.ctx().clone();
                    self.start(&ctx);
                }
            }
        });
    }
}

impl eframe::App for MonolithApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        clean_up();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Color32::TRANSPARENT.to_normalized_gamma_f32() // Shows through the window corners
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_job();
        self.poll_dialog();
        let busy = self.job.is_some();
        let dialog_open = self.dialog.is_some();
        // Nothing gets changed while a file dialog is open, what's picked in it goes in afterwards
        let is_locked = busy || dialog_open;
        if busy {
            // Worker threads only wake the UI up once they're done
            ui.ctx().request_repaint_after(PROGRESS_REFRESH_INTERVAL);
        }

        let drop_target = (!is_locked
            && ui.ctx().input(|input| !input.raw.hovered_files.is_empty()))
        .then(|| {
            let pointer = ui
                .ctx()
                .input(|input| input.pointer.hover_pos().or(input.pointer.latest_pos()));
            match pointer.is_some_and(|pos| self.archives_rect.contains(pos)) {
                true => Field::Archives,
                false => Field::Targets,
            }
        });

        let window_frame = egui::Frame::NONE
            .fill(egui::Color32::BLACK)
            .corner_radius(WINDOW_CORNER_RADIUS)
            .inner_margin(WINDOW_MARGIN);

        egui::CentralPanel::default()
            .frame(window_frame)
            .show(ui, |ui| {
                title_bar(ui);

                let widths = path_row_widths(ui);

                // Tags show how saving goes, they can't be dimmed while it's going on
                let targets = self.tag_row(
                    ui,
                    Field::Targets,
                    widths.0,
                    (is_locked, dialog_open, drop_target == Some(Field::Targets)),
                );
                ui.add_space(ROW_SPACING);
                let archives = self.tag_row(
                    ui,
                    Field::Archives,
                    widths.0,
                    (is_locked, dialog_open, drop_target == Some(Field::Archives)),
                );
                let target_submitted = targets.submitted || archives.submitted;

                self.handle_dropped_files(ui.ctx(), is_locked);

                let settings_before =
                    (!is_locked && !self.job_targets.is_empty()).then(|| self.settings_snapshot());

                ui.add_enabled_ui(!is_locked, |ui| {
                    ui.add_space(ROW_SPACING);
                    self.options_row(ui);

                    ui.add_space(ROW_SPACING);
                    let (browse, save_to_submitted, _) = path_row(
                        ui,
                        (SAVE_TO_LABEL, "Filesystem path", SAVE_TO_BUTTON),
                        widths,
                        &mut self.output_path,
                        egui::Id::unique("output_path"),
                    );
                    if browse {
                        self.browse_output_path(ui.ctx());
                    }
                    if let Some(before) = settings_before
                        && self.settings_snapshot() != before
                    {
                        self.clear_results();
                        ui.ctx().request_repaint();
                    }
                    if (target_submitted || save_to_submitted) && self.can_start() {
                        let ctx = ui.ctx().clone();
                        self.start(&ctx);
                    }
                });

                ui.add_space(ROW_SPACING);
                self.start_row(ui, busy, is_locked);
            });
    }
}
