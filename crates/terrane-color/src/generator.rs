//! Procedural palette generator (24 x 10 x 10). Owner: E8.
//!
//! The honest substitute for a palette set measured from real landscapes (plan 3.21): 24 biome
//! archetypes x 10 rock families x 10 variations = 2,400 palettes, generated deterministically
//! from hand-picked base colours. None is derived from real-landscape data.
//!
//! Each palette has eight role swatches ([`SwatchRole::ALL`]) and an elevation-style gradient
//! through them in an order set by the archetype's ramp. The rock family sets the rock and
//! scree colours and tints soil, sediment and sand (parent material). A variation shifts
//! lightness systematically and hue and chroma by a seeded amount. Every colour then meets
//! [`CONSTRAINTS`], is gamut-clipped and quantised to 8-bit sRGB.

use crate::error::{ColorError, Result};
use crate::gradient::{Gradient, GradientStop};
use crate::oklab::{Oklab, Oklch, Rgba, gamut_clip, oklab_to_rgba_clipped};
use crate::palette::{Palette, PaletteSource, Swatch, SwatchRole};
use crate::rng::{SplitMix64, hash3};

/// Number of biome archetypes.
pub const ARCHETYPE_COUNT: usize = 24;
/// Number of rock families.
pub const ROCK_FAMILY_COUNT: usize = 10;
/// Variations per archetype and rock family.
pub const VARIATION_COUNT: usize = 10;
/// Total number of generated palettes (2,400).
pub const GENERATED_COUNT: usize = ARCHETYPE_COUNT * ROCK_FAMILY_COUNT * VARIATION_COUNT;

/// Order and positions of the gradient stops of an archetype.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ramp {
    /// Valley sediment up through vegetation to rock and snow.
    Vegetated,
    /// Sand and soil, sparse vegetation, large rock band.
    Arid,
    /// Short vegetation band, early snow line.
    Frozen,
    /// Beach sand first, then vegetation, then rock.
    Coastal,
    /// Dark rock low down, vegetation on older slopes.
    Volcanic,
}

impl Ramp {
    /// The stops as (role, position).
    pub fn stops(self) -> &'static [(SwatchRole, f32)] {
        use SwatchRole::*;
        match self {
            Ramp::Vegetated => &[
                (Sediment, 0.0),
                (Sand, 0.08),
                (Soil, 0.18),
                (LowVegetation, 0.32),
                (DenseVegetation, 0.48),
                (Scree, 0.66),
                (Rock, 0.8),
                (Snow, 0.96),
            ],
            Ramp::Arid => &[
                (Sediment, 0.0),
                (Sand, 0.15),
                (Soil, 0.32),
                (LowVegetation, 0.42),
                (Scree, 0.58),
                (Rock, 0.78),
                (Snow, 0.98),
            ],
            Ramp::Frozen => &[
                (Sediment, 0.0),
                (Soil, 0.12),
                (LowVegetation, 0.24),
                (Scree, 0.42),
                (Rock, 0.6),
                (Snow, 0.78),
            ],
            Ramp::Coastal => &[
                (Sediment, 0.0),
                (Sand, 0.1),
                (LowVegetation, 0.28),
                (DenseVegetation, 0.45),
                (Soil, 0.6),
                (Scree, 0.72),
                (Rock, 0.85),
                (Snow, 0.98),
            ],
            Ramp::Volcanic => &[
                (Sediment, 0.0),
                (Sand, 0.1),
                (Scree, 0.25),
                (Rock, 0.42),
                (LowVegetation, 0.58),
                (DenseVegetation, 0.72),
                (Soil, 0.84),
                (Snow, 0.97),
            ],
        }
    }
}

/// A biome archetype: base colour per role (`0xRRGGBB` sRGB, in [`SwatchRole::ALL`] order).
#[derive(Clone, Copy, Debug)]
pub struct Archetype {
    /// Id fragment (`alpine-meadow`).
    pub id: &'static str,
    /// Display name.
    pub name: &'static str,
    /// Tags.
    pub tags: &'static [&'static str],
    /// Base colours: rock, scree, soil, low vegetation, dense vegetation, sediment, sand, snow.
    pub roles: [u32; 8],
    /// Gradient layout.
    pub ramp: Ramp,
}

