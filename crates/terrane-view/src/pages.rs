//! Array-texture pages of the terrain: layout, page extraction with gutters, CPU height levels
//! and per-node height ranges (plan 2.7).
//!
//! Owner: V1.
//!
//! **Layout.** The terrain is a height field of `w x h` pixels of size `px` whose pixel (0, 0)
//! has its min corner at `origin` ([`TerrainLayout`]). Level `l` has pixels of size `px * 2^l`
//! and `ceil(w / 2^l) x ceil(h / 2^l)` of them; its pixel `(i, j)` is the box mean of level
//! `l - 1` pixels `2i .. 2i + 1, 2j .. 2j + 1` (clamped at an odd edge). All levels come from
//! the same CPU pyramid ([`TerrainLevels`]), so every page agrees with every other page.
//!
//! Each level is cut into pages of `page_px x page_px` pixels; page `(l, x, y)` holds level
//! pixels `x * page_px .. (x + 1) * page_px` (columns) plus a gutter of [`GUTTER`] = 2 texels on
//! every side, copied from the neighbouring pages (clamped to the terrain edge). One page is one
//! layer of a 2D array texture (`R32Float` for height, `Rgba8UnormSrgb` for colour). The gutter
//! lets the shader do its manual bilinear interpolation and the +-1 texel differences of the
//! per-pixel normals inside one layer anywhere in the page, so a render across page boundaries
//! equals a single-page render.
//!
//! Levels run from `min_level` (0 on hardware; the smallest level whose size is at most the
//! texture cap in software mode, plan 2.7 "viewport textures capped at 4096") to `max_level`, the
//! first level that is at most [`COARSEST_PX`] pixels on its long side. Coarser CDLOD nodes read
//! `max_level`.
//!
//! **Node ranges.** CDLOD needs the height range of every node for culling. [`NodeRanges`] keeps
//! per level the min/max of the blocks of [`BLOCK_PX`] level pixels (one CDLOD node of that
//! level), computed from the uploaded pages (block plus gutter). It also keeps the range of each
//! block together with every finer block under it (the subtree): a coarser texel is a mean, so
//! the finer levels under a block can go above or below the range of the block itself.

use glam::DVec2;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::par;
use terrane_core::region::{DRect, Region};
use thiserror::Error;

/// Texels of gutter on every side of a page.
pub const GUTTER: u32 = 2;
/// Default page size in texels (without gutters), plan 2.7.
pub const DEFAULT_PAGE_PX: u32 = 2048;
/// The smallest page of a [`TerrainLayout::fitted`] layout.
pub const SMALLEST_PAGE_PX: u32 = 256;
/// The page that [`TerrainLayout::fitted`] starts with for a large terrain. Small pages waste few
/// texels beside and in the coarse levels, and each is a short write.
pub const FITTED_PAGE_PX: u32 = 512;
/// Most pages of a fitted layout, if larger pages can prevent more: each device has this many
/// array layers.
pub const MOST_PAGES: u32 = 256;
/// The coarsest page level is the first one at most this many pixels on its long side.
pub const COARSEST_PX: u32 = 256;
/// Level pixels per side of one node-range block (= cells per CDLOD node side).
pub const BLOCK_PX: u32 = 64;
/// Most page levels a layout can have (the shader's level table holds 16).
pub const MAX_LEVELS: u32 = 16;

/// Errors of page handling.
#[derive(Clone, Debug, Error, PartialEq)]
pub enum PageError {
    #[error("terrain layout: {0}")]
    BadLayout(String),
    #[error("page {0:?} is not in the layout")]
    NoSuchPage(PageId),
    #[error("field pixel size {got} does not match level {level} pixel size {want}")]
    PixelSize { level: u32, got: f64, want: f64 },
    #[error("field is not on the level grid of the terrain (offset {0} pixels)")]
    OffGrid(f64),
    #[error("field has no pixels")]
    Empty,
    #[error("colour page needs {want} bytes, got {got}")]
    ColorBytes { want: usize, got: usize },
}

/// A page: level, column and row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PageId {
    pub level: u32,
    pub x: u32,
    pub y: u32,
}

impl PageId {
    pub const fn new(level: u32, x: u32, y: u32) -> Self {
        PageId { level, x, y }
    }
}

/// Where the terrain is and how it is cut into pages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainLayout {
    /// World position of the min corner of pixel (0, 0) of level 0.
    pub origin: DVec2,
    /// Level-0 pixel size in metres.
    pub px: f64,
    /// Level-0 size in pixels.
    pub w: u32,
    pub h: u32,
    /// Page size in texels, without gutters.
    pub page_px: u32,
    /// Finest level kept on the GPU (software texture cap).
    pub min_level: u32,
}

