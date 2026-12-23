//! Per-node presets (HL2, review idea L2; own design, no paper applies).
//!
//! A preset is a named set of parameter values for one node type, stored as a small JSON file
//! (`<name>.tpreset.json`): the format tag and version, the node's type id, the node's
//! `impl_version` when the preset was saved, the name, and the parameter ids with their values
//! in the same `{"t": .., "v": ..}` form the project file uses. The file is written in one
//! canonical form (keys in order, two-space indent, one trailing newline), so reading a file and
//! writing it again gives the same bytes.
//!
//! Two sources, listed per node type:
//!
//! - **built-in** presets, bundled from `assets/presets/<type id>/` into the binary; read-only;
//! - **user** presets under `$XDG_DATA_HOME/terrane/presets/<type id>/` (else
//!   `$HOME/.local/share/terrane/presets/<type id>/`), saved, deleted and shared as files.
//!
//! [`plan_apply`] turns a preset into one [`Transaction`] (one undo step, "Apply preset"). It
//! sets only parameters the node type still has and whose value its spec accepts; any other id
//! is skipped and named in a notice; a parameter the preset does not hold keeps its value. A
//! preset saved by an older `impl_version` of the node applies the same way, and its notice says
//! so. Paint parameters are left out of presets: their value names a resource of one document.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use terrane_core::graph::NodeId;
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params};
use terrane_core::spec::NodeSpec;
use thiserror::Error;

use crate::edits::{Edit, Transaction};

/// The `format` tag of a preset file.
pub const PRESET_FORMAT: &str = "terrane.preset";
/// The preset file version this build writes and the newest it reads.
pub const PRESET_VERSION: u32 = 1;
/// The file name ending of a preset.
pub const PRESET_EXT: &str = ".tpreset.json";
/// Largest preset file read, in bytes. A preset of the largest node (tables, layer lists and
/// paths of a few hundred knots) is a few tens of KiB; this keeps a stray big file out.
pub const MAX_PRESET_BYTES: u64 = 1 << 20;
/// Most preset files read from one type folder, so a folder full of files cannot stall the menu.
pub const MAX_PRESETS_PER_TYPE: usize = 500;
/// Longest preset name, in characters (it is a menu row).
pub const MAX_NAME_CHARS: usize = 64;
/// The undo label of an applied preset (docs/names.md, "Node actions").
pub const APPLY_LABEL: &str = "Apply preset";

/// The bundled presets: `(type id, file text)`, in menu order.
const BUILT_IN: &[(&str, &str)] = &[
    (
        "basic.noise",
        include_str!("../../../assets/presets/basic.noise/rolling-hills.tpreset.json"),
    ),
    (
        "basic.noise",
        include_str!("../../../assets/presets/basic.noise/sharp-ridges.tpreset.json"),
    ),
    (
        "basic.noise",
        include_str!("../../../assets/presets/basic.noise/branching-valleys.tpreset.json"),
    ),
];

/// One preset file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    /// Always [`PRESET_FORMAT`].
    pub format: String,
    /// The file version ([`PRESET_VERSION`] when written by this build).
    pub version: u32,
    /// The node type the preset is for.
    pub type_id: String,
    /// The node type's `impl_version` when the preset was saved.
    pub impl_version: u32,
    /// The name shown in the menu.
    pub name: String,
    /// Parameter ids and values.
    pub params: Params,
}

/// Why a preset could not be read, written or applied; the text is shown to the user.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum PresetError {
    #[error("{0}")]
    Io(String),
    #[error("The file is not a preset: {0}.")]
    Format(String),
    #[error("The preset was saved by a newer version of Terrane (preset version {0}).")]
    TooNew(u32),
    #[error("The preset is for another node type ({preset}), not for {node}.")]
    OtherType { preset: String, node: String },
    #[error("{0}")]
    Name(String),
    #[error("Presets cannot be saved: no user data folder was found (set HOME).")]
    NoFolder,
    #[error("Built-in presets cannot be changed or deleted.")]
    BuiltIn,
}

impl Preset {
    /// A preset of the node's current values: every parameter of `spec` except Paint ones, with
    /// the stored value or the default.
    pub fn from_node(name: &str, spec: &NodeSpec, stored: &Params) -> Result<Self, PresetError> {
        let name = check_name(name)?;
        let mut params = Params::new();
        for p in spec.params.iter().filter(|p| is_portable(p)) {
            params.set(p.id, effective_value(p, stored));
        }
        Ok(Self {
            format: PRESET_FORMAT.to_string(),
            version: PRESET_VERSION,
            type_id: spec.type_id.to_string(),
            impl_version: spec.impl_version,
            name,
            params,
        })
    }

