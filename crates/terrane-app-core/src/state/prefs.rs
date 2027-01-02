//! User preferences: `$XDG_CONFIG_HOME/terrane/prefs.json` (plan 2.8). Owner: A1.
//!
//! Unknown keys are kept and written back, so an older program does not drop settings of a newer
//! one. A damaged file never stops the app: [`Prefs::load`] returns the defaults and a warning.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use terrane_core::eval::threads::ThreadSetting;
use terrane_core::gpu::types::ComputePolicy;
use terrane_core::project::resources::write_atomic;
use terrane_ui_kit::theme::{ThemeMode, ThemeSettings};
use terrane_ui_kit::tokens::{AccentPreset, GraphColors};

use crate::layout::LayoutPrefs;

/// File name inside the config folder.
pub const PREFS_FILE: &str = "prefs.json";
/// Largest prefs file read.
pub const MAX_PREFS_BYTES: u64 = 4 << 20;
/// Recent files kept.
pub const MAX_RECENTS: usize = 12;
/// UI scale limits (plan 4: 80-200 %).
pub const UI_SCALE_RANGE: (f32, f32) = (0.8, 2.0);
/// Step of Ctrl+= / Ctrl+-.
pub const UI_SCALE_STEP: f32 = 0.1;
/// Smallest and largest preview resolution cap (plan 2.4): the range of a per-node resolution
/// override.
pub const PREVIEW_RES_RANGE: (u32, u32) = terrane_core::eval::request::OVERRIDE_RES_RANGE;

/// Settings > Performance (plan 2.9, 2.10).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerfPrefs {
    /// Threads: `auto` or a number (clamped to 1 ... C).
    #[serde(with = "thread_setting")]
    pub threads: ThreadSetting,
    /// Builds started from the app run at low priority.
    pub low_priority: bool,
    /// Compute: `auto`, `cpu` or `gpu`.
    #[serde(with = "compute_policy")]
    pub compute: ComputePolicy,
    /// The GPU adapter by name; `None` = the window's adapter. Read when the app starts.
    pub gpu_adapter: Option<String>,
    /// GPU memory budget in MiB; `None` = Auto (plan 2.10).
    pub gpu_mem_budget: Option<u64>,
}

impl Default for PerfPrefs {
    fn default() -> Self {
        Self {
            threads: ThreadSetting::Auto,
            low_priority: true,
            compute: ComputePolicy::Auto,
            gpu_adapter: None,
            gpu_mem_budget: None,
        }
    }
}

/// Settings > Appearance > Add missing nodes: what happens when a node that the user adds needs
/// other nodes ([`crate::wiring::Wiring::missing_plan`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum MissingNodes {
    /// The line under the card says what is missing, with a button that adds it.
    #[default]
    Ask,
    /// The missing nodes come together with the node, in one undo step.
    Always,
    /// Nothing happens by itself. The command "Add missing nodes" is always there.
    Never,
}

impl MissingNodes {
    pub const ALL: [Self; 3] = [Self::Ask, Self::Always, Self::Never];

    /// The word on the switch.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ask => "Ask",
            Self::Always => "Always",
            Self::Never => "Never",
        }
    }
}

impl From<String> for MissingNodes {
    /// An unknown word is Ask, so that a newer prefs file does not lose the other prefs.
    fn from(word: String) -> Self {
        let all = Self::ALL.into_iter();
        let mut same = all.filter(|m| m.label().eq_ignore_ascii_case(&word));
        same.next().unwrap_or_default()
    }
}

impl From<MissingNodes> for String {
    fn from(m: MissingNodes) -> Self {
        m.label().to_ascii_lowercase()
    }
}

/// Settings > Appearance > Calculation progress: where the squares of a running preview are
/// ([`crate::squares`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum ProgressPlace {
    /// The bar with the Graph and Stack tabs.
    #[default]
    GraphBar,
    /// The bar at the bottom of the main window.
    StatusBar,
}

impl ProgressPlace {
    pub const ALL: [Self; 2] = [Self::GraphBar, Self::StatusBar];
    /// The label of the setting.
    pub const TITLE: &'static str = "Calculation progress";
    /// The line under the setting.
    pub const NOTE: &'static str =
        "Where the squares of the nodes show while a preview or a build calculates.";

