//! Templates (Templates tab and the Welcome sheet): the approved template names of
//! `docs/names.md`, matched with the documents in `assets/templates/` (package D3), and the
//! loader that opens a template as a new untitled document.
//!
//! File convention (for D3): `assets/templates/<slug>.terrane` with an optional
//! `<slug>.png` thumbnail next to it, where the slug is the name in lower case with every run of
//! other characters turned into one `-` ("Planet / Material Tile" is `planet-material-tile`).
//! Documents in the folder that match no approved name are listed after the approved ones under
//! their project name. Blank needs no file: it is a new empty document.
//!
//! A template may name files next to it (the sample image of Imported Heightmap): a relative
//! file path that exists relative to the template's folder is made absolute when the template
//! becomes a document ([`resolve_files`]), because the engine reads relative paths from the
//! working folder.
//!
//! The folder is found from `TERRANE_ASSETS` (`$TERRANE_ASSETS/templates`), else by walking up
//! from the executable and from the working folder to the first `assets/templates`. Listing the
//! folder reads directory entries only (no file contents) and happens once per scan.

use std::path::{Path, PathBuf};

use terrane_core::eval::threads::IoTicket;
use terrane_core::params::ParamValue;
use terrane_core::project::format::{Loaded, Project, ProjectError};

/// The approved templates, in the order of `docs/names.md`.
pub const TEMPLATE_NAMES: [&str; 19] = [
    "Blank",
    "Mountain Range",
    "Canyon",
    "Dune Field",
    "River Valley",
    "Island and Coast",
    "Glacial Valley",
    "Imported Heightmap",
    "Rock Outcrop",
    "Cliff Face",
    "Layered Construction",
    "Layered Erosion",
    "Planet / Material Tile",
    "Topographic Map",
    "3D Picture",
    "Weather Map",
    "Life and Civilization",
    // PROPOSED word: docs/dev/v127/words.md
    "First Village",
    "Volcano Island",
];

/// The name of the template that needs no file.
pub const BLANK: &str = "Blank";

/// File name stem of a template name.
pub fn slug(name: &str) -> String {
    let mut s = String::new();
    let mut dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !s.is_empty() {
            s.push('-');
            dash = true;
        }
    }
    while s.ends_with('-') {
        s.pop();
    }
    s
}

/// One template of the grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateEntry {
    pub name: String,
    /// The document (`None` for Blank and for approved templates whose file is not installed).
    pub path: Option<PathBuf>,
    /// The thumbnail image next to the document.
    pub thumbnail: Option<PathBuf>,
}

impl TemplateEntry {
    /// Blank, or a template whose document exists.
    pub fn available(&self) -> bool {
        self.name == BLANK || self.path.is_some()
    }
}

/// The templates folder: `$TERRANE_ASSETS/templates`, else the first `assets/templates` above
/// the executable or the working folder.
pub fn find_dir() -> Option<PathBuf> {
    if let Some(a) = std::env::var_os("TERRANE_ASSETS") {
        let d = PathBuf::from(a).join("templates");
        return d.is_dir().then_some(d);
    }
    let mut starts = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        starts.push(exe);
    }
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    starts.iter().find_map(|s| find_up(s))
}

/// The first `assets/templates` folder at or above `start`.
pub fn find_up(start: &Path) -> Option<PathBuf> {
    start.ancestors().find_map(|a| {
        let d = a.join("assets").join("templates");
        d.is_dir().then_some(d)
    })
}

/// The grid for `dir` (or the approved names alone when `dir` is `None` or unreadable).
pub fn scan(dir: Option<&Path>) -> Vec<TemplateEntry> {
    let mut files: Vec<PathBuf> = dir
        .and_then(|d| std::fs::read_dir(d).ok())
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "terrane") && p.is_file())
                .take(500)
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    let thumb = |p: &Path| {
        let t = p.with_extension("png");
        t.is_file().then_some(t)
    };
    let mut out: Vec<TemplateEntry> = TEMPLATE_NAMES
        .iter()
        .map(|n| {
            let s = slug(n);
            let path = files
                .iter()
                .find(|p| p.file_stem().is_some_and(|f| f.to_string_lossy() == s))
                .cloned();
            TemplateEntry {
                name: (*n).to_string(),
                thumbnail: path.as_deref().and_then(thumb),
                path: if *n == BLANK { None } else { path },
            }
        })
        .collect();
    let known: Vec<String> = TEMPLATE_NAMES.iter().map(|n| slug(n)).collect();
    for p in files {
        let stem = p
            .file_stem()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        if known.contains(&stem) {
            continue;
        }
        out.push(TemplateEntry {
            name: crate::library::sentence_case(&stem),
            thumbnail: thumb(&p),
            path: Some(p),
        });
    }
    out
}