    /// The canonical file text.
    pub fn to_json(&self) -> String {
        // a struct of strings, numbers and `Params` always serialises
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    /// Parse a preset file's text.
    pub fn parse(text: &str) -> Result<Self, PresetError> {
        let preset: Preset =
            serde_json::from_str(text).map_err(|e| PresetError::Format(e.to_string()))?;
        if preset.format != PRESET_FORMAT {
            return Err(PresetError::Format(format!(
                "the format is `{}`, not `{PRESET_FORMAT}`",
                preset.format
            )));
        }
        if preset.version > PRESET_VERSION {
            return Err(PresetError::TooNew(preset.version));
        }
        check_name(&preset.name)?;
        Ok(preset)
    }

    /// Read a preset file (at most [`MAX_PRESET_BYTES`]).
    pub fn read(path: &Path) -> Result<Self, PresetError> {
        let bytes = terrane_core::project::resources::read_capped(path, MAX_PRESET_BYTES)
            .map_err(|e| PresetError::Io(format!("{} could not be read: {e}", path.display())))?;
        let text = String::from_utf8(bytes)
            .map_err(|_| PresetError::Format("the file is not UTF-8 text".into()))?;
        Self::parse(&text)
    }

    /// The file name of this preset (`<slug>.tpreset.json`).
    pub fn file_name(&self) -> String {
        format!("{}{PRESET_EXT}", slug(&self.name))
    }
}

/// The trimmed name, or why it cannot name a preset.
pub fn check_name(name: &str) -> Result<String, PresetError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(PresetError::Name("Give the preset a name.".into()));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(PresetError::Name(format!(
            "A preset name can have at most {MAX_NAME_CHARS} characters."
        )));
    }
    if !name.chars().any(char::is_alphanumeric) {
        return Err(PresetError::Name(
            "A preset name needs at least one letter or digit.".into(),
        ));
    }
    Ok(name.to_string())
}

/// The file stem of a name: lower-case letters and digits, other runs of characters as one `-`
/// ("Rolling hills" -> "rolling-hills"). Two names with the same stem name the same file.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Where a listed preset comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetSource {
    /// Bundled with the app; read-only.
    BuiltIn,
    /// A file in the user's preset folder.
    User,
}

/// A preset in a listing.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetEntry {
    pub preset: Preset,
    pub source: PresetSource,
    /// The file of a user preset.
    pub path: Option<PathBuf>,
}

/// The presets of one node type and the files that could not be read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    /// Built-in presets first (bundle order), then user presets by name.
    pub entries: Vec<PresetEntry>,
    /// One sentence per file that was skipped.
    pub warnings: Vec<String>,
}

impl Listing {
    /// The entries of one source.
    pub fn of(&self, source: PresetSource) -> impl Iterator<Item = &PresetEntry> {
        self.entries.iter().filter(move |e| e.source == source)
    }

    /// The user preset with this name.
    pub fn user(&self, name: &str) -> Option<&PresetEntry> {
        self.of(PresetSource::User).find(|e| e.preset.name == name)
    }
}

/// Built-in and user presets, by node type.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetLibrary {
    user_root: Option<PathBuf>,
}

impl PresetLibrary {
    /// A library with user presets under `user_root` (`None`: built-in presets only).
    pub fn new(user_root: Option<PathBuf>) -> Self {
        Self { user_root }
    }

    /// The library of the user's data folder ([`default_user_root`]).
    pub fn for_user() -> Self {
        Self::new(default_user_root())
    }

    /// The folder of the user presets of `type_id`; `None` without a data folder or for a type
    /// id that is not a plain folder name.
    pub fn type_dir(&self, type_id: &str) -> Option<PathBuf> {
        let root = self.user_root.as_ref()?;
        is_plain_type_id(type_id).then(|| root.join(type_id))
    }

    /// Every preset of `type_id`. Files that cannot be read, or that hold another type, are
    /// skipped with a warning.
    pub fn list(&self, type_id: &str) -> Listing {
        let mut listing = Listing {
            entries: built_in(type_id)
                .into_iter()
                .map(|preset| PresetEntry {
                    preset,
                    source: PresetSource::BuiltIn,
                    path: None,
                })
                .collect(),
            warnings: Vec::new(),
        };
        if let Some(dir) = self.type_dir(type_id) {
            self.list_user(type_id, &dir, &mut listing);
        }
        listing
    }

