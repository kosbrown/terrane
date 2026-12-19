//! Default display of data maps (plan 3.16): the gradient the viewport and the inspector
//! thumbnails use to show a standard output, unless the user picks another.
//!
//! The geological maps are the standard outputs of the simulation nodes (`sediment`,
//! `soil_flow`, `wear`, `deposit`, `debris`, `snow_depth`, `flow`, `flow_dir`); the maps of this
//! pack are listed too. Every gradient runs from 0 (left) to 1 (right) of the output's value
//! range (masks 0..1; depths and other values over their own minimum to maximum). Direction maps
//! (`flow_dir`) are shown with the hue of [`crate::direction_hue`] instead of a gradient.
//!
//! ```
//! use terrane_pack_datamaps::display::{Display, display_for};
//! assert!(matches!(display_for("sediment"), Some(Display::Gradient(_))));
//! assert!(matches!(display_for("flow_dir"), Some(Display::DirectionHue)));
//! assert!(display_for("height").is_none());
//! ```

use terrane_color::{Gradient, GradientStop, Rgba};
use terrane_core::field::{Field, FieldKind};

use crate::direction_hue::HueLut;

/// Entries of the lookup table [`display_rgba`] samples a gradient through.
pub const DISPLAY_LUT: usize = 1024;

/// How an output is shown by default.
#[derive(Clone, Debug, PartialEq)]
pub enum Display {
    /// Value 0..1 of the range through this gradient.
    Gradient(Gradient),
    /// A Vector2 map through [`crate::direction_hue::HueLut`].
    DirectionHue,
}

/// The output ids with a default display, in a fixed order.
pub const DISPLAY_OUTPUTS: &[&str] = &[
    "sediment",
    "soil_flow",
    "wear",
    "deposit",
    "debris",
    "snow_depth",
    "flow",
    "flow_dir",
    "slope",
    "curvature",
    "occlusion",
    "shadow",
    "exposure",
    "soil",
];

/// sRGB hex stops `(pos, "#rrggbb")` of each gradient.
fn stops(output: &str) -> Option<&'static [(f32, &'static str)]> {
    Some(match output {
        // Sediment flux: dark earth to pale sand.
        "sediment" => &[(0.0, "#2b2622"), (0.5, "#8a6f4e"), (1.0, "#e6d3a3")],
        // Soil moved down slope: dark to rich brown.
        "soil_flow" => &[(0.0, "#24201d"), (0.6, "#7a5233"), (1.0, "#c48a52")],
        // Wear (erosion): dark to rust red.
        "wear" => &[(0.0, "#201d1f"), (0.5, "#7d3b2a"), (1.0, "#e0703f")],
        // Deposit: dark to ochre.
        "deposit" => &[(0.0, "#1f2120"), (0.5, "#6e6236"), (1.0, "#d8bf62")],
        // Loose debris: dark to light grey stone.
        "debris" => &[(0.0, "#1c1c1e"), (1.0, "#b7b3ac")],
        // Snow depth: blue-grey to white.
        "snow_depth" => &[(0.0, "#26303b"), (0.4, "#7f9bb5"), (1.0, "#f7fbff")],
        // Flow (drainage): dark to water blue to bright cyan.
        "flow" => &[(0.0, "#15191f"), (0.5, "#1f5f9e"), (1.0, "#7fe3ff")],
        // Slope: green flats to yellow to red cliffs.
        "slope" => &[
            (0.0, "#2f6b3a"),
            (0.4, "#c9c14a"),
            (0.7, "#d9822b"),
            (1.0, "#b8322a"),
        ],
        // Curvature (0.5 straight): blue crests, white, red hollows.
        "curvature" => &[(0.0, "#2f5fb0"), (0.5, "#e8e8e8"), (1.0, "#b8322a")],
        // Sky visibility, shadow (lit), sun exposure: dark to light.
        "occlusion" | "shadow" => &[(0.0, "#101012"), (1.0, "#f2f2f0")],
        "exposure" => &[(0.0, "#1d1f3a"), (0.5, "#b0563c"), (1.0, "#ffe9a8")],
        // Soil cover: bare rock grey to soil brown.
        "soil" => &[(0.0, "#8d8c89"), (1.0, "#5a3f26")],
        _ => return None,
    })
}

/// The default display of an output id (`None` for ids without one, such as `height`).
pub fn display_for(output: &str) -> Option<Display> {
    if output == "flow_dir" {
        return Some(Display::DirectionHue);
    }
    display_gradient(output).map(Display::Gradient)
}

/// The default gradient of an output id (`None` for direction maps and unknown ids).
pub fn display_gradient(output: &str) -> Option<Gradient> {
    let s = stops(output)?;
    let st = s
        .iter()
        .map(|(p, hex)| Rgba::from_hex(hex).map(|c| GradientStop::new(*p, c)))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    Gradient::new(st).ok()
}

