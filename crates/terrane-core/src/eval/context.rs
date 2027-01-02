//! The simulations of a build and everything that they read, made before its first tile.
//!
//! In a build finer than its simulations, a simulation reads its inputs at twice its own size
//! (`supersample` in `eval/global.rs`), so the nodes before it must be made for the whole world
//! at that size. In one piece this needs more memory than all the rest of the build. The
//! **context pass** makes them in tiles:
//!
//! - **Groups.** All regions of one node at one pixel size are one group. The group covers every
//!   region that is read, so nothing is made two times with another margin. It is cut into tiles
//!   of about [`CONTEXT_TILE_PX`] pixels ([`even_tiles`]).
//! - **Box filter.** A finished tile is reduced at once for those that read the group at a half or
//!   a quarter of its size. The whole fine field is never in memory.
//! - **Paths and points.** They do not depend on the region that is asked for (node contract). A
//!   group of which only these are read has one small tile.
//! - **Order.** From the results that the tiles of the build read down to the sources, inputs
//!   first. A group goes with its last reader.
//! - **Result.** The states of the simulations and the coarse fields that the tiles read stay
//!   pinned in the cache ([`ContextPins`]). The tile phase finds them there and plans nothing
//!   behind them. A kept field has only the outputs that are read, so it has a key of its own
//!   ([`part_key`]): a plan that needs another output of the same step never gets it.
//!
//! A node gives the same bits in tiles and in one piece (`tests/context_bits.rs`); a node that
//! does not says so with [`NodeSpec::whole_context`], and the build then works the old way. All
//! nodes run on the CPU here, as everything that a simulation reads.

use crate::data::{Data, PortKind};
use crate::error::NodeError;
use crate::eval::bank::{Bank, NewTile};
use crate::eval::cache::{Cache, CacheKey, CacheValue, KeyHasher, Outputs};
use crate::eval::engine::{Engine, Plan, Step, StepId, StepKind};
use crate::eval::exec::{ParallelExecutor, StepUse, layer_bytes, plan_need, state_bytes};
use crate::eval::global::res_of;
use crate::eval::mask_blend::MASK_PORT;
use crate::eval::progress::{NodeProgress, is_node_work};
use crate::eval::request::{CancelToken, EvalError, EvalOpts};
use crate::eval::resample_adapter::{AdaptMode, adapt_outputs};
use crate::eval::spill::SpillDir;
use crate::eval::tiled::{WORLD_FIELD_MAX_RES, bounding_region};
use crate::graph::{GraphSnapshot, NodeId, PortRef};
use crate::region::Region;
use crate::registry::Registry;
use crate::spec::{Locality, NodeSpec};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// The usual edge of a tile of the context pass. A tile can be up to an eighth larger, so a field
/// that is a little larger than some tiles gets no thin strips.
pub const CONTEXT_TILE_PX: u32 = 2048;
/// The cuts between tiles lie on multiples of this, so a tile can be reduced by 2.
const CUT_ALIGN: i64 = 64;
/// The edge of the one tile of a group of which only paths and points are read.
const VECTOR_TILE_PX: u32 = 512;

/// The key in the cache of a step result that has only some outputs of its step. The key of the
/// step itself always means all of them.
pub(crate) fn part_key(key: &CacheKey) -> CacheKey {
    KeyHasher::new("part").key("of", key).finish()
}

/// A step result of a context pass in the cache.
struct KeptStep {
    at: CacheKey,
    /// The outputs that it has (`None`: it is the state of a simulation).
    ports: Option<BTreeSet<String>>,
}

/// What the steps after a step read from it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Demand {
    pub(crate) ports: BTreeSet<String>,
    /// All outputs, whatever they are.
    pub(crate) all: bool,
}

impl Demand {
    pub(crate) fn of<'a>(ports: impl IntoIterator<Item = &'a String>) -> Self {
        Self {
            ports: ports.into_iter().cloned().collect(),
            all: false,
        }
    }

    fn add(&mut self, o: &Self) {
        self.ports.extend(o.ports.iter().cloned());
        self.all |= o.all;
    }
}

/// What is read from each step of `plan` (`None`: nothing), when `want` is read from its target.
/// The inputs of a step are not read when `stop` is true for it.
pub(crate) fn demands(
    plan: &Plan,
    want: Demand,
    mut stop: impl FnMut(StepId, &Demand) -> bool,
) -> Vec<Option<Demand>> {
    let mut of: Vec<Option<Demand>> = vec![None; plan.steps.len()];
    of[plan.target] = Some(want);
    for i in (0..=plan.target).rev() {
        let Some(own) = of[i].clone().filter(|d| !stop(i, d)) else {
            continue;
        };
        for (d, port, via) in reads_of(&plan.steps[i]) {
            let to = of[d].get_or_insert_default();
            match port {
                Some(p) => {
                    to.ports.insert(p.to_string());
                }
                None if via == Via::Simulation => {}
                // it gives the outputs of its source in other pixels
                None if plan.steps[i].parent != Some(d) => to.add(&own),
                None => to.all = true,
            }
        }
    }
    of
}

/// The results of a context pass: pinned in the cache until this is dropped.
pub struct ContextPins {
    cache: Arc<Cache>,
    /// By the keys of the normal plan.
    kept: HashMap<CacheKey, KeptStep>,
    /// Simulations that ran.
    pub prepares: u64,
    /// The most bytes that the kept tiles had in memory.
    pub peak_kept: u64,
    /// The most bytes that the memory gate reserved.
    pub peak_reserved: u64,
}

impl std::fmt::Debug for ContextPins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ContextPins({})", self.kept.len())
    }
}

impl ContextPins {
    fn new(cache: Arc<Cache>) -> Self {
        Self {
            cache,
            kept: HashMap::new(),
            prepares: 0,
            peak_kept: 0,
            peak_reserved: 0,
        }
    }

    /// The result of `step` is there with all that `want` asks for.
    pub(crate) fn serves(&self, step: &Step, want: &Demand) -> bool {
        let kept = self.kept.get(&step.key).filter(|_| step.store);
        kept.is_some_and(|k| match &k.ports {
            Some(ports) => !want.all && want.ports.is_subset(ports),
            None => true,
        })
    }

    /// The steps of `plan` for which `ready` is true read their results from here.
    pub(crate) fn redirect(&self, plan: &mut Plan, ready: impl Fn(StepId) -> bool) {
        for (i, s) in plan.steps.iter_mut().enumerate() {
            if let Some(k) = self.kept.get(&s.key).filter(|_| ready(i)) {
                s.key = k.at;
            }
        }
    }

    /// `plan` with the results that are here in place of its own steps.
    pub(crate) fn with_results(&self, mut plan: Plan) -> Plan {
        let mut ready = vec![false; plan.steps.len()];
        demands(&plan, Demand::of([&plan.port]), |i, d| {
            ready[i] = self.serves(&plan.steps[i], d);
            ready[i]
        });
        self.redirect(&mut plan, |i| ready[i]);
        plan
    }

