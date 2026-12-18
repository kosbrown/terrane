//! `FaultyExecutor`: a [`GpuExecutor`] that wraps any other executor and injects a [`GpuError`]
//! at a chosen job and at a chosen point of that job (plan 2.10 "Testing without a GPU": fault
//! injection through a wrapping executor). It also counts what every job did on its
//! [`GpuCtx`] (uploads, dispatches, readbacks), which is how rule 12 asserts that a kernel really
//! ran on the GPU.
//!
//! Owner: GP1c.
//!
//! Jobs are numbered from 1 in the order the executor receives them. A fault fires once; a job
//! with a fault at a point the kernel never reaches (for example `Readback(1)` in a kernel that
//! reads nothing back) records `fired = false`, so a test can tell "the kernel survived the
//! fault" from "the fault never happened".

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::types::{
    GpuBind, GpuBuf, GpuCaps, GpuCtx, GpuError, GpuExecutor, GpuJob, GpuProg, GpuStatus, SelfTest,
};
use terrane_core::region::Region;

/// Where in a job a fault is injected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FaultPoint {
    /// `run` fails before the job starts (nothing runs on the device).
    BeforeJob,
    /// The n-th upload (`upload` or `upload_raw`, 1-based) of the job fails.
    Upload(u32),
    /// The n-th `dispatch_rows` (1-based) of the job fails; nothing is dispatched.
    Dispatch(u32),
    /// The n-th `readback` (1-based) of the job fails.
    Readback(u32),
    /// The job runs to the end (outputs set) and `run` then returns the error, as a device loss
    /// found at the final wait would.
    AfterJob,
}

impl FaultPoint {
    /// Every kind of point, with n = 1.
    pub const ALL: [FaultPoint; 5] = [
        FaultPoint::BeforeJob,
        FaultPoint::Upload(1),
        FaultPoint::Dispatch(1),
        FaultPoint::Readback(1),
        FaultPoint::AfterJob,
    ];

    /// Short text for reports ("readback 1").
    pub fn label(self) -> String {
        match self {
            FaultPoint::BeforeJob => "before the job".into(),
            FaultPoint::Upload(n) => format!("upload {n}"),
            FaultPoint::Dispatch(n) => format!("dispatch {n}"),
            FaultPoint::Readback(n) => format!("readback {n}"),
            FaultPoint::AfterJob => "after the job".into(),
        }
    }
}

/// One planned fault: `error` at `point` of job number `job` (1-based).
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub job: u64,
    pub point: FaultPoint,
    pub error: GpuError,
}

impl Fault {
    pub fn new(job: u64, point: FaultPoint, error: GpuError) -> Self {
        Self { job, point, error }
    }
}

/// What one job did.
#[derive(Clone, Debug, PartialEq)]
pub struct JobRecord {
    /// Job number (1-based).
    pub job: u64,
    /// Name of the thread that ran the job (the GPU lane).
    pub thread: String,
    /// Successful calls on the job's context.
    pub uploads: u32,
    pub allocs: u32,
    pub programs: u32,
    pub dispatches: u32,
    pub readbacks: u32,
    /// The fault planned for this job, if any, and whether it fired.
    pub fault: Option<Fault>,
    pub fired: bool,
    /// What `run` returned.
    pub result: Result<(), GpuError>,
}

impl JobRecord {
    /// The job dispatched work and read a result back: the minimum for "ran on the GPU".
    pub fn did_gpu_work(&self) -> bool {
        self.dispatches > 0 && self.readbacks > 0
    }
}

#[derive(Default)]
struct State {
    faults: Vec<Fault>,
    records: Vec<JobRecord>,
}

/// A wrapping executor that injects faults and records every job.
pub struct FaultyExecutor {
    inner: Arc<dyn GpuExecutor>,
    selftest: Option<SelfTest>,
    jobs: AtomicU64,
    state: Mutex<State>,
}

impl FaultyExecutor {
    /// Wraps `inner`; no faults, self-test results from `inner`.
    pub fn new(inner: Arc<dyn GpuExecutor>) -> Self {
        Self {
            inner,
            selftest: None,
            jobs: AtomicU64::new(0),
            state: Mutex::new(State::default()),
        }
    }

