//! Seam metrics for tiled results (plan 2.3 rule 3, 2.5, 9).
//!
//! Owner: E7.
//!
//! - [`seam_stats`]: the jumps between neighbouring pixels across tile borders against the jumps
//!   inside tiles. A seam shows as a `ratio` well above 1.
//! - [`seam_diff`]: a tiled result against the whole result, split into pixels next to a tile
//!   border and the rest, so a failure says whether the error sits on the seams.
//! - [`world_tiles`]: world-aligned square tiles cut to a region (the layout of tiled builds).

use terrane_core::field::Field;
use terrane_core::region::Region;

/// Jumps between 4-neighbours across tile borders and inside tiles (largest channel jump of a
/// pair).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeamStats {
    /// Neighbour pairs that cross a tile border.
    pub seam_pairs: u64,
    /// Neighbour pairs inside one tile.
    pub interior_pairs: u64,
    pub max_seam_jump: f64,
    pub mean_seam_jump: f64,
    pub max_interior_jump: f64,
    pub mean_interior_jump: f64,
}

impl SeamStats {
    /// `mean_seam_jump / mean_interior_jump` (1 for a seamless smooth field; 0 when there are no
    /// seam pairs; infinite when the interior is flat and the seams are not).
    pub fn ratio(&self) -> f64 {
        if self.seam_pairs == 0 {
            0.0
        } else if self.mean_interior_jump > 0.0 {
            self.mean_seam_jump / self.mean_interior_jump
        } else if self.mean_seam_jump > 0.0 {
            f64::INFINITY
        } else {
            1.0
        }
    }
}

/// Tile index of every pixel of `r` (`usize::MAX` for pixels in no tile).
fn tile_map(r: &Region, tiles: &[Region]) -> Result<Vec<usize>, String> {
    let mut m = vec![usize::MAX; r.pixel_count() as usize];
    for (i, t) in tiles.iter().enumerate() {
        if !t.same_grid(r) {
            return Err(format!("tile {i} is on another grid"));
        }
        let Some(ov) = r.intersect(t) else { continue };
        let [ox, oy] = r
            .offset_of(&ov)
            .ok_or_else(|| format!("tile {i} is not on the field's grid"))?;
        for y in 0..ov.h {
            let row = (oy + y) as usize * r.w as usize;
            for x in 0..ov.w {
                m[row + (ox + x) as usize] = i;
            }
        }
    }
    Ok(m)
}

fn jump(f: &Field, a: usize, b: usize) -> f64 {
    let ch = f.channels as usize;
    let d = f.data();
    (0..ch)
        .map(|c| (d[a * ch + c] as f64 - d[b * ch + c] as f64).abs())
        .fold(0.0, f64::max)
}

/// Seam statistics of `f` for a tile layout (tiles on `f`'s grid; usually the layout that
/// produced `f`). Non-finite jumps count as infinite.
pub fn seam_stats(f: &Field, tiles: &[Region]) -> Result<SeamStats, String> {
    let r = f.region;
    let m = tile_map(&r, tiles)?;
    let (w, h) = (r.w as usize, r.h as usize);
    let mut s = SeamStats {
        seam_pairs: 0,
        interior_pairs: 0,
        max_seam_jump: 0.0,
        mean_seam_jump: 0.0,
        max_interior_jump: 0.0,
        mean_interior_jump: 0.0,
    };
    let (mut ss, mut si) = (0.0f64, 0.0f64);
    let mut add = |a: usize, b: usize| {
        let j = jump(f, a, b);
        let j = if j.is_finite() { j } else { f64::INFINITY };
        if m[a] != m[b] {
            s.seam_pairs += 1;
            ss += j;
            s.max_seam_jump = s.max_seam_jump.max(j);
        } else {
            s.interior_pairs += 1;
            si += j;
            s.max_interior_jump = s.max_interior_jump.max(j);
        }
    };
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if x + 1 < w {
                add(i, i + 1);
            }
            if y + 1 < h {
                add(i, i + w);
            }
        }
    }
    if s.seam_pairs > 0 {
        s.mean_seam_jump = ss / s.seam_pairs as f64;
    }
    if s.interior_pairs > 0 {
        s.mean_interior_jump = si / s.interior_pairs as f64;
    }
    Ok(s)
}

/// A tiled result against the whole result, split by distance to a tile border.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeamDiff {
    /// Largest difference on pixels within `band` pixels of a tile border.
    pub max_near_seams: f64,
    /// Largest difference on all other pixels.
    pub max_elsewhere: f64,
    /// Pixels (any channel) that differ at all.
    pub differing_pixels: u64,
}

/// Compare `tiled` with `whole` (same region and channels). A pixel is "near a seam" when a pixel
/// of another tile lies within `band` pixels (Chebyshev distance) of it.
pub fn seam_diff(
    whole: &Field,
    tiled: &Field,
    tiles: &[Region],
    band: u32,
) -> Result<SeamDiff, String> {
    if whole.region != tiled.region || whole.channels != tiled.channels {
        return Err("seam_diff: fields differ in region or channels".into());
    }
    let r = whole.region;
    let m = tile_map(&r, tiles)?;
    let (w, h) = (r.w as i64, r.h as i64);
    let b = band as i64;
    let ch = whole.channels as usize;
    let mut out = SeamDiff {
        max_near_seams: 0.0,
        max_elsewhere: 0.0,
        differing_pixels: 0,
    };
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let mut d = 0.0f64;
            let mut differs = false;
            for c in 0..ch {
                let (p, q) = (whole.data()[i * ch + c], tiled.data()[i * ch + c]);
                if p.to_bits() != q.to_bits() {
                    differs = true;
                    let e = (p as f64 - q as f64).abs();
                    d = d.max(if e.is_finite() { e } else { f64::INFINITY });
                }
            }
            if !differs {
                continue;
            }
            out.differing_pixels += 1;
            let near = (-b..=b).any(|dy| {
                (-b..=b).any(|dx| {
                    let (nx, ny) = (x + dx, y + dy);
                    nx >= 0 && ny >= 0 && nx < w && ny < h && m[(ny * w + nx) as usize] != m[i]
                })
            });
            if near {
                out.max_near_seams = out.max_near_seams.max(d);
            } else {
                out.max_elsewhere = out.max_elsewhere.max(d);
            }
        }
    }
    Ok(out)
}

