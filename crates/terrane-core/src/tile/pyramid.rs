//! Tile pyramid builder (plan 2.5 "Write, pyramid, export"). Owner: B1.
//!
//! Level `l + 1` of a layer is the 2 x 2 box average of level `l`, tile by tile: a tile of level
//! `l + 1` reads the (up to) 2 x 2 tiles of level `l` under it, stitched, and downsamples them with
//! [`crate::ops::pyramid::downsample`]. Because the store's origin and size are multiples of
//! `2^(lods-1)` (checked by the manifest), every coarse pixel has exactly four fine pixels, so the
//! tiled pyramid is bit-equal to [`crate::ops::pyramid::Pyramid::build`] of the whole level-0 field
//! (lossless codecs; lossy codecs downsample the decoded values).
//!
//! Tiles of one row are computed in parallel through `ops::par` in the caller's pool (compression
//! included). With IO threads, files are written there and the builder waits after each row until
//! at most one row of writes is pending; without, writes are synchronous.

use crate::eval::threads::IoThreads;
use crate::field::Field;
use crate::ops::par;
use crate::ops::pyramid::downsample;
use crate::region::Region;
use crate::tile::store::{StoreManifest, TileError, TileKey, TileStore};

/// What a pyramid build did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PyramidReport {
    /// Levels written, in order.
    pub levels: Vec<u8>,
    /// Tiles written over all levels.
    pub tiles_written: u64,
}

/// The tiles `[tx, ty]` of level `lod - 1` that tile `(tx, ty)` of level `lod` is built from
/// (1 to 4 tiles; fewer at the store edge). Empty for `lod == 0` or a tile outside the grid.
pub fn source_tiles(m: &StoreManifest, lod: u8, tx: u32, ty: u32) -> Vec<[u32; 2]> {
    match source_region(m, lod, tx, ty) {
        Some(r) => m.tiles_covering(lod - 1, &r),
        None => Vec::new(),
    }
}

/// The region of level `lod - 1` under tile `(tx, ty)` of level `lod`.
pub fn source_region(m: &StoreManifest, lod: u8, tx: u32, ty: u32) -> Option<Region> {
    if lod == 0 {
        return None;
    }
    Some(m.tile_region(lod, tx, ty)?.refine(2))
}

/// Computes tile `(tx, ty)` of level `lod >= 1` of `layer` from level `lod - 1` (not written).
pub fn downsample_tile(
    store: &TileStore,
    layer: &str,
    lod: u8,
    tx: u32,
    ty: u32,
) -> Result<Field, TileError> {
    let key = store.key(layer, lod, tx, ty)?;
    let src_r = source_region(store.manifest(), lod, tx, ty)
        .ok_or_else(|| TileError::BadKey(format!("level 0 has no source: {key:?}")))?;
    let src = store.read_region(layer, src_r, crate::ops::resample::Filter::Nearest)?;
    let mut out = downsample(&src, 2).map_err(|e| TileError::Shape(e.to_string()))?;
    // The coarse region of an aligned source is exactly the tile region; keep the canonical value.
    out.region = store.tile_region(key)?;
    Ok(out)
}

/// Builds level `lod >= 1` of `layer` from level `lod - 1`, which must be complete. Returns the
/// number of tiles written.
pub fn build_level(
    store: &TileStore,
    layer: &str,
    lod: u8,
    io: Option<&IoThreads>,
) -> Result<u64, TileError> {
    let m = store.manifest();
    if lod == 0 || lod >= m.lods {
        return Err(TileError::BadKey(format!(
            "pyramid level {lod} outside 1..{}",
            m.lods
        )));
    }
    let li = store.layer_id(layer)?;
    let (nx, ny) = (m.tiles_x(lod), m.tiles_y(lod));
    let mut written = 0u64;
    for ty in 0..ny {
        let results = par::map_chunks(nx as usize, 1, |r| {
            r.map(|tx| {
                let tx = tx as u32;
                let f = downsample_tile(store, layer, lod, tx, ty)?;
                let k = TileKey::new(li, lod, tx, ty);
                match io {
                    Some(io) => store.write_tile_async(io, k, f, ()).map(|_| ()),
                    None => store.write_tile(k, f),
                }
            })
            .collect::<Vec<_>>()
        });
        for r in results.into_iter().flatten() {
            r?;
            written += 1;
        }
        if io.is_some() {
            store.wait_pending_at_most(nx as usize);
        }
    }
    if io.is_some() {
        store.wait_writes();
    }
    Ok(written)
}