    /// The words on the switch.
    pub const fn label(self) -> &'static str {
        match self {
            Self::GraphBar => "Graph bar",
            Self::StatusBar => "Status bar",
        }
    }

    /// The word in the prefs file and in the script probe.
    pub const fn id(self) -> &'static str {
        match self {
            Self::GraphBar => "graph_bar",
            Self::StatusBar => "status_bar",
        }
    }
}

impl From<String> for ProgressPlace {
    /// An unknown word is the graph bar, so that a newer prefs file does not lose the other prefs.
    fn from(word: String) -> Self {
        let mut all = Self::ALL.into_iter();
        all.find(|p| p.id() == word).unwrap_or_default()
    }
}

impl From<ProgressPlace> for String {
    fn from(p: ProgressPlace) -> Self {
        p.id().into()
    }
}

/// Appearance.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrefs {
    /// `dark`, `light` or `system`.
    pub theme: String,
    /// 0.8 ... 2.0.
    pub scale: f32,
    pub reduce_motion: bool,
    pub increase_contrast: bool,
    /// Accent preset by its label (`Blue`, `Purple` ...); `None` keeps the host's accent. Added
    /// by A11 (Settings > Appearance > Accent).
    pub accent: Option<String>,
    /// The graph hints (Help > Graph hints): the Start here card, "Connect to" in port
    /// tooltips and the Add next chips. On by default; a prefs file without the key reads as on.
    pub graph_hints: bool,
    /// Debug mode (Help > Debug mode, [`crate::debug`]). `--debug` does not change it.
    pub debug_mode: bool,
    /// Whether a new node gets the nodes that it needs: `ask`, `always` or `never`. This does not
    /// belong to `graph_hints`: with the hints off the line under the card still shows.
    pub add_missing: MissingNodes,
    /// Where the squares of a running preview are: `graph_bar` or `status_bar`.
    pub progress_place: ProgressPlace,
    /// The colors of the graph and of these squares: `standard` or `neon`.
    pub graph_colors: GraphColors,
    /// The work layout: panel sizes, collapse and maximize states (`crate::layout`). An old
    /// file without the key, or a layout of an unknown version, reads as the defaults.
    #[serde(deserialize_with = "crate::layout::deserialize_layout")]
    pub layout: LayoutPrefs,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            scale: 1.0,
            reduce_motion: false,
            increase_contrast: false,
            accent: None,
            graph_hints: true,
            debug_mode: false,
            add_missing: MissingNodes::Ask,
            progress_place: ProgressPlace::GraphBar,
            graph_colors: GraphColors::Standard,
            layout: LayoutPrefs::default(),
        }
    }
}

impl UiPrefs {
    /// The theme mode of `theme`; an unknown name is Dark.
    pub fn theme_mode(&self) -> ThemeMode {
        match self.theme.as_str() {
            "light" => ThemeMode::Light,
            "system" => ThemeMode::MatchSystem,
            _ => ThemeMode::Dark,
        }
    }

    /// Store `mode` as its name (`dark`, `light`, `system`).
    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        self.theme = match mode {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
            ThemeMode::MatchSystem => "system",
        }
        .into();
    }

    /// The accent preset named by `accent` (any case); `None` when unset or unknown.
    pub fn accent_preset(&self) -> Option<AccentPreset> {
        let name = self.accent.as_deref()?;
        AccentPreset::ALL
            .into_iter()
            .find(|a| a.label().eq_ignore_ascii_case(name.trim()))
    }

    /// These prefs without the layout: the part that decides the theme.
    pub fn appearance(&self) -> UiPrefs {
        UiPrefs {
            layout: LayoutPrefs::default(),
            ..self.clone()
        }
    }

    /// `base` with the appearance of these prefs (mode, scale, Reduce motion, Increase
    /// contrast, accent, graph colors); without a known accent the accent stays that of `base`.
    pub fn apply_to(&self, base: ThemeSettings) -> ThemeSettings {
        ThemeSettings {
            accent: self.accent_preset().unwrap_or(base.accent),
            mode: self.theme_mode(),
            ui_scale: clamp_scale(self.scale),
            reduce_motion: self.reduce_motion,
            increase_contrast: self.increase_contrast,
            graph_colors: self.graph_colors,
        }
    }
}

