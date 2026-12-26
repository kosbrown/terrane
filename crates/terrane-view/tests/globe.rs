//! Headless renders of the Globe view (`docs/dev/globe/design.md`) on the machine's Vulkan
//! adapter. Run with `cargo test -p terrane-view --test globe -- --test-threads=1`.
//!
//! The terrain is a 512 x 256 planet map made of smooth waves of longitude and latitude, so it
//! is continuous across the date line; about half of it is under the sea. Goldens live in
//! `tests/golden/globe` ([`GoldenSet::Globe`]). `TERRANE_GLOBE_SHOTS=<dir>` writes every render
//! of this file as a PNG.

mod common;

use std::f64::consts::{PI, TAU};
use std::time::Instant;

use glam::DVec2;
use terrane_core::field::{Field, FieldKind};
use terrane_core::region::Region;
use terrane_view::camera::Projection;
use terrane_view::globe::{GlobeCamera, GlobeSettings, pick};
use terrane_view::renderer::{Caps, OffscreenTarget, ViewRenderer, ViewSettings};

use common::{FORMAT, GoldenSet, Gpu, SIZE, gpu, iso, render, renderer_with};

/// Planet map size in pixels (2:1) and pixel size in metres.
const MAP_PX: [u32; 2] = [512, 256];
const PIXEL_M: f64 = 100.0;
/// Pixels inside this fraction of the globe outline must show the globe, not the background.
const DISC_FRACTION: f64 = 0.97;

/// The planet: waves of longitude and latitude (continuous across the date line and equal along
/// each pole row), heights about -900 ... +900 m around a sea at 0 m.
fn planet() -> Field {
    let region = Region::on_grid(PIXEL_M, 0, 0, MAP_PX[0], MAP_PX[1]);
    let mut f = Field::new(FieldKind::Height, region);
    for y in 0..MAP_PX[1] {
        for x in 0..MAP_PX[0] {
            let lon = (f64::from(x) + 0.5) / f64::from(MAP_PX[0]) * TAU - PI;
            let lat = (f64::from(y) + 0.5) / f64::from(MAP_PX[1]) * PI - PI / 2.0;
            let h = 600.0 * (3.0 * lon).sin() * lat.cos()
                + 300.0 * (2.0 * lat).sin() * (lon + 1.0).cos()
                + 150.0 * (7.0 * lon + 2.0 * lat).sin() * lat.cos();
            f.set(x, y, 0, h as f32);
        }
    }
    f
}

fn globe_renderer(g: &Gpu) -> ViewRenderer {
    let caps = Caps {
        msaa: 1,
        ..Caps::hardware().with_page_px(128)
    };
    let mut r = renderer_with(g, caps);
    r.set_terrain_field(&planet()).expect("terrain");
    r
}

fn settings() -> ViewSettings {
    ViewSettings {
        globe: Some(GlobeSettings::default()),
        ..ViewSettings::default()
    }
}

/// A framed camera over `(lon, lat)` in degrees.
fn camera(projection: Projection, lon_deg: f64, lat_deg: f64) -> GlobeCamera {
    let mut c = GlobeCamera {
        projection,
        lon_deg,
        lat_deg,
        ..GlobeCamera::default()
    };
    c.frame(1.05, f64::from(SIZE[0]) / f64::from(SIZE[1]));
    c
}

fn render_globe(g: &Gpu, r: &mut ViewRenderer, cam: &GlobeCamera, name: &str) -> Vec<u8> {
    render_globe_with(g, r, cam, &settings(), name)
}

fn render_globe_with(
    g: &Gpu,
    r: &mut ViewRenderer,
    cam: &GlobeCamera,
    s: &ViewSettings,
    name: &str,
) -> Vec<u8> {
    let t = OffscreenTarget::new(&g.device, FORMAT, SIZE);
    r.render_globe(cam, s, &t.view, t.size);
    let px = t.read_rgba8(&g.device, &g.queue).expect("readback");
    if let Ok(dir) = std::env::var("TERRANE_GLOBE_SHOTS") {
        let _ = std::fs::create_dir_all(&dir);
        let png = terrane_testkit::images::encode_png(SIZE[0], SIZE[1], 4, &px).expect("png");
        let _ = std::fs::write(std::path::Path::new(&dir).join(format!("{name}.png")), png);
    }
    px
}

