//! GPU kernels of the tile phase of `erosion.hydraulic_erosion` and `erosion.cut_deepen`
//! (pack erosion N11, plan 3.11 and 2.10, second set). Owner GP7.
//!
//! `prepare` (the stream-power solve at the simulation resolution S, with the drainage) always
//! runs on the CPU (the structure rule of plan 2.10): the flow mask, the flow direction and
//! every other output that comes from the drainage are the CPU's bits on every path. The
//! kernels compute the **tile phase** above S, where each level of the local pyramid runs
//! 8 Jacobi steps of guided incision, the droplet detail (Hydraulic Erosion) and 8 steps of
//! the relaxation (`terrane_pack_erosion::hydraulic`).
//!
//! Methods: the incision is the detachment-limited stream-power law (Howard, "A
//! detachment-limited model of drainage basin evolution", Water Resources Research 30(7), 1994)
//! with a frozen discharge; the relaxation is thermal weathering to a talus slope (Musgrave,
//! Kolb and Mace, "The synthesis and rendering of eroded fractal terrains", SIGGRAPH 1989), both
//! as Jacobi iterations (every cell reads the previous step only), which suit a GPU.
//!
//! # How the work is split
//!
//! The droplet step and the set-up of each level (the B-spline copies of the state, the
//! deposit detail, the bedrock floor, the carry between levels) are the pack's own code, and
//! this crate does not depend on packs. So the pack runs its own tile phase and offers the two
//! Jacobi loops to the kernel (`SimState::tile_phase`, `terrane_core::node::offload`, node
//! contract change log row 17):
//!
//! - **Incision** (`erosion.incise`) and **relaxation** (`erosion.relax`, with or without the
//!   bedrock floor) run on the GPU (`shaders/erosion_tile.wgsl`), one dispatch per step with
//!   ping-pong buffers and a checkpoint after every [`BATCH`] steps.
//! - **Host work** (level set-up, droplets, outputs) runs in the evaluation pool
//!   ([`GpuCtx::cpu`]), with the CPU's code, so it gives the CPU's bits for the same heights.
//! - Between the loops the heights go back to the host: one upload and one readback per loop.
//!
//! With HL23's Discharge and momentum the droplet step with the river maps is part of the host
//! work, the same as Independent droplets.
//!
//! # When the kernel does no GPU work
//!
//! - Refine levels that are not the final level of a request: [`TileKernel::supports`] is
//!   false (the CPU's result there is `input + change` on the world lattice).
//! - A final rung at or below S: the node's result is `input + change`; the kernel runs the
//!   pack's tile phase on the host without a loop to offload, bit-equal to the CPU.
//! - Incision 0 skips the incision loop (the CPU skips it too).
//!
//! # Tolerance (plan 2.10, Jacobi iterations; measured on lavapipe)
//!
//! The incision is f32 on both sides. The relaxation sums are f64 on the CPU and f32 here, and
//! the droplets that follow the incision walk on heights that can differ in the last bits. The
//! kernel spec uses the plan's target for Jacobi iterations: 1e-3 of the height range at most,
//! RMS 1e-4, outlier fraction 1e-4. Measured in `tests/erosion_tile_parity.rs` (see the
//! handoff note GP7).
//!
//! # Speed
//!
//! Not measured on a GPU (this machine has none). On lavapipe the kernel runs on the same CPU
//! cores; figures are in `docs/perf/gpu/m5-kernels.md` and are estimates. The "Auto after
//! benchmark" calibration keeps the node on the CPU where the kernel is slower.

use crate::invalid;
use terrane_core::ctx::{EvalCtx, LevelInfo, Quality};
use terrane_core::error::NodeError;
use terrane_core::field::FieldKind;
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    GpuBind, GpuBuf, GpuCaps, GpuCtx, GpuError, GpuKernel, GpuKernelSpec, GpuOutput, GpuTol,
    MIN_PX_FILTER, TolScale,
};
use terrane_core::gpu::wgsl;
use terrane_core::node::offload::{JacobiJob, TileOffload};
use terrane_core::params::Params;
use terrane_core::region::Region;

