//! N07 goldens: Rock Masses and Gully Carve with default parameters, and Rock Masses followed
//! by Gully Carve; HL7: Branching Gullies with default parameters and a Pattern mask, on the Rolling test terrain over a 2,048 m world at 128 x 128 px (16 m
//! pixels), as field goldens (tolerance 1e-5 of the range) and hillshade PNG goldens (exact
//! bytes) in `tests/golden/`.
//!
//! Bless after an intended change of the result (and raise the node's `impl_version`):
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-rock --test golden`.

#![allow(clippy::unwrap_used)]

mod common;

use common::{engine, eval, rig, world};
use terrane_core::graph::{Edge, NodeDoc, PortRef};
use terrane_core::params::Params;
use terrane_pack_rock::{branching_gullies, gully, masses};
use terrane_testkit::fixtures::{MaskShape, Terrain};
use terrane_testkit::golden::Golden;
use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};

const RES: u32 = 128;
const TOL: f32 = 1e-5;

#[test]
fn rock_nodes_match_their_goldens() {
    let e = engine();
    let w = world(2048.0);
    let g = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    let r = w.grid_region(RES);
    let mut cases = Vec::new();
    let m = rig(
        "rock.rock_masses",
        &Params::defaults(masses::SPEC.params),
        Terrain::Rolling,
        None,
    );
    cases.push(("rock_masses", eval(&e, &m.doc, m.node, "height", r, &w)));
    let gc = rig(
        "rock.gully_carve",
        &Params::defaults(gully::SPEC.params),
        Terrain::Rolling,
        Some(MaskShape::Pattern),
    );
    cases.push(("gully_carve", eval(&e, &gc.doc, gc.node, "height", r, &w)));
    // Rock Masses -> Gully Carve
    let mut doc = m.doc.clone();
    let gn = doc.add_node(NodeDoc::new("rock.gully_carve"));
    doc.connect(Edge {
        from: PortRef::new(m.node, "height"),
        to: PortRef::new(gn, "height"),
        slot: 0,
    })
    .unwrap();
    cases.push(("outcrop", eval(&e, &doc, gn, "height", r, &w)));
    let bg = rig(
        "rock.branching_gullies",
        &Params::defaults(branching_gullies::SPEC.params),
        Terrain::Rolling,
        Some(MaskShape::Pattern),
    );
    cases.push((
        "branching_gullies",
        eval(&e, &bg.doc, bg.node, "height", r, &w),
    ));
    for (name, f) in cases {
        assert!(f.all_finite(), "{name}");
        g.check_field(name, &f, TOL).unwrap();
        let shade = hillshade(&f, ShadeOpts::default());
        let png = encode_png(f.region.w, f.region.h, 1, &shade).unwrap();
        g.check_bytes(&format!("{name}.hillshade.png"), &png)
            .unwrap();
    }
}