/// A rock family: rock and scree base colours.
#[derive(Clone, Copy, Debug)]
pub struct RockFamily {
    /// Id fragment.
    pub id: &'static str,
    /// Display name (lower case, used inside palette names).
    pub name: &'static str,
    /// Tags.
    pub tags: &'static [&'static str],
    /// Rock face colour.
    pub rock: u32,
    /// Scree colour.
    pub scree: u32,
}

/// Lightness and chroma limits every generated colour meets (after quantisation, within
/// [`Constraints::tolerance`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constraints {
    /// Lowest Oklab lightness.
    pub l_min: f32,
    /// Highest Oklab lightness.
    pub l_max: f32,
    /// Highest Oklch chroma of any role.
    pub c_max: f32,
    /// Highest chroma of the snow role.
    pub c_max_snow: f32,
    /// Lowest lightness of the snow role.
    pub l_min_snow: f32,
    /// Allowed overshoot from 8-bit quantisation.
    pub tolerance: f32,
}

/// The generator's constraints.
pub const CONSTRAINTS: Constraints = Constraints {
    l_min: 0.2,
    l_max: 0.97,
    c_max: 0.16,
    c_max_snow: 0.03,
    l_min_snow: 0.85,
    tolerance: 0.006,
};

macro_rules! arch {
    ($id:literal, $name:literal, [$($t:literal),*], [$($c:literal),*], $ramp:ident) => {
        Archetype { id: $id, name: $name, tags: &[$($t),*], roles: [$($c),*], ramp: Ramp::$ramp }
    };
}