    pub fn len(&self) -> usize {
        self.kept.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// The key of each result in the normal plan, and its key in the cache.
    pub fn keys(&self) -> impl Iterator<Item = (&CacheKey, &CacheKey)> {
        self.kept.iter().map(|(k, s)| (k, &s.at))
    }

    /// Takes over one pin of `step`, a result with the key `key` in the normal plan.
    fn hold(&mut self, key: CacheKey, step: KeptStep) {
        let at = step.at;
        let Some(old) = self.kept.insert(key, step) else {
            return;
        };
        self.cache.unpin(&at);
        // the entry in the cache has the outputs of both
        if let Some(k) = self.kept.get_mut(&key)
            && let Some(ports) = &mut k.ports
        {
            ports.extend(old.ports.into_iter().flatten());
        }
    }

    /// Takes over the results of a later pass.
    pub(crate) fn absorb(&mut self, mut later: Self) {
        for (key, step) in later.kept.drain() {
            self.hold(key, step);
        }
        self.prepares += later.prepares;
        self.peak_kept = self.peak_kept.max(later.peak_kept);
        self.peak_reserved = self.peak_reserved.max(later.peak_reserved);
    }

    /// Gives `key` back: no step reads it any more.
    fn let_go(&mut self, key: &CacheKey) {
        if let Some(k) = self.kept.remove(key) {
            self.cache.unpin(&k.at);
            self.cache.remove_unpinned(&k.at);
        }
    }
}

impl Drop for ContextPins {
    fn drop(&mut self) {
        for k in self.kept.values() {
            self.cache.unpin(&k.at);
            // nobody else knows the key of a part
            if k.ports.is_some() {
                self.cache.remove_unpinned(&k.at);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------------------------

/// `r` in tiles of about `tile_px` pixels: equal parts, without thin strips at the edges.
pub fn even_tiles(r: &Region, tile_px: u32) -> Vec<Region> {
    let cuts = |from: i64, len: u32| -> Vec<i64> {
        let t = tile_px.max(1);
        let n = i64::from(len.saturating_sub(t / 8).div_ceil(t).max(1));
        let inner = (1..n).map(|i| {
            let at = from + i64::from(len) * i / n;
            (at + CUT_ALIGN / 2).div_euclid(CUT_ALIGN) * CUT_ALIGN
        });
        let end = from + i64::from(len);
        let mut v = vec![from];
        v.extend(inner.filter(|c| *c > from && *c < end));
        v.push(end);
        v.dedup();
        v
    };
    let [x0, y0] = r.world_px();
    let (xs, ys) = (cuts(x0, r.w), cuts(y0, r.h));
    let mut out = Vec::new();
    for y in ys.windows(2) {
        for x in xs.windows(2) {
            let (w, h) = ((x[1] - x[0]) as u32, (y[1] - y[0]) as u32);
            out.push(Region::on_grid(r.px, x[0], y[0], w, h));
        }
    }
    out
}

/// A step result by its key and node: two equal nodes have steps with equal keys.
type ResultId = (CacheKey, NodeId);

/// A node at one pixel size (its bits).
type GroupId = (NodeId, u64);

/// A part of the pass that runs as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Item {
    Group(usize),
    Prepare(usize),
}

/// A whole field of a simulation size that a `prepare` or a tile reads.
struct Coarse {
    /// In the normal plan; it is in the cache under [`part_key`].
    key: CacheKey,
    /// The group that it comes from, and the region there.
    group: usize,
    from: Region,
    /// The region of the result: `from`, or the same area in larger pixels.
    to: Region,
    mode: AdaptMode,
    ports: BTreeSet<String>,
    readers: BTreeSet<Item>,
    /// The tiles of the build read it.
    stays: bool,
}

impl Coarse {
    fn is_reduced(&self) -> bool {
        self.from != self.to
    }
}

struct Prepare {
    key: CacheKey,
    node: NodeId,
    /// The `prepare` step and its inputs.
    plan: Plan,
    inputs: BTreeSet<usize>,
    readers: BTreeSet<Item>,
    stays: bool,
}

/// A region of a group that a tile reads.
struct Read {
    /// In the cache.
    key: CacheKey,
    group: usize,
    region: Region,
    ports: BTreeSet<String>,
}

struct Tile {
    region: Region,
    /// What runs for the tile; the results it reads have no inputs here.
    plan: Plan,
    reads: Vec<Read>,
}

struct Group {
    node: NodeId,
    type_id: String,
    needs: Vec<Region>,
    ports: BTreeSet<String>,
    tiles: Vec<Tile>,
    /// It has one tile, for paths and points.
    vector: bool,
    /// What all its tiles read, besides regions of other groups.
    prepares: BTreeSet<usize>,
    coarse: BTreeSet<usize>,
    /// Who reads its tiles as they are.
    readers: BTreeSet<Item>,
}

/// The plan of a context pass (pure).
pub struct ContextLayout {
    groups: Vec<Group>,
    coarse: Vec<Coarse>,
    prepares: Vec<Prepare>,
    order: Vec<Item>,
    opts: EvalOpts,
}

/// Why a build cannot use the pass: it then works as before.
#[derive(Debug)]
enum Unfit {
    /// A step that cannot run: the normal request reports it.
    Invalid,
    /// A node that must not be made in tiles here.
    Whole,
    Eval(EvalError),
}

impl From<EvalError> for Unfit {
    fn from(e: EvalError) -> Self {
        Self::Eval(e)
    }
}

/// How a step reads another one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Via {
    Input,
    Coarse,
    Simulation,
}

/// The source, its region and the mode of step `i`, when that only makes pixels larger by a whole
/// number: each tile of the source then gives its own part of the result.
fn reduction(plan: &Plan, i: StepId) -> Option<(StepId, Region, AdaptMode)> {
    let st = &plan.steps[i];
    let StepKind::Resample {
        source,
        mode,
        delta,
    } = &st.kind
    else {
        return None;
    };
    let finer = &plan.steps[*source].region;
    let k = st.region.px / finer.px;
    let whole = k >= 2.0 && k <= CUT_ALIGN as f64 && k.fract() == 0.0;
    if !whole || CUT_ALIGN % k as i64 != 0 || !delta.is_empty() {
        return None;
    }
    let from = st.region.refine(k as u32);
    finer
        .contains_region(&from)
        .then_some((*source, from, *mode))
}

/// Every step that `st` reads, with the port (`None`: all of them).
fn reads_of(st: &Step) -> Vec<(StepId, Option<&str>, Via)> {
    let mut v = Vec::new();
    for s in st.inputs.iter().flat_map(|b| &b.sources) {
        v.push((s.step, Some(s.port.as_str()), Via::Input));
    }
    for (_, s) in &st.coarse {
        v.push((s.step, Some(s.port.as_str()), Via::Coarse));
    }
    v.extend(st.global.map(|g| (g, None, Via::Simulation)));
    v.extend(st.parent.map(|p| (p, None, Via::Input)));
    let mask = st.mask.iter();
    v.extend(mask.map(|s| (s.step, Some(s.port.as_str()), Via::Input)));
    if let StepKind::Resample { source, delta, .. } = &st.kind {
        v.push((*source, None, Via::Input));
        for (_, s) in delta {
            v.push((s.step, Some(s.port.as_str()), Via::Input));
        }
    }
    v
}

/// The part of `plan` that `target` needs when the steps of `stop` are in the cache: states under
/// their own key, other results under [`part_key`]. Those steps lose their inputs: they can only
/// be read, and give an error when they are not there.
fn cut(plan: &Plan, target: StepId, stop: &BTreeSet<StepId>) -> Plan {
    let mut keep = BTreeSet::new();
    let mut open = vec![target];
    while let Some(i) = open.pop() {
        if keep.insert(i) && !stop.contains(&i) {
            open.extend(plan.steps[i].deps());
        }
    }
    let at: BTreeMap<StepId, StepId> = keep.iter().enumerate().map(|(n, i)| (*i, n)).collect();
    let steps = keep.iter().map(|i| {
        let mut s = plan.steps[*i].clone();
        if stop.contains(i) {
            if s.kind != StepKind::Prepare {
                s.key = part_key(&s.key);
            }
            s.kind = StepKind::Invalid(NodeError::Failed("a kept result is gone".into()));
            (s.inputs, s.coarse, s.global, s.parent, s.mask) = Default::default();
        }
        for r in (s.inputs.iter_mut().flat_map(|b| &mut b.sources))
            .chain(s.coarse.iter_mut().map(|(_, r)| r))
            .chain(&mut s.mask)
        {
            r.step = at[&r.step];
        }
        s.global = s.global.map(|g| at[&g]);
        s.parent = s.parent.map(|p| at[&p]);
        if let StepKind::Resample { source, delta, .. } = &mut s.kind {
            *source = at[&*source];
            delta.iter_mut().for_each(|(_, r)| r.step = at[&r.step]);
        }
        s
    });
    Plan {
        steps: steps.collect(),
        target: at[&target],
        port: plan.port.clone(),
        region: plan.steps[target].region,
        notices: Vec::new(),
        fused: Vec::new(),
        roots: Vec::new(),
    }
}

struct Builder<'a> {
    engine: &'a Engine,
    g: &'a GraphSnapshot,
    /// Pixel size of the build.
    px: f64,
    /// Edge of the tiles of the groups.
    tile_px: u32,
    /// Nodes whose tiles are kept for the nodes after them.
    kept: HashSet<NodeId>,
    groups: Vec<Group>,
    group_ids: HashMap<GroupId, usize>,
    coarse: Vec<Coarse>,
    coarse_ids: HashMap<ResultId, usize>,
    prepares: Vec<Prepare>,
    prepare_ids: HashMap<ResultId, usize>,
    /// What the tiles of the build read from each step, as an input.
    wanted: HashMap<ResultId, Demand>,
}

impl ContextLayout {
    /// The pass for a build that makes `targets`, in tiles of about `tile_px` pixels
    /// ([`CONTEXT_TILE_PX`]; tests use smaller ones). `None`: nothing to make before the tiles, or the
    /// build must work the old way.
    pub fn new(
        engine: &Engine,
        g: &GraphSnapshot,
        opts: &EvalOpts,
        targets: &[(PortRef, Region)],
        tile_px: u32,
    ) -> Result<Option<Self>, EvalError> {
        match Self::build(engine, g, opts, targets, tile_px) {
            Ok(l) => Ok(Some(l).filter(|l| !l.order.is_empty())),
            Err(Unfit::Invalid | Unfit::Whole) => Ok(None),
            Err(Unfit::Eval(e)) => Err(e),
        }
    }