impl TerrainLayout {
    /// The layout of a terrain on `region`, cut into pages of `page_px` texels, with the finest
    /// level at most `max_texture_px` pixels on its long side.
    pub fn new(region: Region, page_px: u32, max_texture_px: u32) -> Result<Self, PageError> {
        if region.is_empty() || region.w < 2 || region.h < 2 {
            return Err(PageError::BadLayout(format!(
                "terrain needs at least 2 x 2 pixels and a positive pixel size: {region:?}"
            )));
        }
        if !(region.origin.is_finite()) {
            return Err(PageError::BadLayout("origin is not finite".into()));
        }
        if page_px < BLOCK_PX || !page_px.is_power_of_two() {
            return Err(PageError::BadLayout(format!(
                "page size {page_px} must be a power of two of at least {BLOCK_PX}"
            )));
        }
        let mut l = TerrainLayout {
            origin: region.origin,
            px: region.px,
            w: region.w,
            h: region.h,
            page_px,
            min_level: 0,
        };
        let cap = max_texture_px.max(COARSEST_PX);
        while l.level_size(l.min_level)[0].max(l.level_size(l.min_level)[1]) > cap {
            l.min_level += 1;
        }
        if l.max_level() - l.min_level + 1 > MAX_LEVELS {
            return Err(PageError::BadLayout(format!(
                "terrain {} x {} needs more than {MAX_LEVELS} page levels",
                region.w, region.h
            )));
        }
        Ok(l)
    }

    /// [`TerrainLayout::new`] with the page size that suits the terrain: the next power of two of
    /// the finest level's long side, from [`SMALLEST_PAGE_PX`] to [`FITTED_PAGE_PX`], and larger
    /// only while there are more than [`MOST_PAGES`] pages. Never above `max_page_px`. A page is
    /// always sent whole, so a page of 2048 for a picture of 256 is almost all waste.
    pub fn fitted(
        region: Region,
        max_page_px: u32,
        max_texture_px: u32,
    ) -> Result<Self, PageError> {
        let mut l = Self::new(region, max_page_px, max_texture_px)?;
        let [w, h] = l.level_size(l.min_level);
        let fit = w.max(h).next_power_of_two();
        l.page_px = fit.clamp(SMALLEST_PAGE_PX, FITTED_PAGE_PX).min(max_page_px);
        while l.page_count() > MOST_PAGES && l.page_px < max_page_px {
            l.page_px *= 2;
        }
        Ok(l)
    }

    /// The level-0 region.
    pub fn region(&self) -> Region {
        self.level_region(0)
    }

    /// Size of level `l` in pixels.
    pub fn level_size(&self, l: u32) -> [u32; 2] {
        let s = 1u64 << l.min(62);
        [
            (self.w as u64).div_ceil(s) as u32,
            (self.h as u64).div_ceil(s) as u32,
        ]
    }

    /// Pixel size of level `l` in metres.
    pub fn level_px(&self, l: u32) -> f64 {
        self.px * f64::from(1u32 << l.min(31))
    }

    /// The pixel grid of level `l` (same origin as level 0).
    pub fn level_region(&self, l: u32) -> Region {
        let [w, h] = self.level_size(l);
        Region {
            origin: self.origin,
            px: self.level_px(l),
            w,
            h,
        }
    }

    /// The coarsest page level: the first level at most [`COARSEST_PX`] pixels on its long
    /// side, and never below `min_level`.
    pub fn max_level(&self) -> u32 {
        let mut l = 0;
        while self.level_size(l)[0].max(self.level_size(l)[1]) > COARSEST_PX {
            l += 1;
        }
        l.max(self.min_level)
    }

    /// Texels per page side including both gutters.
    pub fn texels(&self) -> u32 {
        self.page_px + 2 * GUTTER
    }

    /// Pages of level `l` (columns, rows).
    pub fn pages_in_level(&self, l: u32) -> [u32; 2] {
        let [w, h] = self.level_size(l);
        [w.div_ceil(self.page_px), h.div_ceil(self.page_px)]
    }

    /// The page levels on the GPU, finest first.
    pub fn levels(&self) -> std::ops::RangeInclusive<u32> {
        self.min_level..=self.max_level()
    }

    /// Every page of every level, level by level, rows south to north.
    pub fn page_ids(&self) -> Vec<PageId> {
        let mut v = Vec::new();
        for l in self.levels() {
            v.extend(self.pages_of_level(l));
        }
        v
    }

    /// The pages of one level, rows south to north.
    pub fn pages_of_level(&self, l: u32) -> Vec<PageId> {
        let [px, py] = self.pages_in_level(l);
        let mut v = Vec::with_capacity((px * py) as usize);
        for y in 0..py {
            for x in 0..px {
                v.push(PageId::new(l, x, y));
            }
        }
        v
    }

