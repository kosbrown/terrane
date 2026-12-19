//! A CPU renderer for egui_kittest snapshots (K1 tests). It rasterises egui's tessellated
//! meshes with per-pixel-centre sampling, bilinear texture lookup and premultiplied-alpha
//! blending in gamma space (as egui's own renderers do). Deterministic on every machine and
//! needs no GPU, so the kit's snapshots run in the headless target without wgpu.

#![allow(clippy::needless_range_loop)]

use std::collections::HashMap;

use egui::epaint::{ClippedPrimitive, Primitive, Vertex};
use egui::{Color32, ColorImage, ImageData, TextureFilter, TextureId, TexturesDelta};
use egui_kittest::TestRenderer;
use image::RgbaImage;

/// The CPU renderer.
#[derive(Default)]
pub struct SoftRenderer {
    textures: HashMap<TextureId, (ColorImage, bool)>,
}

impl SoftRenderer {
    pub fn new() -> Self {
        Self::default()
    }
}

fn apply_delta(textures: &mut HashMap<TextureId, (ColorImage, bool)>, delta: &TexturesDelta) {
    for (id, ds) in &delta.set {
        for d in ds {
            apply_one(textures, *id, d);
        }
    }
    for id in &delta.free {
        textures.remove(id);
    }
}

fn apply_one(
    textures: &mut HashMap<TextureId, (ColorImage, bool)>,
    id: TextureId,
    d: &egui::epaint::ImageDelta,
) {
    {
        let id = &id;
        let ImageData::Color(img) = &d.image;
        let linear = d.options.magnification == TextureFilter::Linear;
        match d.pos {
            None => {
                textures.insert(*id, ((**img).clone(), linear));
            }
            Some([x0, y0]) => {
                if let Some((dst, _)) = textures.get_mut(id) {
                    let [dw, _] = dst.resolution();
                    let [w, h] = img.resolution();
                    let src = img.pixels();
                    let dp = dst.pixels_mut();
                    for y in 0..h {
                        for x in 0..w {
                            let di = (y0 + y) * dw + (x0 + x);
                            if let Some(p) = dp.get_mut(di) {
                                *p = src[y * w + x];
                            }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct F4([f32; 4]);

fn texel(img: &ColorImage, x: i64, y: i64) -> F4 {
    let [w, h] = img.resolution();
    let xi = x.clamp(0, w as i64 - 1) as usize;
    let yi = y.clamp(0, h as i64 - 1) as usize;
    let c = img.pixels()[yi * w + xi];
    F4([
        f32::from(c.r()) / 255.0,
        f32::from(c.g()) / 255.0,
        f32::from(c.b()) / 255.0,
        f32::from(c.a()) / 255.0,
    ])
}

fn sample(tex: Option<&(ColorImage, bool)>, u: f32, v: f32) -> F4 {
    let Some((img, linear)) = tex else {
        return F4([1.0; 4]);
    };
    let [w, h] = img.resolution();
    if w == 0 || h == 0 {
        return F4([1.0; 4]);
    }
    let fx = u * w as f32 - 0.5;
    let fy = v * h as f32 - 0.5;
    if !*linear {
        return texel(img, (fx + 0.5).floor() as i64, (fy + 0.5).floor() as i64);
    }
    let x0 = fx.floor();
    let y0 = fy.floor();
    let tx = fx - x0;
    let ty = fy - y0;
    let (x0, y0) = (x0 as i64, y0 as i64);
    let a = texel(img, x0, y0);
    let b = texel(img, x0 + 1, y0);
    let c = texel(img, x0, y0 + 1);
    let d = texel(img, x0 + 1, y0 + 1);
    let mut o = [0.0; 4];
    for i in 0..4 {
        let top = a.0[i] + (b.0[i] - a.0[i]) * tx;
        let bot = c.0[i] + (d.0[i] - c.0[i]) * tx;
        o[i] = top + (bot - top) * ty;
    }
    F4(o)
}

fn color(c: Color32) -> [f32; 4] {
    [
        f32::from(c.r()) / 255.0,
        f32::from(c.g()) / 255.0,
        f32::from(c.b()) / 255.0,
        f32::from(c.a()) / 255.0,
    ]
}

/// Rasterise one triangle into `fb` (premultiplied RGBA, f32) inside the clip rect.
#[allow(clippy::too_many_arguments)]
fn triangle(
    fb: &mut [[f32; 4]],
    w: usize,
    h: usize,
    clip: [f32; 4],
    v: [&Vertex; 3],
    ppp: f32,
    tex: Option<&(ColorImage, bool)>,
) {
    let p: Vec<(f32, f32)> = v.iter().map(|v| (v.pos.x * ppp, v.pos.y * ppp)).collect();
    let area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1);
    if area.abs() < 1e-12 {
        return;
    }
    let minx = p
        .iter()
        .map(|q| q.0)
        .fold(f32::MAX, f32::min)
        .max(clip[0])
        .max(0.0);
    let maxx = p
        .iter()
        .map(|q| q.0)
        .fold(f32::MIN, f32::max)
        .min(clip[2])
        .min(w as f32);
    let miny = p
        .iter()
        .map(|q| q.1)
        .fold(f32::MAX, f32::min)
        .max(clip[1])
        .max(0.0);
    let maxy = p
        .iter()
        .map(|q| q.1)
        .fold(f32::MIN, f32::max)
        .min(clip[3])
        .min(h as f32);
    if minx >= maxx || miny >= maxy {
        return;
    }
    let cols: Vec<[f32; 4]> = v.iter().map(|v| color(v.color)).collect();
    // Edge function with a top-left fill rule so shared edges are drawn once.
    let edge = |a: (f32, f32), b: (f32, f32), x: f32, y: f32| {
        (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0)
    };
    let sign = area.signum();
    let top_left = |a: (f32, f32), b: (f32, f32)| {
        let (dx, dy) = ((b.0 - a.0) * sign, (b.1 - a.1) * sign);
        (dy == 0.0 && dx < 0.0) || dy > 0.0
    };
    let edges = [(p[1], p[2]), (p[2], p[0]), (p[0], p[1])];
    let tl = [
        top_left(edges[0].0, edges[0].1),
        top_left(edges[1].0, edges[1].1),
        top_left(edges[2].0, edges[2].1),
    ];
    for yi in (miny.floor() as usize)..(maxy.ceil() as usize).min(h) {
        let py = yi as f32 + 0.5;
        if py < clip[1] || py >= clip[3] {
            continue;
        }
        for xi in (minx.floor() as usize)..(maxx.ceil() as usize).min(w) {
            let px = xi as f32 + 0.5;
            if px < clip[0] || px >= clip[2] {
                continue;
            }
            let mut wts = [0.0f32; 3];
            let mut inside = true;
            for k in 0..3 {
                let e = edge(edges[k].0, edges[k].1, px, py) * sign;
                if e < 0.0 || (e == 0.0 && !tl[k]) {
                    inside = false;
                    break;
                }
                wts[k] = e;
            }
            if !inside {
                continue;
            }
            let s = wts[0] + wts[1] + wts[2];
            let (b0, b1, b2) = (wts[0] / s, wts[1] / s, wts[2] / s);
            let u = b0 * v[0].uv.x + b1 * v[1].uv.x + b2 * v[2].uv.x;
            let vv = b0 * v[0].uv.y + b1 * v[1].uv.y + b2 * v[2].uv.y;
            let t = sample(tex, u, vv);
            let mut src = [0.0f32; 4];
            for i in 0..4 {
                let c = b0 * cols[0][i] + b1 * cols[1][i] + b2 * cols[2][i];
                src[i] = c * t.0[i];
            }
            let dst = &mut fb[yi * w + xi];
            let ia = 1.0 - src[3];
            for i in 0..4 {
                dst[i] = src[i] + dst[i] * ia;
            }
        }
    }
}

/// Render clipped primitives to an image of `size` pixels.
pub fn render_primitives(
    prims: &[ClippedPrimitive],
    textures: &HashMap<TextureId, (ColorImage, bool)>,
    size: [usize; 2],
    ppp: f32,
) -> RgbaImage {
    let [w, h] = size;
    let mut fb = vec![[0.0f32, 0.0, 0.0, 1.0]; w * h];
    for cp in prims {
        let Primitive::Mesh(mesh) = &cp.primitive else {
            continue;
        };
        let clip = [
            (cp.clip_rect.min.x * ppp).round(),
            (cp.clip_rect.min.y * ppp).round(),
            (cp.clip_rect.max.x * ppp).round(),
            (cp.clip_rect.max.y * ppp).round(),
        ];
        let tex = textures.get(&mesh.texture_id);
        for tri in mesh.indices.chunks_exact(3) {
            let (Some(a), Some(b), Some(c)) = (
                mesh.vertices.get(tri[0] as usize),
                mesh.vertices.get(tri[1] as usize),
                mesh.vertices.get(tri[2] as usize),
            ) else {
                continue;
            };
            triangle(&mut fb, w, h, clip, [a, b, c], ppp, tex);
        }
    }
    let mut out = RgbaImage::new(w as u32, h as u32);
    for (i, px) in out.pixels_mut().enumerate() {
        let c = fb[i];
        let to8 = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        *px = image::Rgba([to8(c[0]), to8(c[1]), to8(c[2]), 255]);
    }
    out
}

impl TestRenderer for SoftRenderer {
    fn handle_delta(&mut self, delta: &mut TexturesDelta) {
        apply_delta(&mut self.textures, delta);
        delta.clear();
    }

    fn render(
        &mut self,
        ctx: &egui::Context,
        output: &egui::FullOutput,
    ) -> Result<RgbaImage, String> {
        let mut delta = output.textures_delta.clone();
        apply_delta(&mut self.textures, &delta);
        delta.clear();
        let ppp = ctx.pixels_per_point();
        let size = ctx.content_rect().size() * ppp;
        let prims = ctx.tessellate(output.shapes.clone(), ppp);
        Ok(render_primitives(
            &prims,
            &self.textures,
            [size.x.round() as usize, size.y.round() as usize],
            ppp,
        ))
    }
}
