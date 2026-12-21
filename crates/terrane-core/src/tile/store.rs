//! Tile store (plan 2.5 "Tile store" and "Build driver" step 6). Owner: B1.
//!
//! A store is a directory:
//!
//! ```text
//! <dir>/manifest.json                      StoreManifest (grid, layers, codecs, "complete")
//! <dir>/L<lod>/<layer>/y####/x####.ttl     one tile file (format in `tile::codec`)
//! ```
//!
//! The grid: level 0 covers `width x height` pixels of size `px` starting at world pixel
//! `origin_px`; level `l` has pixel size `px * 2^l` and covers the same area. Every level is cut
//! into `tile_px` squares from its south-west corner (edge tiles are smaller). Tile `(tx, ty)` of a
//! level lives at `y<ty>/x<tx>.ttl` (at least 4 digits).
//!
//! In memory: a RAM LRU of decoded tiles with a byte cap over the directory, an optional cap on the
//! bytes on disk, and reference counts (a tile whose count drops to 0 is deleted from RAM and
//! disk). A RAM entry always holds exactly what a disk read would give (lossy codecs are applied
//! before caching), so results never depend on the cache state.
//!
//! Writes are atomic: the bytes go to a temporary file in the tile's directory, which is renamed
//! over the tile. The newest write of a tile always wins, also when two writes finish out of order.
//! Compression runs on the calling thread (a pool job); [`TileStore::write_tile_async`] hands the
//! encoded bytes to the IO threads of `eval/threads.rs` together with a ticket (for example the
//! scheduler's `WindowTicket`) that is dropped when the file is on disk, so pending writes count in
//! the tile window. Until then reads are served from the pending bytes.
//!
//! Reads ([`TileStore::read_tile`], [`TileStore::read_region`]) are synchronous; `read_region`
//! decodes its tiles in parallel through `ops::par` and resamples with `ops::resample`.

use crate::error::NodeError;
use crate::eval::lock_unpoisoned;
use crate::eval::threads::{IoThreads, IoTicket};
use crate::field::{Field, FieldKind, Unit};
use crate::ops::par;
use crate::ops::resample::{Filter, resample};
use crate::region::{PX_RATIO_EPS, Region};
use crate::tile::codec::{self, Codec, CodecError, TileHeader};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use thiserror::Error;

/// Name of the manifest file in a store directory.
pub const MANIFEST_FILE: &str = "manifest.json";
/// The `format` string of a manifest.
pub const MANIFEST_FORMAT: &str = "terrane-tiles";
/// Version of the manifest.
pub const MANIFEST_VERSION: u32 = 1;
/// Extension of tile files.
pub const TILE_EXT: &str = "ttl";
/// Default RAM cap of the LRU (plan 2.5: "RAM LRU 2 GiB").
pub const DEFAULT_RAM_CAP: u64 = 2 << 30;
/// Most levels a store may have.
pub const MAX_LODS: u8 = 16;
/// Largest tile edge.
pub const MAX_TILE_PX: u32 = 16_384;
/// Most channels of a layer.
pub const MAX_CHANNELS: u8 = 16;
/// Most values `read_region` assembles in one field (a guard against absurd requests).
pub const MAX_REGION_VALUES: u64 = 1 << 32;
/// Largest |world pixel index| a store's extent may reach (level 0). Keeps every index sum in
/// `i64` and every world coordinate exact in `f64`.
pub const MAX_WORLD_PX: i64 = 1 << 40;
/// Most tiles one level may have (a 262144 px world in 64 px tiles is 2^24).
pub const MAX_TILES_PER_LEVEL: u64 = 1 << 24;

/// Errors of the tile store.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum TileError {
    /// A file system call failed.
    #[error("tile store io at {path}: {msg}")]
    Io { path: String, msg: String },
    /// A tile file is damaged.
    #[error("corrupt tile {path}: {err}")]
    Corrupt { path: String, err: CodecError },
    /// Encoding failed (for example a NaN in a quantized layer).
    #[error("encode: {0}")]
    Codec(#[from] CodecError),
    /// The manifest is missing, unreadable or invalid.
    #[error("manifest: {0}")]
    Manifest(String),
    /// A store already exists in the directory.
    #[error("a tile store exists already in {0}")]
    Exists(String),
    /// Unknown layer, level or tile index, or a bad region.
    #[error("bad key: {0}")]
    BadKey(String),
    /// A field does not fit the tile (region, channels or kind).
    #[error("shape: {0}")]
    Shape(String),
    /// The tile has not been written (or was deleted).
    #[error("tile missing: {0}")]
    Missing(String),
    /// Writing would exceed the disk cap.
    #[error("disk cap: {need} more bytes wanted, {used} of {cap} used")]
    DiskCap { need: u64, used: u64, cap: u64 },
    /// `release` on a tile without references.
    #[error("no references on {0}")]
    NoRefs(String),
}

impl From<TileError> for NodeError {
    fn from(e: TileError) -> Self {
        match e {
            TileError::Io { .. } | TileError::Corrupt { .. } | TileError::Missing(_) => {
                NodeError::Io(e.to_string())
            }
            TileError::Shape(_) | TileError::BadKey(_) => NodeError::Contract(e.to_string()),
            _ => NodeError::Failed(e.to_string()),
        }
    }
}

fn io_err(path: &Path, e: std::io::Error) -> TileError {
    TileError::Io {
        path: path.display().to_string(),
        msg: e.to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// Manifest

/// One layer of a store.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerSpec {
    /// Directory name: `[a-z0-9_.-]`, not starting with `.`, at most 64 bytes.
    pub name: String,
    pub kind: FieldKind,
    pub channels: u8,
    pub unit: Unit,
    pub codec: Codec,
    /// Fixed quantization range of `U16Zstd`/`U8Zstd` layers; `None` = each tile's own min/max.
    pub range: Option<[f32; 2]>,
}

impl LayerSpec {
    /// A layer with the kind's channel count and default unit, no fixed range.
    pub fn new(name: &str, kind: FieldKind, codec: Codec) -> Self {
        Self {
            name: name.to_string(),
            kind,
            channels: kind.channels(),
            unit: kind.default_unit(),
            codec,
            range: None,
        }
    }

    /// Same layer with a fixed quantization range.
    pub fn with_range(mut self, lo: f32, hi: f32) -> Self {
        self.range = Some([lo, hi]);
        self
    }

    /// Same layer with another channel count.
    pub fn with_channels(mut self, channels: u8) -> Self {
        self.channels = channels;
        self
    }

    /// Same layer with another unit.
    pub fn with_unit(mut self, unit: Unit) -> Self {
        self.unit = unit;
        self
    }
}

/// True for a valid layer directory name.
pub fn is_valid_layer_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
}

/// `manifest.json` of a store.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoreManifest {
    /// Always [`MANIFEST_FORMAT`].
    pub format: String,
    pub version: u32,
    /// Pixel size of level 0 in metres.
    pub px: f64,
    /// World pixel index (level 0) of the store's pixel (0, 0).
    pub origin_px: [i64; 2],
    /// Level-0 size in pixels.
    pub width: u32,
    pub height: u32,
    /// Tile edge in pixels (2048 by default in builds; any size from 1 to [`MAX_TILE_PX`]).
    pub tile_px: u32,
    /// Number of levels, level 0 included.
    pub lods: u8,
    pub layers: Vec<LayerSpec>,
    /// False while a build writes (and after a cancel); set by [`TileStore::set_complete`].
    pub complete: bool,
}

impl StoreManifest {
    /// A one-level manifest covering `region` (level 0) in tiles of `tile_px`.
    pub fn new(region: Region, tile_px: u32, layers: Vec<LayerSpec>) -> Self {
        Self {
            format: MANIFEST_FORMAT.to_string(),
            version: MANIFEST_VERSION,
            px: region.px,
            origin_px: region.world_px(),
            width: region.w,
            height: region.h,
            tile_px,
            lods: 1,
            layers,
            complete: false,
        }
    }

    /// Same manifest with `lods` levels.
    pub fn with_lods(mut self, lods: u8) -> Self {
        self.lods = lods;
        self
    }

