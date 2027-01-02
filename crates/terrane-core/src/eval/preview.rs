//! The preview session (plan 2.4 "Preview session", 2.9): one coordinator thread per session,
//! latest wins, 30 ms debounce, a resolution ladder and a pinned target.
//!
//! Owner: E1.
//!
//! The UI thread calls [`PreviewSession::request`] on every edit; it never evaluates and never
//! waits. A new request cancels the running one at once (its token), so the old ladder stops
//! within the node cancel latency (100 ms). The coordinator waits until no new request has come
//! for the debounce time, then evaluates the ladder rungs in order and sends one
//! [`PreviewEvent`] per rung. During a drag the ladder stops at 512; the release request
//! refines it. "Lock preview to node" is [`PreviewSession::pin`].
//!
//! A constant drag sends requests faster than most nodes work. So a drag request does not cancel
//! the first rung of the drag request before it when both show the same outputs: that rung comes
//! as a picture (with its own, older generation), then the newest request runs. Its failure is
//! not sent. A drag request also waits for the debounce time only once, from the first request
//! that waits. Every other request cancels at once, and so does the end of a drag.
//!
//! A rung that the free memory of the computer cannot hold is not started: the picture stays at
//! the last good rung, and one notice says why. A [`MemoryGuard`] stops a large rung that runs
//! when the memory gets too low. Small rungs (below [`CHECKED_RES`]) always run.
//!
//! Rungs above 4096 run tiled (plan 2.4) through E1c's `tiled.rs`: every finished tile of such a
//! rung is sent at once as a [`PreviewEvent::Tile`] (so the viewport fills page by page), then the
//! assembled result as the rung (added by A7).

use crate::data::Data;
use crate::eval::backend::JobSize;
use crate::eval::engine::Engine;
use crate::eval::exec::ParallelExecutor;
use crate::eval::heap;
use crate::eval::lock_unpoisoned;
use crate::eval::memory::{MemoryGuard, MemoryReader, gib, system_memory};
use crate::eval::progress::{NodeProgress, ProgressHook};
use crate::eval::request::{CancelToken, DIRECT_MAX_PX, EvalError, EvalOpts, EvalReport};
use crate::eval::tiled::{self, TileReady, TiledOpts};
use crate::graph::{GraphSnapshot, PortRef};
use crate::region::{DRect, Region};
use crate::world::WorldInfo;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The full ladder (plan 2.4).
pub const LADDER: [u32; 6] = [256, 512, 1024, 2048, 4096, 8192];
/// Highest rung during a drag.
pub const DRAG_MAX: u32 = 512;
/// Debounce of edits.
pub const DEBOUNCE: Duration = Duration::from_millis(30);
/// Rungs from this size on are checked against the free memory.
pub const CHECKED_RES: u32 = 1024;
/// Name of the coordinator thread.
pub const COORD_THREAD: &str = "terrane-coord";

/// The rungs for a cap (the user's preview resolution limit), in order. During a drag only the
/// rungs up to [`DRAG_MAX`]. The first rung is always included.
pub fn ladder(cap: u32, dragging: bool) -> Vec<u32> {
    let top = if dragging { cap.min(DRAG_MAX) } else { cap };
    let mut v: Vec<u32> = LADDER.iter().copied().filter(|r| *r <= top).collect();
    if v.is_empty() {
        v.push(LADDER[0]);
    }
    v
}

/// The rungs of [`ladder`] for `world`: a very long strip has fewer pixels across
/// ([`WorldInfo::preview_res`]), and two rungs of the same size are one.
fn ladder_of(world: &WorldInfo, cap: u32, dragging: bool) -> Vec<u32> {
    let mut v = ladder(cap, dragging);
    v.iter_mut().for_each(|r| *r = world.preview_res(*r));
    v.dedup();
    v
}

/// One preview request: a graph snapshot, the viewed output and the options.
#[derive(Clone, Debug)]
pub struct PreviewRequest {
    pub graph: GraphSnapshot,
    pub target: PortRef,
    pub opts: EvalOpts,
    pub dragging: bool,
    /// Further outputs of the target node sent with each direct rung, from the same evaluation
    /// (HA1: the water depth next to the viewed height). Ignored while another output is pinned
    /// and for tiled rungs (above 4096).
    pub also: Vec<String>,
    /// Outputs of other nodes sent with each direct rung, from the same evaluation (one plan,
    /// shared steps run once, one cancel; the colour that the viewport drapes on the viewed
    /// height). Ignored while another output is pinned and for tiled rungs (above 4096).
    pub companions: Vec<PortRef>,
}

/// What the coordinator reports.
#[derive(Debug)]
pub enum PreviewEvent {
    /// A rung finished.
    Rung {
        generation: u64,
        res: u32,
        target: PortRef,
        data: Data,
        report: EvalReport,
        /// The outputs of [`PreviewRequest::also`] the node has, from the same evaluation.
        also: Vec<(String, Data)>,
        /// The [`PreviewRequest::companions`] that succeeded, from the same evaluation. A
        /// companion that failed is left out (its node reports the error).
        companions: Vec<(PortRef, Data)>,
    },
    /// A rung failed; the ladder stops. The viewport keeps the last good result.
    Failed {
        generation: u64,
        res: u32,
        error: EvalError,
        report: EvalReport,
    },
    /// A tile of a tiled rung (above 4096) finished; `done` of `total` (A7: the viewport uploads
    /// it to its pages before the whole rung is assembled). `attempt` grows when a GPU fault
    /// restarted the rung (tiles of earlier attempts are replaced).
    Tile {
        generation: u64,
        res: u32,
        target: PortRef,
        region: Region,
        data: Data,
        done: usize,
        total: usize,
        attempt: u32,
    },
    /// The rung of `res` px begins to run nodes, or it runs again after a GPU fault. The nodes
    /// themselves send no events: `progress` is read when a frame is drawn. A rung that takes
    /// everything from the cache does not send this.
    Progress {
        generation: u64,
        res: u32,
        progress: Arc<NodeProgress>,
    },
    /// A message for the status bar.
    Notice { generation: u64, text: String },
    /// Every rung of the ladder finished.
    Finished { generation: u64 },
}