    /// Write `preset` into the user folder of its type (made when missing); a user preset with
    /// the same file name is replaced. Returns the file.
    pub fn save(&self, preset: &Preset) -> Result<PathBuf, PresetError> {
        let dir = self
            .type_dir(&preset.type_id)
            .ok_or(PresetError::NoFolder)?;
        std::fs::create_dir_all(&dir)
            .map_err(|e| PresetError::Io(format!("{} could not be made: {e}", dir.display())))?;
        let path = dir.join(preset.file_name());
        terrane_core::project::resources::write_atomic(&path, preset.to_json().as_bytes())
            .map_err(|e| {
                PresetError::Io(format!("{} could not be written: {e}", path.display()))
            })?;
        Ok(path)
    }

    /// Delete a user preset's file.
    pub fn delete(&self, entry: &PresetEntry) -> Result<(), PresetError> {
        let path = match (entry.source, &entry.path) {
            (PresetSource::User, Some(p)) => p,
            _ => return Err(PresetError::BuiltIn),
        };
        std::fs::remove_file(path)
            .map_err(|e| PresetError::Io(format!("{} could not be deleted: {e}", path.display())))
    }

    fn list_user(&self, type_id: &str, dir: &Path, listing: &mut Listing) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return; // no folder yet: no user presets
        };
        let mut files: Vec<PathBuf> = read
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().ends_with(PRESET_EXT))
            .collect();
        files.sort();
        files.truncate(MAX_PRESETS_PER_TYPE);
        let mut users = Vec::new();
        for path in files {
            match Preset::read(&path) {
                Ok(preset) if preset.type_id == type_id => users.push(PresetEntry {
                    preset,
                    source: PresetSource::User,
                    path: Some(path),
                }),
                Ok(preset) => listing.warnings.push(format!(
                    "{} is a preset for {}, not for {type_id}; it was skipped.",
                    path.display(),
                    preset.type_id
                )),
                Err(e) => listing
                    .warnings
                    .push(format!("{} was skipped: {e}", path.display())),
            }
        }
        users.sort_by_key(|e| e.preset.name.to_lowercase());
        listing.entries.extend(users);
    }
}

/// `$XDG_DATA_HOME/terrane/presets`, else `$HOME/.local/share/terrane/presets`.
pub fn default_user_root() -> Option<PathBuf> {
    user_root_from(
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
}

/// [`default_user_root`] from given values (relative or empty paths are ignored).
pub fn user_root_from(data_home: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let data = match data_home {
        Some(p) if p.is_absolute() => p,
        _ => home.filter(|h| h.is_absolute())?.join(".local/share"),
    };
    Some(data.join("terrane").join("presets"))
}

/// The built-in presets of `type_id`, in menu order.
pub fn built_in(type_id: &str) -> Vec<Preset> {
    BUILT_IN
        .iter()
        .filter(|(t, _)| *t == type_id)
        .filter_map(|(_, text)| Preset::parse(text).ok())
        .collect()
}

/// Every bundled preset file as `(type id, text)` (for tests and docs).
pub fn built_in_files() -> &'static [(&'static str, &'static str)] {
    BUILT_IN
}

/// A preset turned into edits of one node.
#[derive(Clone, Debug)]
pub struct ApplyPlan {
    /// One undo step labelled [`APPLY_LABEL`]; empty when every value already matches.
    pub tx: Transaction,
    /// Parameter ids of the preset that were not set (gone from the node type, or a value the
    /// type no longer accepts).
    pub skipped: Vec<String>,
    /// The preset was saved by an older `impl_version` of the node type.
    pub older: bool,
}

impl ApplyPlan {
    /// The notice shown after applying, when some parameters were skipped.
    pub fn notice(&self, preset_name: &str, type_label: &str) -> Option<String> {
        if self.skipped.is_empty() {
            return None;
        }
        let ids = self.skipped.join(", ");
        let (count, verb) = match self.skipped.len() {
            1 => ("1 parameter".to_string(), "was"),
            n => (format!("{n} parameters"), "were"),
        };
        Some(if self.older {
            format!(
                "\u{201c}{preset_name}\u{201d} was saved by an older version of {type_label}: \
                 {count} it no longer has {verb} skipped ({ids})."
            )
        } else {
            format!(
                "{count} of \u{201c}{preset_name}\u{201d} could not be used by {type_label} and \
                 {verb} skipped ({ids})."
            )
        })
    }
}

