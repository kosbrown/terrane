//! What the command line chooses at start (plan 4 "Automation", "Theme"). Owner: M1 gaps r1 b2.
//!
//! - `--template NAME`: open the template NAME (an approved name of `docs/names.md` or a document
//!   in `assets/templates/`, matched without case or by its file slug) as a new untitled document,
//!   through the same opener as the Templates tab and the Welcome sheet. `Blank` needs no file.
//!   The About window of the start is not shown then, nor with FILE. A name that does not exist
//!   or whose document is not installed is an error (exit 2). Together with FILE it is an error
//!   too.
//! - `--fixtures`: use the fixture documents (`tests/fixtures/*.terrane`, built from the trial
//!   pack): the folder is `TERRANE_FIXTURES`, else the first `tests/fixtures` above the working
//!   folder or the executable (an error when none is found). A relative FILE that does not exist
//!   is looked up in that folder, and the fixture documents are put first in the recent files
//!   (Welcome sheet; they are saved with the prefs like any recent file). Without the trial nodes
//!   in the build (feature `trial-nodes`) a warning says the documents will show missing nodes.
//! - `--preview-res PX`: the preview resolution cap of this run (in `record::app_state`).
//! - The start-up splash ([`terrane_panel_sidebar::splash::Splash`]): shown at least
//!   [`terrane_panel_sidebar::splash::DEFAULT_MIN_S`] in the window; never drawn under automation
//!   (script, screenshot, UI dump, recording, frame-time measurement) or with `--offscreen`.

use std::path::{Path, PathBuf};

use terrane_app_core::automation::script::find_fixtures;
use terrane_app_core::core::AppCore;
use terrane_core::registry::Registry;
use terrane_panel_sidebar::splash::{DEFAULT_MIN_S, Splash};
use terrane_panel_sidebar::templates::{TemplateEntry, find_dir, scan, slug};
use terrane_panel_sidebar::templates_ui::Opener;

use crate::cli::Args;

/// The start-up choices of one run, checked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Startup {
    /// The document to open (FILE, resolved in the fixtures folder with `--fixtures`).
    pub file: Option<PathBuf>,
    /// The template to open.
    pub template: Option<TemplateEntry>,
    /// The fixture documents (`--fixtures`), sorted.
    pub fixtures: Vec<PathBuf>,
    /// Minimum display time of the splash (0: not drawn).
    pub splash_min_s: f64,
    /// The start after a graphics reset: no splash, no About window.
    pub after_reset: bool,
    /// Warnings for the log.
    pub warnings: Vec<String>,
}

/// The fixtures folder: `TERRANE_FIXTURES`, else `tests/fixtures` above the working folder or
/// the executable.
pub fn fixtures_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("TERRANE_FIXTURES") {
        let d = PathBuf::from(d);
        return d.is_dir().then_some(d);
    }
    let cwd = std::env::current_dir().ok();
    let exe = std::env::current_exe().ok();
    cwd.iter().chain(exe.iter()).find_map(|s| find_fixtures(s))
}

/// The `.terrane` documents of `dir`, sorted (at most 200).
pub fn fixture_documents(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "terrane") && p.is_file())
                .take(200)
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// FILE as given, or in the fixtures folder when it is relative, does not exist and is there.
pub fn resolve_file(file: &Path, fixtures: Option<&Path>) -> PathBuf {
    if let Some(d) = fixtures
        && file.is_relative()
        && !file.exists()
    {
        let f = d.join(file);
        if f.exists() {
            return f;
        }
    }
    file.to_path_buf()
}

/// The template `name` among `entries` (case-insensitive name, or the file slug).
pub fn find_template(name: &str, entries: &[TemplateEntry]) -> Result<TemplateEntry, String> {
    let want = name.trim();
    let s = slug(want);
    let found = entries
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(want))
        .or_else(|| {
            entries.iter().find(|e| {
                !s.is_empty()
                    && (slug(&e.name) == s
                        || e.path
                            .as_deref()
                            .and_then(Path::file_stem)
                            .is_some_and(|f| f.to_string_lossy() == s))
            })
        });
    match found {
        Some(e) if e.available() => Ok(e.clone()),
        Some(e) => Err(format!(
            "--template {name:?}: \"{}\" is not installed (no assets/templates/{}.terrane)",
            e.name,
            slug(&e.name)
        )),
        None => {
            let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
            Err(format!(
                "--template {name:?}: no such template; templates: {}",
                names.join(", ")
            ))
        }
    }
}

