//! Personal data is taken out of every text that goes to the log file, the crash file or the
//! report.
//!
//! Two rules work together, because each of them alone has holes:
//!
//! 1. [`Private`] holds the strings that the app knows: the user, the computer, the home folder,
//!    the names of the documents, files and nodes of this session. They are removed wherever they
//!    are.
//! 2. What looks like a path, a file name, an e-mail or a network address is removed also when
//!    nobody told the app about it. A path can have spaces, so nothing says where it ends. The
//!    rule therefore keeps only words that are known to be harmless ([`COMMON`]) around a path:
//!    a reason can lose a word, but a folder name does not stay by accident.
//!
//! A file name keeps its extension, which often is the cause of a problem.

use std::collections::BTreeSet;
use std::path::{Component, Path};
use std::sync::{Arc, OnceLock, RwLock};

use serde_json::Value;
use terrane_core::graph::NodeDoc;
use terrane_core::params::{ParamValue, Params};
use terrane_core::registry::Registry;

use crate::state::document::Document;

/// In place of a path or a file name; the extension follows (`<path>.png`).
pub const PATH: &str = "<path>";
/// In place of another private text.
pub const REMOVED: &str = "<removed>";

/// A shorter string is private only as a whole word: the user name `al` must not damage "total",
/// and the damage would even show the name.
const SHORT: usize = 5;

/// The strings that must not be in a log or a report. Only grows: a name of a document that was
/// closed is still private.
#[derive(Clone, Debug, Default)]
pub struct Private {
    /// Lower case, longest first.
    words: Vec<Vec<char>>,
    known: BTreeSet<String>,
    /// The names of node types and the words in them. A node that the user calls "Erosion" says nothing
    /// about the user, and without the word a node type is hard to read.
    program: BTreeSet<String>,
}

/// The private strings of the process. The panic hook and the threads read them too.
pub type SharedPrivate = Arc<RwLock<Private>>;

/// The list that `main` gives to the app state and to the panic hook.
pub fn process() -> &'static SharedPrivate {
    static LIST: OnceLock<SharedPrivate> = OnceLock::new();
    LIST.get_or_init(|| Arc::new(RwLock::new(Private::of_computer())))
}

/// Add to a shared list.
pub fn with(list: &SharedPrivate, add: impl FnOnce(&mut Private)) {
    // a panic of another thread while it held the lock leaves a list that is still good
    add(&mut list.write().unwrap_or_else(|e| e.into_inner()));
}

/// [`clean`] with a shared list.
pub fn clean_with(list: &SharedPrivate, text: &str) -> String {
    clean(text, &list.read().unwrap_or_else(|e| e.into_inner()))
}

impl Private {
    /// The user, the home folder and the name of this computer.
    pub fn of_computer() -> Self {
        let mut p = Self::default();
        for name in ["USER", "LOGNAME", "HOSTNAME"] {
            p.word(&std::env::var(name).unwrap_or_default());
        }
        if let Some(home) = std::env::var_os("HOME") {
            p.path(Path::new(&home));
        }
        let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
        p.word(host.trim());
        p
    }

    /// One private string.
    pub fn word(&mut self, text: &str) {
        let text = text.trim();
        // these say nothing about a person
        let common = ["untitled", "localhost"];
        if text.chars().count() < 2 || self.known.contains(text) {
            return;
        }
        let low = text.to_lowercase();
        if common.contains(&low.as_str()) || self.program.contains(&low) {
            return;
        }
        if self.known.insert(text.to_string()) {
            let word: Vec<char> = text.chars().map(lower).collect();
            let at = self.words.partition_point(|w| w.len() >= word.len());
            self.words.insert(at, word);
        }
    }

    /// A file or a folder: the whole path, its name and the name without the extension.
    pub fn path(&mut self, path: &Path) {
        self.word(&path.to_string_lossy());
        if let Some(Component::Normal(name)) = path.components().next_back() {
            self.word(&name.to_string_lossy());
        }
        if let Some(stem) = path.file_stem() {
            self.word(&stem.to_string_lossy());
        }
    }