/// The 24 biome archetypes. Role order: rock, scree, soil, low veg, dense veg, sediment, sand, snow.
pub const ARCHETYPES: [Archetype; ARCHETYPE_COUNT] = [
    arch!(
        "alpine-meadow",
        "Alpine meadow",
        ["alpine", "mountain", "green"],
        [
            0x7d7a74, 0x9a958c, 0x6b5a45, 0x7f9a4e, 0x3f5e32, 0x8a7f6a, 0xb8a988, 0xf2f4f7
        ],
        Vegetated
    ),
    arch!(
        "temperate-forest",
        "Temperate forest",
        ["forest", "temperate", "green"],
        [
            0x6f6b64, 0x8f8a80, 0x5a4632, 0x6d8c45, 0x2f4a2a, 0x7a6e58, 0xb5a483, 0xeef0f2
        ],
        Vegetated
    ),
    arch!(
        "boreal-taiga",
        "Boreal taiga",
        ["forest", "boreal", "cold"],
        [
            0x6a6c6a, 0x8a8b86, 0x4e4033, 0x5f7a4c, 0x25392b, 0x6e6858, 0xa99f84, 0xe9eef2
        ],
        Vegetated
    ),
    arch!(
        "tundra",
        "Tundra",
        ["tundra", "cold", "arctic"],
        [
            0x76746c, 0x98948a, 0x5f5446, 0x8c8f62, 0x56603d, 0x7c7766, 0xaca48c, 0xf0f3f6
        ],
        Frozen
    ),
    arch!(
        "glacier-valley",
        "Glacier valley",
        ["glacier", "ice", "cold"],
        [
            0x5e6166, 0x85888c, 0x5c5550, 0x7a8566, 0x4a5a45, 0x8a8e90, 0xb4b2aa, 0xe4eef6
        ],
        Frozen
    ),
    arch!(
        "sand-sea",
        "Sand sea",
        ["desert", "sand", "warm"],
        [
            0xa0765a, 0xc09a78, 0xb08a64, 0xa59a62, 0x6f7444, 0xc8ab84, 0xe0c494, 0xf3efe8
        ],
        Arid
    ),
    arch!(
        "stone-desert",
        "Stone desert",
        ["desert", "rocky", "warm"],
        [
            0x8a6e58, 0xa68d75, 0x9c7f63, 0x9a925e, 0x66683f, 0xb39d80, 0xcfb58e, 0xf1ede6
        ],
        Arid
    ),
    arch!(
        "savanna",
        "Savanna",
        ["grassland", "tropical", "warm"],
        [
            0x8c7560, 0xa89480, 0x8f5e3e, 0xb9a65a, 0x5e6e35, 0xa58e6c, 0xd2b98a, 0xf0ece4
        ],
        Vegetated
    ),
    arch!(
        "steppe",
        "Steppe",
        ["grassland", "dry", "temperate"],
        [
            0x85807a, 0xa29d92, 0x6e5c45, 0xa7a467, 0x6f7a45, 0x978a6e, 0xc6b48c, 0xeef0ee
        ],
        Vegetated
    ),
    arch!(
        "dry-scrub",
        "Dry scrub",
        ["scrub", "dry", "warm"],
        [
            0x9b9385, 0xb8b0a0, 0x8a5e40, 0x8c9358, 0x4e5d35, 0xa89878, 0xd6c39c, 0xf2f1ec
        ],
        Vegetated
    ),
    arch!(
        "rainforest",
        "Rainforest",
        ["forest", "tropical", "wet"],
        [
            0x5e5a52, 0x7e786c, 0x7a4a2e, 0x4f8a3a, 0x1f4a26, 0x6d5d45, 0xc2ad80, 0xeceeea
        ],
        Vegetated
    ),
    arch!(
        "lava-field",
        "Lava field",
        ["volcanic", "dark"],
        [
            0x3d3a3a, 0x5c5552, 0x4a3a32, 0x6f7a4a, 0x3a4c30, 0x5a514a, 0x6e6660, 0xecebea
        ],
        Volcanic
    ),
    arch!(
        "badlands",
        "Badlands",
        ["eroded", "dry", "banded"],
        [
            0x8c5a46, 0xa87a62, 0xb08868, 0x9a9466, 0x5f6a40, 0xc2a080, 0xd9bf98, 0xf1ece6
        ],
        Arid
    ),
    arch!(
        "salt-pan",
        "Salt pan",
        ["desert", "pale", "flat"],
        [
            0x9a958e, 0xb4aea4, 0xa09a8a, 0xa6a070, 0x6d7048, 0xd8d4ca, 0xe6e0d0, 0xf6f6f4
        ],
        Arid
    ),
    arch!(
        "coastal-dunes",
        "Coastal dunes",
        ["coast", "sand", "temperate"],
        [
            0x8c877e, 0xaaa59a, 0x7a6850, 0x8fa064, 0x4f6a3e, 0xa69a80, 0xe2d4b0, 0xf2f3f2
        ],
        Coastal
    ),
    arch!(
        "marshland",
        "Marshland",
        ["wetland", "wet", "green"],
        [
            0x6c6a62, 0x8a877c, 0x4a4232, 0x7d9550, 0x3d5a34, 0x5e5a48, 0xa89e80, 0xeceeee
        ],
        Coastal
    ),
    arch!(
        "upland-moor",
        "Upland moor",
        ["moor", "upland", "muted"],
        [
            0x6e6a66, 0x8e8a84, 0x4c3e34, 0x8a7d55, 0x4d5236, 0x6a604e, 0xa8997a, 0xeef0f2
        ],
        Vegetated
    ),
    arch!(
        "red-gorge",
        "Red gorge",
        ["canyon", "red", "warm"],
        [
            0xa05a3e, 0xbc7c5e, 0xa46e4e, 0x9a9360, 0x5c6a3e, 0xb88c6a, 0xd6a87e, 0xf2ece6
        ],
        Arid
    ),
    arch!(
        "karst-hills",
        "Karst hills",
        ["karst", "pale", "green"],
        [
            0xa8a69e, 0xc2bfb6, 0x7a5a42, 0x7f9a52, 0x3e5e34, 0x948a76, 0xc8bc9c, 0xf2f3f4
        ],
        Vegetated
    ),
    arch!(
        "table-mountain",
        "Table mountain",
        ["plateau", "red", "dry"],
        [
            0xb0644a, 0xc9866a, 0xb27a58, 0xa49a62, 0x66703f, 0xc49a74, 0xdcb48a, 0xf3ede6
        ],
        Arid
    ),
    arch!(
        "loess-plain",
        "Loess plain",
        ["plain", "ochre", "temperate"],
        [
            0x9e9484, 0xb8ae9c, 0xa08660, 0xa2a466, 0x667a40, 0xb8a684, 0xd2c29c, 0xf0efea
        ],
        Vegetated
    ),
    arch!(
        "polar-barren",
        "Polar barren",
        ["polar", "cold", "muted"],
        [
            0x6a6c70, 0x8e9094, 0x7a7268, 0x8a8c78, 0x5e6656, 0xa4a6a8, 0xc0bcb0, 0xf4f8fb
        ],
        Frozen
    ),
    arch!(
        "mist-forest",
        "Mist forest",
        ["forest", "wet", "tropical"],
        [
            0x5a5e5c, 0x7c807c, 0x4c3c2e, 0x5e8a5a, 0x1e4234, 0x5a5a4c, 0xa49c84, 0xe8eef0
        ],
        Vegetated
    ),
    arch!(
        "autumn-woods",
        "Autumn woods",
        ["forest", "autumn", "warm"],
        [
            0x6e6862, 0x8e887e, 0x5c4230, 0xa88a3e, 0x8a4a28, 0x7c6a54, 0xb8a684, 0xeeeeec
        ],
        Vegetated
    ),
];