/// Whether a program drives this run: a script, a screenshot, a UI dump, a recording, a frame-time
/// measurement or `--offscreen`.
pub fn is_automation(args: &Args) -> bool {
    args.script.is_some()
        || args.screenshot.is_some()
        || args.dump_ui.is_some()
        || args.record_frames.is_some()
        || args.measure_frame_time
        || args.offscreen
}

/// The splash's minimum time for `args`: 0 under automation, with `--offscreen` and after a
/// graphics reset.
pub fn splash_min_s(args: &Args) -> f64 {
    if is_automation(args) || args.after.resets > 0 {
        0.0
    } else {
        DEFAULT_MIN_S
    }
}

/// Check the start-up flags with the given template and fixture folders.
pub fn plan_with(
    args: &Args,
    templates: Option<&Path>,
    fixtures: Option<PathBuf>,
) -> Result<Startup, String> {
    let mut st = Startup {
        splash_min_s: splash_min_s(args),
        after_reset: args.after.resets > 0,
        ..Startup::default()
    };
    let fixtures = if args.fixtures {
        let d = fixtures.ok_or_else(|| {
            "--fixtures: no tests/fixtures folder found (set TERRANE_FIXTURES)".to_string()
        })?;
        st.fixtures = fixture_documents(&d);
        if st.fixtures.is_empty() {
            st.warnings.push(format!(
                "--fixtures: no .terrane documents in {}",
                d.display()
            ));
        }
        Some(d)
    } else {
        None
    };
    st.file = args
        .file
        .as_deref()
        .map(|f| resolve_file(f, fixtures.as_deref()));
    if let Some(name) = &args.template {
        if st.file.is_some() {
            return Err("give FILE or --template, not both".into());
        }
        st.template = Some(find_template(name, &scan(templates))?);
    }
    Ok(st)
}

/// Check the start-up flags (template folder from `find_dir`, fixtures from [`fixtures_dir`]).
pub fn plan(args: &Args) -> Result<Startup, String> {
    let templates = if args.template.is_some() {
        find_dir()
    } else {
        None
    };
    let fixtures = if args.fixtures { fixtures_dir() } else { None };
    plan_with(args, templates.as_deref(), fixtures)
}

/// The warning when the fixture documents need nodes this build lacks.
pub fn trial_warning(st: &Startup, registry: &Registry) -> Option<String> {
    let has_trial = registry
        .iter()
        .any(|n| n.spec().type_id.starts_with("trial."));
    (!st.fixtures.is_empty() && !has_trial).then(|| {
        "--fixtures: this build has no trial nodes (feature trial-nodes); fixture documents \
         will show missing nodes"
            .to_string()
    })
}