    /// The names in a document: its own, its file, its resources, the names and notes of nodes,
    /// and the texts in settings of nodes and of the document (file names, labels, frames).
    pub fn document(&mut self, doc: &Document, reg: &Registry) {
        if self.program.is_empty() {
            let specs = reg.iter().map(|n| n.spec());
            let names = specs.map(|s| format!("{} {}", s.type_id, s.label));
            let names = names.collect::<Vec<_>>().join(" ").to_lowercase();
            let words = names.split(|c: char| !c.is_alphanumeric());
            // a setting of the document can hold a whole type name, such as "color.color_layers"
            let types = reg.iter().map(|n| n.spec().type_id.to_lowercase());
            self.program = words
                .filter(|w| !w.is_empty())
                .map(str::to_string)
                .chain(types)
                .collect();
        }
        self.word(doc.name());
        if let Some(path) = &doc.path {
            self.path(path);
        }
        for r in doc.project.resources.all_metas() {
            self.path(Path::new(&r.name));
            self.path(Path::new(&r.file));
        }
        for n in doc.project.graph.nodes.values() {
            self.node(n, reg);
        }
        for v in doc.project.settings.values() {
            self.setting(v);
        }
    }

    fn node(&mut self, n: &NodeDoc, reg: &Registry) {
        let spec = reg.spec(&n.type_id);
        if let Some(label) = &n.label
            && spec.is_none_or(|s| s.label != label)
        {
            self.word(label);
        }
        if spec.is_none() {
            // a file can hold any text there
            self.word(&n.type_id);
        }
        if let Some(note) = &n.note {
            self.word(note);
        }
        self.params(&n.params);
    }

    fn params(&mut self, params: &Params) {
        for (_, v) in params.iter() {
            match v {
                ParamValue::Text(s) | ParamValue::FilePath(s) | ParamValue::PaletteRef(Some(s)) => {
                    self.path(Path::new(s));
                }
                ParamValue::List(items) => items.iter().for_each(|p| self.params(p)),
                _ => {}
            }
        }
    }

    /// A setting of the document has no type: a single lower case word is a choice ("hillshade").
    fn setting(&mut self, v: &Value) {
        let choice = |c: char| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit();
        match v {
            Value::String(s) if !s.chars().all(choice) => self.path(Path::new(s)),
            Value::Array(a) => a.iter().for_each(|v| self.setting(v)),
            Value::Object(o) => o.values().for_each(|v| self.setting(v)),
            _ => {}
        }
    }
}

/// One character in lower case. A character whose lower case has several is left as it is.
fn lower(c: char) -> char {
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

/// `text` without private data.
pub fn clean(text: &str, private: &Private) -> String {
    let text = remove_known(text, private);
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out += &clean_line(line);
    }
    out
}

