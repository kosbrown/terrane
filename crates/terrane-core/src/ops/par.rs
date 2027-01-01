//! Parallel helpers: the only place kernels reach rayon (plan 2.9).
//!
//! Owner: MT1a. Kernels and nodes use these helpers; they never call rayon, spawn threads or
//! read the thread count themselves (a clippy rule checks this outside `ops/par.rs` and `eval/`).
//!
//! # Determinism
//!
//! Work is cut into pieces whose size does not depend on the thread count: bands of
//! [`BAND_ROWS`] rows, chunks of a size the caller fixes, or world-aligned blocks. Every helper
//! that returns values ([`map_reduce`], [`map_chunks`], [`for_blocks_collect`]) gives one value
//! per piece and combines or returns them in index order on the calling thread. So a float sum
//! gives the same bits for 1, 2, 4 or 7 threads.
//!
//! # Which pool runs the work
//!
//! The helpers run in the rayon pool of the calling thread: inside
//! [`crate::eval::threads::EvalPool::install`] that is the evaluation pool. Outside any pool they
//! run in the rayon global pool, which [`crate::eval::threads::init_global_pool`] builds with one
//! thread, so a stray call cannot start a second set of threads.

use std::ops::Range;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::region::Region;

/// Rows per band. Fixed: it never depends on the thread count.
pub const BAND_ROWS: u32 = 32;

/// Number of bands of [`BAND_ROWS`] rows that cover `h` rows (the last band may be shorter).
pub fn band_count(h: u32) -> u32 {
    h.div_ceil(BAND_ROWS)
}

/// Row range of band `i` for a height of `h` rows (empty if `i` is past the last band).
pub fn band_rows(i: u32, h: u32) -> Range<u32> {
    let y0 = i.saturating_mul(BAND_ROWS).min(h);
    let y1 = y0.saturating_add(BAND_ROWS).min(h);
    y0..y1
}

/// Runs `f` once per band of rows of a height `h`; bands are disjoint and cover `0..h`.
pub fn for_rows(h: u32, f: impl Fn(Range<u32>) + Sync) {
    (0..band_count(h))
        .into_par_iter()
        .for_each(|i| f(band_rows(i, h)));
}

/// Runs `f` once per band of `out`, with the band's rows and the band's values (all channels,
/// interleaved, row-major: `rows.len() * w * channels` values).
pub fn for_rows_mut(out: &mut crate::field::Field, f: impl Fn(Range<u32>, &mut [f32]) + Sync) {
    let h = out.h();
    let band_len = band_values(out);
    if band_len == 0 {
        // No values: still call once per band so the caller sees every row range.
        for_rows(h, |rows| f(rows, &mut []));
        return;
    }
    out.data_mut()
        .par_chunks_mut(band_len)
        .enumerate()
        .for_each(|(i, chunk)| f(band_rows(i as u32, h), chunk));
}

/// Runs `f` once per band with the same band of every field in `outs` (in the order of `outs`).
/// Fields may differ in width and channel count but must have the same height.
///
/// # Panics
/// If the fields differ in height: that is a bug in the caller (a node turns a panic into
/// `NodeError::Panic`).
pub fn for_rows_mut_n(
    outs: &mut [&mut crate::field::Field],
    f: impl Fn(Range<u32>, &mut [&mut [f32]]) + Sync,
) {
    let Some(first) = outs.first() else {
        return;
    };
    let h = first.h();
    assert!(
        outs.iter().all(|o| o.h() == h),
        "ops::par::for_rows_mut_n: all fields must have the same height"
    );
    let nb = band_count(h) as usize;
    let n = outs.len();
    let mut bands: Vec<Vec<&mut [f32]>> = (0..nb).map(|_| Vec::with_capacity(n)).collect();
    for o in outs.iter_mut() {
        let len = band_values(o);
        if len == 0 {
            for b in bands.iter_mut() {
                b.push(Default::default());
            }
        } else {
            for (b, chunk) in bands.iter_mut().zip(o.data_mut().chunks_mut(len)) {
                b.push(chunk);
            }
        }
    }
    bands
        .into_par_iter()
        .enumerate()
        .for_each(|(i, mut slices)| f(band_rows(i as u32, h), &mut slices));
}

