//! Speed figures of the Noise and Blur nodes (plan 2.3 rule 11), for the docs page and the handoff note.
//! Ignored by default (timings, not checks):
//!
//! ```sh
//! cargo test -p terrane-pack-basic --test speed -- --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used)]

use std::time::Instant;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::blur;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::spec::NodeSpec;
use terrane_pack_basic::noise::{NoiseSettings, SPEC, render};

fn params(spec: &NodeSpec, set: &[(&str, ParamValue)]) -> Params {
    let mut p = Params::defaults(spec.params);
    for (k, v) in set {
        p.set(*k, v.clone());
    }
    p
}

/// Best of 3 single-thread runs of `render` on 1024 x 1024 pixels of 16 m (the conformance
/// set-up), in ns per pixel.
fn ns_per_px(p: &Params) -> f64 {
    let s = NoiseSettings::from_params(p, 0).unwrap();
    let r = Region::on_grid(16.0, 33, 21, 1024, 1024);
    let pool = EvalPool::new("speed", 1, 0).unwrap();
    let mut best = f64::MAX;
    for _ in 0..3 {
        let t = Instant::now();
        let f = pool.install(|| render(r, &s).unwrap());
        best = best.min(t.elapsed().as_secs_f64());
        assert!(f.all_finite());
    }
    best * 1e9 / r.pixel_count() as f64
}

#[test]
#[ignore]
fn noise_speed_table() {
    let e = |s: &str| ParamValue::Enum(s.into());
    let cases: Vec<(&str, Vec<(&str, ParamValue)>)> = vec![
        ("defaults (fBm gradient, 8 octaves, 4000 m)", vec![]),
        ("6 octaves", vec![("octaves", ParamValue::Int(6))]),
        ("4 octaves", vec![("octaves", ParamValue::Int(4))]),
        ("16 octaves", vec![("octaves", ParamValue::Int(16))]),
        ("value basis", vec![("basis", e("value"))]),
        (
            "gradient 2048 m",
            vec![("period", ParamValue::Float(2048.0))],
        ),
        (
            "gradient 2048 m, 1 octave",
            vec![
                ("period", ParamValue::Float(2048.0)),
                ("octaves", ParamValue::Int(1)),
            ],
        ),
        (
            "value 1 octave",
            vec![("basis", e("value")), ("octaves", ParamValue::Int(1))],
        ),
        (
            "gradient 64 m, 1 octave",
            vec![
                ("period", ParamValue::Float(64.0)),
                ("octaves", ParamValue::Int(1)),
            ],
        ),
        ("simplex basis", vec![("basis", e("simplex"))]),
        ("ridged", vec![("kind", e("ridged"))]),
        ("billow", vec![("kind", e("billow"))]),
        ("cellular 4000 m", vec![("kind", e("cellular"))]),
        (
            "cellular 200 m",
            vec![
                ("kind", e("cellular")),
                ("period", ParamValue::Float(200.0)),
            ],
        ),
        (
            "fBm + warp 1000 m",
            vec![("warp", ParamValue::Float(1000.0))],
        ),
        (
            "cellular + warp",
            vec![("kind", e("cellular")), ("warp", ParamValue::Float(1000.0))],
        ),
    ];
    for (name, set) in cases {
        println!("{name:48} {:7.1} ns/px", ns_per_px(&params(&SPEC, &set)));
    }
}

#[test]
#[ignore]
fn blur_speed_table() {
    let pool = EvalPool::new("speed", 1, 0).unwrap();
    let r = Region::on_grid(16.0, 33, 21, 1024, 1024);
    for sigma_m in [16.0, 100.0, 400.0, 768.0] {
        let h = blur::halo_px(sigma_m, r.px);
        let src = Field::from_fn(FieldKind::Height, r.expand_px(h), |x, y, _| {
            ((x * 7 + y * 13) % 101) as f32
        });
        let mut best = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            let o = pool.install(|| blur::gaussian(&src, r, sigma_m).unwrap());
            best = best.min(t.elapsed().as_secs_f64());
            assert!(o.all_finite());
        }
        println!(
            "blur sigma {sigma_m:5} m = {:5.1} px (halo {h:3} px) {:7.1} ns/px",
            sigma_m / r.px,
            best * 1e9 / r.pixel_count() as f64
        );
    }
}