    fn build(
        engine: &Engine,
        g: &GraphSnapshot,
        opts: &EvalOpts,
        targets: &[(PortRef, Region)],
        tile_px: u32,
    ) -> Result<Self, Unfit> {
        let Some((_, first)) = targets.first() else {
            return Err(Unfit::Invalid);
        };
        let order = order_of(engine, g, targets.iter().map(|(t, _)| t.node));
        let cpu = EvalOpts {
            compute: None,
            progress: None,
            ..opts.clone()
        };
        let mut b = Builder {
            engine,
            g,
            px: first.px,
            tile_px,
            kept: kept_nodes(engine, g, &order),
            groups: Vec::new(),
            group_ids: HashMap::new(),
            coarse: Vec::new(),
            coarse_ids: HashMap::new(),
            prepares: Vec::new(),
            prepare_ids: HashMap::new(),
            wanted: HashMap::new(),
        };
        // The backends do not matter: only what runs on the CPU is read from these plans.
        for (target, region) in targets {
            let snap = Engine::snapshot(opts, *region);
            let plan = engine.plan_with(g, target, *region, opts, &snap)?;
            b.read_build_tile(&plan)?;
        }
        b.add_wanted_ports();
        for node in order.iter().rev() {
            // The largest pixels first: these tiles can read the finer ones of the same node.
            let mut planned = BTreeSet::new();
            loop {
                let of_node = (0..b.groups.len()).filter(|i| b.groups[*i].node == *node);
                let px = |i: &usize| b.groups[*i].needs[0].px;
                let next = (of_node.filter(|i| !planned.contains(i)))
                    .max_by(|x, y| px(x).total_cmp(&px(y)));
                let Some(i) = next else { break };
                planned.insert(i);
                b.plan_group(i, &cpu)?;
            }
        }
        let mut layout = Self {
            groups: b.groups,
            coarse: b.coarse,
            prepares: b.prepares,
            order: Vec::new(),
            opts: cpu,
        };
        layout.sort();
        Ok(layout)
    }

    /// The items that `item` reads.
    fn inputs(&self, item: Item) -> BTreeSet<Item> {
        let of_coarse = |c: &usize| Item::Group(self.coarse[*c].group);
        match item {
            Item::Prepare(p) => self.prepares[p].inputs.iter().map(of_coarse).collect(),
            Item::Group(i) => {
                let g = &self.groups[i];
                let tiles = g.tiles.iter().flat_map(|t| &t.reads);
                (g.coarse.iter().map(of_coarse))
                    .chain(g.prepares.iter().map(|p| Item::Prepare(*p)))
                    .chain(tiles.map(|r| Item::Group(r.group)))
                    .collect()
            }
        }
    }

    /// Inputs first, from the results that the build reads.
    fn sort(&mut self) {
        let ends = (self.prepares.iter().enumerate())
            .filter(|(_, p)| p.stays)
            .map(|(i, _)| Item::Prepare(i))
            .chain(
                (self.coarse.iter())
                    .filter(|c| c.stays)
                    .map(|c| Item::Group(c.group)),
            );
        let mut seen = BTreeSet::new();
        let mut order = Vec::new();
        // (item, its inputs are in the order already)
        let mut open: Vec<(Item, bool)> = ends.map(|i| (i, false)).collect();
        open.reverse();
        while let Some((item, ready)) = open.pop() {
            if ready {
                order.push(item);
            } else if seen.insert(item) {
                open.push((item, true));
                open.extend(self.inputs(item).into_iter().rev().map(|i| (i, false)));
            }
        }
        self.order = order;
    }
}

/// The nodes before `targets` and these themselves, inputs first.
fn order_of(
    engine: &Engine,
    g: &GraphSnapshot,
    targets: impl Iterator<Item = NodeId>,
) -> Vec<NodeId> {
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    let mut open: Vec<(NodeId, bool)> = targets.map(|n| (n, false)).collect();
    while let Some((n, ready)) = open.pop() {
        if ready {
            order.push(n);
        } else if seen.insert(n) {
            open.push((n, true));
            open.extend(wires(engine, g, n).into_iter().map(|p| (p.node, false)));
        }
    }
    order
}

/// The outputs that `node` reads.
fn wires(engine: &Engine, g: &GraphSnapshot, node: NodeId) -> Vec<PortRef> {
    let spec = (g.node(node)).and_then(|d| engine.registry().spec(&d.type_id));
    let inputs = spec.iter().flat_map(|s| s.inputs).map(|i| i.id);
    let mut v: Vec<PortRef> = inputs
        .chain(std::iter::once(MASK_PORT))
        .flat_map(|i| g.inputs(node, i))
        .cloned()
        .collect();
    v.dedup();
    v
}

/// The nodes whose tiles are kept: all but those that cost little and that only one node reads.
fn kept_nodes(engine: &Engine, g: &GraphSnapshot, nodes: &[NodeId]) -> HashSet<NodeId> {
    let mut readers: HashMap<NodeId, BTreeSet<NodeId>> = HashMap::new();
    for n in nodes {
        for p in wires(engine, g, *n) {
            readers.entry(p.node).or_default().insert(*n);
        }
    }
    let light = |n: &NodeId| {
        let spec = (g.node(*n)).and_then(|d| engine.registry().spec(&d.type_id));
        spec.is_some_and(|s| s.locality == Locality::Pointwise)
            && readers.get(n).is_none_or(|r| r.len() < 2)
    };
    nodes.iter().filter(|n| !light(n)).copied().collect()
}

impl Builder<'_> {
    fn spec(&self, type_id: &str) -> Option<&'static NodeSpec> {
        self.engine.registry().spec(type_id)
    }