/// Maps every band of a height `h` to a value and folds the values in band order on the calling
/// thread: `fold(fold(fold(m0, m1), m2), m3) ...`. The result has the same bits for every thread
/// count. With `h = 0` the result is `map(0..0)`.
pub fn map_reduce<T: Send>(
    h: u32,
    map: impl Fn(Range<u32>) -> T + Sync,
    mut fold: impl FnMut(T, T) -> T,
) -> T {
    let parts: Vec<T> = (0..band_count(h))
        .into_par_iter()
        .map(|i| map(band_rows(i, h)))
        .collect();
    let mut it = parts.into_iter();
    match it.next() {
        Some(first) => it.fold(first, &mut fold),
        None => map(0..0),
    }
}

/// A block of the world pixel grid: block `(bx, by)` covers world pixels
/// `bx * block_px .. (bx + 1) * block_px` in x and the same in y. The id depends only on the
/// world position, never on the region or the thread count, so it is the key for per-block
/// random streams (`ops::hash::BlockRng::new(seed, salt, id.bx, id.by)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BlockId {
    pub bx: i64,
    pub by: i64,
}

/// The world-aligned blocks of `block_px` pixels that meet `r`, each with its part of `r`, in
/// block order: rows of blocks from south to north (increasing y), west to east inside a row.
/// `block_px = 0` counts as 1. An empty region has no blocks.
pub fn blocks(r: Region, block_px: u32) -> Vec<(BlockId, Region)> {
    if r.w == 0 || r.h == 0 {
        return Vec::new();
    }
    let b = block_px.max(1) as i64;
    let [ix, iy] = r.world_px();
    let bx0 = ix.div_euclid(b);
    let by0 = iy.div_euclid(b);
    let bx1 = (ix + r.w as i64 - 1).div_euclid(b);
    let by1 = (iy + r.h as i64 - 1).div_euclid(b);
    let mut out = Vec::with_capacity(((bx1 - bx0 + 1) * (by1 - by0 + 1)) as usize);
    for by in by0..=by1 {
        for bx in bx0..=bx1 {
            let x0 = (bx * b).max(ix);
            let y0 = (by * b).max(iy);
            let x1 = ((bx + 1) * b).min(ix + r.w as i64);
            let y1 = ((by + 1) * b).min(iy + r.h as i64);
            let part = Region::on_grid(r.px, x0, y0, (x1 - x0) as u32, (y1 - y0) as u32);
            out.push((BlockId { bx, by }, part));
        }
    }
    out
}

/// Runs `f` once per world-aligned block of `block_px` pixels that meets `r` (see [`blocks`]),
/// with the block's id and its part of `r`.
pub fn for_blocks(r: Region, block_px: u32, f: impl Fn(BlockId, Region) + Sync) {
    blocks(r, block_px)
        .into_par_iter()
        .for_each(|(id, part)| f(id, part));
}

/// Like [`for_blocks`], and returns the results in block order (see [`blocks`]). Merge them in
/// that order for results that do not depend on the thread count.
pub fn for_blocks_collect<T: Send>(
    r: Region,
    block_px: u32,
    f: impl Fn(BlockId, Region) -> T + Sync,
) -> Vec<T> {
    blocks(r, block_px)
        .into_par_iter()
        .map(|(id, part)| f(id, part))
        .collect()
}

/// Runs `f` once per chunk of `chunk` indices of `0..n` (the last chunk may be shorter).
/// `chunk = 0` counts as 1.
pub fn for_each_chunk(n: usize, chunk: usize, f: impl Fn(Range<usize>) + Sync) {
    let c = chunk.max(1);
    (0..n.div_ceil(c))
        .into_par_iter()
        .for_each(|i| f(chunk_range(i, c, n)));
}

/// Maps every chunk of `chunk` indices of `0..n` to a value; the values come back in index order.
/// `chunk = 0` counts as 1.
pub fn map_chunks<T: Send>(
    n: usize,
    chunk: usize,
    map: impl Fn(Range<usize>) -> T + Sync,
) -> Vec<T> {
    let c = chunk.max(1);
    (0..n.div_ceil(c))
        .into_par_iter()
        .map(|i| map(chunk_range(i, c, n)))
        .collect()
}

/// The values `f(0), f(1), .. f(n - 1)` in index order, written straight into one vector.
pub fn collect<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let f = &f;
    (0..n)
        .into_par_iter()
        .with_min_len(1 << 14)
        .map(f)
        .collect()
}