    /// Number of pages (= array layers).
    pub fn page_count(&self) -> u32 {
        self.levels()
            .map(|l| {
                let [a, b] = self.pages_in_level(l);
                a * b
            })
            .sum()
    }

    /// The array layer of a page, `None` if the page is not in the layout.
    pub fn layer_of(&self, id: PageId) -> Option<u32> {
        if !self.levels().contains(&id.level) {
            return None;
        }
        let [px, py] = self.pages_in_level(id.level);
        if id.x >= px || id.y >= py {
            return None;
        }
        let before: u32 = (self.min_level..id.level)
            .map(|l| {
                let [a, b] = self.pages_in_level(l);
                a * b
            })
            .sum();
        Some(before + id.y * px + id.x)
    }

    /// Row of the first page of level `l` in the page table (levels stacked, finest first).
    pub fn table_row(&self, l: u32) -> u32 {
        (self.min_level..l).map(|k| self.pages_in_level(k)[1]).sum()
    }

    /// Size of the page table texture (columns, rows).
    pub fn table_size(&self) -> [u32; 2] {
        let w = self.pages_in_level(self.min_level)[0];
        let h = self.table_row(self.max_level() + 1);
        [w.max(1), h.max(1)]
    }

    /// The level pixels a page holds, without gutters (may extend past the terrain).
    pub fn page_region(&self, id: PageId) -> Region {
        let p = self.page_px;
        Region {
            origin: self.origin
                + DVec2::new(
                    (id.x * p) as f64 * self.level_px(id.level),
                    (id.y * p) as f64 * self.level_px(id.level),
                ),
            px: self.level_px(id.level),
            w: p,
            h: p,
        }
    }

    /// The level pixels a page holds including its gutters.
    pub fn page_region_with_gutter(&self, id: PageId) -> Region {
        let r = self.page_region(id);
        Region {
            origin: r.origin - DVec2::splat(GUTTER as f64 * r.px),
            px: r.px,
            w: r.w + 2 * GUTTER,
            h: r.h + 2 * GUTTER,
        }
    }

    /// The area the terrain mesh covers: from the centre of the first to the centre of the last
    /// level-0 pixel (the bilinear surface between pixel centres).
    pub fn mesh_rect(&self) -> DRect {
        let a = self.origin + DVec2::splat(0.5 * self.px);
        DRect::new(
            a,
            a + DVec2::new((self.w - 1) as f64 * self.px, (self.h - 1) as f64 * self.px),
        )
    }

    /// Checks `id`.
    fn check(&self, id: PageId) -> Result<(), PageError> {
        self.layer_of(id)
            .map(|_| ())
            .ok_or(PageError::NoSuchPage(id))
    }

    /// The level-pixel offset of `r`'s pixel (0, 0) from the level grid's pixel (0, 0), checked
    /// to be whole.
    fn grid_offset(&self, level: u32, r: &Region) -> Result<[i64; 2], PageError> {
        let want = self.level_px(level);
        if r.is_empty() {
            return Err(PageError::Empty);
        }
        if ((r.px - want) / want).abs() > 1e-9 {
            return Err(PageError::PixelSize {
                level,
                got: r.px,
                want,
            });
        }
        let o = (r.origin - self.origin) / want;
        let ro = o.round();
        let off = (o - ro).abs().max_element();
        if off > 1e-6 {
            return Err(PageError::OffGrid(off));
        }
        Ok([ro.x as i64, ro.y as i64])
    }

    /// Copies page `id` with its gutters out of `src` (`channels` values per pixel on region
    /// `src_region` of the page's level). Texels outside the terrain take the nearest terrain
    /// pixel; texels outside `src` take the nearest pixel of `src`.
    pub fn extract_page<T: Copy + Default + Send>(
        &self,
        id: PageId,
        src_region: &Region,
        src: &[T],
        channels: usize,
    ) -> Result<Vec<T>, PageError> {
        self.check(id)?;
        let [ox, oy] = self.grid_offset(id.level, src_region)?;
        let (sw, sh) = (src_region.w as i64, src_region.h as i64);
        if src.len() < (sw * sh) as usize * channels {
            return Err(PageError::Empty);
        }
        let [lw, lh] = self.level_size(id.level);
        let t = self.texels() as i64;
        let p = self.page_px as i64;
        let g = GUTTER as i64;
        let mut out = vec![T::default(); (t * t) as usize * channels];
        for (j, row) in out.chunks_mut(t as usize * channels).enumerate() {
            let gy = (id.y as i64 * p + j as i64 - g).clamp(0, lh as i64 - 1);
            let sy = (gy - oy).clamp(0, sh - 1);
            for i in 0..t {
                let gx = (id.x as i64 * p + i - g).clamp(0, lw as i64 - 1);
                let sx = (gx - ox).clamp(0, sw - 1);
                let s = ((sy * sw + sx) as usize) * channels;
                let d = i as usize * channels;
                row[d..d + channels].copy_from_slice(&src[s..s + channels]);
            }
        }
        Ok(out)
    }