    /// What a tile of the build reads from the pass.
    fn read_build_tile(&mut self, plan: &Plan) -> Result<(), Unfit> {
        let mut seen = vec![false; plan.steps.len()];
        let mut open = vec![plan.target];
        let mut kept = BTreeSet::new();
        while let Some(i) = open.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            for (d, port, via) in reads_of(&plan.steps[i]) {
                match via {
                    Via::Input => open.push(d),
                    Via::Coarse => {
                        let c = self.coarse(plan, d, port)?;
                        self.coarse[c].stays = true;
                        kept.insert(d);
                    }
                    Via::Simulation => {
                        let p = self.prepare(plan, d)?;
                        self.prepares[p].stays = true;
                        kept.insert(d);
                    }
                }
            }
        }
        let reads = demands(plan, Demand::of([&plan.port]), |i, _| kept.contains(&i));
        for (s, d) in plan.steps.iter().zip(reads) {
            if let Some(d) = d {
                self.wanted.entry((s.key, s.node)).or_default().add(&d);
            }
        }
        Ok(())
    }

    /// A whole field can also be the normal input of a step. It then has what both read.
    fn add_wanted_ports(&mut self) {
        for (id, c) in &self.coarse_ids {
            if let Some(d) = self.wanted.get(id) {
                let c = &mut self.coarse[*c];
                self.groups[c.group].ports.extend(d.ports.iter().cloned());
                c.ports.extend(d.ports.iter().cloned());
            }
        }
        self.wanted = HashMap::new();
    }

    fn group(&mut self, node: NodeId, type_id: &str, px: f64) -> usize {
        let groups = &mut self.groups;
        *self
            .group_ids
            .entry((node, px.to_bits()))
            .or_insert_with(|| {
                groups.push(Group {
                    node,
                    type_id: type_id.to_string(),
                    needs: Vec::new(),
                    ports: BTreeSet::new(),
                    tiles: Vec::new(),
                    vector: false,
                    prepares: BTreeSet::new(),
                    coarse: BTreeSet::new(),
                    readers: BTreeSet::new(),
                });
                groups.len() - 1
            })
    }

    /// `region` of the step `i` of `plan` is a region of a group.
    fn need(&mut self, plan: &Plan, i: StepId, region: Region) -> Result<usize, Unfit> {
        let st = &plan.steps[i];
        if matches!(st.kind, StepKind::Invalid(_)) {
            return Err(Unfit::Invalid);
        }
        if self.spec(&st.type_id).is_some_and(|s| s.whole_context) {
            return Err(Unfit::Whole);
        }
        let g = self.group(st.node, &st.type_id, st.region.px);
        if !self.groups[g].needs.contains(&region) {
            self.groups[g].needs.push(region);
        }
        Ok(g)
    }

    /// The whole field that step `i` of `plan` gives to a simulation or to `ctx.coarse`.
    fn coarse(&mut self, plan: &Plan, i: StepId, port: Option<&str>) -> Result<usize, Unfit> {
        let st = &plan.steps[i];
        let reduced = reduction(plan, i);
        let (source, from, mode) = reduced.unwrap_or((i, st.region, AdaptMode::ByRule));
        let id = (st.key, st.node);
        let c = match self.coarse_ids.get(&id) {
            Some(c) => *c,
            None => {
                let group = self.need(plan, source, from)?;
                self.coarse.push(Coarse {
                    key: st.key,
                    group,
                    from,
                    to: st.region,
                    mode,
                    ports: BTreeSet::new(),
                    readers: BTreeSet::new(),
                    stays: false,
                });
                self.coarse_ids.insert(id, self.coarse.len() - 1);
                self.coarse.len() - 1
            }
        };
        let group = &mut self.groups[self.coarse[c].group];
        if let Some(p) = port {
            group.ports.insert(p.to_string());
            self.coarse[c].ports.insert(p.to_string());
        }
        Ok(c)
    }

    fn prepare(&mut self, plan: &Plan, i: StepId) -> Result<usize, Unfit> {
        let st = &plan.steps[i];
        let id = (st.key, st.node);
        if let Some(p) = self.prepare_ids.get(&id) {
            return Ok(*p);
        }
        let mut inputs = BTreeSet::new();
        let mut stop = BTreeSet::new();
        for (d, port, _) in reads_of(st) {
            inputs.insert(self.coarse(plan, d, port)?);
            stop.insert(d);
        }
        let p = self.prepares.len();
        for c in &inputs {
            self.coarse[*c].readers.insert(Item::Prepare(p));
        }
        self.prepares.push(Prepare {
            key: st.key,
            node: st.node,
            plan: cut(plan, i, &stop),
            inputs,
            readers: BTreeSet::new(),
            stays: false,
        });
        self.prepare_ids.insert(id, p);
        Ok(p)
    }

    /// Cut group `i` into tiles and find what they read. All its readers are known by now.
    fn plan_group(&mut self, i: usize, opts: &EvalOpts) -> Result<(), Unfit> {
        let (node, needs) = (self.groups[i].node, self.groups[i].needs.clone());
        let Some(bounds) = bounding_region(&needs) else {
            return Err(Unfit::Invalid);
        };
        self.check_world_fields(node, &bounds, opts)?;
        let Some(port) = self.groups[i].ports.first().cloned() else {
            return Err(Unfit::Invalid);
        };
        let target = PortRef::new(node, &port);
        let spec = (self.g.node(node)).and_then(|d| self.spec(&d.type_id));
        let raster = |p: &String| {
            let kind = spec.and_then(|s| s.output(p)).map(|o| o.kind);
            kind.is_none_or(|k| k == PortKind::Masks || k.field_kind().is_some())
        };
        let vector = !self.groups[i].ports.iter().any(raster);
        self.groups[i].vector = vector;
        let tiles = if vector {
            let mut small = even_tiles(&needs[0], self.tile_px.min(VECTOR_TILE_PX));
            small.truncate(1);
            small
        } else {
            even_tiles(&bounds, self.tile_px)
        };
        for region in tiles {
            if !needs.iter().any(|n| n.intersect(&region).is_some()) {
                continue;
            }
            let snap = Engine::snapshot(opts, region);
            let plan = self
                .engine
                .plan_with(self.g, &target, region, opts, &snap)?;
            self.plan_tile(i, &plan)?;
        }
        Ok(())
    }

    /// A tile of the build reads a wide footprint from a world field of at most
    /// [`WORLD_FIELD_MAX_RES`] pixels, with colour as 16-bit float. A group on the grid of the
    /// build would not, so such a build works the old way.
    fn check_world_fields(
        &self,
        node: NodeId,
        bounds: &Region,
        opts: &EvalOpts,
    ) -> Result<(), Unfit> {
        let on_build_grid = bounds.px == self.px;
        let spec = (self.g.node(node)).and_then(|d| self.spec(&d.type_id));
        let pull = spec.filter(|s| s.locality == Locality::Pull);
        let Some(spec) = pull.filter(|_| on_build_grid) else {
            return Ok(());
        };
        let fine = res_of(&opts.world, bounds) > f64::from(WORLD_FIELD_MAX_RES) + 0.5;
        let colour = |k: Option<crate::field::FieldKind>| k == Some(crate::field::FieldKind::Color);
        if fine || spec.inputs.iter().any(|i| colour(i.kind.field_kind())) {
            return Err(Unfit::Whole);
        }
        Ok(())
    }

    /// A tile that is a finer field of the same node in larger pixels.
    fn plan_reduced_tile(&mut self, group: usize, plan: &Plan) -> Result<(), Unfit> {
        for port in self.groups[group].ports.clone() {
            let c = self.coarse(plan, plan.target, Some(&port))?;
            self.coarse[c].readers.insert(Item::Group(group));
            self.groups[group].coarse.insert(c);
        }
        self.groups[group].tiles.push(Tile {
            region: plan.region,
            plan: cut(plan, plan.target, &BTreeSet::from([plan.target])),
            reads: Vec::new(),
        });
        Ok(())
    }

    fn plan_tile(&mut self, group: usize, plan: &Plan) -> Result<(), Unfit> {
        let own = self.groups[group].node;
        let me = Item::Group(group);
        if reduction(plan, plan.target).is_some() {
            return self.plan_reduced_tile(group, plan);
        }
        let mut stop = BTreeSet::new();
        let mut read: BTreeMap<StepId, BTreeSet<String>> = BTreeMap::new();
        let mut seen = vec![false; plan.steps.len()];
        let mut open = vec![plan.target];
        while let Some(i) = open.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            let st = &plan.steps[i];
            if matches!(st.kind, StepKind::Invalid(_)) {
                return Err(Unfit::Invalid);
            }
            for (d, port, via) in reads_of(st) {
                match via {
                    Via::Coarse => {
                        let c = self.coarse(plan, d, port)?;
                        self.coarse[c].readers.insert(me);
                        self.groups[group].coarse.insert(c);
                        stop.insert(d);
                    }
                    Via::Simulation => {
                        let p = self.prepare(plan, d)?;
                        self.prepares[p].readers.insert(me);
                        self.groups[group].prepares.insert(p);
                        stop.insert(d);
                    }
                    Via::Input => {
                        let s = &plan.steps[d];
                        let from_tiles = s.node != own && s.store && self.kept.contains(&s.node);
                        if from_tiles {
                            read.entry(d).or_default().extend(port.map(str::to_string));
                            stop.insert(d);
                        } else {
                            open.push(d);
                        }
                    }
                }
            }
        }
        // A whole field that a step of the tile also reads as a normal input must have its ports.
        let want = Demand::of(&self.groups[group].ports);
        let demands = demands(plan, want, |i, _| stop.contains(&i));
        for i in stop.iter().filter(|i| !read.contains_key(i)) {
            let d = demands[*i].clone().unwrap_or_default();
            if let Some(c) = self
                .coarse_ids
                .get(&(plan.steps[*i].key, plan.steps[*i].node))
            {
                if d.all {
                    return Err(Unfit::Whole);
                }
                let c = &mut self.coarse[*c];
                self.groups[c.group].ports.extend(d.ports.iter().cloned());
                c.ports.extend(d.ports);
            }
        }
        let mut reads = Vec::with_capacity(read.len());
        for (d, ports) in read {
            let from = self.need(plan, d, plan.steps[d].region)?;
            self.groups[from].ports.extend(ports.iter().cloned());
            self.groups[from].readers.insert(me);
            reads.push(Read {
                key: part_key(&plan.steps[d].key),
                group: from,
                region: plan.steps[d].region,
                ports,
            });
        }
        self.groups[group].tiles.push(Tile {
            region: plan.region,
            plan: cut(plan, plan.target, &stop),
            reads,
        });
        Ok(())
    }
}

