//! Default display of data maps (plan 3.16): the gradient the viewport and the inspector
//! thumbnails use to show a standard output, unless the user picks another.
//!
//! The geological maps are the standard outputs of the simulation nodes (`sediment`,
//! `soil_flow`, `wear`, `deposit`, `debris`, `snow_depth`, `flow`, `flow_dir`); the maps of this
//! pack are listed too. Every gradient runs from 0 (left) to 1 (right) of the output's value
//! range (masks 0..1; depths and other values over their own minimum to maximum). Direction maps
//! (`flow_dir`) are shown with the hue of [`crate::direction_hue`] instead of a gradient.
//! Class maps (`class`: the class ids of Landform Classes and Map Clusters) are categorical:
//! every class id has its own fixed colour ([`CLASS_COLORS`]), so a class keeps its colour
//! whatever classes the map holds.
//!
//! ```
//! use terrane_pack_datamaps::display::{Display, display_for};
//! assert!(matches!(display_for("sediment"), Some(Display::Gradient(_))));
//! assert!(matches!(display_for("flow_dir"), Some(Display::DirectionHue)));
//! assert!(matches!(display_for("class"), Some(Display::Categories { .. })));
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
    /// A class map: class id `n` (1, 2, ...) takes colour `n - 1` of the list, cycling when
    /// there are more ids than colours; id 0, negative and non-finite values take `no_class`.
    Categories {
        colors: &'static [&'static str],
        no_class: &'static str,
    },
}

/// Colours of the class ids 1..10 (sRGB hex). For Landform Classes they follow its class order
/// (`crate::landform_classes::CLASSES`): Flat pale stone, Peak dark red, Ridge red, Shoulder
/// orange, Spur yellow, Slope light green, Hollow light blue, Footslope green, Valley blue,
/// Pit dark violet. Crests are warm, hollows and valleys cool, so the map reads at a glance.
pub const CLASS_COLORS: [&str; 10] = [
    "#d9d3c1", "#8c1c13", "#d1495b", "#f4a259", "#e9c46a", "#a7c957", "#5fa8d3", "#6a994e",
    "#1d4e89", "#3c1642",
];

/// Colour of a pixel without a class (id 0, negative or not finite).
pub const NO_CLASS_COLOR: &str = "#2a2a2c";

/// Colours of the rock kinds 1..6 of Mineral Deposits (sRGB hex): granite rose, old folded rock
/// violet, volcanic rock dark blue-grey, limestone blue, layered rock ochre, loose ground pale
/// yellow. The Map of that node uses the same colours.
pub const ROCK_COLORS: [&str; 6] = [
    "#d68480", "#947ca8", "#5c5c68", "#78aac8", "#ceb274", "#f0e8be",
];

/// Colour of a pixel without rock: water.
pub const ROCK_WATER_COLOR: &str = "#96bedc";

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
    "class",
    // Climate pack (N21b): the same stops as `terrane_nodes_climate::maps::stops`.
    "rainfall",
    "rain_mask",
    "precipitation",
    "snowfall",
    "snowfall_mask",
    "snow_water",
    "temperature",
    "wind_speed",
    "humidity",
    "cloud_cover",
    "pressure",
    // Resources pack.
    "rock_kind",
    "people_possible",
    "people_per_km2",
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
        // Climate pack (N21b; kept equal to `terrane_nodes_climate::maps::stops` by a test of
        // that crate). Rain: dry brown, grass green, wet blue, very wet deep blue.
        "rainfall" | "rain_mask" | "precipitation" => &[
            (0.0, "#5c4630"),
            (0.25, "#c9b26b"),
            (0.5, "#6aa84f"),
            (0.75, "#2f7fb8"),
            (1.0, "#1f2f7a"),
        ],
        // Snowfall: dark blue-grey to white.
        "snowfall" | "snowfall_mask" | "snow_water" => {
            &[(0.0, "#2b313a"), (0.5, "#8fb3d1"), (1.0, "#f7fbff")]
        }
        // Temperature: deep blue, light blue, pale, orange, red.
        "temperature" => &[
            (0.0, "#2c3e9e"),
            (0.3, "#7fb3d5"),
            (0.43, "#eeeeea"),
            (0.7, "#f2b35b"),
            (1.0, "#b8322a"),
        ],
        // Wind speed: still dark to sea green to pale yellow.
        "wind_speed" => &[
            (0.0, "#1d2330"),
            (0.4, "#4f7a8c"),
            (0.7, "#a8d5c2"),
            (1.0, "#f4f1d0"),
        ],
        // Humidity: dry tan to blue; cloud cover: sky blue to white; pressure: violet to amber.
        "humidity" => &[(0.0, "#8a6a3a"), (0.5, "#d8cfa8"), (1.0, "#1f5f8a")],
        "cloud_cover" => &[(0.0, "#2a5b8c"), (0.5, "#9fb3c4"), (1.0, "#f2f2f2")],
        "pressure" => &[(0.0, "#4b2a7a"), (0.5, "#d8d8d8"), (1.0, "#c9822b")],
        // Resources pack. People that the ground can feed: pale to dark pink.
        "people_possible" => &[(0.0, "#fbf0f5"), (0.5, "#e58ab5"), (1.0, "#be186e")],
        // People who live here: pale to dark brown.
        "people_per_km2" => &[(0.0, "#fbf3e6"), (0.5, "#c98a5e"), (1.0, "#782228")],
        _ => return None,
    })
}

