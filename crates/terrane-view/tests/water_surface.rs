//! The water surface of a raised sea is flat (plan 2.7 water): the water pass writes its
//! surface height with the test probe (`DisplaySettings::water_probe`), and every sea pixel of a
//! low perspective view with several LOD rings must be at the sea level, at exaggeration 1 and 3,
//! after the sea level changes and from other cameras. A lake keeps its own level. A narrow
//! river in a valley stays visible far from the camera.
//!
//! Run with `tools/agent-env.sh <id> app -- cargo test -p terrane-view --test water_surface --
//! --test-threads=1`. `TERRANE_SEA_FLAT_DIR=<dir>` writes each view (`<name>.png`) and a map of
//! the surface error (`<name>-error.png`) and prints the error statistics.

mod common;

use std::path::PathBuf;

use glam::DVec3;
use terrane_core::field::{Field, FieldKind};
use terrane_core::region::Region;
use terrane_testkit::fixtures::{Terrain, terrain};
use terrane_testkit::images::encode_png;
use terrane_view::camera::{Camera, Projection};
use terrane_view::modes::DisplaySettings;
use terrane_view::renderer::{Caps, OffscreenTarget, ViewRenderer, ViewSettings};
use terrane_view::water::{WaterInput, WaterProbe, probe_height};

use common::{Gpu, gpu, light_maps, sun, world};

/// The probe needs a target without sRGB encoding by the hardware.
const PROBE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Image size of the views.
const VIEW_SIZE: [u32; 2] = [640, 400];
/// Pixels of the test terrain per side (16 m each): fine enough for several LOD rings.
const TERRAIN_PX: u32 = 1024;
/// Sea level as a fraction of the height range: a raised sea that fills the valleys.
const SEA_FRACTION: f32 = 0.5;
/// Largest allowed surface error as a fraction of the height range: a few f32 steps of the
/// level (the rasteriser interpolates the height of each pixel).
const FLAT_TOLERANCE: f32 = 1e-6;
/// Colour of the error map at the largest shown error (metres); larger errors clip.
const ERROR_MAP_FULL_SCALE_M: f32 = 20.0;

/// The test scene: a renderer with the terrain and its sea.
struct SeaScene {
    renderer: ViewRenderer,
    /// Drawn sea level (metres times the exaggeration).
    level: f32,
    /// Drawn height range.
    range: f32,
    /// A point of the coast near the world centre (local metres, at the drawn level).
    coast: DVec3,
}

/// A Rolling terrain with a sea at [`SEA_FRACTION`] of its range, heights and depths times
/// `exaggeration`, as the app uploads them.
fn sea_scene(g: &Gpu, exaggeration: f32) -> SeaScene {
    let caps = Caps {
        msaa: 1,
        ..Caps::hardware().with_page_px(256)
    };
    let mut r = ViewRenderer::new(&g.device, &g.queue, PROBE_FORMAT, caps);
    r.set_lighting(terrane_view::lighting::SkyLighting::new(
        sun(),
        terrane_light::sky::Atmosphere::default(),
    ));
    let region = Region::on_grid(16.0, 0, 0, TERRAIN_PX, TERRAIN_PX);
    let ground = terrain(Terrain::Rolling, 3, &world(), region);
    let (lo, hi) = ground.min_max(0).expect("range");
    let level = lo + SEA_FRACTION * (hi - lo);
    let scaled = |f: &Field| {
        let mut o = Field::new(FieldKind::Height, f.region);
        for (d, s) in o.data_mut().iter_mut().zip(f.data()) {
            *d = s * exaggeration;
        }
        o
    };
    let mut depth = Field::new(FieldKind::Height, region);
    for (d, h) in depth.data_mut().iter_mut().zip(ground.data()) {
        *d = (level - h).max(0.0);
    }
    let drawn_ground = scaled(&ground);
    r.set_terrain_field(&drawn_ground).expect("terrain");
    let coarse = common::height(Terrain::Rolling);
    let (ao, lit) = light_maps(&coarse, sun());
    r.set_light_maps(Some(&ao), Some(&lit));
    r.set_water(Some(WaterInput::new(&scaled(&depth), &drawn_ground)));
    SeaScene {
        renderer: r,
        level: level * exaggeration,
        range: (hi - lo) * exaggeration,
        coast: coast_near_centre(&ground, level, exaggeration),
    }
}

