//! Lava in Water Bodies: which hollows stay dry, and where the water that runs to lava ends.
//!
//! The `lava` mask says where lava lies on the ground (the height already holds its thickness).
//! A cell or pixel is lava at [`LAVA_INSIDE`] and more. Three rules follow:
//!
//! - **Lava is dry.** No lake and no stream lies on a lava pixel. The sea does: lava that stays
//!   below the sea level is sea bed, and lava that rises above it is land, by its height alone.
//! - **A lava hollow is dry** ([`terrane_core::ops::flow::lava_pools`], shared with Lava Flow).
//! - **Lava ends a stream.** [`sinks`] gives the cells where running water ends: all lava outside
//!   the lakes, and in a dry hollow also the ground below the lava surface. The water behind
//!   them does not come out on the other side.

pub use terrane_core::ops::flow::lava_pools::{LAVA_INSIDE, dry_pools, pools};

/// The cells where running water ends: lava that is not in a lake that stays (`keep`), and in
/// each dry hollow the cells up to the middle height of its lava (all of its cells when its
/// lava stands above it), so that no water runs along the shore of the lava. `lake` is the lake
/// id per cell, `keep` and `dry` are indexed by lake id - 1.
pub fn sinks(h: &[f32], lava: &[bool], lake: &[u32], keep: &[bool], dry: &[bool]) -> Vec<bool> {
    let mut heights: Vec<Vec<f32>> = vec![Vec::new(); dry.len()];
    for (i, &l) in lake.iter().enumerate() {
        if l != 0 && lava[i] && dry[(l - 1) as usize] {
            heights[(l - 1) as usize].push(h[i]);
        }
    }
    let shore: Vec<f32> = heights
        .into_iter()
        .map(|mut v| {
            if v.is_empty() {
                return f32::INFINITY;
            }
            let mid = v.len() / 2;
            *v.select_nth_unstable_by(mid, f32::total_cmp).1
        })
        .collect();
    lake.iter()
        .enumerate()
        .map(|(i, &l)| {
            if l == 0 {
                return lava[i];
            }
            let id = (l - 1) as usize;
            (lava[i] && !keep[id]) || (dry[id] && h[i] <= shore[id])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sinks_are_the_lava_and_the_low_ground_of_a_dry_hollow() {
        let h = [9.0, 3.0, 2.0, 2.0, 1.0, 9.0, 4.0, 4.0];
        let lava = [false, false, true, true, false, true, true, false];
        let lake = [0, 1, 1, 1, 1, 0, 2, 2];
        let s = sinks(&h, &lava, &lake, &[false, true], &[true, false]);
        assert_eq!(s, [false, false, true, true, true, true, false, false]);
    }
}
