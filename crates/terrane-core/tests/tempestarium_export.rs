//! Tempestarium export (plan 5.1, package X1): the exported PNG, read back by the Rust copy of
//! Tempestarium's normalisation and sea test, gives the land fraction and the peak of the
//! Terrane terrain within one grey level; the four warnings fire; the settings file lists the
//! exact values and the clamping.

// The shared check helper is not a #[test] function; a failed unwrap there is a test failure.
#![allow(clippy::unwrap_used)]

use terrane_core::field::{Field, FieldKind};
use terrane_core::io::tempestarium::{
    ExportInputs, ExportWarning, IMAGE_SIZE_PX, TempestariumExport, export, read_as_tempestarium,
};
use terrane_core::region::Region;

/// Lowest and highest height of the test island in metres.
const SEA_FLOOR_M: f32 = -800.0;
const SUMMIT_M: f32 = 2500.0;

/// An island: a cone from the sea floor at the corners to the summit in the middle, with a
/// small integer ripple so the coast is not a perfect circle. `res` pixels across, square.
fn island(res: u32) -> Field {
    let region = Region::on_grid(16.0, 0, 0, res, res);
    let half = res as f32 / 2.0;
    Field::from_fn(FieldKind::Height, region, |x, y, _| {
        let (dx, dy) = ((x as f32 - half) / half, (y as f32 - half) / half);
        let r = (dx * dx + dy * dy).sqrt() / std::f32::consts::SQRT_2;
        let ripple = ((x * 13 + y * 7) % 17) as f32 * 3.0;
        SEA_FLOOR_M + (SUMMIT_M - SEA_FLOOR_M) * (1.0 - r) + ripple
    })
}

fn inputs(sea_level_m: f64, world_width_km: f64) -> ExportInputs {
    ExportInputs {
        sea_level_m,
        world_width_km,
        latitude_deg: 45.0,
        world_height_span_m: 4096.0,
        notes: vec!["test".into()],
    }
}

fn fraction_above(heights: &[f64], level: f64) -> f64 {
    heights.iter().filter(|&&h| h > level).count() as f64 / heights.len() as f64
}

/// Exports, reads back with the typed values and checks land fraction, peak and every land
/// height against the terrain the image shows, within one grey level.
fn assert_reads_back_within_one_grey_level(e: &TempestariumExport) {
    let s = &e.settings;
    assert!(!s.sea_level_pct.clamped && !s.highest_peak_m.clamped);
    let png = e.encode_png().unwrap();
    let r = read_as_tempestarium(&png, s.sea_level_pct.typed, s.highest_peak_m.typed).unwrap();
    assert!(!r.refused);
    let sea = s.sea_level_m;
    let land_step_m = (s.terrain_max_m - sea) / (255.0 - s.coast_grey);
    let sea_step_m = (sea - s.terrain_min_m) / s.coast_grey;
    let most = fraction_above(&e.heights_m, sea - sea_step_m);
    let least = fraction_above(&e.heights_m, sea + land_step_m);
    assert!(
        (least..=most).contains(&r.land_fraction),
        "land fraction {} outside {least}..{most} (terrain {})",
        r.land_fraction,
        fraction_above(&e.heights_m, sea)
    );
    let peak_m = s.terrain_max_m - sea;
    assert!(
        (r.peak_m - peak_m).abs() <= land_step_m,
        "peak {} against {peak_m} (one grey level is {land_step_m} m)",
        r.peak_m
    );
    for (read, &h) in r.land_height_m.iter().zip(&e.heights_m) {
        if let Some(read) = read {
            assert!(
                (read - (h - sea)).abs() <= land_step_m,
                "{read} against {}",
                h - sea
            );
        }
    }
}

#[test]
fn island_reads_back_with_the_land_fraction_and_peak_of_the_terrain() {
    let e = export(&island(IMAGE_SIZE_PX), &inputs(0.0, 400.0)).unwrap();
    assert!(e.warnings.is_empty(), "{:?}", e.warnings);
    assert_reads_back_within_one_grey_level(&e);
}