/// The memory that a context pass must have ([`ContextLayout::need`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContextNeed {
    /// The most bytes at one moment, without the kept tiles.
    pub peak: u64,
    /// The node that runs at that moment.
    pub node: Option<NodeId>,
    /// The results that stay for the tiles of the build.
    pub stays: u64,
    /// The most bytes of kept tiles. What the memory has no room for goes to the disk.
    pub kept: u64,
    pub largest_job: u64,
}

impl ContextNeed {
    fn at(&mut self, bytes: u64, node: NodeId) {
        if bytes > self.peak {
            (self.peak, self.node) = (bytes, Some(node));
        }
    }
}

/// The bytes of `ports` of a node on `region`.
pub(crate) fn port_bytes<'a>(
    spec: Option<&NodeSpec>,
    region: &Region,
    ports: impl IntoIterator<Item = &'a String>,
) -> u64 {
    let Some(spec) = spec else { return 0 };
    let outputs = ports.into_iter().filter_map(|p| spec.output(p));
    let layers = outputs.map(|o| match o.kind.field_kind() {
        Some(k) => u64::from(k.channels()),
        None if o.kind == PortKind::Masks => u64::from(spec.mask_maps),
        None => 0,
    });
    layer_bytes(region, 1, layers.sum())
}

impl ContextLayout {
    /// The results that stay, by their keys in the normal plan.
    pub fn kept_keys(&self) -> HashSet<CacheKey> {
        let prepares = self.prepares.iter().filter(|p| p.stays).map(|p| p.key);
        let coarse = self.coarse.iter().filter(|c| c.stays).map(|c| c.key);
        prepares.chain(coarse).collect()
    }