    /// Report `s` as the self-test result of every kernel (rule 12 is the parity test itself, so
    /// it runs kernels whose self-test has not been stored yet).
    pub fn with_selftest(mut self, s: SelfTest) -> Self {
        self.selftest = Some(s);
        self
    }

    /// The wrapped executor.
    pub fn inner(&self) -> &Arc<dyn GpuExecutor> {
        &self.inner
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Plan a fault. Several faults may be planned; at most one fires per job (the first one
    /// planned for that job).
    pub fn inject(&self, fault: Fault) {
        self.lock().faults.push(fault);
    }

    /// Plan `error` before job `job`.
    pub fn fail_job(&self, job: u64, error: GpuError) {
        self.inject(Fault::new(job, FaultPoint::BeforeJob, error));
    }

    /// Remove the faults that have not fired yet.
    pub fn clear_faults(&self) {
        self.lock().faults.clear();
    }

    /// Jobs received so far.
    pub fn jobs(&self) -> u64 {
        self.jobs.load(Ordering::SeqCst)
    }

    /// The records of every finished job, in job order.
    pub fn records(&self) -> Vec<JobRecord> {
        let mut r = self.lock().records.clone();
        r.sort_by_key(|j| j.job);
        r
    }

    /// Faults that fired.
    pub fn fired(&self) -> usize {
        self.lock().records.iter().filter(|r| r.fired).count()
    }

    fn take_fault(&self, job: u64) -> Option<Fault> {
        let mut s = self.lock();
        let i = s.faults.iter().position(|f| f.job == job)?;
        Some(s.faults.remove(i))
    }
}

/// The per-job context wrapper: counts calls and fires the job's fault.
struct FaultyCtx<'a> {
    inner: &'a mut dyn GpuCtx,
    fault: Option<(FaultPoint, GpuError)>,
    rec: &'a mut JobRecord,
}

impl FaultyCtx<'_> {
    /// True (and the fault is used up) when the fault is at this point.
    fn fire(&mut self, point: FaultPoint) -> Option<GpuError> {
        match &self.fault {
            Some((p, _)) if *p == point => {
                self.rec.fired = true;
                self.fault.take().map(|(_, e)| e)
            }
            _ => None,
        }
    }

    fn count<T>(n: &mut u32, r: Result<T, GpuError>) -> Result<T, GpuError> {
        if r.is_ok() {
            *n += 1;
        }
        r
    }
}

impl GpuCtx for FaultyCtx<'_> {
    fn caps(&self) -> &GpuCaps {
        self.inner.caps()
    }
    fn upload(&mut self, f: &Field) -> Result<GpuBuf, GpuError> {
        if let Some(e) = self.fire(FaultPoint::Upload(self.rec.uploads + 1)) {
            return Err(e);
        }
        let r = self.inner.upload(f);
        Self::count(&mut self.rec.uploads, r)
    }
    fn upload_raw(&mut self, words: &[u32]) -> Result<GpuBuf, GpuError> {
        if let Some(e) = self.fire(FaultPoint::Upload(self.rec.uploads + 1)) {
            return Err(e);
        }
        let r = self.inner.upload_raw(words);
        Self::count(&mut self.rec.uploads, r)
    }
    fn alloc(&mut self, w: u32, h: u32, channels: u8) -> Result<GpuBuf, GpuError> {
        let r = self.inner.alloc(w, h, channels);
        Self::count(&mut self.rec.allocs, r)
    }
    fn program(
        &mut self,
        id: &'static str,
        wgsl: &[&'static str],
        entry: &'static str,
    ) -> Result<GpuProg, GpuError> {
        let r = self.inner.program(id, wgsl, entry);
        Self::count(&mut self.rec.programs, r)
    }
    fn dispatch_rows(
        &mut self,
        p: GpuProg,
        binds: &[GpuBind],
        uniforms: &[u8],
        grid: [u32; 2],
    ) -> Result<(), GpuError> {
        if let Some(e) = self.fire(FaultPoint::Dispatch(self.rec.dispatches + 1)) {
            return Err(e);
        }
        let r = self.inner.dispatch_rows(p, binds, uniforms, grid);
        Self::count(&mut self.rec.dispatches, r)
    }
    fn checkpoint(&mut self) -> Result<(), GpuError> {
        self.inner.checkpoint()
    }
    fn cpu(&mut self, f: &mut (dyn FnMut() + Send)) {
        self.inner.cpu(f)
    }
    fn readback(&mut self, b: GpuBuf, kind: FieldKind, core: Region) -> Result<Field, GpuError> {
        if let Some(e) = self.fire(FaultPoint::Readback(self.rec.readbacks + 1)) {
            return Err(e);
        }
        let r = self.inner.readback(b, kind, core);
        Self::count(&mut self.rec.readbacks, r)
    }
}

