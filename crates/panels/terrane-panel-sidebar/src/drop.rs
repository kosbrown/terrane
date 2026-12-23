//! File drop on the window (plan 4 "File drop"): a `.terrane` file opens, a `.tpal.json` file
//! adds its palettes to the document's library (one undo step), an image or a mesh goes to the
//! Import heightmap command (`file.import_path`): one file on an empty document makes a starter
//! document, otherwise each file becomes a wired Import node in the open document (no sheet: a
//! drop on a document means "add it here"). Files are read on the IO threads, never on the UI
//! thread. Drop and the import file browser accept the same files (the Import pack's lists).

use std::path::{Path, PathBuf};

use terrane_app_core::action::Action;
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::import::{IMAGE_EXTENSIONS, ImportInto, MESH_EXTENSIONS};
use terrane_app_core::state::AppState;
use terrane_color::palette::{Palette, from_tpal_json};
use terrane_core::eval::threads::IoTicket;
use terrane_core::params::ParamKind;
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::tokens::Status;

/// What a dropped file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropKind {
    /// A Terrane document.
    Project,
    /// A palette file.
    Palette,
    /// A height or colour image.
    Image,
    /// A mesh.
    Mesh,
    /// Anything else.
    Other,
}

/// The largest palette file read (bytes).
pub const MAX_PALETTE_BYTES: u64 = 32 << 20;

/// Classify a path by its name.
pub fn classify(path: &Path) -> DropKind {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.ends_with(".tpal.json") {
        return DropKind::Palette;
    }
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if ext == "terrane" {
        DropKind::Project
    } else if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        DropKind::Image
    } else if MESH_EXTENSIONS.contains(&ext.as_str()) {
        DropKind::Mesh
    } else {
        DropKind::Other
    }
}

/// The node an image or mesh becomes: `import.import`, else the first node tagged `import`.
pub fn import_spec(app: &AppState) -> Option<&'static NodeSpec> {
    let reg = app.registry();
    reg.spec("import.import")
        .or_else(|| reg.by_tag("import").next().map(|n| n.spec()))
}

/// The first file-path parameter of a spec.
pub fn file_param(spec: &NodeSpec) -> Option<&'static str> {
    spec.params
        .iter()
        .find(|p| matches!(p.kind, ParamKind::FilePath { .. }))
        .map(|p| p.id)
}

/// What the overlay says while files hover over the window.
pub fn hover_text(paths: &[PathBuf]) -> String {
    let kinds: Vec<DropKind> = paths.iter().map(|p| classify(p)).collect();
    if kinds.is_empty() {
        return "Drop to open".into();
    }
    if kinds.iter().all(|k| *k == DropKind::Project) {
        "Drop to open the document".into()
    } else if kinds.iter().all(|k| *k == DropKind::Palette) {
        "Drop to add the palettes".into()
    } else if kinds
        .iter()
        .all(|k| matches!(k, DropKind::Image | DropKind::Mesh))
    {
        "Drop to import".into()
    } else {
        "Drop to open or import".into()
    }
}

type PaletteTicket = IoTicket<Result<Vec<Palette>, String>>;

