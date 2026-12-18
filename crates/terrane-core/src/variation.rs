//! variation::propose: terrain mutations for the Variations sheet (plan 3.x "Terrain mutations").
//!
//! Owner: E0b.
//!
//! `propose` returns a [`GraphPatch`] of `SetParam` ops: new seeds for every `Seed` parameter of
//! the selected nodes, plus jitter of the parameters that declare `mutation`. It is deterministic:
//! the same graph, selection, strength and `rng` give the same patch. Randomness comes from
//! `ops::hash` keyed by the node id, the parameter's position and `rng`.

use crate::graph::{GraphDoc, GraphOp, GraphPatch, NodeId};
use crate::ops::hash;
use crate::params::{ParamKind, ParamSpec, ParamValue, Params};
use crate::registry::Registry;

/// Salt for variation hashes.
const SALT: u32 = 0x7661_7269; // "vari"

/// Propose one variation.
/// - `selection`: nodes to vary; empty = every node.
/// - `strength`: 0..1 (0 = only new seeds, 1 = the full declared mutation).
/// - `rng`: the variation's seed (one per thumbnail).
///
/// The registry gives the parameter specs (this is the one argument the plan's signature lacks).
/// Nodes of unknown types are skipped.
pub fn propose(
    graph: &GraphDoc,
    reg: &Registry,
    selection: &[NodeId],
    strength: f32,
    rng: u64,
) -> GraphPatch {
    let strength = if strength.is_finite() {
        strength.clamp(0.0, 1.0)
    } else {
        0.0
    } as f64;
    let mut ops = Vec::new();
    for (id, node) in &graph.nodes {
        if !selection.is_empty() && !selection.contains(id) {
            continue;
        }
        let Some(spec) = reg.spec(&node.type_id) else {
            continue;
        };
        let Ok(params) = Params::normalize(spec.params, &node.params) else {
            continue;
        };
        for (k, ps) in spec.params.iter().enumerate() {
            let Some(cur) = params.get(ps.id) else {
                continue;
            };
            let word = |round: u32| hash::hash(rng, SALT, id.0 as i64, k as i64, round);
            if let Some(v) = mutate(ps, cur, strength, word)
                && &v != cur
            {
                ops.push(GraphOp::SetParam {
                    node: *id,
                    param: ps.id.to_string(),
                    value: Some(v),
                });
            }
        }
    }
    GraphPatch { ops }
}