macro_rules! rock {
    ($id:literal, $name:literal, [$($t:literal),*], $r:literal, $s:literal) => {
        RockFamily { id: $id, name: $name, tags: &[$($t),*], rock: $r, scree: $s }
    };
}

/// The 10 rock families.
pub const ROCK_FAMILIES: [RockFamily; ROCK_FAMILY_COUNT] = [
    rock!(
        "granite",
        "granite",
        ["igneous", "grey"],
        0x8a8580,
        0xa8a39c
    ),
    rock!("basalt", "basalt", ["igneous", "dark"], 0x45423f, 0x5e5b58),
    rock!(
        "limestone",
        "limestone",
        ["sedimentary", "pale"],
        0xb9b3a3,
        0xcfc9ba
    ),
    rock!(
        "red-sandstone",
        "red sandstone",
        ["sedimentary", "red"],
        0xa8634a,
        0xc08468
    ),
    rock!(
        "shale",
        "shale",
        ["sedimentary", "dark"],
        0x5e5a54,
        0x77726a
    ),
    rock!(
        "slate",
        "slate",
        ["metamorphic", "cool"],
        0x4c5258,
        0x6a7076
    ),
    rock!(
        "gneiss",
        "gneiss",
        ["metamorphic", "banded"],
        0x7c7068,
        0x9a8e84
    ),
    rock!(
        "quartzite",
        "quartzite",
        ["metamorphic", "pale"],
        0xc8bfb4,
        0xdcd4ca
    ),
    rock!(
        "ironstone",
        "ironstone",
        ["sedimentary", "rust"],
        0x7a4a34,
        0x96644a
    ),
    rock!("tuff", "tuff", ["volcanic", "ochre"], 0xa69a80, 0xbfb49a),
];

fn lab(hex: u32) -> Oklab {
    Rgba::from_u32_rgb(hex).to_oklab()
}

/// Margin kept inside [`CONSTRAINTS`] (Oklab L and C units) so that 8-bit quantisation of a
/// clamped colour stays inside the limits.
const QUANTISATION_MARGIN: f32 = 0.004;

/// (l_min, l_max, c_max) of a role, set [`QUANTISATION_MARGIN`] inside [`CONSTRAINTS`].
fn role_limits(role: SwatchRole) -> (f32, f32, f32) {
    let m = QUANTISATION_MARGIN;
    if role == SwatchRole::Snow {
        (
            CONSTRAINTS.l_min_snow + m,
            CONSTRAINTS.l_max - m,
            CONSTRAINTS.c_max_snow - m,
        )
    } else {
        (
            CONSTRAINTS.l_min + m,
            CONSTRAINTS.l_max - m,
            CONSTRAINTS.c_max - m,
        )
    }
}

