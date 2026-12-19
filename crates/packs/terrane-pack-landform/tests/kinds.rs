//! N02: every Landform kind through the conformance harness (rules 1-11), with the kind fixed
//! (the `kind` enum of a test copy of the spec has that kind only, so every random parameter set
//! keeps it), and the conform path (declared low-resolution base region) on.
//!
//! `cargo test -p terrane-pack-landform --test kinds -- --nocapture` prints the reports;
//! `TERRANE_TIER=full` runs the full tier.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Instant;
use terrane_core::ctx::EvalCtx;
use terrane_core::error::NodeError;
use terrane_core::node::{InputPlan, Node};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::NodeSpec;
use terrane_core::world::WorldInfo;
use terrane_pack_landform::landform::{Landform, SPEC};
use terrane_pack_landform::shape::{KIND_OPTIONS, Kind};
use terrane_testkit::cfg::Tier;
use terrane_testkit::conformance::Checker;

/// The blend modes that use the conform low-pass.
const CONFORM_MODES: [(&str, &str); 4] = [
    ("replace", "Replace"),
    ("max", "Max"),
    ("smooth_max", "Smooth max"),
    ("min", "Min"),
];

/// The Landform with one kind (and, for the conform path, a fixed `conform` and the modes that
/// read the low-pass).
struct OneKind {
    spec: &'static NodeSpec,
}

impl OneKind {
    fn new(kind: Kind, conform: Option<f64>) -> Self {
        let i = kind as usize;
        let params: Vec<ParamSpec> = SPEC
            .params
            .iter()
            .map(|p| match (p.id, p.kind) {
                ("kind", ParamKind::Enum { .. }) => ParamSpec {
                    kind: ParamKind::Enum {
                        options: &KIND_OPTIONS[i..i + 1],
                        default: KIND_OPTIONS[i].0,
                    },
                    ..*p
                },
                // conform: a fixed value (soft range = hard range = the value), so every random
                // parameter set keeps the low-pass on
                (
                    "conform",
                    ParamKind::Float {
                        step, unit, log, ..
                    },
                ) if conform.is_some() => {
                    let c = conform.unwrap_or(0.0);
                    ParamSpec {
                        kind: ParamKind::Float {
                            min: c,
                            max: c,
                            soft_min: c,
                            soft_max: c,
                            default: c,
                            step,
                            unit,
                            log,
                        },
                        ..*p
                    }
                }
                // with conform on: only the modes that read the low-pass, Replace by default
                ("mode", ParamKind::Enum { .. }) if conform.is_some() => ParamSpec {
                    kind: ParamKind::Enum {
                        options: &CONFORM_MODES,
                        default: "replace",
                    },
                    ..*p
                },
                _ => *p,
            })
            .collect();
        let spec = NodeSpec {
            params: Box::leak(params.into_boxed_slice()),
            ..SPEC
        };
        Self {
            spec: Box::leak(Box::new(spec)),
        }
    }
}

impl Node for OneKind {
    fn spec(&self) -> &'static NodeSpec {
        self.spec
    }
    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        Landform.input_regions(p, out, w)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        Landform.eval(ctx)
    }
}

fn check(kind: Kind, conform: Option<f64>) {
    let node = Arc::new(OneKind::new(kind, conform));
    let t = Instant::now();
    let r = Checker::new(node.clone()).tier(Tier::from_env()).run();
    println!(
        "{} conform {conform:?}: {:.1} s\n{}",
        kind.label(),
        t.elapsed().as_secs_f64(),
        r.summary()
    );
    assert!(r.is_ok(), "{}", r.summary());
}

#[test]
fn every_kind_passes_every_rule() {
    for k in Kind::ALL {
        check(k, None);
    }
}

/// The conform path: a declared low-resolution base region (rule 3a tiles, rule 10 grown
/// region), Replace in parameter set 0 and the other modes that read the low-pass in the random
/// sets.
#[test]
fn the_conform_path_is_tile_invariant_for_every_kind() {
    for k in Kind::ALL {
        check(k, Some(0.75));
    }
}

#[test]
fn the_one_kind_wrapper_fixes_the_kind() {
    let n = OneKind::new(Kind::Gorge, Some(0.5));
    let kind = n.spec.params.iter().find(|p| p.id == "kind").unwrap();
    assert!(
        matches!(kind.kind, ParamKind::Enum { options, default: "gorge" } if options.len() == 1)
    );
    let mode = n.spec.params.iter().find(|p| p.id == "mode").unwrap();
    assert!(matches!(
        mode.kind,
        ParamKind::Enum {
            default: "replace",
            ..
        }
    ));
    assert!(n.spec.validate().is_ok(), "{:?}", n.spec.validate());
}