impl PreviewEvent {
    pub fn generation(&self) -> u64 {
        match self {
            PreviewEvent::Rung { generation, .. }
            | PreviewEvent::Tile { generation, .. }
            | PreviewEvent::Progress { generation, .. }
            | PreviewEvent::Failed { generation, .. }
            | PreviewEvent::Notice { generation, .. }
            | PreviewEvent::Finished { generation } => *generation,
        }
    }
}

/// Settings of a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewConfig {
    /// The user's cap on the ladder.
    pub cap: u32,
    pub debounce: Duration,
    /// Bytes of older results that stay when a preview is complete, for a change back or an
    /// undo. The results of the present graph stay until the app is idle
    /// ([`crate::eval::memory::MemoryWatch::set_idle`]). `None`: [`keep_bytes`].
    pub keep: Option<u64>,
}

/// What the cache of the app keeps while it waits for the user: an eighth of the computer's memory (the
/// limit of a budget is half of it), 1 to 3 GiB. One preview of a large graph makes much more: for
/// each node that reads another one, the ground with its own margin. What a small change needs
/// again is a small part of it ([`crate::eval::cache::Cache::shrink_cheap`]).
pub fn keep_bytes(limit: u64) -> u64 {
    (limit / 4).clamp(1 << 30, 3 << 30)
}

impl Default for PreviewConfig {
    fn default() -> Self {
        Self {
            cap: 4096,
            debounce: DEBOUNCE,
            keep: None,
        }
    }
}

/// Tells the thread that takes the events that there is one.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// The way of the events out of the session.
#[derive(Clone)]
struct EventSender {
    tx: Sender<PreviewEvent>,
    wake: Option<Wake>,
}

impl EventSender {
    /// Send, then wake: whoever wakes finds the event. The progress of the nodes wakes nobody, it
    /// comes many times and the squares are drawn in their own time.
    fn send(&self, ev: PreviewEvent) {
        let wakes = !matches!(ev, PreviewEvent::Progress { .. });
        if self.tx.send(ev).is_ok()
            && wakes
            && let Some(wake) = &self.wake
        {
            wake();
        }
    }
}

enum Cmd {
    Request(Box<PreviewRequest>, u64, Instant),
    Pin(u64, Instant),
    Stop,
}

/// The ladder that runs.
#[derive(Default)]
struct Running {
    token: CancelToken,
    /// What the ladder shows, while it is one of a drag and its first rung is not ready.
    first_of_drag: Option<Shown>,
}

impl Running {
    fn cancel(&mut self) {
        self.token.cancel();
        self.first_of_drag = None;
    }
}

/// What the pictures of a request show. Those of two requests that show the same can follow one
/// another in the viewport.
#[derive(PartialEq)]
struct Shown {
    target: PortRef,
    also: Vec<String>,
    companions: Vec<PortRef>,
    rect: DRect,
}

impl Shown {
    /// `None` for a request that is not part of a drag.
    fn of_drag(r: &PreviewRequest) -> Option<Self> {
        r.dragging.then(|| Self {
            target: r.target.clone(),
            also: r.also.clone(),
            companions: r.companions.clone(),
            rect: r.opts.world.rect,
        })
    }
}

struct Shared {
    /// Changes only under the lock of `running`.
    latest: AtomicU64,
    running: Mutex<Running>,
    pinned: Mutex<Option<PortRef>>,
    last_good: Mutex<Option<(u32, PortRef, Data)>>,
}

/// A preview session with its coordinator thread.
pub struct PreviewSession {
    tx: Sender<Cmd>,
    events: Receiver<PreviewEvent>,
    shared: Arc<Shared>,
    handle: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for PreviewSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "PreviewSession(generation {})",
            self.shared.latest.load(Ordering::Acquire)
        )
    }
}

impl PreviewSession {
    /// Start the coordinator thread.
    pub fn start(engine: Arc<Engine>, cfg: PreviewConfig) -> Result<Self, EvalError> {
        Self::start_with_wake(engine, cfg, None)
    }

    /// [`PreviewSession::start`]; `wake` is called after each event except
    /// [`PreviewEvent::Progress`], on the thread that sent it.
    pub fn start_with_wake(
        engine: Arc<Engine>,
        cfg: PreviewConfig,
        wake: Option<Wake>,
    ) -> Result<Self, EvalError> {
        Self::start_with_memory(engine, cfg, wake, system_memory())
    }

