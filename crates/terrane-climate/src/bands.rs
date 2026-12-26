//! Parallel loops over bands of rows through `terrane_core::ops::par` (plan 2.9).
//!
//! The model keeps its fields as plain `Vec<f32>` of `n * n` cells. [`rows_mut`] cuts every
//! output field into the same bands of [`BAND_ROWS`] rows and runs one call per band, in
//! parallel. The bands depend only on the grid size, never on the thread count, and every cell
//! is written by exactly one band, so the result has the same bits at any thread count.
//! [`rows_mut`] returns one value per band, in band order, for reductions.

use std::ops::Range;
use std::sync::{Mutex, PoisonError};

use terrane_core::ops::par;

/// Rows per band (the `ops::par` band height).
pub(crate) const BAND_ROWS: usize = par::BAND_ROWS as usize;

/// Runs `f` once per band of rows of an `n` x `n` grid with that band of every field of `outs`
/// (in the order of `outs`; each slice holds `rows.len() * n` values). Returns the value of each
/// band in band order.
///
/// # Panics
/// If a field does not hold `n * n` values (a bug in the caller).
pub(crate) fn rows_mut<T: Send>(
    n: usize,
    outs: &mut [&mut [f32]],
    f: impl Fn(Range<usize>, &mut [&mut [f32]]) -> T + Sync,
) -> Vec<T> {
    let bands = n.div_ceil(BAND_ROWS);
    let mut parts: Vec<Vec<&mut [f32]>> = (0..bands).map(|_| Vec::new()).collect();
    for out in outs.iter_mut() {
        assert_eq!(out.len(), n * n, "field size does not match the grid");
        for (band, chunk) in out.chunks_mut(BAND_ROWS * n).enumerate() {
            parts[band].push(chunk);
        }
    }
    let parts: Vec<Mutex<Vec<&mut [f32]>>> = parts.into_iter().map(Mutex::new).collect();
    par::map_chunks(bands, 1, |range| {
        let band = range.start;
        let rows = band * BAND_ROWS..((band + 1) * BAND_ROWS).min(n);
        // Each band is locked by exactly one call: the lock is never contended.
        let mut slices = parts[band].lock().unwrap_or_else(PoisonError::into_inner);
        f(rows, &mut slices)
    })
}

/// Maps every band of rows of an `n`-row grid to a value; the values come back in band order.
pub(crate) fn rows_map<T: Send>(n: usize, f: impl Fn(Range<usize>) -> T + Sync) -> Vec<T> {
    par::map_chunks(n.div_ceil(BAND_ROWS), 1, |range| {
        let band = range.start;
        f(band * BAND_ROWS..((band + 1) * BAND_ROWS).min(n))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cell_is_written_once_and_bands_come_in_order() {
        let n = 70;
        let mut a = vec![0.0f32; n * n];
        let mut b = vec![0.0f32; n * n];
        let starts = rows_mut(n, &mut [&mut a, &mut b], |rows, s| {
            for (k, y) in rows.clone().enumerate() {
                for x in 0..n {
                    s[0][k * n + x] += (y * n + x) as f32;
                    s[1][k * n + x] += 1.0;
                }
            }
            rows.start
        });
        assert_eq!(starts, vec![0, 32, 64]);
        assert!(a.iter().enumerate().all(|(i, &v)| v == i as f32));
        assert!(b.iter().all(|&v| v == 1.0));
    }

    #[test]
    fn row_map_covers_all_rows() {
        let rows: Vec<Range<usize>> = rows_map(33, |r| r);
        assert_eq!(rows, vec![0..32, 32..33]);
    }
}