    /// The texels of height page `id` (channel 0 of `f`, which must be on the page's level grid).
    pub fn height_page(&self, id: PageId, f: &Field) -> Result<Vec<f32>, PageError> {
        let ch = f.channels as usize;
        let mut v = self.extract_page(id, &f.region, f.data(), ch)?;
        if ch > 1 {
            v = v.chunks(ch).map(|c| c[0]).collect();
        }
        Ok(v)
    }
}

/// All page levels of one height field, built on the CPU (box pyramid).
#[derive(Clone, Debug)]
pub struct TerrainLevels {
    pub layout: TerrainLayout,
    /// `levels[i]` is level `layout.min_level + i`.
    pub levels: Vec<Field>,
}

impl TerrainLevels {
    /// Builds every level from the level-0 field `f` (channel 0, must cover the layout's
    /// level-0 region exactly). Runs its loops through `ops::par`; call it off the UI thread for
    /// large fields.
    pub fn build(layout: &TerrainLayout, f: &Field) -> Result<TerrainLevels, PageError> {
        let r = layout.region();
        let [ox, oy] = layout.grid_offset(0, &f.region)?;
        if ox != 0 || oy != 0 || f.region.w != r.w || f.region.h != r.h {
            return Err(PageError::BadLayout(format!(
                "field region {:?} is not the terrain region {r:?}",
                f.region
            )));
        }
        let mut cur = if f.channels == 1 {
            f.clone()
        } else {
            let mut c = Field::new(FieldKind::Height, f.region);
            let ch = f.channels as usize;
            for (d, s) in c.data_mut().iter_mut().zip(f.data().chunks(ch)) {
                *d = s[0];
            }
            c
        };
        let mut levels = Vec::new();
        for l in 0..=layout.max_level() {
            if l > 0 {
                cur = half(&cur, layout.level_region(l));
            }
            if l >= layout.min_level {
                levels.push(cur.clone());
            }
        }
        Ok(TerrainLevels {
            layout: *layout,
            levels,
        })
    }

    /// The field of level `l`, if it is a GPU level.
    pub fn level(&self, l: u32) -> Option<&Field> {
        l.checked_sub(self.layout.min_level)
            .and_then(|i| self.levels.get(i as usize))
    }

    /// The texels of page `id`.
    pub fn page(&self, id: PageId) -> Result<Vec<f32>, PageError> {
        let f = self.level(id.level).ok_or(PageError::NoSuchPage(id))?;
        self.layout.height_page(id, f)
    }
}

/// 2x box mean of `src` into `dst` (the next level grid); at an odd edge the mean of the pixels
/// that exist.
fn half(src: &Field, dst: Region) -> Field {
    let mut out = Field::new(FieldKind::Height, dst);
    let (sw, sh) = (src.region.w as usize, src.region.h as usize);
    let s = src.data();
    let dw = dst.w as usize;
    par::for_rows_mut(&mut out, |rows, band| {
        for (r, y) in rows.enumerate() {
            let y = y as usize;
            for x in 0..dw {
                let (mut acc, mut n) = (0.0f64, 0u32);
                for yy in [2 * y, 2 * y + 1] {
                    for xx in [2 * x, 2 * x + 1] {
                        if xx < sw && yy < sh {
                            acc += f64::from(s[yy * sw + xx]);
                            n += 1;
                        }
                    }
                }
                band[r * dw + x] = (acc / f64::from(n.max(1))) as f32;
            }
        }
    });
    out
}

/// A height range `(lowest, highest)` in metres.
pub type HeightRange = (f32, f32);

/// Which height range of a block [`NodeRanges`] gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeSpan {
    /// The texels of the block and its gutter, in its own level.
    Block,
    /// The block and every finer block under it. A coarser texel is the mean of finer ones, so
    /// a finer level can go above or below the range of the coarser block that holds it.
    Subtree,
}

/// The blocks of one level and their height ranges.
#[derive(Clone, Debug)]
struct LevelRanges {
    /// Blocks per side (columns, rows).
    blocks: [u32; 2],
    /// Per block, row by row: the range of [`RangeSpan::Block`].
    block: Vec<Option<HeightRange>>,
    /// Per block, row by row: the range of [`RangeSpan::Subtree`].
    subtree: Vec<Option<HeightRange>>,
}

impl LevelRanges {
    fn span(&self, span: RangeSpan) -> &[Option<HeightRange>] {
        match span {
            RangeSpan::Block => &self.block,
            RangeSpan::Subtree => &self.subtree,
        }
    }