/// "8 of 19 available".
pub fn summary(entries: &[TemplateEntry]) -> String {
    let n = entries.iter().filter(|e| e.available()).count();
    format!("{n} of {} available", entries.len())
}

/// The scanned catalogue, shared by the Templates tab and the Welcome sheet (in `Extensions`).
#[derive(Debug, Default)]
pub struct Catalog {
    pub dir: Option<PathBuf>,
    pub entries: Vec<TemplateEntry>,
    scanned: bool,
}

impl Catalog {
    /// A catalogue of `dir`, scanned now.
    pub fn of(dir: Option<PathBuf>) -> Self {
        let entries = scan(dir.as_deref());
        Self {
            dir,
            entries,
            scanned: true,
        }
    }

    /// Scan once (the folder from [`find_dir`]).
    pub fn ensure(&mut self) -> &[TemplateEntry] {
        if !self.scanned {
            *self = Self::of(find_dir());
        }
        &self.entries
    }

    /// Scan again.
    pub fn rescan(&mut self) {
        self.scanned = false;
        self.ensure();
    }
}

/// A template being read on the IO threads.
pub struct TemplateLoad {
    pub name: String,
    /// The folder of the template document (relative file paths are resolved there).
    pub dir: Option<PathBuf>,
    /// The document generation (`AppState::document_generation`) when the read started: the
    /// template replaces only that document, not one opened while it was read.
    pub document: u64,
    pub ticket: IoTicket<Result<Loaded, ProjectError>>,
}

/// Start reading a template document on the app's IO threads.
pub fn start_load(
    state: &mut terrane_app_core::state::AppState,
    entry: &TemplateEntry,
) -> Result<Option<TemplateLoad>, String> {
    let Some(path) = entry.path.clone() else {
        return Ok(None);
    };
    let document = state.document_generation();
    let io = state
        .io()
        .ok_or_else(|| "File threads are not running.".to_string())?;
    Ok(Some(TemplateLoad {
        name: entry.name.clone(),
        dir: path.parent().map(Path::to_path_buf),
        document,
        ticket: Project::load_on(io, path),
    }))
}

/// The document a loaded template becomes: untitled (no path), named after the template, so
/// Save asks where to write and never overwrites the template. Files next to the template in
/// `dir` are referred to by absolute paths ([`resolve_files`]).
pub fn into_document(
    name: &str,
    dir: Option<&Path>,
    mut loaded: Loaded,
) -> terrane_app_core::state::document::Document {
    loaded.project.name = name.replace('/', "-").replace("  ", " ");
    if let Some(dir) = dir {
        resolve_files(&mut loaded.project, dir);
    }
    terrane_app_core::state::document::Document::from_project(loaded.project, None)
}