    /// Checks every rule: format, pixel size, sizes, tile size, levels (origin and size must be
    /// multiples of `2^(lods-1)`), layers (names, unique, channels, ranges, tile byte size).
    pub fn validate(&self) -> Result<(), TileError> {
        let bad = |m: String| Err(TileError::Manifest(m));
        if self.format != MANIFEST_FORMAT {
            return bad(format!(
                "format `{}` is not `{MANIFEST_FORMAT}`",
                self.format
            ));
        }
        if self.version != MANIFEST_VERSION {
            return bad(format!("unsupported version {}", self.version));
        }
        if !(self.px > 0.0 && self.px.is_finite()) {
            return bad(format!("bad pixel size {}", self.px));
        }
        if self.width == 0 || self.height == 0 {
            return bad("empty extent".into());
        }
        if self.tile_px == 0 || self.tile_px > MAX_TILE_PX {
            return bad(format!(
                "tile size {} outside 1..={MAX_TILE_PX}",
                self.tile_px
            ));
        }
        if self.lods == 0 || self.lods > MAX_LODS {
            return bad(format!("levels {} outside 1..={MAX_LODS}", self.lods));
        }
        let top_px = self.px * (1u64 << (self.lods - 1)) as f64;
        if !top_px.is_finite() {
            return bad(format!(
                "pixel size {} is too large for {} levels",
                self.px, self.lods
            ));
        }
        for (o, n) in [
            (self.origin_px[0], self.width),
            (self.origin_px[1], self.height),
        ] {
            if !(-MAX_WORLD_PX..=MAX_WORLD_PX).contains(&o) || o + n as i64 > MAX_WORLD_PX {
                return bad(format!(
                    "extent {o}..{} px is outside +-{MAX_WORLD_PX}",
                    o as i128 + n as i128
                ));
            }
        }
        let tiles = (self.width as u64).div_ceil(self.tile_px as u64)
            * (self.height as u64).div_ceil(self.tile_px as u64);
        if tiles > MAX_TILES_PER_LEVEL {
            return bad(format!(
                "{tiles} tiles per level exceed {MAX_TILES_PER_LEVEL}; use larger tiles"
            ));
        }
        let a = 1i64 << (self.lods - 1);
        if self.origin_px[0].rem_euclid(a) != 0
            || self.origin_px[1].rem_euclid(a) != 0
            || !(self.width as i64 % a == 0 && self.height as i64 % a == 0)
        {
            return bad(format!(
                "origin and size must be multiples of {a} for {} levels",
                self.lods
            ));
        }
        if self.layers.is_empty() {
            return bad("no layers".into());
        }
        if self.layers.len() > u16::MAX as usize {
            return bad("too many layers".into());
        }
        for (i, l) in self.layers.iter().enumerate() {
            if !is_valid_layer_name(&l.name) {
                return bad(format!("bad layer name `{}`", l.name));
            }
            if self.layers[..i].iter().any(|o| o.name == l.name) {
                return bad(format!("layer `{}` twice", l.name));
            }
            if l.channels == 0 || l.channels > MAX_CHANNELS {
                return bad(format!("layer `{}`: {} channels", l.name, l.channels));
            }
            if let Some([lo, hi]) = l.range
                && !(lo.is_finite() && hi.is_finite() && lo <= hi)
            {
                return bad(format!("layer `{}`: bad range {lo}..{hi}", l.name));
            }
            let raw = self.tile_px as u64
                * self.tile_px as u64
                * l.channels as u64
                * l.codec.sample_bytes() as u64;
            if raw > codec::MAX_PAYLOAD_BYTES {
                return bad(format!(
                    "layer `{}`: a tile of {raw} bytes is too large",
                    l.name
                ));
            }
        }
        Ok(())
    }

    /// Pixel size of level `lod`.
    pub fn lod_px(&self, lod: u8) -> f64 {
        self.px * (1u64 << lod) as f64
    }

    /// The store's extent on the grid of level `lod`.
    pub fn region(&self, lod: u8) -> Region {
        let s = 1i64 << lod;
        Region::on_grid(
            self.lod_px(lod),
            self.origin_px[0].div_euclid(s),
            self.origin_px[1].div_euclid(s),
            (self.width as u64).div_ceil(s as u64) as u32,
            (self.height as u64).div_ceil(s as u64) as u32,
        )
    }

    /// Number of tile columns of level `lod`.
    pub fn tiles_x(&self, lod: u8) -> u32 {
        self.region(lod).w.div_ceil(self.tile_px)
    }

    /// Number of tile rows of level `lod`.
    pub fn tiles_y(&self, lod: u8) -> u32 {
        self.region(lod).h.div_ceil(self.tile_px)
    }

    /// Region of tile `(tx, ty)` of level `lod` (clipped at the store edge), `None` outside.
    pub fn tile_region(&self, lod: u8, tx: u32, ty: u32) -> Option<Region> {
        if lod >= self.lods || tx >= self.tiles_x(lod) || ty >= self.tiles_y(lod) {
            return None;
        }
        let g = self.region(lod);
        let [gx, gy] = g.world_px();
        let t = self.tile_px;
        let x0 = tx * t;
        let y0 = ty * t;
        Some(Region::on_grid(
            g.px,
            gx + x0 as i64,
            gy + y0 as i64,
            (g.w - x0).min(t),
            (g.h - y0).min(t),
        ))
    }

    /// Tiles `[tx, ty]` of level `lod` that overlap `r` (on that level's grid), row-major from the
    /// south-west. Empty if `r` is on another grid or outside.
    pub fn tiles_covering(&self, lod: u8, r: &Region) -> Vec<[u32; 2]> {
        if lod >= self.lods {
            return Vec::new();
        }
        let g = self.region(lod);
        let Some(ov) = g.intersect(r) else {
            return Vec::new();
        };
        let [gx, gy] = g.world_px();
        let [ox, oy] = ov.world_px();
        let t = self.tile_px as i64;
        let tx0 = ((ox - gx) / t) as u32;
        let ty0 = ((oy - gy) / t) as u32;
        let tx1 = ((ox - gx + ov.w as i64 - 1) / t) as u32;
        let ty1 = ((oy - gy + ov.h as i64 - 1) / t) as u32;
        let mut out = Vec::with_capacity((tx1 - tx0 + 1) as usize * (ty1 - ty0 + 1) as usize);
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                out.push([tx, ty]);
            }
        }
        out
    }

    /// The finest level whose pixel size is at most `px` (level 0 for finer requests).
    pub fn lod_for_px(&self, px: f64) -> u8 {
        let mut l = 0;
        while l + 1 < self.lods && self.lod_px(l + 1) <= px * (1.0 + PX_RATIO_EPS) {
            l += 1;
        }
        l
    }

    /// Index of a layer by name.
    pub fn layer_index(&self, name: &str) -> Option<u16> {
        self.layers
            .iter()
            .position(|l| l.name == name)
            .map(|i| i as u16)
    }
}

// ---------------------------------------------------------------------------------------------
// Keys, options, stats

/// One tile: layer index (into the manifest's layers), level and tile column/row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileKey {
    pub layer: u16,
    pub lod: u8,
    pub tx: u32,
    pub ty: u32,
}

impl TileKey {
    pub const fn new(layer: u16, lod: u8, tx: u32, ty: u32) -> Self {
        Self { layer, lod, tx, ty }
    }
}

/// Options of an open store.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StoreOptions {
    /// Byte cap of the RAM LRU of decoded tiles (0 = no RAM cache).
    pub ram_cap: u64,
    /// Cap on the bytes of tile files (committed plus writes in flight); `None` = no cap.
    pub disk_cap: Option<u64>,
    /// `fsync` every tile file before the rename (slower; for outputs that must survive a crash).
    pub fsync: bool,
}

impl Default for StoreOptions {
    fn default() -> Self {
        Self {
            ram_cap: DEFAULT_RAM_CAP,
            disk_cap: None,
            fsync: false,
        }
    }
}

/// Counters of a store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreStats {
    /// Bytes of decoded tiles in the RAM LRU.
    pub ram_bytes: u64,
    pub ram_tiles: usize,
    /// Bytes of tile files plus reserved bytes of writes in flight.
    pub disk_bytes: u64,
    /// Tiles that exist (committed or being written).
    pub tiles: usize,
    /// Writes queued or running.
    pub pending_writes: usize,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
}

// ---------------------------------------------------------------------------------------------
// LRU

#[derive(Debug)]
struct Lru {
    cap: u64,
    used: u64,
    tick: u64,
    evictions: u64,
    map: HashMap<TileKey, (Arc<Field>, u64)>,
    order: BTreeMap<u64, TileKey>,
}

impl Lru {
    fn new(cap: u64) -> Self {
        Self {
            cap,
            used: 0,
            tick: 0,
            evictions: 0,
            map: HashMap::new(),
            order: BTreeMap::new(),
        }
    }

    fn get(&mut self, k: &TileKey) -> Option<Arc<Field>> {
        let (f, t) = self.map.get_mut(k)?;
        self.order.remove(t);
        self.tick += 1;
        *t = self.tick;
        self.order.insert(self.tick, *k);
        Some(Arc::clone(f))
    }

    fn remove(&mut self, k: &TileKey) {
        if let Some((f, t)) = self.map.remove(k) {
            self.order.remove(&t);
            self.used -= f.bytes();
        }
    }

    fn insert(&mut self, k: TileKey, f: Arc<Field>) {
        self.remove(&k);
        let b = f.bytes();
        if b > self.cap {
            return;
        }
        while self.used + b > self.cap {
            let Some((_, old)) = self.order.pop_first() else {
                break;
            };
            if let Some((of, _)) = self.map.remove(&old) {
                self.used -= of.bytes();
                self.evictions += 1;
            }
        }
        self.tick += 1;
        self.order.insert(self.tick, k);
        self.map.insert(k, (f, self.tick));
        self.used += b;
    }
}

// ---------------------------------------------------------------------------------------------
// Store

/// A tile that exists: committed on disk, being written, or both.
#[derive(Debug)]
struct Entry {
    /// Generation of the newest write; a finishing write commits only if it is still the newest.
    latest: u64,
    /// Bytes of the committed file (0 if none).
    file_bytes: u64,
    /// Encoded bytes of the newest write while it is in flight.
    pending: Option<Arc<Vec<u8>>>,
}

#[derive(Debug)]
struct State {
    tiles: HashMap<TileKey, Entry>,
    lru: Lru,
    refs: HashMap<TileKey, u32>,
    disk_bytes: u64,
    in_flight: usize,
    next_gen: u64,
    hits: u64,
    misses: u64,
}