    /// [`PreviewSession::start_with_wake`]; `memory` reads the free memory.
    pub fn start_with_memory(
        engine: Arc<Engine>,
        cfg: PreviewConfig,
        wake: Option<Wake>,
        memory: MemoryReader,
    ) -> Result<Self, EvalError> {
        let (tx, rx) = unbounded();
        let (etx, events) = unbounded();
        let etx = EventSender { tx: etx, wake };
        let shared = Arc::new(Shared {
            latest: AtomicU64::new(0),
            running: Mutex::default(),
            pinned: Mutex::new(None),
            last_good: Mutex::new(None),
        });
        let sh = shared.clone();
        let handle = std::thread::Builder::new()
            .name(COORD_THREAD.into())
            .spawn(move || coordinator(engine, cfg, rx, etx, sh, memory))
            .map_err(|e| EvalError::Threads(e.to_string()))?;
        Ok(Self {
            tx,
            events,
            shared,
            handle: Some(handle),
        })
    }

    /// The next generation. Latest wins: the running ladder stops now, unless it makes the first
    /// picture of a drag that shows the same as `drag`.
    fn next_generation(&self, drag: Option<Shown>) -> u64 {
        let mut running = lock_unpoisoned(&self.shared.running);
        if drag.is_none() || drag != running.first_of_drag {
            running.cancel();
        }
        self.shared.latest.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// Ask for a new preview; returns its generation. Cancels the running one, except for the
    /// first rung of a drag (see the module text).
    pub fn request(&self, r: PreviewRequest) -> u64 {
        let g = self.next_generation(Shown::of_drag(&r));
        let _ = self.tx.send(Cmd::Request(Box::new(r), g, Instant::now()));
        g
    }

    /// Lock the preview to an output (`None` unlocks) and evaluate the last request again.
    pub fn pin(&self, target: Option<PortRef>) -> u64 {
        *lock_unpoisoned(&self.shared.pinned) = target;
        let g = self.next_generation(None);
        let _ = self.tx.send(Cmd::Pin(g, Instant::now()));
        g
    }

    pub fn pinned(&self) -> Option<PortRef> {
        lock_unpoisoned(&self.shared.pinned).clone()
    }

    /// Cancel the running ladder (no new request).
    pub fn cancel(&self) {
        self.next_generation(None);
    }

    /// The event channel.
    pub fn events(&self) -> &Receiver<PreviewEvent> {
        &self.events
    }

    /// The next event, waiting at most `d`.
    pub fn recv_timeout(&self, d: Duration) -> Option<PreviewEvent> {
        self.events.recv_timeout(d).ok()
    }

    /// The last rung that succeeded: resolution, target and data.
    pub fn last_good(&self) -> Option<(u32, PortRef, Data)> {
        lock_unpoisoned(&self.shared.last_good).clone()
    }

    /// Stop the coordinator and wait for it.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        lock_unpoisoned(&self.shared.running).cancel();
        let _ = self.tx.send(Cmd::Stop);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for PreviewSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct RungOut {
    result: Result<Data, EvalError>,
    report: EvalReport,
    also: Vec<(String, Data)>,
    companions: Vec<(PortRef, Data)>,
}

fn coordinator(
    engine: Arc<Engine>,
    cfg: PreviewConfig,
    rx: Receiver<Cmd>,
    tx: EventSender,
    sh: Arc<Shared>,
    memory: MemoryReader,
) {
    let mut pending: Option<Pending> = None;
    // The rung of the last notice about the memory: each edit would bring it again.
    let mut told: Option<u32> = None;
    let mut last: Option<PreviewRequest> = None;
    loop {
        if !wait_for_request(&rx, &mut pending, &last, cfg.debounce) {
            return;
        }
        let Some(Pending {
            req, generation, ..
        }) = pending.take()
        else {
            continue;
        };
        last = Some(req.clone());
        let token = CancelToken::new();
        {
            let mut running = lock_unpoisoned(&sh.running);
            if sh.latest.load(Ordering::Acquire) != generation {
                continue; // a newer request is on its way
            }
            running.token = token.clone();
            running.first_of_drag = Shown::of_drag(&req);
        }
        let target = lock_unpoisoned(&sh.pinned)
            .clone()
            .unwrap_or(req.target.clone());
        let (also, companions): (&[String], &[PortRef]) = if target == req.target {
            (&req.also, &req.companions)
        } else if target.node == req.target.node {
            (&req.also, &[])
        } else {
            (&[], &[])
        };
        let rungs = ladder_of(&req.opts.world, cfg.cap, req.dragging);
        let since = engine.cache().now();
        let job = RungJob {
            engine: &engine,
            req: &req,
            target: &target,
            also,
            companions,
            opts: ladder_opts(&req.opts, &rungs),
            token: &token,
            tx: &tx,
            generation,
        };
        let mut complete = true;
        let mut shown = None;
        for res in rungs {
            if is_stale(&token, &sh, generation) {
                complete = false;
                break;
            }
            let mut low = job.too_large(res, &memory);
            let out = match low {
                Some(_) => None,
                None => {
                    let guard = (res >= CHECKED_RES)
                        .then(|| MemoryGuard::start(&token, memory.clone()))
                        .flatten();
                    let out = job.evaluate(res);
                    if guard.is_some_and(|g| g.stopped().is_some()) && out.result.is_err() {
                        low = Some("The computer has too little free memory".into());
                    }
                    Some(out)
                }
            };
            if let Some(why) = low {
                // The ladder ends here as if this rung was above the cap.
                if told != Some(res) && sh.latest.load(Ordering::Acquire) == generation {
                    told = Some(res);
                    let at = shown.unwrap_or(0);
                    let text = format!("{why}. The preview stays at {at} px.");
                    tx.send(PreviewEvent::Notice { generation, text });
                }
                break;
            }
            let Some(out) = out else { break };
            // Under the lock, so that a request from now on cancels the next rungs.
            let (cancelled, newer) = {
                let mut running = lock_unpoisoned(&sh.running);
                running.first_of_drag = None;
                let newer = sh.latest.load(Ordering::Acquire) != generation;
                (token.is_cancelled(), newer)
            };
            if cancelled || (newer && out.result.is_err()) {
                complete = false;
                break;
            }
            match out.result {
                Ok(data) => {
                    shown = Some(res);
                    if told == Some(res) {
                        told = None;
                    }
                    *lock_unpoisoned(&sh.last_good) = Some((res, target.clone(), data.clone()));
                    tx.send(PreviewEvent::Rung {
                        generation,
                        res,
                        target: target.clone(),
                        data,
                        report: out.report,
                        also: out.also,
                        companions: out.companions,
                    });
                }
                Err(error) => {
                    complete = false;
                    tx.send(PreviewEvent::Failed {
                        generation,
                        res,
                        error,
                        report: out.report,
                    });
                    break;
                }
            }
        }
        if complete {
            tx.send(PreviewEvent::Finished { generation });
            let keep = cfg.keep;
            let keep = keep.unwrap_or_else(|| keep_bytes(engine.budget().set_limit_value()));
            engine.cache().shrink_old(keep, since);
            // The blocks that the steps freed are of no use while the app waits for the user. The
            // next preview starts soon after a newer request or in a drag, and uses them again; the
            // request after the drag comes here.
            if !req.dragging && !is_stale(&token, &sh, generation) {
                heap::give_back_free_blocks();
            }
        }
    }
}

/// Take commands into `pending`: block until one comes when nothing is pending, then wait until
/// no command came for `debounce`. False on `Stop` or when the channel is closed.
fn wait_for_request(
    rx: &Receiver<Cmd>,
    pending: &mut Option<Pending>,
    last: &Option<PreviewRequest>,
    debounce: Duration,
) -> bool {
    if pending.is_none() {
        match rx.recv() {
            Ok(c) => {
                if !take_command(c, pending, last) {
                    return false;
                }
            }
            Err(_) => return false,
        }
    }
    loop {
        // The requests of a drag can come faster than the debounce time for as long as it takes.
        let wait = match pending {
            Some(p) if p.req.dragging => debounce.saturating_sub(p.since.elapsed()),
            _ => debounce,
        };
        match rx.recv_timeout(wait) {
            Ok(c) => {
                if !take_command(c, pending, last) {
                    return false;
                }
            }
            Err(RecvTimeoutError::Timeout) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

/// The newest request, which waits for its turn.
struct Pending {
    req: PreviewRequest,
    generation: u64,
    /// When the first request came that waits since the last ladder.
    since: Instant,
}

/// Apply one command to `pending`: a request replaces it, a pin repeats the last request with
/// the new generation. False on `Stop`.
fn take_command(c: Cmd, pending: &mut Option<Pending>, last: &Option<PreviewRequest>) -> bool {
    let (req, generation, at) = match c {
        Cmd::Request(r, g, at) => (*r, g, at),
        Cmd::Pin(g, at) => match last {
            Some(l) => (l.clone(), g, at),
            None => return true,
        },
        Cmd::Stop => return false,
    };
    let since = pending.as_ref().map_or(at, |p| p.since);
    *pending = Some(Pending {
        req,
        generation,
        since,
    });
    true
}

/// The options of a ladder: one backend choice for the whole ladder, so the top direct rung is
/// the largest job (unless the request sets one).
fn ladder_opts(opts: &EvalOpts, rungs: &[u32]) -> EvalOpts {
    let mut opts = opts.clone();
    if opts.largest_job.is_none()
        && let Some(top) = rungs.iter().copied().filter(|r| *r <= DIRECT_MAX_PX).max()
    {
        let r = opts.world.preview_region(top);
        opts.largest_job = Some(JobSize::new(r.w, r.h));
    }
    opts
}

/// True when the request was cancelled or a newer one came.
fn is_stale(token: &CancelToken, sh: &Shared, generation: u64) -> bool {
    token.is_cancelled() || sh.latest.load(Ordering::Acquire) != generation
}

/// What every rung of one ladder evaluates with.
struct RungJob<'a> {
    engine: &'a Arc<Engine>,
    req: &'a PreviewRequest,
    target: &'a PortRef,
    also: &'a [String],
    companions: &'a [PortRef],
    opts: EvalOpts,
    token: &'a CancelToken,
    tx: &'a EventSender,
    generation: u64,
}

impl RungJob<'_> {
    /// Why the rung at `res` px cannot run with the free memory. The results in the cache count
    /// as free: they go when the rung needs the room. A tiled rung is not checked, its memory is
    /// not that of one plan; the guard looks at it while it runs.
    fn too_large(&self, res: u32, memory: &MemoryReader) -> Option<String> {
        if !(CHECKED_RES..=DIRECT_MAX_PX).contains(&res) {
            return None;
        }
        let (now, _) = memory()?;
        let region = self.opts.world.preview_region(res);
        let need = self
            .engine
            .need(
                &self.req.graph,
                self.target,
                self.companions,
                region,
                &self.opts,
            )
            .ok()?
            .bytes;
        let free = now.room().saturating_add(self.engine.budget().used());
        (need > free).then(|| {
            format!(
                "Not enough memory: {res} px needs {}, and {} is free",
                gib(need),
                gib(free)
            )
        })
    }

    /// Evaluate the rung at `res` px: tiled above [`DIRECT_MAX_PX`] (each tile is sent as it is
    /// ready), else direct with the `also` outputs and the companions.
    fn evaluate(&self, res: u32) -> RungOut {
        let region = self.opts.world.preview_region(res);
        let (ptx, generation) = (self.tx.clone(), self.generation);
        let opts = EvalOpts {
            progress: Some(ProgressHook::new(move |progress| {
                ptx.send(PreviewEvent::Progress {
                    generation,
                    res,
                    progress,
                });
            })),
            ..self.opts.clone()
        };
        if res <= DIRECT_MAX_PX {
            let (o, also, companions) = self.engine.evaluate_with_companions(
                &self.req.graph,
                self.target,
                self.also,
                self.companions,
                region,
                &opts,
                self.token,
            );
            return RungOut {
                result: o.result,
                report: o.report,
                also,
                companions: companions
                    .into_iter()
                    .filter_map(|(port, r)| r.ok().map(|d| (port, d)))
                    .collect(),
            };
        }
        let exec = ParallelExecutor::new(self.engine.clone());
        let (ttx, tt) = (self.tx.clone(), self.target.clone());
        let topts = TiledOpts {
            on_tile: Some(Arc::new(move |t: &TileReady| {
                ttx.send(PreviewEvent::Tile {
                    generation,
                    res,
                    target: tt.clone(),
                    region: t.tile.region,
                    data: t.data.clone(),
                    done: t.done,
                    total: t.total,
                    attempt: t.attempt,
                });
            })),
            ..TiledOpts::default()
        };
        let o = tiled::evaluate(
            &exec,
            &self.req.graph,
            self.target,
            region,
            &opts,
            &topts,
            self.token,
        );
        RungOut {
            result: o.result,
            report: o.report,
            also: Vec::new(),
            companions: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::EvalCtx;
    use crate::data::PortKind;
    use crate::error::NodeError;
    use crate::eval::budget::Budget;
    use crate::eval::memory::Memory;
    use crate::field::{Field, FieldKind};
    use crate::graph::{GraphDoc, NodeDoc, NodeId};
    use crate::node::Node;
    use crate::params::{ParamKind, ParamSpec, ParamValue};
    use crate::registry::Registry;
    use crate::spec::{NodeSpec, OutputSpec};

    static P: &[ParamSpec] = &[
        ParamSpec::float("v", "Value", -1e6, 1e6, 0.0),
        ParamSpec::new(
            "ms",
            "Sleep",
            ParamKind::Int {
                min: 0,
                max: 10_000,
                default: 0,
            },
        ),
    ];
    static SRC: NodeSpec = NodeSpec {
        params: P,
        outputs: &[
            OutputSpec::new("height", "Height", PortKind::Height),
            OutputSpec::new("other", "Other", PortKind::Height),
        ],
        ..NodeSpec::new("tp.src", "Src", "t")
    };
    /// A constant `v` that takes `ms` milliseconds (checking cancel every millisecond).
    struct Src;
    impl Node for Src {
        fn spec(&self) -> &'static NodeSpec {
            &SRC
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            for _ in 0..ctx.p().int("ms")? {
                ctx.cancelled()?;
                std::thread::sleep(Duration::from_millis(1));
            }
            let v = ctx.p().float32("v")?;
            ctx.set("height", Field::filled(FieldKind::Height, ctx.region(), v));
            ctx.set("other", Field::filled(FieldKind::Height, ctx.region(), -v));
            Ok(())
        }
    }

    fn session(cap: u32) -> PreviewSession {
        let mut reg = Registry::new();
        reg.add(Src);
        let engine = Arc::new(Engine::new(Arc::new(reg), Budget::new(1 << 30)));
        PreviewSession::start(engine, config(cap)).unwrap()
    }

    fn config(cap: u32) -> PreviewConfig {
        PreviewConfig {
            cap,
            debounce: DEBOUNCE,
            keep: None,
        }
    }

    fn request(v: f64, ms: i64, dragging: bool) -> (PreviewRequest, NodeId) {
        let mut g = GraphDoc::new();
        let mut n = NodeDoc::new("tp.src");
        n.params.set("v", ParamValue::Float(v));
        n.params.set("ms", ParamValue::Int(ms));
        let id = g.add_node(n);
        (
            PreviewRequest {
                graph: GraphSnapshot::new(g, 0),
                target: PortRef::new(id, "height"),
                opts: EvalOpts::default(),
                dragging,
                also: Vec::new(),
                companions: Vec::new(),
            },
            id,
        )
    }

    /// Events until `Finished` of `generation` (or a timeout).
    fn collect(s: &PreviewSession, generation: u64) -> Vec<PreviewEvent> {
        let end = Instant::now() + Duration::from_secs(20);
        let mut v = Vec::new();
        while Instant::now() < end {
            if let Some(e) = s.recv_timeout(Duration::from_millis(50)) {
                let done = matches!(e, PreviewEvent::Finished { generation: g } if g == generation);
                v.push(e);
                if done {
                    break;
                }
            }
        }
        v
    }

    fn rungs(ev: &[PreviewEvent], generation: u64) -> Vec<u32> {
        ev.iter()
            .filter_map(|e| match e {
                PreviewEvent::Rung {
                    generation: g, res, ..
                } if *g == generation => Some(*res),
                _ => None,
            })
            .collect()
    }

    /// Without room for older results, only those of the last graph stay; a repeat of it takes
    /// them from the cache.
    #[test]
    fn a_complete_preview_drops_older_results() {
        let mut reg = Registry::new();
        reg.add(Src);
        let engine = Arc::new(Engine::new(Arc::new(reg), Budget::new(1 << 30)));
        let keep = Some(0);
        let config = PreviewConfig {
            keep,
            ..config(512)
        };
        let s = PreviewSession::start(engine.clone(), config).unwrap();
        let run = |v: f64| {
            let g = s.request(request(v, 0, false).0);
            assert_eq!(rungs(&collect(&s, g), g), [256, 512]);
            // the coordinator drops them after the last event
            let end = Instant::now() + Duration::from_secs(20);
            while engine.cache().len() > 2 && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(1));
            }
            (engine.cache().len(), engine.cache().bytes())
        };
        let first = run(1.0);
        assert_eq!(first.0, 2, "one result for each rung");
        assert_eq!(run(2.0), first);
        let hits = engine.cache().stats().hits;
        assert_eq!(run(2.0), first);
        assert!(engine.cache().stats().hits > hits);
        assert_eq!(keep_bytes(2 << 30), 1 << 30);
        assert_eq!(keep_bytes(10 << 30), 5 << 29);
        assert_eq!(keep_bytes(64 << 30), 3 << 30);
    }

    /// A wake after each rung and after the end, when the event can be taken; none for the
    /// progress of the nodes.
    #[test]
    fn a_wake_comes_after_each_result() {
        let mut reg = Registry::new();
        reg.add(Src);
        let engine = Arc::new(Engine::new(Arc::new(reg), Budget::new(1 << 30)));
        let (tx, wakes) = unbounded();
        let wake: Wake = Arc::new(move || {
            let _ = tx.send(());
        });
        let s = PreviewSession::start_with_wake(engine, config(512), Some(wake)).unwrap();
        let (r, _) = request(1.0, 0, false);
        let g = s.request(r);
        let mut got = Vec::new();
        let mut progress = 0;
        while !matches!(got.last(), Some(PreviewEvent::Finished { generation }) if *generation == g)
        {
            wakes
                .recv_timeout(Duration::from_secs(20))
                .expect("a wake for each result");
            let before = got.len();
            while got.len() == before {
                match s.events().try_recv().expect("the event is there first") {
                    PreviewEvent::Progress { .. } => progress += 1,
                    ev => got.push(ev),
                }
            }
        }
        assert_eq!(rungs(&got, g), [256, 512]);
        assert_eq!(got.len(), 3);
        assert!(progress > 0);
        assert!(wakes.try_recv().is_err(), "no wake without a result");
    }

    /// HA1: further outputs of the target node come with each rung from the same evaluation
    /// (the node runs once per rung, even without the cache); unknown outputs are left out.
    #[test]
    fn also_outputs_come_from_the_same_evaluation() {
        let s = session(512);
        let (mut r, _) = request(2.0, 0, false);
        r.opts.bypass_cache = true;
        r.also = vec!["other".into(), "nope".into(), "height".into()];
        let g = s.request(r);
        let ev = collect(&s, g);
        let mut n = 0;
        for e in &ev {
            if let PreviewEvent::Rung {
                data, report, also, ..
            } = e
            {
                n += 1;
                assert_eq!(report.computed, 1, "one evaluation per rung");
                assert_eq!(data.as_field().and_then(|f| f.get(0, 0, 0)), Some(2.0));
                assert_eq!(also.len(), 1, "only the node's other outputs");
                assert_eq!(also[0].0, "other");
                assert_eq!(
                    also[0].1.as_field().and_then(|f| f.get(0, 0, 0)),
                    Some(-2.0)
                );
            }
        }
        assert_eq!(n, 2, "two rungs");
        // without `also` the rungs carry nothing more
        let (r, _) = request(3.0, 0, false);
        let g = s.request(r);
        for e in collect(&s, g) {
            if let PreviewEvent::Rung { also, .. } = e {
                assert!(also.is_empty());
            }
        }
    }

    /// A rung that does not fit is not started; the last good one stays and one notice comes.
    #[test]
    fn a_rung_without_room_is_left_out() {
        let mut reg = Registry::new();
        reg.add(Src);
        let engine = Arc::new(Engine::new(Arc::new(reg), Budget::new(1 << 30)));
        let total = 16u64 << 30;
        // room for the two outputs at 1024 (8 MiB), not for those at 2048
        let free = Arc::new(AtomicU64::new((1 << 30) + (10 << 20)));
        let f = free.clone();
        let memory: MemoryReader = Arc::new(move || {
            let available = f.load(Ordering::SeqCst);
            Some((Memory { total, available }, 0))
        });
        let config = PreviewConfig {
            keep: Some(0),
            ..config(2048)
        };
        let s = PreviewSession::start_with_memory(engine, config, None, memory).unwrap();
        let notices = |ev: &[PreviewEvent]| -> Vec<String> {
            let text = |e: &PreviewEvent| match e {
                PreviewEvent::Notice { text, .. } => Some(text.clone()),
                _ => None,
            };
            ev.iter().filter_map(text).collect()
        };
        let run = |v: f64| {
            let g = s.request(request(v, 0, false).0);
            let ev = collect(&s, g);
            assert!(matches!(ev.last(), Some(PreviewEvent::Finished { .. })));
            (rungs(&ev, g), notices(&ev))
        };
        let (got, told) = run(1.0);
        assert_eq!(got, [256, 512, 1024]);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(
            told[0].ends_with("The preview stays at 1024 px."),
            "{told:?}"
        );
        // the next edit does not tell it again
        assert_eq!(run(2.0), (vec![256, 512, 1024], Vec::new()));
        free.store(8 << 30, Ordering::SeqCst);
        assert_eq!(run(3.0), (vec![256, 512, 1024, 2048], Vec::new()));
    }

    /// The memory gets low while a large rung runs.
    #[test]
    fn a_rung_stops_when_the_memory_gets_low() {
        let mut reg = Registry::new();
        reg.add(Src);
        let engine = Arc::new(Engine::new(Arc::new(reg), Budget::new(1 << 30)));
        let (total, looks) = (16u64 << 30, AtomicU64::new(0));
        let memory: MemoryReader = Arc::new(move || {
            // the check of the rung, the start of the guard, and then the guard at work
            let low = looks.fetch_add(1, Ordering::SeqCst) >= 4;
            let available = if low { 1 << 20 } else { total / 2 };
            Some((Memory { total, available }, total / 2))
        });
        let s = PreviewSession::start_with_memory(engine, config(1024), None, memory).unwrap();
        let g = s.request(request(1.0, 900, false).0);
        let ev = collect(&s, g);
        assert_eq!(rungs(&ev, g), [256, 512]);
        assert!(
            ev.iter()
                .any(|e| matches!(e, PreviewEvent::Notice { text, .. }
            if text == "The computer has too little free memory. The preview stays at 512 px."))
        );
        assert!(matches!(ev.last(), Some(PreviewEvent::Finished { .. })));
    }

    #[test]
    fn ladder_rungs() {
        assert_eq!(ladder(1024, false), vec![256, 512, 1024]);
        assert_eq!(ladder(8192, false), LADDER.to_vec());
        assert_eq!(ladder(8192, true), vec![256, 512]);
        assert_eq!(ladder(300, true), vec![256]);
        assert_eq!(ladder(100, false), vec![256]);
        assert_eq!(PreviewConfig::default().cap, 4096);
    }

    #[test]
    fn preview_ladder_order() {
        let s = session(1024);
        let (r, _) = request(2.0, 0, false);
        let g = s.request(r);
        let ev = collect(&s, g);
        assert_eq!(rungs(&ev, g), vec![256, 512, 1024]);
        assert!(matches!(ev.last(), Some(PreviewEvent::Finished { .. })));
        for e in &ev {
            assert_eq!(e.generation(), g);
            if let PreviewEvent::Rung { res, data, .. } = e {
                let f = data.as_field().unwrap();
                assert_eq!(f.region.w, *res);
                assert!(f.data().iter().all(|v| *v == 2.0));
            }
        }
        let (res, _, _) = s.last_good().unwrap();
        assert_eq!(res, 1024);
        // A drag stops at 512.
        let (r, _) = request(3.0, 0, true);
        let g = s.request(r);
        assert_eq!(rungs(&collect(&s, g), g), vec![256, 512]);
        assert!(format!("{s:?}").contains("generation"));
        s.stop();
    }

    #[test]
    fn latest_wins_and_debounce() {
        let s = session(1024);
        // Two requests inside the debounce: only the second runs.
        let (a, _) = request(1.0, 0, false);
        let (b, _) = request(2.0, 0, false);
        let ga = s.request(a);
        let gb = s.request(b);
        let ev = collect(&s, gb);
        assert!(ev.iter().all(|e| e.generation() == gb), "{ev:?}");
        assert_eq!(rungs(&ev, gb), vec![256, 512, 1024]);
        assert!(ga < gb);
        // A slow ladder is cancelled by a new request within 100 ms of node time.
        let (slow, _) = request(5.0, 5_000, false);
        let gs = s.request(slow);
        std::thread::sleep(Duration::from_millis(120));
        let (fast, _) = request(6.0, 0, false);
        let t = Instant::now();
        let gf = s.request(fast);
        let ev = collect(&s, gf);
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
        assert!(rungs(&ev, gs).is_empty());
        assert!(
            !ev.iter()
                .any(|e| matches!(e, PreviewEvent::Finished { generation } if *generation == gs))
        );
        assert_eq!(rungs(&ev, gf), vec![256, 512, 1024]);
        // cancel() stops without a new request.
        let (slow, _) = request(7.0, 5_000, false);
        let gc = s.request(slow);
        std::thread::sleep(Duration::from_millis(60));
        s.cancel();
        assert!(s
            .recv_timeout(Duration::from_millis(400))
            .is_none_or(|e| e.generation() == gc && !matches!(e, PreviewEvent::Finished { .. })));
    }

    fn first_picture(s: &PreviewSession) -> (u64, u32, f32) {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            if let Some(PreviewEvent::Rung {
                generation,
                res,
                data,
                ..
            }) = s.recv_timeout(Duration::from_millis(50))
            {
                let v = data.as_field().and_then(|f| f.get(0, 0, 0));
                return (generation, res, v.expect("a value"));
            }
        }
        panic!("no picture");
    }

    /// The first rung of a drag comes also when a newer edit of the drag waits; then the newest
    /// runs, and the edits between are left out.
    #[test]
    fn a_drag_finishes_its_first_picture_and_then_takes_the_newest_edit() {
        let s = session(1024);
        let ga = s.request(request(1.0, 200, true).0);
        std::thread::sleep(Duration::from_millis(100)); // it runs
        s.request(request(2.0, 200, true).0);
        let gc = s.request(request(3.0, 200, true).0);
        assert_eq!(first_picture(&s), (ga, 256, 1.0));
        let ev = collect(&s, gc);
        assert_eq!(rungs(&ev, gc), [256, 512]);
        assert!(ev.iter().all(|e| e.generation() == gc), "{ev:?}");
    }

    /// The end of a drag, a pin, a cancel, and a drag that shows something else stop the first
    /// rung at once.
    #[test]
    fn only_the_same_drag_keeps_a_first_picture() {
        let slow = |s: &PreviewSession| {
            s.request(request(1.0, 5_000, true).0);
            std::thread::sleep(Duration::from_millis(100));
        };
        let other = |change: &dyn Fn(&mut PreviewRequest)| {
            let s = session(256);
            slow(&s);
            let mut r = request(2.0, 0, true).0;
            change(&mut r);
            let t = Instant::now();
            let g = s.request(r);
            assert_eq!(first_picture(&s), (g, 256, 2.0));
            assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
        };
        other(&|r| r.dragging = false);
        other(&|r| r.also = vec!["other".into()]);
        other(&|r| r.companions = vec![PortRef::new(r.target.node, "other")]);
        other(&|r| r.opts.world.rect = DRect::new(glam::DVec2::ZERO, glam::DVec2::splat(4096.0)));
        for stop in [
            |s: &PreviewSession| s.cancel(),
            |s: &PreviewSession| {
                s.pin(None);
            },
        ] {
            let s = session(256);
            slow(&s);
            let token = lock_unpoisoned(&s.shared.running).token.clone();
            assert!(!token.is_cancelled());
            stop(&s);
            assert!(token.is_cancelled());
        }
    }

    #[test]
    fn pin_locks_the_target_and_failures_stop_the_ladder() {
        let s = session(512);
        let (r, id) = request(4.0, 0, false);
        let g = s.request(r.clone());
        collect(&s, g);
        let gp = s.pin(Some(PortRef::new(id, "other")));
        assert_eq!(s.pinned(), Some(PortRef::new(id, "other")));
        let ev = collect(&s, gp);
        let vals: Vec<f32> = ev
            .iter()
            .filter_map(|e| match e {
                PreviewEvent::Rung { data, target, .. } => {
                    assert_eq!(target.port, "other");
                    Some(data.as_field().unwrap().data()[0])
                }
                _ => None,
            })
            .collect();
        assert_eq!(vals, vec![-4.0, -4.0]);
        s.pin(None);
        assert_eq!(s.pinned(), None);
        // A failing request reports Failed and keeps the last good result.
        let bad = PreviewRequest {
            target: PortRef::new(NodeId(77), "height"),
            ..r
        };
        let gb = s.request(bad);
        let end = Instant::now() + Duration::from_secs(10);
        let mut failed = false;
        while Instant::now() < end && !failed {
            if let Some(PreviewEvent::Failed {
                generation, res, ..
            }) = s.recv_timeout(Duration::from_millis(50))
            {
                failed = generation == gb && res == 256;
            }
        }
        assert!(failed);
        assert!(s.last_good().is_some());
    }

    #[test]
    fn the_8k_rung_runs_tiled_and_sends_its_tiles_first() {
        let s = session(8192);
        let (r, _) = request(1.0, 0, false);
        let g = s.request(r);
        let end = Instant::now() + Duration::from_secs(120);
        let mut seen = Vec::new();
        let mut tiles = Vec::new();
        let mut finished = false;
        while Instant::now() < end && !finished {
            match s.recv_timeout(Duration::from_millis(100)) {
                Some(PreviewEvent::Rung { res, data, .. }) => {
                    if res == 8192 {
                        let f = data.as_field().expect("field");
                        assert_eq!((f.region.w, f.region.h), (8192, 8192));
                        assert!(f.data().iter().all(|v| *v == 1.0));
                    }
                    seen.push(res);
                }
                Some(PreviewEvent::Tile {
                    generation,
                    res,
                    region,
                    done,
                    total,
                    data,
                    ..
                }) => {
                    assert_eq!((generation, res), (g, 8192));
                    assert_eq!(data.as_field().map(|f| f.region), Some(region));
                    assert!(seen.len() == 5, "tiles come after the 4096 rung");
                    tiles.push((done, total, region));
                }
                Some(PreviewEvent::Finished { generation }) => finished = generation == g,
                _ => {}
            }
        }
        assert!(finished);
        assert_eq!(seen, vec![256, 512, 1024, 2048, 4096, 8192]);
        // 2048 tiles: 4 x 4, in order, before the assembled rung.
        assert_eq!(tiles.len(), 16);
        for (i, (done, total, r)) in tiles.iter().enumerate() {
            assert_eq!((*done, *total), (i + 1, 16));
            assert_eq!((r.w, r.h), (2048, 2048));
        }
    }
}
