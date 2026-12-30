//! Headless renders of the V2 viewport features on the machine's Vulkan adapter (lavapipe here):
//! water, points, overlays, display modes, Flat 2D with the tiling preview, lines, mesh proxy
//! and the draped reference image.
//!
//! Owner: V2. Run with `tools/agent-env.sh V2 app -- cargo test -p terrane-view --test features
//! -- --test-threads=1` (`LP_NUM_THREADS=2` from agent-env).
//!
//! Goldens live in `tests/golden/v2/` ([`GoldenSet::V2`]; the check, the manifest and
//! `TERRANE_V2_SHOTS` are described in `tests/common/mod.rs`).

mod common;

use std::sync::Arc;

use glam::{DMat4, DVec2, DVec3};
use terrane_core::field::{Field, FieldKind};
use terrane_core::points::{Point, PointSet};
use terrane_core::region::DRect;
use terrane_testkit::fixtures::Terrain;
use terrane_view::camera::{Camera, Projection};
use terrane_view::lines::{LineVertex, drape_polyline};
use terrane_view::mesh_proxy::{MeshProxy, box_mesh};
use terrane_view::modes::{DisplayMode, DisplaySettings, FlatView, TilingPreview};
use terrane_view::overlay::DEFAULT_MASK_COLOR;
use terrane_view::points::{PointLayer, PointZ, SOFTWARE_POINT_LIMIT};
use terrane_view::reference::ReferenceImage;
use terrane_view::renderer::{Caps, OffscreenTarget, ViewRenderer, ViewSettings};
use terrane_view::water::{WaterInput, WaterKinds};

use common::{
    FORMAT, GoldenSet, Gpu, SIZE, WORLD_M, diff, gpu, height, iso, light_maps, region, render,
    renderer_with, sun,
};

/// Hardware caps without MSAA, 128-px pages, a terrain with its light maps.
fn scene(g: &Gpu, t: Terrain) -> (ViewRenderer, Field) {
    let caps = Caps {
        msaa: 1,
        ..Caps::hardware().with_page_px(128)
    };
    let mut r = renderer_with(g, caps);
    let h = height(t);
    r.set_terrain_field(&h).expect("terrain");
    let (ao, lit) = light_maps(&h, sun());
    r.set_light_maps(Some(&ao), Some(&lit));
    (r, h)
}

fn render_cam(
    g: &Gpu,
    r: &mut ViewRenderer,
    cam: fn(&ViewRenderer) -> Camera,
    s: &ViewSettings,
) -> Vec<u8> {
    let c = cam(r);
    render(g, r, &c, s)
}

fn perspective(r: &ViewRenderer) -> Camera {
    let mut c = iso(r);
    c.projection = Projection::Perspective;
    c.azimuth_deg = 20.0;
    c.elevation_deg = 25.0;
    c.frame(r.scene_bounds(), SIZE[0] as f64 / SIZE[1] as f64);
    c.distance *= 0.6;
    c
}

fn with_mode(mode: DisplayMode) -> ViewSettings {
    ViewSettings {
        display: DisplaySettings {
            mode,
            ..DisplaySettings::default()
        },
        ..ViewSettings::default()
    }
}