/// The first pixel east of the centre on the centre row where the ground rises above `level`.
fn coast_near_centre(ground: &Field, level: f32, exaggeration: f32) -> DVec3 {
    let (w, y) = (ground.region.w, ground.region.h / 2);
    let wet = |x: u32| ground.data()[(y * w + x) as usize] < level;
    let x = (w / 2..w - 1)
        .find(|x| wet(*x) != wet(x + 1))
        .expect("a coast on the centre row");
    let p = ground.region.pixel_center(i64::from(x), i64::from(y));
    DVec3::new(p.x, p.y, f64::from(level * exaggeration))
}

/// A low perspective view from the south-west: the near shore large, far LOD rings to the
/// horizon.
fn low_oblique(r: &ViewRenderer) -> Camera {
    let mut c = Camera::isometric(r.scene_bounds(), aspect());
    c.projection = Projection::Perspective;
    c.azimuth_deg = 35.0;
    c.elevation_deg = 18.0;
    c.frame(r.scene_bounds(), aspect());
    c.distance *= 0.45;
    c
}

/// A close view of the coast point `coast`.
fn coast_close_up(r: &ViewRenderer, coast: DVec3) -> Camera {
    let mut c = low_oblique(r);
    c.pivot = coast;
    c.elevation_deg = 30.0;
    c.distance = 1500.0;
    c
}

fn aspect() -> f64 {
    f64::from(VIEW_SIZE[0]) / f64::from(VIEW_SIZE[1])
}

fn render(g: &Gpu, r: &mut ViewRenderer, cam: &Camera, s: &ViewSettings) -> Vec<u8> {
    let t = OffscreenTarget::new(&g.device, PROBE_FORMAT, VIEW_SIZE);
    r.render(cam, s, &t.view, t.size);
    t.read_rgba8(&g.device, &g.queue).expect("readback")
}

fn settings(water: bool, probe: Option<WaterProbe>) -> ViewSettings {
    ViewSettings {
        display: DisplaySettings {
            water,
            water_probe: probe,
            ..DisplaySettings::default()
        },
        ..ViewSettings::default()
    }
}

/// Surface error statistics over the water pixels of one view.
#[derive(Debug)]
struct SurfaceError {
    pixels: usize,
    min: f32,
    max: f32,
    std: f32,
    /// Per pixel error (metres; `None` for dry pixels), row 0 at the top.
    map: Vec<Option<f32>>,
}

impl SurfaceError {
    fn largest(&self) -> f32 {
        self.min.abs().max(self.max.abs())
    }
}

/// Renders the view dry and with the two probe renders and measures (surface - level) over the
/// pixels the water covers. Returns the measure and the lit image with water.
fn measure(g: &Gpu, r: &mut ViewRenderer, cam: &Camera, level: f32) -> (SurfaceError, Vec<u8>) {
    let dry = render(g, r, cam, &settings(false, None));
    let high = render(g, r, cam, &settings(true, Some(WaterProbe::HighBits)));
    let low = render(g, r, cam, &settings(true, Some(WaterProbe::LowBits)));
    let lit = render(g, r, cam, &settings(true, None));
    let pixel = |px: &[u8], i: usize| [px[4 * i], px[4 * i + 1], px[4 * i + 2], px[4 * i + 3]];
    let map: Vec<Option<f32>> = (0..dry.len() / 4)
        .map(|i| {
            let (d, h) = (pixel(&dry, i), pixel(&high, i));
            if d == h {
                return None;
            }
            let z = probe_height(h, pixel(&low, i)).expect("the probe renders agree");
            Some(z - level)
        })
        .collect();
    let errors: Vec<f64> = map.iter().flatten().map(|e| f64::from(*e)).collect();
    let n = errors.len().max(1) as f64;
    let mean = errors.iter().sum::<f64>() / n;
    let var = errors.iter().map(|e| (e - mean) * (e - mean)).sum::<f64>() / n;
    let m = SurfaceError {
        pixels: errors.len(),
        min: errors.iter().copied().fold(0.0, f64::min) as f32,
        max: errors.iter().copied().fold(0.0, f64::max) as f32,
        std: var.sqrt() as f32,
        map,
    };
    (m, lit)
}