#[test]
fn sea_levels_between_whole_percents_keep_the_coast() {
    // sea levels whose exact percentage is far from a whole percent
    for sea in [-512.3, -100.0, 0.0, 333.3, 1250.7] {
        let e = export(&island(IMAGE_SIZE_PX), &inputs(sea, 400.0)).unwrap();
        assert_reads_back_within_one_grey_level(&e);
    }
}

#[test]
fn supersampled_terrain_is_area_filtered_and_reads_back() {
    let fine = island(2 * IMAGE_SIZE_PX);
    let e = export(&fine, &inputs(0.0, 400.0)).unwrap();
    assert_eq!(e.heights_m.len(), (IMAGE_SIZE_PX * IMAGE_SIZE_PX) as usize);
    // the area filter keeps the mean of the field
    let mean_fine =
        fine.data().iter().map(|&v| f64::from(v)).sum::<f64>() / fine.data().len() as f64;
    let mean_square = e.heights_m.iter().sum::<f64>() / e.heights_m.len() as f64;
    assert!((mean_fine - mean_square).abs() < 1e-3);
    // and the land fraction of the fine field is close to the image's
    let fine_land =
        fine.data().iter().filter(|&&h| h > 0.0).count() as f64 / fine.data().len() as f64;
    assert!((fine_land - fraction_above(&e.heights_m, 0.0)).abs() < 0.002);
    assert_reads_back_within_one_grey_level(&e);
}

#[test]
fn lowest_and_highest_pixels_are_black_and_white() {
    let e = export(&island(IMAGE_SIZE_PX), &inputs(0.0, 400.0)).unwrap();
    assert_eq!(e.grey.iter().min(), Some(&0));
    assert_eq!(e.grey.iter().max(), Some(&255));
}

#[test]
fn the_export_is_deterministic() {
    let a = export(&island(IMAGE_SIZE_PX), &inputs(10.0, 400.0)).unwrap();
    let b = export(&island(IMAGE_SIZE_PX), &inputs(10.0, 400.0)).unwrap();
    assert_eq!(a.encode_png().unwrap(), b.encode_png().unwrap());
    assert_eq!(a.settings_text(), b.settings_text());
}

#[test]
fn narrow_world_warns_and_types_200_km() {
    let e = export(&island(IMAGE_SIZE_PX), &inputs(0.0, 16.384)).unwrap();
    let w = &e.settings.world_width_km;
    assert_eq!((w.exact, w.typed, w.clamped), (16.384, 200.0, true));
    assert!(matches!(
        e.warnings.as_slice(),
        [ExportWarning::WorldWidth { typed_km, .. }] if *typed_km == 200.0
    ));
}

#[test]
fn sea_below_the_terrain_warns_and_types_one_percent() {
    let e = export(&island(IMAGE_SIZE_PX), &inputs(-5000.0, 400.0)).unwrap();
    assert_eq!(e.settings.sea_level_pct.typed, 1.0);
    assert!(
        e.warnings
            .iter()
            .any(|w| matches!(w, ExportWarning::SeaLevel { typed_pct, .. } if *typed_pct == 1.0))
    );
    // the coast Tempestarium draws is then the typed 1 %, mapped linearly
    let png = e.encode_png().unwrap();
    let r = read_as_tempestarium(&png, 1.0, e.settings.highest_peak_m.typed).unwrap();
    let one_pct_m =
        e.settings.terrain_min_m + 0.01 * (e.settings.terrain_max_m - e.settings.terrain_min_m);
    let step_m = (e.settings.terrain_max_m - e.settings.terrain_min_m) / 255.0;
    let most = fraction_above(&e.heights_m, one_pct_m - step_m);
    let least = fraction_above(&e.heights_m, one_pct_m + step_m);
    assert!((least..=most).contains(&r.land_fraction));
}