/// The WGSL of the kernel (joined after `COMMON`).
pub const EROSION_TILE_WGSL: &str = include_str!("../shaders/erosion_tile.wgsl");
/// Entry of the incision step.
pub const ENTRY_INCISE: &str = "incise";
/// Entry of the relaxation step.
pub const ENTRY_RELAX: &str = "relax";
/// Program ids (name the cached pipelines).
pub const PROGRAM_INCISE: &str = "erosion.tile.incise";
pub const PROGRAM_RELAX: &str = "erosion.tile.relax";
/// Loop names of the pack (`terrane_pack_erosion::incise::INCISE_LOOP`,
/// `terrane_pack_erosion::common::RELAX_LOOP`; a test keeps them equal).
pub const INCISE_LOOP: &str = "erosion.incise";
pub const RELAX_LOOP: &str = "erosion.relax";
/// Constants of the loops (the pack's `incise_consts` and `relax_consts`).
pub const INCISE_CONSTS: usize = 24;
pub const RELAX_CONSTS: usize = 17;
/// Steps sent to the GPU between two checkpoints.
pub const BATCH: u32 = 4;
/// Bytes of the uniform block (`TileUniforms` in the WGSL).
pub const UNIFORM_BYTES: usize = 16;

/// Tolerance of the plan's target for Jacobi iterations (plan 2.10).
pub const TILE_TOL: GpuTol = GpuTol {
    max_abs: 1e-3,
    rms: 1e-4,
    outlier_fraction: 1e-4,
};

const fn out(id: &'static str, scale: TolScale) -> GpuOutput {
    GpuOutput {
        id,
        scale,
        tol: TILE_TOL,
    }
}

static HYDRO_OUTPUTS: &[GpuOutput] = &[
    out("height", TolScale::HeightRange),
    // flow, flow_dir, sediment and soil_flow come from the prepare state: the CPU's bits
    out("flow", TolScale::One),
    out("flow_dir", TolScale::One),
    out("wear", TolScale::One),
    out("deposit", TolScale::One),
    out("sediment", TolScale::One),
    out("soil_flow", TolScale::One),
    // the masks input passed through, plus `wear`, `deposit` and `flow`
    out("masks", TolScale::One),
];

static CUT_OUTPUTS: &[GpuOutput] = &[
    out("height", TolScale::HeightRange),
    out("wear", TolScale::One),
    out("flow", TolScale::One),
    out("masks", TolScale::One),
];

/// The kernel spec of `erosion.hydraulic_erosion` (impl_version 2), kernel version 1. Six
/// scratch layers: two state buffers and three inputs (one of two channels).
pub static HYDRO_KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: HYDRO_OUTPUTS,
    min_px: MIN_PX_FILTER,
    scratch_layers: 6,
    ..GpuKernelSpec::new("erosion.hydraulic_erosion", 2, 1)
};

/// The kernel spec of `erosion.cut_deepen` (impl_version 2), kernel version 1.
pub static CUT_KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: CUT_OUTPUTS,
    min_px: MIN_PX_FILTER,
    scratch_layers: 6,
    ..GpuKernelSpec::new("erosion.cut_deepen", 2, 1)
};

/// The tile-phase kernel of one of the two nodes.
pub struct TileKernel {
    spec: &'static GpuKernelSpec,
}

/// The kernel of Hydraulic Erosion.
pub static HYDRO_KERNEL: TileKernel = TileKernel { spec: &HYDRO_KSPEC };
/// The kernel of Cut Deepen.
pub static CUT_KERNEL: TileKernel = TileKernel { spec: &CUT_KSPEC };

impl GpuKernel for TileKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        self.spec
    }

    /// False on refine levels that are not the final one (no loops there).
    fn supports(&self, _p: &Params, _q: Quality, l: LevelInfo, _c: &GpuCaps) -> bool {
        l.is_final
    }

    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let st = ctx
            .global_state()
            .ok_or_else(|| invalid(format!("{}: no prepare state", self.spec.type_id)))?;
        let mut off = GpuOffload::new(gx);
        let done =
            st.0.tile_phase(ctx, &mut off)
                .ok_or_else(|| invalid(format!("{}: no tile phase", self.spec.type_id)))?;
        off.finish(done)
    }
}

