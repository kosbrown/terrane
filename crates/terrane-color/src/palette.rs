//! Palette type and the `.tpal.json` format. Owner: E8.
//!
//! A [`Palette`] is a named gradient plus a list of swatches; swatches may carry a
//! [`SwatchRole`] that the natural mode of Palette Map (plan 3.17) uses to build its class ramps.
//!
//! File format (`*.tpal.json`, UTF-8 JSON):
//!
//! ```json
//! { "format": "terrane.palette", "version": 1,
//!   "palettes": [ { "id": "cur.alpine-dawn", "name": "Alpine dawn", "tags": ["alpine"],
//!                   "description": "", "source": "curated",
//!                   "swatches": [ { "name": "rock", "color": "#7d7a74", "role": "rock" } ],
//!                   "gradient": { "stops": [ { "pos": 0.0, "color": "#2a2622" } ] } } ] }
//! ```
//!
//! Colours are written as `#rrggbb[aa]` (sRGB) when that is exact, otherwise as a
//! `[r, g, b, a]` array of linear floats, so every colour round-trips bit for bit.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{ColorError, Result};
use crate::gradient::{Gradient, SIGNATURE_SAMPLES};
use crate::oklab::{Oklab, Rgba};

/// Value of the `format` field of a `.tpal.json` file.
pub const TPAL_FORMAT: &str = "terrane.palette";
/// Version written by this crate; files with a higher version are refused.
pub const TPAL_VERSION: u32 = 1;
/// File name suffix of palette files.
pub const TPAL_EXTENSION: &str = ".tpal.json";
/// Largest palette file read (64 MiB).
pub const TPAL_MAX_BYTES: u64 = 64 << 20;

/// Serde helpers for [`Rgba`]: hex string when 8-bit exact, else `[r, g, b, a]` linear.
pub mod color_serde {
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::oklab::Rgba;

    /// Serialise as `#rrggbb[aa]` when exact, else as a linear `[r, g, b, a]` array.
    pub fn serialize<S: Serializer>(c: &Rgba, s: S) -> Result<S::Ok, S::Error> {
        if c.is_srgb8_exact() {
            s.serialize_str(&c.to_hex())
        } else {
            serde::Serialize::serialize(&[c.r, c.g, c.b, c.a], s)
        }
    }

    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Repr {
        Hex(String),
        Arr(Vec<f32>),
    }

    /// Accept a hex string or an array of 3 or 4 linear floats.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Rgba, D::Error> {
        use serde::de::Error;
        match Repr::deserialize(d)? {
            Repr::Hex(h) => Rgba::from_hex(&h).map_err(D::Error::custom),
            Repr::Arr(v) => {
                let c = match v.as_slice() {
                    [r, g, b] => Rgba::new(*r, *g, *b, 1.0),
                    [r, g, b, a] => Rgba::new(*r, *g, *b, *a),
                    _ => return Err(D::Error::custom("colour array needs 3 or 4 numbers")),
                };
                if !c.is_finite() {
                    return Err(D::Error::custom("colour is not finite"));
                }
                Ok(c)
            }
        }
    }
}

/// Surface class a swatch stands for (the classes of Palette Map natural mode, plan 3.17).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwatchRole {
    /// Bare rock faces.
    Rock,
    /// Loose rock debris below faces.
    Scree,
    /// Bare soil.
    Soil,
    /// Grass, low shrubs.
    LowVegetation,
    /// Forest, dense shrubs.
    DenseVegetation,
    /// Deposited sediment, river beds.
    Sediment,
    /// Sand.
    Sand,
    /// Snow and ice.
    Snow,
}

impl SwatchRole {
    /// Every role, in a fixed order.
    pub const ALL: [SwatchRole; 8] = [
        SwatchRole::Rock,
        SwatchRole::Scree,
        SwatchRole::Soil,
        SwatchRole::LowVegetation,
        SwatchRole::DenseVegetation,
        SwatchRole::Sediment,
        SwatchRole::Sand,
        SwatchRole::Snow,
    ];

    /// Human label, sentence case.
    pub fn label(self) -> &'static str {
        match self {
            SwatchRole::Rock => "Rock",
            SwatchRole::Scree => "Scree",
            SwatchRole::Soil => "Soil",
            SwatchRole::LowVegetation => "Low vegetation",
            SwatchRole::DenseVegetation => "Dense vegetation",
            SwatchRole::Sediment => "Sediment",
            SwatchRole::Sand => "Sand",
            SwatchRole::Snow => "Snow",
        }
    }

    /// Index in [`SwatchRole::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }
}

/// One named colour of a palette.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Swatch {
    /// Optional display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Colour (linear RGBA).
    #[serde(with = "color_serde")]
    pub color: Rgba,
    /// Optional surface role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<SwatchRole>,
}