/// Apply the start-up choices to a core whose state is in place: recent files, the document or
/// template to open, the splash.
pub fn apply(mut core: AppCore, st: &Startup) -> AppCore {
    for p in st.fixtures.iter().rev() {
        core.app_mut().prefs.push_recent(p);
    }
    if let Some(f) = &st.file {
        core.app_mut()
            .queue(terrane_app_core::action::Action::Open(f.clone()));
    }
    let mut splash = Splash::new(st.splash_min_s);
    if st.file.is_some() || st.after_reset {
        splash = splash.without_about();
    }
    if let Some(t) = &st.template {
        let mut opener = core.extensions().remove::<Opener>().unwrap_or_default();
        opener.request(core.app_mut(), t);
        core.extensions().insert(opener);
        splash = splash.without_about();
    }
    core.extensions().insert(splash);
    core
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use terrane_core::project::format::Project;
    use terrane_panel_sidebar::templates::BLANK;

    fn args(a: &[&str]) -> Args {
        Args::parse_from(std::iter::once("terrane-app").chain(a.iter().copied()))
    }

    #[test]
    fn templates_are_found_by_name_or_slug() {
        let d = tempfile::tempdir().unwrap();
        Project::new("x")
            .save(&d.path().join("canyon.terrane"))
            .unwrap();
        Project::new("y")
            .save(&d.path().join("my_extra.terrane"))
            .unwrap();
        let e = scan(Some(d.path()));
        assert_eq!(find_template("Blank", &e).unwrap().name, BLANK);
        assert_eq!(find_template("canyon", &e).unwrap().name, "Canyon");
        assert_eq!(find_template(" CANYON ", &e).unwrap().name, "Canyon");
        assert_eq!(find_template("my_extra", &e).unwrap().name, "My extra");
        let err = find_template("Mountain Range", &e).unwrap_err();
        assert!(
            err.contains("not installed") && err.contains("mountain-range"),
            "{err}"
        );
        let err = find_template("Volcano", &e).unwrap_err();
        assert!(
            err.contains("no such template") && err.contains("Canyon"),
            "{err}"
        );
        assert!(find_template("", &e).is_err());
    }

    #[test]
    fn fixtures_resolve_files_and_list_documents() {
        let d = tempfile::tempdir().unwrap();
        Project::new("b").save(&d.path().join("b.terrane")).unwrap();
        Project::new("a").save(&d.path().join("a.terrane")).unwrap();
        std::fs::write(d.path().join("notes.md"), "x").unwrap();
        let docs = fixture_documents(d.path());
        assert_eq!(
            docs,
            [d.path().join("a.terrane"), d.path().join("b.terrane")]
        );
        assert_eq!(
            resolve_file(Path::new("a.terrane"), Some(d.path())),
            d.path().join("a.terrane")
        );
        assert_eq!(
            resolve_file(Path::new("zz.terrane"), Some(d.path())),
            PathBuf::from("zz.terrane")
        );
        assert_eq!(
            resolve_file(Path::new("a.terrane"), None),
            PathBuf::from("a.terrane")
        );
        let st = plan_with(
            &args(&["--fixtures", "b.terrane"]),
            None,
            Some(d.path().to_path_buf()),
        )
        .unwrap();
        assert_eq!(st.file, Some(d.path().join("b.terrane")));
        assert_eq!(st.fixtures.len(), 2);
        assert!(plan_with(&args(&["--fixtures"]), None, None).is_err());
        let empty = tempfile::tempdir().unwrap();
        let st = plan_with(&args(&["--fixtures"]), None, Some(empty.path().into())).unwrap();
        assert_eq!(st.warnings.len(), 1);
        // the trial warning only matters with fixture documents and no trial nodes
        let st = plan_with(&args(&["--fixtures"]), None, Some(d.path().into())).unwrap();
        assert!(trial_warning(&st, &Registry::new()).is_some());
        assert!(trial_warning(&Startup::default(), &Registry::new()).is_none());
        // the real fixtures folder of the repository is found from the working folder
        let real = fixtures_dir().expect("tests/fixtures above the crate");
        assert!(
            fixture_documents(&real)
                .iter()
                .any(|p| p.ends_with("trial-landscape.terrane"))
        );
    }

    #[test]
    fn template_and_file_conflict_and_the_splash_time_follows_automation() {
        assert!(
            plan_with(&args(&["x.terrane", "--template", "Blank"]), None, None)
                .unwrap_err()
                .contains("not both")
        );
        assert!(plan_with(&args(&["--template", "Nope"]), None, None).is_err());
        let st = plan_with(&args(&["--template", "blank"]), None, None).unwrap();
        assert_eq!(st.template.map(|t| t.name), Some(BLANK.to_string()));
        assert_eq!(splash_min_s(&args(&[])), DEFAULT_MIN_S);
        for a in [
            &["--screenshot", "x.png"][..],
            &["--dump-ui", "-"],
            &["--script", "s.jsonl"],
            &["--record-frames", "/tmp/x"],
            &["--offscreen"],
        ] {
            assert_eq!(splash_min_s(&args(a)), 0.0, "{a:?}");
        }
        assert_eq!(plan(&args(&[])).unwrap().splash_min_s, DEFAULT_MIN_S);
    }

    #[test]
    fn apply_opens_a_blank_template_without_the_about_window() {
        let st = plan_with(&args(&["--template", "Blank"]), None, None).unwrap();
        let mut core = apply(
            AppCore::new(Vec::new(), Default::default()),
            &Startup {
                fixtures: vec![PathBuf::from("/f/a.terrane"), PathBuf::from("/f/b.terrane")],
                ..st
            },
        );
        let s = core.extensions().get::<Splash>().cloned().expect("splash");
        assert!(!s.about);
        let o = core.extensions().get::<Opener>().expect("opener");
        assert_eq!(o.opened.as_deref(), Some(BLANK));
        assert_eq!(
            core.app().prefs.recents[..2],
            [PathBuf::from("/f/a.terrane"), PathBuf::from("/f/b.terrane")]
        );
        let mut core = apply(
            AppCore::new(Vec::new(), Default::default()),
            &Startup::default(),
        );
        assert!(core.extensions().get::<Splash>().expect("splash").about);
        // nor with a file
        let st = Startup {
            file: Some(PathBuf::from("/f/a.terrane")),
            ..Startup::default()
        };
        let mut core = apply(AppCore::new(Vec::new(), Default::default()), &st);
        assert!(!core.extensions().get::<Splash>().expect("splash").about);
    }
}