#[test]
fn sea_above_ninety_percent_warns() {
    let e = export(&island(IMAGE_SIZE_PX), &inputs(2450.0, 400.0)).unwrap();
    assert_eq!(e.settings.sea_level_pct.typed, 90.0);
    assert!(
        e.warnings
            .iter()
            .any(|w| matches!(w, ExportWarning::SeaLevel { .. }))
    );
}

#[test]
fn low_peak_warns_and_types_200_m() {
    // a ramp from -100 m to a peak just under 100 m above a sea at 0 m
    let low = Field::from_fn(
        FieldKind::Height,
        island(IMAGE_SIZE_PX).region,
        |x, y, _| (x + y) as f32 / (2.0 * IMAGE_SIZE_PX as f32) * 200.0 - 100.0,
    );
    let e = export(&low, &inputs(0.0, 400.0)).unwrap();
    let p = &e.settings.highest_peak_m;
    assert!(p.clamped && p.typed == 200.0 && p.exact < 200.0);
    assert!(matches!(
        e.warnings.as_slice(),
        [ExportWarning::HighestPeak { typed_m, .. }] if *typed_m == 200.0
    ));
}

#[test]
fn high_peak_warns_and_types_9000_m() {
    let high = Field::from_fn(
        FieldKind::Height,
        island(IMAGE_SIZE_PX).region,
        |x, _, _| x as f32 * 12.0 - 1000.0,
    );
    let mut i = inputs(0.0, 400.0);
    i.world_height_span_m = 12_000.0;
    let e = export(&high, &i).unwrap();
    assert_eq!(e.settings.highest_peak_m.typed, 9000.0);
    assert!(
        e.warnings
            .iter()
            .any(|w| matches!(w, ExportWarning::HighestPeak { .. }))
    );
}

#[test]
fn nearly_flat_terrain_warns() {
    // a 50 m range in a 4096 m world height range is 1.2 %
    let gentle = Field::from_fn(
        FieldKind::Height,
        island(IMAGE_SIZE_PX).region,
        |x, _, _| x as f32 * 0.05 - 25.0,
    );
    let e = export(&gentle, &inputs(0.0, 400.0)).unwrap();
    assert!(e.warnings.iter().any(|w| matches!(
        w,
        ExportWarning::TerrainRange { fraction, .. } if *fraction < 0.02
    )));
}

#[test]
fn flat_terrain_warns_and_tempestarium_refuses_the_image() {
    let flat = Field::filled(FieldKind::Height, island(IMAGE_SIZE_PX).region, 10.0);
    let e = export(&flat, &inputs(0.0, 400.0)).unwrap();
    assert!(
        e.warnings
            .iter()
            .any(|w| matches!(w, ExportWarning::TerrainRange { range_m, .. } if *range_m == 0.0))
    );
    let r = read_as_tempestarium(&e.encode_png().unwrap(), 50.0, 1000.0).unwrap();
    assert!(r.refused);
}

#[test]
fn latitude_beyond_seventy_degrees_is_clamped() {
    let mut i = inputs(0.0, 400.0);
    i.latitude_deg = 78.25;
    let e = export(&island(IMAGE_SIZE_PX), &i).unwrap();
    assert_eq!(e.settings.latitude_deg.typed, 70.0);
    assert!(
        e.warnings
            .iter()
            .any(|w| matches!(w, ExportWarning::Latitude { .. }))
    );
}