impl Swatch {
    /// An unnamed swatch without a role.
    pub fn new(color: Rgba) -> Self {
        Self {
            name: None,
            color,
            role: None,
        }
    }

    /// A swatch for `role`, named after it.
    pub fn with_role(color: Rgba, role: SwatchRole) -> Self {
        Self {
            name: Some(role.label().to_lowercase()),
            color,
            role: Some(role),
        }
    }
}

/// Where a palette came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaletteSource {
    /// Hand-written, shipped with Terrane (`assets/palettes/curated.json`).
    Curated,
    /// Procedural generator of this crate.
    Generated,
    /// Made or edited by the user.
    #[default]
    User,
    /// Extracted from an image (k-means or quantiles).
    Extracted,
}

/// A named gradient with swatches, tags and a description.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Palette {
    /// Unique id within a library (for example `cur.alpine-dawn`, `gen.tundra.basalt.03`).
    pub id: String,
    /// Display name.
    pub name: String,
    /// Lower-case tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Free text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Origin.
    #[serde(default)]
    pub source: PaletteSource,
    /// Swatches (may be empty).
    #[serde(default)]
    pub swatches: Vec<Swatch>,
    /// The ramp.
    pub gradient: Gradient,
}

impl Palette {
    /// A user palette with no tags and no swatches.
    pub fn new(id: impl Into<String>, name: impl Into<String>, gradient: Gradient) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            tags: Vec::new(),
            description: String::new(),
            source: PaletteSource::User,
            swatches: Vec::new(),
            gradient,
        }
    }

    /// Colour of the first swatch with `role`.
    pub fn role(&self, role: SwatchRole) -> Option<Rgba> {
        self.swatches
            .iter()
            .find(|s| s.role == Some(role))
            .map(|s| s.color)
    }

    /// True when the palette has `tag` (case-insensitive).
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|t| t.eq_ignore_ascii_case(tag))
    }

    /// Similarity signature: eight Oklab samples of the gradient (plan 3.21).
    pub fn signature(&self) -> [Oklab; SIGNATURE_SAMPLES] {
        self.gradient.signature()
    }

    /// Check the id (non-empty, no control characters, at most 200 bytes) and every swatch
    /// colour; lower-case and trim tags, drop empty and repeated ones.
    pub fn normalize(&mut self) -> Result<()> {
        let id = self.id.trim();
        if id.is_empty() || id.len() > 200 || id.chars().any(char::is_control) {
            return Err(ColorError::Invalid(format!("bad palette id '{}'", self.id)));
        }
        self.id = id.to_string();
        if self.swatches.iter().any(|s| !s.color.is_finite()) {
            return Err(ColorError::Invalid(format!(
                "palette '{}' has a non-finite swatch",
                self.id
            )));
        }
        let mut tags: Vec<String> = Vec::new();
        for t in &self.tags {
            let t = t.trim().to_lowercase();
            if !t.is_empty() && !tags.contains(&t) {
                tags.push(t);
            }
        }
        self.tags = tags;
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct TpalFile {
    format: String,
    version: u32,
    palettes: Vec<Palette>,
}

#[derive(Serialize)]
struct TpalFileRef<'a> {
    format: &'a str,
    version: u32,
    palettes: &'a [Palette],
}

/// Serialise palettes as a `.tpal.json` document (pretty-printed).
pub fn to_tpal_json(palettes: &[Palette]) -> Result<String> {
    let f = TpalFileRef {
        format: TPAL_FORMAT,
        version: TPAL_VERSION,
        palettes,
    };
    Ok(serde_json::to_string_pretty(&f)?)
}

/// Parse a `.tpal.json` document. Checks the format tag and version, normalises every
/// palette and refuses duplicate ids.
pub fn from_tpal_json(text: &str) -> Result<Vec<Palette>> {
    let f: TpalFile = serde_json::from_str(text)?;
    if f.format != TPAL_FORMAT {
        return Err(ColorError::Format(format!(
            "format is '{}', expected '{TPAL_FORMAT}'",
            f.format
        )));
    }
    if f.version == 0 || f.version > TPAL_VERSION {
        return Err(ColorError::Format(format!(
            "version {} is not supported (this build reads up to {TPAL_VERSION})",
            f.version
        )));
    }
    let mut out = f.palettes;
    let mut seen = std::collections::HashSet::new();
    for p in &mut out {
        p.normalize()?;
        if !seen.insert(p.id.clone()) {
            return Err(ColorError::DuplicateId(p.id.clone()));
        }
    }
    Ok(out)
}

/// Read a `.tpal.json` file.
pub fn read_tpal(path: &Path) -> Result<Vec<Palette>> {
    let io = |source| ColorError::Io {
        path: path.to_path_buf(),
        source,
    };
    let len = std::fs::metadata(path).map_err(io)?.len();
    if len > TPAL_MAX_BYTES {
        return Err(ColorError::Format(format!(
            "{} is larger than 64 MiB",
            path.display()
        )));
    }
    let text = std::fs::read_to_string(path).map_err(io)?;
    from_tpal_json(&text)
}