/// Runs `f(work, i, item)` once per item. An item usually holds the disjoint `&mut` slices of one
/// piece of a grid. `work` comes from `init` and is used again for several items, so `f` must
/// not read what an earlier item left in it. Item boundaries must not depend on the thread count.
pub fn for_each_mut<T: Send, W>(
    items: &mut [T],
    init: impl Fn() -> W + Sync + Send,
    f: impl Fn(&mut W, usize, &mut T) + Sync + Send,
) {
    items
        .par_iter_mut()
        .enumerate()
        .for_each_init(init, |w, (i, t)| f(w, i, t));
}

/// Runs `a` and `b`, possibly in parallel, and returns both results.
pub fn join<A: Send, B: Send>(
    a: impl FnOnce() -> A + Send,
    b: impl FnOnce() -> B + Send,
) -> (A, B) {
    rayon::join(a, b)
}

/// Stable sort by key, in parallel. Equal keys keep their order, so the result is the same for
/// every thread count (and equal to `slice::sort_by_key`).
pub fn sort_by_key<T: Send, K: Ord>(v: &mut [T], key: impl Fn(&T) -> K + Sync) {
    v.par_sort_by_key(key);
}

fn band_values(f: &crate::field::Field) -> usize {
    BAND_ROWS as usize * f.w() as usize * f.channels as usize
}

