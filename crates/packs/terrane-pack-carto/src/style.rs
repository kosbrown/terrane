//! The five Map Sheet styles: Topographic, Hypsometric, Ink, Nautical, Blueprint.
//!
//! A style is a set of colours (written here as sRGB hex, used as linear RGB) and a few
//! weights: how strongly the elevation tint shows, how strongly the hillshade shows, whether the
//! tint is stepped in bands, and the colours of contours, water, sea, grid and text. The
//! Topographic colours live in `terrane_color::topographic`, shared with the viewport's
//! Topographic display mode.

use terrane_color::topographic as topo;
use terrane_color::{Gradient, GradientLut, Rgba};
use terrane_core::error::NodeError;

/// Option ids and labels of the style parameter (approved names, `docs/names.md`).
pub const STYLE_OPTIONS: &[(&str, &str)] = &[
    ("topographic", "Topographic"),
    ("hypsometric", "Hypsometric"),
    ("ink", "Ink"),
    ("nautical", "Nautical"),
    ("blueprint", "Blueprint"),
];

/// Entries of the tint tables.
pub const LUT_SIZE: usize = 256;

/// The resolved colours and weights of a style (linear RGB).
#[derive(Clone, Debug)]
pub struct Style {
    pub id: &'static str,
    /// Paper: the colour under everything, and the halo of text.
    pub paper: [f32; 3],
    /// Land tint by height (low to high).
    pub land: GradientLut,
    /// How much of the land tint shows over the paper (0 = plain paper).
    pub tint_mix: f32,
    /// Tint in bands between contours.
    pub stepped: bool,
    /// Sea by depth (shallow to deep).
    pub sea: GradientLut,
    /// Hillshade weight (times the Hillshade setting).
    pub relief: f32,
    pub contour: [f32; 3],
    pub contour_alpha: f32,
    pub index: [f32; 3],
    pub index_alpha: f32,
    /// Contours under the sea (depth lines).
    pub depth: [f32; 3],
    pub coast: [f32; 3],
    pub water: [f32; 3],
    pub water_line: [f32; 3],
    pub grid: [f32; 3],
    pub grid_alpha: f32,
    pub text: [f32; 3],
}

fn c(hex: u32) -> [f32; 3] {
    let r = Rgba::from_u32_rgb(hex);
    [r.r, r.g, r.b]
}

fn lut(hex: &[u32]) -> Result<GradientLut, NodeError> {
    let cols: Vec<Rgba> = hex.iter().map(|&h| Rgba::from_u32_rgb(h)).collect();
    let g = Gradient::from_colors_even(&cols).map_err(|e| NodeError::Failed(e.to_string()))?;
    Ok(g.lut(LUT_SIZE))
}

