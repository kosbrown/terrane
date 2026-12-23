//! Range histogram (HL12): the histogram of a node's input values, drawn in a strip right above
//! a range slider ([`super::slider_field::SliderField`]) so that its value axis lines up with the
//! slider's rail. The part of the histogram inside the chosen range is drawn in the accent
//! colour, the rest in the secondary text colour.
//!
//! Own design after the standard levels dialog of image editors: a count per value bin, scaled
//! linearly to the fullest bin. [`Histogram::from_values`] counts the bins (64 to 256 of equal
//! width between the smallest and the largest finite value; non-finite values are skipped).
//! The widget re-samples the bins to one column per point of the rail
//! ([`column_heights`]): a column shows the fullest bin it covers, so a narrow peak never
//! disappears between columns.
//!
//! The kit has no data types of the engine: the caller hands in a [`Histogram`] it built off the
//! UI thread. HitRegistry: `<label> histogram` (role Label, value `"<bins> bins, <n> values"`).

use std::ops::RangeInclusive;

use egui::{Color32, CornerRadius, Rect, Response, Sense, Ui, Widget, pos2, vec2};

use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::theme::tokens;
use crate::tokens::metrics;

/// The fewest bins a histogram has (plan HL12: 64 to 256 bins).
pub const MIN_BINS: usize = 64;
/// The most bins a histogram has (plan HL12).
pub const MAX_BINS: usize = 256;
/// Bins of the inspector's histograms: one bin for about two points of a 260 pt rail.
pub const DEFAULT_BINS: usize = 128;
/// Height of the strip in points (seven steps of the 4 pt grid).
pub const STRIP_HEIGHT: f32 = 28.0;
/// The rail of a [`super::slider_field::SliderField`] starts and ends this far inside its track
/// (half the 12 pt thumb), so a value sits at the same x in the strip and on the slider.
pub const RAIL_INSET: f32 = 6.0;
/// Room in points kept free above the bars, so the fullest bin does not touch the strip's edge.
const TOP_ROOM: f32 = 3.0;
/// Opacity of the bars inside the chosen range (on the accent colour).
const INSIDE_ALPHA: f32 = 0.75;
/// Opacity of the bars outside the chosen range (on the secondary text colour).
const OUTSIDE_ALPHA: f32 = 0.4;

/// Counts of values in equal bins between `min` and `max` (both included).
#[derive(Clone, Debug, PartialEq)]
pub struct Histogram {
    min: f32,
    max: f32,
    counts: Vec<u32>,
    total: u64,
}

impl Histogram {
    /// The histogram of every `stride`-th value of `values` (`stride` 1 reads all; 2 reads the
    /// first channel of a two-channel field), in `bins` bins clamped to [`MIN_BINS`] ..=
    /// [`MAX_BINS`]. `None` when there is no finite value. A value `v` goes into bin
    /// `floor((v - min) / (max - min) * bins)`, the largest value into the last bin; when all
    /// values are equal they all go into the first bin.
    pub fn from_values(values: &[f32], stride: usize, bins: usize) -> Option<Self> {
        let stride = stride.max(1);
        let finite = || {
            values
                .iter()
                .step_by(stride)
                .copied()
                .filter(|v| v.is_finite())
        };
        let (min, max) = finite().fold(None, |acc: Option<(f32, f32)>, v| match acc {
            None => Some((v, v)),
            Some((lo, hi)) => Some((lo.min(v), hi.max(v))),
        })?;
        let mut hist = Self {
            min,
            max,
            counts: vec![0; bins.clamp(MIN_BINS, MAX_BINS)],
            total: 0,
        };
        for v in finite() {
            let bin = hist.bin_of(v);
            hist.counts[bin] += 1;
            hist.total += 1;
        }
        Some(hist)
    }

    /// The smallest counted value.
    pub fn min(&self) -> f32 {
        self.min
    }

    /// The largest counted value.
    pub fn max(&self) -> f32 {
        self.max
    }

    /// The count of every bin, from `min` up.
    pub fn counts(&self) -> &[u32] {
        &self.counts
    }

    /// How many values were counted.
    pub fn total(&self) -> u64 {
        self.total
    }

    /// The count of the fullest bin.
    pub fn peak(&self) -> u32 {
        self.counts.iter().copied().max().unwrap_or(0)
    }

