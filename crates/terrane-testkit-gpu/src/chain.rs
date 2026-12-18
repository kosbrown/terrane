//! The second GPU node of rule 12's chain check ("a GPU node with a painted mask followed by a
//! GPU node"): a Pointwise node `out = in * 0.5` with a GPU kernel, one per field shape (one
//! channel, two channels, colour). Multiplying by 0.5 is exact in f32 on the CPU and in WGSL, so
//! the chain adds no difference of its own and the chain result is compared at the tolerance of
//! the node under test.
//!
//! Owner: GP1c. These nodes exist only in the test registry of rule 12.

use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    GpuBind, GpuCtx, GpuError, GpuKernel, GpuKernelSpec, GpuOutput, GpuTol, TolScale,
};
use terrane_core::gpu::wgsl;
use terrane_core::node::Node;
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, NodeSpec, OutputSpec};

/// Input and output port ids of the chain nodes.
pub const IN: &str = "in";
pub const OUT: &str = "out";

/// Type ids.
pub const SCALAR: &str = "testkit_gpu.half_scalar";
pub const VECTOR2: &str = "testkit_gpu.half_vector2";
pub const COLOR: &str = "testkit_gpu.half_color";

static SPEC_SCALAR: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new(IN, "In", PortKind::Scalar)],
    outputs: &[OutputSpec::new(OUT, "Out", PortKind::Scalar)],
    ..NodeSpec::new(SCALAR, "Half (rule 12 chain)", "testkit")
};
static SPEC_VECTOR2: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new(IN, "In", PortKind::Vector2)],
    outputs: &[OutputSpec::new(OUT, "Out", PortKind::Vector2)],
    ..NodeSpec::new(VECTOR2, "Half (rule 12 chain)", "testkit")
};
static SPEC_COLOR: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new(IN, "In", PortKind::Color)],
    outputs: &[OutputSpec::new(OUT, "Out", PortKind::Color)],
    ..NodeSpec::new(COLOR, "Half (rule 12 chain)", "testkit")
};

static KOUT: &[GpuOutput] = &[GpuOutput {
    id: OUT,
    scale: TolScale::One,
    tol: GpuTol::SMOOTH,
}];
static KSPEC_SCALAR: GpuKernelSpec = GpuKernelSpec {
    outputs: KOUT,
    min_px: 1,
    ..GpuKernelSpec::new(SCALAR, 1, 1)
};
static KSPEC_VECTOR2: GpuKernelSpec = GpuKernelSpec {
    outputs: KOUT,
    min_px: 1,
    ..GpuKernelSpec::new(VECTOR2, 1, 1)
};
static KSPEC_COLOR: GpuKernelSpec = GpuKernelSpec {
    outputs: KOUT,
    min_px: 1,
    ..GpuKernelSpec::new(COLOR, 1, 1)
};

/// `dst = src * 0.5` over `grid = [w * channels, h]`.
pub const HALF_WGSL: &str = r#"
@group(0) @binding(2) var<storage, read> src: array<f32>;
@group(0) @binding(3) var<storage, read_write> dst: array<f32>;

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let i = terrane_index(p, terrane_strip.grid.x, 1u, 0u);
    dst[i] = src[i] * 0.5;
}
"#;

/// A chain node: Pointwise `out = in * 0.5`.
pub struct Half {
    spec: &'static NodeSpec,
    kind: FieldKind,
}

/// The GPU kernel of a chain node.
pub struct HalfKernel {
    spec: &'static GpuKernelSpec,
    kind: FieldKind,
}

static HALF_SCALAR: HalfKernel = HalfKernel {
    spec: &KSPEC_SCALAR,
    kind: FieldKind::Scalar,
};
static HALF_VECTOR2: HalfKernel = HalfKernel {
    spec: &KSPEC_VECTOR2,
    kind: FieldKind::Vector2,
};
static HALF_COLOR: HalfKernel = HalfKernel {
    spec: &KSPEC_COLOR,
    kind: FieldKind::Color,
};

/// The chain node type that takes an output of `kind`: Height, Mask and Scalar go into the
/// one-channel node (implicit conversion to Scalar), Vector2 and Color into their own.
pub fn type_for(kind: PortKind) -> Option<&'static str> {
    match kind {
        PortKind::Height | PortKind::Mask | PortKind::Scalar => Some(SCALAR),
        PortKind::Vector2 => Some(VECTOR2),
        PortKind::Color => Some(COLOR),
        _ => None,
    }
}