    /// The index of block `(x, y)`, `None` outside the level.
    fn index(&self, x: u32, y: u32) -> Option<usize> {
        (x < self.blocks[0] && y < self.blocks[1]).then(|| (y * self.blocks[0] + x) as usize)
    }
}

/// The smallest range that holds `a` and `b`.
pub fn union_range(a: Option<HeightRange>, b: Option<HeightRange>) -> Option<HeightRange> {
    match (a, b) {
        (Some((a0, a1)), Some((b0, b1))) => Some((a0.min(b0), a1.max(b1))),
        (a, None) => a,
        (None, b) => b,
    }
}

/// Height ranges of CDLOD nodes, from the uploaded pages.
#[derive(Clone, Debug)]
pub struct NodeRanges {
    layout: TerrainLayout,
    /// Per GPU level, from `min_level`.
    levels: Vec<LevelRanges>,
}

impl NodeRanges {
    /// Empty ranges for `layout` (no page uploaded).
    pub fn new(layout: &TerrainLayout) -> Self {
        let levels = layout
            .levels()
            .map(|l| {
                let [w, h] = layout.level_size(l);
                let blocks = [w.div_ceil(BLOCK_PX), h.div_ceil(BLOCK_PX)];
                let count = (blocks[0] * blocks[1]) as usize;
                LevelRanges {
                    blocks,
                    block: vec![None; count],
                    subtree: vec![None; count],
                }
            })
            .collect();
        NodeRanges {
            layout: *layout,
            levels,
        }
    }

    /// Records the blocks of page `id` from its texels (with gutters).
    pub fn update(&mut self, id: PageId, texels: &[f32]) {
        let Some(i) = id.level.checked_sub(self.layout.min_level) else {
            return;
        };
        let Some(level) = self.levels.get_mut(i as usize) else {
            return;
        };
        let t = self.layout.texels() as usize;
        if texels.len() < t * t {
            return;
        }
        let per = self.layout.page_px / BLOCK_PX;
        let mut changed = Vec::new();
        for by in 0..per {
            for bx in 0..per {
                let (gx, gy) = (id.x * per + bx, id.y * per + by);
                let Some(k) = level.index(gx, gy) else {
                    continue;
                };
                // Block texels plus the gutter on every side (the bilinear and morph spill).
                let x0 = (bx * BLOCK_PX) as usize;
                let y0 = (by * BLOCK_PX) as usize;
                let n = (BLOCK_PX + 2 * GUTTER) as usize;
                let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
                for yy in y0..(y0 + n).min(t) {
                    for &h in &texels[yy * t + x0..yy * t + (x0 + n).min(t)] {
                        if h.is_finite() {
                            lo = lo.min(h);
                            hi = hi.max(h);
                        }
                    }
                }
                level.block[k] = (lo <= hi).then_some((lo, hi));
                changed.push((gx, gy));
            }
        }
        self.update_subtrees(i as usize, changed);
    }

    /// Height range of node `(level, x, y)` (node `x` covers level pixels `64 x .. 64 x + 64`):
    /// the range of its own block ([`RangeSpan::Block`]).
    pub fn range(&self, level: u32, x: u32, y: u32) -> Option<HeightRange> {
        self.span_range(RangeSpan::Block, level, x, y)
    }

    /// Height range of node `(level, x, y)` for `span`. Levels finer than any uploaded data use
    /// the coarser block that contains them; levels coarser than the last page level take the
    /// union of their children. `None` if no data covers the node.
    pub fn span_range(&self, span: RangeSpan, level: u32, x: u32, y: u32) -> Option<HeightRange> {
        let max = self.layout.max_level();
        if level > max {
            let d = level - max;
            if d >= 31 {
                return None;
            }
            let n = 1u32 << d;
            let bs = self.levels.last()?.blocks;
            let children = |i: u32, lim: u32| {
                let a = (u64::from(i) * u64::from(n)).min(u64::from(lim)) as u32;
                let b = ((u64::from(i) + 1) * u64::from(n)).min(u64::from(lim)) as u32;
                a..b
            };
            let mut acc = None;
            for cy in children(y, bs[1]) {
                for cx in children(x, bs[0]) {
                    acc = union_range(acc, self.span_range(span, max, cx, cy));
                }
            }
            return acc;
        }
        let (mut l, mut x, mut y) = (level.max(self.layout.min_level), x, y);
        if level < self.layout.min_level {
            let d = self.layout.min_level - level;
            x >>= d.min(31);
            y >>= d.min(31);
        }
        while l <= max {
            let ranges = &self.levels[(l - self.layout.min_level) as usize];
            if let Some(r) = ranges.index(x, y).and_then(|k| ranges.span(span)[k]) {
                return Some(r);
            }
            l += 1;
            x /= 2;
            y /= 2;
        }
        None
    }