#[derive(Debug)]
struct Inner {
    dir: PathBuf,
    m: StoreManifest,
    complete: Mutex<bool>,
    opts: StoreOptions,
    state: Mutex<State>,
    idle: Condvar,
    tmp_seq: AtomicU64,
}

/// An encoded write that holds its disk reservation.
struct Prepared {
    key: TileKey,
    gen_: u64,
    bytes: Arc<Vec<u8>>,
    path: PathBuf,
}

/// A tile store over a directory. Cheap to clone (shared state); `Send + Sync`.
#[derive(Clone, Debug)]
pub struct TileStore {
    inner: Arc<Inner>,
}

impl TileStore {
    /// Creates a new store in `dir` (created if needed). Fails if `dir` holds a manifest already.
    pub fn create(
        dir: &Path,
        manifest: StoreManifest,
        opts: StoreOptions,
    ) -> Result<Self, TileError> {
        manifest.validate()?;
        fs::create_dir_all(dir).map_err(|e| io_err(dir, e))?;
        let mp = dir.join(MANIFEST_FILE);
        if mp.exists() {
            return Err(TileError::Exists(dir.display().to_string()));
        }
        write_manifest(dir, &manifest)?;
        Ok(Self::from_parts(dir, manifest, opts, HashMap::new(), 0))
    }

    /// Opens an existing store: reads and validates the manifest, indexes the tile files and
    /// removes temporary files of interrupted writes. Tile contents are checked when read.
    pub fn open(dir: &Path, opts: StoreOptions) -> Result<Self, TileError> {
        let mp = dir.join(MANIFEST_FILE);
        let text = fs::read_to_string(&mp).map_err(|e| io_err(&mp, e))?;
        let m: StoreManifest =
            serde_json::from_str(&text).map_err(|e| TileError::Manifest(e.to_string()))?;
        m.validate()?;
        let mut tiles = HashMap::new();
        let mut disk = 0u64;
        let mut gen_ = 0u64;
        for lod in 0..m.lods {
            for (li, layer) in m.layers.iter().enumerate() {
                let ldir = dir.join(format!("L{lod}")).join(&layer.name);
                let Ok(rows) = fs::read_dir(&ldir) else {
                    continue;
                };
                for row in rows.flatten() {
                    let Some(ty) = parse_index(&row.file_name().to_string_lossy(), "y", "") else {
                        continue;
                    };
                    let Ok(files) = fs::read_dir(row.path()) else {
                        continue;
                    };
                    for f in files.flatten() {
                        let name = f.file_name().to_string_lossy().into_owned();
                        if name.contains(".tmp-") {
                            let _ = fs::remove_file(f.path());
                            continue;
                        }
                        let Some(tx) = parse_index(&name, "x", ".ttl") else {
                            continue;
                        };
                        if m.tile_region(lod, tx, ty).is_none() {
                            continue;
                        }
                        let Ok(md) = f.metadata() else {
                            continue;
                        };
                        gen_ += 1;
                        disk += md.len();
                        tiles.insert(
                            TileKey::new(li as u16, lod, tx, ty),
                            Entry {
                                latest: gen_,
                                file_bytes: md.len(),
                                pending: None,
                            },
                        );
                    }
                }
            }
        }
        let s = Self::from_parts(dir, m, opts, tiles, gen_);
        lock_unpoisoned(&s.inner.state).disk_bytes = disk;
        Ok(s)
    }