    /// The memory of the pass with `window` tiles at the same time.
    pub fn need(&self, reg: &Registry, window: u32) -> ContextNeed {
        let mut need = ContextNeed::default();
        let spec = |g: usize| reg.spec(&self.groups[g].type_id);
        let coarse = |c: &Coarse| port_bytes(spec(c.group), &c.to, &c.ports);
        let loaded = |v: &BTreeSet<usize>| v.iter().map(|c| coarse(&self.coarse[*c])).sum::<u64>();
        let state = |p: &Prepare| {
            state_bytes(
                reg.spec(&p.plan.steps[p.plan.target].type_id),
                &p.plan.steps[p.plan.target],
            )
        };
        let tiles = |g: usize| {
            let px: u64 = self.groups[g]
                .tiles
                .iter()
                .map(|t| t.region.pixel_count())
                .sum();
            let one = Region {
                w: 1,
                h: 1,
                ..self.groups[g].needs[0]
            };
            px * port_bytes(spec(g), &one, &self.groups[g].ports)
        };
        let held = |c: &Coarse| if c.is_reduced() { coarse(c) } else { 0 };
        // the item after which each result goes
        let mut last: BTreeMap<Item, usize> = BTreeMap::new();
        for (n, item) in self.order.iter().enumerate() {
            last.insert(*item, n);
        }
        let end = |readers: &BTreeSet<Item>, stays: bool| {
            let of = readers.iter().filter_map(|i| last.get(i).copied()).max();
            if stays {
                self.order.len()
            } else {
                of.unwrap_or(0)
            }
        };
        let mut states: Vec<(usize, u64)> = Vec::new();
        let mut kept: Vec<(usize, u64)> = Vec::new();
        for (n, item) in self.order.iter().enumerate() {
            let now: u64 = states.iter().map(|(_, b)| b).sum();
            match *item {
                Item::Prepare(i) => {
                    let p = &self.prepares[i];
                    let job = own_need(reg, &p.plan);
                    need.largest_job = need.largest_job.max(job);
                    need.at(now + loaded(&p.inputs) + job, p.node);
                    states.push((end(&p.readers, p.stays), state(p)));
                }
                Item::Group(i) => {
                    let g = &self.groups[i];
                    let fixed = now + loaded(&g.coarse);
                    for w in g.tiles.chunks(window.max(1) as usize) {
                        let mut seen = HashSet::new();
                        let reads = w.iter().flat_map(|t| &t.reads);
                        let reads = reads.filter(|r| seen.insert(r.key));
                        let read = reads.map(|r| port_bytes(spec(r.group), &r.region, &r.ports));
                        let read: u64 = read.sum();
                        let jobs = w.iter().map(|t| own_need(reg, &t.plan));
                        let jobs: u64 = jobs
                            .inspect(|j| need.largest_job = need.largest_job.max(*j))
                            .sum();
                        need.at(fixed + read + jobs, g.node);
                    }
                    let of_group = |c: &&Coarse| c.group == i;
                    for c in self.coarse.iter().filter(of_group) {
                        kept.push((end(&c.readers, c.stays), held(c)));
                    }
                    let whole = self
                        .coarse
                        .iter()
                        .filter(of_group)
                        .filter(|c| !c.is_reduced());
                    let whole = whole.map(|c| end(&c.readers, c.stays)).max();
                    if whole.is_some() || !g.readers.is_empty() {
                        kept.push((end(&g.readers, false).max(whole.unwrap_or(0)), tiles(i)));
                    }
                }
            }
            need.kept = need.kept.max(kept.iter().map(|(_, b)| b).sum());
            states.retain(|(e, _)| *e > n);
            kept.retain(|(e, _)| *e > n);
        }
        let fields = self.coarse.iter().filter(|c| c.stays).map(coarse);
        let of_states = self.prepares.iter().filter(|p| p.stays).map(state);
        need.stays = fields.chain(of_states).sum();
        if need.stays > need.peak {
            need.peak = need.stays;
        }
        need
    }
}

/// The memory of the steps of `plan` that run; what it only reads is counted by the caller.
fn own_need(reg: &Registry, plan: &Plan) -> u64 {
    let uses = plan.steps.iter().map(|s| match s.kind {
        StepKind::Invalid(_) => StepUse::Held,
        _ => StepUse::Run,
    });
    let need = plan_need(reg, plan, &uses.collect::<Vec<_>>());
    need.bytes
}

// ---------------------------------------------------------------------------------------------
// The pass
// ---------------------------------------------------------------------------------------------

/// How a context pass runs.
pub struct ContextRun<'a> {
    pub exec: &'a ParallelExecutor,
    /// Tiles at the same time.
    pub window: u32,
    /// Where kept tiles go when the memory is full.
    pub spill: Option<SpillDir>,
    /// The hook of its progress.
    pub progress: Option<crate::eval::progress::ProgressHook>,
    pub cancel: &'a CancelToken,
}

/// The state of a running pass.
struct Pass<'a> {
    l: &'a ContextLayout,
    run: &'a ContextRun<'a>,
    opts: EvalOpts,
    progress: Option<Arc<NodeProgress>>,
    bank: Bank,
    pins: ContextPins,
    /// The first unit of each group and each reduced field in the bank.
    first_tile: Vec<usize>,
    first_piece: Vec<usize>,
    /// Items that still read the coarse field / the state.
    coarse_left: Vec<usize>,
    states_left: Vec<usize>,
}

impl ContextLayout {
    /// Run the pass. An error names the node that failed.
    pub fn run(&self, run: &ContextRun<'_>) -> Result<ContextPins, EvalError> {
        let cache = run.exec.engine().cache().clone();
        let mut opts = self.opts.clone();
        let hook = run.progress.as_ref();
        let begun = hook.and_then(|h| h.begin_tiled(|| self.work(run.window).concat()));
        let progress = begun.map(|(hook, p)| {
            opts.progress = Some(hook);
            p
        });
        let mut at = 0;
        let mut units = |n: usize| {
            at += n;
            at - n
        };
        let first_tile = self.groups.iter().map(|g| units(g.tiles.len())).collect();
        let first_piece = (self.coarse.iter())
            .map(|c| units(self.groups[c.group].tiles.len()))
            .collect();
        let pass = Pass {
            l: self,
            run,
            opts,
            progress,
            bank: Bank::new(run.spill.clone()),
            pins: ContextPins::new(cache),
            first_tile,
            first_piece,
            coarse_left: (self.coarse.iter())
                .map(|c| c.readers.len() + usize::from(c.stays))
                .collect(),
            states_left: (self.prepares.iter())
                .map(|p| p.readers.len() + usize::from(p.stays))
                .collect(),
        };
        pass.finish()
    }

    /// The nodes of the steps of each batch, for the progress.
    fn work(&self, window: u32) -> Vec<Vec<NodeId>> {
        let nodes = |p: &Plan| -> Vec<NodeId> {
            let runs = |s: &&Step| is_node_work(s) && !matches!(s.kind, StepKind::Invalid(_));
            p.steps.iter().filter(runs).map(|s| s.node).collect()
        };
        let mut v = Vec::new();
        for item in &self.order {
            match item {
                Item::Prepare(p) => v.push(nodes(&self.prepares[*p].plan)),
                Item::Group(g) => v.extend(
                    (self.groups[*g].tiles.chunks(window.max(1) as usize))
                        .map(|w| w.iter().flat_map(|t| nodes(&t.plan)).collect()),
                ),
            }
        }
        v
    }
}

