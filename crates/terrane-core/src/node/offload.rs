//! Offload of the Jacobi loops of a tile phase to a GPU kernel (plan 2.10, GP7; node contract
//! change log row 17). Module `terrane_core::node::offload`.
//!
//! Some tile phases mix steps that a GPU can run (Jacobi loops over a grid) with steps that stay
//! on the CPU (for example the droplet step of Hydraulic Erosion). A GPU kernel lives in another
//! crate and cannot call the pack's CPU code, so the pack runs its own tile phase and offers
//! each Jacobi loop to a [`TileOffload`]:
//!
//! - the node's CPU `eval` runs the tile phase with [`CpuOnly`]: every loop runs on the CPU and
//!   the result is the CPU reference;
//! - the node's GPU kernel gets the tile phase from the `prepare` state
//!   ([`crate::node::SimState::tile_phase`]) and runs it with its own `TileOffload`: the loops it
//!   knows run on the device, the rest of the work runs on the host in the evaluation pool
//!   ([`TileOffload::host`]).
//!
//! A loop is a [`JacobiJob`]: a name, a grid, constants and fixed inputs. The pack documents the
//! layout of the constants and inputs next to the CPU function of the loop; the kernel follows
//! it. The state (the values the loop updates) is changed in place.

use crate::error::NodeError;

/// One Jacobi loop of a tile phase.
#[derive(Clone, Copy, Debug)]
pub struct JacobiJob<'a> {
    /// Name of the loop, `<pack>.<loop>` (for example `erosion.incise`). A kernel runs only the
    /// loops it knows.
    pub id: &'static str,
    /// Cells across and up.
    pub w: usize,
    pub h: usize,
    /// Constants of the loop, in the layout of the loop's CPU function.
    pub consts: &'a [f32],
    /// Fixed inputs, each with `w * h` values per channel (channels interleaved).
    pub inputs: &'a [&'a [f32]],
    /// Steps of the loop.
    pub steps: u32,
}

impl JacobiJob<'_> {
    /// Cells of the grid.
    pub fn cells(&self) -> usize {
        self.w * self.h
    }
}

/// Runs the parts of a tile phase: host work, and Jacobi loops on a device where it can.
pub trait TileOffload {
    /// Runs host work `f` in the evaluation pool (the parallel helpers of `ops::par` use it).
    /// `f` must not read the evaluation context: it can run on another thread.
    fn host(&mut self, f: &mut (dyn FnMut() + Send));

    /// Runs `job` on `state` (`w * h` values) on the device. `Ok(true)`: done, `state` holds the
    /// result. `Ok(false)`: not offloaded, the caller runs the CPU loop (inside [`Self::host`]).
    fn jacobi(&mut self, job: &JacobiJob<'_>, state: &mut [f32]) -> Result<bool, NodeError>;
}

/// The CPU reference: host work runs in place (the node's `eval` already runs in the pool) and
/// no loop is offloaded.
#[derive(Clone, Copy, Debug, Default)]
pub struct CpuOnly;

impl TileOffload for CpuOnly {
    fn host(&mut self, f: &mut (dyn FnMut() + Send)) {
        f()
    }

    fn jacobi(&mut self, _job: &JacobiJob<'_>, _state: &mut [f32]) -> Result<bool, NodeError> {
        Ok(false)
    }
}

/// Runs `f` through [`TileOffload::host`] and returns its result.
pub fn on_host<T: Send>(
    off: &mut dyn TileOffload,
    f: impl FnOnce() -> Result<T, NodeError> + Send,
) -> Result<T, NodeError> {
    let mut f = Some(f);
    let mut out = None;
    off.host(&mut || {
        if let Some(f) = f.take() {
            out = Some(f());
        }
    });
    out.unwrap_or_else(|| {
        Err(NodeError::Failed(
            "tile phase: host work did not run".into(),
        ))
    })
}

/// Runs `job` on `state` through `off`, or `cpu` (inside [`TileOffload::host`]) when the job is
/// not offloaded. `cpu` returns the new state.
pub fn run_jacobi(
    off: &mut dyn TileOffload,
    job: &JacobiJob<'_>,
    state: &mut Vec<f32>,
    cpu: impl FnOnce(&[f32]) -> Result<Vec<f32>, NodeError> + Send,
) -> Result<(), NodeError> {
    if state.len() != job.cells() || job.inputs.iter().any(|i| i.len() % job.cells() != 0) {
        return Err(NodeError::Contract(format!(
            "{}: {} state values or an input of the wrong size for {} x {}",
            job.id,
            state.len(),
            job.w,
            job.h
        )));
    }
    if off.jacobi(job, state)? {
        return Ok(());
    }
    let cur: &[f32] = state;
    let next = on_host(off, || cpu(cur))?;
    *state = next;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An offload that doubles the state for the loop `t.double` and counts host calls.
    #[derive(Default)]
    struct Doubler {
        host_calls: u32,
    }

    impl TileOffload for Doubler {
        fn host(&mut self, f: &mut (dyn FnMut() + Send)) {
            self.host_calls += 1;
            f()
        }
        fn jacobi(&mut self, job: &JacobiJob<'_>, state: &mut [f32]) -> Result<bool, NodeError> {
            if job.id != "t.double" {
                return Ok(false);
            }
            state.iter_mut().for_each(|v| *v *= 2.0);
            Ok(true)
        }
    }

    fn job(id: &'static str) -> JacobiJob<'static> {
        JacobiJob {
            id,
            w: 2,
            h: 1,
            consts: &[],
            inputs: &[],
            steps: 1,
        }
    }

    #[test]
    fn known_loops_run_on_the_offload_and_others_on_the_cpu() {
        let mut off = Doubler::default();
        let mut s = vec![1.0, 2.0];
        run_jacobi(&mut off, &job("t.double"), &mut s, |_| unreachable!()).unwrap();
        assert_eq!(s, [2.0, 4.0]);
        assert_eq!(off.host_calls, 0);
        run_jacobi(&mut off, &job("t.other"), &mut s, |c| {
            Ok(c.iter().map(|v| v + 1.0).collect())
        })
        .unwrap();
        assert_eq!(s, [3.0, 5.0]);
        assert_eq!(off.host_calls, 1);
    }

    #[test]
    fn cpu_only_runs_everything_in_place() {
        let mut s = vec![1.0, 2.0];
        run_jacobi(&mut CpuOnly, &job("t.double"), &mut s, |c| {
            Ok(c.iter().map(|v| -v).collect())
        })
        .unwrap();
        assert_eq!(s, [-1.0, -2.0]);
        assert_eq!(on_host(&mut CpuOnly, || Ok(7)).unwrap(), 7);
    }

    #[test]
    fn wrong_sizes_are_contract_errors() {
        let mut s = vec![1.0];
        let r = run_jacobi(&mut CpuOnly, &job("t.x"), &mut s, |c| Ok(c.to_vec()));
        assert!(matches!(r, Err(NodeError::Contract(_))));
        let input = [1.0f32; 3];
        let inputs: [&[f32]; 1] = [&input];
        let j = JacobiJob {
            inputs: &inputs,
            ..job("t.x")
        };
        let mut s = vec![1.0, 2.0];
        let r = run_jacobi(&mut CpuOnly, &j, &mut s, |c| Ok(c.to_vec()));
        assert!(matches!(r, Err(NodeError::Contract(_))));
    }
}
