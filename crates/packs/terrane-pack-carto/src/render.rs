//! The raster Map Sheet: every pixel from its own 3 x 3 window (tile-safe), then the labels and
//! the sheet furniture drawn by distance to their strokes.
//!
//! Per pixel, in this order:
//! 1. **Base colour.** Below sea level (with "Sea" on): the style's sea colour by depth. Else the
//!    wired colour, or the style's land tint by height over the world height range (from sea
//!    level up), mixed over the paper. Hypsometric steps the tint in bands between contours.
//! 2. **Water**: the water mask blends in the water colour.
//! 3. **Hillshade** (land only): three lights 60 degrees apart around the light azimuth, at 45
//!    degrees elevation, weights 1/4, 1/2, 1/4 (Lambert, Horn normal with the exaggeration).
//!    Flat ground keeps its colour; lit slopes get lighter, slopes in shade darker.
//! 4. **Grid** lines every grid spacing metres from the world origin.
//! 5. **Raster contours.** The distance to the nearest contour is `|h - level| / |grad h|`
//!    (pixels); the line is drawn with one pixel of anti-aliasing. Plain contours fade out where
//!    they come closer than three line widths; index contours are twice as wide and fade out
//!    later. Under the sea they are depth lines.
//! 6. **Coastline** (sea level) and **water edge** (water mask 0.5) the same way.
//! 7. Contours stop under a label (a box around its text).
//!
//! Then the labels (text with a paper halo) and the scale bar and north arrow. Every step reads
//! only the pixel's window, the label list (from the whole-world context field) and the world,
//! so tiles equal the whole bit for bit.

use crate::glyphs;
use crate::sheet::{Label, Settings, Shape, Sheet, grid_spacing};
use terrane_color::topographic as topo;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::ops::{fmath, gradient, par};
use terrane_core::region::{DRect, Region};

/// Text stroke width, times the text size.
pub const TEXT_STROKE: f64 = 0.13;
/// Text halo (paper) on each side of the stroke, times the text size.
pub const TEXT_HALO: f64 = 0.22;
/// Smallest line width drawn, pixels.
pub const MIN_LINE_PX: f64 = 0.6;
/// Text smaller than this (pixels) is not drawn.
pub const MIN_TEXT_PX: f64 = 4.0;

/// Inputs of one render.
pub struct Inputs<'a> {
    /// Height on the region grown by one pixel (or more).
    pub height: &'a Field,
    /// Wired colour on the region (or more).
    pub tint: Option<&'a Field>,
    /// Water mask on the region grown by one pixel (or more).
    pub water: Option<&'a Field>,
}

/// One light of the multi-direction hillshade: unit vector towards the light and weight.
fn lights(azimuth_deg: f64) -> [([f32; 3], f32); 3] {
    let el = fmath::to_radians64(45.0);
    let (se, ce) = fmath::sin_cos64(el);
    let l = |off: f64, w: f32| {
        let (sa, ca) = fmath::sin_cos64(fmath::to_radians64(azimuth_deg + off));
        ([(sa * ce) as f32, (ca * ce) as f32, se as f32], w)
    };
    [l(-60.0, 0.25), l(0.0, 0.5), l(60.0, 0.25)]
}

/// Relative brightness of a slope with gradient `(gx, gy)` (1 on flat ground).
pub fn shade(gx: f32, gy: f32, exaggeration: f32, ls: &[([f32; 3], f32); 3]) -> f32 {
    let (nx, ny, nz) = (-gx * exaggeration, -gy * exaggeration, 1.0f32);
    let n = (nx * nx + ny * ny + nz * nz).sqrt();
    if !(n.is_finite() && n > 0.0) {
        return 1.0;
    }
    let mut s = 0.0;
    for (l, w) in ls {
        let d = (nx * l[0] + ny * l[1] + nz * l[2]) / n;
        s += w * d.max(0.0);
    }
    s / ls[0].0[2]
}

/// Anti-aliased coverage of a line of width `w` px at distance `d` px.
#[inline]
fn line_cov(d: f32, w: f32) -> f32 {
    (0.5 * w + 0.5 - d).clamp(0.0, 1.0)
}