    fn from_parts(
        dir: &Path,
        m: StoreManifest,
        opts: StoreOptions,
        tiles: HashMap<TileKey, Entry>,
        next_gen: u64,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                dir: dir.to_path_buf(),
                complete: Mutex::new(m.complete),
                m,
                opts,
                state: Mutex::new(State {
                    tiles,
                    lru: Lru::new(opts.ram_cap),
                    refs: HashMap::new(),
                    disk_bytes: 0,
                    in_flight: 0,
                    next_gen: next_gen + 1,
                    hits: 0,
                    misses: 0,
                }),
                idle: Condvar::new(),
                tmp_seq: AtomicU64::new(0),
            }),
        }
    }

    /// The store directory.
    pub fn dir(&self) -> &Path {
        &self.inner.dir
    }

    /// The manifest (its `complete` flag as at open; see [`TileStore::is_complete`]).
    pub fn manifest(&self) -> &StoreManifest {
        &self.inner.m
    }

    /// The options the store was opened with.
    pub fn options(&self) -> StoreOptions {
        self.inner.opts
    }

    /// The current `complete` flag.
    pub fn is_complete(&self) -> bool {
        *lock_unpoisoned(&self.inner.complete)
    }

    /// Sets the `complete` flag and rewrites the manifest atomically.
    pub fn set_complete(&self, complete: bool) -> Result<(), TileError> {
        let mut c = lock_unpoisoned(&self.inner.complete);
        let mut m = self.inner.m.clone();
        m.complete = complete;
        write_manifest(&self.inner.dir, &m)?;
        *c = complete;
        Ok(())
    }

    /// Index of layer `name`.
    pub fn layer_id(&self, name: &str) -> Result<u16, TileError> {
        self.inner
            .m
            .layer_index(name)
            .ok_or_else(|| TileError::BadKey(format!("no layer `{name}`")))
    }

    /// The spec of a layer index.
    pub fn layer_spec(&self, layer: u16) -> Result<&LayerSpec, TileError> {
        self.inner
            .m
            .layers
            .get(layer as usize)
            .ok_or_else(|| TileError::BadKey(format!("no layer index {layer}")))
    }

    /// A checked key.
    pub fn key(&self, layer: &str, lod: u8, tx: u32, ty: u32) -> Result<TileKey, TileError> {
        let k = TileKey::new(self.layer_id(layer)?, lod, tx, ty);
        self.tile_region(k)?;
        Ok(k)
    }

    /// Region of a tile (errors on an unknown layer or a tile outside the grid).
    pub fn tile_region(&self, k: TileKey) -> Result<Region, TileError> {
        self.layer_spec(k.layer)?;
        self.inner
            .m
            .tile_region(k.lod, k.tx, k.ty)
            .ok_or_else(|| TileError::BadKey(format!("{k:?} is outside the grid")))
    }

    /// Path of a tile file (whether or not it exists).
    pub fn tile_path(&self, k: TileKey) -> Result<PathBuf, TileError> {
        let l = self.layer_spec(k.layer)?;
        Ok(self
            .inner
            .dir
            .join(format!("L{}", k.lod))
            .join(&l.name)
            .join(format!("y{:04}", k.ty))
            .join(format!("x{:04}.{TILE_EXT}", k.tx)))
    }

    // ---- writes ---------------------------------------------------------------------------

    /// Encodes `field` (on the calling thread), reserves its disk bytes and updates the RAM cache.
    fn prepare(&self, k: TileKey, mut field: Field) -> Result<Prepared, TileError> {
        let region = self.tile_region(k)?;
        let layer = self.layer_spec(k.layer)?;
        let fr = field.region;
        if !(fr.px == region.px
            && fr.world_px() == region.world_px()
            && fr.w == region.w
            && fr.h == region.h)
        {
            return Err(TileError::Shape(format!(
                "field region {fr:?} is not tile region {region:?}"
            )));
        }
        if field.channels != layer.channels || field.kind != layer.kind {
            return Err(TileError::Shape(format!(
                "field {:?} x {} does not match layer `{}` ({:?} x {})",
                field.kind, field.channels, layer.name, layer.kind, layer.channels
            )));
        }
        let (bytes, range) = codec::encode_tile(
            layer.codec,
            layer.channels,
            region.w,
            region.h,
            field.data(),
            layer.range,
        )?;
        codec::lossy_roundtrip(layer.codec, field.data_mut(), range);
        field.region = region;
        field.unit = layer.unit;
        let path = self.tile_path(k)?;
        let bytes = Arc::new(bytes);
        let len = bytes.len() as u64;
        let mut st = lock_unpoisoned(&self.inner.state);
        // An overwrite replaces the old file: only the growth counts against the cap (the
        // temporary file exists next to the old one for a moment).
        let replaced = st.tiles.get(&k).map_or(0, |e| e.file_bytes);
        if let Some(cap) = self.inner.opts.disk_cap
            && (st.disk_bytes + len).saturating_sub(replaced) > cap
        {
            return Err(TileError::DiskCap {
                need: len,
                used: st.disk_bytes,
                cap,
            });
        }
        let gen_ = st.next_gen;
        st.next_gen += 1;
        st.disk_bytes += len;
        st.in_flight += 1;
        let e = st.tiles.entry(k).or_insert(Entry {
            latest: 0,
            file_bytes: 0,
            pending: None,
        });
        e.latest = gen_;
        e.pending = Some(Arc::clone(&bytes));
        st.lru.insert(k, Arc::new(field));
        Ok(Prepared {
            key: k,
            gen_,
            bytes,
            path,
        })
    }

    /// Writes a tile synchronously: encode, temporary file, rename. Pool jobs should prefer
    /// [`TileStore::write_tile_async`] so they never wait on the disk.
    pub fn write_tile(&self, k: TileKey, field: Field) -> Result<(), TileError> {
        let p = self.prepare(k, field)?;
        finish(&self.inner, p)
    }

    /// Encodes the tile on the calling thread and queues the file write on the IO threads.
    /// `ticket` is dropped once the write has finished (pass the scheduler's `WindowTicket` so the
    /// pending write counts in the tile window). Until then reads see the new tile. Errors that
    /// happen before the write is queued (shape, encode, disk cap) are returned at once.
    pub fn write_tile_async<T: Send + 'static>(
        &self,
        io: &IoThreads,
        k: TileKey,
        field: Field,
        ticket: T,
    ) -> Result<IoTicket<Result<(), TileError>>, TileError> {
        let p = self.prepare(k, field)?;
        let inner = Arc::clone(&self.inner);
        Ok(io.submit(move || {
            let r = finish(&inner, p);
            drop(ticket);
            r
        }))
    }

    /// Writes queued or running.
    pub fn pending_writes(&self) -> usize {
        lock_unpoisoned(&self.inner.state).in_flight
    }

    /// Waits until at most `n` writes are pending. Never call it from a pool job.
    pub fn wait_pending_at_most(&self, n: usize) {
        let mut st = lock_unpoisoned(&self.inner.state);
        while st.in_flight > n {
            st = self.inner.idle.wait(st).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Waits until every write has finished. Never call it from a pool job.
    pub fn wait_writes(&self) {
        self.wait_pending_at_most(0);
    }

    // ---- reads ----------------------------------------------------------------------------

    /// Reads one tile: from the RAM cache, the pending bytes of a write in flight, or the file.
    pub fn read_tile(&self, k: TileKey) -> Result<Arc<Field>, TileError> {
        let region = self.tile_region(k)?;
        let layer = self.layer_spec(k.layer)?;
        let path = self.tile_path(k)?;
        let (gen_, pending) = {
            let mut st = lock_unpoisoned(&self.inner.state);
            if let Some(f) = st.lru.get(&k) {
                st.hits += 1;
                return Ok(f);
            }
            st.misses += 1;
            match st.tiles.get(&k) {
                None => return Err(TileError::Missing(path.display().to_string())),
                Some(e) => (e.latest, e.pending.clone()),
            }
        };
        let bytes: Arc<Vec<u8>> = match pending {
            Some(b) => b,
            None => Arc::new(fs::read(&path).map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    TileError::Missing(path.display().to_string())
                } else {
                    io_err(&path, e)
                }
            })?),
        };
        let corrupt = |err: CodecError| TileError::Corrupt {
            path: path.display().to_string(),
            err,
        };
        let h = TileHeader::parse(&bytes).map_err(corrupt)?;
        if h.codec != layer.codec
            || h.channels != layer.channels
            || h.w != region.w
            || h.h != region.h
        {
            return Err(corrupt(CodecError::Corrupt(format!(
                "header {:?} {}x{}x{} does not match the layer and tile",
                h.codec, h.w, h.h, h.channels
            ))));
        }
        let mut field = Field::with_channels(layer.kind, region, layer.channels);
        field.unit = layer.unit;
        codec::decode_tile_into(&bytes, field.data_mut()).map_err(corrupt)?;
        let f = Arc::new(field);
        let mut st = lock_unpoisoned(&self.inner.state);
        if st.tiles.get(&k).map(|e| e.latest) == Some(gen_) {
            st.lru.insert(k, Arc::clone(&f));
        }
        Ok(f)
    }

    /// Assembles `region` of layer `layer`. On the grid of a stored level and inside the store,
    /// the tiles are stitched exactly. Otherwise the finest level whose pixel size is at most
    /// `region.px` is read (with a margin) and resampled with `filter`; outside the store the
    /// edge values extend. Tiles are decoded in parallel (`ops::par`).
    pub fn read_region(
        &self,
        layer: &str,
        region: Region,
        filter: Filter,
    ) -> Result<Field, TileError> {
        let li = self.layer_id(layer)?;
        let spec = self.layer_spec(li)?;
        if region.is_empty() {
            return Err(TileError::BadKey(format!("empty region {region:?}")));
        }
        check_size(&region, spec.channels)?;
        let m = &self.inner.m;
        let lod = m.lod_for_px(region.px);
        let g = m.region(lod);
        let on_grid = region.px == g.px && {
            let [ix, iy] = region.world_px();
            ix as f64 * g.px == region.origin.x && iy as f64 * g.px == region.origin.y
        };
        if on_grid && g.contains_region(&region) {
            return self.stitch(li, lod, region);
        }
        // Source window on the level grid, with a margin for the filter, clamped into the store.
        const MARGIN: i64 = 3;
        let rect = region.rect();
        let [gx0, gy0] = g.world_px();
        let gx1 = gx0 + g.w as i64;
        let gy1 = gy0 + g.h as i64;
        let fx0 = (rect.min.x / g.px).floor() as i64 - MARGIN;
        let fy0 = (rect.min.y / g.px).floor() as i64 - MARGIN;
        let fx1 = (rect.max.x / g.px).ceil() as i64 + MARGIN;
        let fy1 = (rect.max.y / g.px).ceil() as i64 + MARGIN;
        let sx0 = fx0.clamp(gx0, gx1 - 1);
        let sy0 = fy0.clamp(gy0, gy1 - 1);
        let sx1 = fx1.clamp(sx0 + 1, gx1);
        let sy1 = fy1.clamp(sy0 + 1, gy1);
        let src_r = Region::on_grid(g.px, sx0, sy0, (sx1 - sx0) as u32, (sy1 - sy0) as u32);
        check_size(&src_r, spec.channels)?;
        let src = self.stitch(li, lod, src_r)?;
        Ok(resample(&src, region, filter))
    }

    /// Stitches tiles of one level into `region` (on the level grid, inside the store).
    fn stitch(&self, layer: u16, lod: u8, region: Region) -> Result<Field, TileError> {
        let spec = self.layer_spec(layer)?;
        let keys: Vec<TileKey> = self
            .inner
            .m
            .tiles_covering(lod, &region)
            .into_iter()
            .map(|[tx, ty]| TileKey::new(layer, lod, tx, ty))
            .collect();
        let tiles = par::map_chunks(keys.len(), 1, |r| {
            r.map(|i| self.read_tile(keys[i])).collect::<Vec<_>>()
        });
        let mut out = Field::with_channels(spec.kind, region, spec.channels);
        out.unit = spec.unit;
        for t in tiles.into_iter().flatten() {
            let t = t?;
            out.paste(&t).map_err(|e| TileError::Shape(e.to_string()))?;
        }
        Ok(out)
    }

    // ---- index, references, deletion -------------------------------------------------------

    /// True if the tile exists (committed or being written).
    pub fn has_tile(&self, k: TileKey) -> bool {
        lock_unpoisoned(&self.inner.state).tiles.contains_key(&k)
    }

    /// Tiles `[tx, ty]` of a layer and level whose file is on disk (writes in flight excluded),
    /// sorted row-major (by `ty`, then `tx`). For resume and progress.
    pub fn tiles_done(&self, layer: &str, lod: u8) -> Result<Vec<[u32; 2]>, TileError> {
        let li = self.layer_id(layer)?;
        if lod >= self.inner.m.lods {
            return Err(TileError::BadKey(format!("no level {lod}")));
        }
        let st = lock_unpoisoned(&self.inner.state);
        let mut v: Vec<[u32; 2]> = st
            .tiles
            .iter()
            .filter(|(k, e)| k.layer == li && k.lod == lod && e.file_bytes > 0)
            .map(|(k, _)| [k.tx, k.ty])
            .collect();
        v.sort_by_key(|&[x, y]| (y, x));
        Ok(v)
    }

    /// Sets the reference count of a tile (the number of reads still planned). 0 deletes it.
    pub fn set_refs(&self, k: TileKey, n: u32) -> Result<(), TileError> {
        self.tile_region(k)?;
        let mut st = lock_unpoisoned(&self.inner.state);
        if n == 0 {
            st.refs.remove(&k);
            self.delete_locked(&mut st, k)
        } else {
            st.refs.insert(k, n);
            Ok(())
        }
    }

    /// Adds `n` references to a tile.
    pub fn add_refs(&self, k: TileKey, n: u32) -> Result<u32, TileError> {
        self.tile_region(k)?;
        let mut st = lock_unpoisoned(&self.inner.state);
        if n == 0 {
            return Ok(st.refs.get(&k).copied().unwrap_or(0));
        }
        let r = st.refs.entry(k).or_insert(0);
        *r = r.saturating_add(n);
        Ok(*r)
    }

    /// The reference count of a tile (0 if none were set).
    pub fn refs(&self, k: TileKey) -> u32 {
        lock_unpoisoned(&self.inner.state)
            .refs
            .get(&k)
            .copied()
            .unwrap_or(0)
    }

    /// Drops one reference. At 0 the tile is deleted from RAM and disk. Returns the count left.
    pub fn release(&self, k: TileKey) -> Result<u32, TileError> {
        let mut st = lock_unpoisoned(&self.inner.state);
        // A zero count (from `add_refs(k, 0)`) means no references, like a missing one.
        let Some(r) = st.refs.get_mut(&k).filter(|r| **r > 0) else {
            return Err(TileError::NoRefs(format!("{k:?}")));
        };
        *r -= 1;
        let left = *r;
        if left == 0 {
            st.refs.remove(&k);
            self.delete_locked(&mut st, k)?;
        }
        Ok(left)
    }

    /// Deletes a tile from RAM and disk (a write in flight is discarded when it finishes).
    pub fn remove_tile(&self, k: TileKey) -> Result<(), TileError> {
        self.tile_region(k)?;
        let mut st = lock_unpoisoned(&self.inner.state);
        st.refs.remove(&k);
        self.delete_locked(&mut st, k)
    }

    fn delete_locked(&self, st: &mut State, k: TileKey) -> Result<(), TileError> {
        st.lru.remove(&k);
        let Some(e) = st.tiles.remove(&k) else {
            return Ok(());
        };
        if e.file_bytes > 0 {
            st.disk_bytes -= e.file_bytes;
            let p = self.tile_path(k)?;
            match fs::remove_file(&p) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(io_err(&p, err)),
            }
        }
        Ok(())
    }

    /// Drops every tile from the RAM cache (files stay).
    pub fn clear_ram(&self) {
        let mut st = lock_unpoisoned(&self.inner.state);
        let cap = st.lru.cap;
        let ev = st.lru.evictions;
        st.lru = Lru::new(cap);
        st.lru.evictions = ev;
    }

    /// Counters.
    pub fn stats(&self) -> StoreStats {
        let st = lock_unpoisoned(&self.inner.state);
        StoreStats {
            ram_bytes: st.lru.used,
            ram_tiles: st.lru.map.len(),
            disk_bytes: st.disk_bytes,
            tiles: st.tiles.len(),
            pending_writes: st.in_flight,
            hits: st.hits,
            misses: st.misses,
            evictions: st.lru.evictions,
        }
    }
}