/// Uniform bytes of a grid of `w x h` cells.
pub fn uniforms(w: u32, h: u32) -> [u8; UNIFORM_BYTES] {
    let mut b = [0u8; UNIFORM_BYTES];
    for (c, v) in b.chunks_exact_mut(4).zip([w, h, 0, 0]) {
        c.copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// The offload of the GPU kernel: the two loops on the device, host work in the pool.
pub struct GpuOffload<'g> {
    gx: &'g mut dyn GpuCtx,
    /// The first GPU error; the tile phase gets a `NodeError` in its place.
    error: Option<GpuError>,
    /// Loops run on the device.
    loops: u32,
}

impl<'g> GpuOffload<'g> {
    pub fn new(gx: &'g mut dyn GpuCtx) -> Self {
        GpuOffload {
            gx,
            error: None,
            loops: 0,
        }
    }

    /// Loops the device ran so far.
    pub fn loops(&self) -> u32 {
        self.loops
    }

    /// The result of the tile phase as a GPU result: a GPU error that happened inside wins.
    pub fn finish(self, done: Result<(), NodeError>) -> Result<(), GpuError> {
        if let Some(e) = self.error {
            return Err(e);
        }
        done.map_err(|e| match e {
            NodeError::Cancelled => GpuError::Cancelled,
            e => invalid(format!("erosion tile phase: {e}")),
        })
    }

    fn keep(&mut self, e: GpuError) -> NodeError {
        let n = match e {
            GpuError::Cancelled => NodeError::Cancelled,
            ref e => NodeError::Failed(format!("GPU: {e}")),
        };
        self.error.get_or_insert(e);
        n
    }
}

impl TileOffload for GpuOffload<'_> {
    fn host(&mut self, f: &mut (dyn FnMut() + Send)) {
        self.gx.cpu(f);
    }

    fn jacobi(&mut self, job: &JacobiJob<'_>, state: &mut [f32]) -> Result<bool, NodeError> {
        if self.error.is_some() {
            return Err(NodeError::Failed("GPU: an earlier loop failed".into()));
        }
        let (program, entry) = match job.id {
            INCISE_LOOP => (PROGRAM_INCISE, ENTRY_INCISE),
            RELAX_LOOP => (PROGRAM_RELAX, ENTRY_RELAX),
            _ => return Ok(false),
        };
        match run_loop(self.gx, job, program, entry, state) {
            Ok(()) => {
                self.loops += 1;
                Ok(true)
            }
            Err(e) => Err(self.keep(e)),
        }
    }
}

/// Checks the constants and inputs of `job` against the layout of the WGSL.
fn check_job(job: &JacobiJob<'_>, state: &[f32]) -> Result<(), GpuError> {
    let n = job.cells();
    let (consts, inputs): (usize, &[usize]) = match job.id {
        INCISE_LOOP => (INCISE_CONSTS, &[1, 1, 2]),
        RELAX_LOOP => {
            let floor = job.consts.first().is_some_and(|f| *f > 0.5);
            (RELAX_CONSTS, if floor { &[1, 1] } else { &[1] })
        }
        id => return Err(invalid(format!("unknown loop `{id}`"))),
    };
    let sizes_ok = job.inputs.len() == inputs.len()
        && job.inputs.iter().zip(inputs).all(|(i, c)| i.len() == n * c);
    if n == 0 || state.len() != n || job.consts.len() != consts || !sizes_ok {
        return Err(invalid(format!(
            "{}: {} x {} grid with {} state values, {} constants and inputs of {:?} values",
            job.id,
            job.w,
            job.h,
            state.len(),
            job.consts.len(),
            job.inputs.iter().map(|i| i.len()).collect::<Vec<_>>()
        )));
    }
    if job.w > u32::MAX as usize || job.h > u32::MAX as usize {
        return Err(GpuError::Unsupported);
    }
    Ok(())
}

fn upload_f32(gx: &mut dyn GpuCtx, v: &[f32]) -> Result<GpuBuf, GpuError> {
    let words: Vec<u32> = v.iter().map(|x| x.to_bits()).collect();
    gx.upload_raw(&words)
}

