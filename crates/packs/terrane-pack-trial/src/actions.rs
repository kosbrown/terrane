//! `trial.actions`: one action per `ActionResult` kind. The node itself passes `height` through
//! (zeros when nothing is connected).
//!
//! | Action | Result |
//! |---|---|
//! | `measure` | `ParamEdits`: `level` = mean input height |
//! | `add_source` | `GraphEdits`: adds a `trial.noise` node |
//! | `export_stats` | `FileWritten`: `trial-stats.txt` in the chosen folder |
//! | `trace` | `Paths`: closed outline of the pixels above `level` (their bounding box) |
//! | `palette` | `Palette`: a user palette from the `colors` gradient |
//! | `stamp` | `ResourceEdit`: a dab added to the `strokes` paint layer |
//! | `shade` | `Image`: a hillshade of the input in the viewport sun |

use glam::DVec2;
use std::path::PathBuf;
use terrane_core::ctx::{ActionCtx, EvalCtx};
use terrane_core::data::{PortKind, Resource};
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{GraphOp, GraphPatch, NodeDoc, NodeId};
use terrane_core::node::{ActionResult, Node, Palette, ParamEdit};
use terrane_core::ops::fmath;
use terrane_core::paint::{PaintLayer, PaintOp, Stroke};
use terrane_core::params::{ParamKind, ParamSpec, ParamValue};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::spec::{ActionNeeds, ActionSpec, InputSpec, NodeSpec, OutputSpec};

use crate::common::metres;

static PARAMS: &[ParamSpec] = &[
    metres(
        "level",
        "Level",
        (-10_000.0, 10_000.0),
        (0.0, 4000.0),
        1000.0,
    ),
    ParamSpec::new(
        "strokes",
        "Strokes",
        ParamKind::Paint {
            kind: FieldKind::Mask,
        },
    ),
    ParamSpec::new("colors", "Colours", ParamKind::Gradient),
];

const INPUTS_256: ActionNeeds = ActionNeeds {
    inputs_res: Some(256),
    viewport: false,
    out_dir: false,
};

static ACTIONS: &[ActionSpec] = &[
    ActionSpec {
        id: "measure",
        label: "Measure level",
        help: "Set Level to the mean input height.",
        needs: INPUTS_256,
    },
    ActionSpec {
        id: "add_source",
        label: "Add a source",
        help: "Add a Trial Noise node.",
        needs: ActionNeeds::NOTHING,
    },
    ActionSpec {
        id: "export_stats",
        label: "Export statistics",
        help: "Write the input statistics to a text file.",
        needs: ActionNeeds {
            inputs_res: Some(256),
            viewport: false,
            out_dir: true,
        },
    },
    ActionSpec {
        id: "trace",
        label: "Trace level",
        help: "Outline the area above Level.",
        needs: INPUTS_256,
    },
    ActionSpec {
        id: "palette",
        label: "Make palette",
        help: "Save the colours as a palette.",
        needs: ActionNeeds::NOTHING,
    },
    ActionSpec {
        id: "stamp",
        label: "Stamp",
        help: "Add a round dab to the strokes at the camera target.",
        needs: ActionNeeds {
            inputs_res: None,
            viewport: true,
            out_dir: false,
        },
    },
    ActionSpec {
        id: "shade",
        label: "Shaded image",
        help: "Render a hillshade of the input in the viewport sun.",
        needs: ActionNeeds {
            inputs_res: Some(256),
            viewport: true,
            out_dir: false,
        },
    },
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Trial actions: one action per result kind.",
    params: PARAMS,
    actions: ACTIONS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height).optional()],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    primary: Some(("height", "height")),
    ..NodeSpec::new("trial.actions", "Trial Actions", "trial")
};

/// Radius of a stamped dab in metres.
pub const STAMP_RADIUS_M: f64 = 200.0;
/// File name of `export_stats`.
pub const STATS_FILE: &str = "trial-stats.txt";

fn height<'a>(ctx: &'a ActionCtx) -> Result<&'a Field, NodeError> {
    ctx.field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))
}

/// Mean of channel 0 in f64 (row order).
pub fn mean(f: &Field) -> f64 {
    let n = f.data().len().max(1) as f64;
    f.data().iter().map(|v| *v as f64).sum::<f64>() / n
}