/// Preview settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PreviewPrefs {
    /// Cap of the resolution ladder (256 ... 8192).
    pub res_cap: u32,
    /// Preview simulation resolution of Global nodes; `None` = same as build.
    pub sim_res: Option<u32>,
}

impl Default for PreviewPrefs {
    fn default() -> Self {
        Self {
            res_cap: 1024,
            sim_res: Some(1024),
        }
    }
}

/// Autosave.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutosavePrefs {
    pub enabled: bool,
    /// Seconds between autosaves (plan 2.8: 60).
    pub interval_s: u64,
}

impl Default for AutosavePrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_s: 60,
        }
    }
}

/// The check for a newer version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatePrefs {
    /// Ask at start, at most once a day (Settings > Appearance > Check for updates at start).
    pub at_start: bool,
    /// When the check at start last asked, in Unix seconds; 0 = never.
    pub last_check: u64,
    /// The version the user chose to skip; the check at start does not offer it.
    pub skip: Option<String>,
}

impl Default for UpdatePrefs {
    fn default() -> Self {
        Self {
            at_start: true,
            last_check: 0,
            skip: None,
        }
    }
}

/// Every preference.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub ui: UiPrefs,
    pub preview: PreviewPrefs,
    pub perf: PerfPrefs,
    pub autosave: AutosavePrefs,
    pub update: UpdatePrefs,
    /// Recently opened files, newest first.
    pub recents: Vec<PathBuf>,
    /// Favourite node types (Nodes tab).
    pub favourites: Vec<String>,
    /// Recently inserted node types, newest first.
    pub recent_nodes: Vec<String>,
    /// Keys this version does not know, kept as they are.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The config folder: `$XDG_CONFIG_HOME/terrane`, else `$HOME/.config/terrane`.
pub fn config_dir() -> Option<PathBuf> {
    config_dir_from(
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
}

/// [`config_dir`] from given values (a relative `XDG_CONFIG_HOME` is ignored).
pub fn config_dir_from(config_home: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let base = match config_home {
        Some(p) if p.is_absolute() => p,
        _ => home.filter(|h| h.is_absolute())?.join(".config"),
    };
    Some(base.join("terrane"))
}

impl Prefs {
    /// Read `dir/prefs.json`. A missing file gives the defaults without a warning; a file that
    /// cannot be read or parsed gives the defaults and a warning for a toast.
    pub fn load(dir: &Path) -> (Prefs, Option<String>) {
        let path = dir.join(PREFS_FILE);
        if !path.exists() {
            return (Prefs::default(), None);
        }
        let bytes = match terrane_core::project::resources::read_capped(&path, MAX_PREFS_BYTES) {
            Ok(b) => b,
            Err(e) => {
                return (
                    Prefs::default(),
                    Some(format!("Settings could not be read ({e}); using defaults.")),
                );
            }
        };
        match serde_json::from_slice::<Prefs>(&bytes) {
            Ok(mut p) => {
                p.clamp();
                (p, None)
            }
            Err(e) => (
                Prefs::default(),
                Some(format!("Settings file is damaged ({e}); using defaults.")),
            ),
        }
    }

    /// Write `dir/prefs.json` (atomic rename). Small and quick; the app calls it on the IO thread.
    pub fn save(&self, dir: &Path) -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(PREFS_FILE);
        let text = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        write_atomic(&path, &text)?;
        Ok(path)
    }

    /// Bring values into their ranges.
    pub fn clamp(&mut self) {
        self.ui.scale = clamp_scale(self.ui.scale);
        self.ui.layout.clamp();
        self.preview.res_cap = self
            .preview
            .res_cap
            .clamp(PREVIEW_RES_RANGE.0, PREVIEW_RES_RANGE.1);
        self.autosave.interval_s = self.autosave.interval_s.clamp(10, 3600);
        self.recents.truncate(MAX_RECENTS);
    }

    /// Put `path` first in the recent files.
    pub fn push_recent(&mut self, path: &Path) {
        self.recents.retain(|p| p != path);
        self.recents.insert(0, path.to_path_buf());
        self.recents.truncate(MAX_RECENTS);
    }

    /// Put a node type first in the recent node types (at most 12).
    pub fn push_recent_node(&mut self, type_id: &str) {
        self.recent_nodes.retain(|t| t != type_id);
        self.recent_nodes.insert(0, type_id.to_string());
        self.recent_nodes.truncate(12);
    }
}

