//! Which lakes are salt lakes: the yearly water balance of every lake of the prepare grid.
//!
//! The runoff of a cell is its rain and snow less the evaporation of the formula of Turc (1954):
//! `E = P / sqrt(0.9 + (P / L)^2)`, at most `P`, with `L = 300 + 25 T + 0.05 T^3` (mm in a year,
//! `T` the mean temperature in degrees C). `L` is also the evaporation of open water. The water
//! runs down the receivers. A lake gains `P - L` on its own cells. When it loses more than flows
//! into it, it has no outlet in reality: nothing carries its salt away, and nothing flows on to
//! the lakes below it.
//!
//! Reduced: the lake keeps the size of the static fill (up to its lowest pass).

use terrane_core::ops::flow::priority_flood::NONE;

/// The most evaporation in a year (mm) at mean temperature `t` (degrees C); 0 on frozen ground.
pub fn evaporation_limit(t: f64) -> f64 {
    let t = t.clamp(-60.0, 60.0);
    (300.0 + 25.0 * t + 0.05 * t * t * t).max(0.0)
}

/// The part of the yearly precipitation `p` (mm) that runs off at mean temperature `t`.
pub fn runoff(p: f64, t: f64) -> f64 {
    let p = p.max(0.0);
    let l = evaporation_limit(t);
    if l <= 0.0 {
        return p;
    }
    let r = p / l;
    p - (p / (0.9 + r * r).sqrt()).min(p)
}

/// For every body whether it is a salt lake. `label` holds the body id + 1 of each cell (0 dry),
/// `is_lake` which bodies can be one, `stack` every cell after its receiver `recv`.
pub fn salt_lakes(
    label: &[u32],
    is_lake: &[bool],
    recv: &[u32],
    stack: &[u32],
    climate: impl Fn(usize) -> (f64, f64),
) -> Vec<bool> {
    let body = |i: usize| (label[i] as usize).checked_sub(1).filter(|b| is_lake[*b]);
    let mut water = vec![0.0f64; label.len()];
    let mut balance = vec![0.0f64; is_lake.len()];
    for &c in stack.iter().rev() {
        let c = c as usize;
        let (p, t) = climate(c);
        let lake = body(c);
        let own = match lake {
            Some(_) => p - evaporation_limit(t),
            None => runoff(p, t),
        };
        let mut q = water[c] + own;
        let r = recv[c];
        // the lake ends where its water goes to other ground
        if let Some(b) = lake
            && (r == NONE || body(r as usize) != Some(b))
        {
            balance[b] += q;
            q = q.max(0.0);
        }
        if r != NONE {
            water[r as usize] += q;
        }
    }
    let has_cells = |b: usize| label.contains(&(b as u32 + 1));
    balance
        .iter()
        .enumerate()
        .map(|(b, q)| *q < 0.0 && has_cells(b))
        .collect()
}

/// The drainage area of every cell (the sum of `weight` upstream of it, 1 per cell when `None`),
/// where the water of a salt lake goes no further: a stream below it starts again from nothing.
pub fn drainage_without_salt_lakes(
    label: &[u32],
    salt: &[bool],
    recv: &[u32],
    stack: &[u32],
    weight: Option<&[f32]>,
) -> Vec<f32> {
    let salt_label = |i: usize| match label[i] {
        0 => None,
        l => salt[l as usize - 1].then_some(l),
    };
    let mut acc: Vec<f64> = match weight {
        Some(w) => w.iter().map(|v| *v as f64).collect(),
        None => vec![1.0; label.len()],
    };
    for &c in stack.iter().rev() {
        let c = c as usize;
        let r = recv[c];
        if r == NONE {
            continue;
        }
        let lake = salt_label(c);
        if lake.is_none() || salt_label(r as usize) == lake {
            acc[r as usize] += acc[c];
        }
    }
    acc.into_iter().map(|v| v as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_formula_of_turc() {
        assert!((evaporation_limit(10.0) - 600.0).abs() < 1e-9);
        assert_eq!(evaporation_limit(-30.0), 0.0);
        // 800 mm at 10 degrees: E = 800 / sqrt(0.9 + 1.7778) = 488.9 mm
        assert!((runoff(800.0, 10.0) - 311.1).abs() < 0.1);
        // a dry year: all of it evaporates
        assert_eq!(runoff(100.0, 20.0), 0.0);
        assert_eq!(runoff(100.0, -30.0), 100.0);
        assert_eq!(runoff(-5.0, 10.0), 0.0);
    }

    /// A line of cells that drains to the left: land 5..8, lake 2 (cells 3 and 4), land 2,
    /// lake 1 (cell 1), and the outlet 0.
    #[test]
    fn a_lake_that_loses_more_than_it_gets_is_salt() {
        let label = [0, 1, 0, 2, 2, 0, 0, 0];
        let recv = [NONE, 0, 1, 2, 3, 4, 5, 6];
        let stack = [0, 1, 2, 3, 4, 5, 6, 7];
        let run = |p: f64, t: f64| salt_lakes(&label, &[true, true], &recv, &stack, |_| (p, t));
        assert_eq!(run(1200.0, 10.0), [false, false], "wet");
        assert_eq!(run(250.0, 20.0), [true, true], "dry");
        // rain only on the highest land: the upper lake uses it, the lower lake gets nothing
        let high = |i: usize| (if i == 7 { 1000.0 } else { 200.0 }, 15.0);
        assert_eq!(
            salt_lakes(&label, &[true, true], &recv, &stack, high),
            [true, true]
        );
        // a river from far away keeps both fresh
        let river = |i: usize| (if i == 7 { 9000.0 } else { 200.0 }, 15.0);
        assert_eq!(
            salt_lakes(&label, &[true, true], &recv, &stack, river),
            [false, false]
        );
        // no stream leaves a salt lake
        let area =
            |salt: [bool; 2]| drainage_without_salt_lakes(&label, &salt, &recv, &stack, None);
        assert_eq!(
            area([false, false]),
            [8.0, 7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0]
        );
        assert_eq!(
            area([false, true]),
            [3.0, 2.0, 1.0, 5.0, 4.0, 3.0, 2.0, 1.0]
        );
        // the sea is never a salt lake
        assert_eq!(
            salt_lakes(&label, &[false, true], &recv, &stack, |_| (100.0, 20.0)),
            [false, true]
        );
    }
}