/// Generated palette id for the given indices (`gen.<archetype>.<rock>.<01..10>`).
pub fn generated_id(archetype: usize, rock: usize, variation: usize) -> Option<String> {
    let a = ARCHETYPES.get(archetype)?;
    let r = ROCK_FAMILIES.get(rock)?;
    (variation < VARIATION_COUNT).then(|| palette_id(a, r, variation))
}

/// `gen.<archetype>.<rock>.<01..10>`; the variation is shown one-based.
fn palette_id(a: &Archetype, r: &RockFamily, variation: usize) -> String {
    format!("gen.{}.{}.{:02}", a.id, r.id, variation + 1)
}

// Tuning of the variations. Hand-picked by eye (no data source): large enough that the ten
// variations of one archetype and rock family look different, small enough that each stays
// recognisable as its archetype.

/// Middle of the variation index range 0..=9: variation 4.5 would have no lightness shift.
const VARIATION_MID: f32 = 4.5;
/// Largest Oklab L shift, of the first (-) and last (+) variation; the variations are spread
/// evenly between them.
const VARIATION_L_MAX: f32 = 0.045;
/// Largest seeded hue shift of a whole palette, degrees.
const HUE_JITTER_GLOBAL_DEG: f32 = 8.0;
/// Seeded chroma scale of a whole palette: `CHROMA_SCALE_MIN + CHROMA_SCALE_RANGE * u`, u in 0..1.
const CHROMA_SCALE_MIN: f32 = 0.85;
/// See [`CHROMA_SCALE_MIN`].
const CHROMA_SCALE_RANGE: f32 = 0.3;
/// Largest seeded Oklab L shift of one role colour.
const ROLE_L_JITTER: f32 = 0.025;
/// Largest seeded Oklab C shift of one role colour.
const ROLE_C_JITTER: f32 = 0.01;
/// Largest seeded hue shift of one role colour, degrees.
const ROLE_HUE_JITTER_DEG: f32 = 6.0;
/// Snow takes only this share of the lightness shifts, so it stays near white.
const SNOW_JITTER_SCALE: f32 = 0.3;

// Rock family mix weights (parent material). Hand-picked: rock and scree are mostly the
// family colour; soil, sediment and sand are mostly the archetype colour with a rock tint.

/// Share of the archetype's rock colour mixed into the family rock colour.
const ROCK_MIX_ROCK: f32 = 0.25;
/// Share of the archetype's scree colour mixed into the family scree colour.
const ROCK_MIX_SCREE: f32 = 0.3;
/// Share of the family rock colour mixed into soil and sediment.
const ROCK_MIX_SOIL: f32 = 0.2;
/// Share of the family scree colour mixed into sand.
const ROCK_MIX_SAND: f32 = 0.15;

/// Generate one palette. Errors when an index is out of range.
pub fn generate(archetype: usize, rock: usize, variation: usize) -> Result<Palette> {
    let (Some(a), Some(r), true) = (
        ARCHETYPES.get(archetype),
        ROCK_FAMILIES.get(rock),
        variation < VARIATION_COUNT,
    ) else {
        return Err(ColorError::Empty(format!(
            "no generated palette ({archetype}, {rock}, {variation}); ranges are \
             {ARCHETYPE_COUNT} x {ROCK_FAMILY_COUNT} x {VARIATION_COUNT}"
        )));
    };
    let mut rng = SplitMix64::new(hash3(archetype as u64, rock as u64, variation as u64));
    let colors = role_colors(a, r, variation, &mut rng);
    assemble_palette(a, r, variation, colors)
}

