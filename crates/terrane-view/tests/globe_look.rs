//! A look sheet of the Globe view on a real planet map (not a golden: a person looks at it).
//!
//! Ignored by default. Make the data with the CLI from a project with Sphere Noise
//! (`form3d.sphere_noise`) into Water Bodies (`water.water_bodies`) into Palette Map
//! (`color.palette_map`) on a 2:1 world:
//!
//! ```text
//! terrane eval planet.terrane --node water.water_bodies:height --res 2048 --out height.exr --no-hillshade
//! terrane eval planet.terrane --node water.water_bodies:water_depth --res 2048 --out depth.exr --no-hillshade
//! terrane eval planet.terrane --node color.palette_map --res 2048 --out color.png --no-hillshade
//! ```
//!
//! and run:
//!
//! ```text
//! TERRANE_GLOBE_LOOK=<data dir> TERRANE_GLOBE_LOOK_OUT=<out dir> \
//!   cargo test -p terrane-view --test globe_look -- --ignored --nocapture
//! ```
//!
//! The data folder holds `height.exr`, `depth.exr`, `color.png` (as above, north first) and
//! `meta.txt` (`width_m sea_m`), and optionally `square_h.exr` with `square_meta.txt`
//! (`width_m sea_m`), a square terrain for the case that is not 2:1. Every render is written as
//! a PNG into the out folder; `TERRANE_GLOBE_LOOK_DIAG=1` adds views with 4x relief.

mod common;

use std::path::{Path, PathBuf};
use std::time::Instant;

use terrane_core::field::{Field, FieldKind};
use terrane_core::io::image_in::{ChannelSel, read_image};
use terrane_core::region::Region;
use terrane_view::camera::{Camera, Projection};
use terrane_view::globe::{GlobeCamera, GlobeSettings};
use terrane_view::renderer::{Caps, OffscreenTarget, ViewRenderer, ViewSettings};
use terrane_view::water::WaterInput;

use common::{FORMAT, Gpu, gpu, renderer_with};

fn meta(dir: &Path, name: &str) -> (f64, f32) {
    let s = std::fs::read_to_string(dir.join(name)).expect("meta");
    let v: Vec<f64> = s
        .split_whitespace()
        .map(|t| t.parse().expect("number"))
        .collect();
    (v[0], v[1] as f32)
}

fn field(path: &Path, width_m: f64) -> Field {
    let img = read_image(path).expect("image");
    let px = width_m / f64::from(img.w);
    let region = Region::on_grid(px, 0, 0, img.w, img.h);
    img.to_field(FieldKind::Height, region, ChannelSel::Index(0))
        .expect("field")
}

