//! Range histogram tests (HL12): the strip over a slider in both themes (snapshots, CPU
//! renderer), its hit entry, and that a value sits at the same x in the strip and on the
//! slider's rail.

mod common;

use common::soft_render::SoftRenderer;
use egui::Vec2;
use egui_kittest::Harness;
use terrane_ui_kit::hit::{HitRegistry, HitRole};
use terrane_ui_kit::theme::{Theme, tokens};
use terrane_ui_kit::widgets::range_histogram::{
    Band, DEFAULT_BINS, Histogram, RAIL_INSET, RangeHistogram, STRIP_HEIGHT,
};
use terrane_ui_kit::widgets::slider_field::{SliderField, track_width, value_field_width};

const W: f32 = 360.0;
const H: f32 = 300.0;
/// The slider axis of the showcase, in metres (Remap's soft range).
const AXIS: std::ops::RangeInclusive<f64> = 0.0..=4096.0;

struct Rows {
    hist: Histogram,
    low: f64,
    high: f64,
    band_low: f64,
    band_high: f64,
}

/// Heights of a valley floor around 600 m and a range around 2200 m, from a fixed sequence.
fn two_peaked_heights() -> Vec<f32> {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut unit = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 40) as f32 / 16_777_216.0
    };
    (0..40_000)
        .map(|i| {
            let spread = unit() + unit() + unit() - 1.5;
            if i % 3 == 0 {
                600.0 + 250.0 * spread
            } else {
                2200.0 + 600.0 * spread
            }
        })
        .collect()
}

impl Default for Rows {
    fn default() -> Self {
        Self {
            hist: Histogram::from_values(&two_peaked_heights(), 1, DEFAULT_BINS)
                .expect("finite heights"),
            low: 400.0,
            high: 2600.0,
            band_low: 800.0,
            band_high: 2000.0,
        }
    }
}

/// One inspector row: label, strip and slider over [`AXIS`].
fn row(ui: &mut egui::Ui, label: &str, hist: &Histogram, value: &mut f64, band: Band) {
    let t = tokens(ui.ctx());
    ui.label(
        terrane_ui_kit::fonts::TextRole::Label
            .rich(label)
            .color(t.text_secondary),
    );
    let field_w = value_field_width(ui, *value, 1, " m");
    ui.add(
        RangeHistogram::new(label, hist, AXIS, band)
            .track_width(track_width(ui.available_width(), field_w)),
    );
    ui.add(
        SliderField::new(label, value, AXIS)
            .decimals(1)
            .suffix(" m")
            .show_label(false),
    );
    ui.add_space(6.0);
}

fn showcase(ui: &mut egui::Ui, s: &mut Rows) {
    let t = tokens(ui.ctx());
    ui.painter()
        .rect_filled(ui.ctx().content_rect(), 0.0, t.panel);
    ui.spacing_mut().item_spacing = Vec2::new(8.0, 2.0);
    ui.vertical(|ui| {
        ui.set_width(W - 24.0);
        let band = Band::new(s.low, s.high);
        let hist = s.hist.clone();
        row(ui, "Input Low", &hist, &mut s.low, band);
        row(ui, "Input High", &hist, &mut s.high, band);
        let inverted = Band::new(s.band_low, s.band_high).inverted(true);
        row(ui, "Low", &hist, &mut s.band_low, inverted);
    });
}

fn harness(theme: Theme) -> Harness<'static, Rows> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(W, H))
        .with_pixels_per_point(1.0)
        .renderer(SoftRenderer::new())
        .with_context_setup(move |ctx| theme.apply(ctx))
        .build_ui_state(showcase, Rows::default());
    h.run_ok();
    h
}

#[test]
fn the_strip_registers_and_lines_up_with_its_slider() {
    let h = harness(Theme::dark());
    let reg = HitRegistry::frame(&h.ctx);
    let strip = reg.by_label("Input Low histogram").expect("strip");
    assert_eq!(strip.role, HitRole::Label);
    assert_eq!(
        strip.value.as_deref(),
        Some(format!("{DEFAULT_BINS} bins, 40000 values").as_str())
    );
    assert_eq!(strip.rect.height(), STRIP_HEIGHT);
    let slider = reg
        .entries()
        .iter()
        .find(|e| e.label == "Input Low" && e.role == HitRole::Slider)
        .expect("slider")
        .clone();
    assert_eq!(strip.rect.left(), slider.rect.left());
    assert!(strip.rect.bottom() <= slider.rect.top() + 0.5);
    // a value's x: the rail of both runs from RAIL_INSET inside the left edge of the track
    let field = reg.by_label("Input Low value").expect("value field");
    let track_right = field.rect.left() - 8.0;
    let rail = (slider.rect.left() + RAIL_INSET)..(track_right - RAIL_INSET);
    assert!(rail.end > rail.start + 100.0, "rail {rail:?}");
}

#[test]
fn snapshot_range_histogram_dark() {
    harness(Theme::dark()).snapshot("range_histogram_dark");
}

#[test]
fn snapshot_range_histogram_light() {
    harness(Theme::light()).snapshot("range_histogram_light");
}