    /// Range of the whole terrain (the root), `None` before any page.
    pub fn total(&self) -> Option<HeightRange> {
        self.levels
            .iter()
            .flat_map(|level| level.block.iter())
            .fold(None, |acc, r| union_range(acc, *r))
    }

    /// Recomputes the subtree ranges of the blocks `changed` of level index `i` and of every
    /// coarser block above them.
    fn update_subtrees(&mut self, mut i: usize, mut changed: Vec<(u32, u32)>) {
        while i < self.levels.len() && !changed.is_empty() {
            for &(x, y) in &changed {
                let mut acc = self.levels[i]
                    .index(x, y)
                    .and_then(|k| self.levels[i].block[k]);
                if let Some(finer) = i.checked_sub(1).map(|f| &self.levels[f]) {
                    for (cx, cy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        if let Some(k) = finer.index(2 * x + cx, 2 * y + cy) {
                            acc = union_range(acc, finer.subtree[k]);
                        }
                    }
                }
                if let Some(k) = self.levels[i].index(x, y) {
                    self.levels[i].subtree[k] = acc;
                }
            }
            changed = changed.iter().map(|&(x, y)| (x / 2, y / 2)).collect();
            changed.sort_unstable();
            changed.dedup();
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(w: u32, h: u32, page: u32, cap: u32) -> TerrainLayout {
        TerrainLayout::new(Region::on_grid(2.0, 0, 0, w, h), page, cap).expect("layout")
    }

    #[test]
    fn levels_and_pages_of_an_8k_terrain() {
        let l = layout(8192, 8192, 2048, 16384);
        assert_eq!(l.min_level, 0);
        assert_eq!(l.max_level(), 5);
        assert_eq!(l.pages_in_level(0), [4, 4]);
        assert_eq!(l.pages_in_level(1), [2, 2]);
        assert_eq!(l.pages_in_level(2), [1, 1]);
        assert_eq!(l.page_count(), 16 + 4 + 1 + 1 + 1 + 1);
        assert_eq!(l.texels(), 2052);
        assert_eq!(l.layer_of(PageId::new(1, 1, 1)), Some(19));
        assert_eq!(l.layer_of(PageId::new(1, 2, 0)), None);
        assert_eq!(l.layer_of(PageId::new(6, 0, 0)), None);
        assert_eq!(l.table_row(1), 4);
        assert_eq!(l.table_size(), [4, 4 + 2 + 1 + 1 + 1 + 1]);
        // Every layer is used exactly once.
        let mut layers: Vec<u32> = l.page_ids().iter().filter_map(|p| l.layer_of(*p)).collect();
        layers.sort_unstable();
        assert_eq!(layers, (0..l.page_count()).collect::<Vec<_>>());
    }

    #[test]
    fn a_fitted_layout_has_small_pages_and_few_layers() {
        let hardware = 16384;
        // width, height, texture cap -> page, layers
        let table = [
            (16, 16, hardware, 256, 1),
            (256, 256, hardware, 256, 1),
            (257, 40, hardware, 512, 2),
            (512, 512, hardware, 512, 2),
            (1024, 1024, hardware, 512, 6),
            (2048, 2048, hardware, 512, 22),
            (4096, 4096, hardware, 512, 86),
            (8192, 8192, hardware, 1024, 87),
            (8192, 8192, 4096, 512, 86),
            (16384, 16384, hardware, 2048, 88),
            (2048, 128, hardware, 512, 8),
            (4096, 2048, hardware, 512, 44),
            (262_144, 16, hardware, 512, 64),
            (262_144, 16, 4096, 512, 16),
        ];
        for (w, h, cap, page, layers) in table {
            let region = Region::on_grid(2.0, 0, 0, w, h);
            let l = TerrainLayout::fitted(region, DEFAULT_PAGE_PX, cap).expect("layout");
            assert_eq!((l.page_px, l.page_count()), (page, layers), "{w} x {h}");
            let bytes =
                |l: &TerrainLayout| u64::from(l.texels()).pow(2) * u64::from(l.page_count());
            let large = layout(w, h, DEFAULT_PAGE_PX, cap);
            assert!(bytes(&l) <= bytes(&large), "{w} x {h}");
            // only the pages differ
            assert_eq!(l.levels(), large.levels());
            assert_eq!(l.region(), large.region());
        }
    }

    #[test]
    fn a_fitted_layout_keeps_to_the_limits_for_every_size() {
        for w in [
            2, 3, 200, 700, 1500, 3000, 5000, 9000, 16384, 40_000, 262_144,
        ] {
            for h in [2, 17, 200, 1500, 5000, 16384] {
                let region = Region::on_grid(1.0, 0, 0, w, h);
                let l = TerrainLayout::fitted(region, DEFAULT_PAGE_PX, 16384).expect("layout");
                assert!(l.page_count() <= MOST_PAGES, "{w} x {h}: {l:?}");
                assert!(l.page_px.is_power_of_two() && l.page_px.is_multiple_of(BLOCK_PX));
                // small pages of the caller stay
                let small = TerrainLayout::fitted(region, 64, 16384).expect("layout");
                assert_eq!(small.page_px, 64);
            }
        }
    }

    #[test]
    fn software_cap_drops_fine_levels() {
        let l = layout(8192, 8192, 2048, 4096);
        assert_eq!(l.min_level, 1);
        assert_eq!(l.page_count(), 4 + 1 + 1 + 1 + 1);
        assert_eq!(l.layer_of(PageId::new(0, 0, 0)), None);
        assert_eq!(l.layer_of(PageId::new(1, 0, 0)), Some(0));
    }

    #[test]
    fn bad_layouts_are_errors() {
        assert!(TerrainLayout::new(Region::on_grid(1.0, 0, 0, 1, 5), 64, 4096).is_err());
        assert!(TerrainLayout::new(Region::on_grid(1.0, 0, 0, 64, 64), 100, 4096).is_err());
        assert!(TerrainLayout::new(Region::on_grid(1.0, 0, 0, 64, 64), 32, 4096).is_err());
        assert!(TerrainLayout::new(Region::on_grid(0.0, 0, 0, 64, 64), 64, 4096).is_err());
    }

    #[test]
    fn regions_and_mesh_rect() {
        let l = layout(300, 200, 64, 4096);
        let r = l.page_region(PageId::new(1, 2, 1));
        assert_eq!(r.px, 4.0);
        assert_eq!(r.origin, DVec2::new(128.0 * 4.0, 64.0 * 4.0));
        let g = l.page_region_with_gutter(PageId::new(1, 2, 1));
        assert_eq!(g.w, 68);
        assert_eq!(g.origin, r.origin - DVec2::splat(8.0));
        let m = l.mesh_rect();
        assert_eq!(m.min, DVec2::splat(1.0));
        assert_eq!(m.max, DVec2::new(599.0, 399.0));
    }

    fn ramp(l: &TerrainLayout) -> Field {
        Field::from_fn(FieldKind::Height, l.region(), |x, y, _| {
            (x + 1000 * y) as f32
        })
    }

    #[test]
    fn pages_hold_gutters_from_neighbours_and_clamp_at_edges() {
        let l = layout(130, 70, 64, 4096);
        let f = ramp(&l);
        let p = l.height_page(PageId::new(0, 1, 0), &f).expect("page");
        let t = l.texels() as usize;
        // Texel (2, 2) is level pixel (64, 0).
        assert_eq!(p[2 * t + 2], 64.0);
        // Left gutter comes from page 0.
        assert_eq!(p[2 * t], 62.0);
        // Bottom gutter clamps to row 0.
        assert_eq!(p[2], 64.0);
        // Right gutter: pixels 128 and 129 from page 2.
        assert_eq!(p[2 * t + 66], 128.0);
        assert_eq!(p[2 * t + 67], 129.0);
        // Page 2 starts at pixel 128; pixel 129 is the last column, 130 and on clamp to it.
        let q = l.height_page(PageId::new(0, 2, 1), &f).expect("page");
        assert_eq!(q[7 * t + 3], 69_000.0 + 129.0);
        assert_eq!(q[7 * t + 4], 69_000.0 + 129.0);
        // Row 69 is the last (texel row 2 + 5 of page row 1); row 70 clamps to it.
        assert_eq!(q[8 * t + 2], 69_000.0 + 128.0);
    }

    #[test]
    fn extract_checks_grid_and_pixel_size() {
        let l = layout(512, 512, 64, 4096);
        let f = ramp(&l);
        assert!(matches!(
            l.height_page(PageId::new(1, 0, 0), &f),
            Err(PageError::PixelSize { .. })
        ));
        let mut g = f.clone();
        g.region.origin.x += 0.5;
        assert!(matches!(
            l.height_page(PageId::new(0, 0, 0), &g),
            Err(PageError::OffGrid(_))
        ));
        assert!(matches!(
            l.height_page(PageId::new(0, 9, 0), &f),
            Err(PageError::NoSuchPage(_))
        ));
        // A field covering only part of the page is clamped at its edge.
        let part = f.crop(&Region::on_grid(2.0, 64, 0, 64, 64)).expect("crop");
        let p = l.height_page(PageId::new(0, 1, 0), &part).expect("page");
        assert_eq!(p[2 * l.texels() as usize], 64.0);
    }

    #[test]
    fn levels_are_box_means() {
        let l = layout(5, 3, 64, 4096);
        let f = Field::from_fn(FieldKind::Height, l.region(), |x, y, _| (x + 10 * y) as f32);
        let lv = TerrainLevels::build(&l, &f).expect("levels");
        assert_eq!(lv.levels.len(), 1);
        let l = layout(600, 300, 64, 4096);
        let f = Field::from_fn(FieldKind::Height, l.region(), |x, y, _| (x + 10 * y) as f32);
        let lv = TerrainLevels::build(&l, &f).expect("levels");
        assert_eq!(l.max_level(), 2);
        let l1 = lv.level(1).expect("level 1");
        assert_eq!(l1.region.w, 300);
        assert_eq!(l1.get(0, 0, 0), Some((0.0 + 1.0 + 10.0 + 11.0) / 4.0));
        let l2 = lv.level(2).expect("level 2");
        assert_eq!(l2.region.w, 150);
        assert_eq!(l2.region.h, 75);
        // Odd edge: row 74 of level 2 averages the one row 148 of level 1 that exists... level 1
        // has 150 rows, so row 74 uses rows 148 and 149.
        assert!(l2.get(0, 74, 0).is_some());
        assert!(lv.page(PageId::new(2, 2, 1)).is_ok());
        assert!(lv.page(PageId::new(3, 0, 0)).is_err());
        assert!(TerrainLevels::build(&layout(64, 64, 64, 4096), &f).is_err());
    }

    #[test]
    fn node_ranges_follow_uploads() {
        let l = layout(1024, 1024, 64, 4096);
        assert_eq!(l.max_level(), 2);
        let f = Field::from_fn(FieldKind::Height, l.region(), |x, y, _| (x + y) as f32);
        let lv = TerrainLevels::build(&l, &f).expect("levels");
        let mut r = NodeRanges::new(&l);
        assert_eq!(r.range(0, 0, 0), None);
        assert_eq!(r.total(), None);
        // Only the coarsest level: finer nodes use it.
        r.update(
            PageId::new(2, 0, 0),
            &lv.page(PageId::new(2, 0, 0)).expect("p"),
        );
        let coarse = r.range(0, 3, 3).expect("from level 2");
        assert!(coarse.0 >= 0.0 && coarse.1 <= 2046.0);
        r.update(
            PageId::new(0, 1, 1),
            &lv.page(PageId::new(0, 1, 1)).expect("p"),
        );
        let (a, b) = r.range(0, 1, 1).expect("level 0");
        assert_eq!(a, 124.0); // pixel (62, 62) from the gutter
        assert_eq!(b, 258.0); // pixel (129, 129) from the gutter
        // Above the last level: union of children.
        let root = r.range(5, 0, 0).expect("root");
        assert!(root.0 <= 4.0 && root.1 >= 250.0);
        assert!(r.total().is_some());
        // Software mode: a level below min_level reads the min level.
        let ls = TerrainLayout::new(Region::on_grid(2.0, 0, 0, 512, 512), 64, 256).expect("l");
        assert_eq!(ls.min_level, 1);
        let fs = Field::from_fn(FieldKind::Height, ls.region(), |_, _, _| 7.0);
        let lvs = TerrainLevels::build(&ls, &fs).expect("levels");
        let mut rs = NodeRanges::new(&ls);
        for id in ls.page_ids() {
            rs.update(id, &lvs.page(id).expect("p"));
        }
        assert_eq!(rs.range(0, 5, 5), Some((7.0, 7.0)));
    }

    /// A coarser block averages a one-pixel pit away; its subtree range keeps it, whatever
    /// the order of the uploads.
    #[test]
    fn subtree_ranges_hold_every_finer_block() {
        let l = layout(1024, 1024, 64, 4096);
        let f = Field::from_fn(FieldKind::Height, l.region(), |x, y, _| {
            if (x, y) == (300, 700) { -50.0 } else { 10.0 }
        });
        let lv = TerrainLevels::build(&l, &f).expect("levels");
        let mut ids = l.page_ids();
        ids.sort_by_key(|id| std::cmp::Reverse(id.level));
        let mut r = NodeRanges::new(&l);
        for id in ids {
            r.update(id, &lv.page(id).expect("p"));
        }
        // Pixel (300, 700) is in level-0 block (4, 10), level-2 block (1, 2).
        assert_eq!(r.range(0, 4, 10), Some((-50.0, 10.0)));
        let (coarse_lo, _) = r.range(2, 1, 2).expect("level 2");
        assert!(coarse_lo > -50.0, "the mean hides the pit");
        assert_eq!(
            r.span_range(RangeSpan::Subtree, 2, 1, 2),
            Some((-50.0, 10.0))
        );
        assert_eq!(
            r.span_range(RangeSpan::Subtree, 2, 0, 0),
            Some((10.0, 10.0))
        );
        // Above the last level and at the root.
        assert_eq!(
            r.span_range(RangeSpan::Subtree, 5, 0, 0),
            Some((-50.0, 10.0))
        );
        assert_eq!(r.total(), Some((-50.0, 10.0)));
    }
}
