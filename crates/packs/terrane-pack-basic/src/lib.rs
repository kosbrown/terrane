//! Node pack `basic`: Noise, Constant, Field Math, Mask Blend, Remap, Clamp, Invert, Band Select, Convert, Blur, Output, Frequency Bands, Mask Morphology, Mask Regions, Switch, Wire Point, Send, Receive, Combine Masks.
//!
//! Owner: N01 (the whole crate). Packs depend only on terrane-core, terrane-color
//! and (datamaps, carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! | type_id | Label | Locality | Notes |
//! |---|---|---|---|
//! | `basic.noise` | Noise | Pointwise | fBm, ridged, billow, cellular; domain warp; GPU kernel GP3 |
//! | `basic.constant` | Constant | Pointwise | flat height and mask |
//! | `basic.field_math` | Field Math | Pointwise | two fields, maskable |
//! | `basic.mask_blend` | Mask Blend | Pointwise | lerp by mask |
//! | `basic.remap` | Remap | Pointwise | range + curve, maskable |
//! | `basic.clamp` | Clamp | Pointwise | smooth corners, maskable |
//! | `basic.invert` | Invert | Pointwise | maskable |
//! | `basic.band_select` | Band Select | Halo (1 px by slope) | height or slope band to mask |
//! | `basic.convert` | Convert | Pointwise | tag `convert` |
//! | `basic.blur` | Blur | Halo (3 sigma) | Gaussian, maskable; GPU kernel GP4a |
//! | `basic.output` | Output | Pointwise | tag `output`; export settings |
//! | `basic.frequency_bands` | Frequency Bands | Pull | band equalizer (HR2, M2.5) |
//! | `basic.mask_morphology` | Mask Morphology | Halo (radius steps) | grow, shrink, open, close, top-hats (HR3, M2.5) |
//! | `basic.mask_regions` | Mask Regions | Global {256, 1024, 2048} | areas by size, skeleton, centre distance (HR3, M2.5) |
//! | `basic.switch` | Switch | Pointwise | picks one input by index, no copy (HL14, M3) |
//! | `basic.wire_point` | Wire Point | Pointwise | a dot on a wire, skipped by evaluation (HL14, M3) |
//! | `basic.send` | Send | Pointwise | hidden link by channel name, skipped by evaluation (HL14, M3) |
//! | `basic.receive` | Receive | Pointwise | the other end of a Send (HL14, M3) |
//! | `basic.combine_masks` | Combine Masks | Pointwise | tag `combine`; many masks into one |
//!
//! The Noise and Blur nodes keep their parameter ids stable and raise `impl_version` on any
//! change of their result: GP3 and GP4a attach GPU kernels to them by type id and version.

pub mod band_select;
pub mod blur;
pub mod clamp;
pub mod combine_masks;
pub mod common;
pub mod constant;
pub mod convert;
pub mod dendritic;
pub mod field_math;
pub mod frequency_bands;
pub mod invert;
pub mod mask_blend;
pub mod mask_morphology;
pub mod mask_regions;
pub mod noise;
pub mod output;
pub mod remap;
pub mod send_receive;
pub mod switch;
pub mod wire_point;

use terrane_core::registry::Registry;

/// Number of nodes of this pack.
pub const NODE_COUNT: usize = 19;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(noise::Noise);
    r.add(constant::Constant);
    r.add(field_math::FieldMath);
    r.add(mask_blend::MaskBlend);
    r.add(remap::Remap);
    r.add(clamp::Clamp);
    r.add(invert::Invert);
    r.add(band_select::BandSelect);
    r.add(convert::Convert);
    r.add(blur::Blur);
    r.add(output::Output);
    r.add(frequency_bands::FrequencyBands);
    r.add(mask_morphology::MaskMorphology);
    r.add(mask_regions::MaskRegions);
    r.add(switch::Switch);
    r.add(wire_point::WirePoint);
    r.add(send_receive::Send);
    r.add(send_receive::Receive);
    r.add(combine_masks::CombineMasks);
}

#[cfg(test)]
mod tests {
    use super::register;
    use terrane_core::params::Params;
    use terrane_core::registry::Registry;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::check_pack;

    /// Plan 2.3: every node of this pack through the conformance harness (only its own nodes).
    #[test]
    fn check_pack_conformance() {
        check_pack(register, Tier::from_env()).assert_ok();
    }

    #[test]
    fn register_adds_every_node_with_docs_and_tags() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        assert_eq!(r.iter().count(), super::NODE_COUNT);
        for n in r.iter() {
            let s = n.spec();
            assert!(s.type_id.starts_with("basic."), "{}", s.type_id);
            assert!(!s.help.is_empty(), "{} has no help", s.type_id);
            for p in s.params {
                assert!(!p.help.is_empty(), "{}.{} has no help", s.type_id, p.id);
            }
            // every node evaluates its defaults without a parameter error
            let _ = Params::defaults(s.params);
        }
        let tagged = |t: &str| r.by_tag(t).map(|n| n.spec().type_id).collect::<Vec<_>>();
        assert_eq!(tagged("convert"), vec!["basic.convert"]);
        assert_eq!(tagged("output"), vec!["basic.output"]);
    }

    /// The labels and type ids approved in docs/names.md.
    #[test]
    fn names_match_the_approved_list() {
        let mut r = Registry::new();
        register(&mut r);
        let got: Vec<(&str, &str)> = r
            .iter()
            .map(|n| (n.spec().label, n.spec().type_id))
            .collect();
        for want in [
            ("Noise", "basic.noise"),
            ("Constant", "basic.constant"),
            ("Field Math", "basic.field_math"),
            ("Mask Blend", "basic.mask_blend"),
            ("Remap", "basic.remap"),
            ("Clamp", "basic.clamp"),
            ("Invert", "basic.invert"),
            ("Band Select", "basic.band_select"),
            ("Convert", "basic.convert"),
            ("Blur", "basic.blur"),
            ("Output", "basic.output"),
            // proposed 2026-12-20 (HR2), awaiting approval in docs/names.md
            ("Frequency Bands", "basic.frequency_bands"),
            // proposed 2026-12-20 (HR3), awaiting approval in docs/names.md
            ("Mask Morphology", "basic.mask_morphology"),
            ("Mask Regions", "basic.mask_regions"),
            // HL14 (M3), approved in docs/names.md
            ("Switch", "basic.switch"),
            ("Wire Point", "basic.wire_point"),
            ("Send", "basic.send"),
            ("Receive", "basic.receive"),
            // Terrane 1.1.3, approved in docs/names.md
            ("Combine Masks", "basic.combine_masks"),
        ] {
            assert!(got.contains(&want), "{want:?}");
        }
    }
}
