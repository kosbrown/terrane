//! Node pack `render` (N20, plan 3.20): light and pictures of the terrain.
//!
//! | Type id | Label | Locality | Outputs |
//! |---|---|---|---|
//! | `render.light_bake` | Light Bake | Halo (<= 256 px + bounces) + context field (far field) | `combined`, `direct`, `sky`, `bounce` (Color), `shadow`, `ao` (Mask), `normal` (Color) |
//! | `render.camera_view` | Camera View | Pointwise (pass-through); action Render | `height`, `color` |
//! | `render.relief_shade` | Relief Shade | Halo 1 px, maskable | `color` (Color), `shade` (Mask) |
//!
//! Both read the kernels of terrane-light (L1, L2): the texture-space bake and the CPU
//! ray-marcher. [`output`] writes render passes as 16-bit PNG and float EXR; `terrane render`
//! (terrane-cli) runs the Render action from the command line. User docs: `docs/nodes/render.md`.
//!
//! Owner: N20 (the whole crate). Packs depend only on terrane-core, terrane-color and (datamaps,
//! carto, render) terrane-light. Parallel loops use `ops::par` only.

pub mod camera;
pub mod camera_view;
pub mod common;
pub mod light;
pub mod light_bake;
pub mod output;
pub mod points;
pub mod relief_shade;

use terrane_core::registry::Registry;

/// Number of nodes in this pack.
pub const NODE_COUNT: usize = 3;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(light_bake::LightBake);
    r.add(camera_view::CameraView);
    r.add(relief_shade::ReliefShade);
}

#[cfg(test)]
mod tests {
    use super::register;
    use terrane_core::params::ParamKind;
    use terrane_core::registry::Registry;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::check_pack;

    /// Plan 2.3: every node of this pack through the conformance harness (only its own nodes).
    #[test]
    fn check_pack_conformance() {
        let report = check_pack(register, Tier::from_env());
        for n in &report.nodes {
            for a in &n.accuracy {
                println!(
                    "{} accuracy (3b vs full resolution): port {} context {} rel rms {:.5} rel max {:.5}",
                    n.type_id, a.port, a.context_res, a.rel_rms, a.rel_max
                );
            }
        }
        report.assert_ok();
    }

    #[test]
    fn registers_every_node_with_help_and_approved_labels() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        assert_eq!(r.iter().count(), super::NODE_COUNT);
        for s in r.iter() {
            let s = s.spec();
            assert!(s.type_id.starts_with("render."), "{}", s.type_id);
            assert!(!s.help.is_empty(), "{}", s.type_id);
            for p in s.params {
                assert!(!p.help.is_empty(), "{}.{}", s.type_id, p.id);
                if let ParamKind::Float { min, max, .. } = p.kind {
                    assert!(min < max);
                }
            }
            for a in s.actions {
                assert!(!a.help.is_empty());
            }
        }
        assert_eq!(
            r.spec("render.light_bake").map(|s| s.label),
            Some("Light Bake")
        );
        assert_eq!(
            r.spec("render.camera_view").map(|s| s.label),
            Some("Camera View")
        );
        assert_eq!(
            r.spec("render.relief_shade").map(|s| s.label),
            Some("Relief Shade")
        );
        let labels: Vec<_> = r
            .spec("render.camera_view")
            .map(|s| s.actions.iter().map(|a| a.label).collect())
            .unwrap_or_default();
        assert_eq!(labels, vec!["Render", "Use viewport sun"]);
    }
}