/// Rule 1.
pub(super) fn remove_known(text: &str, private: &Private) -> String {
    if private.words.is_empty() {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let low: Vec<char> = chars.iter().map(|c| lower(*c)).collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    'next: while i < chars.len() {
        for w in &private.words {
            if !low[i..].starts_with(w) {
                continue;
            }
            let end = i + w.len();
            let inside = |a: usize, b: usize| {
                let (Some(a), Some(b)) = (chars.get(a), chars.get(b)) else {
                    return false;
                };
                // "max2024": a digit after a letter starts something new
                a.is_alphanumeric() && b.is_alphanumeric() && a.is_numeric() == b.is_numeric()
            };
            let whole = (i == 0 || !inside(i - 1, i)) && !inside(end - 1, end);
            if whole || w.len() >= SHORT {
                if w.contains(&'/') {
                    // more of the path can follow: rule 2 finds its end
                    out += "/~";
                    out += &extension(&w.iter().collect::<String>());
                } else {
                    out += REMOVED;
                }
                i = end;
                continue 'next;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Rule 2 for one line: first what is between quotes, because there the ends of a path are known.
fn clean_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find(['`', '"', '\u{201c}']) {
        let open = rest[start..].chars().next().unwrap_or('"');
        let close = if open == '\u{201c}' { '\u{201d}' } else { open };
        let from = start + open.len_utf8();
        let Some(len) = rest[from..].find(close) else {
            break;
        };
        let inner = &rest[from..from + len];
        if is_pathish(inner) || inner.split(' ').any(is_pathish) {
            // the text before a path in quotes is not a part of the path
            out += &clean_words(&rest[..start]);
            out.push(open);
            out += PATH;
            out += &extension(inner);
            out.push(close);
        } else {
            out += &clean_words(&rest[..start]);
            out.push(open);
            out += &clean_words(inner);
            out.push(close);
        }
        rest = &rest[from + len + close.len_utf8()..];
    }
    out += &clean_words(rest);
    out
}

/// Rule 2 for text without quotes.
fn clean_words(text: &str) -> String {
    let words: Vec<&str> = text.split(' ').collect();
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        if is_address(w) {
            out.push(REMOVED.into());
            i += 1;
            continue;
        }
        if is_mark(w) || !is_pathish(w) {
            out.push(w.to_string());
            i += 1;
            continue;
        }
        // where it starts: an absolute path at its first character, another one can have words
        // before it that belong to it
        let (before, _) = split_open(w);
        let absolute = starts_absolute(&w[before.len()..]);
        let mut lead = before.to_string();
        if !absolute {
            let common = |w: &String| is_common(w) || w.starts_with(PATH) || w == REMOVED;
            let keep = out.iter().take_while(|w| common(w)).count();
            if keep < out.len() {
                lead = split_open(&out[keep]).0.to_string();
                out.truncate(keep);
            }
        }
        // where it ends: after an extension, at a colon, else at the last word that is not common
        let mut last = i;
        if !ends(w) {
            let more = words[i + 1..].iter();
            for (k, next) in more.enumerate() {
                if !is_common(next) {
                    last = i + 1 + k;
                }
                if ends(next) {
                    break;
                }
            }
        }
        let tail = words[last];
        out.push(format!(
            "{lead}{PATH}{}{}",
            extension(tail),
            split_close(tail).1
        ));
        i = last + 1;
    }
    out.join(" ")
}

/// "<path>.png": this text is clean already. A text can come here two times.
fn is_mark(w: &str) -> bool {
    let Some(rest) = w.trim_start_matches(['(', '\'']).strip_prefix(PATH) else {
        return false;
    };
    let ext = extension(rest);
    split_close(rest).0 == ext
}

/// A path cannot go on after this word.
fn ends(w: &str) -> bool {
    w.ends_with([':', ';']) || !extension(w).is_empty()
}

/// The opening characters before a word, and the word.
fn split_open(w: &str) -> (&str, &str) {
    let at = w.find(|c| !"([{<='\u{2018}".contains(c)).unwrap_or(w.len());
    w.split_at(at)
}

/// The word, and the closing characters after it.
fn split_close(w: &str) -> (&str, &str) {
    let body = w.trim_end_matches(|c| ")]}>'\u{2019},;:.!?".contains(c));
    w.split_at(body.len())
}

fn starts_absolute(w: &str) -> bool {
    let drive = |w: &str| {
        let b = w.as_bytes();
        b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
    };
    w.starts_with('/') || w.starts_with("~/") || w.contains("://") || drive(w)
}

/// A word that is, or is a part of, a path or a file name.
fn is_pathish(w: &str) -> bool {
    let w = split_close(split_open(w).1).0;
    if w.contains('\\') || (starts_absolute(w) && w.len() > 1) || !extension(w).is_empty() {
        return true;
    }
    // "and/or", "CPU/GPU", "m/s" and "3/4" are no paths
    let harmless = |part: &str| part.chars().count() <= 3 || is_common(part);
    w.contains('/') && !w.split('/').all(harmless)
}

/// An e-mail or a network address.
fn is_address(w: &str) -> bool {
    let w = split_close(split_open(w).1).0;
    if w.split_once('@')
        .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
    {
        return true;
    }
    let host = w.split_once(':').map_or(w, |(h, _)| h);
    let parts: Vec<&str> = host.split('.').collect();
    let v4 = parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok());
    let hex = |c: char| c.is_ascii_hexdigit() || c == ':';
    let colons = w.matches(':').count();
    v4 || (w.len() > 2 && w.chars().all(hex) && (w.contains("::") || colons > 3))
}

/// The extension of a file name with its point, empty for another word ("1.1.3", "graph.tidy").
fn extension(w: &str) -> String {
    let w = split_close(w).0;
    let Some((_, ext)) = w.rsplit_once('.') else {
        return String::new();
    };
    let ext = ext.to_ascii_lowercase();
    if FILE_TYPES.contains(&ext.as_str()) {
        format!(".{ext}")
    } else {
        String::new()
    }
}

fn is_common(w: &str) -> bool {
    let w = split_close(split_open(w).1).0;
    let low = w.to_ascii_lowercase();
    w.is_empty() || w == "-" || w == "\u{b7}" || COMMON.contains(&low.as_str())
}

/// File types that a message can name.
const FILE_TYPES: &[&str] = &[
    "7z", "asc", "assets", "avif", "blend", "bmp", "bin", "bz2", "conf", "csv", "dae", "dds",
    "dem", "exr", "fbx", "gif", "glb", "gltf", "gpx", "gz", "hdr", "hgt", "html", "ico", "jp2",
    "jpeg", "jpg", "js", "json", "jsonl", "ktx2", "las", "laz", "lock", "log", "md", "mp4", "mtl",
    "npy", "npz", "obj", "pal", "pdf", "pgm", "ply", "png", "ppm", "psd", "py", "r16", "r32",
    "raw", "rs", "sh", "so", "stl", "svg", "tar", "terrane", "tga", "tif", "tiff", "tmp", "toml",
    "ttf", "txt", "usd", "usda", "usdz", "vrt", "webm", "webp", "xml", "xyz", "xz", "yaml", "yml",
    "zip", "zst",
];

/// Words of messages that stay next to a path. Not a word that people use as a name of a folder
/// or a map ("home", "work", "island").
const COMMON: &[&str] = &[
    "a",
    "again",
    "already",
    "an",
    "and",
    "are",
    "as",
    "at",
    "be",
    "because",
    "been",
    "being",
    "but",
    "by",
    "can",
    "cannot",
    "changed",
    "check",
    "choose",
    "copied",
    "copy",
    "could",
    "create",
    "created",
    "damaged",
    "denied",
    "did",
    "directory",
    "does",
    "empty",
    "error",
    "exist",
    "exists",
    "failed",
    "file",
    "files",
    "folder",
    "for",
    "found",
    "from",
    "has",
    "have",
    "in",
    "into",
    "invalid",
    "is",
    "it",
    "its",
    "load",
    "loaded",
    "message",
    "missing",
    "no",
    "not",
    "of",
    "on",
    "open",
    "opened",
    "or",
    "os",
    "path",
    "permission",
    "read",
    "removed",
    "rename",
    "report",
    "save",
    "saved",
    "script",
    "steps",
    "such",
    "supported",
    "than",
    "that",
    "the",
    "then",
    "there",
    "this",
    "to",
    "too",
    "was",
    "were",
    "with",
    "write",
    "written",
    "wrong",
    "you",
    "autosave",
    "artefacts",
];

#[cfg(test)]
#[path = "private_tests.rs"]
mod tests;