/// The default display of an output id (`None` for ids without one, such as `height`).
pub fn display_for(output: &str) -> Option<Display> {
    match output {
        "flow_dir" => return Some(Display::DirectionHue),
        "class" => {
            return Some(Display::Categories {
                colors: &CLASS_COLORS,
                no_class: NO_CLASS_COLOR,
            });
        }
        "rock_kind" => {
            return Some(Display::Categories {
                colors: &ROCK_COLORS,
                no_class: ROCK_WATER_COLOR,
            });
        }
        _ => {}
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
        Display::Categories { colors, no_class } => {
            if f.kind == FieldKind::Color {
                return None;
            }
            let palette = category_palette(colors, no_class)?;
            Some(
                f.data()
                    .chunks(ch)
                    .flat_map(|c| palette.color_of(c[0]))
                    .collect(),
            )
        }
    }
}

/// The sRGB bytes of the class colours and of the no-class colour.
struct CategoryPalette {
    classes: Vec<[u8; 4]>,
    no_class: [u8; 4],
}

impl CategoryPalette {
    /// The colour of class id `value` (rounded to the nearest whole id).
    fn color_of(&self, value: f32) -> [u8; 4] {
        if !value.is_finite() || value < 0.5 {
            return self.no_class;
        }
        let index = (value.round() as usize - 1) % self.classes.len();
        self.classes[index]
    }
}

/// The palette of `colors`; `None` when the list is empty or a colour does not parse.
fn category_palette(colors: &[&str], no_class: &str) -> Option<CategoryPalette> {
    let to_srgb8 = |hex: &str| Rgba::from_hex(hex).ok().map(|c| c.to_srgb8());
    let classes = colors
        .iter()
        .map(|hex| to_srgb8(hex))
        .collect::<Option<Vec<_>>>()?;
    if classes.is_empty() {
        return None;
    }
    Some(CategoryPalette {
        classes,
        no_class: to_srgb8(no_class)?,
    })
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
            if !["flow_dir", "class", "rock_kind"].contains(o) {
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
    fn rock_kinds_have_their_own_colours_and_water_is_blue() {
        use terrane_core::region::Region;
        let mut f = Field::new(FieldKind::Scalar, Region::on_grid(1.0, 0, 0, 7, 1));
        for (i, v) in f.data_mut().iter_mut().enumerate() {
            *v = i as f32;
        }
        let px = display_rgba("rock_kind", &f).expect("categories");
        let want = [
            [150, 190, 220],
            [214, 132, 128],
            [148, 124, 168],
            [92, 92, 104],
            [120, 170, 200],
            [206, 178, 116],
            [240, 232, 190],
        ];
        for (got, want) in px.chunks(4).zip(want) {
            assert_eq!(&got[..3], want);
        }
        assert!(display_gradient("rock_kind").is_none());
    }

    #[test]
    fn class_maps_give_every_class_id_its_own_fixed_colour() {
        use terrane_core::region::Region;
        let ids = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
        let r = Region::on_grid(1.0, 0, 0, ids.len() as u32 + 4, 1);
        let mut f = Field::new(FieldKind::Scalar, r);
        let mut values = ids.to_vec();
        values.extend([0.0, f32::NAN, 11.0, 2.2]);
        f.data_mut().copy_from_slice(&values);
        let px = display_rgba("class", &f).expect("categories");
        let colour = |i: usize| px[i * 4..i * 4 + 4].to_vec();
        // ten distinct colours, each the listed one
        for (i, hex) in CLASS_COLORS.iter().enumerate() {
            let want = Rgba::from_hex(hex).expect("hex").to_srgb8();
            assert_eq!(colour(i), want.to_vec(), "class {}", i + 1);
            for j in 0..i {
                assert_ne!(colour(i), colour(j), "classes {} and {}", i + 1, j + 1);
            }
        }
        let none = Rgba::from_hex(NO_CLASS_COLOR)
            .expect("hex")
            .to_srgb8()
            .to_vec();
        assert_eq!(colour(10), none, "id 0 has no class");
        assert_eq!(colour(11), none, "NaN has no class");
        assert_eq!(colour(12), colour(0), "ids past the list cycle");
        assert_eq!(colour(13), colour(1), "ids round to the nearest whole id");
        // the colours do not depend on which ids the map holds
        let mut one = Field::new(FieldKind::Scalar, Region::on_grid(1.0, 0, 0, 1, 1));
        one.data_mut()[0] = 9.0;
        assert_eq!(display_rgba("class", &one).expect("one"), colour(8));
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
