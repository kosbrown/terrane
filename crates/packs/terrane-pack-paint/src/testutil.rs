//! Test fixtures: stroke layers with every op and a bake, and copies of the two nodes that use
//! a fixed layer instead of their resource (the conformance harness never fills paint params).

#![allow(clippy::unwrap_used)]

use crate::{paint_mask, sketch_height};
use terrane_core::ctx::EvalCtx;
use terrane_core::error::NodeError;
use terrane_core::node::Node;
use terrane_core::paint::{PaintLayer, PaintOp, Stroke};
use terrane_core::spec::NodeSpec;

/// The default world is 16,384 m square from the origin.
fn s(op: PaintOp, pts: &[[f64; 2]], radius: f64, hardness: f32, value: f32) -> Stroke {
    Stroke::new(op, pts.to_vec(), radius)
        .hardness(hardness)
        .value(value)
}

/// A mask layer: two strokes baked at 64 m pixels, then one stroke of every op on top.
pub fn mask_layer() -> PaintLayer {
    let mut l = PaintLayer::new();
    l.push(s(
        PaintOp::Paint,
        &[[1500.0, 2000.0], [6000.0, 7000.0], [9000.0, 6500.0]],
        900.0,
        0.4,
        1.0,
    ))
    .unwrap();
    l.push(s(PaintOp::Paint, &[[12000.0, 3000.0]], 1800.0, 0.0, 0.7))
        .unwrap();
    l.flatten(64.0).unwrap();
    for st in [
        s(
            PaintOp::Paint,
            &[[2000.0, 12000.0], [8000.0, 14000.0], [14500.0, 11000.0]],
            700.0,
            0.6,
            1.0,
        ),
        s(
            PaintOp::Erase,
            &[[5000.0, 5000.0], [6500.0, 6200.0]],
            500.0,
            0.2,
            1.0,
        ),
        s(PaintOp::Add, &[[11000.0, 8000.0]], 2200.0, 0.1, 0.4),
        s(
            PaintOp::Subtract,
            &[[12000.0, 3000.0], [13000.0, 2000.0]],
            600.0,
            0.5,
            0.5,
        ),
        s(
            PaintOp::MaxWith,
            &[[3000.0, 9000.0], [7000.0, 9500.0]],
            800.0,
            0.3,
            0.8,
        ),
        s(
            PaintOp::MinWith,
            &[[9000.0, 11000.0], [10000.0, 15000.0]],
            900.0,
            0.0,
            0.2,
        ),
        s(PaintOp::FlattenTo, &[[14000.0, 14000.0]], 1200.0, 0.5, 0.5).opacity(0.7),
    ] {
        l.push(st).unwrap();
    }
    l
}

/// A height layer (metres): one baked Raise, then one stroke of every op on top.
pub fn height_layer() -> PaintLayer {
    let mut l = PaintLayer::new();
    l.push(s(PaintOp::Add, &[[4000.0, 4000.0]], 2500.0, 0.2, 500.0))
        .unwrap();
    l.flatten(64.0).unwrap();
    for st in [
        s(
            PaintOp::MaxWith,
            &[
                [1000.0, 12000.0],
                [5000.0, 13500.0],
                [9000.0, 12500.0],
                [13000.0, 14000.0],
            ],
            1400.0,
            0.0,
            900.0,
        ),
        s(
            PaintOp::Add,
            &[[11500.0, 5000.0], [12500.0, 8000.0]],
            2000.0,
            0.3,
            700.0,
        ),
        s(
            PaintOp::Subtract,
            &[[2000.0, 8000.0], [15000.0, 9000.0]],
            500.0,
            0.2,
            250.0,
        ),
        s(PaintOp::FlattenTo, &[[12000.0, 6000.0]], 900.0, 0.6, 300.0),
        s(PaintOp::Paint, &[[8000.0, 2000.0]], 1000.0, 0.4, 150.0),
        s(
            PaintOp::MinWith,
            &[[4000.0, 4000.0], [4500.0, 2000.0]],
            700.0,
            0.3,
            200.0,
        ),
        s(PaintOp::Erase, &[[6000.0, 13000.0]], 600.0, 0.5, 0.0).opacity(0.8),
    ] {
        l.push(st).unwrap();
    }
    l
}

pub const FIXED_MASK_SPEC: NodeSpec = NodeSpec {
    type_id: "paint.fixed_mask_test",
    tags: &[],
    actions: &[],
    ..paint_mask::SPEC_CONST
};
static FIXED_MASK: NodeSpec = FIXED_MASK_SPEC;

pub const FIXED_SKETCH_SPEC: NodeSpec = NodeSpec {
    type_id: "paint.fixed_sketch_test",
    ..sketch_height::SPEC_CONST
};
static FIXED_SKETCH: NodeSpec = FIXED_SKETCH_SPEC;

/// Paint Mask on [`mask_layer`].
pub struct FixedMask(pub PaintLayer);

impl FixedMask {
    pub fn new() -> Self {
        FixedMask(mask_layer())
    }
}

impl Node for FixedMask {
    fn spec(&self) -> &'static NodeSpec {
        &FIXED_MASK
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        paint_mask::eval_with(ctx, Some(&self.0))
    }
}

/// Sketch Height on [`height_layer`].
pub struct FixedSketch(pub PaintLayer);

impl FixedSketch {
    pub fn new() -> Self {
        FixedSketch(height_layer())
    }
}

impl Node for FixedSketch {
    fn spec(&self) -> &'static NodeSpec {
        &FIXED_SKETCH
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        sketch_height::eval_with(ctx, Some(&self.0))
    }
}
