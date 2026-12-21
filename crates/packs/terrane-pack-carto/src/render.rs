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
use crate::sheet::{
    COAST_WIDTH, GRID_WIDTH, INDEX_WIDTH, Label, Settings, Shape, Sheet, grid_spacing,
};
use crate::style::Style;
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
    let painter = Painter::new(r, s, sheet, inp, labels)?;
    let w = r.w as usize;
    let mut out = Field::with_channels(FieldKind::Color, r, 4).with_unit(Unit::None);
    par::for_rows_mut(&mut out, |rows, band| {
        if cancel() {
            return;
        }
        for (k, o) in band.chunks_exact_mut(4).enumerate() {
            let i = rows.start as usize * w + k;
            o.copy_from_slice(&painter.pixel(i, (i % w) as i64, (i / w) as i64));
        }
    });
    if cancel() {
        return Err(NodeError::Cancelled);
    }
    draw_labels(&mut out, labels, &s.style);
    if cancel() {
        return Err(NodeError::Cancelled);
    }
    for sh in furniture {
        draw_shape(&mut out, sh, s);
    }
    Ok(out)
}

/// Everything a pixel of the sheet reads: its inputs on the region and the style values worked
/// out once per render.
struct Painter<'a> {
    r: Region,
    s: &'a Settings,
    st: &'a Style,
    /// Height (channel 0) on the region.
    height: Field,
    /// Height gradient on the region, two channels.
    grad: Field,
    tint: Option<Field>,
    water: Option<Field>,
    /// Water mask gradient on the region, two channels.
    water_grad: Option<Field>,
    /// Label box coverage per pixel (contours stop there).
    gap: Vec<f32>,
    lights: [([f32; 3], f32); 3],
    /// Contour line width, pixels.
    lw: f32,
    interval: f32,
    /// Every n-th contour is an index contour (0: none).
    n_index: i64,
    /// Index contour interval, metres.
    index_interval: f32,
    sea_level: f32,
    /// Lowest land height of the tint, and the height span of the tint.
    land_lo: f32,
    land_span: f32,
    /// Depth span of the sea colour.
    depth_span: f32,
    has_sea: bool,
    /// Grid spacing, metres.
    grid_spacing: f64,
    /// Hillshade strength (setting times style).
    relief: f32,
}

impl<'a> Painter<'a> {
    fn new(
        r: Region,
        s: &'a Settings,
        sheet: &Sheet,
        inp: &Inputs,
        labels: &[Label],
    ) -> Result<Self, NodeError> {
        let px_per_unit = sheet.unit / r.px;
        let h_one = single(inp.height);
        let grad = gradient::gradient(&h_one, r)?;
        let height = on(&h_one, &r)?;
        let tint = match inp.tint {
            Some(t) => Some(on(t, &r)?),
            None => None,
        };
        let (water, water_grad) = match inp.water {
            Some(w) => {
                let w1 = single(w);
                (Some(on(&w1, &r)?), Some(gradient::gradient(&w1, r)?))
            }
            None => (None, None),
        };
        let interval = s.interval as f32;
        let sea_level = sheet.sea_level as f32;
        let (lo, hi) = sheet.height_range;
        let land_lo = if s.sea { lo.max(sheet.sea_level) } else { lo } as f32;
        Ok(Painter {
            r,
            s,
            st: &s.style,
            height,
            grad,
            tint,
            water,
            water_grad,
            gap: label_gaps(r, labels),
            lights: lights(s.light_azimuth),
            lw: (s.line_width * px_per_unit).max(MIN_LINE_PX) as f32,
            interval,
            n_index: s.index_every as i64,
            index_interval: s.index_interval() as f32,
            sea_level,
            land_lo,
            land_span: ((hi as f32) - land_lo).max(1e-6),
            depth_span: topo::depth_span(sea_level, lo as f32, interval).max(1e-6),
            has_sea: s.sea && (lo as f32) < sea_level,
            grid_spacing: grid_spacing(s, sheet),
            relief: s.hillshade * s.style.relief,
        })
    }

    /// The colour of pixel `i` at `(x, y)`: the steps of the module doc in order.
    fn pixel(&self, i: usize, x: i64, y: i64) -> [f32; 4] {
        let (s, st) = (self.s, self.st);
        let h = self.height.data()[i];
        if !h.is_finite() {
            return [st.paper[0], st.paper[1], st.paper[2], 1.0];
        }
        let (gx, gy) = (self.grad.data()[2 * i], self.grad.data()[2 * i + 1]);
        let sea = s.sea && h < self.sea_level;
        let mut c = self.base_colour(i, h, sea);
        let wa = self.water_cover(i);
        c = mix(c, st.water, wa);
        if !sea && self.relief > 0.0 {
            c = self.apply_hillshade(c, gx, gy, wa);
        }
        if s.grid && self.grid_spacing > 0.0 {
            c = mix(c, st.grid, self.grid_coverage(x, y) * st.grid_alpha);
        }
        let keep = 1.0 - self.gap[i];
        let gl = (gx * gx + gy * gy).sqrt() * self.r.px as f32;
        if s.contours && gl > 0.0 && gl.is_finite() && keep > 0.0 {
            c = self.contour_lines(c, h, gl, keep);
        }
        c = self.coast_and_water_edge(c, i, h, gl, keep);
        [unit01(c[0]), unit01(c[1]), unit01(c[2]), 1.0]
    }