    /// The bin of a value inside `min..=max` (values outside go to the first or last bin).
    pub fn bin_of(&self, v: f32) -> usize {
        self.bin_at(f64::from(v)).min(self.counts.len() - 1)
    }

    /// The bin a value falls in, by the formula of [`Self::from_values`], clamped to the bins.
    fn bin_at(&self, v: f64) -> usize {
        let span = f64::from(self.max) - f64::from(self.min);
        if span <= 0.0 {
            return 0;
        }
        let t = (v - f64::from(self.min)) / span;
        ((t * self.counts.len() as f64).floor().max(0.0) as usize).min(self.counts.len() - 1)
    }

    /// The last bin that starts below `v` (for the open right end of a column).
    fn last_bin_before(&self, v: f64) -> usize {
        let span = f64::from(self.max) - f64::from(self.min);
        if span <= 0.0 {
            return 0;
        }
        let t = (v - f64::from(self.min)) / span * self.counts.len() as f64;
        (t.ceil() as usize)
            .saturating_sub(1)
            .min(self.counts.len() - 1)
    }
}

/// The height (0 ..= 1 of the fullest bin) of `columns` equal columns that cover `axis`: each
/// column shows the fullest bin that overlaps it, and 0 where the axis is outside the counted
/// values. All zeros for an empty or reversed axis.
pub fn column_heights(hist: &Histogram, axis: &RangeInclusive<f64>, columns: usize) -> Vec<f32> {
    let (lo, hi) = (*axis.start(), *axis.end());
    let peak = hist.peak();
    let empty_axis = hi.partial_cmp(&lo) != Some(std::cmp::Ordering::Greater);
    if columns == 0 || empty_axis || peak == 0 {
        return vec![0.0; columns];
    }
    let (data_lo, data_hi) = (f64::from(hist.min), f64::from(hist.max));
    let width = (hi - lo) / columns as f64;
    (0..columns)
        .map(|c| {
            let a = lo + width * c as f64;
            let b = a + width;
            if b < data_lo || a > data_hi {
                return 0.0;
            }
            let first = hist.bin_at(a.max(data_lo));
            let last = hist.last_bin_before(b.min(data_hi)).max(first);
            let fullest = hist.counts[first..=last].iter().copied().max().unwrap_or(0);
            fullest as f32 / peak as f32
        })
        .collect()
}

/// The chosen range of values: the bars inside `low..=high` (or outside it, when `inside` is
/// false, as for an inverted band) are drawn in the accent colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub low: f64,
    pub high: f64,
    pub inside: bool,
}

impl Band {
    /// A band that selects `low..=high` (the ends may come in either order).
    pub fn new(low: f64, high: f64) -> Self {
        Self {
            low: low.min(high),
            high: low.max(high),
            inside: true,
        }
    }

    /// Select the values outside the band instead.
    pub fn inverted(mut self, invert: bool) -> Self {
        self.inside = !invert;
        self
    }

    /// Whether `v` is selected.
    pub fn selects(&self, v: f64) -> bool {
        (self.low..=self.high).contains(&v) == self.inside
    }
}

/// The histogram strip above a range slider.
pub struct RangeHistogram<'a> {
    label: String,
    hist: &'a Histogram,
    axis: RangeInclusive<f64>,
    band: Band,
    track_width: Option<f32>,
    tooltip: Option<String>,
}

impl<'a> RangeHistogram<'a> {
    /// A strip of `hist` over the value axis `axis` (the slider's range), with `band` chosen.
    pub fn new(
        label: impl Into<String>,
        hist: &'a Histogram,
        axis: RangeInclusive<f64>,
        band: Band,
    ) -> Self {
        Self {
            label: label.into(),
            hist,
            axis,
            band,
            track_width: None,
            tooltip: None,
        }
    }

    /// The width of the slider's track below the strip (the slider's row without its value
    /// field); the strip then ends where the track ends. Default: the whole available width.
    pub fn track_width(mut self, width: f32) -> Self {
        self.track_width = Some(width);
        self
    }

    /// Text shown when the pointer rests on the strip.
    pub fn tooltip(mut self, text: impl Into<String>) -> Self {
        self.tooltip = Some(text.into());
        self
    }
}