/// The closed outline of the bounding box of the pixels of `f` above `level`, if any.
pub fn trace(f: &Field, level: f32) -> PathSet {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0u32, 0u32);
    for y in 0..f.h() {
        for (x, v) in f.row(y).iter().enumerate() {
            if *v > level {
                let x = x as u32;
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    if x0 > x1 {
        return PathSet::default();
    }
    let o = f.region.origin;
    let p = |x: u32, y: u32| Knot::at(o + DVec2::new(x as f64, y as f64) * f.region.px);
    PathSet {
        paths: vec![PathCurve {
            knots: vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)],
            closed: true,
            kind: CurveKind::Polyline,
        }],
    }
}

/// Lambert hillshade of `f` as linear grey RGBA, lit from azimuth/elevation in degrees.
pub fn shade(f: &Field, azimuth_deg: f32, elevation_deg: f32) -> Field {
    let (sa, ca) = fmath::sin_cos(fmath::to_radians(azimuth_deg));
    let (se, ce) = fmath::sin_cos(fmath::to_radians(elevation_deg));
    let light = [sa * ce, ca * ce, se];
    let px = f.region.px as f32;
    let mut out = Field::with_channels(FieldKind::Color, f.region, 4);
    for y in 0..f.h() {
        for x in 0..f.w() {
            let (xi, yi) = (x as i64, y as i64);
            let dx = (f.get_clamped(xi + 1, yi, 0) - f.get_clamped(xi - 1, yi, 0)) / (2.0 * px);
            let dy = (f.get_clamped(xi, yi + 1, 0) - f.get_clamped(xi, yi - 1, 0)) / (2.0 * px);
            let len = (dx * dx + dy * dy + 1.0).sqrt();
            let n = [-dx / len, -dy / len, 1.0 / len];
            let l = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]).max(0.0);
            for c in 0..3 {
                out.set(x, y, c, l);
            }
            out.set(x, y, 3, 1.0);
        }
    }
    out
}

/// The action node.
pub struct TrialActions;