/// Handles dropped files and finishes their background reads.
#[derive(Default)]
pub struct DropHandler {
    palettes: Vec<(String, PaletteTicket)>,
    /// What the last drop did, for scripts and tests.
    pub last: Vec<(String, &'static str)>,
}

fn read_palettes(path: &Path) -> Result<Vec<Palette>, String> {
    let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if len > MAX_PALETTE_BYTES {
        return Err(format!(
            "the file is larger than {} MB",
            MAX_PALETTE_BYTES >> 20
        ));
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    from_tpal_json(&text).map_err(|e| e.to_string())
}

impl DropHandler {
    /// Palette files still being read.
    pub fn busy(&self) -> bool {
        !self.palettes.is_empty()
    }

    /// Act on dropped files.
    pub fn handle(&mut self, app: &mut AppState, paths: &[PathBuf]) {
        self.last.clear();
        let mut opened = false;
        let imports = paths
            .iter()
            .filter(|p| matches!(classify(p), DropKind::Image | DropKind::Mesh))
            .count();
        // one file on an empty document makes a starter document; else each file is added
        let into = if imports == 1 && crate::import_flow::is_empty(app) {
            ImportInto::New
        } else {
            ImportInto::Add
        };
        for p in paths {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string());
            let what = match classify(p) {
                DropKind::Project if !opened => {
                    opened = true;
                    app.queue(Action::Open(p.clone()));
                    "open"
                }
                DropKind::Project => {
                    app.toast(
                        Status::Info,
                        format!("{name}: one document per window; use File > New Window."),
                    );
                    "ignored"
                }
                DropKind::Palette => match app.io() {
                    Some(io) => {
                        let path = p.clone();
                        let t = io.submit(move || read_palettes(&path));
                        self.palettes.push((name.clone(), t));
                        "palette"
                    }
                    None => "failed",
                },
                DropKind::Image | DropKind::Mesh => match import_spec(app) {
                    Some(_) => {
                        app.queue(Action::ImportPath {
                            path: p.clone(),
                            into,
                        });
                        "import"
                    }
                    None => {
                        app.toast(
                            Status::Info,
                            format!(
                                "Import {name}: Not available yet. The Import node arrives with the import pack."
                            ),
                        );
                        "unavailable"
                    }
                },
                DropKind::Other => {
                    app.toast(
                        Status::Warning,
                        format!(
                            "{name} is not a Terrane document, an image, a mesh or a palette file."
                        ),
                    );
                    "refused"
                }
            };
            self.last.push((name, what));
        }
    }

    /// Finish palette reads: one undo step per file.
    pub fn poll(&mut self, app: &mut AppState) {
        let jobs = std::mem::take(&mut self.palettes);
        for (name, t) in jobs {
            match t.try_take() {
                None => self.palettes.push((name, t)),
                Some(Ok(Ok(pals))) if pals.is_empty() => {
                    app.toast(Status::Warning, format!("{name} has no palettes."));
                }
                Some(Ok(Ok(pals))) => {
                    let n = pals.len();
                    let mut tx = Transaction::new(format!("Add palettes from {name}"));
                    for p in pals {
                        tx.push(Edit::PutPalette(p));
                    }
                    app.queue(Action::Apply(tx));
                    app.toast(
                        Status::Ok,
                        format!(
                            "{n} palette{} added from {name}.",
                            if n == 1 { "" } else { "s" }
                        ),
                    );
                }
                Some(Ok(Err(e))) => app.toast(Status::Error, format!("Cannot read {name}: {e}")),
                Some(Err(e)) => app.toast(Status::Error, format!("Cannot read {name}: {e}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use terrane_app_core::dispatch::run_queue;
    use terrane_core::registry::Registry;

    fn app() -> AppState {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        AppState::new(Arc::new(r))
    }

    #[test]
    fn files_are_classified_by_name() {
        assert_eq!(classify(Path::new("/a/b.terrane")), DropKind::Project);
        assert_eq!(classify(Path::new("/a/B.TPAL.JSON")), DropKind::Palette);
        assert_eq!(classify(Path::new("x.json")), DropKind::Other);
        assert_eq!(classify(Path::new("h.PNG")), DropKind::Image);
        assert_eq!(classify(Path::new("h.r16")), DropKind::Image);
        assert_eq!(classify(Path::new("m.obj")), DropKind::Mesh);
        // the files the Import node reads besides the old list
        assert_eq!(classify(Path::new("d.svg")), DropKind::Image);
        assert_eq!(classify(Path::new("m.gltf")), DropKind::Mesh);
        assert_eq!(classify(Path::new("m.GLB")), DropKind::Mesh);
        assert_eq!(
            classify(Path::new("m.ply")),
            DropKind::Other,
            "not read by Import"
        );
        assert_eq!(classify(Path::new("noext")), DropKind::Other);
        assert_eq!(hover_text(&[]), "Drop to open");
        assert_eq!(
            hover_text(&[PathBuf::from("a.terrane")]),
            "Drop to open the document"
        );
        assert_eq!(
            hover_text(&[PathBuf::from("a.tpal.json")]),
            "Drop to add the palettes"
        );
        assert_eq!(
            hover_text(&[PathBuf::from("a.png"), PathBuf::from("m.stl")]),
            "Drop to import"
        );
        assert_eq!(
            hover_text(&[PathBuf::from("a.png"), PathBuf::from("b.terrane")]),
            "Drop to open or import"
        );
    }

    #[test]
    fn a_project_opens_and_others_answer() {
        let mut a = app();
        let mut h = DropHandler::default();
        h.handle(
            &mut a,
            &[
                PathBuf::from("/nope/one.terrane"),
                PathBuf::from("/nope/two.terrane"),
                PathBuf::from("/nope/h.png"),
                PathBuf::from("/nope/x.doc"),
            ],
        );
        assert_eq!(
            h.last.iter().map(|(_, w)| *w).collect::<Vec<_>>(),
            ["open", "ignored", "unavailable", "refused"]
        );
        assert_eq!(a.queued(), 1);
        assert_eq!(a.pending_toasts().len(), 3);
        assert!(import_spec(&a).is_none());
        let reg = a.registry().clone();
        assert_eq!(file_param(reg.spec("trial.noise").unwrap()), None);
        assert!(
            reg.iter().any(|n| file_param(n.spec()).is_some()),
            "a fixture node has a file path"
        );
    }

    #[test]
    fn one_image_on_an_empty_document_makes_a_new_document_else_it_is_added() {
        let mut r = Registry::new();
        terrane_pack_import::register(&mut r);
        let mut a = AppState::new(Arc::new(r));
        let mut h = DropHandler::default();
        let into_of = |a: &mut AppState| {
            a.take_queue()
                .into_iter()
                .filter_map(|q| match q {
                    Action::ImportPath { into, .. } => Some(into),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        h.handle(&mut a, &[PathBuf::from("/maps/h.png")]);
        assert_eq!(into_of(&mut a), [ImportInto::New]);
        h.handle(
            &mut a,
            &[PathBuf::from("/maps/a.png"), PathBuf::from("/maps/m.glb")],
        );
        assert_eq!(into_of(&mut a), [ImportInto::Add, ImportInto::Add]);
        a.doc
            .project
            .graph
            .add_node(terrane_core::graph::NodeDoc::new("x"));
        h.handle(&mut a, &[PathBuf::from("/maps/h.svg")]);
        assert_eq!(into_of(&mut a), [ImportInto::Add]);
        assert_eq!(h.last, [("h.svg".to_string(), "import")]);
    }

    #[test]
    fn a_palette_file_is_added_as_one_step() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("mine.tpal.json");
        let pals = terrane_color::library::curated().unwrap();
        let text = terrane_color::palette::to_tpal_json(&pals[..2]).unwrap();
        std::fs::write(&p, text).unwrap();
        let bad = d.path().join("bad.tpal.json");
        std::fs::write(&bad, "{").unwrap();
        let mut a = app();
        let mut h = DropHandler::default();
        h.handle(&mut a, &[p, bad]);
        assert!(h.busy());
        let t0 = std::time::Instant::now();
        while h.busy() {
            h.poll(&mut a);
            assert!(t0.elapsed().as_secs() < 20);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        run_queue(&mut a);
        assert_eq!(a.history.len(), 1);
        assert_eq!(
            a.history.undo_label(),
            Some("Add palettes from mine.tpal.json")
        );
        assert!(a.pending_toasts().iter().any(|(s, _)| *s == Status::Error));
        assert!(a.pending_toasts().iter().any(|(s, _)| *s == Status::Ok));
    }
}