impl Widget for RangeHistogram<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let full = ui.available_width();
        let width = self.track_width.unwrap_or(full).clamp(0.0, full);
        let (row, resp) = ui.allocate_exact_size(vec2(full, STRIP_HEIGHT), Sense::hover());
        let strip = Rect::from_min_size(row.min, vec2(width, STRIP_HEIGHT));
        if ui.is_rect_visible(strip) {
            paint_strip(ui, strip, self.hist, &self.axis, self.band);
        }
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(format!("{} histogram", self.label), HitRole::Label, &resp)
                .with_value(format!(
                    "{} bins, {} values",
                    self.hist.counts.len(),
                    self.hist.total
                )),
        );
        match self.tooltip {
            Some(text) => resp.on_hover_text(text),
            None => resp,
        }
    }
}

/// Paint the background, the band tint and the bars of one strip.
fn paint_strip(ui: &Ui, strip: Rect, hist: &Histogram, axis: &RangeInclusive<f64>, band: Band) {
    let t = tokens(ui.ctx());
    let painter = ui.painter();
    painter.rect_filled(strip, CornerRadius::same(metrics::RADIUS_CONTROL), t.field);
    let rail = Rect::from_x_y_ranges(
        strip.left() + RAIL_INSET..=strip.right() - RAIL_INSET,
        strip.top()..=strip.bottom(),
    );
    let columns = rail.width().floor().max(0.0) as usize;
    if columns == 0 {
        return;
    }
    let (lo, hi) = (*axis.start(), *axis.end());
    let x_of = |v: f64| {
        let f = if hi > lo { (v - lo) / (hi - lo) } else { 0.0 };
        rail.left() + rail.width() * f.clamp(0.0, 1.0) as f32
    };
    let tint = t.accent.gamma_multiply(t.tint_alpha());
    let (band_left, band_right) = (x_of(band.low), x_of(band.high));
    if band.inside {
        painter.rect_filled(
            Rect::from_x_y_ranges(band_left..=band_right, strip.y_range()),
            CornerRadius::ZERO,
            tint,
        );
    } else {
        for (a, b) in [(strip.left(), band_left), (band_right, strip.right())] {
            painter.rect_filled(
                Rect::from_x_y_ranges(a..=b, strip.y_range()),
                CornerRadius::ZERO,
                tint,
            );
        }
    }
    let inside = t.accent.gamma_multiply(INSIDE_ALPHA);
    let outside = t.text_secondary.gamma_multiply(OUTSIDE_ALPHA);
    let heights = column_heights(hist, axis, columns);
    let bar_room = STRIP_HEIGHT - TOP_ROOM;
    let value_of = |c: usize| lo + (hi - lo) * (c as f64 + 0.5) / columns as f64;
    for run in bar_runs(&heights, |c| band.selects(value_of(c))) {
        let top = rail.bottom() - bar_room * run.height;
        let left = rail.left() + run.first as f32;
        let right = rail.left() + run.end as f32;
        let color: Color32 = if run.selected { inside } else { outside };
        painter.rect_filled(
            Rect::from_min_max(pos2(left, top), pos2(right, rail.bottom())),
            CornerRadius::ZERO,
            color,
        );
    }
}

/// Neighbouring columns of equal height and selection, drawn as one rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
struct BarRun {
    first: usize,
    end: usize,
    height: f32,
    selected: bool,
}