/// The error as colour: grey land, white exact water, red above, blue below the level.
fn error_image(lit: &[u8], m: &SurfaceError) -> Vec<u8> {
    let mut out = Vec::with_capacity(lit.len());
    for (px, e) in lit.chunks(4).zip(&m.map) {
        let c = match e {
            None => {
                let grey = ((u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2])) / 6) as u8;
                [grey, grey, grey]
            }
            Some(e) => {
                let t = (e.abs() / ERROR_MAP_FULL_SCALE_M).min(1.0);
                let fade = (255.0 * (1.0 - t)) as u8;
                if *e >= 0.0 {
                    [255, fade, fade]
                } else {
                    [fade, fade, 255]
                }
            }
        };
        out.extend_from_slice(&[c[0], c[1], c[2], 255]);
    }
    out
}

fn dump(name: &str, lit: &[u8], m: &SurfaceError, range: f32) {
    println!(
        "{name}: {} water pixels, surface - level: min {:.4} m, max {:.4} m, std {:.4} m (range {range:.0} m)",
        m.pixels, m.min, m.max, m.std
    );
    let Ok(dir) = std::env::var("TERRANE_SEA_FLAT_DIR") else {
        return;
    };
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("dump dir");
    let png = |px: &[u8]| encode_png(VIEW_SIZE[0], VIEW_SIZE[1], 4, px).expect("png");
    std::fs::write(dir.join(format!("{name}.png")), png(lit)).expect("view");
    std::fs::write(
        dir.join(format!("{name}-error.png")),
        png(&error_image(lit, m)),
    )
    .expect("error map");
    std::fs::write(
        dir.join(format!("{name}.txt")),
        format!(
            "pixels {}\nmin {}\nmax {}\nstd {}\nrange {range}\n",
            m.pixels, m.min, m.max, m.std
        ),
    )
    .expect("numbers");
}

fn assert_flat_sea(exaggeration: f32, name: &str) {
    let g = gpu();
    let SeaScene {
        renderer: mut r,
        level,
        range,
        coast,
    } = sea_scene(&g, exaggeration);
    let far = low_oblique(&r);
    let (wide, lit) = measure(&g, &mut r, &far, level);
    let (finest, coarsest) = r.stats().levels.expect("levels drawn");
    dump(name, &lit, &wide, range);
    let near = coast_close_up(&r, coast);
    let (coast, lit) = measure(&g, &mut r, &near, level);
    dump(&format!("{name}-coast"), &lit, &coast, range);
    assert!(
        coarsest >= finest + 2,
        "the view shows several LOD rings ({finest} ... {coarsest})"
    );
    assert!(
        wide.pixels > 10_000,
        "the sea covers the view ({} px)",
        wide.pixels
    );
    assert!(
        coast.pixels > 1_000,
        "the coast view shows water ({} px)",
        coast.pixels
    );
    for (view, m) in [("oblique", &wide), ("coast", &coast)] {
        assert!(
            m.largest() <= FLAT_TOLERANCE * range,
            "{name} {view}: the sea is not flat: min {} m, max {} m, std {} m",
            m.min,
            m.max,
            m.std
        );
    }
}

#[test]
fn raised_sea_is_flat_in_an_oblique_view() {
    assert_flat_sea(1.0, "sea-x1");
}

#[test]
fn raised_sea_is_flat_with_exaggeration_three() {
    assert_flat_sea(3.0, "sea-x3");
}

