//! The resample adapter (plan 2.4): an input on another grid is resampled automatically.
//!
//! Owner: E1.
//!
//! Used for per-node resolution overrides (a world field sampled onto the consumer's region),
//! the Halo fallback (a coarse result brought up to the request), the stable layout of Global
//! nodes (the result at S brought down to a lower rung), refine levels (`ctx.parent`) and the
//! 2x supersample of `prepare` inputs. Fields follow their output's [`Upsample`] rule; paths and
//! points are world-space and pass through; mask sets are resampled map by map.

use crate::data::Data;
use crate::error::NodeError;
use crate::eval::cache::Outputs;
use crate::field::{Field, FieldKind};
use crate::maskset::MaskSet;
use crate::ops::pyramid::downsample;
use crate::ops::resample::{Filter, resample, resample_smooth, upsample};
use crate::region::Region;
use crate::spec::{NodeSpec, Upsample};
use std::collections::BTreeMap;
use std::sync::Arc;

/// How a resample step turns its source's outputs into its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AdaptMode {
    /// Each output by its `Upsample` rule (area average when going down).
    ByRule,
    /// Box filter by an integer factor (the 2x supersample of `prepare` inputs).
    BoxDown(u32),
    /// The source on another region of the same grid, mirrored where the region goes past it
    /// ([`mirror_extend`]): a companion reads a step of the target on its own region (a Halo
    /// consumer asks for a margin), so the shared chain runs once.
    MirrorExtend,
}

/// Bring `src` onto `dst` by `rule`. Same region: a copy of the `Arc`-free data; inside the
/// source on the same grid: a crop (exact). Going up, `DeltaOf` uses `delta` (the named input at
/// full resolution) and falls back to `Smooth` without it. Going down (or sideways),
/// `Smooth`, `SmoothFromZero` and `DeltaOf` use the area average and `Nearest` stays nearest.
///
/// The smooth filters go a little past both sides of a hard edge. A mask must stay between 0 and
/// 1, so an enlarged mask is cut to that range. (Up to version 1.1.2 it was not: see `build_key`
/// in `build/plan.rs`.)
pub fn adapt_field(
    src: &Field,
    dst: Region,
    rule: Upsample,
    delta: Option<&Field>,
) -> Result<Field, NodeError> {
    if dst.is_empty() {
        return Err(NodeError::Contract(format!(
            "resample onto empty region {dst:?}"
        )));
    }
    if src.region == dst {
        return Ok(src.clone());
    }
    if src.region.contains_region(&dst) {
        return src.crop(&dst);
    }
    let finer = dst.px < src.region.px;
    let mut out = match rule {
        Upsample::Nearest => resample(src, dst, Filter::Nearest),
        Upsample::DeltaOf(_) if finer => match delta {
            Some(d) if d.region.contains_region(&dst) && d.channels == src.channels => {
                upsample(src, dst, rule, Some(d))?
            }
            _ => resample_smooth(src, dst),
        },
        Upsample::SmoothFromZero if finer => upsample(src, dst, rule, None)?,
        Upsample::Smooth | Upsample::SmoothFromZero | Upsample::DeltaOf(_) => {
            resample_smooth(src, dst)
        }
    };
    if finer && out.kind == FieldKind::Mask {
        for v in out.data_mut() {
            *v = v.clamp(0.0, 1.0);
        }
    }
    Ok(out)
}

/// The source index for index `i` of a mirrored axis of `n` samples: the axis is reflected
/// about its first and last samples (`-1` reads `1`, `n` reads `n - 2`), repeated as far as
/// needed.
fn mirror_index(i: i64, n: i64) -> usize {
    if n <= 1 {
        return 0;
    }
    let period = 2 * (n - 1);
    let k = i.rem_euclid(period);
    (if k < n { k } else { period - k }) as usize
}