/// `job.steps` steps of the loop's `entry` on the GPU from `state`; the result replaces it.
fn run_loop(
    gx: &mut dyn GpuCtx,
    job: &JacobiJob<'_>,
    program: &'static str,
    entry: &'static str,
    state: &mut [f32],
) -> Result<(), GpuError> {
    check_job(job, state)?;
    let (w, h) = (job.w as u32, job.h as u32);
    let consts = upload_f32(gx, job.consts)?;
    let mut ins = Vec::with_capacity(3);
    for i in 0..3 {
        ins.push(match job.inputs.get(i) {
            Some(v) => upload_f32(gx, v)?,
            None => gx.upload_raw(&[0])?,
        });
    }
    let mut cur = upload_f32(gx, state)?;
    let mut next = gx.alloc(w, h, 1)?;
    let prog = gx.program(program, &[wgsl::COMMON, EROSION_TILE_WGSL], entry)?;
    let u = uniforms(w, h);
    for step in 0..job.steps {
        let binds = [
            GpuBind::read(consts),
            GpuBind::read(ins[0]),
            GpuBind::read(ins[1]),
            GpuBind::read(ins[2]),
            GpuBind::read(cur),
            GpuBind::read_write(next),
        ];
        gx.dispatch_rows(prog, &binds, &u, [w, h])?;
        std::mem::swap(&mut cur, &mut next);
        if (step + 1) % BATCH == 0 || step + 1 == job.steps {
            gx.checkpoint()?;
        }
    }
    let f = gx.readback(cur, FieldKind::Scalar, Region::on_grid(1.0, 0, 0, w, h))?;
    state.copy_from_slice(f.data());
    Ok(())
}

/// Attaches the kernels of Hydraulic Erosion and Cut Deepen.
pub(crate) fn attach(reg: &mut GpuRegistry) {
    reg.attach(&HYDRO_KERNEL);
    reg.attach(&CUT_KERNEL);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::node::offload::{CpuOnly, run_jacobi};
    use terrane_pack_erosion::common;
    use terrane_pack_erosion::hydraulic as node;
    use terrane_pack_erosion::incise;

    #[test]
    fn specs_follow_the_nodes() {
        for (k, n) in [
            (&HYDRO_KSPEC, &node::HYDRO_SPEC),
            (&CUT_KSPEC, &node::CUT_SPEC),
        ] {
            assert!(k.problems().is_empty(), "{:?}", k.problems());
            assert_eq!(k.type_id, n.type_id);
            assert_eq!(k.for_impl_version, n.impl_version);
            let ids: Vec<&str> = n.outputs.iter().map(|o| o.id).collect();
            let kids: Vec<&str> = k.outputs.iter().map(|o| o.id).collect();
            for id in ids {
                assert!(kids.contains(&id), "{id}");
            }
        }
    }

    #[test]
    fn loop_names_and_layouts_are_the_packs() {
        assert_eq!(INCISE_LOOP, incise::INCISE_LOOP);
        assert_eq!(RELAX_LOOP, common::RELAX_LOOP);
        let g = terrane_pack_erosion::talus::Grid {
            w: 3,
            h: 2,
            px: 4.0,
        };
        assert_eq!(incise::incise_consts(g).len(), INCISE_CONSTS);
        assert_eq!(common::relax_consts(g, 0.7, 0.2, true).len(), RELAX_CONSTS);
        assert_eq!(common::relax_consts(g, 0.7, 0.2, false)[0], 0.0);
    }

    #[test]
    fn jobs_with_wrong_layouts_are_refused() {
        let consts = [0.0f32; RELAX_CONSTS];
        let a = [1.0f32; 4];
        let inputs: [&[f32]; 1] = [&a];
        let job = JacobiJob {
            id: RELAX_LOOP,
            w: 2,
            h: 2,
            consts: &consts,
            inputs: &inputs,
            steps: 1,
        };
        assert!(check_job(&job, &[0.0; 4]).is_ok());
        assert!(check_job(&job, &[0.0; 3]).is_err());
        let short = JacobiJob {
            consts: &consts[..3],
            ..job
        };
        assert!(check_job(&short, &[0.0; 4]).is_err());
        let incise = JacobiJob {
            id: INCISE_LOOP,
            ..job
        };
        assert!(check_job(&incise, &[0.0; 4]).is_err());
        let unknown = JacobiJob { id: "x.y", ..job };
        assert!(check_job(&unknown, &[0.0; 4]).is_err());
        // the CPU offload runs the loop itself
        let mut s = vec![1.0; 4];
        run_jacobi(&mut CpuOnly, &job, &mut s, |c| Ok(c.to_vec())).unwrap();
        assert_eq!(uniforms(3, 5)[..8], [3, 0, 0, 0, 5, 0, 0, 0]);
    }
}