/// Write a `.tpal.json` file atomically (temporary file in the same folder, then rename).
pub fn write_tpal(path: &Path, palettes: &[Palette]) -> Result<()> {
    let io = |source| ColorError::Io {
        path: path.to_path_buf(),
        source,
    };
    let text = to_tpal_json(palettes)?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    std::fs::write(&tmp, text.as_bytes()).map_err(io)?;
    std::fs::rename(&tmp, path).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gradient::GradientStop;

    fn sample() -> Palette {
        let g = Gradient::new(vec![
            GradientStop::new(0.0, Rgba::from_hex("#2a2622").expect("hex")),
            GradientStop::new(0.4, Rgba::new(0.1, 0.2, 0.3, 0.75)),
            GradientStop::new(1.0, Rgba::from_hex("#f0f2f4").expect("hex")),
        ])
        .expect("ok");
        let mut p = Palette::new("test.one", "Test one", g);
        p.tags = vec![
            "Alpine".into(),
            " cold ".into(),
            "alpine".into(),
            String::new(),
        ];
        p.description = "a test".into();
        p.swatches = vec![
            Swatch::with_role(Rgba::from_hex("#7d7a74").expect("hex"), SwatchRole::Rock),
            Swatch::new(Rgba::new(0.5, 0.25, 0.125, 1.0)),
        ];
        p
    }

    #[test]
    fn roles_and_tags() {
        let mut p = sample();
        p.normalize().expect("ok");
        assert_eq!(p.tags, vec!["alpine", "cold"]);
        assert!(p.has_tag("ALPINE"));
        assert!(!p.has_tag("warm"));
        assert_eq!(
            p.role(SwatchRole::Rock),
            Some(Rgba::from_hex("#7d7a74").expect("hex"))
        );
        assert_eq!(p.role(SwatchRole::Snow), None);
        assert_eq!(SwatchRole::ALL.len(), 8);
        for (i, r) in SwatchRole::ALL.iter().enumerate() {
            assert_eq!(r.index(), i);
            assert!(!r.label().is_empty());
        }
        assert_eq!(p.signature().len(), 8);
        p.id = "  ".into();
        assert!(p.normalize().is_err());
    }

    #[test]
    fn tpal_round_trip_is_exact() {
        let mut p = sample();
        p.normalize().expect("ok");
        let json = to_tpal_json(std::slice::from_ref(&p)).expect("ser");
        assert!(json.contains("\"format\": \"terrane.palette\""));
        assert!(json.contains("\"role\": \"rock\""));
        let back = from_tpal_json(&json).expect("de");
        assert_eq!(back, vec![p]);
    }

    #[test]
    fn tpal_rejects_bad_files() {
        assert!(from_tpal_json("not json").is_err());
        assert!(from_tpal_json(r#"{"format":"other","version":1,"palettes":[]}"#).is_err());
        assert!(
            from_tpal_json(r#"{"format":"terrane.palette","version":2,"palettes":[]}"#).is_err()
        );
        assert!(
            from_tpal_json(r#"{"format":"terrane.palette","version":0,"palettes":[]}"#).is_err()
        );
        let g = r##"{"stops":[{"pos":0,"color":"#000"}]}"##;
        let dup = format!(
            r#"{{"format":"terrane.palette","version":1,"palettes":[{{"id":"a","name":"A","gradient":{g}}},{{"id":"a","name":"B","gradient":{g}}}]}}"#
        );
        assert!(matches!(
            from_tpal_json(&dup),
            Err(ColorError::DuplicateId(_))
        ));
        let bad_color = r##"{"format":"terrane.palette","version":1,"palettes":[{"id":"a","name":"A","gradient":{"stops":[{"pos":0,"color":[1,2]}]}}]}"##;
        assert!(from_tpal_json(bad_color).is_err());
        let ok = format!(
            r#"{{"format":"terrane.palette","version":1,"palettes":[{{"id":"a","name":"A","gradient":{g}}}]}}"#
        );
        let v = from_tpal_json(&ok).expect("ok");
        assert_eq!(v[0].source, PaletteSource::User);
        assert!(v[0].swatches.is_empty());
    }

    #[test]
    fn file_round_trip() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join(format!("x{TPAL_EXTENSION}"));
        let mut p = sample();
        p.normalize().expect("ok");
        write_tpal(&path, std::slice::from_ref(&p)).expect("write");
        assert_eq!(read_tpal(&path).expect("read"), vec![p]);
        assert!(matches!(
            read_tpal(&dir.path().join("missing.tpal.json")),
            Err(ColorError::Io { .. })
        ));
    }
}