/// `src` on `dst` (same grid; one region holds the other): the pixels of `src` inside `dst` are
/// copied exactly (a crop when `src` holds `dst`) and the border outside `src` is its mirror
/// image. Mirroring keeps the slope size at the border, so a slope- or curvature-based colour
/// there looks like the colour inside.
pub fn mirror_extend(src: &Field, dst: Region) -> Result<Field, NodeError> {
    let nested = dst.contains_region(&src.region) || src.region.contains_region(&dst);
    if !nested {
        return Err(NodeError::Contract(format!(
            "mirror extension: {:?} and {dst:?} are not nested on the same grid",
            src.region
        )));
    }
    // The offset of `dst` from `src` in pixels (negative when `dst` starts before `src`).
    let ([src_x, src_y], [dst_x, dst_y]) = (src.region.world_px(), dst.world_px());
    let (off_x, off_y) = (dst_x - src_x, dst_y - src_y);
    let ch = src.channels as usize;
    let (sw, sh) = (src.region.w as i64, src.region.h as i64);
    let columns: Vec<usize> = (0..dst.w as i64)
        .map(|x| mirror_index(off_x + x, sw))
        .collect();
    let mut out = Field::with_channels(src.kind, dst, src.channels);
    out.unit = src.unit;
    for y in 0..dst.h {
        let row = src.row(mirror_index(off_y + y as i64, sh) as u32);
        for (o, &column) in out.row_mut(y).chunks_exact_mut(ch).zip(&columns) {
            o.copy_from_slice(&row[column * ch..(column + 1) * ch]);
        }
    }
    Ok(out)
}

/// [`mirror_extend`] for any data: mask sets map by map, paths and points unchanged.
fn mirror_extend_data(d: &Data, dst: Region) -> Result<Data, NodeError> {
    Ok(match d {
        Data::Field(f) => Data::from(mirror_extend(f, dst)?),
        Data::Masks(m) => {
            let mut out = MaskSet::default();
            for (k, f) in &m.maps {
                out.maps.insert(k.clone(), Arc::new(mirror_extend(f, dst)?));
            }
            Data::from(out)
        }
        Data::Paths(_) | Data::Points(_) => d.clone(),
    })
}

/// [`adapt_field`] for any data: mask sets map by map (`Smooth`), paths and points unchanged.
pub fn adapt_data(
    d: &Data,
    dst: Region,
    rule: Upsample,
    delta: Option<&Field>,
) -> Result<Data, NodeError> {
    Ok(match d {
        Data::Field(f) if f.region == dst => Data::Field(f.clone()),
        Data::Field(f) => Data::from(adapt_field(f, dst, rule, delta)?),
        Data::Masks(m) => {
            let mut out = MaskSet::default();
            for (k, f) in &m.maps {
                let g = if f.region == dst {
                    f.clone()
                } else {
                    Arc::new(adapt_field(f, dst, Upsample::Smooth, None)?)
                };
                out.maps.insert(k.clone(), g);
            }
            Data::from(out)
        }
        Data::Paths(_) | Data::Points(_) => d.clone(),
    })
}

/// Box filter `f` down by `factor`; the region is first cut to the aligned part when needed.
pub fn box_down(f: &Field, factor: u32) -> Result<Field, NodeError> {
    if factor <= 1 {
        return Ok(f.clone());
    }
    if f.region.is_aligned(factor) {
        return downsample(f, factor);
    }
    // Shrink to the largest aligned region inside (callers plan aligned regions; this is a guard).
    let a = factor as i64;
    let [x, y] = f.region.world_px();
    let x0 = x.div_euclid(a) * a + if x.rem_euclid(a) == 0 { 0 } else { a };
    let y0 = y.div_euclid(a) * a + if y.rem_euclid(a) == 0 { 0 } else { a };
    let x1 = (x + f.region.w as i64).div_euclid(a) * a;
    let y1 = (y + f.region.h as i64).div_euclid(a) * a;
    if x1 <= x0 || y1 <= y0 {
        return Err(NodeError::Contract(format!(
            "box filter by {factor}: region {:?} holds no aligned block",
            f.region
        )));
    }
    let inner = Region::on_grid(f.region.px, x0, y0, (x1 - x0) as u32, (y1 - y0) as u32);
    downsample(&f.crop(&inner)?, factor)
}