impl Pass<'_> {
    fn finish(mut self) -> Result<ContextPins, EvalError> {
        let l = self.l;
        for item in &l.order {
            if self.run.cancel.is_cancelled() {
                return Err(EvalError::Cancelled);
            }
            match *item {
                Item::Group(g) => self.run_group(g)?,
                Item::Prepare(p) => self.run_prepare(p)?,
            }
        }
        for (i, c) in l.coarse.iter().enumerate().filter(|(_, c)| c.stays) {
            self.load_coarse(i)?;
            self.release_coarse(i);
            debug_assert!(self.pins.kept.contains_key(&c.key));
        }
        self.pins.peak_kept = self.bank.peak();
        Ok(self.pins)
    }

    /// The outputs under `key` that are in the cache now.
    fn loaded(&self, key: &CacheKey) -> Option<Arc<Outputs>> {
        let cache = self.run.exec.engine().cache();
        (cache.get(key)).and_then(|v| v.as_outputs().cloned())
    }

    /// Put `outputs` into the cache and pin them. Another reader can have other ports of the same
    /// step there: these stay.
    fn insert(&mut self, key: CacheKey, mut outputs: Outputs) {
        for (port, d) in self.loaded(&key).iter().flat_map(|o| o.iter()) {
            outputs.entry(port.clone()).or_insert_with(|| d.clone());
        }
        let cache = self.run.exec.engine().cache();
        cache.insert_held(key, CacheValue::Outputs(Arc::new(outputs)));
    }

    /// The units of the tiles of `group` that `region` needs, in the bank from `first` on.
    fn units(&self, group: usize, first: usize, region: &Region) -> Vec<usize> {
        let g = &self.l.groups[group];
        (g.tiles.iter().enumerate())
            .filter(|(_, t)| g.vector || t.region.intersect(region).is_some())
            .map(|(n, _)| first + n)
            .collect()
    }

    /// Put coarse field `i` into the cache, pinned.
    fn load_coarse(&mut self, i: usize) -> Result<(), EvalError> {
        let c = &self.l.coarse[i];
        let held = self.pins.kept.get(&c.key).and_then(|k| k.ports.as_ref());
        if held.is_some_and(|p| c.ports.is_subset(p)) {
            return Ok(());
        }
        let g = &self.l.groups[c.group];
        let (first, whole) = if c.is_reduced() {
            (self.first_piece[i], &c.to)
        } else {
            (self.first_tile[c.group], &c.from)
        };
        let units = self.units(c.group, first, &c.from);
        let outputs = self.assemble(units, &c.ports, *whole, g.node)?;
        let at = part_key(&c.key);
        self.insert(at, outputs);
        let ports = Some(c.ports.clone());
        self.pins.hold(c.key, KeptStep { at, ports });
        Ok(())
    }

    fn assemble(
        &self,
        units: impl IntoIterator<Item = usize>,
        ports: &BTreeSet<String>,
        region: Region,
        node: NodeId,
    ) -> Result<Outputs, EvalError> {
        let gone = || NodeError::Contract(format!("no kept tiles for {region:?}"));
        (self.bank.assemble(units, Some(ports), region))
            .and_then(|o| o.ok_or_else(gone))
            .map_err(|error| EvalError::Node { node, error })
    }

    /// One reader of coarse field `i` has run.
    fn release_coarse(&mut self, i: usize) {
        let c = &self.l.coarse[i];
        self.coarse_left[i] = self.coarse_left[i].saturating_sub(1);
        let first = if c.is_reduced() {
            self.first_piece[i]
        } else {
            self.first_tile[c.group]
        };
        (0..self.l.groups[c.group].tiles.len()).for_each(|n| self.bank.release(first + n));
    }

    fn run_prepare(&mut self, i: usize) -> Result<(), EvalError> {
        let p = &self.l.prepares[i];
        for c in &p.inputs {
            self.load_coarse(*c)?;
        }
        // The state must be there for all that reads it, also when the memory is very small.
        let cache = self.run.exec.engine().cache().clone();
        cache.pin_when_stored(p.key);
        let ran = self.batch(std::slice::from_ref(&p.plan));
        let state = KeptStep {
            at: p.key,
            ports: None,
        };
        let there = cache.has_come(&p.key);
        if there {
            self.pins.hold(p.key, state);
        }
        ran?;
        if !there {
            let error = NodeError::Failed("the simulation gave no state".into());
            return Err(EvalError::Node {
                node: p.node,
                error,
            });
        }
        self.pins.prepares += 1;
        for c in &p.inputs {
            self.release_coarse(*c);
            self.drop_loaded(*c);
        }
        Ok(())
    }

    /// Coarse field `i` leaves the memory. Its next reader puts it together again.
    fn drop_loaded(&mut self, i: usize) {
        self.pins.let_go(&self.l.coarse[i].key);
    }

    fn run_group(&mut self, i: usize) -> Result<(), EvalError> {
        let g = &self.l.groups[i];
        for c in &g.coarse {
            self.load_coarse(*c)?;
        }
        let as_they_are = |c: &&Coarse| c.group == i && !c.is_reduced();
        let whole = self.l.coarse.iter().filter(as_they_are);
        let readers: usize = whole.map(|c| c.readers.len() + usize::from(c.stays)).sum();
        let readers = (readers + g.readers.len()) as u32;
        let window = self.run.window.max(1) as usize;
        let ports: Vec<String> = g.ports.iter().cloned().collect();
        for (w, tiles) in g.tiles.chunks(window).enumerate() {
            let mut loaded: Vec<CacheKey> = Vec::new();
            let result = self.run_tiles(g.node, tiles, &ports, &mut loaded);
            let cache = self.run.exec.engine().cache().clone();
            for k in &loaded {
                cache.unpin(k);
                cache.remove_unpinned(k);
            }
            for (n, (tile, data)) in tiles.iter().zip(result?).enumerate() {
                let outputs: BTreeMap<String, Data> = ports.iter().cloned().zip(data).collect();
                self.keep_tile(i, w * window + n, tile, outputs, readers)?;
            }
        }
        for r in g
            .tiles
            .iter()
            .flat_map(|t| &t.reads)
            .map(|r| r.group)
            .collect::<BTreeSet<_>>()
        {
            let first = self.first_tile[r];
            (0..self.l.groups[r].tiles.len()).for_each(|n| self.bank.release(first + n));
        }
        for c in &g.coarse {
            self.release_coarse(*c);
            self.drop_loaded(*c);
        }
        for p in &g.prepares {
            self.states_left[*p] = self.states_left[*p].saturating_sub(1);
            if self.states_left[*p] == 0 {
                self.pins.let_go(&self.l.prepares[*p].key);
            }
        }
        Ok(())
    }

    /// The outputs `ports` of each of `tiles`. `loaded` gets the keys of what they read.
    fn run_tiles(
        &mut self,
        node: NodeId,
        tiles: &[Tile],
        ports: &[String],
        loaded: &mut Vec<CacheKey>,
    ) -> Result<Vec<Vec<Data>>, EvalError> {
        let reads = || tiles.iter().flat_map(|t| &t.reads);
        for r in reads() {
            if loaded.contains(&r.key) {
                continue;
            }
            // Another tile can read other ports of the same step.
            let same = reads().filter(|o| o.key == r.key);
            let ports = same.flat_map(|o| o.ports.iter().cloned()).collect();
            let from = &self.l.groups[r.group];
            let first = self.first_tile[r.group];
            let units = self.units(r.group, first, &r.region);
            let outputs = self.assemble(units, &ports, r.region, from.node)?;
            self.insert(r.key, outputs);
            loaded.push(r.key);
        }
        let mut plans = Vec::with_capacity(tiles.len() * ports.len());
        for t in tiles {
            plans.extend(ports.iter().map(|port| Plan {
                port: port.clone(),
                ..t.plan.clone()
            }));
        }
        let mut data = self.batch(&plans)?.into_iter();
        let cache = self.run.exec.engine().cache();
        for t in tiles {
            cache.remove_unpinned(&t.plan.steps[t.plan.target].key);
        }
        let missing = || EvalError::NoOutput {
            node,
            port: ports.first().cloned().unwrap_or_default(),
        };
        let mut out = Vec::with_capacity(tiles.len());
        for _ in tiles {
            let of_tile: Option<Vec<Data>> = ports.iter().map(|_| data.next().flatten()).collect();
            out.push(of_tile.ok_or_else(missing)?);
        }
        Ok(out)
    }

    /// Keep a tile for its readers, and its reduced form for those that read the group in
    /// larger pixels.
    fn keep_tile(
        &mut self,
        group: usize,
        n: usize,
        tile: &Tile,
        outputs: BTreeMap<String, Data>,
        readers: u32,
    ) -> Result<(), EvalError> {
        let (l, engine) = (self.l, self.run.exec.engine());
        let node = l.groups[group].node;
        let spec = engine
            .registry()
            .spec(&tile.plan.steps[tile.plan.target].type_id);
        for (i, c) in l.coarse.iter().enumerate() {
            if c.group != group || !c.is_reduced() {
                continue;
            }
            let part = match tile.region.intersect(&c.from) {
                None if l.groups[group].vector => Some(tile.region),
                part => part,
            };
            let (Some(part), Some(spec)) = (part, spec) else {
                continue;
            };
            let piece = reduce(spec, &outputs, c, part);
            let piece = piece.map_err(|error| EvalError::Node { node, error })?;
            let tile = NewTile {
                unit: self.first_piece[i] + n,
                outputs: piece,
                keys: Vec::new(),
                readers: self.coarse_left[i] as u32,
            };
            self.bank.insert(engine, tile, false);
        }
        let tile = NewTile {
            unit: self.first_tile[group] + n,
            outputs,
            keys: Vec::new(),
            readers,
        };
        self.bank.insert(engine, tile, false);
        Ok(())
    }

    /// Run `plans` as one batch: the output of each (`None`: its target has no such port). The
    /// first node that fails ends the pass.
    fn batch(&mut self, plans: &[Plan]) -> Result<Vec<Option<Data>>, EvalError> {
        let nodes: Vec<NodeId> = {
            let mut seen = HashSet::new();
            let steps = plans.iter().flat_map(|p| &p.steps);
            let runs = steps.filter(|s| is_node_work(s) && !matches!(s.kind, StepKind::Invalid(_)));
            runs.filter(|s| seen.insert((s.key, s.node)))
                .map(|s| s.node)
                .collect()
        };
        if let Some(p) = &self.progress {
            p.phase_start(&nodes);
        }
        let out = (self.run.exec).execute_batch(plans, &self.opts, self.run.cancel);
        if let Some(p) = &self.progress {
            p.phase_done(&nodes);
        }
        self.pins.peak_reserved = self.pins.peak_reserved.max(out.exec.peak_reserved);
        if self.run.cancel.is_cancelled() {
            return Err(EvalError::Cancelled);
        }
        if let Some((node, f)) = out.report.failures.into_iter().next() {
            let error = f.error;
            return Err(EvalError::Node { node, error });
        }
        (out.results.into_iter())
            .map(|r| match r {
                Ok(d) => Ok(Some(d)),
                Err(EvalError::NoOutput { .. }) => Ok(None),
                Err(e) => Err(e),
            })
            .collect()
    }
}