fn check_size(r: &Region, channels: u8) -> Result<(), TileError> {
    let v = r.pixel_count().saturating_mul(channels as u64);
    if v > MAX_REGION_VALUES {
        return Err(TileError::BadKey(format!(
            "region of {v} values exceeds {MAX_REGION_VALUES}"
        )));
    }
    Ok(())
}

/// `y0012` -> 12 with prefix `y`; `x0003.ttl` -> 3 with prefix `x` and suffix `.ttl`.
fn parse_index(name: &str, prefix: &str, suffix: &str) -> Option<u32> {
    let digits = name.strip_prefix(prefix)?.strip_suffix(suffix)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn write_manifest(dir: &Path, m: &StoreManifest) -> Result<(), TileError> {
    let text = serde_json::to_string_pretty(m).map_err(|e| TileError::Manifest(e.to_string()))?;
    let path = dir.join(MANIFEST_FILE);
    let tmp = dir.join(format!("{MANIFEST_FILE}.tmp-{}", std::process::id()));
    let r = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_data()?;
        fs::rename(&tmp, &path)
    })();
    r.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        io_err(&path, e)
    })
}

/// Writes the temporary file and commits it if it is still the newest write of its tile.
fn finish(inner: &Inner, p: Prepared) -> Result<(), TileError> {
    let seq = inner.tmp_seq.fetch_add(1, Ordering::Relaxed);
    let tmp = p
        .path
        .with_extension(format!("{TILE_EXT}.tmp-{}-{seq}", std::process::id()));
    let len = p.bytes.len() as u64;
    let written = (|| {
        if let Some(parent) = p.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&p.bytes)?;
        if inner.opts.fsync {
            f.sync_data()?;
        }
        Ok::<(), std::io::Error>(())
    })();
    let mut st = lock_unpoisoned(&inner.state);
    st.in_flight -= 1;
    st.disk_bytes -= len;
    let newest = st.tiles.get(&p.key).map(|e| e.latest) == Some(p.gen_);
    let result = match (written, newest) {
        (Ok(()), true) => match fs::rename(&tmp, &p.path) {
            Ok(()) => {
                if let Some(e) = st.tiles.get_mut(&p.key) {
                    let old = e.file_bytes;
                    e.file_bytes = len;
                    e.pending = None;
                    st.disk_bytes = st.disk_bytes - old + len;
                }
                Ok(())
            }
            Err(err) => {
                let _ = fs::remove_file(&tmp);
                fail_locked(&mut st, &p);
                Err(io_err(&p.path, err))
            }
        },
        (Ok(()), false) => {
            // A newer write or a deletion superseded this one.
            let _ = fs::remove_file(&tmp);
            Ok(())
        }
        (Err(err), newest) => {
            let _ = fs::remove_file(&tmp);
            if newest {
                fail_locked(&mut st, &p);
            }
            Err(io_err(&tmp, err))
        }
    };
    inner.idle.notify_all();
    result
}