impl GpuExecutor for FaultyExecutor {
    fn caps(&self) -> &GpuCaps {
        self.inner.caps()
    }

    fn selftest(&self, type_id: &str, kernel_version: u32) -> SelfTest {
        self.selftest
            .unwrap_or_else(|| self.inner.selftest(type_id, kernel_version))
    }

    fn run(&self, reserve_bytes: u64, job: &mut GpuJob<'_>) -> Result<(), GpuError> {
        let n = self.jobs.fetch_add(1, Ordering::SeqCst) + 1;
        let fault = self.take_fault(n);
        let mut rec = JobRecord {
            job: n,
            thread: std::thread::current()
                .name()
                .unwrap_or("unnamed")
                .to_string(),
            uploads: 0,
            allocs: 0,
            programs: 0,
            dispatches: 0,
            readbacks: 0,
            fault: fault.clone(),
            fired: false,
            result: Ok(()),
        };
        let result = match fault {
            Some(f) if f.point == FaultPoint::BeforeJob => {
                rec.fired = true;
                Err(f.error)
            }
            other => {
                let inner_fault = other.map(|f| (f.point, f.error));
                let after = match &inner_fault {
                    Some((FaultPoint::AfterJob, e)) => Some(e.clone()),
                    _ => None,
                };
                let r = {
                    let rec_ref = &mut rec;
                    let mut fault_slot = inner_fault.filter(|(p, _)| *p != FaultPoint::AfterJob);
                    let mut wrapped = |gx: &mut dyn GpuCtx| -> Result<(), GpuError> {
                        let mut fx = FaultyCtx {
                            inner: gx,
                            fault: fault_slot.take(),
                            rec: &mut *rec_ref,
                        };
                        job(&mut fx)
                    };
                    self.inner.run(reserve_bytes, &mut wrapped)
                };
                match (r, after) {
                    (Ok(()), Some(e)) => {
                        rec.fired = true;
                        Err(e)
                    }
                    (r, _) => r,
                }
            }
        };
        rec.result = result.clone();
        self.lock().records.push(rec);
        result
    }

    fn shrink(&self, bytes: u64) {
        self.inner.shrink(bytes)
    }