/// One mutated value, or `None` to keep it. `word(i)` gives independent hash words.
fn mutate(
    ps: &ParamSpec,
    cur: &ParamValue,
    strength: f64,
    word: impl Fn(u32) -> u32,
) -> Option<ParamValue> {
    if let (ParamKind::Seed, ParamValue::Seed(_)) = (&ps.kind, cur) {
        return Some(ParamValue::Seed(((word(0) as u64) << 32) | word(1) as u64));
    }
    let draw = |i: u32| hash::to_signed(word(i)) as f64;
    let m = ps.mutation? as f64 * strength;
    if m <= 0.0 {
        return None;
    }
    Some(match (&ps.kind, cur) {
        (
            ParamKind::Float {
                min,
                max,
                soft_min,
                soft_max,
                ..
            },
            ParamValue::Float(x),
        ) => ParamValue::Float((x + draw(0) * m * (soft_max - soft_min)).clamp(*min, *max)),
        (ParamKind::Int { min, max, .. }, ParamValue::Int(x)) => {
            let span = (*max as f64 - *min as f64).min(1e15);
            ParamValue::Int(
                (*x as f64 + draw(0) * m * span)
                    .round()
                    .clamp(*min as f64, *max as f64) as i64,
            )
        }
        (ParamKind::Angle { .. }, ParamValue::Angle(a)) => {
            ParamValue::Angle(a + draw(0) * m * 180.0)
        }
        (ParamKind::Vec2 { .. }, ParamValue::Vec2(v)) => ParamValue::Vec2([
            v[0] + draw(0) * m * v[0].abs().max(1.0),
            v[1] + draw(1) * m * v[1].abs().max(1.0),
        ]),
        (ParamKind::Vec3 { .. }, ParamValue::Vec3(v)) => ParamValue::Vec3([
            v[0] + draw(0) * m * v[0].abs().max(1.0),
            v[1] + draw(1) * m * v[1].abs().max(1.0),
            v[2] + draw(2) * m * v[2].abs().max(1.0),
        ]),
        (ParamKind::Color { .. }, ParamValue::Color(c)) => {
            let j = |i: usize| (c[i] as f64 + draw(i as u32) * m).clamp(0.0, 1.0) as f32;
            ParamValue::Color([j(0), j(1), j(2), c[3]])
        }
        (ParamKind::Bool { .. }, ParamValue::Bool(b)) => {
            ParamValue::Bool(if draw(0).abs() < m * 0.5 { !b } else { *b })
        }
        (ParamKind::Enum { options, .. }, ParamValue::Enum(s)) => {
            if draw(0).abs() < m * 0.5 && !options.is_empty() {
                let i = (((draw(1) + 1.0) * 0.5) * options.len() as f64) as usize;
                ParamValue::Enum(options[i.min(options.len() - 1)].0.to_string())
            } else {
                ParamValue::Enum(s.clone())
            }
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::EvalCtx;
    use crate::data::PortKind;
    use crate::error::NodeError;
    use crate::graph::NodeDoc;
    use crate::node::Node;
    use crate::spec::{NodeSpec, OutputSpec};

    const OUTS: &[OutputSpec] = &[OutputSpec::new("out", "Out", PortKind::Height)];
    const OPTS: &[(&str, &str)] = &[("a", "A"), ("b", "B"), ("c", "C")];
    const P: &[ParamSpec] = &[
        ParamSpec::new("seed", "Seed", ParamKind::Seed),
        ParamSpec::float("scale", "Scale", 0.0, 100.0, 50.0).mutation(0.5),
        ParamSpec::float("fixed", "Fixed", 0.0, 100.0, 50.0),
        ParamSpec::new(
            "n",
            "N",
            ParamKind::Int {
                min: 0,
                max: 10,
                default: 5,
            },
        )
        .mutation(1.0),
        ParamSpec::new("ang", "Angle", ParamKind::Angle { default: 0.0 }).mutation(0.1),
        ParamSpec::new(
            "v2",
            "V2",
            ParamKind::Vec2 {
                default: [0.0, 10.0],
            },
        )
        .mutation(0.1),
        ParamSpec::new(
            "v3",
            "V3",
            ParamKind::Vec3 {
                default: [0.0, 10.0, -5.0],
            },
        )
        .mutation(0.1),
        ParamSpec::new(
            "col",
            "Col",
            ParamKind::Color {
                default: [0.5, 0.5, 0.5, 1.0],
            },
        )
        .mutation(0.2),
        ParamSpec::new("flag", "Flag", ParamKind::Bool { default: false }).mutation(2.0),
        ParamSpec::new(
            "mode",
            "Mode",
            ParamKind::Enum {
                options: OPTS,
                default: "a",
            },
        )
        .mutation(2.0),
        ParamSpec::new("text", "Text", ParamKind::Text).mutation(1.0),
    ];
    static SPEC: NodeSpec = NodeSpec {
        outputs: OUTS,
        params: P,
        ..NodeSpec::new("t.v", "V", "t")
    };
    struct N;
    impl Node for N {
        fn spec(&self) -> &'static NodeSpec {
            &SPEC
        }
        fn eval(&self, _ctx: &mut EvalCtx) -> Result<(), NodeError> {
            Ok(())
        }
    }

    fn setup() -> (GraphDoc, Registry) {
        let mut r = Registry::new();
        r.add(N);
        let mut g = GraphDoc::new();
        g.add_node(NodeDoc::new("t.v"));
        g.add_node(NodeDoc::new("t.v"));
        g.add_node(NodeDoc::new("t.unknown"));
        (g, r)
    }

    #[test]
    fn deterministic_and_selective() {
        let (g, r) = setup();
        let a = propose(&g, &r, &[], 0.5, 1);
        let b = propose(&g, &r, &[], 0.5, 1);
        assert_eq!(a, b);
        assert_ne!(a, propose(&g, &r, &[], 0.5, 2));
        let only = propose(&g, &r, &[NodeId(1)], 0.5, 1);
        assert!(only.ops.iter().all(|op| matches!(
            op,
            GraphOp::SetParam {
                node: NodeId(1),
                ..
            }
        )));
        assert!(!only.ops.is_empty());
    }

    #[test]
    fn zero_strength_changes_only_seeds() {
        let (g, r) = setup();
        let p = propose(&g, &r, &[], 0.0, 3);
        assert_eq!(p.ops.len(), 2);
        assert!(
            p.ops
                .iter()
                .all(|op| matches!(op, GraphOp::SetParam { param, .. } if param == "seed"))
        );
    }

    #[test]
    fn values_stay_in_range_and_apply() {
        let (mut g, r) = setup();
        for rng in 0..50 {
            let p = propose(&g, &r, &[], 1.0, rng);
            for op in &p.ops {
                let GraphOp::SetParam {
                    param,
                    value: Some(v),
                    ..
                } = op
                else {
                    panic!()
                };
                assert_ne!(param, "fixed");
                assert_ne!(param, "text");
                let spec = SPEC.param(param).unwrap();
                assert!(spec.check(v).is_ok());
                if let ParamValue::Float(x) = v {
                    assert!((0.0..=100.0).contains(x));
                    assert!((x - 50.0).abs() <= 50.0);
                }
                if let ParamValue::Int(x) = v {
                    assert!((0..=10).contains(x));
                }
                if let ParamValue::Color(c) = v {
                    assert!(c.iter().all(|x| (0.0..=1.0).contains(x)));
                    assert_eq!(c[3], 1.0);
                }
            }
            p.apply(&mut g).unwrap();
        }
        // Non-finite strength is treated as 0.
        let p = propose(&g, &r, &[], f32::NAN, 1);
        assert!(
            p.ops
                .iter()
                .all(|op| matches!(op, GraphOp::SetParam { param, .. } if param == "seed"))
        );
    }
}
