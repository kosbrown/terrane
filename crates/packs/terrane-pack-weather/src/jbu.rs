//! Joint bilateral upsampling (Kopf, Cohen, Lischinski and Uyttendaele 2007), guided by height.
//!
//! A simulation state at S (any number of channels) is brought onto a finer request region.
//! Each fine pixel `p` takes the 4 x 4 state cells `q` around it with the weight
//!
//! `w(p, q) = b(x) b(y) (r(h(p) - g(q)) + EPS)`
//!
//! where `b` are cubic B-spline weights of the world distance (smooth, no facets), `h(p)` is the
//! fine height, `g(q)` the height the state was computed on, and
//! `r(d) = 1 / (1 + (d / guide)^2)^2` the range weight. So a fine pixel on a ridge takes its
//! value from the ridge cells and a pixel in a valley from the valley cells. `EPS` keeps the
//! plain spatial weight where no cell is close in height.
//!
//! Every pixel depends only on its world position, the fine height at that pixel and the
//! state: tiles equal the whole result bit for bit, and the work is pointwise (no halo).

use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::ops::par;
use terrane_core::region::Region;

use crate::common::{onto, same_px};

/// Weight of the plain spatial filter added to every range weight.
pub const EPS: f32 = 1e-3;

/// Cubic B-spline weights of the four taps around fraction `t` (they sum to 1).
#[inline]
pub fn bspline(t: f64) -> [f32; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    let u = 1.0 - t;
    [
        (u * u * u / 6.0) as f32,
        ((3.0 * t3 - 6.0 * t2 + 4.0) / 6.0) as f32,
        ((-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0) as f32,
        (t3 / 6.0) as f32,
    ]
}

/// The range weight for a height difference `d` and guide `guide` (metres).
#[inline]
pub fn range_weight(d: f32, inv_guide: f32) -> f32 {
    let q = d * inv_guide;
    let a = 1.0 + q * q;
    1.0 / (a * a)
}

/// Taps along one axis: the first state index and the four B-spline weights per fine index.
fn taps(
    src_origin: f64,
    src_px: f64,
    dst_origin: f64,
    dst_px: f64,
    n: u32,
) -> Vec<(i64, [f32; 4])> {
    (0..n)
        .map(|i| {
            let u = (dst_origin + (i as f64 + 0.5) * dst_px - src_origin) / src_px - 0.5;
            let f = u.floor();
            (f as i64 - 1, bspline(u - f))
        })
        .collect()
}

/// `state` (channels C, on the S grid) brought onto `r`, guided by `guide` (the height at S,
/// one channel, the state's grid) and `fine` (the height on `r`, one value per pixel).
///
/// On the state's own pixel size this is an exact copy; on a coarser grid an area average; on a
/// finer grid the joint bilateral upsampling of the module docs.
pub fn upsample(
    state: &Field,
    guide: &Field,
    fine: &[f32],
    r: Region,
    guide_m: f32,
) -> Result<Field, NodeError> {
    if guide.region != state.region {
        return Err(NodeError::Contract(format!(
            "weather: guide grid {:?} differs from the state grid {:?}",
            guide.region, state.region
        )));
    }
    if fine.len() != r.pixel_count() as usize {
        return Err(NodeError::Contract(format!(
            "weather: fine height has {} values, region {} x {}",
            fine.len(),
            r.w,
            r.h
        )));
    }
    let s = state.region;
    if same_px(s.px, r.px) || r.px > s.px {
        return Ok(onto(state, r));
    }
    let inv = if guide_m.is_finite() && guide_m > 0.0 {
        1.0 / guide_m
    } else {
        0.0
    };
    let xs = taps(s.origin.x, s.px, r.origin.x, r.px, r.w);
    let ys = taps(s.origin.y, s.px, r.origin.y, r.px, r.h);
    let ch = state.channels as usize;
    let (sw, sh) = (s.w as i64, s.h as i64);
    let sd = state.data();
    let gd = guide.data();
    let w = r.w as usize;
    let mut out = Field::with_channels(state.kind, r, state.channels);
    out.unit = state.unit;
    par::for_rows_mut(&mut out, |rows, band| {
        let mut acc = vec![0.0f32; ch];
        for (k, y) in rows.enumerate() {
            let (y0, wy) = ys[y as usize];
            let rowi: [usize; 4] =
                std::array::from_fn(|b| (y0 + b as i64).clamp(0, sh - 1) as usize);
            for (x, &(x0, wx)) in xs.iter().enumerate() {
                let hp = fine[y as usize * w + x];
                let colj: [usize; 4] =
                    std::array::from_fn(|a| (x0 + a as i64).clamp(0, sw - 1) as usize);
                acc.fill(0.0);
                let mut wsum = 0.0f32;
                for (b, &wyb) in wy.iter().enumerate() {
                    let base = rowi[b] * s.w as usize;
                    for (a, &wxa) in wx.iter().enumerate() {
                        let q = base + colj[a];
                        let rw = if hp.is_finite() && gd[q].is_finite() {
                            range_weight(hp - gd[q], inv)
                        } else {
                            1.0
                        };
                        let wt = wyb * wxa * (rw + EPS);
                        wsum += wt;
                        let sv = &sd[q * ch..(q + 1) * ch];
                        for (o, v) in acc.iter_mut().zip(sv) {
                            *o += wt * v;
                        }
                    }
                }
                let o = &mut band[(k * w + x) * ch..(k * w + x + 1) * ch];
                let inv_w = if wsum > 0.0 { 1.0 / wsum } else { 0.0 };
                for (d, a) in o.iter_mut().zip(&acc) {
                    *d = a * inv_w;
                }
            }
        }
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::field::FieldKind;

    #[test]
    fn bspline_weights_sum_to_one() {
        for t in [0.0, 0.25, 0.5, 0.9] {
            let w = bspline(t);
            assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-6);
            assert!(w.iter().all(|v| *v >= 0.0));
        }
        assert_eq!(range_weight(0.0, 0.1), 1.0);
        assert!((range_weight(10.0, 0.1) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn same_grid_copies_and_constants_stay_constant() {
        let s = Region::on_grid(8.0, -2, -2, 12, 12);
        let st = Field::from_fn(FieldKind::Scalar, s, |x, y, _| (x * 7 + y) as f32);
        let g = Field::new(FieldKind::Height, s);
        let sub = Region::on_grid(8.0, 1, 0, 4, 3);
        let a = upsample(&st, &g, &[0.0; 12], sub, 10.0).unwrap();
        assert!(a.bits_eq(&st.crop(&sub).unwrap()));
        // a constant state stays constant at 4x, whatever the fine height
        let c = Field::filled(FieldKind::Scalar, s, 0.75);
        let r = Region::on_grid(2.0, 0, 0, 16, 16);
        let fine: Vec<f32> = (0..256).map(|i| (i % 17) as f32 * 30.0).collect();
        let u = upsample(&c, &g, &fine, r, 5.0).unwrap();
        assert!(u.data().iter().all(|v| (v - 0.75).abs() < 1e-5));
        assert!(upsample(&c, &g, &fine[..10], r, 5.0).is_err());
        let g2 = Field::new(FieldKind::Height, sub);
        assert!(upsample(&c, &g2, &fine, r, 5.0).is_err());
    }

    #[test]
    fn edges_follow_the_fine_height() {
        // state: 1 on a plateau (x >= 8 at S, height 100), 0 below (height 0)
        let s = Region::on_grid(4.0, 0, 0, 16, 4);
        let g = Field::from_fn(
            FieldKind::Height,
            s,
            |x, _, _| if x >= 8 { 100.0 } else { 0.0 },
        );
        let st = Field::from_fn(
            FieldKind::Scalar,
            s,
            |x, _, _| if x >= 8 { 1.0 } else { 0.0 },
        );
        // the fine step sits at fine x = 30 (world 30 m), not at the coarse step (32 m)
        let r = Region::on_grid(1.0, 0, 4, 64, 4);
        let fine: Vec<f32> = (0..256)
            .map(|i| if i % 64 >= 30 { 100.0 } else { 0.0 })
            .collect();
        let u = upsample(&st, &g, &fine, r, 5.0).unwrap();
        let v = |x: u32| u.get(x, 1, 0).unwrap();
        assert!(v(29) < 0.05, "{}", v(29));
        assert!(v(30) > 0.95, "{}", v(30));
        // plain spatial filtering would give a ramp across the step instead
        let p = upsample(&st, &g, &fine, r, 1e6).unwrap();
        assert!(p.get(30, 1, 0).unwrap() < 0.6);
    }

    #[test]
    fn tiles_equal_whole() {
        let s = Region::on_grid(8.0, -3, -3, 20, 20);
        let g = Field::from_fn(FieldKind::Height, s, |x, y, _| {
            ((x * 13 + y * 7) % 11) as f32 * 9.0
        });
        let base = Field::from_fn(FieldKind::Scalar, s, |x, y, _| ((x + y) % 5) as f32);
        let st = {
            let mut f = Field::with_channels(FieldKind::Color, s, 4);
            for (i, v) in f.data_mut().iter_mut().enumerate() {
                *v = base.data()[i / 4] + (i % 4) as f32;
            }
            f
        };
        let whole = Region::on_grid(2.0, 0, 0, 48, 40);
        let fine_of = |r: Region| -> Vec<f32> {
            (0..r.pixel_count())
                .map(|i| {
                    let [ox, oy] = r.world_px();
                    let x = ox + (i % r.w as u64) as i64;
                    let y = oy + (i / r.w as u64) as i64;
                    ((x * 3 + y * 5) % 23) as f32 * 4.0
                })
                .collect()
        };
        let a = upsample(&st, &g, &fine_of(whole), whole, 10.0).unwrap();
        let tile = Region::on_grid(2.0, 17, 9, 20, 25);
        let b = upsample(&st, &g, &fine_of(tile), tile, 10.0).unwrap();
        assert!(a.crop(&tile).unwrap().bits_eq(&b));
        // coarser: area average, all channels
        let c = upsample(&st, &g, &[0.0; 4], Region::on_grid(16.0, 0, 0, 2, 2), 10.0).unwrap();
        assert_eq!(c.channels, 4);
    }
}