/// Makes every relative file path parameter that names an existing file in `dir` absolute.
/// Other paths stay as written.
pub fn resolve_files(project: &mut Project, dir: &Path) {
    for node in project.graph.nodes.values_mut() {
        let found: Vec<(String, String)> = node
            .params
            .iter()
            .filter_map(|(id, v)| match v {
                ParamValue::FilePath(p) if !p.is_empty() && Path::new(p).is_relative() => {
                    let full = dir.join(p);
                    full.is_file()
                        .then(|| (id.to_string(), full.to_string_lossy().into_owned()))
                }
                _ => None,
            })
            .collect();
        for (id, full) in found {
            node.params.set(id, ParamValue::FilePath(full));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_follow_the_convention() {
        assert_eq!(slug("Mountain Range"), "mountain-range");
        assert_eq!(slug("Planet / Material Tile"), "planet-material-tile");
        assert_eq!(slug("Island and Coast"), "island-and-coast");
        assert_eq!(slug("  --x--  "), "x");
        assert_eq!(slug(""), "");
        let all: Vec<String> = TEMPLATE_NAMES.iter().map(|n| slug(n)).collect();
        let mut d = all.clone();
        d.dedup();
        assert_eq!(all.len(), d.len());
    }

    #[test]
    fn relative_files_next_to_a_template_become_absolute() {
        use terrane_core::graph::NodeDoc;
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("t.files")).unwrap();
        std::fs::write(d.path().join("t.files/h.png"), b"png").unwrap();
        let mut p = Project::new("t");
        let mut add = |path: &str| {
            let mut n = NodeDoc::new("import.import");
            n.params.set("file", ParamValue::FilePath(path.into()));
            p.graph.add_node(n)
        };
        let next_to = add("t.files/h.png");
        let missing = add("t.files/none.png");
        let empty = add("");
        resolve_files(&mut p, d.path());
        let file = |id| p.graph.nodes[&id].params.get("file").cloned();
        let want = d
            .path()
            .join("t.files/h.png")
            .to_string_lossy()
            .into_owned();
        assert_eq!(file(next_to), Some(ParamValue::FilePath(want)));
        assert_eq!(
            file(missing),
            Some(ParamValue::FilePath("t.files/none.png".into()))
        );
        assert_eq!(file(empty), Some(ParamValue::FilePath(String::new())));
    }

    #[test]
    fn without_a_folder_only_blank_is_available() {
        let e = scan(None);
        assert_eq!(e.len(), 19);
        assert_eq!(e[0].name, "Blank");
        assert!(e[0].available());
        assert!(e[1..].iter().all(|t| !t.available()));
        assert_eq!(summary(&e), "1 of 19 available");
        let c = Catalog::of(None);
        assert_eq!(c.entries, e);
    }

    #[test]
    fn documents_in_the_folder_are_matched_by_slug() {
        let d = tempfile::tempdir().unwrap();
        let p = Project::new("x");
        p.save(&d.path().join("canyon.terrane")).unwrap();
        std::fs::write(d.path().join("canyon.png"), b"png").unwrap();
        p.save(&d.path().join("my_extra.terrane")).unwrap();
        std::fs::write(d.path().join("notes.txt"), b"x").unwrap();
        let e = scan(Some(d.path()));
        assert_eq!(e.len(), 20);
        let canyon = e.iter().find(|t| t.name == "Canyon").unwrap();
        assert!(canyon.available());
        assert_eq!(canyon.thumbnail, Some(d.path().join("canyon.png")));
        let extra = e.last().unwrap();
        assert_eq!(extra.name, "My extra");
        assert!(extra.thumbnail.is_none());
        assert_eq!(summary(&e), "3 of 20 available");
        assert_eq!(find_up(d.path()), None.or(find_up(d.path())));
    }

    #[test]
    fn the_folder_is_found_upwards() {
        let d = tempfile::tempdir().unwrap();
        let t = d.path().join("assets").join("templates");
        std::fs::create_dir_all(&t).unwrap();
        let deep = d.path().join("a").join("b");
        std::fs::create_dir_all(&deep).unwrap();
        assert_eq!(find_up(&deep), Some(t));
    }

    #[test]
    fn a_loaded_template_becomes_an_untitled_document() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("planet-material-tile.terrane");
        Project::new("file name").save(&path).unwrap();
        let loaded = Project::load(&path).unwrap();
        let doc = into_document("Planet / Material Tile", Some(d.path()), loaded);
        assert!(doc.path.is_none());
        assert_eq!(doc.project.name, "Planet - Material Tile");
        let mut state = terrane_app_core::state::AppState::default();
        let entry = TemplateEntry {
            name: "Canyon".into(),
            path: Some(path),
            thumbnail: None,
        };
        let job = start_load(&mut state, &entry).unwrap().expect("started");
        let r = job.ticket.wait();
        assert!(matches!(r, Ok(Ok(_))));
        let blank = TemplateEntry {
            name: BLANK.into(),
            path: None,
            thumbnail: None,
        };
        assert!(start_load(&mut state, &blank).unwrap().is_none());
    }
}