fn chunk_range(i: usize, c: usize, n: usize) -> Range<usize> {
    let a = i.saturating_mul(c).min(n);
    a..a.saturating_add(c).min(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::{Field, FieldKind};
    use std::sync::Mutex;

    fn reg(ix: i64, iy: i64, w: u32, h: u32) -> Region {
        Region::on_grid(1.0, ix, iy, w, h)
    }

    #[test]
    fn bands_cover_rows_once() {
        for h in [0u32, 1, 31, 32, 33, 64, 100, 1000] {
            assert_eq!(band_count(h), h.div_ceil(32));
            let mut seen = vec![0u8; h as usize];
            for i in 0..band_count(h) {
                let r = band_rows(i, h);
                assert!(r.len() as u32 <= BAND_ROWS && !r.is_empty());
                for y in r {
                    seen[y as usize] += 1;
                }
            }
            assert!(seen.iter().all(|&s| s == 1));
            assert!(band_rows(band_count(h), h).is_empty());
        }
    }

    #[test]
    fn for_rows_visits_every_row_once() {
        let seen = Mutex::new(vec![0u32; 70]);
        for_rows(70, |r| {
            let mut s = seen.lock().unwrap();
            for y in r {
                s[y as usize] += 1;
            }
        });
        assert!(seen.into_inner().unwrap().iter().all(|&c| c == 1));
    }

    #[test]
    fn for_rows_mut_writes_bands() {
        let mut f = Field::with_channels(FieldKind::Height, reg(0, 0, 5, 70), 2);
        for_rows_mut(&mut f, |rows, vals| {
            assert_eq!(vals.len(), rows.len() * 5 * 2);
            for (k, v) in vals.iter_mut().enumerate() {
                *v = (rows.start as usize * 10 + k) as f32;
            }
        });
        for y in 0..70 {
            for x in 0..5 {
                let band_start = (y / 32) * 32;
                let k = ((y - band_start) * 5 + x) * 2;
                assert_eq!(f.get(x, y, 0), Some((band_start * 10 + k) as f32));
            }
        }
    }

    #[test]
    fn for_rows_mut_empty_width() {
        let mut f = Field::new(FieldKind::Height, reg(0, 0, 0, 40));
        let calls = Mutex::new(0);
        for_rows_mut(&mut f, |_, vals| {
            assert!(vals.is_empty());
            *calls.lock().unwrap() += 1;
        });
        assert_eq!(calls.into_inner().unwrap(), 2);
    }

    #[test]
    fn for_rows_mut_n_gives_same_bands() {
        let mut a = Field::new(FieldKind::Height, reg(0, 0, 4, 50));
        let mut b = Field::with_channels(FieldKind::Height, reg(0, 0, 3, 50), 3);
        for_rows_mut_n(&mut [&mut a, &mut b], |rows, s| {
            assert_eq!(s.len(), 2);
            assert_eq!(s[0].len(), rows.len() * 4);
            assert_eq!(s[1].len(), rows.len() * 9);
            s[0].fill(rows.start as f32);
            s[1].fill(-(rows.start as f32));
        });
        assert_eq!(a.get(0, 40, 0), Some(32.0));
        assert_eq!(b.get(2, 10, 2), Some(-0.0));
        assert_eq!(b.get(2, 49, 1), Some(-32.0));
        // No fields: nothing happens.
        for_rows_mut_n(&mut [], |_, _| panic!("no call"));
    }

    #[test]
    #[should_panic(expected = "same height")]
    fn for_rows_mut_n_rejects_height_mismatch() {
        let mut a = Field::new(FieldKind::Height, reg(0, 0, 4, 50));
        let mut b = Field::new(FieldKind::Height, reg(0, 0, 4, 51));
        for_rows_mut_n(&mut [&mut a, &mut b], |_, _| {});
    }

    #[test]
    fn map_reduce_folds_in_band_order() {
        // Concatenation is not commutative: band order shows in the result.
        let v = map_reduce(
            100,
            |r| vec![r.start],
            |mut a, b| {
                a.extend(b);
                a
            },
        );
        assert_eq!(v, vec![0, 32, 64, 96]);
        assert_eq!(map_reduce(0, |r| r.len(), |a, b| a + b), 0);
        let n: usize = map_reduce(1000, |r| r.len(), |a, b| a + b);
        assert_eq!(n, 1000);
    }

    #[test]
    fn blocks_are_world_aligned() {
        let r = reg(-5, 3, 20, 10);
        let bl = blocks(r, 8);
        // x: -5..15 -> blocks -1, 0, 1; y: 3..13 -> blocks 0, 1
        let ids: Vec<_> = bl.iter().map(|(id, _)| (id.bx, id.by)).collect();
        assert_eq!(ids, vec![(-1, 0), (0, 0), (1, 0), (-1, 1), (0, 1), (1, 1)]);
        let area: u64 = bl.iter().map(|(_, p)| p.pixel_count()).sum();
        assert_eq!(area, r.pixel_count());
        assert_eq!(bl[0].1.world_px(), [-5, 3]);
        assert_eq!((bl[0].1.w, bl[0].1.h), (5, 5));
        for (id, p) in &bl {
            assert!(r.contains_region(p));
            let [x, y] = p.world_px();
            assert_eq!(x.div_euclid(8), id.bx);
            assert_eq!(y.div_euclid(8), id.by);
        }
        assert!(blocks(reg(0, 0, 0, 5), 8).is_empty());
        assert_eq!(blocks(reg(0, 0, 2, 2), 0).len(), 4);
    }

    #[test]
    fn block_ids_do_not_depend_on_region() {
        // The same world block has the same id from two overlapping regions.
        let a: Vec<_> = blocks(reg(0, 0, 64, 64), 16)
            .into_iter()
            .map(|b| b.0)
            .collect();
        let b: Vec<_> = blocks(reg(8, 8, 64, 64), 16)
            .into_iter()
            .map(|b| b.0)
            .collect();
        assert!(a.contains(&BlockId { bx: 2, by: 3 }) && b.contains(&BlockId { bx: 2, by: 3 }));
    }

    #[test]
    fn for_blocks_visits_all_and_collect_keeps_order() {
        let r = reg(3, -7, 50, 41);
        let n = Mutex::new(0u64);
        for_blocks(r, 16, |_, p| *n.lock().unwrap() += p.pixel_count());
        assert_eq!(n.into_inner().unwrap(), r.pixel_count());
        let got = for_blocks_collect(r, 16, |id, _| id);
        let want: Vec<_> = blocks(r, 16).into_iter().map(|b| b.0).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn chunks_cover_and_keep_order() {
        let seen = Mutex::new(vec![0u8; 103]);
        for_each_chunk(103, 10, |r| {
            assert!(r.len() <= 10);
            let mut s = seen.lock().unwrap();
            for i in r {
                s[i] += 1;
            }
        });
        assert!(seen.into_inner().unwrap().iter().all(|&c| c == 1));
        let starts = map_chunks(103, 10, |r| r.start);
        assert_eq!(starts, (0..11).map(|i| i * 10).collect::<Vec<_>>());
        assert!(map_chunks(0, 10, |r| r.len()).is_empty());
        assert_eq!(map_chunks(3, 0, |r| r.len()), vec![1, 1, 1]);
    }

    #[test]
    fn join_returns_both() {
        assert_eq!(join(|| 1 + 1, || "b"), (2, "b"));
    }

    #[test]
    fn sort_by_key_is_stable() {
        let mut v: Vec<(u32, usize)> = (0..5000).map(|i| ((i * 7919 % 13) as u32, i)).collect();
        let mut want = v.clone();
        want.sort_by_key(|p| p.0);
        sort_by_key(&mut v, |p| p.0);
        assert_eq!(v, want);
    }
}