/// The outputs of a resample step: every output of `src` brought onto `dst`.
/// `delta` holds, per output with a `DeltaOf` rule, the named input at full resolution.
pub fn adapt_outputs(
    spec: &NodeSpec,
    src: &Outputs,
    dst: Region,
    mode: AdaptMode,
    delta: &BTreeMap<String, Arc<Field>>,
) -> Result<Outputs, NodeError> {
    let mut out = Outputs::new();
    for (id, d) in src {
        let v = match mode {
            AdaptMode::BoxDown(k) => match d {
                Data::Field(f) => {
                    let b = box_down(f, k)?;
                    if b.region == dst {
                        Data::from(b)
                    } else {
                        adapt_data(&Data::from(b), dst, Upsample::Smooth, None)?
                    }
                }
                other => adapt_data(other, dst, Upsample::Smooth, None)?,
            },
            AdaptMode::ByRule => {
                let rule = spec.output(id).map_or(Upsample::Smooth, |o| o.upsample);
                adapt_data(d, dst, rule, delta.get(id).map(|f| f.as_ref()))?
            }
            AdaptMode::MirrorExtend => mirror_extend_data(d, dst)?,
        };
        out.insert(id.clone(), v);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::PortKind;
    use crate::paths::PathSet;
    use crate::spec::OutputSpec;

    fn ramp(px: f64, x: i64, w: u32) -> Field {
        Field::from_fn(
            FieldKind::Height,
            Region::on_grid(px, x, 0, w, w),
            |x, y, _| (x + 2 * y) as f32,
        )
    }

    #[test]
    fn same_region_and_crop_are_exact() {
        let f = ramp(1.0, 0, 8);
        let g = adapt_field(&f, f.region, Upsample::Smooth, None).unwrap();
        assert!(g.bits_eq(&f));
        let sub = Region::on_grid(1.0, 2, 3, 3, 2);
        let c = adapt_field(&f, sub, Upsample::Smooth, None).unwrap();
        assert_eq!(c.get(0, 0, 0), Some(2.0 + 6.0));
        assert!(adapt_field(&f, Region::on_grid(1.0, 0, 0, 0, 1), Upsample::Smooth, None).is_err());
    }

    #[test]
    fn mirror_extension_copies_the_source_and_reflects_the_border() {
        let f = ramp(1.0, 4, 4);
        let dst = Region::on_grid(1.0, 1, -3, 10, 10);
        let m = mirror_extend(&f, dst).unwrap();
        let inner = m.crop(&f.region).unwrap();
        assert!(inner.bits_eq(&f));
        // world x = 3 mirrors x = 5 (one inside the first column x = 4); y = -1 mirrors y = 1.
        assert_eq!(m.get(2, 2, 0), f.get(1, 1, 0));
        // world x = 1 is 3 left of the first column: it mirrors source column 3.
        assert_eq!(m.get(0, 3, 0), f.get(3, 0, 0));
        // inside the source: a crop
        let sub = Region::on_grid(1.0, 5, 1, 2, 2);
        assert!(
            mirror_extend(&f, sub)
                .unwrap()
                .bits_eq(&f.crop(&sub).unwrap())
        );
        assert!(mirror_extend(&f, Region::on_grid(1.0, 6, 2, 4, 4)).is_err());
        let one = Field::filled(FieldKind::Height, Region::on_grid(1.0, 0, 0, 1, 1), 3.0);
        let wide = mirror_extend(&one, Region::on_grid(1.0, -2, -2, 5, 5)).unwrap();
        assert!(wide.data().iter().all(|v| *v == 3.0));
    }

    #[test]
    fn down_is_area_average_and_up_keeps_constants() {
        let f = ramp(1.0, 0, 8);
        let d = adapt_field(&f, Region::on_grid(2.0, 0, 0, 4, 4), Upsample::Smooth, None).unwrap();
        // mean of x in {0,1} + 2*mean of y in {0,1} = 0.5 + 1.0
        assert!((d.get(0, 0, 0).unwrap() - 1.5).abs() < 1e-6);
        let c = Field::filled(FieldKind::Height, Region::on_grid(4.0, 0, 0, 4, 4), 7.0);
        let u = adapt_field(&c, Region::on_grid(1.0, 3, 3, 5, 5), Upsample::Smooth, None).unwrap();
        assert!(u.data().iter().all(|v| (*v - 7.0).abs() < 1e-5));
        let n = adapt_field(
            &c,
            Region::on_grid(1.0, 0, 0, 4, 4),
            Upsample::Nearest,
            None,
        )
        .unwrap();
        assert!(n.data().iter().all(|v| *v == 7.0));
    }

    /// The smooth enlargement of a hard edge goes past both sides of it. A height keeps that; a
    /// mask stays a mask, also inside a mask set.
    #[test]
    fn an_enlarged_height_from_zero_stays_above_0() {
        let at = |px: f64, w: u32| Region::on_grid(px, 0, 0, w, w);
        // single crowns of 20 m on bare ground
        let src = Field::from_fn(FieldKind::Scalar, at(4.0, 16), |x, y, _| {
            if x % 5 == 2 && y % 5 == 2 { 20.0 } else { 0.0 }
        });
        let fine = |rule| adapt_field(&src, at(1.0, 64), rule, None).unwrap();
        let (old, new) = (fine(Upsample::Smooth), fine(Upsample::SmoothFromZero));
        assert!(
            old.min_max(0).unwrap().0 < -0.5,
            "the edge does not test the rule"
        );
        assert_eq!(new.min_max(0).unwrap().0, 0.0);
        for (o, n) in old.data().iter().zip(new.data()) {
            assert_eq!(n.to_bits(), o.max(0.0).to_bits());
        }
        // going down nothing changes
        let coarse = |rule| adapt_field(&src, at(8.0, 8), rule, None).unwrap();
        assert!(coarse(Upsample::Smooth).bits_eq(&coarse(Upsample::SmoothFromZero)));
    }

    #[test]
    fn an_enlarged_mask_stays_between_0_and_1() {
        let coarse = Region::on_grid(4.0, 0, 0, 8, 8);
        let fine = Region::on_grid(1.0, 0, 0, 32, 32);
        let edge = |kind| Field::from_fn(kind, coarse, |x, _, _| if x < 4 { 0.0 } else { 1.0 });
        let range = |f: &Field| f.min_max(0).unwrap();
        let height = adapt_field(&edge(FieldKind::Height), fine, Upsample::Smooth, None).unwrap();
        let (low, high) = range(&height);
        assert!(low < -0.01 && high > 1.01, "{low} {high}");
        let mask = edge(FieldKind::Mask);
        for rule in [Upsample::Smooth, Upsample::DeltaOf("mask")] {
            let up = adapt_field(&mask, fine, rule, None).unwrap();
            assert_eq!(range(&up), (0.0, 1.0), "{rule:?}");
            // values inside the range are those of the plain enlargement
            for (m, h) in up.data().iter().zip(height.data()) {
                assert_eq!(m.to_bits(), h.clamp(0.0, 1.0).to_bits());
            }
        }
        let input = Field::from_fn(
            FieldKind::Mask,
            fine,
            |x, _, _| if x < 15 { 0.0 } else { 1.0 },
        );
        let up = adapt_field(&mask, fine, Upsample::DeltaOf("mask"), Some(&input)).unwrap();
        assert_eq!(range(&up), (0.0, 1.0));
        let mut set = MaskSet::default();
        set.maps.insert("snow".into(), Arc::new(mask));
        let up = adapt_data(&Data::from(set), fine, Upsample::Smooth, None).unwrap();
        assert_eq!(range(&up.as_masks().unwrap().maps["snow"]), (0.0, 1.0));
    }

    #[test]
    fn delta_of_uses_the_input_and_falls_back() {
        // out_lo == down(in_hi) -> out_hi == in_hi
        let hi = ramp(1.0, 0, 8);
        let lo = downsample(&hi, 2).unwrap();
        let r = adapt_field(&lo, hi.region, Upsample::DeltaOf("h"), Some(&hi)).unwrap();
        for (a, b) in r.data().iter().zip(hi.data()) {
            assert!((a - b).abs() < 1e-4);
        }
        let s = adapt_field(&lo, hi.region, Upsample::DeltaOf("h"), None).unwrap();
        assert_eq!(s.region, hi.region);
    }

    #[test]
    fn box_down_aligned_and_cut() {
        let f = ramp(1.0, 0, 8);
        let b = box_down(&f, 2).unwrap();
        assert_eq!(b.region, Region::on_grid(2.0, 0, 0, 4, 4));
        assert!(box_down(&f, 1).unwrap().bits_eq(&f));
        let g = ramp(1.0, 1, 8); // x from 1..9 -> aligned 2..8
        let b = box_down(&g, 2).unwrap();
        assert_eq!(b.region.world_px(), [1, 0]);
        assert_eq!(b.region.w, 3);
        let tiny = ramp(1.0, 1, 1);
        assert!(box_down(&tiny, 2).is_err());
    }

    #[test]
    fn data_and_outputs() {
        static SPEC: NodeSpec = NodeSpec {
            outputs: &[
                OutputSpec::new("h", "H", PortKind::Height),
                OutputSpec::new("id", "Id", PortKind::Scalar).upsample(Upsample::Nearest),
            ],
            ..NodeSpec::new("t.a", "A", "t")
        };
        let c = Field::from_fn(
            FieldKind::Height,
            Region::on_grid(2.0, 0, 0, 4, 4),
            |x, _, _| x as f32,
        );
        let mut src = Outputs::new();
        src.insert("h".into(), Data::from(c.clone()));
        src.insert("id".into(), Data::from(c.clone()));
        src.insert("p".into(), Data::from(PathSet::default()));
        let mut ms = MaskSet::default();
        ms.maps.insert("snow".into(), Arc::new(c.clone()));
        src.insert("m".into(), Data::from(ms));
        let dst = Region::on_grid(1.0, 0, 0, 8, 8);
        let o = adapt_outputs(&SPEC, &src, dst, AdaptMode::ByRule, &BTreeMap::new()).unwrap();
        let id = o["id"].as_field().unwrap();
        assert_eq!(id.get(1, 0, 0), Some(0.0));
        assert_eq!(id.get(2, 0, 0), Some(1.0));
        assert_eq!(o["h"].as_field().unwrap().region, dst);
        assert!(o["p"].as_paths().is_some());
        assert_eq!(o["m"].as_masks().unwrap().maps["snow"].region, dst);
        let hi = ramp(1.0, 0, 8);
        let mut s2 = Outputs::new();
        s2.insert("h".into(), Data::from(hi));
        s2.insert("p".into(), Data::from(PathSet::default()));
        let d = adapt_outputs(
            &SPEC,
            &s2,
            Region::on_grid(2.0, 0, 0, 4, 4),
            AdaptMode::BoxDown(2),
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(d["h"].as_field().unwrap().region.px, 2.0);
        // a box result that is larger than dst is cropped
        let d = adapt_outputs(
            &SPEC,
            &s2,
            Region::on_grid(2.0, 1, 1, 2, 2),
            AdaptMode::BoxDown(2),
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(d["h"].as_field().unwrap().region.w, 2);
    }
}
