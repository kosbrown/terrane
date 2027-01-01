//! Refine levels of Global nodes (plan 2.5 point 5) and grid cover helpers.
//!
//! Owner: E1.
//!
//! For a request finer than the simulation resolution S the evaluator builds levels
//! S x 4, S x 16 ... below the request resolution R, then the final level at R. Each level's
//! tile phase reads `ctx.parent(output)`: the level below, upsampled at most 4x. For a node
//! without `NodeSpec::reads_parent` only the last level is planned. Regions are
//! computed from the request backwards: every level covers the next one plus a margin of
//! [`PARENT_MARGIN_PX`] pixels for the Catmull-Rom taps.

use crate::region::Region;

/// Pixel size ratio between two refine levels.
pub const REFINE_RATIO: u32 = 4;
/// Extra pixels around a parent level (Catmull-Rom needs 2 taps on each side).
pub const PARENT_MARGIN_PX: u32 = 2;

/// Float noise ignored when a rectangle is snapped to a pixel grid.
const EPS: f64 = crate::region::PX_RATIO_EPS;

/// The smallest region on the world grid of pixel size `px` that covers `r`'s rectangle.
pub fn cover(r: &Region, px: f64) -> Region {
    let rect = r.rect();
    let x0 = (rect.min.x / px + EPS).floor() as i64;
    let y0 = (rect.min.y / px + EPS).floor() as i64;
    let x1 = (rect.max.x / px - EPS).ceil() as i64;
    let y1 = (rect.max.y / px - EPS).ceil() as i64;
    Region::on_grid(px, x0, y0, (x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32)
}

/// One level of a refine chain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelSpec {
    /// Pixel size of the level.
    pub px: f64,
    /// Pixel size ratio to the level below (1 at the base level).
    pub ratio_to_parent: u32,
    /// The level of the request itself (or the shared result at S for coarser requests).
    pub is_final: bool,
}

/// The chain from the base level at `px_s` (pixel size of S) to the request pixel size
/// `px_req`. A request at or coarser than S gives the single base level (stable layout: a
/// Global node never runs below S).
pub fn level_chain(px_s: f64, px_req: f64) -> Vec<LevelSpec> {
    if px_req >= px_s * (1.0 - EPS) {
        return vec![LevelSpec {
            px: px_s,
            ratio_to_parent: 1,
            is_final: true,
        }];
    }
    let mut v = vec![LevelSpec {
        px: px_s,
        ratio_to_parent: 1,
        is_final: false,
    }];
    let mut px = px_s / REFINE_RATIO as f64;
    while px > px_req * (1.0 + EPS) {
        v.push(LevelSpec {
            px,
            ratio_to_parent: REFINE_RATIO,
            is_final: false,
        });
        px /= REFINE_RATIO as f64;
    }
    let prev = v.last().map_or(px_s, |l| l.px);
    v.push(LevelSpec {
        px: px_req,
        ratio_to_parent: (prev / px_req).round().max(1.0) as u32,
        is_final: true,
    });
    v
}

/// The region of every level of `chain` for a request on `req` (same order as the chain). The
/// last level is `req` when its pixel size is the request's, else the cover of `req`.
pub fn level_regions(chain: &[LevelSpec], req: Region) -> Vec<Region> {
    let mut out = vec![req; chain.len()];
    let Some(last) = chain.last() else {
        return Vec::new();
    };
    let mut next = if last.px == req.px {
        req
    } else {
        cover(&req, last.px)
    };
    out[chain.len() - 1] = next;
    for i in (0..chain.len() - 1).rev() {
        next = cover(&next, chain[i].px).expand_px(PARENT_MARGIN_PX);
        out[i] = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_is_minimal() {
        let r = Region::on_grid(1.0, 3, 5, 10, 6);
        let c = cover(&r, 4.0);
        assert_eq!(c.world_px(), [0, 1]);
        assert_eq!((c.w, c.h), (4, 2));
        assert!(c.rect().min.x <= 3.0 && c.rect().max.x >= 13.0);
        let same = cover(&r, 1.0);
        assert_eq!(same, r);
        let fine = cover(&Region::on_grid(4.0, 1, 1, 2, 2), 1.0);
        assert_eq!(fine, Region::on_grid(1.0, 4, 4, 8, 8));
        let neg = cover(&Region::on_grid(1.0, -3, -1, 2, 1), 2.0);
        assert_eq!(neg.world_px(), [-2, -1]);
        assert_eq!((neg.w, neg.h), (2, 1));
    }

    #[test]
    fn chain_ratio_four() {
        // S = 64 px across 1024 m (px 16), request 1024 px (px 1)
        let c = level_chain(16.0, 1.0);
        let px: Vec<f64> = c.iter().map(|l| l.px).collect();
        assert_eq!(px, vec![16.0, 4.0, 1.0]);
        assert_eq!(
            c.iter().map(|l| l.ratio_to_parent).collect::<Vec<_>>(),
            vec![1, 4, 4]
        );
        assert_eq!(
            c.iter().map(|l| l.is_final).collect::<Vec<_>>(),
            vec![false, false, true]
        );
        // ratio 2 at the end when R/S is not a power of 4
        let c = level_chain(16.0, 2.0);
        assert_eq!(
            c.iter().map(|l| l.px).collect::<Vec<_>>(),
            vec![16.0, 4.0, 2.0]
        );
        assert_eq!(c[2].ratio_to_parent, 2);
        // at or below S: one level
        assert_eq!(level_chain(16.0, 16.0).len(), 1);
        assert_eq!(level_chain(16.0, 64.0).len(), 1);
        assert!(level_chain(16.0, 64.0)[0].is_final);
        assert!(c.iter().all(|l| l.ratio_to_parent <= REFINE_RATIO));
    }

    #[test]
    fn regions_cover_the_next_level() {
        let chain = level_chain(16.0, 1.0);
        let req = Region::on_grid(1.0, 37, 11, 100, 50);
        let rs = level_regions(&chain, req);
        assert_eq!(rs[2], req);
        for i in 0..2 {
            let a = rs[i].rect();
            let b = rs[i + 1].rect();
            assert!(a.min.x < b.min.x && a.min.y < b.min.y);
            assert!(a.max.x > b.max.x && a.max.y > b.max.y);
            assert_eq!(rs[i].px, chain[i].px);
        }
        let one = level_regions(&level_chain(16.0, 32.0), Region::on_grid(32.0, 1, 1, 4, 4));
        assert_eq!(one, vec![Region::on_grid(16.0, 2, 2, 8, 8)]);
        assert!(level_regions(&[], req).is_empty());
    }
}
