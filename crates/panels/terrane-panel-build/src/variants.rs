//! Seed variants in the Build tab (HL15; plan 11 "Change of 2026-12-20", review L15).
//! Owner: HL15.
//!
//! The Output section has a **Variants** field (1 ... [`MAX_VARIANTS`]). With more than one the
//! build child runs `terrane build ... --variants N`: the command builds N seed variants of the
//! document, each into its own folder `variant-01 ...` of the output folder with its outputs, its
//! manifest and a copy of the project with the variant's seeds, and writes a `manifest.json` in
//! the output folder that lists every variant's files (so the tab's file and manifest checks work
//! unchanged). Variant i sets every Seed parameter to a hash of its seed and i (`cmd::variants`
//! of the command), so the variants are the same on every run and machine.
//!
//! [`Variants`] is the field's value (kept for the session, not in the profile: the profile is
//! the build's settings, the variants are how many times it runs). [`VariantProgress`] reads the
//! command's `variant` lines (`{"event": "variant", "index": i, "count": n, "dir": ...,
//! "skipped": ...}`) for the run section's "Variant i of n" line and the probe.

use std::ffi::OsString;

use egui::Ui;
use serde_json::{Value, json};
use terrane_ui_kit::widgets::stepper_field::StepperField;

/// Label of the field (`docs/names.md`, row "Build tab seed variants", proposed).
pub const VARIANTS_LABEL: &str = "Variants";
/// Largest number of variants (the command's `--variants` limit, `cmd::variants::MAX_VARIANTS`
/// of `terrane-cli`, which this crate does not link).
pub const MAX_VARIANTS: u32 = 256;
/// Width of the field in points (three digits).
const FIELD_WIDTH: f32 = 56.0;

/// How many seed variants a build makes; 1 = a single build (no variant folders).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Variants {
    pub count: u32,
}

impl Default for Variants {
    fn default() -> Self {
        Self { count: 1 }
    }
}

impl Variants {
    /// More than one build, so the output goes into variant folders.
    pub fn is_on(&self) -> bool {
        self.count > 1
    }

    /// The build child's extra arguments: `--variants N` when on, else none.
    pub fn args(&self) -> Vec<OsString> {
        if self.is_on() {
            vec!["--variants".into(), self.count.to_string().into()]
        } else {
            Vec::new()
        }
    }

    /// The stepper of the field (the tab draws its label column).
    pub fn stepper(&mut self, ui: &mut Ui) {
        let mut v = f64::from(self.count);
        ui.add(
            StepperField::new(VARIANTS_LABEL, &mut v, 1.0..=f64::from(MAX_VARIANTS))
                .width(FIELD_WIDTH),
        );
        self.count = (v.round() as u32).clamp(1, MAX_VARIANTS);
    }

    /// The caption under the field.
    pub fn caption(&self) -> String {
        if self.is_on() {
            format!(
                "{} seed variants, one folder each (variant-01 ...) with a copy of the project. \
                 Time and disk are {} times the estimate.",
                self.count, self.count
            )
        } else {
            "One build. More than 1 builds seed variants into separate folders.".into()
        }
    }
}

/// Which variant a build is at, from the command's `variant` lines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VariantProgress {
    /// The variant that runs (1-based); 0 before the first `variant` line.
    pub index: u32,
    pub count: u32,
    /// Its folder in the output folder.
    pub dir: String,
    /// Variants taken from an earlier run (complete manifest of the same build) on a resume.
    pub skipped: u32,
}

impl VariantProgress {
    /// Fold one line of standard output; other lines are ignored.
    pub fn apply_line(&mut self, line: &str) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return;
        };
        if v.get("event").and_then(Value::as_str) != Some("variant") {
            return;
        }
        let num = |k: &str| {
            v.get(k)
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0)
        };
        self.index = num("index");
        self.count = num("count");
        self.dir = v
            .get("dir")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if v.get("skipped").and_then(Value::as_bool) == Some(true) {
            self.skipped += 1;
        }
    }

    /// "Variant 2 of 4 (variant-02)" once the command reported a variant.
    pub fn label(&self) -> Option<String> {
        (self.index > 0)
            .then(|| format!("Variant {} of {} ({}).", self.index, self.count, self.dir))
    }

    /// The probe value (`/panels/build/build/variant`).
    pub fn to_json(&self) -> Value {
        json!({
            "index": self.index,
            "count": self.count,
            "dir": self.dir,
            "skipped": self.skipped,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_variant_is_a_plain_build() {
        let v = Variants::default();
        assert!(!v.is_on());
        assert!(v.args().is_empty());
        let v = Variants { count: 3 };
        let args: Vec<String> = v
            .args()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["--variants", "3"]);
        assert!(v.caption().contains("3 seed variants"));
    }

    #[test]
    fn variant_lines_move_the_progress() {
        let mut p = VariantProgress::default();
        assert_eq!(p.label(), None);
        p.apply_line(r#"{"event":"tile","done":1}"#);
        p.apply_line("not json");
        assert_eq!(p, VariantProgress::default());
        p.apply_line(
            r#"{"event":"variant","index":1,"count":3,"dir":"variant-01","skipped":true}"#,
        );
        p.apply_line(
            r#"{"event":"variant","index":2,"count":3,"dir":"variant-02","skipped":false}"#,
        );
        assert_eq!(p.label().as_deref(), Some("Variant 2 of 3 (variant-02)."));
        assert_eq!(p.skipped, 1);
        assert_eq!(p.to_json()["index"], 2);
    }
}