/// The eight role colours, in [`SwatchRole::ALL`] order: the archetype colours mixed with the
/// rock family, shifted by the variation (a systematic lightness step plus a seeded global
/// hue shift and chroma scale) and a seeded per-role jitter, clamped to the role limits,
/// gamut-clipped and quantised to 8-bit sRGB.
fn role_colors(a: &Archetype, r: &RockFamily, variation: usize, rng: &mut SplitMix64) -> [Rgba; 8] {
    let dl_global = (variation as f32 - VARIATION_MID) / VARIATION_MID * VARIATION_L_MAX;
    let dh_global = HUE_JITTER_GLOBAL_DEG * rng.signed() as f32;
    let c_scale = CHROMA_SCALE_MIN + CHROMA_SCALE_RANGE * rng.next_f64() as f32;
    let rock_rock = lab(r.rock);
    let rock_scree = lab(r.scree);
    let mut colors = [Rgba::BLACK; 8];
    for (k, role) in SwatchRole::ALL.iter().enumerate() {
        let base = lab(a.roles[k]);
        let mixed = match role {
            SwatchRole::Rock => rock_rock.lerp(base, ROCK_MIX_ROCK),
            SwatchRole::Scree => rock_scree.lerp(base, ROCK_MIX_SCREE),
            SwatchRole::Soil | SwatchRole::Sediment => base.lerp(rock_rock, ROCK_MIX_SOIL),
            SwatchRole::Sand => base.lerp(rock_scree, ROCK_MIX_SAND),
            _ => base,
        };
        let lch = mixed.to_oklch();
        let (l_min, l_max, c_max) = role_limits(*role);
        let dl = ROLE_L_JITTER * rng.signed() as f32;
        let dc = ROLE_C_JITTER * rng.signed() as f32;
        let dh = ROLE_HUE_JITTER_DEG * rng.signed() as f32;
        let snow_scale = if *role == SwatchRole::Snow {
            SNOW_JITTER_SCALE
        } else {
            1.0
        };
        let l = (lch.l + (dl_global + dl) * snow_scale).clamp(l_min, l_max);
        let c = (lch.c * c_scale + dc).clamp(0.0, c_max);
        let h = lch.h + dh_global + dh;
        let clipped = gamut_clip(Oklch::new(l, c, h).to_oklab());
        colors[k] = Rgba::from_srgb8(oklab_to_rgba_clipped(clipped, 1.0).to_srgb8());
    }
    colors
}

/// The palette of the role colours: the archetype's ramp as gradient, the id, name,
/// description and tags, and one swatch per role.
fn assemble_palette(
    a: &Archetype,
    r: &RockFamily,
    variation: usize,
    colors: [Rgba; 8],
) -> Result<Palette> {
    let stops: Vec<GradientStop> = a
        .ramp
        .stops()
        .iter()
        .map(|&(role, pos)| GradientStop::new(pos, colors[role.index()]))
        .collect();
    let gradient = Gradient::new(stops)?;
    let mut p = Palette::new(
        palette_id(a, r, variation),
        format!("{} on {} {}", a.name, r.name, variation + 1),
        gradient,
    );
    p.source = PaletteSource::Generated;
    p.description = format!(
        "Generated: {} archetype, {} rock family, variation {} of {VARIATION_COUNT}.",
        a.name.to_lowercase(),
        r.name,
        variation + 1
    );
    let mut tags = vec![
        "generated".to_string(),
        "terrain".to_string(),
        a.id.to_string(),
        r.id.to_string(),
    ];
    tags.extend(a.tags.iter().chain(r.tags).map(|t| t.to_string()));
    p.tags = tags;
    p.swatches = SwatchRole::ALL
        .iter()
        .map(|&role| Swatch::with_role(colors[role.index()], role))
        .collect();
    p.normalize()?;
    Ok(p)
}

/// All 2,400 palettes, ordered by archetype, then rock family, then variation.
pub fn generate_all() -> Vec<Palette> {
    let mut v = Vec::with_capacity(GENERATED_COUNT);
    for a in 0..ARCHETYPE_COUNT {
        for r in 0..ROCK_FAMILY_COUNT {
            for k in 0..VARIATION_COUNT {
                // indices are in range, so generation cannot fail
                if let Ok(p) = generate(a, r, k) {
                    v.push(p);
                }
            }
        }
    }
    v
}