#[test]
fn settings_file_lists_exact_values_and_clamping() {
    let e = export(&island(IMAGE_SIZE_PX), &inputs(333.3, 16.384)).unwrap();
    let text = e.settings_text();
    let s = &e.settings;
    assert!(
        text.contains(&format!("Sea level:     {} %", s.sea_level_pct.typed)),
        "{text}"
    );
    assert!(
        text.contains(&format!("(exact {:.3})", s.sea_level_pct.exact)),
        "{text}"
    );
    assert!(
        text.contains(&format!("Highest peak:  {} m", s.highest_peak_m.typed)),
        "{text}"
    );
    assert!(
        text.contains(
            "World width:   200 km   (exact 16.384; clamped to Tempestarium's range 200 to 5000)"
        ),
        "{text}"
    );
    assert!(
        text.contains("Latitude:      45 degrees (centre)"),
        "{text}"
    );
    assert!(
        text.contains("Warnings:\n- the world is 16.4 km wide"),
        "{text}"
    );
    assert!(text.contains("Sources:\n- test"), "{text}");

    let json: serde_json::Value = serde_json::from_str(&e.settings_json().unwrap()).unwrap();
    assert_eq!(json["world_width_km"]["exact"], 16.384);
    assert_eq!(json["world_width_km"]["typed"], 200.0);
    assert_eq!(json["world_width_km"]["clamped"], true);
    assert_eq!(json["sea_level_pct"]["typed"], s.sea_level_pct.typed);
    assert_eq!(json["warnings"][0]["kind"], "world_width");
    assert_eq!(json["height_file"], "tempestarium-height.png");
}

#[test]
fn non_square_world_is_centred_on_open_sea() {
    let region = Region::on_grid(16.0, 0, 0, 1000, 500);
    let wide = Field::from_fn(FieldKind::Height, region, |x, _, _| x as f32 - 100.0);
    let e = export(&wide, &inputs(0.0, 400.0)).unwrap();
    let size = IMAGE_SIZE_PX as usize;
    // rows 0..250 and 750..1000 are outside the world: the lowest grey
    assert!(e.grey[..250 * size].iter().all(|&g| g == 0));
    assert!(e.grey[750 * size..].iter().all(|&g| g == 0));
    assert_eq!(e.grey[500 * size + 999], 255);
    let r = read_as_tempestarium(
        &e.encode_png().unwrap(),
        e.settings.sea_level_pct.typed,
        e.settings.highest_peak_m.typed,
    )
    .unwrap();
    assert!(r.sea_fraction > 0.5 && r.lake_fraction == 0.0);
}

#[test]
fn closed_water_reads_as_a_lake() {
    // a high plateau with one pit in the middle: the pit is a lake, there is no sea
    let region = Region::on_grid(16.0, 0, 0, 1000, 1000);
    let pit = Field::from_fn(FieldKind::Height, region, |x, y, _| {
        let near = (400..600).contains(&x) && (400..600).contains(&y);
        if near {
            -200.0
        } else {
            500.0 + (x % 10) as f32
        }
    });
    let e = export(&pit, &inputs(0.0, 400.0)).unwrap();
    let r = read_as_tempestarium(
        &e.encode_png().unwrap(),
        e.settings.sea_level_pct.typed,
        e.settings.highest_peak_m.typed,
    )
    .unwrap();
    assert_eq!(r.sea_fraction, 0.0);
    assert!((r.lake_fraction - 0.04).abs() < 1e-9);
}

#[test]
fn reader_refuses_images_of_other_sizes() {
    let mut png = Vec::new();
    terrane_core::io::image_out::write_png_gray8(&mut png, 4, 4, &[0; 16]).unwrap();
    assert!(read_as_tempestarium(&png, 50.0, 1000.0).is_err());
}

#[test]
fn several_channels_are_refused() {
    let region = Region::on_grid(16.0, 0, 0, 8, 8);
    let colour = Field::new(FieldKind::Color, region);
    assert!(export(&colour, &inputs(0.0, 400.0)).is_err());
}

#[test]
fn non_finite_inputs_are_refused() {
    let field = island(64);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(export(&field, &inputs(bad, 400.0)).is_err(), "sea {bad}");
        assert!(export(&field, &inputs(0.0, bad)).is_err(), "width {bad}");
        let mut i = inputs(0.0, 400.0);
        i.latitude_deg = bad;
        assert!(export(&field, &i).is_err(), "latitude {bad}");
    }
}