    fn status(&self) -> GpuStatus {
        self.inner.status()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use terrane_core::eval::backend::{MockDispatch, MockExecutor};

    fn mock() -> Arc<MockExecutor> {
        let m = MockExecutor::discrete();
        m.register_program(
            "fill",
            Arc::new(|d: &mut MockDispatch| {
                let gw = d.strip.grid[0];
                for y in d.strip.row0..d.strip.row0 + d.strip.rows {
                    for x in 0..gw {
                        d.buffers[0][(y * gw + x) as usize] = 1.5f32.to_bits();
                    }
                }
            }),
        );
        Arc::new(m)
    }

    /// A job that uploads, dispatches and reads back once; returns the value read.
    fn job(e: &dyn GpuExecutor) -> (Result<(), GpuError>, Option<f32>) {
        let mut got = None;
        let r = e.run(0, &mut |gx: &mut dyn GpuCtx| {
            let r = Region::on_grid(1.0, 0, 0, 4, 4);
            let _ = gx.upload(&Field::filled(FieldKind::Height, r, 0.0))?;
            let b = gx.alloc(4, 4, 1)?;
            let p = gx.program("fill", &["// mock"], "main")?;
            gx.dispatch_rows(p, &[GpuBind::read_write(b)], &[], [4, 4])?;
            let f = gx.readback(b, FieldKind::Height, r)?;
            got = Some(f.data()[0]);
            Ok(())
        });
        (r, got)
    }

    #[test]
    fn without_faults_it_passes_through_and_counts() {
        let m = mock();
        let f = FaultyExecutor::new(m.clone());
        let (r, v) = job(&f);
        assert_eq!(r, Ok(()));
        assert_eq!(v, Some(1.5));
        assert_eq!(f.jobs(), 1);
        assert_eq!(m.runs(), 1);
        let rec = &f.records()[0];
        assert_eq!(
            (
                rec.uploads,
                rec.allocs,
                rec.programs,
                rec.dispatches,
                rec.readbacks
            ),
            (1, 1, 1, 1, 1)
        );
        assert!(rec.did_gpu_work());
        assert!(!rec.fired && rec.fault.is_none());
        assert_eq!(f.fired(), 0);
    }

    #[test]
    fn every_error_fires_at_every_point_of_the_chosen_job_only() {
        for e in GpuError::all() {
            for p in FaultPoint::ALL {
                let m = mock();
                let f = FaultyExecutor::new(m.clone());
                f.inject(Fault::new(2, p, e.clone()));
                assert_eq!(job(&f).0, Ok(()), "job 1 is untouched");
                let (r, v) = job(&f);
                assert_eq!(r, Err(e.clone()), "{p:?}");
                // The job reaches the device only from the upload point on.
                let ran = p != FaultPoint::BeforeJob;
                assert_eq!(m.runs(), if ran { 2 } else { 1 }, "{p:?}");
                // After the job: the job finished (value read) but run failed.
                assert_eq!(v.is_some(), p == FaultPoint::AfterJob, "{p:?}");
                assert_eq!(job(&f).0, Ok(()), "job 3 is untouched");
                let recs = f.records();
                assert_eq!(recs.len(), 3);
                assert!(recs[1].fired && !recs[0].fired && !recs[2].fired);
                assert_eq!(recs[1].result, Err(e.clone()));
                assert_eq!(f.fired(), 1);
            }
        }
    }

    #[test]
    fn a_fault_the_kernel_never_reaches_does_not_fire() {
        let f = FaultyExecutor::new(mock());
        f.inject(Fault::new(1, FaultPoint::Readback(2), GpuError::Timeout));
        assert_eq!(job(&f).0, Ok(()));
        let rec = &f.records()[0];
        assert!(rec.fault.is_some() && !rec.fired);
        // Not carried over to the next job.
        assert_eq!(job(&f).0, Ok(()));
        assert_eq!(f.fired(), 0);
    }

    #[test]
    fn fail_job_and_clear_faults() {
        let f = FaultyExecutor::new(mock());
        f.fail_job(1, GpuError::OutOfMemory);
        f.fail_job(2, GpuError::DeviceLost);
        assert_eq!(job(&f).0, Err(GpuError::OutOfMemory));
        f.clear_faults();
        assert_eq!(job(&f).0, Ok(()));
    }

    #[test]
    fn selftest_override_and_delegation() {
        let m = mock();
        m.set_selftest("a.b", SelfTest::Failed);
        let f = FaultyExecutor::new(m.clone());
        assert_eq!(f.selftest("a.b", 1), SelfTest::Failed);
        let f = FaultyExecutor::new(m.clone()).with_selftest(SelfTest::Passed);
        assert_eq!(f.selftest("a.b", 1), SelfTest::Passed);
        assert_eq!(f.caps(), m.caps());
        assert_eq!(f.status(), m.status());
        f.shrink(1);
        assert_eq!(f.inner().caps(), m.caps());
    }

    #[test]
    fn labels() {
        assert_eq!(FaultPoint::Readback(1).label(), "readback 1");
        assert_eq!(FaultPoint::BeforeJob.label(), "before the job");
        assert_eq!(FaultPoint::AfterJob.label(), "after the job");
        assert_eq!(FaultPoint::Upload(2).label(), "upload 2");
        assert_eq!(FaultPoint::Dispatch(3).label(), "dispatch 3");
    }
}