/// True when every swatch and stop of `p` is in the sRGB gamut and meets [`CONSTRAINTS`]
/// (snow limits for the snow role) within the tolerance.
pub fn meets_constraints(p: &Palette) -> bool {
    let t = CONSTRAINTS.tolerance;
    let ok = |c: Rgba, snow: bool| {
        if !(c.is_finite() && [c.r, c.g, c.b].iter().all(|v| (0.0..=1.0).contains(v))) {
            return false;
        }
        let lch = c.to_oklab().to_oklch();
        let (l_min, c_max) = if snow {
            (CONSTRAINTS.l_min_snow, CONSTRAINTS.c_max_snow)
        } else {
            (CONSTRAINTS.l_min, CONSTRAINTS.c_max)
        };
        lch.l >= l_min - t && lch.l <= CONSTRAINTS.l_max + t && lch.c <= c_max + t
    };
    p.swatches
        .iter()
        .all(|s| ok(s.color, s.role == Some(SwatchRole::Snow)))
        && p.gradient
            .stops()
            .iter()
            .all(|s| p.swatches.iter().any(|w| w.color == s.color))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn tables_are_consistent() {
        let ids: HashSet<_> = ARCHETYPES.iter().map(|a| a.id).collect();
        assert_eq!(ids.len(), ARCHETYPE_COUNT);
        let rids: HashSet<_> = ROCK_FAMILIES.iter().map(|r| r.id).collect();
        assert_eq!(rids.len(), ROCK_FAMILY_COUNT);
        for ramp in [
            Ramp::Vegetated,
            Ramp::Arid,
            Ramp::Frozen,
            Ramp::Coastal,
            Ramp::Volcanic,
        ] {
            let s = ramp.stops();
            assert_eq!(s[0].1, 0.0);
            assert!(s.windows(2).all(|w| w[0].1 < w[1].1));
            let roles: HashSet<_> = s.iter().map(|x| x.0).collect();
            assert_eq!(roles.len(), s.len());
        }
        assert_eq!(GENERATED_COUNT, 2400);
    }

    #[test]
    fn deterministic_unique_and_within_constraints() {
        let a = generate_all();
        let b = generate_all();
        assert_eq!(a.len(), 2400);
        assert_eq!(a, b);
        let ids: HashSet<_> = a.iter().map(|p| p.id.clone()).collect();
        assert_eq!(ids.len(), 2400);
        let colours: HashSet<Vec<String>> = a
            .iter()
            .map(|p| p.swatches.iter().map(|s| s.color.to_hex()).collect())
            .collect();
        assert_eq!(colours.len(), 2400, "palettes with identical swatches");
        for p in &a {
            assert!(meets_constraints(p), "{} breaks the constraints", p.id);
            assert_eq!(p.swatches.len(), 8);
            assert!(p.swatches.iter().all(|s| s.color.is_srgb8_exact()));
            for role in SwatchRole::ALL {
                assert!(p.role(role).is_some());
            }
        }
    }

    #[test]
    fn single_generation_and_errors() {
        let p = generate(0, 1, 2).expect("ok");
        assert_eq!(p.id, "gen.alpine-meadow.basalt.03");
        assert_eq!(Some(p.id.clone()), generated_id(0, 1, 2));
        assert_eq!(p.name, "Alpine meadow on basalt 3");
        assert!(p.has_tag("generated") && p.has_tag("basalt") && p.has_tag("alpine"));
        assert_eq!(p, generate(0, 1, 2).expect("ok"));
        assert!(generate(24, 0, 0).is_err());
        assert!(generate(0, 10, 0).is_err());
        assert!(generate(0, 0, 10).is_err());
        assert!(generated_id(0, 0, 10).is_none());
        // variations differ in lightness systematically
        let dark = generate(3, 3, 0)
            .expect("ok")
            .role(SwatchRole::Soil)
            .expect("soil")
            .to_oklab()
            .l;
        let light = generate(3, 3, 9)
            .expect("ok")
            .role(SwatchRole::Soil)
            .expect("soil")
            .to_oklab()
            .l;
        assert!(light > dark + 0.03);
    }

    #[test]
    fn constraint_checker_rejects() {
        let mut p = generate(5, 5, 5).expect("ok");
        assert!(meets_constraints(&p));
        p.swatches[0].color = Rgba::from_hex("#ff0000").expect("hex");
        assert!(!meets_constraints(&p));
        let mut q = generate(5, 5, 5).expect("ok");
        q.swatches[7].color = Rgba::from_hex("#c0c0ff").expect("hex");
        assert!(!meets_constraints(&q));
    }
}