/// A renderer with the drawn heights `ground` and their water `depth`.
fn water_scene(g: &Gpu, ground: &Field, depth: &Field) -> ViewRenderer {
    let caps = Caps {
        msaa: 1,
        ..Caps::hardware().with_page_px(256)
    };
    let mut r = ViewRenderer::new(&g.device, &g.queue, PROBE_FORMAT, caps);
    r.set_lighting(terrane_view::lighting::SkyLighting::new(
        sun(),
        terrane_light::sky::Atmosphere::default(),
    ));
    r.set_terrain_field(ground).expect("terrain");
    let coarse = common::height(Terrain::Rolling);
    let (ao, lit) = light_maps(&coarse, sun());
    r.set_light_maps(Some(&ao), Some(&lit));
    r.set_water(Some(WaterInput::new(depth, ground)));
    r
}

/// The depth of water at `level` over `ground` in the columns where `keep(x)` is true.
fn depth_below(ground: &Field, level: f32, keep: impl Fn(u32) -> bool) -> Field {
    let w = ground.region.w as usize;
    let mut depth = Field::new(FieldKind::Height, ground.region);
    for (i, (d, h)) in depth.data_mut().iter_mut().zip(ground.data()).enumerate() {
        if keep((i % w) as u32) {
            *d = (level - h).max(0.0);
        }
    }
    depth
}

/// The Rolling test terrain of [`sea_scene`] (exaggeration 1) and its height range.
fn rolling() -> (Field, f32, f32) {
    let region = Region::on_grid(16.0, 0, 0, TERRAIN_PX, TERRAIN_PX);
    let ground = terrain(Terrain::Rolling, 3, &world(), region);
    let (lo, hi) = ground.min_max(0).expect("range");
    (ground, lo, hi - lo)
}

/// [`low_oblique`] at another elevation and `zoom` times its distance.
fn oblique_at(r: &ViewRenderer, elevation_deg: f64, zoom: f64) -> Camera {
    let mut c = low_oblique(r);
    c.elevation_deg = elevation_deg;
    c.distance *= zoom;
    c
}

/// Largest allowed surface error of the moved views (metres): a grazing view has long triangles,
/// and the interpolation of their height rounds by some more f32 steps of the level.
const MOVED_TOLERANCE_M: f32 = 0.01;

/// Grazing, steep and far views of the Rolling terrain.
const MOVED_VIEWS: [(&str, f64, f64); 3] = [
    ("grazing", 6.0, 0.67),
    ("steep", 75.0, 1.33),
    ("far", 12.0, 2.2),
];

#[test]
fn the_sea_stays_flat_after_a_level_change_and_camera_moves() {
    let g = gpu();
    let (ground, lo, range) = rolling();
    let mut r = water_scene(
        &g,
        &ground,
        &depth_below(&ground, lo + 0.5 * range, |_| true),
    );
    for fraction in [0.5, 0.35, 0.65] {
        let level = lo + fraction * range;
        r.set_water(Some(WaterInput::new(
            &depth_below(&ground, level, |_| true),
            &ground,
        )));
        for (name, elevation, zoom) in MOVED_VIEWS {
            let cam = oblique_at(&r, elevation, zoom);
            let (m, _) = measure(&g, &mut r, &cam, level);
            assert!(m.pixels > 500, "{name} at {fraction}: {} px", m.pixels);
            assert!(
                m.largest() <= MOVED_TOLERANCE_M,
                "{name} at {fraction}: min {} m, max {} m",
                m.min,
                m.max
            );
        }
    }
}

#[test]
fn a_low_sea_over_a_deep_floor_is_flat() {
    // The Rolling terrain moved down: a sea 1.3 m above zero over a floor up to about 1100 m
    // deep. Its depth (level - ground in f32) has the f32 step of the depth, not of the level.
    let g = gpu();
    let (mut ground, lo, range) = rolling();
    let shift = lo + 0.5 * range;
    for h in ground.data_mut() {
        *h -= shift;
    }
    let level = 1.3;
    let mut r = water_scene(&g, &ground, &depth_below(&ground, level, |_| true));
    for (name, elevation, zoom) in MOVED_VIEWS {
        let cam = oblique_at(&r, elevation, zoom);
        let (m, _) = measure(&g, &mut r, &cam, level);
        assert!(m.pixels > 500, "{name}: {} px", m.pixels);
        assert!(
            m.largest() <= MOVED_TOLERANCE_M,
            "{name}: min {} m, max {} m",
            m.min,
            m.max
        );
    }
}