impl Node for TrialActions {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let out = match ctx.field("height") {
            Some(h) => h.crop(&r)?,
            None => Field::new(FieldKind::Height, r),
        };
        ctx.set("height", out);
        Ok(())
    }

    fn run_action(&self, id: &str, ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
        ctx.cancelled()?;
        match id {
            "measure" => Ok(ActionResult::ParamEdits(vec![ParamEdit {
                param: "level".into(),
                value: ParamValue::Float(mean(height(ctx)?)),
            }])),
            "add_source" => Ok(ActionResult::GraphEdits(GraphPatch {
                ops: vec![GraphOp::AddNode {
                    id: NodeId(0),
                    node: NodeDoc::new(crate::noise::SPEC.type_id),
                }],
            })),
            "export_stats" => {
                let dir: PathBuf = ctx
                    .out_dir
                    .clone()
                    .ok_or_else(|| NodeError::Failed("no output folder chosen".into()))?;
                let h = height(ctx)?;
                let (lo, hi) = h.min_max(0).unwrap_or((0.0, 0.0));
                let text = format!(
                    "region {:?}\nmin {lo}\nmax {hi}\nmean {}\n",
                    h.region,
                    mean(h)
                );
                let path = dir.join(STATS_FILE);
                std::fs::write(&path, text).map_err(|e| NodeError::Io(e.to_string()))?;
                Ok(ActionResult::FileWritten(path))
            }
            "trace" => {
                let level = ctx.p().float32("level")?;
                Ok(ActionResult::Paths(trace(height(ctx)?, level)))
            }
            "palette" => {
                let g = ctx.p().gradient("colors")?.to_color_gradient()?;
                Ok(ActionResult::Palette(Palette::new(
                    "user.trial-actions",
                    "Trial actions",
                    g,
                )))
            }
            "stamp" => {
                let rid = ctx
                    .p()
                    .paint("strokes")?
                    .ok_or_else(|| NodeError::bad_param("strokes", "no paint layer"))?;
                let mut layer = match ctx.resource(rid) {
                    Some(r) => PaintLayer::from_resource(&r)?,
                    None => PaintLayer::new(),
                };
                let w = ctx.world();
                let centre = (w.rect.min + w.rect.max) * 0.5;
                let at = ctx
                    .view
                    .camera_target
                    .map(|t| [t[0], t[1]])
                    .unwrap_or([centre.x, centre.y]);
                layer.push(Stroke::dab(PaintOp::Paint, at, STAMP_RADIUS_M).hardness(0.5))?;
                let res: Resource = layer.to_resource()?;
                Ok(ActionResult::ResourceEdit(rid, res))
            }
            "shade" => {
                let (az, el) = (ctx.view.sun_azimuth_deg, ctx.view.sun_elevation_deg);
                Ok(ActionResult::Image(shade(height(ctx)?, az, el)))
            }
            other => Err(NodeError::Contract(format!("unknown action `{other}`"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::{MemBackend, ViewInfo};
    use terrane_core::data::ResourceId;
    use terrane_core::params::Params;
    use terrane_core::region::Region;

    fn backend(p: &Params) -> MemBackend {
        let r = Region::on_grid(64.0, 0, 0, 16, 16);
        let h = Field::from_fn(FieldKind::Height, r, |x, _, _| 100.0 * x as f32);
        MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .input("height", h)
    }

    #[test]
    fn every_result_kind_once() {
        let rid = ResourceId(7);
        let p = Params::defaults(PARAMS).with("strokes", ParamValue::Paint(Some(rid)));
        let dir = tempfile::tempdir().unwrap();
        let mut kinds = Vec::new();
        for a in ACTIONS {
            let mut b = backend(&p).resource(rid, PaintLayer::new().to_resource().unwrap());
            let view = ViewInfo {
                sun_azimuth_deg: 270.0,
                sun_elevation_deg: 45.0,
                camera_pos: None,
                camera_target: Some([500.0, 600.0, 0.0]),
            };
            let res = b
                .run_action(&TrialActions, a.id, view, Some(dir.path().to_path_buf()))
                .unwrap_or_else(|e| panic!("{}: {e}", a.id));
            let kind = match &res {
                ActionResult::ParamEdits(e) => {
                    assert_eq!(e[0].param, "level");
                    assert_eq!(e[0].value, ParamValue::Float(750.0));
                    "ParamEdits"
                }
                ActionResult::GraphEdits(g) => {
                    assert_eq!(g.ops.len(), 1);
                    "GraphEdits"
                }
                ActionResult::FileWritten(f) => {
                    let t = std::fs::read_to_string(f).unwrap();
                    assert!(t.contains("mean 750"));
                    "FileWritten"
                }
                ActionResult::Paths(ps) => {
                    // level 1000: columns 11..16 are above
                    let k = &ps.paths[0].knots;
                    assert_eq!(k[0].pos, DVec2::new(11.0 * 64.0, 0.0));
                    "Paths"
                }
                ActionResult::Palette(pal) => {
                    assert_eq!(pal.id, "user.trial-actions");
                    "Palette"
                }
                ActionResult::ResourceEdit(id, r) => {
                    assert_eq!(*id, rid);
                    let l = PaintLayer::from_resource(r).unwrap();
                    assert_eq!(l.len(), 1);
                    "ResourceEdit"
                }
                ActionResult::Image(f) => {
                    assert_eq!(f.channels, 4);
                    // lit from the west; the slope rises to the east, so it faces the sun
                    let flat = fmath::sin(fmath::to_radians(45.0));
                    assert!(f.get(5, 5, 0).unwrap() > flat);
                    "Image"
                }
            };
            kinds.push(kind);
        }
        kinds.sort();
        kinds.dedup();
        assert_eq!(kinds.len(), 7, "one action per ActionResult kind");
    }

    #[test]
    fn action_errors_are_node_errors() {
        let p = Params::defaults(PARAMS);
        let mut b = backend(&p);
        assert!(
            b.run_action(&TrialActions, "stamp", ViewInfo::default(), None)
                .is_err(),
            "no paint layer"
        );
        assert!(
            b.run_action(&TrialActions, "export_stats", ViewInfo::default(), None)
                .is_err(),
            "no folder"
        );
        assert!(
            b.run_action(&TrialActions, "nope", ViewInfo::default(), None)
                .is_err()
        );
        let mut empty = MemBackend::new(&SPEC, Region::on_grid(1.0, 0, 0, 2, 2));
        assert!(matches!(
            empty.run_action(&TrialActions, "measure", ViewInfo::default(), None),
            Err(NodeError::MissingInput(_))
        ));
    }

    #[test]
    fn trace_of_nothing_is_empty() {
        let f = Field::new(FieldKind::Height, Region::on_grid(1.0, 0, 0, 4, 4));
        assert!(trace(&f, 0.0).paths.is_empty());
    }
}