/// Builds levels `1..=top` of `layer` (all levels of the store when `top` is `None`) from a
/// complete level 0. Writes that fail on an IO thread are not reported here: check the tiles with
/// [`TileStore::tiles_done`] or read them back.
pub fn build_pyramid(
    store: &TileStore,
    layer: &str,
    top: Option<u8>,
    io: Option<&IoThreads>,
) -> Result<PyramidReport, TileError> {
    let lods = store.manifest().lods;
    let top = top.unwrap_or(lods - 1);
    if top >= lods {
        return Err(TileError::BadKey(format!("top level {top} >= {lods}")));
    }
    let mut rep = PyramidReport::default();
    for lod in 1..=top {
        rep.tiles_written += build_level(store, layer, lod, io)?;
        rep.levels.push(lod);
    }
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::threads::EvalPool;
    use crate::field::FieldKind;
    use crate::ops::pyramid::{Pyramid, downsample};
    use crate::ops::resample::Filter;
    use crate::tile::codec::Codec;
    use crate::tile::store::{LayerSpec, StoreOptions};

    fn whole(g: Region) -> Field {
        let [gx, gy] = g.world_px();
        Field::from_fn(FieldKind::Height, g, |x, y, _| {
            let (x, y) = ((gx + x as i64) as f32, (gy + y as i64) as f32);
            // Non-linear and with fine detail, so box averages are not trivially exact.
            (x * 0.37).floor() * 1.25 + y * y * 0.003 + ((x as i64 * 7 + y as i64 * 13) % 11) as f32
        })
    }

    fn store_with_level0(
        dir: &std::path::Path,
        w: u32,
        h: u32,
        tile: u32,
        lods: u8,
        codec: Codec,
    ) -> (TileStore, Field) {
        let m = StoreManifest::new(
            Region::on_grid(1.5, -64, 32, w, h),
            tile,
            vec![LayerSpec::new("h", FieldKind::Height, codec)],
        )
        .with_lods(lods);
        let s = TileStore::create(dir, m.clone(), StoreOptions::default()).unwrap();
        let w0 = whole(m.region(0));
        for ty in 0..m.tiles_y(0) {
            for tx in 0..m.tiles_x(0) {
                let r = m.tile_region(0, tx, ty).unwrap();
                s.write_tile(TileKey::new(0, 0, tx, ty), w0.crop(&r).unwrap())
                    .unwrap();
            }
        }
        (s, w0)
    }

    #[test]
    fn source_tiles_and_regions() {
        let m = StoreManifest::new(
            Region::on_grid(1.0, 0, 0, 96, 64),
            16,
            vec![LayerSpec::new("h", FieldKind::Height, Codec::F32Lz4)],
        )
        .with_lods(3);
        // Level 1 is 48 x 32 (3 x 2 tiles); its tile (2, 1) covers level-0 pixels 64..96 x 32..64.
        assert_eq!(
            source_tiles(&m, 1, 2, 1),
            vec![[4, 2], [5, 2], [4, 3], [5, 3]]
        );
        let r = source_region(&m, 1, 2, 1).unwrap();
        assert_eq!((r.world_px(), r.w, r.h), ([64, 32], 32, 32));
        // Level 2 is 24 x 16: one tile of 16 x 16 and an edge tile of 8 x 16.
        assert_eq!(source_tiles(&m, 2, 1, 0), vec![[2, 0], [2, 1]]);
        assert!(source_tiles(&m, 0, 0, 0).is_empty());
        assert!(source_region(&m, 2, 5, 0).is_none());
    }

    /// Plan B1 definition of done: the pyramid equals a box downsample.
    #[test]
    fn pyramid_equals_box_downsample() {
        let d = tempfile::tempdir().unwrap();
        // 112 x 80 in tiles of 16, 4 levels: edge tiles at every level.
        let (s, w0) = store_with_level0(d.path(), 112, 80, 16, 4, Codec::F32Lz4);
        let pool = EvalPool::new("terrane-eval", 3, 0).unwrap();
        let rep = pool.install(|| build_pyramid(&s, "h", None, None)).unwrap();
        assert_eq!(rep.levels, vec![1, 2, 3]);
        let m = s.manifest();
        let expect_tiles: u64 = (1..4).map(|l| (m.tiles_x(l) * m.tiles_y(l)) as u64).sum();
        assert_eq!(rep.tiles_written, expect_tiles);
        let reference = Pyramid::build(&w0, 3).unwrap();
        s.clear_ram();
        for lod in 1..4u8 {
            let got = s.read_region("h", m.region(lod), Filter::Nearest).unwrap();
            let want = reference.level(lod as usize).unwrap();
            assert!(got.bits_eq(want), "level {lod}");
            // And against one direct box filter of factor 2^lod (rounding of the chained f32
            // levels differs only in the last bits).
            let direct = downsample(&w0, 1 << lod).unwrap();
            for (a, b) in got.data().iter().zip(direct.data()) {
                assert!(
                    (a - b).abs() <= 1e-5 * b.abs().max(1.0),
                    "level {lod}: {a} vs {b}"
                );
            }
        }
    }

    #[test]
    fn pyramid_with_io_threads_equals_synchronous_build() {
        let d1 = tempfile::tempdir().unwrap();
        let d2 = tempfile::tempdir().unwrap();
        let (a, _) = store_with_level0(d1.path(), 64, 64, 16, 3, Codec::F32Zstd);
        let (b, _) = store_with_level0(d2.path(), 64, 64, 16, 3, Codec::F32Zstd);
        let io = IoThreads::start().unwrap();
        build_pyramid(&a, "h", None, None).unwrap();
        let rep = build_pyramid(&b, "h", Some(2), Some(&io)).unwrap();
        assert_eq!(b.pending_writes(), 0);
        assert_eq!(rep.tiles_written, 4 + 1);
        for lod in 1..3 {
            assert_eq!(
                b.tiles_done("h", lod).unwrap(),
                a.tiles_done("h", lod).unwrap()
            );
            let ra = a
                .read_region("h", a.manifest().region(lod), Filter::Nearest)
                .unwrap();
            let rb = b
                .read_region("h", b.manifest().region(lod), Filter::Nearest)
                .unwrap();
            assert!(ra.bits_eq(&rb));
        }
    }

    #[test]
    fn lossy_pyramid_downsamples_decoded_values() {
        let d = tempfile::tempdir().unwrap();
        let (s, _) = store_with_level0(d.path(), 32, 32, 16, 2, Codec::F16Lz4);
        let lvl0 = s
            .read_region("h", s.manifest().region(0), Filter::Nearest)
            .unwrap();
        build_level(&s, "h", 1, None).unwrap();
        let got = s
            .read_region("h", s.manifest().region(1), Filter::Nearest)
            .unwrap();
        let mut want = downsample(&lvl0, 2).unwrap();
        crate::tile::codec::lossy_roundtrip(Codec::F16Lz4, want.data_mut(), [0.0, 0.0]);
        assert!(
            got.data()
                .iter()
                .zip(want.data())
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn errors() {
        let d = tempfile::tempdir().unwrap();
        let m = StoreManifest::new(
            Region::on_grid(1.0, 0, 0, 32, 32),
            16,
            vec![LayerSpec::new("h", FieldKind::Height, Codec::F32Lz4)],
        )
        .with_lods(2);
        let s = TileStore::create(d.path(), m, StoreOptions::default()).unwrap();
        // Level 0 is empty: the build reports the missing tiles.
        assert!(matches!(
            build_level(&s, "h", 1, None),
            Err(TileError::Missing(_))
        ));
        assert!(build_level(&s, "h", 0, None).is_err());
        assert!(build_level(&s, "h", 2, None).is_err());
        assert!(build_level(&s, "x", 1, None).is_err());
        assert!(build_pyramid(&s, "h", Some(5), None).is_err());
        assert!(downsample_tile(&s, "h", 0, 0, 0).is_err());
        assert_eq!(
            build_pyramid(&s, "h", Some(0), None).unwrap(),
            PyramidReport::default()
        );
    }
}