/// A UI scale in range, rounded to whole percent.
pub fn clamp_scale(s: f32) -> f32 {
    let s = if s.is_finite() { s } else { 1.0 };
    (s.clamp(UI_SCALE_RANGE.0, UI_SCALE_RANGE.1) * 100.0).round() / 100.0
}

mod thread_setting {
    use super::*;

    pub fn serialize<S: Serializer>(v: &ThreadSetting, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&v.to_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<ThreadSetting, D::Error> {
        let v = Value::deserialize(d)?;
        let text = match &v {
            Value::String(t) => t.clone(),
            Value::Number(n) => n.to_string(),
            _ => return Err(serde::de::Error::custom("threads: `auto` or a number")),
        };
        match text.parse::<ThreadSetting>() {
            Ok(ThreadSetting::Count(0)) | Err(_) => Err(serde::de::Error::custom(format!(
                "threads: bad value `{text}`"
            ))),
            Ok(t) => Ok(t),
        }
    }
}

mod compute_policy {
    use super::*;

    pub fn serialize<S: Serializer>(v: &ComputePolicy, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(crate::ctx::policy_name(*v))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<ComputePolicy, D::Error> {
        let t = String::deserialize(d)?;
        ComputePolicy::parse(&t)
            .ok_or_else(|| serde::de::Error::custom(format!("compute: bad value `{t}`")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_prefs_map_to_theme_settings() {
        let mut u = UiPrefs::default();
        assert_eq!(u.theme_mode(), ThemeMode::Dark);
        for m in ThemeMode::ALL {
            u.set_theme_mode(m);
            assert_eq!(u.theme_mode(), m);
        }
        u.theme = "purple".into();
        assert_eq!(u.theme_mode(), ThemeMode::Dark);
        let u = UiPrefs {
            theme: "light".into(),
            scale: 1.1,
            reduce_motion: true,
            increase_contrast: true,
            accent: None,
            ..UiPrefs::default()
        };
        let base = ThemeSettings {
            ui_scale: 1.7,
            ..ThemeSettings::default()
        };
        let s = u.apply_to(base);
        assert_eq!(s.mode, ThemeMode::Light);
        assert_eq!(s.ui_scale, 1.1);
        assert!(s.reduce_motion && s.increase_contrast);
        assert_eq!(s.accent, base.accent);
        let wild = UiPrefs {
            scale: f32::NAN,
            ..UiPrefs::default()
        };
        assert_eq!(wild.apply_to(base).ui_scale, 1.0);
    }

    #[test]
    fn add_missing_is_ask_by_default_and_for_an_unknown_word() {
        let read = |text: &str| serde_json::from_str::<UiPrefs>(text).expect("parses");
        assert_eq!(read("{}").add_missing, MissingNodes::Ask);
        assert_eq!(
            read(r#"{"add_missing": "later"}"#).add_missing,
            MissingNodes::Ask
        );
        for m in MissingNodes::ALL {
            let p = UiPrefs {
                add_missing: m,
                ..UiPrefs::default()
            };
            let text = serde_json::to_string(&p).expect("writes");
            assert_eq!(read(&text).add_missing, m);
        }
    }

    #[test]
    fn the_progress_place_is_the_graph_bar_by_default_and_for_an_unknown_word() {
        let read = |text: &str| serde_json::from_str::<UiPrefs>(text).expect("parses");
        assert_eq!(read("{}").progress_place, ProgressPlace::GraphBar);
        let newer = read(r#"{"progress_place": "title_bar", "scale": 1.5}"#);
        assert_eq!(newer.progress_place, ProgressPlace::GraphBar);
        assert_eq!(newer.scale, 1.5, "the other prefs stay");
        for place in ProgressPlace::ALL {
            let p = UiPrefs {
                progress_place: place,
                ..UiPrefs::default()
            };
            let text = serde_json::to_string(&p).expect("writes");
            assert!(text.contains(place.id()));
            assert_eq!(read(&text), p);
        }
    }

    #[test]
    fn the_graph_colors_are_standard_by_default_and_saved() {
        let read = |text: &str| serde_json::from_str::<UiPrefs>(text).expect("parses");
        assert_eq!(read("{}").graph_colors, GraphColors::Standard);
        let newer = read(r#"{"graph_colors": "sepia", "scale": 1.5}"#);
        assert_eq!(newer.graph_colors, GraphColors::Standard);
        assert_eq!(newer.scale, 1.5, "the other prefs stay");
        for graph_colors in GraphColors::ALL {
            let p = UiPrefs {
                graph_colors,
                ..UiPrefs::default()
            };
            let text = serde_json::to_string(&p).expect("writes");
            assert!(text.contains(graph_colors.id()));
            assert_eq!(read(&text), p);
            assert_eq!(
                p.apply_to(ThemeSettings::default()).graph_colors,
                graph_colors
            );
        }
    }

    #[test]
    fn graph_hints_are_on_by_default_and_in_an_old_prefs_file() {
        assert!(UiPrefs::default().graph_hints);
        let old: UiPrefs = serde_json::from_str(r#"{"theme": "light"}"#).expect("parses");
        assert!(old.graph_hints, "a missing key reads as on");
        let off: UiPrefs = serde_json::from_str(r#"{"graph_hints": false}"#).expect("parses");
        assert!(!off.graph_hints);
        assert!(!old.debug_mode && !UiPrefs::default().debug_mode);
    }

    #[test]
    fn a_named_accent_replaces_the_hosts_accent() {
        let base = ThemeSettings::default();
        let green = UiPrefs {
            accent: Some("green".into()),
            ..UiPrefs::default()
        };
        assert_eq!(green.apply_to(base).accent, AccentPreset::Green);
        let unknown = UiPrefs {
            accent: Some("teal".into()),
            ..UiPrefs::default()
        };
        assert_eq!(unknown.apply_to(base).accent, base.accent);
    }

    #[test]
    fn defaults_round_trip_and_unknown_keys_are_kept() {
        let dir = tempfile::tempdir().expect("tmp");
        let (p, w) = Prefs::load(dir.path());
        assert_eq!((p.clone(), w), (Prefs::default(), None));
        let text = r#"{"perf":{"threads":3,"compute":"cpu","gpu_mem_budget":512},
                       "ui":{"scale":5.0},"future":{"x":1}}"#;
        std::fs::write(dir.path().join(PREFS_FILE), text).expect("write");
        let (p, w) = Prefs::load(dir.path());
        assert!(w.is_none());
        assert_eq!(p.perf.threads, ThreadSetting::Count(3));
        assert_eq!(p.perf.compute, ComputePolicy::CpuOnly);
        assert_eq!(p.perf.gpu_mem_budget, Some(512));
        assert!(p.perf.low_priority);
        assert_eq!(p.ui.scale, 2.0);
        assert!(p.extra.contains_key("future"));
        let path = p.save(dir.path()).expect("save");
        let back: Value =
            serde_json::from_slice(&std::fs::read(path).expect("read")).expect("json");
        assert_eq!(back["perf"]["threads"], "3");
        assert_eq!(back["perf"]["compute"], "cpu");
        assert_eq!(back["future"]["x"], 1);
        let (q, _) = Prefs::load(dir.path());
        assert_eq!(q, p);
    }

    /// The saved layout (`ui.layout`): an old file without it reads as the defaults, a saved
    /// layout comes back, sizes out of range are clamped and an unknown version is reset.
    #[test]
    fn the_layout_round_trips_and_is_clamped() {
        use crate::layout::{LibraryState, Maximized};
        let dir = tempfile::tempdir().expect("tmp");
        std::fs::write(dir.path().join(PREFS_FILE), r#"{"ui":{"theme":"light"}}"#).expect("w");
        let (p, w) = Prefs::load(dir.path());
        assert!(w.is_none());
        assert_eq!(p.ui.layout, LayoutPrefs::default());
        let mut p = Prefs::default();
        p.ui.layout.library.width = Some(300.0);
        p.ui.layout.library.state = LibraryState::Rail;
        p.ui.layout.properties.visible = false;
        p.ui.layout.graph.height_frac = Some(0.3);
        p.ui.layout.maximized = Some(Maximized::Viewport);
        p.save(dir.path()).expect("save");
        let (q, w) = Prefs::load(dir.path());
        assert!(w.is_none());
        assert_eq!(q, p);
        let text = r#"{"ui":{"layout":{"version":1,"library":{"width":4000,"state":"open"},
                       "properties":{"width":-5,"visible":true},"graph":{"height_frac":0.0}}}}"#;
        std::fs::write(dir.path().join(PREFS_FILE), text).expect("w");
        let (q, w) = Prefs::load(dir.path());
        assert!(w.is_none());
        assert_eq!(q.ui.layout.library.width, Some(360.0));
        assert_eq!(q.ui.layout.properties.width, Some(280.0));
        assert_eq!(q.ui.layout.graph.height_frac, Some(0.05));
        let text = r#"{"ui":{"scale":1.2,"layout":{"version":7,"minimap":true}}}"#;
        std::fs::write(dir.path().join(PREFS_FILE), text).expect("w");
        let (q, w) = Prefs::load(dir.path());
        assert!(w.is_none());
        assert_eq!(
            (q.ui.scale, q.ui.layout.clone()),
            (1.2, LayoutPrefs::default())
        );
        assert_eq!(q.ui.appearance().layout, LayoutPrefs::default());
    }

    #[test]
    fn a_damaged_file_gives_defaults_and_a_warning() {
        let dir = tempfile::tempdir().expect("tmp");
        std::fs::write(dir.path().join(PREFS_FILE), "{ not json").expect("write");
        let (p, w) = Prefs::load(dir.path());
        assert_eq!(p, Prefs::default());
        assert!(w.expect("warning").contains("damaged"));
        std::fs::write(dir.path().join(PREFS_FILE), r#"{"perf":{"threads":0}}"#).expect("w");
        assert!(Prefs::load(dir.path()).1.is_some());
        std::fs::write(dir.path().join(PREFS_FILE), r#"{"perf":{"compute":"tpu"}}"#).expect("w");
        assert!(Prefs::load(dir.path()).1.is_some());
    }

    #[test]
    fn recents_dirs_and_scale() {
        let mut p = Prefs::default();
        for i in 0..20 {
            p.push_recent(Path::new(&format!("/p/{i}.terrane")));
        }
        p.push_recent(Path::new("/p/5.terrane"));
        assert_eq!(p.recents.len(), MAX_RECENTS);
        assert_eq!(p.recents[0], Path::new("/p/5.terrane"));
        p.push_recent_node("trial.noise");
        p.push_recent_node("trial.blur");
        p.push_recent_node("trial.noise");
        assert_eq!(p.recent_nodes, vec!["trial.noise", "trial.blur"]);
        assert_eq!(clamp_scale(0.1), 0.8);
        assert_eq!(clamp_scale(f32::NAN), 1.0);
        assert_eq!(clamp_scale(1.234), 1.23);
        assert_eq!(
            config_dir_from(Some("/c".into()), Some("/h".into())),
            Some(PathBuf::from("/c/terrane"))
        );
        assert_eq!(
            config_dir_from(Some("rel".into()), Some("/h".into())),
            Some(PathBuf::from("/h/.config/terrane"))
        );
        assert_eq!(config_dir_from(None, None), None);
        let _ = config_dir();
        let mut q = Prefs::default();
        q.preview.res_cap = 1;
        q.autosave.interval_s = 0;
        q.clamp();
        assert_eq!((q.preview.res_cap, q.autosave.interval_s), (256, 10));
    }
}