#[test]
fn a_lake_and_the_sea_keep_their_own_levels() {
    let g = gpu();
    let (ground, lo, range) = rolling();
    let (sea, lake) = (lo + 0.35 * range, lo + 0.6 * range);
    let mut depth = depth_below(&ground, sea, |x| x < 400);
    let lake_depth = depth_below(&ground, lake, |x| x >= 600);
    for (d, l) in depth.data_mut().iter_mut().zip(lake_depth.data()) {
        *d = d.max(*l);
    }
    let mut r = water_scene(&g, &ground, &depth);
    for (name, elevation, zoom) in [("oblique", 18.0, 1.0), MOVED_VIEWS[0], MOVED_VIEWS[1]] {
        let cam = oblique_at(&r, elevation, zoom);
        let (m, _) = measure(&g, &mut r, &cam, sea);
        let off_level = m
            .map
            .iter()
            .flatten()
            .filter(|e| e.abs().min((*e - (lake - sea)).abs()) > MOVED_TOLERANCE_M)
            .count();
        assert!(m.pixels > 10_000, "{name}: {} px", m.pixels);
        assert_eq!(off_level, 0, "{name}: water pixels at neither level");
    }
}

/// Pixels of the view (row by row, from the top) that the water changes.
fn water_pixels_per_row(dry: &[u8], wet: &[u8]) -> Vec<usize> {
    let w = VIEW_SIZE[0] as usize;
    dry.chunks(4 * w)
        .zip(wet.chunks(4 * w))
        .map(|(a, b)| a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count())
        .collect()
}

#[test]
fn a_narrow_river_in_a_valley_shows_far_from_the_camera() {
    // A river 5 px (80 m) wide and 1.5 m deep on the floor of a V valley that falls to the
    // south. Far away the mesh and the sampled terrain are averages over the valley, higher
    // than the river: the river must stand on them, as the terrain is drawn.
    let g = gpu();
    let region = Region::on_grid(16.0, 0, 0, TERRAIN_PX, TERRAIN_PX);
    let mid = TERRAIN_PX as f32 / 2.0;
    let from_axis = |x: u32| (x as f32 + 0.5 - mid).abs();
    let ground = Field::from_fn(FieldKind::Height, region, |x, y, _| {
        1500.0 - 0.8 * y as f32 + 1.6 * from_axis(x)
    });
    let depth = Field::from_fn(FieldKind::Height, region, |x, _, _| {
        if from_axis(x) <= 2.5 { 1.5 } else { 0.0 }
    });
    let mut r = water_scene(&g, &ground, &depth);
    // Up the valley from the south.
    for (name, elevation, zoom, min_pixels) in [("mid", 20.0, 0.25, 1000), ("far", 12.0, 0.5, 100)]
    {
        let mut c = Camera::isometric(r.scene_bounds(), aspect());
        c.projection = Projection::Perspective;
        c.azimuth_deg = 0.0;
        c.elevation_deg = elevation;
        c.frame(r.scene_bounds(), aspect());
        c.pivot = DVec3::new(f64::from(mid) * 16.0, 4000.0, 1300.0);
        c.distance *= zoom;
        let dry = render(&g, &mut r, &c, &settings(false, None));
        let wet = render(&g, &mut r, &c, &settings(true, None));
        let rows = water_pixels_per_row(&dry, &wet);
        let first = rows.iter().position(|n| *n > 0).expect("the river shows");
        let last = rows.iter().rposition(|n| *n > 0).expect("the river shows");
        let gaps = rows[first..=last].iter().filter(|n| **n == 0).count();
        let total: usize = rows.iter().sum();
        assert_eq!(
            gaps, 0,
            "{name}: rows without river between rows {first} and {last}"
        );
        assert!(total >= min_pixels, "{name}: {total} river pixels");
    }
}