/// World-aligned square tiles of `tile_px` (tile `(i, j)` covers world pixels
/// `i * tile_px .. (i + 1) * tile_px`) cut to `r`, row-major from the south.
pub fn world_tiles(r: &Region, tile_px: u32) -> Vec<Region> {
    let t = tile_px.max(1) as i64;
    let [x0, y0] = r.world_px();
    let (x1, y1) = (x0 + r.w as i64, y0 + r.h as i64);
    let mut out = Vec::new();
    let mut ty = y0.div_euclid(t);
    while ty * t < y1 {
        let mut tx = x0.div_euclid(t);
        while tx * t < x1 {
            let ax = (tx * t).max(x0);
            let ay = (ty * t).max(y0);
            let bx = ((tx + 1) * t).min(x1);
            let by = ((ty + 1) * t).min(y1);
            out.push(Region::on_grid(
                r.px,
                ax,
                ay,
                (bx - ax) as u32,
                (by - ay) as u32,
            ));
            tx += 1;
        }
        ty += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::field::FieldKind;

    #[test]
    fn smooth_field_has_ratio_one_and_a_step_shows() {
        let r = Region::on_grid(1.0, 0, 0, 8, 8);
        let tiles = world_tiles(&r, 4);
        assert_eq!(tiles.len(), 4);
        let ramp = Field::from_fn(FieldKind::Height, r, |x, _, _| x as f32);
        let s = seam_stats(&ramp, &tiles).unwrap();
        // horizontal pairs jump 1, vertical 0, both across and inside tiles
        assert_eq!(s.seam_pairs, 2 * 8);
        assert_eq!(s.interior_pairs, 2 * 8 * 7 - 16);
        assert!((s.ratio() - 1.0).abs() < 1e-12);
        assert_eq!(s.max_seam_jump, 1.0);
        // a step of 10 at the tile border x = 4
        let step = Field::from_fn(
            FieldKind::Height,
            r,
            |x, _, _| if x < 4 { 0.0 } else { 10.0 },
        );
        let s = seam_stats(&step, &tiles).unwrap();
        assert_eq!(s.max_seam_jump, 10.0);
        assert_eq!(s.max_interior_jump, 0.0);
        assert_eq!(s.ratio(), f64::INFINITY);
        let flat = Field::new(FieldKind::Height, r);
        assert_eq!(seam_stats(&flat, &tiles).unwrap().ratio(), 1.0);
        assert_eq!(seam_stats(&flat, &[r]).unwrap().ratio(), 0.0);
    }

    #[test]
    fn seam_diff_separates_border_errors() {
        let r = Region::on_grid(1.0, 0, 0, 8, 8);
        let tiles = world_tiles(&r, 4);
        let whole = Field::from_fn(FieldKind::Height, r, |x, y, _| (x * y) as f32);
        let mut tiled = whole.clone();
        tiled.set(3, 1, 0, 100.0); // next to the border x = 3|4
        tiled.set(0, 0, 0, -2.0); // a corner, 3 px from any border
        let d = seam_diff(&whole, &tiled, &tiles, 1).unwrap();
        assert_eq!(d.differing_pixels, 2);
        assert_eq!(d.max_near_seams, 97.0);
        assert_eq!(d.max_elsewhere, 2.0);
        let same = seam_diff(&whole, &whole, &tiles, 2).unwrap();
        assert_eq!(same.differing_pixels, 0);
        let other = Field::new(FieldKind::Height, Region::on_grid(1.0, 1, 0, 8, 8));
        assert!(seam_diff(&whole, &other, &tiles, 1).is_err());
    }

    #[test]
    fn world_tiles_are_aligned_and_cover() {
        let r = Region::on_grid(2.0, -3, 5, 10, 7);
        let t = world_tiles(&r, 4);
        let n: u64 = t.iter().map(|q| q.pixel_count()).sum();
        assert_eq!(n, r.pixel_count());
        for q in &t {
            assert!(r.contains_region(q));
            let [x, y] = q.world_px();
            let (x1, y1) = (x + q.w as i64, y + q.h as i64);
            // every inner edge is on the world lattice of 4
            assert!(x == -3 || x.rem_euclid(4) == 0);
            assert!(y == 5 || y.rem_euclid(4) == 0);
            assert!(x1 == 7 || x1.rem_euclid(4) == 0);
            assert!(y1 == 12 || y1.rem_euclid(4) == 0);
        }
        assert_eq!(t[0].world_px(), [-3, 5]);
        assert_eq!(world_tiles(&r, 0).len(), 70);
    }

    #[test]
    fn tiles_on_another_grid_are_refused() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let f = Field::new(FieldKind::Height, r);
        assert!(seam_stats(&f, &[Region::on_grid(2.0, 0, 0, 2, 2)]).is_err());
    }
}