/// Adds the three chain nodes to a registry.
pub fn register(r: &mut Registry) {
    r.add(Half {
        spec: &SPEC_SCALAR,
        kind: FieldKind::Scalar,
    });
    r.add(Half {
        spec: &SPEC_VECTOR2,
        kind: FieldKind::Vector2,
    });
    r.add(Half {
        spec: &SPEC_COLOR,
        kind: FieldKind::Color,
    });
}

/// Attaches the three chain kernels.
pub fn attach(k: &mut GpuRegistry) {
    k.attach(&HALF_SCALAR);
    k.attach(&HALF_VECTOR2);
    k.attach(&HALF_COLOR);
}

/// The input on the request region, with the output's kind and channel count.
fn input(ctx: &EvalCtx, kind: FieldKind) -> Result<Field, NodeError> {
    let r = ctx.region();
    let f = ctx
        .field(IN)
        .ok_or_else(|| NodeError::MissingInput(IN.into()))?;
    let c = f.crop(&r)?;
    if c.channels != kind.channels() {
        return Err(NodeError::Contract(format!(
            "input has {} channels, {} expected",
            c.channels,
            kind.channels()
        )));
    }
    Field::from_vec(kind, r, c.channels, c.data())
}

impl Node for Half {
    fn spec(&self) -> &'static NodeSpec {
        self.spec
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let mut f = input(ctx, self.kind)?;
        for v in f.data_mut() {
            *v *= 0.5;
        }
        ctx.set(OUT, f);
        Ok(())
    }
}

impl GpuKernel for HalfKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        self.spec
    }
    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let r = ctx.region();
        let f = input(ctx, self.kind).map_err(|e| GpuError::Validation(e.to_string()))?;
        let c = u32::from(self.kind.channels());
        let src = gx.upload(&f)?;
        let dst = gx.alloc(r.w, r.h, self.kind.channels())?;
        let p = gx.program(
            "testkit_gpu.half",
            &[wgsl::COMMON, wgsl::CELL, wgsl::HASH, HALF_WGSL],
            "main",
        )?;
        gx.dispatch_rows(
            p,
            &[GpuBind::read(src), GpuBind::read_write(dst)],
            &[],
            [r.w * c, r.h],
        )?;
        let out = gx.readback(dst, self.kind, r)?;
        ctx.set(OUT, out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::region::Region;

    #[test]
    fn type_for_every_field_kind() {
        assert_eq!(type_for(PortKind::Height), Some(SCALAR));
        assert_eq!(type_for(PortKind::Mask), Some(SCALAR));
        assert_eq!(type_for(PortKind::Scalar), Some(SCALAR));
        assert_eq!(type_for(PortKind::Vector2), Some(VECTOR2));
        assert_eq!(type_for(PortKind::Color), Some(COLOR));
        assert_eq!(type_for(PortKind::Path), None);
        assert_eq!(type_for(PortKind::Points), None);
        assert_eq!(type_for(PortKind::Masks), None);
    }

    #[test]
    fn register_and_attach_cleanly() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        assert_eq!(r.len(), 3);
        let mut k = GpuRegistry::for_nodes(&r);
        attach(&mut k);
        assert!(k.problems().is_empty(), "{:?}", k.problems());
        assert_eq!(k.len(), 3);
        assert!(k.stale().is_empty());
        for t in [SCALAR, VECTOR2, COLOR] {
            assert!(k.lookup(t).is_some());
        }
    }

    #[test]
    fn cpu_half_is_exact() {
        let r = Region::on_grid(1.0, 3, -5, 5, 4);
        for (spec, kind) in [
            (&SPEC_SCALAR, FieldKind::Scalar),
            (&SPEC_VECTOR2, FieldKind::Vector2),
            (&SPEC_COLOR, FieldKind::Color),
        ] {
            let inp = Field::from_fn(kind, r, |x, y, c| x as f32 * 3.25 - y as f32 + f32::from(c));
            let mut b = MemBackend::new(spec, r).input(IN, inp.clone());
            b.run(&Half { spec, kind }).unwrap();
            let out = b.output_field(OUT).unwrap();
            assert_eq!(out.region, r);
            for (o, i) in out.data().iter().zip(inp.data()) {
                assert_eq!(*o, *i * 0.5);
            }
        }
    }
}