/// The newest write of a tile failed: the tile no longer exists (an older file is removed so no
/// stale data can be read).
fn fail_locked(st: &mut State, p: &Prepared) {
    st.lru.remove(&p.key);
    if let Some(e) = st.tiles.remove(&p.key) {
        st.disk_bytes -= e.file_bytes;
        if e.file_bytes > 0 {
            let _ = fs::remove_file(&p.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::threads::EvalPool;

    fn tmpdir() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn value(layer: u16, x: i64, y: i64, c: u8, version: u32) -> f32 {
        // Smooth enough to compress, unique per pixel, finite.
        (x as f32) * 0.75
            + (y as f32) * 1.5
            + c as f32 * 1000.0
            + layer as f32 * 0.125
            + version as f32 * 3.0
    }

    fn tile_field(s: &TileStore, k: TileKey, version: u32) -> Field {
        let r = s.tile_region(k).unwrap();
        let spec = s.layer_spec(k.layer).unwrap().clone();
        let [ix, iy] = r.world_px();
        let mut f = Field::with_channels(spec.kind, r, spec.channels);
        let ch = spec.channels;
        for y in 0..r.h {
            for x in 0..r.w {
                for c in 0..ch {
                    f.set(
                        x,
                        y,
                        c,
                        value(k.layer, ix + x as i64, iy + y as i64, c, version),
                    );
                }
            }
        }
        f
    }

    fn manifest(w: u32, h: u32, tile: u32, layers: Vec<LayerSpec>) -> StoreManifest {
        StoreManifest::new(Region::on_grid(2.0, 64, -32, w, h), tile, layers)
    }

    fn all_layers() -> Vec<LayerSpec> {
        vec![
            LayerSpec::new("height", FieldKind::Height, Codec::F32Lz4),
            LayerSpec::new("height_z", FieldKind::Height, Codec::F32Zstd),
            LayerSpec::new("out16", FieldKind::Height, Codec::U16Zstd).with_range(-100.0, 9000.0),
            LayerSpec::new("mask8", FieldKind::Mask, Codec::U8Zstd),
            LayerSpec::new("color", FieldKind::Color, Codec::F16Lz4),
        ]
    }

    #[test]
    fn manifest_validation() {
        let ok = manifest(64, 32, 16, all_layers()).with_lods(3);
        assert!(ok.validate().is_ok());
        let mut m = ok.clone();
        m.format = "x".into();
        assert!(m.validate().is_err());
        let mut m = ok.clone();
        m.version = 9;
        assert!(m.validate().is_err());
        let mut m = ok.clone();
        m.px = 0.0;
        assert!(m.validate().is_err());
        let mut m = ok.clone();
        m.width = 0;
        assert!(m.validate().is_err());
        let mut m = ok.clone();
        m.tile_px = 0;
        assert!(m.validate().is_err());
        let mut m = ok.clone();
        m.lods = 0;
        assert!(m.validate().is_err());
        // 3 levels need multiples of 4: width 66 fails, origin -30 fails.
        let mut m = ok.clone();
        m.width = 66;
        assert!(m.validate().is_err());
        let mut m = ok.clone();
        m.origin_px = [64, -30];
        assert!(m.validate().is_err());
        let mut m = ok.clone();
        m.layers.clear();
        assert!(m.validate().is_err());
        let mut m = ok.clone();
        m.layers.push(m.layers[0].clone());
        assert!(m.validate().is_err());
        let mut m = ok.clone();
        m.layers[0].name = "Bad Name".into();
        assert!(m.validate().is_err());
        let mut m = ok.clone();
        m.layers[0].channels = 0;
        assert!(m.validate().is_err());
        let mut m = ok.clone();
        m.layers[2].range = Some([5.0, 1.0]);
        assert!(m.validate().is_err());
        let mut m = ok;
        m.tile_px = MAX_TILE_PX;
        m.layers[4].channels = 16; // 16384^2 * 16 * 2 bytes > 4 GiB
        assert!(m.validate().is_err());
    }

    #[test]
    fn layer_names_and_builders() {
        assert!(is_valid_layer_name("height_0.f-x"));
        assert!(!is_valid_layer_name(""));
        assert!(!is_valid_layer_name(".hidden"));
        assert!(!is_valid_layer_name("a/b"));
        assert!(!is_valid_layer_name("A"));
        assert!(!is_valid_layer_name(&"a".repeat(65)));
        let l = LayerSpec::new("c", FieldKind::Color, Codec::F16Lz4)
            .with_channels(3)
            .with_unit(Unit::Percent)
            .with_range(0.0, 1.0);
        assert_eq!(
            (l.channels, l.unit, l.range),
            (3, Unit::Percent, Some([0.0, 1.0]))
        );
        assert_eq!(
            LayerSpec::new("m", FieldKind::Mask, Codec::U8Zstd).unit,
            Unit::Ratio
        );
    }

    #[test]
    fn grid_geometry() {
        // 100 x 40 pixels in tiles of 32: 4 x 2 tiles; edge tiles 4 and 8 pixels.
        let m =
            StoreManifest::new(Region::on_grid(1.0, 0, 0, 100, 40), 32, all_layers()).with_lods(3);
        assert!(m.validate().is_ok());
        assert_eq!((m.tiles_x(0), m.tiles_y(0)), (4, 2));
        let r = m.tile_region(0, 3, 1).unwrap();
        assert_eq!((r.world_px(), r.w, r.h), ([96, 32], 4, 8));
        assert!(m.tile_region(0, 4, 0).is_none());
        assert!(m.tile_region(3, 0, 0).is_none());
        // Level 2: 25 x 10 pixels of size 4: one tile.
        let g2 = m.region(2);
        assert_eq!((g2.px, g2.w, g2.h), (4.0, 25, 10));
        assert_eq!((m.tiles_x(2), m.tiles_y(2)), (1, 1));
        assert_eq!(m.lod_px(2), 4.0);
        assert_eq!(m.lod_for_px(0.5), 0);
        assert_eq!(m.lod_for_px(1.0), 0);
        assert_eq!(m.lod_for_px(3.9), 1);
        assert_eq!(m.lod_for_px(4.0), 2);
        assert_eq!(m.lod_for_px(100.0), 2);
        let cov = m.tiles_covering(0, &Region::on_grid(1.0, 30, 5, 40, 30));
        assert_eq!(cov, vec![[0, 0], [1, 0], [2, 0], [0, 1], [1, 1], [2, 1]]);
        assert!(
            m.tiles_covering(0, &Region::on_grid(1.0, 500, 0, 4, 4))
                .is_empty()
        );
        assert!(
            m.tiles_covering(0, &Region::on_grid(2.0, 0, 0, 4, 4))
                .is_empty()
        );
        assert!(
            m.tiles_covering(9, &Region::on_grid(1.0, 0, 0, 4, 4))
                .is_empty()
        );
        assert_eq!(m.layer_index("mask8"), Some(3));
        assert_eq!(m.layer_index("nope"), None);
    }

    #[test]
    fn create_open_and_manifest_round_trip() {
        let d = tmpdir();
        let m = manifest(64, 32, 16, all_layers()).with_lods(2);
        let s = TileStore::create(d.path(), m.clone(), StoreOptions::default()).unwrap();
        assert_eq!(s.manifest(), &m);
        assert!(!s.is_complete());
        assert!(matches!(
            TileStore::create(d.path(), m.clone(), StoreOptions::default()),
            Err(TileError::Exists(_))
        ));
        let k = s.key("height", 0, 1, 1).unwrap();
        s.write_tile(k, tile_field(&s, k, 0)).unwrap();
        s.set_complete(true).unwrap();
        assert!(s.is_complete());
        drop(s);
        // A stray temporary file is removed at open.
        let stray = d.path().join("L0/height/y0001/x0000.ttl.tmp-1-1");
        fs::write(&stray, b"junk").unwrap();
        let s = TileStore::open(d.path(), StoreOptions::default()).unwrap();
        assert!(s.manifest().complete);
        assert!(!stray.exists());
        assert_eq!(s.tiles_done("height", 0).unwrap(), vec![[1, 1]]);
        assert!(s.read_tile(k).unwrap().bits_eq(&tile_field(&s, k, 0)));
        assert!(matches!(
            TileStore::open(&d.path().join("none"), StoreOptions::default()),
            Err(TileError::Io { .. })
        ));
        fs::write(d.path().join(MANIFEST_FILE), b"{").unwrap();
        assert!(matches!(
            TileStore::open(d.path(), StoreOptions::default()),
            Err(TileError::Manifest(_))
        ));
    }

    #[test]
    fn keys_paths_and_shape_errors() {
        let d = tmpdir();
        let s = TileStore::create(
            d.path(),
            manifest(64, 32, 16, all_layers()),
            StoreOptions::default(),
        )
        .unwrap();
        assert!(s.key("nope", 0, 0, 0).is_err());
        assert!(s.key("height", 0, 4, 0).is_err());
        assert!(s.key("height", 1, 0, 0).is_err());
        assert!(s.layer_spec(99).is_err());
        let k = s.key("color", 0, 3, 1).unwrap();
        assert!(
            s.tile_path(k)
                .unwrap()
                .ends_with("L0/color/y0001/x0003.ttl")
        );
        // Wrong region, channels, kind.
        let other = TileKey::new(k.layer, 0, 0, 0);
        assert!(matches!(
            s.write_tile(k, tile_field(&s, other, 0)),
            Err(TileError::Shape(_))
        ));
        let r = s.tile_region(k).unwrap();
        assert!(matches!(
            s.write_tile(k, Field::new(FieldKind::Height, r)),
            Err(TileError::Shape(_))
        ));
        assert!(matches!(
            s.write_tile(k, Field::with_channels(FieldKind::Mask, r, 4)),
            Err(TileError::Shape(_))
        ));
        // NaN in a quantized layer.
        let k8 = s.key("mask8", 0, 0, 0).unwrap();
        let mut f = tile_field(&s, k8, 0);
        f.set(0, 0, 0, f32::NAN);
        assert!(matches!(s.write_tile(k8, f), Err(TileError::Codec(_))));
        assert!(matches!(s.read_tile(k8), Err(TileError::Missing(_))));
        assert!(!s.has_tile(k8));
        let e: NodeError = TileError::Missing("x".into()).into();
        assert!(matches!(e, NodeError::Io(_)));
        let e: NodeError = TileError::Shape("x".into()).into();
        assert!(matches!(e, NodeError::Contract(_)));
        let e: NodeError = TileError::NoRefs("x".into()).into();
        assert!(matches!(e, NodeError::Failed(_)));
    }

    #[test]
    fn every_codec_round_trips_through_disk() {
        let d = tmpdir();
        let opts = StoreOptions {
            ram_cap: 0,
            ..StoreOptions::default()
        };
        let s = TileStore::create(d.path(), manifest(40, 24, 16, all_layers()), opts).unwrap();
        for li in 0..5u16 {
            for ty in 0..2 {
                for tx in 0..3 {
                    let k = TileKey::new(li, 0, tx, ty);
                    let f = tile_field(&s, k, 1);
                    s.write_tile(k, f.clone()).unwrap();
                    let back = s.read_tile(k).unwrap();
                    let spec = s.layer_spec(li).unwrap();
                    let range = codec::tile_range(spec.codec, f.data(), spec.range).unwrap();
                    let mut expect = f.clone();
                    codec::lossy_roundtrip(spec.codec, expect.data_mut(), range);
                    expect.unit = spec.unit;
                    assert!(back.bits_eq(&expect), "layer {li} tile {tx},{ty}");
                    assert_eq!(back.unit, spec.unit);
                }
            }
        }
        assert_eq!(s.stats().ram_tiles, 0);
        assert_eq!(s.tiles_done("color", 0).unwrap().len(), 6);
    }

    #[test]
    fn cached_value_equals_disk_value_for_lossy_codecs() {
        let d = tmpdir();
        let s = TileStore::create(
            d.path(),
            manifest(32, 32, 16, all_layers()),
            StoreOptions::default(),
        )
        .unwrap();
        for li in 0..5u16 {
            let k = TileKey::new(li, 0, 1, 0);
            s.write_tile(k, tile_field(&s, k, 2)).unwrap();
            let cached = s.read_tile(k).unwrap();
            s.clear_ram();
            let disk = s.read_tile(k).unwrap();
            assert!(cached.bits_eq(&disk), "layer {li}");
        }
        let st = s.stats();
        assert!(st.hits >= 5 && st.misses >= 5);
    }

    #[test]
    fn corrupt_files_are_reported() {
        let d = tmpdir();
        let opts = StoreOptions {
            ram_cap: 0,
            ..StoreOptions::default()
        };
        let s = TileStore::create(d.path(), manifest(32, 32, 16, all_layers()), opts).unwrap();
        let k = s.key("height", 0, 0, 0).unwrap();
        s.write_tile(k, tile_field(&s, k, 0)).unwrap();
        let p = s.tile_path(k).unwrap();
        let mut b = fs::read(&p).unwrap();
        let n = b.len();
        b[n - 3] ^= 0x10;
        fs::write(&p, &b).unwrap();
        assert!(matches!(s.read_tile(k), Err(TileError::Corrupt { .. })));
        fs::write(&p, &b[..10]).unwrap();
        assert!(matches!(s.read_tile(k), Err(TileError::Corrupt { .. })));
        // A tile of another layer (codec mismatch) in the wrong place.
        let kz = s.key("height_z", 0, 0, 0).unwrap();
        s.write_tile(kz, tile_field(&s, kz, 0)).unwrap();
        fs::copy(s.tile_path(kz).unwrap(), &p).unwrap();
        assert!(matches!(s.read_tile(k), Err(TileError::Corrupt { .. })));
        // A file deleted behind the store's back reads as missing.
        fs::remove_file(&p).unwrap();
        assert!(matches!(s.read_tile(k), Err(TileError::Missing(_))));
    }

    /// Plan B1 definition of done: 100,000 tile round trips (through the files: no RAM cache).
    #[test]
    fn hundred_thousand_tile_round_trips() {
        let d = tmpdir();
        let layers = vec![
            LayerSpec::new("a", FieldKind::Height, Codec::F32Lz4),
            LayerSpec::new("b", FieldKind::Height, Codec::F32Zstd),
            LayerSpec::new("c", FieldKind::Height, Codec::U16Zstd),
            LayerSpec::new("d", FieldKind::Mask, Codec::U8Zstd),
            LayerSpec::new("e", FieldKind::Height, Codec::F16Lz4),
        ];
        // 5 layers x 160 x 125 tiles of 4 x 4 pixels = 100,000 tiles.
        let m = StoreManifest::new(Region::on_grid(1.0, 0, 0, 640, 500), 4, layers);
        let opts = StoreOptions {
            ram_cap: 0,
            ..StoreOptions::default()
        };
        let s = TileStore::create(d.path(), m, opts).unwrap();
        let pool = EvalPool::new("terrane-eval", 4, 0).unwrap();
        let total = 5 * 160 * 125;
        let keys: Vec<TileKey> = (0..total)
            .map(|i| {
                TileKey::new(
                    (i % 5) as u16,
                    0,
                    (i / 5 % 160) as u32,
                    (i / 5 / 160) as u32,
                )
            })
            .collect();
        let bad = pool.install(|| {
            par::map_reduce(
                keys.len() as u32,
                |rows| {
                    let mut bad = 0u32;
                    for i in rows {
                        let k = keys[i as usize];
                        let f = tile_field(&s, k, 0);
                        let spec = s.layer_spec(k.layer).unwrap();
                        let range = codec::tile_range(spec.codec, f.data(), spec.range).unwrap();
                        let mut expect = f.clone();
                        codec::lossy_roundtrip(spec.codec, expect.data_mut(), range);
                        expect.unit = spec.unit;
                        s.write_tile(k, f).unwrap();
                        let back = s.read_tile(k).unwrap();
                        bad += u32::from(!back.bits_eq(&expect));
                    }
                    bad
                },
                |a, b| a + b,
            )
        });
        assert_eq!(bad, 0);
        assert_eq!(s.stats().tiles, total);
        let reopened = TileStore::open(d.path(), opts).unwrap();
        assert_eq!(reopened.stats().tiles, total);
        assert_eq!(reopened.stats().disk_bytes, s.stats().disk_bytes);
        assert_eq!(reopened.tiles_done("c", 0).unwrap().len(), 160 * 125);
    }

    #[test]
    fn lru_evicts_least_recently_used_within_cap() {
        let d = tmpdir();
        // Tiles of 16 x 16 f32 = 1024 bytes; cap of 3 tiles.
        let opts = StoreOptions {
            ram_cap: 3 * 1024,
            ..StoreOptions::default()
        };
        let s = TileStore::create(d.path(), manifest(64, 16, 16, all_layers()), opts).unwrap();
        let k: Vec<TileKey> = (0..4).map(|x| TileKey::new(0, 0, x, 0)).collect();
        for &key in &k[..3] {
            s.write_tile(key, tile_field(&s, key, 0)).unwrap();
        }
        assert_eq!(s.stats().ram_tiles, 3);
        assert_eq!(s.stats().ram_bytes, 3 * 1024);
        // Touch tile 0, then write tile 3: tile 1 (least recent) goes.
        s.read_tile(k[0]).unwrap();
        s.write_tile(k[3], tile_field(&s, k[3], 0)).unwrap();
        let st = s.stats();
        assert_eq!((st.ram_tiles, st.evictions), (3, 1));
        let hits = st.hits;
        s.read_tile(k[0]).unwrap();
        s.read_tile(k[3]).unwrap();
        assert_eq!(s.stats().hits, hits + 2);
        let misses = s.stats().misses;
        let back = s.read_tile(k[1]).unwrap(); // from disk
        assert_eq!(s.stats().misses, misses + 1);
        assert!(back.bits_eq(&tile_field(&s, k[1], 0)));
        assert!(s.stats().ram_bytes <= 3 * 1024);
        // A tile larger than the cap is never cached.
        let big = StoreOptions {
            ram_cap: 100,
            ..StoreOptions::default()
        };
        let d2 = tmpdir();
        let s2 = TileStore::create(d2.path(), manifest(64, 16, 16, all_layers()), big).unwrap();
        s2.write_tile(k[0], tile_field(&s2, k[0], 0)).unwrap();
        s2.read_tile(k[0]).unwrap();
        assert_eq!(s2.stats().ram_tiles, 0);
    }

    #[test]
    fn disk_cap_refuses_and_release_frees() {
        let d = tmpdir();
        let probe_dir = tmpdir();
        let probe = TileStore::create(
            probe_dir.path(),
            manifest(64, 16, 16, all_layers()),
            StoreOptions::default(),
        )
        .unwrap();
        let k0 = TileKey::new(0, 0, 0, 0);
        probe.write_tile(k0, tile_field(&probe, k0, 0)).unwrap();
        let one = probe.stats().disk_bytes;
        // Room for 2 tiles of about `one` bytes (the values differ per tile; give 10 % slack).
        let cap = one * 2 + one / 10;
        let opts = StoreOptions {
            disk_cap: Some(cap),
            ..StoreOptions::default()
        };
        let s = TileStore::create(d.path(), manifest(64, 16, 16, all_layers()), opts).unwrap();
        let k: Vec<TileKey> = (0..4).map(|x| TileKey::new(0, 0, x, 0)).collect();
        s.set_refs(k[0], 2).unwrap();
        s.write_tile(k[0], tile_field(&s, k[0], 0)).unwrap();
        s.write_tile(k[1], tile_field(&s, k[1], 0)).unwrap();
        let err = s.write_tile(k[2], tile_field(&s, k[2], 0)).unwrap_err();
        assert!(matches!(err, TileError::DiskCap { cap: c, .. } if c == cap));
        assert!(!s.has_tile(k[2]));
        assert!(s.stats().disk_bytes <= cap);
        // Two releases bring the count to 0: tile 0 is deleted from disk and RAM.
        assert_eq!(s.refs(k[0]), 2);
        assert_eq!(s.release(k[0]).unwrap(), 1);
        assert!(s.has_tile(k[0]));
        assert_eq!(s.release(k[0]).unwrap(), 0);
        assert!(!s.has_tile(k[0]));
        assert!(!s.tile_path(k[0]).unwrap().exists());
        assert!(matches!(s.read_tile(k[0]), Err(TileError::Missing(_))));
        assert!(matches!(s.release(k[0]), Err(TileError::NoRefs(_))));
        s.write_tile(k[2], tile_field(&s, k[2], 0)).unwrap();
        // Overwriting a tile replaces its bytes, it does not add them.
        let before = s.stats().disk_bytes;
        s.write_tile(k[2], tile_field(&s, k[2], 0)).unwrap();
        assert_eq!(s.stats().disk_bytes, before);
        // add_refs / set_refs(0) / remove_tile.
        assert_eq!(s.add_refs(k[1], 3).unwrap(), 3);
        s.set_refs(k[1], 0).unwrap();
        assert!(!s.has_tile(k[1]));
        s.remove_tile(k[2]).unwrap();
        assert_eq!(s.stats().disk_bytes, 0);
        assert_eq!(s.stats().tiles, 0);
    }

    #[test]
    fn async_writes_count_as_pending_and_drop_their_ticket() {
        let d = tmpdir();
        let s = TileStore::create(
            d.path(),
            manifest(64, 64, 16, all_layers()),
            StoreOptions::default(),
        )
        .unwrap();
        let io = IoThreads::start().unwrap();
        let window = Arc::new(());
        let mut tickets = Vec::new();
        for ty in 0..4 {
            for tx in 0..4 {
                let k = TileKey::new(1, 0, tx, ty);
                let t = s
                    .write_tile_async(&io, k, tile_field(&s, k, 0), Arc::clone(&window))
                    .unwrap();
                tickets.push(t);
                // Readable at once (RAM or pending bytes).
                assert!(s.read_tile(k).unwrap().bits_eq(&tile_field(&s, k, 0)));
            }
        }
        for t in tickets {
            t.wait().unwrap().unwrap();
        }
        s.wait_writes();
        assert_eq!(s.pending_writes(), 0);
        assert_eq!(Arc::strong_count(&window), 1, "every ticket was dropped");
        assert_eq!(s.tiles_done("height_z", 0).unwrap().len(), 16);
        // Errors before the queue are returned at once.
        let k = TileKey::new(1, 0, 0, 0);
        assert!(
            s.write_tile_async(
                &io,
                k,
                Field::new(FieldKind::Mask, s.tile_region(k).unwrap()),
                ()
            )
            .is_err()
        );
        // Reads of pending bytes: no RAM cache, so a read right after the queue decodes them.
        let d2 = tmpdir();
        let s2 = TileStore::create(
            d2.path(),
            manifest(64, 64, 16, all_layers()),
            StoreOptions {
                ram_cap: 0,
                ..StoreOptions::default()
            },
        )
        .unwrap();
        for i in 0..16u32 {
            let k = TileKey::new(2, 0, i % 4, i / 4);
            let _t = s2
                .write_tile_async(&io, k, tile_field(&s2, k, 0), ())
                .unwrap();
            let back = s2.read_tile(k).unwrap();
            let spec = s2.layer_spec(2).unwrap();
            let mut e = tile_field(&s2, k, 0);
            let range = codec::tile_range(spec.codec, e.data(), spec.range).unwrap();
            codec::lossy_roundtrip(spec.codec, e.data_mut(), range);
            assert!(back.bits_eq(&e));
        }
        s2.wait_writes();
        io.wait_idle();
    }

    #[test]
    fn newest_write_wins_and_deletion_discards_in_flight_writes() {
        let d = tmpdir();
        let opts = StoreOptions {
            ram_cap: 0,
            ..StoreOptions::default()
        };
        let s = TileStore::create(d.path(), manifest(32, 32, 16, all_layers()), opts).unwrap();
        let io = IoThreads::start().unwrap();
        let k = TileKey::new(0, 0, 0, 0);
        for v in 0..50 {
            s.write_tile_async(&io, k, tile_field(&s, k, v), ())
                .unwrap();
        }
        s.wait_writes();
        assert!(s.read_tile(k).unwrap().bits_eq(&tile_field(&s, k, 49)));
        let one = s.stats().disk_bytes;
        assert_eq!(fs::metadata(s.tile_path(k).unwrap()).unwrap().len(), one);
        // Delete while writes are in flight: nothing is left afterwards.
        for v in 0..20 {
            s.write_tile_async(&io, k, tile_field(&s, k, v), ())
                .unwrap();
        }
        s.remove_tile(k).unwrap();
        s.wait_writes();
        assert!(!s.has_tile(k));
        assert_eq!(s.stats().disk_bytes, 0);
        let leftovers: Vec<_> = fs::read_dir(s.tile_path(k).unwrap().parent().unwrap())
            .unwrap()
            .flatten()
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    /// Plan B1 definition of done: concurrent readers and writers.
    #[test]
    fn concurrent_readers_and_writers() {
        let d = tmpdir();
        let opts = StoreOptions {
            ram_cap: 6 * 1024, // small: forces evictions and disk reads
            ..StoreOptions::default()
        };
        let s = TileStore::create(d.path(), manifest(64, 64, 16, all_layers()), opts).unwrap();
        let io = IoThreads::start().unwrap();
        let pool = EvalPool::new("terrane-eval", 4, 0).unwrap();
        let keys: Vec<TileKey> = (0..16).map(|i| TileKey::new(0, 0, i % 4, i / 4)).collect();
        for &k in &keys {
            s.write_tile(k, tile_field(&s, k, 0)).unwrap();
        }
        const VERSIONS: u32 = 8;
        let failures = pool.install(|| {
            par::map_reduce(
                256,
                |rows| {
                    let mut fails = 0u32;
                    for i in rows {
                        let k = keys[(i % 16) as usize];
                        if i % 4 == 0 {
                            let v = 1 + (i / 16) % VERSIONS;
                            let f = tile_field(&s, k, v);
                            if i % 8 == 0 {
                                s.write_tile(k, f).unwrap();
                            } else {
                                s.write_tile_async(&io, k, f, ()).unwrap();
                            }
                        } else {
                            // A read sees one whole version: the tile minus the version-0 field
                            // must be a constant multiple of 3.
                            let t = s.read_tile(k).unwrap();
                            let base = tile_field(&s, k, 0);
                            let d0 = t.data()[0] - base.data()[0];
                            let whole = t
                                .data()
                                .iter()
                                .zip(base.data())
                                .all(|(a, b)| (a - b - d0).abs() < 1e-3);
                            let v = d0 / 3.0;
                            let valid =
                                (v - v.round()).abs() < 1e-3 && v.round() as u32 <= VERSIONS;
                            fails += u32::from(!(whole && valid));
                        }
                    }
                    fails
                },
                |a, b| a + b,
            )
        });
        s.wait_writes();
        assert_eq!(failures, 0);
        assert_eq!(s.pending_writes(), 0);
        // Every tile file is complete and readable after the storm.
        s.clear_ram();
        for &k in &keys {
            s.read_tile(k).unwrap();
        }
        let reopened = TileStore::open(d.path(), opts).unwrap();
        assert_eq!(reopened.stats().disk_bytes, s.stats().disk_bytes);
    }

    #[test]
    fn read_region_stitches_exactly() {
        let d = tmpdir();
        let s = TileStore::create(
            d.path(),
            manifest(100, 40, 16, all_layers()),
            StoreOptions::default(),
        )
        .unwrap();
        let li = s.layer_id("height").unwrap();
        let m = s.manifest().clone();
        for ty in 0..m.tiles_y(0) {
            for tx in 0..m.tiles_x(0) {
                let k = TileKey::new(li, 0, tx, ty);
                s.write_tile(k, tile_field(&s, k, 0)).unwrap();
            }
        }
        let g = m.region(0);
        let [gx, gy] = g.world_px();
        let whole = Field::from_fn(FieldKind::Height, g, |x, y, c| {
            value(li, gx + x as i64, gy + y as i64, c, 0)
        });
        let all = s.read_region("height", g, Filter::Bilinear).unwrap();
        assert!(all.bits_eq(&whole));
        // A window across 6 tiles at an odd offset.
        let sub = Region::on_grid(g.px, gx + 13, gy + 7, 37, 29);
        let got = s.read_region("height", sub, Filter::Nearest).unwrap();
        assert!(got.bits_eq(&whole.crop(&sub).unwrap()));
        // Partly outside the store: edge values extend.
        let out = Region::on_grid(g.px, gx - 5, gy + 2, 10, 3);
        let got = s.read_region("height", out, Filter::Nearest).unwrap();
        assert_eq!(got.get(0, 0, 0), whole.get(0, 2, 0));
        assert_eq!(got.get(9, 2, 0), whole.get(4, 4, 0));
        // Missing tiles and bad requests are errors.
        let s2d = tmpdir();
        let s2 = TileStore::create(
            s2d.path(),
            manifest(100, 40, 16, all_layers()),
            StoreOptions::default(),
        )
        .unwrap();
        assert!(matches!(
            s2.read_region("height", g, Filter::Nearest),
            Err(TileError::Missing(_))
        ));
        assert!(s.read_region("nope", g, Filter::Nearest).is_err());
        assert!(
            s.read_region("height", Region::on_grid(2.0, 0, 0, 0, 4), Filter::Nearest)
                .is_err()
        );
    }

    #[test]
    fn read_region_resamples_like_the_whole_field() {
        let d = tmpdir();
        let s = TileStore::create(
            d.path(),
            manifest(96, 64, 16, all_layers()),
            StoreOptions::default(),
        )
        .unwrap();
        let li = s.layer_id("height").unwrap();
        let m = s.manifest().clone();
        for ty in 0..m.tiles_y(0) {
            for tx in 0..m.tiles_x(0) {
                let k = TileKey::new(li, 0, tx, ty);
                s.write_tile(k, tile_field(&s, k, 0)).unwrap();
            }
        }
        let g = m.region(0);
        let [gx, gy] = g.world_px();
        let whole = Field::from_fn(FieldKind::Height, g, |x, y, c| {
            value(li, gx + x as i64, gy + y as i64, c, 0)
        });
        // Finer (upsample), coarser (area) and off-grid targets; partly outside too.
        let rect = g.rect();
        let targets = [
            Region::on_grid(
                0.5,
                (rect.min.x / 0.5) as i64 + 21,
                (rect.min.y / 0.5) as i64 + 9,
                50,
                40,
            ),
            Region::on_grid(
                3.0,
                (rect.min.x / 3.0) as i64 + 3,
                (rect.min.y / 3.0) as i64 + 1,
                20,
                15,
            ),
            Region::on_grid(
                2.0,
                (rect.min.x / 2.0) as i64 - 4,
                (rect.min.y / 2.0) as i64 + 2,
                30,
                20,
            ),
        ];
        for t in targets {
            for f in [
                Filter::Nearest,
                Filter::Bilinear,
                Filter::CatmullRom,
                Filter::Area,
            ] {
                let got = s.read_region("height", t, f).unwrap();
                let expect = resample(&whole, t, f);
                assert!(got.bits_eq(&expect), "{t:?} {f:?}");
            }
        }
    }

    #[test]
    fn read_region_picks_the_pyramid_level() {
        let d = tmpdir();
        let m = manifest(64, 64, 16, all_layers()).with_lods(3);
        let s = TileStore::create(d.path(), m.clone(), StoreOptions::default()).unwrap();
        let li = s.layer_id("height").unwrap();
        // Fill level 2 only with a constant; a request at its pixel size must read it.
        for ty in 0..m.tiles_y(2) {
            for tx in 0..m.tiles_x(2) {
                let k = TileKey::new(li, 2, tx, ty);
                let r = s.tile_region(k).unwrap();
                s.write_tile(k, Field::filled(FieldKind::Height, r, 7.0))
                    .unwrap();
            }
        }
        let g2 = m.region(2);
        let got = s.read_region("height", g2, Filter::Area).unwrap();
        assert!(got.data().iter().all(|&v| v == 7.0));
        let coarser = g2.coarsen(2);
        let got = s.read_region("height", coarser, Filter::Area).unwrap();
        assert!(got.data().iter().all(|&v| v == 7.0));
        // Level 0 is missing.
        assert!(s.read_region("height", m.region(0), Filter::Area).is_err());
    }
}