fn pixel(px: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * SIZE[0] + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

fn check_golden(g: &Gpu, name: &str, px: &[u8]) -> bool {
    common::check_golden(g, GoldenSet::V2, name, px)
}

/// Water depth of a lake filling the terrain up to `level` metres.
fn lake(h: &Field, level: f32) -> Field {
    let mut d = Field::new(FieldKind::Scalar, h.region);
    for (o, v) in d.data_mut().iter_mut().zip(h.data()) {
        *o = (level - v).max(0.0);
    }
    d
}

fn range(h: &Field) -> (f32, f32) {
    h.min_max(0).expect("range")
}

/// A coast with a sea (type 3), a lake (2), a salt lake (4) and a river (1) into the sea:
/// ground, depth, types.
fn salt_and_fresh_scene() -> (Field, Field, Field) {
    let r = region();
    let (mut ground, mut depth, mut types) = (
        terrain_low(r),
        Field::new(FieldKind::Height, r),
        Field::new(FieldKind::Scalar, r),
    );
    let bowl = |x: f32, y: f32, c: (f32, f32), rad: f32| {
        1.0 - ((x - c.0).powi(2) + (y - c.1).powi(2)).sqrt() / rad
    };
    for y in 0..r.h {
        for x in 0..r.w {
            let (fx, fy) = (x as f32, y as f32);
            let base = 500.0 + 0.25 * ground.get_clamped(x.into(), y.into(), 0);
            let coast = 70.0 + 14.0 * (fy * 0.045).sin();
            let (lake, salt_lake) = (
                bowl(fx, fy, (165.0, 175.0), 42.0),
                bowl(fx, fy, (175.0, 70.0), 42.0),
            );
            let river_y = 175.0 + 12.0 * ((fx - 122.0) * 0.07).sin();
            let (h, d, t) = if fx < coast {
                let h = base - 12.0 * (coast - fx);
                (h.min(499.0), 0.0, 3.0)
            } else if lake > 0.0 {
                (500.0 - 250.0 * lake, 250.0 * lake, 2.0)
            } else if salt_lake > 0.0 {
                (500.0 - 250.0 * salt_lake, 250.0 * salt_lake, 4.0)
            } else if fx < 135.0 && (fy - river_y).abs() < 2.0 {
                (base - 40.0, 25.0, 1.0)
            } else {
                (base, 0.0, 0.0)
            };
            let d = if t == 3.0 { 500.0 - h } else { d };
            ground.set(x, y, 0, h);
            depth.set(x, y, 0, d);
            types.set(x, y, 0, t);
        }
    }
    (ground, depth, types)
}

fn terrain_low(r: terrane_core::region::Region) -> Field {
    let mut h = height(Terrain::Rolling);
    let (lo, hi) = range(&h);
    assert_eq!(h.region, r);
    for v in h.data_mut() {
        *v = 1000.0 * (*v - lo) / (hi - lo);
    }
    h
}

/// Relative luminance of an sRGB pixel (0 ... 1).
fn luminance(p: [u8; 4]) -> f32 {
    let lin = |v: u8| (f32::from(v) / 255.0).powf(2.2);
    0.2126 * lin(p[0]) + 0.7152 * lin(p[1]) + 0.0722 * lin(p[2])
}

/// Salt and fresh water have their own colour where the water says its kind, at the same depth
/// and apart in lightness too. `TERRANE_WATER_KINDS_DIR=<dir>` writes the pictures.
#[test]
fn salt_and_fresh_water_look_apart() {
    let g = gpu();
    let caps = Caps {
        msaa: 1,
        ..Caps::hardware().with_page_px(128)
    };
    let mut r = renderer_with(&g, caps);
    let (h, depth, types) = salt_and_fresh_scene();
    r.set_terrain_field(&h).expect("terrain");
    let (ao, lit) = light_maps(&h, sun());
    r.set_light_maps(Some(&ao), Some(&lit));
    let all = |v: f32| Field::filled(FieldKind::Scalar, h.region, v);
    let (sea, fresh) = (all(3.0), all(1.0));
    for (mode, name) in [
        (DisplayMode::Lit, "lit"),
        (DisplayMode::Topographic, "topographic"),
    ] {
        let s = with_mode(mode);
        let mut cam = iso(&r);
        cam.elevation_deg = 60.0;
        cam.frame(r.scene_bounds(), SIZE[0] as f64 / SIZE[1] as f64);
        let mut shot = |kinds: Option<&Field>| {
            r.set_water(Some(WaterInput {
                kinds: kinds.map(WaterKinds::Types),
                ..WaterInput::new(&depth, &h)
            }));
            if let (Ok(dir), true) = (
                std::env::var("TERRANE_WATER_KINDS_DIR"),
                kinds.is_none_or(|k| k.data() == types.data()),
            ) {
                let size = [1280, 800];
                let t = terrane_view::renderer::OffscreenTarget::new(&g.device, FORMAT, size);
                r.render(&cam, &s, &t.view, t.size);
                let px = t.read_rgba8(&g.device, &g.queue).expect("readback");
                let png = terrane_testkit::images::encode_png(size[0], size[1], 4, &px);
                let kind = if kinds.is_some() { "after" } else { "before" };
                std::fs::write(format!("{dir}/{name}-{kind}.png"), png.expect("png"))
                    .expect("write");
            }
            render(&g, &mut r, &cam, &s)
        };
        let (plain, salt, sweet, mixed) = (
            shot(None),
            shot(Some(&sea)),
            shot(Some(&fresh)),
            shot(Some(&types)),
        );
        // The same pixel is the same depth: it is salt or fresh in the mixed picture.
        let (mut as_salt, mut as_fresh, mut lighter) = (0, 0, 0);
        for y in 0..SIZE[1] {
            for x in 0..SIZE[0] {
                let (a, b, m) = (pixel(&salt, x, y), pixel(&sweet, x, y), pixel(&mixed, x, y));
                if a == b {
                    assert_eq!(m, a, "{name}: no water at {x} {y}");
                    continue;
                }
                as_salt += u32::from(m == a);
                as_fresh += u32::from(m == b);
                lighter += u32::from(luminance(b) > 1.25 * luminance(a));
            }
        }
        assert!(
            as_salt > 1000 && as_fresh > 500,
            "{name}: {as_salt} {as_fresh}"
        );
        assert!(
            lighter * 10 > (as_salt + as_fresh) * 9,
            "{name}: fresh water is lighter ({lighter} of {})",
            as_salt + as_fresh
        );
        assert!(plain != mixed);
    }
}

#[test]
fn water_golden_and_node_culling() {
    let g = gpu();
    let (mut r, h) = scene(&g, Terrain::Rolling);
    let (lo, hi) = range(&h);
    let level = lo + 0.35 * (hi - lo);
    let s = ViewSettings::default();
    let cam = perspective(&r);
    let dry = render(&g, &mut r, &cam, &s);
    r.set_water(Some(WaterInput::new(&lake(&h, level), &h)));
    let wet = render(&g, &mut r, &cam, &s);
    let st = r.feature_stats();
    let nodes = r.stats().nodes;
    assert!(st.water_nodes > 0, "{st:?}");
    assert!(st.water_nodes <= nodes);
    assert!(dry != wet, "water changes the image");
    // Water is bluer than the ground it covers: mean blue - red over changed pixels.
    let (mut db, mut n) = (0i64, 0i64);
    for (a, b) in dry.chunks(4).zip(wet.chunks(4)) {
        if a != b {
            db += (i64::from(b[2]) - i64::from(b[0])) - (i64::from(a[2]) - i64::from(a[0]));
            n += 1;
        }
    }
    assert!(n > 500, "{n} pixels changed");
    assert!(db > 0, "the water tints blue ({db} over {n} pixels)");
    check_golden(&g, "water_persp", &wet);
    let iso_wet = render_cam(&g, &mut r, iso, &s);
    check_golden(&g, "water_iso", &iso_wet);
    // A small pond only draws the nodes around it.
    let mut pond = Field::new(FieldKind::Scalar, h.region);
    pond.set(40, 40, 0, 5.0);
    r.set_water(Some(WaterInput::new(&pond, &h)));
    let _ = render(&g, &mut r, &cam, &s);
    let small = r.feature_stats().water_nodes;
    assert!(
        small >= 1 && small < st.water_nodes,
        "{small} vs {}",
        st.water_nodes
    );
    // Water off: the dry image again.
    let off = ViewSettings {
        display: DisplaySettings {
            water: false,
            ..DisplaySettings::default()
        },
        ..s
    };
    r.set_water(Some(WaterInput::new(&lake(&h, level), &h)));
    assert_eq!(diff(&render(&g, &mut r, &cam, &off), &dry, 0).1, 0);
    r.set_water(None);
    assert_eq!(diff(&render(&g, &mut r, &cam, &s), &dry, 0).1, 0);
}

fn scatter(n: usize, seed: u64) -> PointSet {
    // A deterministic scatter over the world.
    let mut s = PointSet::default();
    let mut z = seed;
    let mut next = || {
        z = z
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (z >> 11) as f64 / (1u64 << 53) as f64
    };
    for i in 0..n {
        let mut p = Point::at([next() * WORLD_M, next() * WORLD_M]);
        p.color = [(i % 255) as u8, 200, 60, 255];
        s.push(p);
    }
    s
}

#[test]
fn points_golden() {
    let g = gpu();
    let (mut r, _) = scene(&g, Terrain::Ridges);
    let a = Arc::new(scatter(400, 1));
    let b = Arc::new(scatter(60, 2));
    let mut big = PointLayer::new(b, [240, 70, 40, 255]);
    big.radius_px = 5.0;
    r.set_points(&[PointLayer::new(a, [250, 210, 60, 255]), big]);
    let s = ViewSettings::default();
    let px = render_cam(&g, &mut r, iso, &s);
    assert_eq!(r.feature_stats().points, 460);
    check_golden(&g, "points_iso", &px);
    // Points off: no discs.
    let off = ViewSettings {
        display: DisplaySettings {
            points: false,
            ..DisplaySettings::default()
        },
        ..s
    };
    let none = render_cam(&g, &mut r, iso, &off);
    assert_eq!(r.feature_stats().points, 0);
    assert!(diff(&px, &none, 0).1 > 400);
}

/// A software renderer of the rolling terrain with 260,000 points of radius 1 px, rendered
/// once from the isometric view. Returns the renderer, the camera and the settings.
fn many_points_scene(g: &Gpu) -> (ViewRenderer, Camera, ViewSettings) {
    let caps = Caps {
        msaa: 1,
        ..Caps::software(None).with_page_px(128)
    };
    let mut r = renderer_with(g, caps);
    r.set_terrain_field(&height(Terrain::Rolling))
        .expect("terrain");
    let set = Arc::new(scatter(260_000, 7));
    let mut layer = PointLayer::new(set, [255, 255, 255, 255]);
    layer.radius_px = 1.0;
    r.set_points(&[layer]);
    let s = ViewSettings::default();
    let cam = iso(&r);
    let _ = render(g, &mut r, &cam, &s);
    (r, cam, s)
}

#[test]
fn software_point_limit_caps_the_drawn_points() {
    let g = gpu();
    let (r, _, _) = many_points_scene(&g);
    let st = r.feature_stats();
    assert_eq!(
        st.points as usize, SOFTWARE_POINT_LIMIT,
        "the software point limit"
    );
    assert_eq!(r.drawn_points()[0].len(), SOFTWARE_POINT_LIMIT);
}

#[test]
fn camera_moves_keep_the_same_point_subset() {
    let g = gpu();
    let (mut r, mut cam, s) = many_points_scene(&g);
    let kept = r.drawn_points();
    // The camera moves (orbit, zoom, pan, projection): the same subset is drawn.
    for k in 0..4 {
        cam.azimuth_deg += 37.0;
        cam.ortho_height *= 0.7;
        cam.pivot.x += 900.0;
        if k == 2 {
            cam.projection = Projection::Perspective;
        }
        let _ = render(&g, &mut r, &cam, &s);
        assert_eq!(r.feature_stats().points as usize, SOFTWARE_POINT_LIMIT);
        assert_eq!(r.drawn_points(), kept, "camera move {k} keeps the subset");
    }
}

#[test]
fn a_whole_pixel_pan_shifts_the_same_discs() {
    let g = gpu();
    // Pixel check of stability: a top view, panned by a whole number of pixels, shows the same
    // discs shifted (the subset does not change when the camera moves).
    let mut top = Camera {
        pivot: DVec3::new(8192.0, 8192.0, 1000.0),
        azimuth_deg: 0.0,
        elevation_deg: 90.0,
        distance: 30_000.0,
        projection: Projection::Orthographic,
        fov_y_deg: 45.0,
        ortho_height: 2000.0,
    };
    let few = Arc::new(scatter(40_000, 9));
    let mut fl = PointLayer::new(few, [255, 0, 255, 255]);
    fl.z = PointZ::Absolute;
    fl.radius_px = 2.0;
    let flat_h = Field::filled(FieldKind::Height, region(), 0.0);
    let mut r2 = renderer_with(
        &g,
        Caps {
            msaa: 1,
            ..Caps::software(None).with_page_px(128)
        },
    );
    r2.set_terrain_field(&flat_h).expect("terrain");
    r2.set_points(&[fl]);
    let plain = ViewSettings {
        sky: false,
        ..ViewSettings::default()
    };
    let a = render(&g, &mut r2, &top, &plain);
    let m_per_px = top.ortho_height / f64::from(SIZE[1]);
    top.pivot.x += 20.0 * m_per_px;
    let b = render(&g, &mut r2, &top, &plain);
    let magenta = |p: [u8; 4]| p[0] > 90 && p[1] < 40 && p[2] > 90;
    let (mut same, mut total) = (0, 0);
    for y in 0..SIZE[1] {
        for x in 20..SIZE[0] {
            let pa = magenta(pixel(&a, x, y));
            let pb = magenta(pixel(&b, x - 20, y));
            if pa || pb {
                total += 1;
                if pa == pb {
                    same += 1;
                }
            }
        }
    }
    assert!(total > 50, "{total} disc pixels");
    assert!(
        same as f64 >= 0.97 * total as f64,
        "panning keeps the same discs: {same} of {total}"
    );
}

#[test]
fn overlay_goldens() {
    let g = gpu();
    let (mut r, h) = scene(&g, Terrain::CompactHill);
    // Mask: the hill above 600 m.
    let mut mask = Field::new(FieldKind::Mask, h.region);
    for (o, v) in mask.data_mut().iter_mut().zip(h.data()) {
        *o = ((v - 500.0) / 200.0).clamp(0.0, 1.0);
    }
    let lit = render_cam(&g, &mut r, iso, &ViewSettings::default());
    r.set_overlay_mask(Some((&mask, DEFAULT_MASK_COLOR)));
    // The mask shows only in its mode (or with mask_always).
    let still = render_cam(&g, &mut r, iso, &ViewSettings::default());
    assert_eq!(diff(&lit, &still, 0).1, 0);
    let masked = render_cam(&g, &mut r, iso, &with_mode(DisplayMode::MaskOverlay));
    assert!(diff(&lit, &masked, 4).1 > 1000);
    check_golden(&g, "mask_overlay_iso", &masked);
    let contours = render_cam(&g, &mut r, iso, &with_mode(DisplayMode::ContourOverlay));
    assert!(diff(&lit, &contours, 8).1 > 300);
    check_golden(&g, "contour_overlay_iso", &contours);
    // Zoomed in on the hill flank (a pixel is about 1/3 of a terrain pixel): the lines get the
    // light casing. In the iso view above a pixel is larger than a terrain pixel: no casing.
    let near = |r: &ViewRenderer| {
        let mut c = top(r);
        c.ortho_height = 4096.0;
        c.pivot.x += 2500.0;
        c
    };
    let plain = render_cam(&g, &mut r, near, &ViewSettings::default());
    let cased = render_cam(&g, &mut r, near, &with_mode(DisplayMode::ContourOverlay));
    let lighter = plain
        .chunks(4)
        .zip(cased.chunks(4))
        .filter(|(p, q)| {
            q[..3]
                .iter()
                .zip(&p[..3])
                .all(|(a, b)| *a > b.saturating_add(16))
        })
        .count();
    assert!(
        lighter > 200,
        "casing pixels lighter than the drape: {lighter}"
    );
    check_golden(&g, "contour_casing_top_near", &cased);
    let mut both = with_mode(DisplayMode::Slope);
    both.display.contours.always = true;
    both.display.mask_always = true;
    both.display.contours.interval_m = 50.0;
    let px = render_cam(&g, &mut r, perspective, &both);
    check_golden(&g, "slope_mask_contours_persp", &px);
}

#[test]
fn display_mode_goldens() {
    let g = gpu();
    let (mut r, _) = scene(&g, Terrain::Ridges);
    let cam = iso(&r);
    let lit = render(&g, &mut r, &cam, &ViewSettings::default());
    let mut images = Vec::new();
    for (mode, name) in [
        (DisplayMode::Albedo, "mode_albedo"),
        (DisplayMode::HeightRamp, "mode_height_ramp"),
        (DisplayMode::Slope, "mode_slope"),
        (DisplayMode::Ao, "mode_ao"),
        (DisplayMode::Shadow, "mode_shadow"),
        (DisplayMode::Normal, "mode_normal"),
        (DisplayMode::LodWireframe, "mode_lod_wireframe"),
    ] {
        let px = render(&g, &mut r, &cam, &with_mode(mode));
        assert!(diff(&lit, &px, 8).1 > 1000, "{name} differs from Lit");
        check_golden(&g, name, &px);
        images.push(px);
    }
    for i in 0..images.len() {
        for j in i + 1..images.len() {
            assert!(
                diff(&images[i], &images[j], 4).1 > 500,
                "modes {i} and {j} differ"
            );
        }
    }
    // Normal mode on flat ground faces up: about (128, 128, 255).
    let mut flat = renderer_with(
        &g,
        Caps {
            msaa: 1,
            ..Caps::hardware().with_page_px(128)
        },
    );
    flat.set_terrain_field(&Field::filled(FieldKind::Height, region(), 100.0))
        .expect("terrain");
    let mut top = iso(&flat);
    top.elevation_deg = 90.0;
    top.frame(flat.scene_bounds(), 1.6);
    let n = render(&g, &mut flat, &top, &with_mode(DisplayMode::Normal));
    let c = pixel(&n, 160, 100);
    assert!(
        c[0].abs_diff(128) <= 2 && c[1].abs_diff(128) <= 2 && c[2] >= 253,
        "{c:?}"
    );
    // Height ramp with a fixed range: flat ground at the bottom of the range is deep blue.
    let mut hr = with_mode(DisplayMode::HeightRamp);
    hr.display.height_range = Some((100.0, 1000.0));
    let p = pixel(&render(&g, &mut flat, &top, &hr), 160, 100);
    assert!(p[2] > p[0] && p[2] > p[1], "{p:?}");
}

/// Pixels that read as map blue (blue clearly above red).
fn blue_pixels(px: &[u8]) -> usize {
    px.chunks(4)
        .filter(|p| p[2] > p[0].saturating_add(24))
        .count()
}

/// A camera looking straight down at the whole terrain, north up (the Top preset).
fn top(r: &ViewRenderer) -> Camera {
    let mut c = iso(r);
    c.azimuth_deg = 0.0;
    c.elevation_deg = 90.0;
    c.frame(r.scene_bounds(), SIZE[0] as f64 / SIZE[1] as f64);
    c
}

/// Topographic settings over the rolling terrain with the sea over its lowest fifth (islands
/// in a pale blue sea); returns them with the terrain's lowest height.
fn topographic_scene(g: &Gpu) -> (ViewRenderer, ViewSettings, f32) {
    let (r, h) = scene(g, Terrain::Rolling);
    let (lo, hi) = range(&h);
    let mut topo = with_mode(DisplayMode::Topographic);
    topo.display.sea_level_m = lo + 0.2 * (hi - lo);
    (r, topo, lo)
}

#[test]
fn topographic_iso_and_top_goldens() {
    let g = gpu();
    let (mut r, topo, _) = topographic_scene(&g);
    let lit = render_cam(&g, &mut r, iso, &ViewSettings::default());
    let iso_map = render_cam(&g, &mut r, iso, &topo);
    assert!(
        diff(&lit, &iso_map, 8).1 > 1000,
        "Topographic differs from Lit"
    );
    check_golden(&g, "topographic_iso", &iso_map);
    check_golden(&g, "topographic_top", &render_cam(&g, &mut r, top, &topo));
}

#[test]
fn topographic_shows_the_sea_below_sea_level() {
    let g = gpu();
    let (mut r, topo, lo) = topographic_scene(&g);
    let sea = blue_pixels(&render_cam(&g, &mut r, top, &topo));
    // With the sea level under the terrain there is no sea: fewer blue pixels (the sky stays).
    let mut dry = topo;
    dry.display.sea_level_m = lo - 100.0;
    let no_sea = blue_pixels(&render_cam(&g, &mut r, top, &dry));
    assert!(
        sea > no_sea + 2000,
        "the sea shows in blue: {sea} vs {no_sea}"
    );
}

#[test]
fn flat_2d_map_look_golden() {
    let g = gpu();
    let (mut r, topo, _) = topographic_scene(&g);
    // Flat 2D with the map look: the same map, flat; without it Flat 2D is unchanged (Lit).
    let mut flat = topo;
    flat.display.mode = DisplayMode::Flat2d;
    let flat_lit = render_cam(&g, &mut r, top, &flat);
    flat.display.map_look = true;
    let flat_map = render_cam(&g, &mut r, top, &flat);
    assert!(diff(&flat_lit, &flat_map, 8).1 > 1000);
    assert!(blue_pixels(&flat_map) > blue_pixels(&flat_lit) + 2000);
    check_golden(&g, "flat2d_map_look", &flat_map);
}

#[test]
fn flat_2d_with_tiling_preview() {
    let g = gpu();
    let (mut r, _) = scene(&g, Terrain::Rolling);
    let cam = iso(&r);
    let rect = DRect::new(DVec2::ZERO, DVec2::splat(WORLD_M));
    // Frame 3 x 3 tiles: the camera of the map view.
    let fv = FlatView::framing(rect, SIZE, true);
    assert!(fv.m_per_px * 200.0 > 3.0 * WORLD_M);
    // A whole number of pixels per tile (64), so tiles repeat pixel for pixel.
    let mut flat_cam = cam;
    flat_cam.pivot = fv.center.extend(cam.pivot.z);
    flat_cam.projection = Projection::Orthographic;
    flat_cam.ortho_height = WORLD_M / 64.0 * f64::from(SIZE[1]);
    let fv = FlatView::from_camera(&flat_cam, SIZE);
    let mut s = with_mode(DisplayMode::Flat2d);
    let single = render(&g, &mut r, &flat_cam, &s);
    // Outside the terrain: the clear colour (no tiling).
    let corner = pixel(&single, 2, 2);
    let clear = s.clear;
    let enc = |v: f32| {
        let v = if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (v * 255.0).round() as u8
    };
    assert!(corner[0].abs_diff(enc(clear[0])) <= 1, "{corner:?}");
    check_golden(&g, "flat2d", &single);
    s.display.tiling = TilingPreview {
        repeat: true,
        borders: false,
    };
    let tiled = render(&g, &mut r, &flat_cam, &s);
    // The tiles repeat: a pixel and the pixel one terrain width further are equal.
    let tile_px = (WORLD_M / fv.m_per_px).round() as u32;
    let (mut same, mut total) = (0, 0);
    for y in 20..180 {
        for x in 40..(SIZE[0] - tile_px - 1) {
            let a = pixel(&tiled, x, y);
            let b = pixel(&tiled, x + tile_px, y);
            total += 1;
            if diff(&a, &b, 3).1 == 0 {
                same += 1;
            }
        }
    }
    assert!(total > 1000);
    assert!(
        same as f64 > 0.95 * total as f64,
        "{same} of {total} repeat"
    );
    s.display.tiling.borders = true;
    s.display.contours.always = true;
    let bordered = render(&g, &mut r, &flat_cam, &s);
    check_golden(&g, "flat2d_tiling", &bordered);
    // The map view's pixel mapping agrees with the image: the terrain centre is mid-image.
    let fv2 = FlatView::from_camera(&flat_cam, SIZE);
    let mid = fv2.pixel_of(DVec2::splat(WORLD_M * 0.5));
    assert!((mid - DVec2::new(160.0, 100.0)).length() < 1e-6);
}

#[test]
fn lines_and_mesh_proxy_goldens() {
    let g = gpu();
    let (mut r, h) = scene(&g, Terrain::CompactHill);
    let cam = iso(&r);
    let s = ViewSettings::default();
    let base = render(&g, &mut r, &cam, &s);
    // A gizmo at the hill top (three axes) and a draped path across the hill.
    let c = DVec3::new(8192.0, 8192.0, f64::from(range(&h).1));
    let mut lines = Vec::new();
    for (d, col) in [
        (DVec3::X, [1.0, 0.1, 0.1, 1.0]),
        (DVec3::Y, [0.1, 1.0, 0.1, 1.0]),
        (DVec3::Z, [0.2, 0.4, 1.0, 1.0]),
    ] {
        lines.push(LineVertex::at(c, col));
        lines.push(LineVertex::at(c + d * 2500.0, col));
    }
    let path: Vec<DVec2> = (0..=8)
        .map(|i| {
            DVec2::new(
                2000.0 + 1500.0 * i as f64,
                4000.0 + 900.0 * (i as f64 * 0.9).sin() * 3.0,
            )
        })
        .collect();
    lines.extend(drape_polyline(&path, false, 100.0, [1.0, 0.8, 0.1, 1.0]));
    r.draw_lines(&lines);
    let px = render(&g, &mut r, &cam, &s);
    assert!(diff(&base, &px, 8).1 > 200);
    check_golden(&g, "lines_iso", &px);
    r.draw_lines(&[]);
    assert_eq!(diff(&render(&g, &mut r, &cam, &s), &base, 0).1, 0);
    // A box mesh on the plain.
    let (p, t) = box_mesh([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    let place = DMat4::from_translation(DVec3::new(2500.0, 2500.0, 250.0))
        * DMat4::from_scale(DVec3::new(3500.0, 2500.0, 1500.0));
    let m = MeshProxy::new(p.clone(), t.clone(), place, [0.6, 0.3, 0.25, 1.0]).expect("mesh");
    r.set_mesh_proxy(Some(m.clone()));
    let mp = render(&g, &mut r, &cam, &s);
    assert!(!r.feature_stats().mesh_as_box);
    assert!(diff(&base, &mp, 8).1 > 500, "{}", diff(&base, &mp, 8).1);
    check_golden(&g, "mesh_proxy_iso", &mp);
    // Over the triangle budget: the box outline.
    let mut tight = Caps {
        msaa: 1,
        ..Caps::hardware().with_page_px(128)
    };
    tight.triangle_budget = 10;
    let mut r2 = renderer_with(&g, tight);
    r2.set_terrain_field(&h).expect("terrain");
    r2.set_mesh_proxy(Some(m));
    let _ = render(&g, &mut r2, &cam, &s);
    let st = r2.feature_stats();
    assert!(st.mesh_as_box);
    assert_eq!(st.line_segments, 12);
}

#[test]
fn reference_image_golden() {
    let g = gpu();
    let (mut r, _) = scene(&g, Terrain::Rolling);
    // An 8 x 8 checker with a red top row, over the south-west quarter of the world.
    let mut px = Vec::new();
    for y in 0..8u32 {
        for x in 0..8u32 {
            let c = if y == 0 {
                [230, 30, 30, 255]
            } else if (x + y) % 2 == 0 {
                [240, 240, 240, 255]
            } else {
                [30, 30, 60, 255]
            };
            px.extend_from_slice(&c);
        }
    }
    let rect = DRect::new(DVec2::splat(1000.0), DVec2::splat(9000.0));
    let img = ReferenceImage::new(Arc::new(px), [8, 8], rect, 0.8).expect("image");
    let s = ViewSettings::default();
    let cam = iso(&r);
    let base = render(&g, &mut r, &cam, &s);
    r.set_reference(Some(img));
    let shown = render(&g, &mut r, &cam, &s);
    assert!(diff(&base, &shown, 8).1 > 2000);
    check_golden(&g, "reference_iso", &shown);
    // Top view: the red row is at the north edge of the rectangle.
    let mut top = cam;
    top.azimuth_deg = 0.0;
    top.elevation_deg = 90.0;
    top.pivot = DVec3::new(5000.0, 5000.0, 1000.0);
    top.ortho_height = 9000.0;
    let t = render(&g, &mut r, &top, &s);
    let north = pixel(&t, 160, 100 - (3500.0 / 9000.0 * 200.0) as u32);
    let south = pixel(&t, 160, 100 + (3500.0 / 9000.0 * 200.0) as u32);
    assert!(north[0] > north[2] + 40, "north row is red: {north:?}");
    assert!(south[0] < south[2] + 40, "south is not red: {south:?}");
    let hidden = ViewSettings {
        display: DisplaySettings {
            reference: false,
            ..DisplaySettings::default()
        },
        ..s
    };
    assert_eq!(diff(&render(&g, &mut r, &cam, &hidden), &base, 0).1, 0);
    r.set_reference(None);
    assert_eq!(diff(&render(&g, &mut r, &cam, &s), &base, 0).1, 0);
}

#[test]
fn v1_lit_render_is_unchanged_by_v2_defaults() {
    // With no V2 content and the default display settings the terrain looks as before V2: the
    // V1 goldens (tests/render.rs) check the same images; here Lit equals the overlay modes
    // without an overlay to draw.
    let g = gpu();
    let (mut r, _) = scene(&g, Terrain::Rolling);
    let cam = iso(&r);
    let lit = render(&g, &mut r, &cam, &ViewSettings::default());
    let mask_mode = render(&g, &mut r, &cam, &with_mode(DisplayMode::MaskOverlay));
    assert_eq!(
        diff(&lit, &mask_mode, 0).1,
        0,
        "no mask set: nothing to overlay"
    );
    assert_eq!(r.feature_stats(), Default::default());
}

#[test]
fn software_frame_times_of_the_features() {
    // Measures (prints, does not assert) the frame time of each V2 pass in software mode at the
    // software render size of an 800 x 500 view (400 x 250).
    let g = gpu();
    let caps = Caps {
        msaa: 1,
        ..Caps::software(None).with_page_px(128)
    };
    let mut r = renderer_with(&g, caps);
    let h = height(Terrain::Rolling);
    r.set_terrain_field(&h).expect("terrain");
    let size = caps.render_size([800, 500]);
    let t = OffscreenTarget::new(&g.device, FORMAT, size);
    let cam = Camera::isometric(r.scene_bounds(), 1.6);
    let time = |r: &mut ViewRenderer, s: &ViewSettings| {
        let mut v = Vec::new();
        for _ in 0..6 {
            let t0 = std::time::Instant::now();
            r.render(&cam, s, &t.view, t.size);
            let _ = t.read_rgba8(&g.device, &g.queue).expect("readback");
            v.push(t0.elapsed().as_secs_f64() * 1e3);
        }
        v.sort_by(f64::total_cmp);
        v[3]
    };
    let s = ViewSettings::default();
    let base = time(&mut r, &s);
    let (lo, hi) = range(&h);
    r.set_water(Some(WaterInput::new(&lake(&h, lo + 0.35 * (hi - lo)), &h)));
    let water = time(&mut r, &s);
    r.set_water(None);
    let mut layer = PointLayer::new(Arc::new(scatter(250_000, 3)), [255, 220, 60, 255]);
    layer.radius_px = 2.0;
    r.set_points(&[layer]);
    let points = time(&mut r, &s);
    r.set_points(&[]);
    let flat = time(&mut r, &with_mode(DisplayMode::Flat2d));
    let contours = time(&mut r, &with_mode(DisplayMode::ContourOverlay));
    println!(
        "software {}x{} median ms: terrain {base:.1}, + water {water:.1}, + 200k points {points:.1}, flat 2D {flat:.1}, contours {contours:.1}",
        size[0], size[1]
    );
}
