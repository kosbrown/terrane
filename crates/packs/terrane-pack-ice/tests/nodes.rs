//! N14 definition of done, checked on the nodes (`prepare` through `MemBackend`):
//!
//! - Ice Carve: a V-shaped valley becomes U-shaped (the power-law exponent `b` of the cross
//!   section `z - z_floor = a |x|^b` rises from about 1 to above 1.5; Harbor 1992 measured
//!   1.5 to 2.5 on glacial troughs).
//! - Ice Flow: ice builds up above the equilibrium line and flows below it.
//! - (The Halfar test of the solver is in `src/sia.rs`.)

#![allow(clippy::unwrap_used)]

use terrane_core::ctx::MemBackend;
use terrane_core::eval::global::prepare_region;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::fmath as fm;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;
use terrane_pack_ice::carve::{self, CarveState, IceCarve};
use terrane_pack_ice::flow::{self, FlowState, IceFlow};

/// A world of 8 km.
fn world() -> WorldInfo {
    let mut w = WorldInfo::default();
    w.rect.max = w.rect.min + glam::DVec2::splat(8192.0);
    w
}

/// A V-shaped valley running north-south between ridges: its floor rises 0.12 per metre
/// to the north, its walls rise 0.7 per metre from the floor up to 400 m above it.
fn v_valley(r: Region) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(x as i64, y as i64);
        (1000.0 + 0.12 * p.y + (0.7 * (p.x - 4096.0).abs()).min(400.0)) as f32
    })
}

fn params(
    spec_params: &'static [terrane_core::params::ParamSpec],
    set: &[(&str, ParamValue)],
) -> Params {
    let mut p = Params::defaults(spec_params);
    for (k, v) in set {
        p.set(*k, v.clone());
    }
    p
}

/// Exponent `b` of `z - z_min = a |x - x_min|^b` from a log-log fit over both walls, out to
/// `half` metres from the floor.
fn shape_exponent(z: &[f64], dx: f64, half: f64) -> f64 {
    let (imin, zmin) =
        z.iter().enumerate().fold(
            (0, f64::INFINITY),
            |a, (i, v)| if *v < a.1 { (i, *v) } else { a },
        );
    let (mut sx, mut sy, mut sxx, mut sxy, mut n) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (i, v) in z.iter().enumerate() {
        let d = (i as f64 - imin as f64).abs() * dx;
        if d < dx * 0.5 || d > half || *v - zmin <= 1e-3 {
            continue;
        }
        let (lx, ly) = (fm::ln64(d), fm::ln64(v - zmin));
        sx += lx;
        sy += ly;
        sxx += lx * lx;
        sxy += lx * ly;
        n += 1.0;
    }
    (n * sxy - sx * sy) / (n * sxx - sx * sx)
}

#[test]
fn v_valley_becomes_u_shaped() {
    let w = world();
    let s = 128;
    let r = prepare_region(&w, s);
    let p = params(
        carve::SPEC.params,
        &[
            ("epochs", ParamValue::Int(6)),
            ("coverage", ParamValue::Float(0.3)),
            ("downcutting", ParamValue::Float(30.0)),
            ("widen", ParamValue::Float(250.0)),
            // ice that fills the valley (a thin glacier only cuts a notch in the floor)
            ("flow_depth", ParamValue::Float(300.0)),
        ],
    );
    let bed = v_valley(r);
    let g = MemBackend::new(&carve::SPEC, r)
        .with_world(w.clone())
        .with_params(&p)
        .unwrap()
        .input("height", bed.clone())
        .run_prepare(&IceCarve)
        .unwrap();
    let st = g.get::<CarveState>().unwrap();
    let (wpx, hpx) = (r.w as usize, r.h as usize);
    let half = 800.0;
    let (mut before, mut after, mut rows) = (0.0, 0.0, 0);
    // cross sections in the upper half of the valley, where the ice was
    for y in (8..hpx - 8).step_by(6) {
        let ice: f32 = (0..wpx)
            .map(|x| st.ice.data()[y * wpx + x])
            .fold(0.0, f32::max);
        let wear: f32 = (0..wpx)
            .map(|x| st.wear.data()[y * wpx + x])
            .fold(0.0, f32::max);
        if ice < 20.0 || wear < 20.0 {
            continue;
        }
        let z0: Vec<f64> = (0..wpx).map(|x| bed.data()[y * wpx + x] as f64).collect();
        let z1: Vec<f64> = (0..wpx)
            .map(|x| (bed.data()[y * wpx + x] + st.delta.data()[y * wpx + x]) as f64)
            .collect();
        // the trough: where the ice cut at least a tenth of the row's deepest cut
        let row_wear: Vec<f32> = (0..wpx).map(|x| st.wear.data()[y * wpx + x]).collect();
        let lim = 0.1 * wear;
        let xs: Vec<usize> = (0..wpx).filter(|x| row_wear[*x] >= lim).collect();
        let (x0, x1) = (xs[0], xs[xs.len() - 1]);
        let half = (0.5 * (x1 - x0 + 1) as f64 * r.px).min(half);
        let (b0, b1) = (
            shape_exponent(&z0, r.px, half),
            shape_exponent(&z1, r.px, half),
        );
        println!("row {y}: ice {ice:.0} m, cut {wear:.0} m, b {b0:.2} -> {b1:.2}");
        before += b0;
        after += b1;
        rows += 1;
    }
    assert!(rows >= 3, "too few glaciated cross sections ({rows})");
    let (before, after) = (before / rows as f64, after / rows as f64);
    println!("mean exponent: V {before:.2} -> {after:.2} over {rows} sections");
    assert!(before < 1.15, "{before}");
    assert!(
        after > 1.5,
        "the valley did not become U-shaped: b = {after}"
    );
    assert!(st.eroded_m3 > 0.0 && st.deposited_m3 > 0.0);
    assert!(st.deposited_m3 <= 0.4 * st.eroded_m3 * (1.0 + 1e-6));
}

#[test]
fn glaciers_flow_below_the_equilibrium_line() {
    let w = world();
    let r = prepare_region(&w, 128);
    let p = params(
        flow::SPEC.params,
        &[
            ("ela", ParamValue::Float(1800.0)),
            ("years", ParamValue::Int(400)),
        ],
    );
    let bed = v_valley(r);
    let g = MemBackend::new(&flow::SPEC, r)
        .with_world(w)
        .with_params(&p)
        .unwrap()
        .input("height", bed.clone())
        .run_prepare(&IceFlow)
        .unwrap();
    let st = g.get::<FlowState>().unwrap();
    let ice = st.ice.data();
    assert!(ice.iter().all(|v| v.is_finite() && *v >= 0.0));
    let above = (0..ice.len())
        .filter(|i| bed.data()[*i] > 1800.0 && ice[*i] > 10.0)
        .count();
    let below = (0..ice.len())
        .filter(|i| bed.data()[*i] < 1750.0 && ice[*i] > 10.0)
        .count();
    let max = ice.iter().fold(0.0f32, |a, b| a.max(*b));
    println!(
        "ice cells above the line {above}, below {below}, thickest {max:.0} m, steps {}",
        st.run.steps
    );
    assert!(above > 50 && below > 10, "{above} {below}");
    assert!(max > 50.0 && max < 1200.0, "{max}");
    let fast = st.speed.data().iter().fold(0.0f32, |a, b| a.max(*b));
    assert!(fast > 1.0 && fast < 5000.0, "{fast}");
}