/// What `c` takes from a tile with `outputs`: its ports on `part`, in the pixels of `c`. A map that
/// is not in each tile gives an error later, never zeros.
fn reduce(
    spec: &NodeSpec,
    outputs: &BTreeMap<String, Data>,
    c: &Coarse,
    part: Region,
) -> Result<BTreeMap<String, Data>, NodeError> {
    let mut read = Outputs::new();
    for port in &c.ports {
        let d = (outputs.get(port)).ok_or_else(|| NodeError::MissingInput(port.clone()))?;
        let d = match d {
            Data::Field(f) if f.region != part => Data::from(f.crop(&part)?),
            Data::Masks(m) => {
                let mut set = crate::maskset::MaskSet::default();
                for (k, f) in &m.maps {
                    let f = if f.region == part {
                        f.clone()
                    } else {
                        Arc::new(f.crop(&part)?)
                    };
                    set.maps.insert(k.clone(), f);
                }
                Data::from(set)
            }
            other => other.clone(),
        };
        read.insert(port.clone(), d);
    }
    let k = (c.to.px / c.from.px).round() as u32;
    adapt_outputs(spec, &read, part.coarsen(k), c.mode, &BTreeMap::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Source -> Resample -> target, and the target also reads the source.
    #[test]
    fn a_kept_result_serves_only_what_it_has() {
        use crate::ctx::LevelInfo;
        use crate::eval::backend::{BackendDecision, BackendTag};
        use crate::eval::engine::{InputBinding, SourceRef};
        use crate::params::Params;
        let r = Region::on_grid(1.0, 0, 0, 8, 8);
        let key = |i: u64| KeyHasher::new("test").u64("i", i).finish();
        let read = |step, port: &str| SourceRef {
            step,
            port: port.into(),
        };
        let bind = |s: SourceRef| InputBinding {
            input: "in".into(),
            region: r,
            sources: vec![s],
            slots: vec![0],
        };
        let step = |i: u64, kind, inputs| Step {
            key: key(i),
            node: NodeId(i),
            type_id: "t.a".into(),
            impl_version: 1,
            kind,
            region: r,
            params: Params::default(),
            inputs,
            coarse: Vec::new(),
            global: None,
            parent: None,
            level: LevelInfo::FINAL,
            mask: None,
            strength: 1.0,
            adjust: None,
            backend: BackendDecision {
                tag: BackendTag::Cpu,
                cpu_reason: None,
            },
            store: true,
        };
        let larger = StepKind::Resample {
            source: 0,
            mode: AdaptMode::ByRule,
            delta: Vec::new(),
        };
        let inputs = vec![bind(read(1, "flow")), bind(read(0, "height"))];
        let plan = Plan {
            steps: vec![
                step(0, StepKind::Eval, Vec::new()),
                step(1, larger, Vec::new()),
                step(2, StepKind::Eval, inputs),
            ],
            target: 2,
            port: "height".into(),
            region: r,
            notices: Vec::new(),
            fused: Vec::new(),
            roots: Vec::new(),
        };
        let ports = |p: &[&str]| -> BTreeSet<String> { p.iter().map(|p| p.to_string()).collect() };
        let all = demands(&plan, Demand::default(), |_, _| false);
        assert_eq!(all[0].as_ref().unwrap().ports, ports(&["flow", "height"]));
        assert_eq!(all[1].as_ref().unwrap().ports, ports(&["flow"]));

        let cache = Arc::new(Cache::new(crate::eval::budget::Budget::new(1 << 20)));
        for (has, ready) in [(&["height"][..], false), (&["flow", "height"], true)] {
            let mut pins = ContextPins::new(cache.clone());
            let at = part_key(&key(0));
            cache.insert_held(at, CacheValue::Outputs(Arc::default()));
            let ports = Some(ports(has));
            pins.hold(key(0), KeptStep { at, ports });
            let used = pins.with_results(plan.clone());
            assert_eq!(used.steps[0].key == at, ready, "{has:?}");
            assert_eq!(used.steps[1..], plan.steps[1..]);
            // a later pass adds its outputs
            let mut later = ContextPins::new(cache.clone());
            cache.insert_held(at, CacheValue::Outputs(Arc::default()));
            let ports = Some(BTreeSet::from(["flow".to_string()]));
            later.hold(key(0), KeptStep { at, ports });
            pins.absorb(later);
            assert_eq!(pins.with_results(plan.clone()).steps[0].key, at);
            drop(pins);
            assert!(!cache.contains(&at), "a part goes with the pass");
        }
    }

    #[test]
    fn even_tiles_cover_the_region_once_on_the_common_grid() {
        for (x, y, w, h) in [
            (0, 0, 8192, 8192),
            (-317, 41, 8790, 4097),
            (5, -9, 100, 2100),
        ] {
            let r = Region::on_grid(0.5, x, y, w, h);
            let tiles = even_tiles(&r, 2048);
            let pixels: u64 = tiles.iter().map(Region::pixel_count).sum();
            assert_eq!(pixels, r.pixel_count());
            for (i, a) in tiles.iter().enumerate() {
                assert!(r.contains_region(a), "{a:?}");
                // about as large as asked
                assert!(a.w <= 2048 + 2048 / 8 + CUT_ALIGN as u32, "{a:?}");
                assert!(tiles[..i].iter().all(|b| b.intersect(a).is_none()));
                // an inner cut can be shared with a grid of larger pixels
                let [tx, ty] = a.world_px();
                assert!(tx == x || tx % CUT_ALIGN == 0, "{a:?}");
                assert!(ty == y || ty % CUT_ALIGN == 0, "{a:?}");
            }
        }
        let small = Region::on_grid(1.0, 3, 3, 700, 20);
        assert_eq!(even_tiles(&small, 2048), vec![small]);
    }
}