/// Plan applying `preset` to node `node` of type `spec` whose stored parameters are `stored`.
pub fn plan_apply(
    spec: &NodeSpec,
    node: NodeId,
    stored: &Params,
    preset: &Preset,
) -> Result<ApplyPlan, PresetError> {
    if preset.type_id != spec.type_id {
        return Err(PresetError::OtherType {
            preset: preset.type_id.clone(),
            node: spec.label.to_string(),
        });
    }
    let mut tx = Transaction::new(APPLY_LABEL);
    let mut skipped = Vec::new();
    for (id, value) in preset.params.iter() {
        let accepted = spec
            .params
            .iter()
            .find(|p| p.id == id && is_portable(p))
            .and_then(|p| p.check(value).ok().map(|v| (p, v)));
        let Some((param, value)) = accepted else {
            skipped.push(id.to_string());
            continue;
        };
        if normalized(param, &effective_value(param, stored)) != value {
            tx.push(Edit::SetParam {
                node,
                param: id.to_string(),
                value: Some(value),
            });
        }
    }
    Ok(ApplyPlan {
        tx,
        skipped,
        older: preset.impl_version < spec.impl_version,
    })
}

/// Whether a parameter can go into a preset (Paint values name a resource of one document).
fn is_portable(p: &ParamSpec) -> bool {
    !matches!(p.kind, ParamKind::Paint { .. })
}

/// The stored value of `p`, or its default.
fn effective_value(p: &ParamSpec, stored: &Params) -> ParamValue {
    stored
        .get(p.id)
        .cloned()
        .unwrap_or_else(|| p.default_value())
}

/// The normal form of a stored value (a stored value the spec refuses stays as it is, so any
/// accepted preset value differs from it).
fn normalized(p: &ParamSpec, v: &ParamValue) -> ParamValue {
    p.check(v).unwrap_or_else(|_| v.clone())
}