    /// Step 1: sea colour by depth, the wired colour, or the land tint by height over paper.
    fn base_colour(&self, i: usize, h: f32, sea: bool) -> [f32; 3] {
        let st = self.st;
        if sea {
            let c = st.sea.sample((self.sea_level - h) / self.depth_span);
            return [c.r, c.g, c.b];
        }
        if let Some(t) = &self.tint {
            let d = &t.data()[i * t.channels.max(1) as usize..];
            let v = |j: usize| unit01(d.get(j).copied().unwrap_or(0.0));
            return [v(0), v(1), v(2)];
        }
        let (interval, land_lo, land_span) = (self.interval, self.land_lo, self.land_span);
        let t = if st.stepped {
            let band = ((h - land_lo) / interval).floor();
            ((band + 0.5) * interval) / land_span
        } else {
            (h - land_lo) / land_span
        };
        let c = st.land.sample(t);
        mix(st.paper, [c.r, c.g, c.b], st.tint_mix)
    }

    /// Step 2: the water mask at pixel `i` (0 without one).
    fn water_cover(&self, i: usize) -> f32 {
        self.water
            .as_ref()
            .map(|f| unit01(f.data()[i]))
            .unwrap_or(0.0)
    }

    /// Step 3: the hillshade, weaker under water cover `wa`.
    fn apply_hillshade(&self, c: [f32; 3], gx: f32, gy: f32, wa: f32) -> [f32; 3] {
        let lit = shade(gx, gy, self.s.exaggeration, &self.lights);
        let m = 1.0 + self.relief * (lit - 1.0) * (1.0 - wa);
        let m = m.max(0.0);
        [c[0] * m, c[1] * m, c[2] * m]
    }

    /// Step 4: coverage of the grid lines at pixel `(x, y)`.
    fn grid_coverage(&self, x: i64, y: i64) -> f32 {
        let (gsp, px) = (self.grid_spacing, self.r.px);
        let p = self.r.pixel_center(x, y);
        let dx = (p.x - (p.x / gsp).round() * gsp).abs() / px;
        let dy = (p.y - (p.y / gsp).round() * gsp).abs() / px;
        line_cov(dx.min(dy) as f32, (GRID_WIDTH as f32 * self.lw).max(1.0))
    }

    /// Step 5: plain and index contours (depth lines under the sea) at height `h`, where the
    /// gradient is `gl` metres per pixel; `keep` is 0 under a label.
    fn contour_lines(&self, mut c: [f32; 3], h: f32, gl: f32, keep: f32) -> [f32; 3] {
        let (s, st, lw) = (self.s, self.st, self.lw);
        let (interval, n_index, jstep) = (self.interval, self.n_index, self.index_interval);
        let spacing = interval / gl;
        let k = (h / interval).round();
        let is_index = n_index > 0 && (k as i64).rem_euclid(n_index) == 0;
        let under = |level: f32| s.sea && level < self.sea_level;
        if !is_index {
            let level = k * interval;
            let d = (h - level).abs() / gl;
            // Plain contours fade out where they come closer than three line widths.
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
            let iw = INDEX_WIDTH as f32 * lw;
            let fade = fmath::smoothstep(1.2 * iw, 2.5 * iw, jstep / gl);
            let (col, a) = if under(level) {
                (st.depth, 1.0)
            } else {
                (st.index, st.index_alpha)
            };
            c = mix(c, col, line_cov(d, iw) * fade * a * keep);
        }
        c
    }

    /// Step 6: the coastline (sea level) and the water edge (water mask 0.5).
    fn coast_and_water_edge(
        &self,
        mut c: [f32; 3],
        i: usize,
        h: f32,
        gl: f32,
        keep: f32,
    ) -> [f32; 3] {
        let (st, lw) = (self.st, self.lw);
        if self.has_sea && gl > 0.0 && gl.is_finite() {
            let d = (h - self.sea_level).abs() / gl;
            c = mix(c, st.coast, line_cov(d, COAST_WIDTH as f32 * lw) * keep);
        }
        if let (Some(wf), Some(wg)) = (&self.water, &self.water_grad) {
            let v = wf.data()[i];
            let (ax, ay) = (wg.data()[2 * i], wg.data()[2 * i + 1]);
            let g = (ax * ax + ay * ay).sqrt() * self.r.px as f32;
            if v.is_finite() && g > 0.0 && g.is_finite() {
                let d = (v - 0.5).abs() / g;
                c = mix(c, st.water_line, line_cov(d, lw) * keep);
            }
        }
        c
    }
}

/// A finite value clamped to `0..1`; 0 for NaN and infinities.
#[inline]
fn unit01(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Draws the labels: a paper halo, then the text.
fn draw_labels(out: &mut Field, labels: &[Label], st: &Style) {
    let px = out.region.px;
    for l in labels {
        let size_px = l.size / px;
        if size_px < MIN_TEXT_PX {
            continue;
        }
        let (segs, width) = glyphs::layout(&l.text);
        let segs = place_segments(&segs, width, l.pos, l.dir, l.size);
        let sw = (TEXT_STROKE * l.size).max(px);
        draw_segments(out, &segs, sw + 2.0 * TEXT_HALO * l.size, st.paper, 0.8);
        draw_segments(out, &segs, sw, st.text, 1.0);
    }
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