#[inline]
fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// A Field cropped to `r` (a view when it is already `r`).
fn on(f: &Field, r: &Region) -> Result<Field, NodeError> {
    if f.region == *r {
        Ok(f.clone())
    } else {
        f.crop(r)
    }
}

/// Renders the sheet on `r`. `cancel` is polled once per band.
pub fn render(
    r: Region,
    s: &Settings,
    sheet: &Sheet,
    inp: &Inputs,
    labels: &[Label],
    furniture: &[Shape],
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Field, NodeError> {
    let px = r.px;
    let px_per_unit = sheet.unit / px;
    let h_one = single(inp.height);
    let grad = gradient::gradient(&h_one, r)?;
    let hc = on(&h_one, &r)?;
    let tint = match inp.tint {
        Some(t) => Some(on(t, &r)?),
        None => None,
    };
    let (water, wgrad) = match inp.water {
        Some(w) => {
            let w1 = single(w);
            (Some(on(&w1, &r)?), Some(gradient::gradient(&w1, r)?))
        }
        None => (None, None),
    };
    let gap = label_gaps(r, labels);
    let st = &s.style;
    let ls = lights(s.light_azimuth);
    let lw = (s.line_width * px_per_unit).max(MIN_LINE_PX) as f32;
    let interval = s.interval as f32;
    let n_index = s.index_every as i64;
    let jstep = s.index_interval() as f32;
    let sea_level = sheet.sea_level as f32;
    let (lo, hi) = sheet.height_range;
    let land_lo = if s.sea { lo.max(sheet.sea_level) } else { lo } as f32;
    let land_span = ((hi as f32) - land_lo).max(1e-6);
    let depth_span = topo::depth_span(sea_level, lo as f32, interval).max(1e-6);
    let has_sea = s.sea && (lo as f32) < sea_level;
    let gsp = grid_spacing(s, sheet);
    let relief = s.hillshade * st.relief;
    let w = r.w as usize;
    let mut out = Field::with_channels(FieldKind::Color, r, 4).with_unit(Unit::None);
    par::for_rows_mut(&mut out, |rows, band| {
        if cancel() {
            return;
        }
        for (k, o) in band.chunks_exact_mut(4).enumerate() {
            let i = rows.start as usize * w + k;
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            let h = hc.data()[i];
            let (gx, gy) = (grad.data()[2 * i], grad.data()[2 * i + 1]);
            if !h.is_finite() {
                o[..3].copy_from_slice(&st.paper);
                o[3] = 1.0;
                continue;
            }
            let sea = s.sea && h < sea_level;
            // 1. base
            let mut c = if sea {
                let c = st.sea.sample((sea_level - h) / depth_span);
                [c.r, c.g, c.b]
            } else if let Some(t) = &tint {
                let d = &t.data()[i * t.channels.max(1) as usize..];
                let v = |j: usize| {
                    let v = d.get(j).copied().unwrap_or(0.0);
                    if v.is_finite() {
                        v.clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                };
                [v(0), v(1), v(2)]
            } else {
                let t = if st.stepped {
                    let band = ((h - land_lo) / interval).floor();
                    ((band + 0.5) * interval) / land_span
                } else {
                    (h - land_lo) / land_span
                };
                let c = st.land.sample(t);
                mix(st.paper, [c.r, c.g, c.b], st.tint_mix)
            };
            // 2. water
            let wa = water
                .as_ref()
                .map(|f| {
                    let v = f.data()[i];
                    if v.is_finite() {
                        v.clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                })
                .unwrap_or(0.0);
            c = mix(c, st.water, wa);
            // 3. hillshade
            if !sea && relief > 0.0 {
                let m = 1.0 + relief * (shade(gx, gy, s.exaggeration, &ls) - 1.0) * (1.0 - wa);
                let m = m.max(0.0);
                c = [c[0] * m, c[1] * m, c[2] * m];
            }
            let p = r.pixel_center(x, y);
            // 4. grid
            if s.grid && gsp > 0.0 {
                let dx = (p.x - (p.x / gsp).round() * gsp).abs() / px;
                let dy = (p.y - (p.y / gsp).round() * gsp).abs() / px;
                let cov = line_cov(dx.min(dy) as f32, (0.6 * lw).max(1.0));
                c = mix(c, st.grid, cov * st.grid_alpha);
            }
            let keep = 1.0 - gap[i];
            let gl = (gx * gx + gy * gy).sqrt() * px as f32;
            // 5. contours
            if s.contours && gl > 0.0 && gl.is_finite() && keep > 0.0 {
                let spacing = interval / gl;
                let k = (h / interval).round();
                let is_index = n_index > 0 && (k as i64).rem_euclid(n_index) == 0;
                let under = |level: f32| s.sea && level < sea_level;
                if !is_index {
                    let level = k * interval;
                    let d = (h - level).abs() / gl;
                    let fade = fmath::smoothstep(1.5 * lw, 3.0 * lw, spacing);
                    let (col, a) = if under(level) {
                        (st.depth, topo::DEPTH_CONTOUR_ALPHA)
                    } else {
                        (st.contour, st.contour_alpha)
                    };
                    c = mix(c, col, line_cov(d, lw) * fade * a * keep);
                }
                if n_index > 0 {
                    let kj = (h / jstep).round();
                    let level = kj * jstep;
                    let d = (h - level).abs() / gl;
                    let iw = 2.0 * lw;
                    let fade = fmath::smoothstep(1.2 * iw, 2.5 * iw, jstep / gl);
                    let (col, a) = if under(level) {
                        (st.depth, 1.0)
                    } else {
                        (st.index, st.index_alpha)
                    };
                    c = mix(c, col, line_cov(d, iw) * fade * a * keep);
                }
            }
            // 6. coast and water edge
            if has_sea && gl > 0.0 && gl.is_finite() {
                let d = (h - sea_level).abs() / gl;
                c = mix(c, st.coast, line_cov(d, 1.5 * lw) * keep);
            }
            if let (Some(wf), Some(wg)) = (&water, &wgrad) {
                let v = wf.data()[i];
                let (ax, ay) = (wg.data()[2 * i], wg.data()[2 * i + 1]);
                let g = (ax * ax + ay * ay).sqrt() * px as f32;
                if v.is_finite() && g > 0.0 && g.is_finite() {
                    let d = (v - 0.5).abs() / g;
                    c = mix(c, st.water_line, line_cov(d, lw) * keep);
                }
            }
            for (j, v) in c.iter().enumerate() {
                o[j] = if v.is_finite() {
                    v.clamp(0.0, 1.0)
                } else {
                    0.0
                };
            }
            o[3] = 1.0;
        }
    });
    if cancel() {
        return Err(NodeError::Cancelled);
    }
    // Labels: halo, then text.
    for l in labels {
        let size_px = l.size / px;
        if size_px < MIN_TEXT_PX {
            continue;
        }
        let (segs, width) = glyphs::layout(&l.text);
        let segs = place_segments(&segs, width, l.pos, l.dir, l.size);
        let sw = (TEXT_STROKE * l.size).max(px);
        draw_segments(
            &mut out,
            &segs,
            sw + 2.0 * TEXT_HALO * l.size,
            st.paper,
            0.8,
        );
        draw_segments(&mut out, &segs, sw, st.text, 1.0);
    }
    if cancel() {
        return Err(NodeError::Cancelled);
    }
    for sh in furniture {
        draw_shape(&mut out, sh, s);
    }
    Ok(out)
}

/// Channel 0 of a field (heights and masks have one channel already).
fn single(f: &Field) -> Field {
    if f.channels <= 1 {
        return f.clone();
    }
    let ch = f.channels as usize;
    let mut o = Field::new(f.kind, f.region);
    for (d, s) in o.data_mut().iter_mut().zip(f.data().chunks_exact(ch)) {
        *d = s[0];
    }
    o
}

/// The label boxes as a coverage per pixel of `r` (contours stop there).
fn label_gaps(r: Region, labels: &[Label]) -> Vec<f32> {
    let mut gap = vec![0.0f32; r.pixel_count() as usize];
    let px = r.px;
    for l in labels {
        if l.size / px < MIN_TEXT_PX {
            continue;
        }
        let hl = l.half_len() + 0.35 * l.size;
        let hh = 0.5 * l.size + 0.35 * l.size;
        let ext = hl + hh;
        let b = DRect::new(
            glam::DVec2::new(l.pos[0] - ext, l.pos[1] - ext),
            glam::DVec2::new(l.pos[0] + ext, l.pos[1] + ext),
        );
        let Some((x0, y0, x1, y1)) = pixel_span(&r, &b) else {
            continue;
        };
        let n = [-l.dir[1], l.dir[0]];
        for y in y0..y1 {
            for x in x0..x1 {
                let p = r.pixel_center(x, y);
                let d = [p.x - l.pos[0], p.y - l.pos[1]];
                let u = (d[0] * l.dir[0] + d[1] * l.dir[1]).abs();
                let v = (d[0] * n[0] + d[1] * n[1]).abs();
                let inside = ((hl - u).min(hh - v) / px + 0.5).clamp(0.0, 1.0) as f32;
                let i = (y as u32 * r.w + x as u32) as usize;
                gap[i] = gap[i].max(inside);
            }
        }
    }
    gap
}

/// The pixel rectangle `[x0, x1) x [y0, y1)` of `r` that `b` touches.
fn pixel_span(r: &Region, b: &DRect) -> Option<(i64, i64, i64, i64)> {
    let x0 = ((b.min.x - r.origin.x) / r.px).floor().max(0.0);
    let y0 = ((b.min.y - r.origin.y) / r.px).floor().max(0.0);
    let x1 = ((b.max.x - r.origin.x) / r.px).ceil().min(r.w as f64);
    let y1 = ((b.max.y - r.origin.y) / r.px).ceil().min(r.h as f64);
    (x0 < x1 && y0 < y1 && x1.is_finite() && y1.is_finite())
        .then_some((x0 as i64, y0 as i64, x1 as i64, y1 as i64))
}

/// Glyph segments (glyph units) placed in the world: centred on `pos`, along `dir`, `size`
/// metres tall.
pub fn place_segments(
    segs: &[[f64; 4]],
    width: f64,
    pos: [f64; 2],
    dir: [f64; 2],
    size: f64,
) -> Vec<[f64; 4]> {
    let n = [-dir[1], dir[0]];
    let tf = |u: f64, v: f64| {
        let (a, b) = ((u - 0.5 * width) * size, (v - 0.5) * size);
        [
            pos[0] + a * dir[0] + b * n[0],
            pos[1] + a * dir[1] + b * n[1],
        ]
    };
    segs.iter()
        .map(|s| {
            let p = tf(s[0], s[1]);
            let q = tf(s[2], s[3]);
            [p[0], p[1], q[0], q[1]]
        })
        .collect()
}

fn seg_dist(p: [f64; 2], s: &[f64; 4]) -> f64 {
    crate::contour::seg_dist(p, [s[0], s[1]], [s[2], s[3]])
}

/// Draws world segments `width` metres wide in `col` with opacity `alpha`.
fn draw_segments(out: &mut Field, segs: &[[f64; 4]], width: f64, col: [f32; 3], alpha: f32) {
    if segs.is_empty() {
        return;
    }
    let r = out.region;
    let hw = 0.5 * width;
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for s in segs {
        lo = [lo[0].min(s[0]).min(s[2]), lo[1].min(s[1]).min(s[3])];
        hi = [hi[0].max(s[0]).max(s[2]), hi[1].max(s[1]).max(s[3])];
    }
    let m = hw + r.px;
    let b = DRect::new(
        glam::DVec2::new(lo[0] - m, lo[1] - m),
        glam::DVec2::new(hi[0] + m, hi[1] + m),
    );
    let Some((x0, y0, x1, y1)) = pixel_span(&r, &b) else {
        return;
    };
    let wpx = (width / r.px) as f32;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = r.pixel_center(x, y);
            let mut d = f64::INFINITY;
            for s in segs {
                d = d.min(seg_dist([p.x, p.y], s));
            }
            let cov = line_cov((d / r.px) as f32, wpx);
            if cov > 0.0 {
                blend(out, x, y, col, cov * alpha);
            }
        }
    }
}

fn blend(out: &mut Field, x: i64, y: i64, col: [f32; 3], a: f32) {
    let i = out.index(x as u32, y as u32);
    let d = out.data_mut();
    for k in 0..3 {
        d[i + k] += (col[k] - d[i + k]) * a;
    }
}

/// Draws one furniture shape.
fn draw_shape(out: &mut Field, sh: &Shape, s: &Settings) {
    let r = out.region;
    match sh {
        Shape::Fill { poly, ink, alpha } => {
            if poly.len() < 3 {
                return;
            }
            let Some((x0, y0, x1, y1)) = pixel_span(&r, &sh.bounds(r.px)) else {
                return;
            };
            // Signed area: orientation of the edges.
            let mut area = 0.0;
            for k in 0..poly.len() {
                let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
                area += a[0] * b[1] - b[0] * a[1];
            }
            let sign = if area >= 0.0 { 1.0 } else { -1.0 };
            let col = ink.rgb(&s.style);
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = r.pixel_center(x, y);
                    let mut inside = f64::INFINITY;
                    for k in 0..poly.len() {
                        let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
                        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
                        let l = (ex * ex + ey * ey).sqrt();
                        if l > 0.0 {
                            let d = sign * (ex * (p.y - a[1]) - ey * (p.x - a[0])) / l;
                            inside = inside.min(d);
                        }
                    }
                    let cov = (inside / r.px + 0.5).clamp(0.0, 1.0) as f32;
                    if cov > 0.0 {
                        blend(out, x, y, col, cov * alpha);
                    }
                }
            }
        }
        Shape::Stroke {
            pts,
            width,
            ink,
            closed,
        } => {
            let mut segs: Vec<[f64; 4]> = pts
                .windows(2)
                .map(|w| [w[0][0], w[0][1], w[1][0], w[1][1]])
                .collect();
            if *closed && pts.len() > 2 {
                let (a, b) = (pts[pts.len() - 1], pts[0]);
                segs.push([a[0], a[1], b[0], b[1]]);
            }
            draw_segments(out, &segs, width.max(r.px), ink.rgb(&s.style), 1.0);
        }
        Shape::Text {
            text,
            pos,
            size,
            ink,
        } => {
            if size / r.px < MIN_TEXT_PX {
                return;
            }
            let (segs, width) = glyphs::layout(text);
            let segs = place_segments(&segs, width, *pos, [1.0, 0.0], *size);
            draw_segments(
                out,
                &segs,
                (TEXT_STROKE * size).max(r.px),
                ink.rgb(&s.style),
                1.0,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_ground_keeps_its_colour_and_slopes_shade() {
        let ls = lights(315.0);
        assert!((shade(0.0, 0.0, 2.0, &ls) - 1.0).abs() < 1e-6);
        // Ground falling towards the north-west faces the light: brighter.
        let towards = shade(0.5, -0.5, 1.0, &ls);
        let away = shade(-0.5, 0.5, 1.0, &ls);
        assert!(towards > 1.0 && away < 1.0, "{towards} {away}");
        assert_eq!(shade(f32::NAN, 0.0, 1.0, &ls), 1.0);
    }

    #[test]
    fn line_coverage_is_one_pixel_soft() {
        assert_eq!(line_cov(0.0, 1.0), 1.0);
        assert_eq!(line_cov(1.0, 1.0), 0.0);
        assert!((line_cov(0.5, 1.0) - 0.5).abs() < 1e-6);
        assert_eq!(line_cov(1.0, 4.0), 1.0);
        assert_eq!(line_cov(3.0, 4.0), 0.0);
    }

    #[test]
    fn placed_segments_follow_the_direction() {
        let (segs, w) = glyphs::layout("1");
        let p = place_segments(&segs, w, [100.0, 50.0], [0.0, 1.0], 10.0);
        // Text running north: glyph "up" points west.
        let s0 = segs[2]; // the foot of the 1, at the baseline
        let q0 = p[2];
        assert!((q0[0] - (100.0 + 5.0)).abs() < 1e-9, "{s0:?} {q0:?}");
    }
}