/// A type id that is a plain folder name: lower-case letters, digits, `.`, `_` and `-`, not
/// starting with a dot.
fn is_plain_type_id(type_id: &str) -> bool {
    !type_id.is_empty()
        && !type_id.starts_with('.')
        && type_id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::field::FieldKind;

    static PARAMS: &[ParamSpec] = &[
        ParamSpec::float("radius", "Radius", 0.0, 100.0, 10.0),
        ParamSpec::new(
            "mode",
            "Mode",
            ParamKind::Enum {
                options: &[("soft", "Soft"), ("hard", "Hard")],
                default: "soft",
            },
        ),
        ParamSpec::new(
            "strokes",
            "Strokes",
            ParamKind::Paint {
                kind: FieldKind::Mask,
            },
        ),
    ];
    static SPEC: NodeSpec = NodeSpec {
        params: PARAMS,
        impl_version: 2,
        ..NodeSpec::new("test.smooth", "Test Smooth", "basic")
    };
    const NODE: NodeId = NodeId(4);

    fn preset_of(params: Params) -> Preset {
        let mut p = Preset::from_node("Wide", &SPEC, &Params::new()).expect("name");
        p.params = params;
        p
    }

    fn set_params(plan: &ApplyPlan) -> Vec<(String, Option<ParamValue>)> {
        plan.tx
            .edits
            .iter()
            .filter_map(|e| match e {
                Edit::SetParam { param, value, .. } => Some((param.clone(), value.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn slug_keeps_letters_and_digits_and_joins_the_rest() {
        assert_eq!(slug("Rolling hills"), "rolling-hills");
        assert_eq!(slug("  Big   & Wide 2! "), "big-wide-2");
        assert_eq!(slug("Éboulis"), "éboulis");
    }

    #[test]
    fn names_must_be_short_and_have_a_letter_or_digit() {
        assert_eq!(check_name("  Wide "), Ok("Wide".to_string()));
        assert!(check_name("   ").is_err());
        assert!(check_name("!!").is_err());
        assert!(check_name(&"a".repeat(MAX_NAME_CHARS + 1)).is_err());
        assert!(check_name(&"a".repeat(MAX_NAME_CHARS)).is_ok());
    }

    #[test]
    fn a_preset_of_a_node_holds_every_value_but_paint() {
        let stored = Params::new().with("radius", ParamValue::Float(42.0));
        let p = Preset::from_node("Wide", &SPEC, &stored).expect("preset");
        assert_eq!(p.type_id, "test.smooth");
        assert_eq!(p.impl_version, 2);
        assert_eq!(p.params.get("radius"), Some(&ParamValue::Float(42.0)));
        assert_eq!(p.params.get("mode"), Some(&ParamValue::Enum("soft".into())));
        assert_eq!(p.params.get("strokes"), None);
        assert_eq!(p.file_name(), "wide.tpreset.json");
    }

    #[test]
    fn the_file_round_trips_byte_for_byte() {
        let stored = Params::new().with("radius", ParamValue::Float(0.1 + 0.2));
        let text = Preset::from_node("Wide", &SPEC, &stored)
            .expect("preset")
            .to_json();
        let again = Preset::parse(&text).expect("parse");
        assert_eq!(again.to_json(), text);
        assert_eq!(
            again.params.get("radius"),
            Some(&ParamValue::Float(0.1 + 0.2))
        );
    }

    #[test]
    fn every_bundled_file_parses_and_is_in_written_form() {
        assert!(!built_in_files().is_empty());
        for (type_id, text) in built_in_files() {
            let p = Preset::parse(text).expect("bundled preset parses");
            assert_eq!(p.type_id, *type_id);
            assert_eq!(p.to_json(), *text, "{} is not in canonical form", p.name);
        }
        assert_eq!(built_in("basic.noise").len(), 3);
        assert!(built_in("test.smooth").is_empty());
    }

    #[test]
    fn parse_refuses_other_formats_and_newer_versions() {
        let good = Preset::from_node("Wide", &SPEC, &Params::new())
            .expect("preset")
            .to_json();
        let other = good.replace(PRESET_FORMAT, "terrane.project");
        assert!(matches!(Preset::parse(&other), Err(PresetError::Format(_))));
        let newer = good.replace("\"version\": 1", "\"version\": 9");
        assert_eq!(Preset::parse(&newer), Err(PresetError::TooNew(9)));
        assert!(matches!(Preset::parse("{"), Err(PresetError::Format(_))));
    }

    #[test]
    fn saved_presets_are_listed_after_built_in_ones_and_can_be_deleted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let lib = PresetLibrary::new(Some(dir.path().to_path_buf()));
        let wide = Preset::from_node("Wide", &SPEC, &Params::new()).expect("preset");
        let calm = Preset::from_node("calm", &SPEC, &Params::new()).expect("preset");
        let path = lib.save(&wide).expect("save");
        lib.save(&calm).expect("save");
        assert_eq!(path, dir.path().join("test.smooth/wide.tpreset.json"));
        let listing = lib.list("test.smooth");
        let names: Vec<&str> = listing
            .entries
            .iter()
            .map(|e| e.preset.name.as_str())
            .collect();
        assert_eq!(names, ["calm", "Wide"]);
        assert!(listing.warnings.is_empty());
        let entry = listing.user("Wide").expect("listed").clone();
        assert_eq!(entry.preset, wide);
        lib.delete(&entry).expect("delete");
        assert!(lib.list("test.smooth").user("Wide").is_none());
    }

    #[test]
    fn saving_the_same_name_replaces_the_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let lib = PresetLibrary::new(Some(dir.path().to_path_buf()));
        let stored = Params::new().with("radius", ParamValue::Float(5.0));
        lib.save(&Preset::from_node("Wide", &SPEC, &Params::new()).expect("p"))
            .expect("save");
        lib.save(&Preset::from_node("Wide", &SPEC, &stored).expect("p"))
            .expect("save");
        let listing = lib.list("test.smooth");
        assert_eq!(listing.entries.len(), 1);
        let radius = listing.entries[0].preset.params.get("radius");
        assert_eq!(radius, Some(&ParamValue::Float(5.0)));
    }

    #[test]
    fn broken_files_and_other_types_are_skipped_with_a_warning() {
        let dir = tempfile::tempdir().expect("tempdir");
        let lib = PresetLibrary::new(Some(dir.path().to_path_buf()));
        let type_dir = lib.type_dir("test.smooth").expect("dir");
        std::fs::create_dir_all(&type_dir).expect("mkdir");
        std::fs::write(type_dir.join("broken.tpreset.json"), "{").expect("write");
        let mut other = Preset::from_node("Other", &SPEC, &Params::new()).expect("p");
        other.type_id = "test.other".into();
        std::fs::write(type_dir.join("other.tpreset.json"), other.to_json()).expect("write");
        std::fs::write(type_dir.join("notes.txt"), "not a preset").expect("write");
        let listing = lib.list("test.smooth");
        assert!(listing.entries.is_empty());
        assert_eq!(listing.warnings.len(), 2);
    }

    #[test]
    fn built_in_presets_cannot_be_deleted_and_no_folder_cannot_save() {
        let lib = PresetLibrary::new(None);
        let listing = lib.list("basic.noise");
        assert_eq!(listing.of(PresetSource::BuiltIn).count(), 3);
        let entry = &listing.entries[0];
        assert_eq!(lib.delete(entry), Err(PresetError::BuiltIn));
        assert_eq!(lib.save(&entry.preset), Err(PresetError::NoFolder));
    }

    #[test]
    fn apply_is_one_step_that_sets_only_changed_values() {
        let preset = preset_of(
            Params::new()
                .with("radius", ParamValue::Float(60.0))
                .with("mode", ParamValue::Enum("soft".into())),
        );
        let plan = plan_apply(&SPEC, NODE, &Params::new(), &preset).expect("plan");
        assert_eq!(plan.tx.label, APPLY_LABEL);
        assert_eq!(
            set_params(&plan),
            [("radius".to_string(), Some(ParamValue::Float(60.0)))]
        );
        assert!(plan.skipped.is_empty() && plan.notice("Wide", "Test Smooth").is_none());
    }

    #[test]
    fn missing_ids_keep_their_value_and_values_are_clamped() {
        let preset = preset_of(Params::new().with("radius", ParamValue::Float(500.0)));
        let stored = Params::new().with("mode", ParamValue::Enum("hard".into()));
        let plan = plan_apply(&SPEC, NODE, &stored, &preset).expect("plan");
        assert_eq!(
            set_params(&plan),
            [("radius".to_string(), Some(ParamValue::Float(100.0)))]
        );
    }

    #[test]
    fn an_older_preset_with_a_removed_parameter_applies_with_a_notice() {
        let mut preset = preset_of(
            Params::new()
                .with("radius", ParamValue::Float(20.0))
                .with("strength", ParamValue::Float(0.5)),
        );
        preset.impl_version = 1;
        let plan = plan_apply(&SPEC, NODE, &Params::new(), &preset).expect("plan");
        assert_eq!(set_params(&plan).len(), 1);
        assert_eq!(plan.skipped, ["strength"]);
        assert!(plan.older);
        assert_eq!(
            plan.notice("Wide", "Test Smooth").as_deref(),
            Some(
                "\u{201c}Wide\u{201d} was saved by an older version of Test Smooth: \
                 1 parameter it no longer has was skipped (strength)."
            )
        );
    }

    #[test]
    fn values_of_the_wrong_kind_and_paint_values_are_skipped() {
        let preset = preset_of(
            Params::new()
                .with("mode", ParamValue::Enum("gone".into()))
                .with("strokes", ParamValue::Paint(None)),
        );
        let plan = plan_apply(&SPEC, NODE, &Params::new(), &preset).expect("plan");
        assert!(plan.tx.is_empty());
        assert_eq!(plan.skipped, ["mode", "strokes"]);
        let notice = plan.notice("Wide", "Test Smooth").expect("notice");
        assert!(notice.starts_with("2 parameters of"), "{notice}");
    }

    #[test]
    fn a_preset_of_another_type_is_refused() {
        let mut preset = preset_of(Params::new());
        preset.type_id = "test.other".into();
        assert!(matches!(
            plan_apply(&SPEC, NODE, &Params::new(), &preset),
            Err(PresetError::OtherType { .. })
        ));
    }

    #[test]
    fn the_user_folder_follows_xdg_data_home_then_home() {
        assert_eq!(
            user_root_from(Some("/d".into()), Some("/h".into())),
            Some(PathBuf::from("/d/terrane/presets"))
        );
        assert_eq!(
            user_root_from(Some("rel".into()), Some("/h".into())),
            Some(PathBuf::from("/h/.local/share/terrane/presets"))
        );
        assert_eq!(user_root_from(None, None), None);
        let _ = default_user_root();
    }

    #[test]
    fn only_plain_type_ids_name_a_folder() {
        let lib = PresetLibrary::new(Some("/p".into()));
        assert_eq!(
            lib.type_dir("basic.noise"),
            Some(PathBuf::from("/p/basic.noise"))
        );
        assert_eq!(lib.type_dir("../x"), None);
        assert_eq!(lib.type_dir("a/b"), None);
        assert_eq!(lib.type_dir(""), None);
        assert_eq!(PresetLibrary::new(None).type_dir("basic.noise"), None);
    }
}