/// Colour pages of every level from an sRGB RGBA8 picture (north first), box filtered.
fn upload_colour(r: &mut ViewRenderer, path: &Path) {
    let img = read_image(path).expect("colour");
    let (w, h) = (img.w as usize, img.h as usize);
    let c = img.channels as usize;
    // Bytes, south first (the field row order).
    let mut base = vec![0f32; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            for k in 0..4 {
                let v = if k < c {
                    img.data[((h - 1 - y) * w + x) * c + k]
                } else {
                    1.0
                };
                // read_image gives 0..1 of the file's (sRGB) values.
                base[(y * w + x) * 4 + k] = v * 255.0;
            }
        }
    }
    let layout = *r.layout().expect("layout");
    for l in layout.levels() {
        let reg = layout.level_region(l);
        let f = 1usize << (l - layout.min_level);
        let (lw, lh) = (reg.w as usize, reg.h as usize);
        let mut rgba = vec![0u8; lw * lh * 4];
        for y in 0..lh {
            for x in 0..lw {
                for k in 0..4 {
                    let (mut s, mut n) = (0.0f32, 0.0f32);
                    for dy in 0..f {
                        for dx in 0..f {
                            let (sx, sy) = (x * f + dx, y * f + dy);
                            if sx < w && sy < h {
                                s += base[(sy * w + sx) * 4 + k];
                                n += 1.0;
                            }
                        }
                    }
                    rgba[(y * lw + x) * 4 + k] = (s / n.max(1.0)).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        for id in layout.pages_of_level(l) {
            let page = layout.extract_page(id, &reg, &rgba, 4).expect("page");
            r.set_color_page(id, &page).expect("upload");
        }
    }
}

struct Out {
    dir: PathBuf,
}

impl Out {
    fn save(&self, name: &str, size: [u32; 2], px: &[u8]) {
        let png = terrane_testkit::images::encode_png(size[0], size[1], 4, px).expect("png");
        std::fs::write(self.dir.join(format!("{name}.png")), png).expect("write");
    }
}

fn globe(
    g: &Gpu,
    r: &mut ViewRenderer,
    cam: &GlobeCamera,
    s: &ViewSettings,
    size: [u32; 2],
) -> Vec<u8> {
    let t = OffscreenTarget::new(&g.device, FORMAT, size);
    r.render_globe(cam, s, &t.view, t.size);
    t.read_rgba8(&g.device, &g.queue).expect("readback")
}

fn flat(g: &Gpu, r: &mut ViewRenderer, cam: &Camera, s: &ViewSettings, size: [u32; 2]) -> Vec<u8> {
    let t = OffscreenTarget::new(&g.device, FORMAT, size);
    r.render(cam, s, &t.view, t.size);
    t.read_rgba8(&g.device, &g.queue).expect("readback")
}

fn cam(projection: Projection, lon: f64, lat: f64, aspect: f64) -> GlobeCamera {
    let mut c = GlobeCamera {
        projection,
        lon_deg: lon,
        lat_deg: lat,
        ..GlobeCamera::default()
    };
    c.frame(1.05, aspect);
    c
}

#[test]
#[ignore = "a look sheet: needs TERRANE_GLOBE_LOOK data from the CLI"]
fn globe_look_sheet() {
    let Ok(data) = std::env::var("TERRANE_GLOBE_LOOK") else {
        eprintln!("TERRANE_GLOBE_LOOK is not set");
        return;
    };
    let data = PathBuf::from(data);
    let out = Out {
        dir: PathBuf::from(std::env::var("TERRANE_GLOBE_LOOK_OUT").expect("out dir")),
    };
    std::fs::create_dir_all(&out.dir).expect("out dir");
    let g = gpu();
    let caps = Caps {
        msaa: 1,
        ..Caps::hardware()
    };
    let mut r = renderer_with(&g, caps);
    let (width_m, sea) = meta(&data, "meta.txt");
    let height = field(&data.join("height.exr"), width_m);
    let depth = field(&data.join("depth.exr"), width_m);
    r.set_terrain_field(&height).expect("terrain");
    upload_colour(&mut r, &data.join("color.png"));
    r.set_water(Some(WaterInput::new(&depth, &height)));

    let size = [640, 400];
    let aspect = 640.0 / 400.0;
    let mut s = ViewSettings {
        globe: Some(GlobeSettings::default()),
        ..ViewSettings::default()
    };
    s.display.sea_level_m = sea;
    let mut flat_s = s;
    flat_s.globe = None;

    // The flat view first, then again after the globe renders: the two must be equal.
    let flat_cam = Camera::isometric(r.scene_bounds(), aspect);
    let flat_before = flat(&g, &mut r, &flat_cam, &flat_s, size);
    out.save("flat", size, &flat_before);

    for (name, lon, lat) in [
        ("lon_0", 0.0, 10.0),
        ("lon_90", 90.0, 10.0),
        ("lon_180", 180.0, 10.0),
        ("lon_-90", -90.0, 10.0),
        ("north_pole", 0.0, 90.0),
        ("south_pole", 0.0, -90.0),
    ] {
        let c = cam(Projection::Perspective, lon, lat, aspect);
        let px = globe(&g, &mut r, &c, &s, size);
        println!("{name}: {:?}", r.globe_stats());
        out.save(name, size, &px);
    }
    // Ortho views of the poles, close (cracks and pinch show best straight down).
    for (name, lat) in [("north_pole_close", 90.0), ("south_pole_close", -90.0)] {
        let mut c = cam(Projection::Orthographic, 0.0, lat, aspect);
        c.ortho_height_r = 0.6;
        out.save(name, size, &globe(&g, &mut r, &c, &s, size));
    }
    // The date line, close.
    let mut c = cam(Projection::Perspective, 180.0, 20.0, aspect);
    c.distance_r = 1.6;
    c.fov_y_deg = 30.0;
    out.save("date_line_close", size, &globe(&g, &mut r, &c, &s, size));
    let mut c = cam(Projection::Orthographic, 180.0, 0.0, aspect);
    c.ortho_height_r = 0.25;
    out.save("date_line_ortho", size, &globe(&g, &mut r, &c, &s, size));

    // The mountains at the upper limb: a large render, cropped.
    let big = [1920, 1200];
    let mut c = cam(Projection::Orthographic, -32.0, -45.0, 1.6);
    c.ortho_height_r = 2.2;
    let px = globe(&g, &mut r, &c, &s, big);
    out.save("horizon_full", big, &px);

    // Relief: Auto, none and 4x Auto.
    let auto = r.globe_stats().expect("stats").relief;
    for (name, k) in [("relief_0", 0.0), ("relief_4x", 4.0 * auto)] {
        let mut rs = s;
        rs.globe = Some(GlobeSettings { relief: Some(k) });
        let c = cam(Projection::Orthographic, -32.0, -45.0, 1.6);
        let mut c2 = c;
        c2.ortho_height_r = 2.2;
        out.save(name, big, &globe(&g, &mut r, &c2, &rs, big));
    }
    // Diagnostics: the poles on the limb with 4x relief, with and without water.
    if std::env::var("TERRANE_GLOBE_LOOK_DIAG").is_ok() {
        let auto4 = Some(GlobeSettings {
            relief: Some(4.0 * auto),
        });
        for (name, lon, lat, water) in [
            ("diag_limb_n", -32.0, 0.0, true),
            ("diag_limb_n_dry", -32.0, 0.0, false),
            ("diag_limb_n_150", 150.0, 0.0, true),
            ("diag_top_n", -32.0, 89.0, true),
            ("diag_r4_dry", -32.0, -45.0, false),
            ("diag_r4_wet", -32.0, -45.0, true),
            ("diag_r4_north", -100.0, 60.0, true),
            ("diag_r4_south", 60.0, -60.0, true),
            ("diag_r4_date_line", 180.0, 30.0, true),
        ] {
            let mut ds = s;
            ds.globe = auto4;
            ds.display.water = water;
            let mut c = cam(Projection::Orthographic, lon, lat, 1.6);
            c.ortho_height_r = 2.2;
            out.save(name, big, &globe(&g, &mut r, &c, &ds, big));
        }
        let mut ds = s;
        ds.globe = auto4;
        let mut c = cam(Projection::Orthographic, -32.0, -45.0, 1.6);
        c.ortho_height_r = 2.2;
        r.set_water(None);
        out.save("diag_r4_nomap", big, &globe(&g, &mut r, &c, &ds, big));
        ds.clear = [1.0, 0.0, 1.0, 1.0];
        out.save("diag_r4_magenta", big, &globe(&g, &mut r, &c, &ds, big));
        r.set_water(Some(WaterInput::new(&depth, &height)));
        // The date line close and dry: the colour alone (no relief), and the relief alone
        // (a renderer without colour pages), to tell a colour step from a shading step.
        let mut c = cam(Projection::Orthographic, 180.0, 25.0, 1.6);
        c.ortho_height_r = 0.15;
        let mut ds = s;
        ds.display.water = false;
        ds.globe = Some(GlobeSettings { relief: Some(0.0) });
        out.save(
            "diag_date_line_colour",
            big,
            &globe(&g, &mut r, &c, &ds, big),
        );
        ds.globe = auto4;
        let mut grey = renderer_with(&g, caps);
        grey.set_terrain_field(&height).expect("terrain");
        out.save(
            "diag_date_line_relief",
            big,
            &globe(&g, &mut grey, &c, &ds, big),
        );
    }
    // The highest range (near 180 E, 25 N) on the upper limb, with Auto and 4x relief, and
    // close views without water (the land surface alone shows cracks and pinch best).
    for (name, k) in [("range_limb", auto), ("range_limb_4x", 4.0 * auto)] {
        let mut rs = s;
        rs.globe = Some(GlobeSettings { relief: Some(k) });
        let mut c = cam(Projection::Orthographic, 180.0, -50.0, 1.6);
        c.ortho_height_r = 2.2;
        out.save(name, big, &globe(&g, &mut r, &c, &rs, big));
    }
    for (name, lon, lat, h) in [
        ("north_pole_dry_close", 0.0, 90.0, 0.3),
        ("south_pole_dry_close", 0.0, -90.0, 0.3),
        ("date_line_dry_close", 180.0, 25.0, 0.15),
    ] {
        let mut rs = s;
        rs.globe = Some(GlobeSettings {
            relief: Some(4.0 * auto),
        });
        rs.display.water = false;
        let mut c = cam(Projection::Orthographic, lon, lat, 1.6);
        c.ortho_height_r = h;
        out.save(name, big, &globe(&g, &mut r, &c, &rs, big));
    }
    // An orbit for a video: TERRANE_GLOBE_LOOK_ORBIT=<frames> writes orbit/frame_NNNN.png, one
    // turn round the globe at 960 x 540 with the latitude swinging between 0 and 30 degrees.
    if let Some(frames) = std::env::var("TERRANE_GLOBE_LOOK_ORBIT")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
    {
        write_orbit(&g, &mut r, &s, &out, frames);
    }
    // Water off.
    let mut dry = s;
    dry.display.water = false;
    let c = cam(Projection::Perspective, 0.0, 10.0, aspect);
    out.save("lon_0_dry", size, &globe(&g, &mut r, &c, &dry, size));

    let flat_after = flat(&g, &mut r, &flat_cam, &flat_s, size);
    assert!(
        flat_before == flat_after,
        "the flat render changed after the globe"
    );

    // A square terrain on the globe.
    if data.join("square_h.exr").exists() {
        let (w, sea) = meta(&data, "square_meta.txt");
        let h = field(&data.join("square_h.exr"), w);
        let mut r = renderer_with(&g, caps);
        r.set_terrain_field(&h).expect("terrain");
        let mut s = s;
        s.display.sea_level_m = sea;
        for (name, lon, lat) in [("square_lon_0", 0.0, 20.0), ("square_north", 0.0, 90.0)] {
            let c = cam(Projection::Perspective, lon, lat, aspect);
            let px = globe(&g, &mut r, &c, &s, size);
            println!("{name}: {:?}", r.globe_stats());
            out.save(name, size, &px);
        }
    }
}

/// One turn of the camera round the globe, `frames` pictures into `<out>/orbit`.
fn write_orbit(g: &Gpu, r: &mut ViewRenderer, s: &ViewSettings, out: &Out, frames: u32) {
    const SIZE: [u32; 2] = [960, 540];
    let orbit = Out {
        dir: out.dir.join("orbit"),
    };
    std::fs::create_dir_all(&orbit.dir).expect("orbit dir");
    for i in 0..frames {
        let turn = f64::from(i) / f64::from(frames);
        let lon = -180.0 + 360.0 * turn;
        let lat = 15.0 + 15.0 * (std::f64::consts::TAU * turn).sin();
        let c = cam(Projection::Perspective, lon, lat, 960.0 / 540.0);
        orbit.save(&format!("frame_{i:04}"), SIZE, &globe(g, r, &c, s, SIZE));
    }
}

/// Mean time of `frames` renders after one warm-up render (ms).
fn mean_frame_ms(frames: u32, mut render: impl FnMut()) -> f64 {
    render();
    let start = Instant::now();
    for _ in 0..frames {
        render();
    }
    start.elapsed().as_secs_f64() * 1000.0 / f64::from(frames)
}

#[test]
#[ignore = "a measurement: needs a large planet map from the CLI"]
fn globe_frame_time_on_a_large_map() {
    // TERRANE_GLOBE_TIME=<height EXR of a 2:1 map>, TERRANE_GLOBE_TIME_WIDTH_M=<its width>.
    let Ok(path) = std::env::var("TERRANE_GLOBE_TIME") else {
        eprintln!("TERRANE_GLOBE_TIME is not set");
        return;
    };
    let width_m: f64 = std::env::var("TERRANE_GLOBE_TIME_WIDTH_M")
        .expect("width")
        .parse()
        .expect("number");
    /// The software frame time the UI harness uses for the triangle budget (ms).
    const HARNESS_FRAME_MS: f64 = 35.0;
    const FRAMES: u32 = 5;
    let size: [u32; 2] = match std::env::var("TERRANE_GLOBE_TIME_SIZE") {
        Ok(v) => {
            let (w, h) = v.split_once('x').expect("WxH");
            [w.parse().expect("width"), h.parse().expect("height")]
        }
        Err(_) => [800, 500],
    };
    let g = gpu();
    let mut r = renderer_with(&g, Caps::software(Some(HARNESS_FRAME_MS)));
    let height = field(Path::new(&path), width_m);
    r.set_terrain_field(&height).expect("terrain");
    let globe_settings = ViewSettings {
        globe: Some(GlobeSettings::default()),
        ..ViewSettings::default()
    };
    let flat_settings = ViewSettings::default();
    let aspect = f64::from(size[0]) / f64::from(size[1]);
    let flat_cam = Camera::isometric(r.scene_bounds(), aspect);
    let globe_cam = cam(Projection::Perspective, 20.0, 30.0, aspect);
    let target = OffscreenTarget::new(&g.device, FORMAT, size);
    let flat_ms = mean_frame_ms(FRAMES, || {
        r.render(&flat_cam, &flat_settings, &target.view, target.size);
        target.read_rgba8(&g.device, &g.queue).expect("readback");
    });
    let flat_stats = r.stats();
    let globe_ms = mean_frame_ms(FRAMES, || {
        r.render_globe(&globe_cam, &globe_settings, &target.view, target.size);
        target.read_rgba8(&g.device, &g.queue).expect("readback");
    });
    println!(
        "map {} x {} px, {size:?}: flat {flat_ms:.1} ms ({:?}), globe {globe_ms:.1} ms ({:?}, {:?})",
        height.w(),
        height.region.h,
        flat_stats,
        r.stats(),
        r.globe_stats()
    );
}