fn pixel(px: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * SIZE[0] + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

/// The clear colour as the target stores it (sRGB bytes of the linear clear colour).
fn background(px: &[u8]) -> [u8; 4] {
    pixel(px, 0, 0)
}

/// The globe outline on screen: centre and radius in pixels of the sea sphere.
fn outline(r: &ViewRenderer, cam: &GlobeCamera) -> (DVec2, f64) {
    let (view, map) = r.globe_view(cam, &settings(), SIZE).expect("globe view");
    let centre = DVec2::new(f64::from(SIZE[0]), f64::from(SIZE[1])) * 0.5;
    let radius = map.radius().min(map.sea_radius());
    let d = view.eye.length();
    let px = match cam.projection {
        Projection::Orthographic => radius / view.pixel_size_at_depth(d),
        Projection::Perspective => {
            let angle = (radius / d).asin();
            angle.tan() / (0.5 * cam.fov_y_deg.to_radians()).tan() * 0.5 * f64::from(SIZE[1])
        }
    };
    (centre, px)
}

/// Pixels inside [`DISC_FRACTION`] of the outline that show the background.
fn holes(px: &[u8], centre: DVec2, radius: f64) -> usize {
    let bg = background(px);
    let mut n = 0;
    for y in 0..SIZE[1] {
        for x in 0..SIZE[0] {
            let p = DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
            if p.distance(centre) < DISC_FRACTION * radius && pixel(px, x, y) == bg {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn the_globe_has_no_hole_from_any_side() {
    let g = gpu();
    let mut r = globe_renderer(&g);
    let sides = [
        ("lon0", 0.0, 0.0),
        ("lon90", 90.0, 0.0),
        ("date_line", 180.0, 0.0),
        ("lon-90", -90.0, 0.0),
        ("north_pole", 0.0, 90.0),
        ("south_pole", 30.0, -90.0),
    ];
    for projection in [Projection::Orthographic, Projection::Perspective] {
        for (name, lon, lat) in sides {
            let cam = camera(projection, lon, lat);
            let px = render_globe(&g, &mut r, &cam, &format!("{name}_{projection:?}"));
            let (centre, radius) = outline(&r, &cam);
            assert!(radius > 40.0, "{name}: the globe is {radius} px");
            assert_eq!(holes(&px, centre, radius), 0, "{name} {projection:?}");
            assert_eq!(
                background(&px),
                pixel(&px, SIZE[0] - 1, SIZE[1] - 1),
                "{name}"
            );
            let stats = r.globe_stats().expect("globe stats");
            assert!(stats.planet_map && stats.nodes > 0, "{stats:?}");
            assert!(stats.sea_nodes > 0, "{name}: the sea is drawn ({stats:?})");
        }
    }
}

#[test]
fn the_flat_view_is_the_same_before_and_after_a_globe_render() {
    let g = gpu();
    let mut r = globe_renderer(&g);
    let cam = iso(&r);
    let before = render(&g, &mut r, &cam, &settings());
    render_globe(
        &g,
        &mut r,
        &camera(Projection::Orthographic, 0.0, 20.0),
        "between",
    );
    let after = render(&g, &mut r, &cam, &ViewSettings::default());
    assert!(before == after, "the flat render changed");
    assert!(
        r.globe_stats().is_none(),
        "no globe stats after a flat render"
    );
}

/// Colour pages of every level: the west half of the map red, the east half blue. The colour
/// steps at longitude 0 (inside the pages) and at the date line (the map edge).
fn upload_red_west_blue_east(r: &mut ViewRenderer) {
    let layout = *r.layout().expect("layout");
    for l in layout.levels() {
        let reg = layout.level_region(l);
        let mut rgba = Vec::with_capacity((reg.w * reg.h * 4) as usize);
        for _ in 0..reg.h {
            for x in 0..reg.w {
                let west = x < reg.w / 2;
                rgba.extend_from_slice(&if west {
                    [220, 40, 40, 255]
                } else {
                    [40, 40, 220, 255]
                });
            }
        }
        for id in layout.pages_of_level(l) {
            let page = layout.extract_page(id, &reg, &rgba, 4).expect("page");
            assert!(r.set_color_page(id, &page).expect("upload"));
        }
    }
}

#[test]
fn colour_pages_keep_their_place_on_the_globe() {
    let g = gpu();
    let mut r = globe_renderer(&g);
    upload_red_west_blue_east(&mut r);
    let red_minus_blue = |px: &[u8]| {
        px.chunks(4)
            .map(|p| f64::from(p[0]) - f64::from(p[2]))
            .sum::<f64>()
    };
    let west = render_globe(
        &g,
        &mut r,
        &camera(Projection::Orthographic, -90.0, 0.0),
        "west",
    );
    let east = render_globe(
        &g,
        &mut r,
        &camera(Projection::Orthographic, 90.0, 0.0),
        "east",
    );
    assert!(red_minus_blue(&west) > 0.0, "the west hemisphere is red");
    assert!(red_minus_blue(&east) < 0.0, "the east hemisphere is blue");
}

/// Pixels of the middle row with a colour between the red and the blue (a blend).
fn blended_pixels(px: &[u8]) -> usize {
    let y = SIZE[1] / 2;
    (0..SIZE[0])
        .filter(|&x| {
            let p = pixel(px, x, y);
            let (red, blue) = (f64::from(p[0]), f64::from(p[2]));
            let t = red / (red + blue).max(1.0);
            (0.3..0.7).contains(&t)
        })
        .count()
}

#[test]
fn colour_blends_across_the_date_line_as_inside_the_map() {
    // Look round 3: the colour pages clamp at the map edge, so the colour stepped in one pixel
    // at the date line where it blends over one map pixel everywhere else.
    let g = gpu();
    let mut r = globe_renderer(&g);
    upload_red_west_blue_east(&mut r);
    let mut s = settings();
    s.display.water = false;
    let close = |lon: f64| {
        let mut c = camera(Projection::Orthographic, lon, 0.0);
        c.ortho_height_r = 0.04;
        c
    };
    let inside = blended_pixels(&render_globe_with(
        &g,
        &mut r,
        &close(0.0),
        &s,
        "colour_lon_0",
    ));
    let seam = blended_pixels(&render_globe_with(
        &g,
        &mut r,
        &close(180.0),
        &s,
        "colour_date_line",
    ));
    assert!(
        inside >= 8,
        "the test sees the blend at longitude 0 ({inside} pixels)"
    );
    assert!(
        seam * 2 >= inside,
        "the colour blends across the date line: {seam} pixels, {inside} at longitude 0"
    );
}

/// The largest mean step between two adjacent columns, against the median step.
fn column_steps(px: &[u8]) -> (f64, f64) {
    let mut steps: Vec<f64> = (0..SIZE[0] - 1)
        .map(|x| {
            (0..SIZE[1])
                .map(|y| {
                    let (a, b) = (pixel(px, x, y), pixel(px, x + 1, y));
                    (0..3)
                        .map(|k| (f64::from(a[k]) - f64::from(b[k])).abs())
                        .sum::<f64>()
                })
                .sum::<f64>()
                / f64::from(SIZE[1])
        })
        .collect();
    steps.sort_by(f64::total_cmp);
    (steps[steps.len() - 1], steps[steps.len() / 2])
}

#[test]
fn shading_has_no_step_at_the_date_line() {
    // Look round 3: the normal reads the height one level pixel to each side; past the date
    // line it read the clamped edge height, not the other side, so the shading stepped there.
    let g = gpu();
    let mut r = globe_renderer(&g);
    let mut s = settings();
    s.display.water = false;
    render_globe_with(
        &g,
        &mut r,
        &camera(Projection::Orthographic, 0.0, 0.0),
        &s,
        "auto",
    );
    let auto = r.globe_stats().expect("stats").relief;
    s.globe = Some(GlobeSettings {
        relief: Some(8.0 * auto),
    });
    let close = |lon: f64| {
        let mut c = camera(Projection::Orthographic, lon, 20.0);
        c.ortho_height_r = 0.1;
        c
    };
    let (seam_max, seam_median) = column_steps(&render_globe_with(
        &g,
        &mut r,
        &close(180.0),
        &s,
        "shading_date_line",
    ));
    let (inside_max, _) = column_steps(&render_globe_with(
        &g,
        &mut r,
        &close(170.0),
        &s,
        "shading_lon_170",
    ));
    eprintln!(
        "date line: max {seam_max:.2}, median {seam_median:.2}; lon 170: max {inside_max:.2}"
    );
    assert!(
        seam_max <= 2.0 * inside_max + 0.1,
        "no shading step at the date line: largest column step {seam_max:.2}, {inside_max:.2} at 170 E"
    );
}

#[test]
fn the_sea_shell_is_the_water_layer() {
    let g = gpu();
    let mut r = globe_renderer(&g);
    let mut dry = settings();
    dry.display.water = false;
    let centre = |px: &[u8]| pixel(px, SIZE[0] / 2, SIZE[1] / 2);
    // Longitude 30 on the equator is land (about +500 m), longitude -30 is sea (about -700 m).
    for (lon, sea) in [(30.0, false), (-30.0, true)] {
        let cam = camera(Projection::Orthographic, lon, 0.0);
        let wet = render_globe(&g, &mut r, &cam, &format!("sea_on_{lon}"));
        assert!(r.globe_stats().expect("stats").sea_nodes > 0);
        let without = render_globe_with(&g, &mut r, &cam, &dry, &format!("sea_off_{lon}"));
        assert_eq!(r.globe_stats().expect("stats").sea_nodes, 0, "Water off");
        assert!(wet != without, "lon {lon}: the sea changes the image");
        assert_eq!(
            centre(&wet) != centre(&without),
            sea,
            "lon {lon}: the centre pixel {:?} / {:?}",
            centre(&wet),
            centre(&without)
        );
        if sea {
            let [red, _, blue, _] = centre(&wet);
            assert!(blue > red, "the sea is blue: {:?}", centre(&wet));
        }
    }
}

/// The sea shell is drawn on its near side only. Between the outline of the sea floor and the
/// outline of the shell nothing hides the far side of the shell; drawn there too, it laid a
/// second, darker sea over the first: a dark ring at the edge of the globe, with a step where
/// the floor ends (look 1). Along a line from the centre to the edge the sea must change
/// smoothly.
#[test]
fn the_sea_shell_has_no_second_layer_at_the_edge() {
    let g = gpu();
    let caps = Caps {
        msaa: 1,
        ..Caps::hardware().with_page_px(128)
    };
    let mut r = renderer_with(&g, caps);
    // A deep sea floor everywhere, far below the shell with a large relief.
    let region = Region::on_grid(PIXEL_M, 0, 0, MAP_PX[0], MAP_PX[1]);
    let mut floor = Field::new(FieldKind::Height, region);
    floor.data_mut().fill(-400.0);
    r.set_terrain_field(&floor).expect("terrain");
    let s = ViewSettings {
        globe: Some(GlobeSettings { relief: Some(2.0) }),
        ..ViewSettings::default()
    };
    let cam = camera(Projection::Orthographic, 0.0, 0.0);
    let px = render_globe_with(&g, &mut r, &cam, &s, "sea_edge");
    let (view, map) = r.globe_view(&cam, &s, SIZE).expect("view");
    let scale = view.pixel_size_at_depth(view.eye.length());
    let sea_px = map.sea_radius() / scale;
    let floor_px = map.radius_at(-400.0) / scale;
    assert!(
        sea_px - floor_px > 6.0,
        "a ring of {sea_px} - {floor_px} px"
    );
    // From the centre outwards in 32 directions, to 2 px inside the shell outline.
    let centre = DVec2::new(f64::from(SIZE[0]), f64::from(SIZE[1])) * 0.5;
    let luma = |p: DVec2| {
        let [r, g, b, _] = pixel(&px, p.x as u32, p.y as u32);
        f64::from(r) * 0.3 + f64::from(g) * 0.59 + f64::from(b) * 0.11
    };
    let mut step: f64 = 0.0;
    for i in 0..32 {
        let a = f64::from(i) / 32.0 * TAU;
        let d = DVec2::new(a.cos(), a.sin());
        let mut prev = luma(centre);
        let mut t = 1.0;
        while t < sea_px - 2.0 {
            let l = luma(centre + d * t);
            step = step.max((l - prev).abs());
            prev = l;
            t += 1.0;
        }
    }
    assert!(step < 20.0, "a step of {step} in the sea towards the edge");
}

/// Shallow sea at the edge of the globe is not a hole. Water shallower than the drawn minimum
/// depth is not drawn (the ground shows there), but near the outline the view ray passes above
/// that ground and leaves the shell with nothing behind: with a large relief the background
/// showed through between the coast and the shell outline (look 2). A floor just under the sea
/// everywhere and a large relief make that gap a ring of several pixels.
#[test]
fn shallow_sea_at_the_edge_is_not_a_hole() {
    let g = gpu();
    let caps = Caps {
        msaa: 1,
        ..Caps::hardware().with_page_px(128)
    };
    let mut r = renderer_with(&g, caps);
    let region = Region::on_grid(PIXEL_M, 0, 0, MAP_PX[0], MAP_PX[1]);
    let mut floor = Field::new(FieldKind::Height, region);
    let mut s = ViewSettings {
        globe: Some(GlobeSettings {
            relief: Some(1000.0),
        }),
        ..ViewSettings::default()
    };
    s.display.water_style.min_depth_m = 1.0;
    let shallow = 0.9;
    floor.data_mut().fill(-shallow);
    r.set_terrain_field(&floor).expect("terrain");
    let cam = camera(Projection::Orthographic, 0.0, 0.0);
    let px = render_globe_with(&g, &mut r, &cam, &s, "sea_shallow_edge");
    let (view, map) = r.globe_view(&cam, &s, SIZE).expect("view");
    let scale = view.pixel_size_at_depth(view.eye.length());
    let sea_px = map.sea_radius() / scale;
    let floor_px = map.radius_at(-f64::from(shallow)) / scale;
    assert!(sea_px - floor_px > 6.0, "a gap of {sea_px} - {floor_px} px");
    let centre = DVec2::new(f64::from(SIZE[0]), f64::from(SIZE[1])) * 0.5;
    let bg = background(&px);
    let mut n = 0;
    for y in 0..SIZE[1] {
        for x in 0..SIZE[0] {
            let p = DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
            if p.distance(centre) < sea_px - 1.5 && pixel(&px, x, y) == bg {
                n += 1;
            }
        }
    }
    assert_eq!(n, 0, "{n} background pixels inside the sea outline");
}

#[test]
fn picking_the_view_centre_finds_the_camera_point() {
    let g = gpu();
    let r = globe_renderer(&g);
    let f = planet();
    for (lon, lat) in [(0.0, 0.0), (135.0, 40.0), (-170.0, -60.0)] {
        let cam = camera(Projection::Perspective, lon, lat);
        let (view, map) = r.globe_view(&cam, &settings(), SIZE).expect("view");
        let height_at = |xy: DVec2| {
            let (x, y) = ((xy.x / PIXEL_M) as i64, (xy.y / PIXEL_M) as i64);
            f64::from(f.get_clamped(x, y, 0))
        };
        let centre = DVec2::new(f64::from(SIZE[0]), f64::from(SIZE[1])) * 0.5;
        let (xy, _) = pick(&view, &map, centre, 0.0, height_at).expect("hit");
        let (plon, plat) = map.lon_lat(xy);
        let dlon = (plon.to_degrees() - lon + 540.0).rem_euclid(360.0) - 180.0;
        assert!(dlon.abs() < 1.0, "lon {lon}: {}", plon.to_degrees());
        assert!((plat.to_degrees() - lat).abs() < 1.0, "lat {lat}");
    }
}

/// The share of the outline that is soft, of 720 rays from the screen centre: walking in from
/// the edge of the image, the first pixel that is not the background must lie between the
/// background and the globe 3 pixels further in (partly covered), not be the globe colour
/// already (a hard step of the staircase). Rays whose globe colour is near the background (the
/// night side) are left out; the second value is how many rays were measured.
fn soft_outline_share(px: &[u8]) -> (f64, usize, Vec<f64>) {
    let bg = background(px);
    // In linear light (the target stores sRGB): coverage blends light.
    let lin = |v: u8| {
        let c = f64::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let dist = |a: [u8; 4], b: [u8; 4]| -> f64 {
        (0..3).map(|i| (lin(a[i]) - lin(b[i])).abs()).sum::<f64>() * 255.0
    };
    let centre = DVec2::new(f64::from(SIZE[0]), f64::from(SIZE[1])) * 0.5;
    let at = |p: DVec2| pixel(px, p.x.floor() as u32, p.y.floor() as u32);
    let (mut soft, mut measured) = (0, 0);
    let mut radii = Vec::new();
    for i in 0..720 {
        let a = f64::from(i) / 720.0 * TAU;
        let d = DVec2::new(a.cos(), a.sin());
        // From the edge of the image inwards to the first pixel that is not the background.
        let tx = if d.x.abs() > 1e-9 {
            (centre.x - 1.0) / d.x.abs()
        } else {
            f64::INFINITY
        };
        let ty = if d.y.abs() > 1e-9 {
            (centre.y - 1.0) / d.y.abs()
        } else {
            f64::INFINITY
        };
        let mut t = tx.min(ty);
        // A ray that starts on the globe (it reaches the image edge) has no outline to measure.
        if dist(at(centre + d * t), bg) > 1.0 {
            continue;
        }
        while t > 4.0 && dist(at(centre + d * t), bg) <= 1.0 {
            t -= 0.25;
        }
        if t <= 4.0 {
            continue;
        }
        radii.push(t);
        let first = at(centre + d * t);
        let inside = at(centre + d * (t - 3.0));
        let contrast = dist(inside, bg);
        if contrast < 30.0 {
            continue;
        }
        measured += 1;
        if dist(first, bg) < 0.8 * contrast {
            soft += 1;
        }
    }
    (f64::from(soft) / measured.max(1) as f64, measured, radii)
}

/// The outline of the globe is anti-aliased without multisampling (the software adapter): the
/// pixels it crosses are partly globe, partly background, so it is not a staircase. Also with a
/// large relief, where mountains make the outline.
#[test]
fn the_outline_is_smooth_without_multisampling() {
    let g = gpu();
    let mut r = globe_renderer(&g);
    assert_eq!(r.caps().msaa, 1);
    let high = ViewSettings {
        globe: Some(GlobeSettings { relief: Some(4.0) }),
        ..ViewSettings::default()
    };
    for (name, cam, s) in [
        (
            "edge_ortho",
            camera(Projection::Orthographic, 30.0, 20.0),
            settings(),
        ),
        (
            "edge_persp",
            camera(Projection::Perspective, 180.0, 35.0),
            settings(),
        ),
        (
            "edge_mountains",
            camera(Projection::Orthographic, 100.0, -10.0),
            high,
        ),
    ] {
        let px = render_globe_with(&g, &mut r, &cam, &s, name);
        // Without relief the outline is the sea sphere, a circle of a known size.
        let expected_radius = s
            .globe
            .as_ref()
            .and_then(|gl| gl.relief)
            .is_none()
            .then(|| outline(&r, &cam).1);
        let (share, measured, radii) = soft_outline_share(&px);
        println!(
            "{name}: {:.0} % of {measured} outline rays are soft",
            share * 100.0
        );
        assert!(
            measured >= 200,
            "{name}: only {measured} outline rays measured"
        );
        assert!(
            share >= 0.8,
            "{name}: {:.0} % of the outline is soft",
            share * 100.0
        );
        // The disc keeps its size and shape: no halo outside it, no shrunken globe.
        let min = radii.iter().copied().fold(f64::INFINITY, f64::min);
        let max = radii.iter().copied().fold(0.0, f64::max);
        let mean = radii.iter().sum::<f64>() / radii.len() as f64;
        println!("{name}: outline radius {min:.2} .. {max:.2} px, mean {mean:.2} px");
        if let Some(expected) = expected_radius {
            assert!(
                (mean - expected).abs() <= 1.5,
                "{name}: outline radius {mean:.2} px, expected {expected:.2} px"
            );
            assert!(
                max - min <= 3.0,
                "{name}: the outline is not round ({min:.2} .. {max:.2} px)"
            );
        }
        // No background shows through inside the disc, and the target stays opaque.
        let centre = DVec2::new(f64::from(SIZE[0]), f64::from(SIZE[1])) * 0.5;
        let hole_count = holes(&px, centre, (min - 3.0) / DISC_FRACTION);
        assert_eq!(
            hole_count, 0,
            "{name}: {hole_count} background pixels inside the globe"
        );
        assert!(
            px.chunks_exact(4).all(|p| p[3] == 255),
            "{name}: pixels that are not opaque"
        );
    }
}

#[test]
fn globe_goldens() {
    let g = gpu();
    let mut r = globe_renderer(&g);
    let shots = [
        (
            "ortho_lon30_lat20",
            camera(Projection::Orthographic, 30.0, 20.0),
        ),
        (
            "persp_date_line",
            camera(Projection::Perspective, 180.0, 35.0),
        ),
    ];
    for (name, cam) in shots {
        let px = render_globe(&g, &mut r, &cam, name);
        common::check_golden(&g, GoldenSet::Globe, name, &px);
    }
}

#[test]
fn a_globe_frame_is_quick() {
    let g = gpu();
    let mut r = globe_renderer(&g);
    let cam = camera(Projection::Perspective, 20.0, 30.0);
    render_globe(&g, &mut r, &cam, "warm_up");
    let t = Instant::now();
    const FRAMES: u32 = 3;
    for _ in 0..FRAMES {
        render_globe(&g, &mut r, &cam, "timed");
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0 / f64::from(FRAMES);
    println!("globe frame: {ms:.1} ms, {:?}", r.stats());
    // A loose bound for the software adapter: the globe draws about as many nodes as the flat
    // view.
    assert!(r.stats().triangles <= r.caps().triangle_budget.max(1) * 2);
}