/// The runs of non-empty columns (`selected(c)` tells whether column `c` is in the band).
fn bar_runs(heights: &[f32], selected: impl Fn(usize) -> bool) -> Vec<BarRun> {
    let mut runs: Vec<BarRun> = Vec::new();
    for (c, &height) in heights.iter().enumerate() {
        if height <= 0.0 {
            continue;
        }
        let sel = selected(c);
        match runs.last_mut() {
            Some(r) if r.end == c && r.height == height && r.selected == sel => r.end = c + 1,
            _ => runs.push(BarRun {
                first: c,
                end: c + 1,
                height,
                selected: sel,
            }),
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The counts of a naive reference: every value against every bin's half-open range, the
    /// largest value in the last bin.
    fn reference_counts(values: &[f32], bins: usize) -> Vec<u32> {
        let finite: Vec<f64> = values
            .iter()
            .filter(|v| v.is_finite())
            .map(|v| f64::from(*v))
            .collect();
        let lo = finite.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = finite.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let mut counts = vec![0u32; bins];
        for v in finite {
            let bin = (0..bins)
                .find(|i| {
                    let a = lo + (hi - lo) * *i as f64 / bins as f64;
                    let b = lo + (hi - lo) * (*i + 1) as f64 / bins as f64;
                    v >= a && v < b
                })
                .unwrap_or(bins - 1);
            counts[bin] += 1;
        }
        counts
    }

    #[test]
    fn counts_a_hand_made_fixture() {
        // 0..=63 once each, and 63 once more: 64 bins of width 63/64.
        let mut values: Vec<f32> = (0..64).map(|i| i as f32).collect();
        values.push(63.0);
        let h = Histogram::from_values(&values, 1, 64).expect("values");
        assert_eq!((h.min(), h.max(), h.total()), (0.0, 63.0, 65));
        // value i lands in bin floor(i * 64 / 63) = i, and the two 63s in the last bin
        assert!(h.counts()[..63].iter().all(|c| *c == 1));
        assert_eq!(h.counts()[63], 2);
    }

    #[test]
    fn matches_a_reference_count_on_a_noisy_fixture() {
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let values: Vec<f32> = (0..20_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 40) as f32 / 16_777_216.0 * 3000.0 - 500.0
            })
            .collect();
        for bins in [64, 128, 256] {
            let h = Histogram::from_values(&values, 1, bins).expect("values");
            assert_eq!(h.counts(), reference_counts(&values, bins).as_slice());
        }
    }

    #[test]
    fn skips_non_finite_values_and_reads_one_channel() {
        let values = [
            1.0,
            100.0,
            f32::NAN,
            100.0,
            3.0,
            100.0,
            f32::INFINITY,
            100.0,
        ];
        let h = Histogram::from_values(&values, 2, 64).expect("values");
        assert_eq!((h.min(), h.max(), h.total()), (1.0, 3.0, 2));
        assert!(Histogram::from_values(&[f32::NAN], 1, 64).is_none());
        assert!(Histogram::from_values(&[], 1, 64).is_none());
    }

    #[test]
    fn bins_are_clamped_and_equal_values_share_the_first_bin() {
        let h = Histogram::from_values(&[5.0; 10], 1, 4).expect("values");
        assert_eq!(h.counts().len(), MIN_BINS);
        assert_eq!(h.counts()[0], 10);
        let h = Histogram::from_values(&[5.0], 1, 10_000).expect("values");
        assert_eq!(h.counts().len(), MAX_BINS);
    }

    #[test]
    fn columns_show_the_fullest_bin_they_cover() {
        let mut values = vec![0.0f32; 4];
        values.extend([10.0f32; 2]);
        let h = Histogram::from_values(&values, 1, 64).expect("values");
        // two columns over the data: the first holds the peak, the second the 10s
        assert_eq!(column_heights(&h, &(0.0..=10.0), 2), vec![1.0, 0.5]);
        // an axis twice as wide: the right half is outside the data
        let wide = column_heights(&h, &(0.0..=22.0), 4);
        assert_eq!(wide, vec![1.0, 0.5, 0.0, 0.0]);
        assert_eq!(column_heights(&h, &(5.0..=5.0), 3), vec![0.0; 3]);
    }

    #[test]
    fn a_band_selects_inside_or_outside() {
        let b = Band::new(20.0, 10.0);
        assert_eq!((b.low, b.high), (10.0, 20.0));
        assert!(b.selects(15.0) && !b.selects(25.0));
        let inv = b.inverted(true);
        assert!(!inv.selects(15.0) && inv.selects(25.0));
    }

    #[test]
    fn equal_neighbouring_columns_merge_into_one_bar() {
        let runs = bar_runs(&[0.5, 0.5, 0.0, 1.0, 1.0], |c| c >= 4);
        assert_eq!(runs.len(), 3);
        assert_eq!((runs[0].first, runs[0].end), (0, 2));
        assert_eq!(
            (runs[1].first, runs[1].end, runs[1].selected),
            (3, 4, false)
        );
        assert_eq!((runs[2].first, runs[2].end, runs[2].selected), (4, 5, true));
    }
}