impl Style {
    /// The style with option id `id`.
    pub fn by_id(id: &str) -> Result<Style, NodeError> {
        Ok(match id {
            "topographic" => Style {
                id: "topographic",
                paper: c(topo::PAPER),
                land: lut(&topo::LAND)?,
                tint_mix: topo::TINT_MIX,
                stepped: false,
                sea: lut(&topo::SEA)?,
                relief: 1.0,
                contour: c(topo::CONTOUR),
                contour_alpha: topo::CONTOUR_ALPHA,
                index: c(topo::INDEX_CONTOUR),
                index_alpha: topo::INDEX_CONTOUR_ALPHA,
                depth: c(topo::DEPTH_CONTOUR),
                coast: c(topo::COAST),
                water: c(topo::WATER),
                water_line: c(topo::WATER_LINE),
                grid: c(topo::GRID),
                grid_alpha: 0.35,
                text: c(topo::TEXT),
            },
            "hypsometric" => Style {
                id: "hypsometric",
                paper: c(0xf6f4ee),
                land: lut(&[
                    0x4f9455, 0x95bf73, 0xe3da8e, 0xdba95e, 0xae7550, 0x8f7a6e, 0xf8f8f8,
                ])?,
                tint_mix: 1.0,
                stepped: true,
                sea: lut(&[0xa9d9f1, 0x5b97cc, 0x2a5a9a])?,
                relief: 1.0,
                contour: c(0x4a3520),
                contour_alpha: 0.3,
                index: c(0x3a2814),
                index_alpha: 0.55,
                depth: c(0x1f4f86),
                coast: c(0x1d4f8a),
                water: c(0x7fb8e3),
                water_line: c(0x1d4f8a),
                grid: c(0x202020),
                grid_alpha: 0.3,
                text: c(0x1c1c1c),
            },
            "ink" => Style {
                id: "ink",
                paper: c(0xffffff),
                land: lut(&[0xffffff, 0xffffff])?,
                tint_mix: 0.0,
                stepped: false,
                sea: lut(&[0xffffff, 0xffffff])?,
                relief: 0.55,
                contour: c(0x202020),
                contour_alpha: 0.85,
                index: c(0x000000),
                index_alpha: 1.0,
                depth: c(0x303030),
                coast: c(0x000000),
                water: c(0xe8eef4),
                water_line: c(0x000000),
                grid: c(0x000000),
                grid_alpha: 0.25,
                text: c(0x000000),
            },
            "nautical" => Style {
                id: "nautical",
                paper: c(0xf2e4b5),
                land: lut(&[0xf2e4b5, 0xf2e4b5])?,
                tint_mix: 0.0,
                stepped: false,
                sea: lut(&[0x9fcdf0, 0xcfe6f6, 0xffffff])?,
                relief: 0.4,
                contour: c(0xa88a5a),
                contour_alpha: 0.6,
                index: c(0x8a6a3a),
                index_alpha: 0.8,
                depth: c(0x3f74ad),
                coast: c(0x1a1a1a),
                water: c(0x9fcdf0),
                water_line: c(0x1a1a1a),
                grid: c(0x6a1a6a),
                grid_alpha: 0.55,
                text: c(0x1a1a40),
            },
            "blueprint" => Style {
                id: "blueprint",
                paper: c(0x1d4f91),
                land: lut(&[0x1d4f91, 0x1d4f91])?,
                tint_mix: 0.0,
                stepped: false,
                sea: lut(&[0x18457f, 0x123866])?,
                relief: 0.5,
                contour: c(0xdce8ff),
                contour_alpha: 0.5,
                index: c(0xffffff),
                index_alpha: 0.95,
                depth: c(0x9fbfef),
                coast: c(0xffffff),
                water: c(0x2a64aa),
                water_line: c(0xdce8ff),
                grid: c(0xaac4ee),
                grid_alpha: 0.45,
                text: c(0xffffff),
            },
            other => {
                return Err(NodeError::bad_param(
                    "style",
                    format!("unknown style `{other}`"),
                ));
            }
        })
    }
}

/// `#rrggbb` (sRGB) of a linear colour, for the SVG export.
pub fn hex(c: [f32; 3]) -> String {
    Rgba::rgb(c[0], c[1], c[2]).to_hex()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_style_resolves_with_colours_in_range() {
        for (id, _) in STYLE_OPTIONS {
            let s = Style::by_id(id).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert_eq!(s.id, *id);
            for col in [s.paper, s.contour, s.index, s.text, s.water, s.coast] {
                assert!(col.iter().all(|v| (0.0..=1.0).contains(v)), "{id}");
            }
            assert_eq!(s.land.len(), LUT_SIZE);
            assert!(hex(s.paper).starts_with('#'));
        }
        assert!(Style::by_id("nope").is_err());
    }

    #[test]
    fn styles_differ() {
        let ink = Style::by_id("ink").unwrap_or_else(|e| panic!("{e}"));
        let bp = Style::by_id("blueprint").unwrap_or_else(|e| panic!("{e}"));
        assert_ne!(ink.paper, bp.paper);
        assert_eq!(hex(ink.paper), "#ffffff");
    }
}