/// The colours of output `output` shown with its default display: RGBA8 (sRGB) per pixel of
/// `f`, row by row. A gradient spans 0..1 for a mask and the finite minimum to maximum of
/// channel 0 otherwise; a direction map (two channels) takes the hue of its bearing, faded to
/// grey toward zero length (full colour at the longest vector). Non-finite values show as the
/// low end (or grey). `None` when the output has no default display or `f` does not fit it.
pub fn display_rgba(output: &str, f: &Field) -> Option<Vec<u8>> {
    let ch = f.channels.max(1) as usize;
    match display_for(output)? {
        Display::Gradient(g) => {
            if f.kind == FieldKind::Color {
                return None;
            }
            let (lo, hi) = match f.kind {
                FieldKind::Mask => (0.0, 1.0),
                _ => finite_range(f.data().chunks(ch).map(|c| c[0])).unwrap_or((0.0, 1.0)),
            };
            let span = (hi - lo).max(1e-9);
            let lut = g.lut(DISPLAY_LUT);
            Some(
                f.data()
                    .chunks(ch)
                    .flat_map(|c| {
                        let t = (c[0] - lo) / span;
                        lut.sample(if t.is_finite() { t } else { 0.0 }).to_srgb8()
                    })
                    .collect(),
            )
        }
        Display::DirectionHue => {
            if ch < 2 {
                return None;
            }
            let len = |c: &[f32]| (c[0] * c[0] + c[1] * c[1]).sqrt();
            let full = finite_range(f.data().chunks(ch).map(len))
                .map_or(1.0, |(_, hi)| hi)
                .max(1e-9);
            let lut = HueLut::new();
            Some(
                f.data()
                    .chunks(ch)
                    .flat_map(|c| {
                        let [r, g, b] = lut.color(c[0], c[1], full, true);
                        Rgba::new(r, g, b, 1.0).to_srgb8()
                    })
                    .collect(),
            )
        }
    }
}

/// Minimum and maximum of the finite values.
fn finite_range(v: impl Iterator<Item = f32>) -> Option<(f32, f32)> {
    v.filter(|x| x.is_finite()).fold(None, |acc, x| match acc {
        None => Some((x, x)),
        Some((a, b)) => Some((a.min(x), b.max(x))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_output_has_a_display() {
        for o in DISPLAY_OUTPUTS {
            assert!(display_for(o).is_some(), "{o}");
            if *o != "flow_dir" {
                let g = display_gradient(o).expect("gradient");
                assert!(g.len() >= 2, "{o}");
                // Distinct ends.
                assert_ne!(g.sample(0.0), g.sample(1.0), "{o}");
            }
        }
        assert!(display_gradient("flow_dir").is_none());
        assert!(display_for("height").is_none());
        assert!(display_for("nope").is_none());
    }

    #[test]
    fn standard_outputs_are_covered() {
        // Plan 3.16: a default gradient for each geological standard output.
        for o in ["sediment", "soil_flow", "wear", "snow_depth", "flow_dir"] {
            assert!(DISPLAY_OUTPUTS.contains(&o), "{o}");
        }
    }

    #[test]
    fn display_rgba_follows_the_gradient_and_the_hue() {
        use terrane_core::region::Region;
        let r = Region::on_grid(1.0, 0, 0, 3, 1);
        let mut m = Field::new(FieldKind::Mask, r);
        m.data_mut().copy_from_slice(&[0.0, 1.0, f32::NAN]);
        let px = display_rgba("snow_depth", &m).expect("gradient");
        assert_eq!(px.len(), 3 * 4);
        let g = display_gradient("snow_depth").expect("g");
        assert_eq!(px[0..4], g.sample(0.0).to_srgb8());
        assert_eq!(px[4..8], g.sample(1.0).to_srgb8());
        assert_eq!(px[8..12], px[0..4], "NaN shows as the low end");
        // a scalar spans its own finite range
        let mut s = Field::new(FieldKind::Scalar, r);
        s.data_mut().copy_from_slice(&[10.0, 30.0, f32::INFINITY]);
        let px = display_rgba("sediment", &s).expect("gradient");
        let g = display_gradient("sediment").expect("g");
        assert_eq!(px[4..8], g.sample(1.0).to_srgb8());
        assert_eq!(px[0..4], g.sample(0.0).to_srgb8());
        // direction: hue of the bearing, grey at zero length
        let mut v = Field::with_channels(FieldKind::Vector2, r, 2);
        v.data_mut()
            .copy_from_slice(&[1.0, 0.0, 0.0, 0.0, -1.0, 0.0]);
        let px = display_rgba("flow_dir", &v).expect("hue");
        let lut = HueLut::new();
        let east = lut.color(1.0, 0.0, 1.0, true);
        assert_eq!(
            px[0..4],
            Rgba::new(east[0], east[1], east[2], 1.0).to_srgb8()
        );
        let grey = lut.grey();
        assert_eq!(
            px[4..8],
            Rgba::new(grey[0], grey[1], grey[2], 1.0).to_srgb8()
        );
        assert_ne!(px[0..4], px[8..12], "east and west differ");
        // no display, or a field that does not fit it
        assert!(display_rgba("height", &m).is_none());
        assert!(display_rgba("flow_dir", &m).is_none());
        let c = Field::with_channels(FieldKind::Color, r, 4);
        assert!(display_rgba("sediment", &c).is_none());
    }
}
