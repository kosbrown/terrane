//! Headless renders of the viewport renderer on the machine's Vulkan adapter (lavapipe here).
//!
//! Owner: V1. Run with `tools/agent-env.sh V1 app -- cargo test -p terrane-view --test render
//! -- --test-threads=1` (one device per test; `LP_NUM_THREADS=2` from agent-env).
//!
//! Goldens live in `tests/golden/` with `manifest.json` (the adapter's driver string, e.g. the
//! Mesa version, and `LP_NUM_THREADS`). A test whose driver differs from the manifest is skipped
//! (printed), not failed (plan 2.7). `TERRANE_BLESS=1` writes the goldens and the manifest.
//! On a mismatch the actual image is written next to the golden as `<name>.actual.png`.

use std::path::PathBuf;
use std::time::Instant;

use glam::{DVec2, DVec3};
use terrane_core::field::Field;
use terrane_core::region::{DRect, Region};
use terrane_core::world::WorldInfo;
use terrane_light::horizon::{HorizonParams, horizon_scan};
use terrane_light::pick::Picker;
use terrane_light::sky::Atmosphere;
use terrane_light::sun_pos::SunDir;
use terrane_light::sun_sweep::{SunShadowParams, sun_shadow};
use terrane_testkit::fixtures::{Terrain, terrain};
use terrane_testkit::golden::bless_requested;
use terrane_testkit::images::encode_png;
use terrane_view::camera::{Camera, Projection};
use terrane_view::lighting::SkyLighting;
use terrane_view::pages::PageId;
use terrane_view::renderer::{
    Caps, OffscreenTarget, ViewRenderer, ViewSettings, device_descriptor,
};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const SIZE: [u32; 2] = [320, 200];

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    info: wgpu::AdapterInfo,
}

/// The first Vulkan adapter (lavapipe here) with the viewport's device descriptor.
fn gpu() -> Gpu {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::None,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))
    .expect("a Vulkan adapter (lavapipe: VK_ICD_FILENAMES)");
    let info = adapter.get_info();
    let (device, queue) =
        pollster::block_on(adapter.request_device(&device_descriptor())).expect("device");
    Gpu {
        device,
        queue,
        info,
    }
}

fn world() -> WorldInfo {
    WorldInfo {
        rect: DRect::new(DVec2::ZERO, DVec2::splat(16384.0)),
        ..WorldInfo::default()
    }
}

fn height(t: Terrain) -> Field {
    terrain(t, 3, &world(), Region::on_grid(64.0, 0, 0, 256, 256))
}

/// Sun shadow and sky visibility of a field (terrane-light CPU kernels), as the viewport panel
/// computes them.
fn light_maps(h: &Field, sun: SunDir) -> (Field, Field) {
    let hp = HorizonParams::for_quality(terrane_core::ctx::Quality::Preview, 2000.0);
    let ao = horizon_scan(h, h.region, None, &hp, None).expect("ao").ao;
    let lit = sun_shadow(h, h.region, None, &SunShadowParams::new(sun), None).expect("lit");
    (ao, lit)
}

fn sun() -> SunDir {
    SunDir::new(300.0, 35.0)
}

fn renderer(g: &Gpu, page_px: u32) -> ViewRenderer {
    let caps = Caps::hardware().with_page_px(page_px);
    let caps = Caps { msaa: 1, ..caps };
    let mut r = ViewRenderer::new(&g.device, &g.queue, FORMAT, caps);
    r.set_lighting(SkyLighting::new(sun(), Atmosphere::default()));
    r
}

fn render(g: &Gpu, r: &mut ViewRenderer, cam: &Camera, s: &ViewSettings) -> Vec<u8> {
    let t = OffscreenTarget::new(&g.device, FORMAT, SIZE);
    r.render(cam, s, &t.view, t.size);
    let px = t.read_rgba8(&g.device, &g.queue).expect("readback");
    // TERRANE_VIEW_DUMP=<dir> writes every render (debugging).
    if let Ok(dir) = std::env::var("TERRANE_VIEW_DUMP") {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let name = std::thread::current()
            .name()
            .unwrap_or("render")
            .replace("::", "_");
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(
            PathBuf::from(dir).join(format!("{name}_{n:03}.png")),
            encode_png(SIZE[0], SIZE[1], 4, &px).expect("png"),
        );
    }
    px
}

fn iso(r: &ViewRenderer) -> Camera {
    Camera::isometric(r.scene_bounds(), SIZE[0] as f64 / SIZE[1] as f64)
}

fn perspective(r: &ViewRenderer) -> Camera {
    let mut c = iso(r);
    c.projection = Projection::Perspective;
    c.azimuth_deg = 20.0;
    c.elevation_deg = 22.0;
    c.frame(r.scene_bounds(), SIZE[0] as f64 / SIZE[1] as f64);
    c.distance *= 0.55;
    c
}

/// Largest channel difference and the number of pixels differing by more than `tol`.
fn diff(a: &[u8], b: &[u8], tol: u8) -> (u8, usize) {
    let mut max = 0u8;
    let mut n = 0;
    for (p, q) in a.chunks(4).zip(b.chunks(4)) {
        let d = p
            .iter()
            .zip(q)
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap_or(0);
        max = max.max(d);
        if d > tol {
            n += 1;
        }
    }
    (max, n)
}

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn manifest_driver(g: &Gpu) -> String {
    format!(
        "{} | {} | {}",
        g.info.name, g.info.driver, g.info.driver_info
    )
}

fn decode_png(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let d = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut r = d.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    buf.truncate(info.buffer_size());
    Some((info.width, info.height, buf))
}

/// Compares an image with its golden; `false` if skipped (driver mismatch).
fn check_golden(g: &Gpu, name: &str, px: &[u8]) -> bool {
    let dir = golden_dir();
    let man = dir.join("manifest.json");
    let driver = manifest_driver(g);
    let lp = std::env::var("LP_NUM_THREADS").unwrap_or_default();
    let png_path = dir.join(format!("{name}.png"));
    if bless_requested() {
        std::fs::create_dir_all(&dir).expect("golden dir");
        let m = serde_manifest(&driver, &lp);
        std::fs::write(&man, m).expect("manifest");
        std::fs::write(&png_path, encode_png(SIZE[0], SIZE[1], 4, px).expect("png"))
            .expect("golden");
        println!("blessed {name}");
        return true;
    }
    let m = std::fs::read_to_string(&man).expect("tests/golden/manifest.json (bless first)");
    if !m.contains(&format!("\"driver\": {:?}", driver)) {
        println!("SKIPPED golden {name}: driver `{driver}` differs from the manifest");
        return false;
    }
    let bytes = std::fs::read(&png_path).expect("golden png (run with TERRANE_BLESS=1)");
    let (w, h, gold) = decode_png(&bytes).expect("golden is RGBA8 PNG");
    assert_eq!([w, h], SIZE, "golden size");
    let (max, n) = diff(px, &gold, 2);
    if n > 0 {
        let actual = dir.join(format!("{name}.actual.png"));
        let _ = std::fs::write(&actual, encode_png(SIZE[0], SIZE[1], 4, px).expect("png"));
        panic!("golden {name}: {n} pixels differ by more than 2/255 (max {max}); see {actual:?}");
    }
    println!("golden {name}: match (max difference {max}/255)");
    true
}

fn serde_manifest(driver: &str, lp: &str) -> String {
    format!(
        "{{\n  \"driver\": {driver:?},\n  \"lp_num_threads\": {lp:?},\n  \"note\": \"viewport goldens are skipped when the driver differs (plan 2.7)\"\n}}\n"
    )
}

fn distinct_colours(px: &[u8]) -> usize {
    let mut v: Vec<[u8; 4]> = px.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
    v.sort_unstable();
    v.dedup();
    v.len()
}

#[test]
fn device_creation_requests_no_optional_feature() {
    let g = gpu();
    assert_eq!(g.device.features(), wgpu::Features::empty());
    assert_eq!(
        device_descriptor().required_features,
        wgpu::Features::empty()
    );
    println!(
        "adapter: {} ({:?}, {:?})",
        manifest_driver(&g),
        g.info.device_type,
        g.info.backend
    );
}

#[test]
fn software_mode_is_chosen_on_a_cpu_adapter() {
    let g = gpu();
    let caps = Caps::for_adapter(&g.info, None);
    if g.info.device_type == wgpu::DeviceType::Cpu {
        assert!(caps.software);
        assert_eq!(caps.max_texture_px, 4096);
        assert_eq!(caps.render_scale, 0.5);
        assert_eq!(caps.msaa, 1);
        assert_eq!(caps.triangle_budget, 150_000);
        // The 4K cap: an 8K terrain keeps level 1 as its finest level.
        let mut r = ViewRenderer::new(&g.device, &g.queue, FORMAT, caps);
        let l = r
            .set_terrain_layout(Region::on_grid(1.0, 0, 0, 8192, 8192))
            .expect("layout");
        assert_eq!(l.min_level, 1);
        let f = Field::new(
            terrane_core::field::FieldKind::Height,
            Region::on_grid(1.0, 0, 0, 2052, 2052),
        );
        assert!(
            !r.set_terrain_page(PageId::new(0, 0, 0), &f)
                .expect("ignored")
        );
        // A measured frame time sets the budget.
        assert_eq!(
            Caps::for_adapter(&g.info, Some(40.0)).triangle_budget,
            75_000
        );
    } else {
        println!(
            "adapter is not a Cpu adapter ({:?}); software check skipped",
            g.info.device_type
        );
    }
}

#[test]
fn three_terrains_match_their_goldens() {
    let g = gpu();
    let mut checked = 0;
    for (name, t) in [
        ("rolling", Terrain::Rolling),
        ("compact_hill", Terrain::CompactHill),
        ("ridges", Terrain::Ridges),
    ] {
        let mut r = renderer(&g, 128);
        let h = height(t);
        r.set_terrain_field(&h).expect("terrain");
        let (ao, lit) = light_maps(&h, sun());
        r.set_light_maps(Some(&ao), Some(&lit));
        let s = ViewSettings::default();
        for (view, cam) in [("iso", iso(&r)), ("persp", perspective(&r))] {
            let px = render(&g, &mut r, &cam, &s);
            assert!(distinct_colours(&px) > 100, "{name} {view} has an image");
            if check_golden(&g, &format!("{name}_{view}"), &px) {
                checked += 1;
            }
        }
    }
    println!("{checked} of 6 goldens compared");
}

#[test]
fn render_across_page_boundaries_equals_single_page_render() {
    let g = gpu();
    let h = height(Terrain::Ridges);
    let mut one = renderer(&g, 256);
    one.set_terrain_field(&h).expect("terrain");
    let mut many = renderer(&g, 64);
    many.set_terrain_field(&h).expect("terrain");
    // Colour pages of every level (a pattern of the level pixel) and light maps, on both.
    let (ao, lit) = light_maps(&h, sun());
    for r in [&mut one, &mut many] {
        let layout = *r.layout().expect("layout");
        for l in layout.levels() {
            let reg = layout.level_region(l);
            let mut rgba = Vec::with_capacity((reg.w * reg.h * 4) as usize);
            for y in 0..reg.h {
                for x in 0..reg.w {
                    rgba.extend_from_slice(&[(x * 7 % 256) as u8, (y * 5 % 256) as u8, 120, 255]);
                }
            }
            for id in layout.pages_of_level(l) {
                let page = layout
                    .extract_page(id, &reg, &rgba, 4)
                    .expect("colour page");
                assert!(r.set_color_page(id, &page).expect("upload"));
            }
        }
        r.set_light_maps(Some(&ao), Some(&lit));
    }
    assert_eq!(one.layout().map(|l| l.pages_in_level(0)), Some([1, 1]));
    assert_eq!(many.layout().map(|l| l.pages_in_level(0)), Some([4, 4]));
    let s = ViewSettings::default();
    for cam in [iso(&one), perspective(&one)] {
        let a = render(&g, &mut one, &cam, &s);
        let b = render(&g, &mut many, &cam, &s);
        assert_eq!(one.stats().nodes, many.stats().nodes);
        let (max, _) = diff(&a, &b, 1);
        println!("{:?}: max difference {max}/255", cam.projection);
        assert!(max <= 1, "page boundary render differs by {max}/255");
    }
}

/// M1 verify viewport: pages handed over as texels (cut in a job) render exactly like pages
/// cut by the renderer from a field; wrong sizes and missing layouts are errors.
#[test]
fn texel_pages_render_like_field_pages() {
    let g = gpu();
    let h = height(Terrain::Ridges);
    let mut a = renderer(&g, 64);
    a.set_terrain_field(&h).expect("terrain");
    let mut b = renderer(&g, 64);
    assert!(
        b.set_terrain_page_texels(
            PageId {
                level: 0,
                x: 0,
                y: 0
            },
            &[]
        )
        .is_err()
    );
    let layout = b.set_terrain_layout(h.region).expect("layout");
    let levels = terrane_view::pages::TerrainLevels::build(&layout, &h).expect("levels");
    for id in layout.page_ids().into_iter().rev() {
        let t = levels.page(id).expect("page");
        assert!(b.set_terrain_page_texels(id, &t).expect("upload"));
    }
    let id = layout.page_ids()[0];
    assert!(b.set_terrain_page_texels(id, &[0.0; 7]).is_err());
    let s = ViewSettings::default();
    for cam in [iso(&a), perspective(&a)] {
        let x = render(&g, &mut a, &cam, &s);
        let y = render(&g, &mut b, &cam, &s);
        let (max, _) = diff(&x, &y, 0);
        assert_eq!(max, 0, "texel pages render differently");
    }
}

#[test]
fn lod_levels_in_orthographic_and_perspective_renders() {
    let g = gpu();
    let mut r = renderer(&g, 128);
    r.set_terrain_field(&height(Terrain::Rolling))
        .expect("terrain");
    let s = ViewSettings::default();
    // Orthographic: one level everywhere, set by the projected pixel size.
    let mut cam = iso(&r);
    render(&g, &mut r, &cam, &s);
    let far = r.stats();
    let (lo, hi) = far.levels.expect("levels");
    assert_eq!(lo, hi, "orthographic: one level");
    cam.ortho_height /= 8.0;
    render(&g, &mut r, &cam, &s);
    let near = r.stats().levels.expect("levels");
    assert_eq!(near.0, near.1);
    assert!(near.0 < lo, "zooming in refines: {near:?} vs {lo}");
    // Perspective: several levels at once.
    let cam = perspective(&r);
    let px = render(&g, &mut r, &cam, &s);
    let (plo, phi) = r.stats().levels.expect("levels");
    assert!(phi > plo, "perspective: several levels ({plo}..{phi})");
    assert!(distinct_colours(&px) > 500);
    // LOD tint changes the image (debug view).
    let tinted = render(
        &g,
        &mut r,
        &cam,
        &ViewSettings {
            lod_tint: true,
            ..s
        },
    );
    assert!(px != tinted, "the LOD tint changes the image");
}

#[test]
fn picking_hits_the_rendered_terrain_in_both_projections() {
    let g = gpu();
    let h = height(Terrain::CompactHill);
    let mut r = renderer(&g, 128);
    r.set_terrain_field(&h).expect("terrain");
    let picker = Picker::new(&h).expect("picker");
    for cam in [iso(&r), perspective(&r)] {
        let v = cam.view_params(SIZE, r.scene_bounds());
        for px in [
            DVec2::new(160.5, 100.5),
            DVec2::new(120.5, 130.5),
            DVec2::new(200.5, 90.5),
        ] {
            let hit = v.pick(&picker, px).expect("the terrain is under the pixel");
            let back = v.project(hit.pos).expect("visible");
            assert!(
                (back - px).length() < 1e-6,
                "{:?}: {px:?} -> {back:?}",
                cam.projection
            );
            if cam.projection == Projection::Orthographic {
                assert_eq!(v.ray(px).dir, v.forward);
            }
        }
        // The sky has no hit: above the horizon in perspective.
        if cam.projection == Projection::Perspective {
            assert!(v.pick(&picker, DVec2::new(160.5, 0.5)).is_none() || cam.elevation_deg > 30.0);
        }
    }
    let _ = DVec3::ZERO;
}

#[test]
fn colour_pages_and_light_maps_change_the_image() {
    let g = gpu();
    let h = height(Terrain::CompactHill);
    let mut r = renderer(&g, 128);
    let layout = r.set_terrain_field(&h).expect("terrain");
    let cam = iso(&r);
    let s = ViewSettings::default();
    let plain = render(&g, &mut r, &cam, &s);
    // A red colour page set on every page.
    let red = vec![[200u8, 30, 30, 255]; (layout.texels() * layout.texels()) as usize];
    for id in layout.page_ids() {
        assert!(
            r.set_color_page(id, bytemuck::cast_slice(&red))
                .expect("colour page")
        );
    }
    let coloured = render(&g, &mut r, &cam, &s);
    let mean = |px: &[u8], c: usize| {
        px.chunks(4).map(|p| p[c] as f64).sum::<f64>() / (px.len() / 4) as f64
    };
    assert!(mean(&coloured, 0) - mean(&coloured, 2) > mean(&plain, 0) - mean(&plain, 2) + 10.0);
    assert!(r.set_color_page(layout.page_ids()[0], &[0u8; 4]).is_err());
    r.clear_color_pages();
    // A dark lit map (all in shadow) darkens the terrain.
    let dark = Field::filled(terrane_core::field::FieldKind::Mask, h.region, 0.0);
    r.set_light_maps(None, Some(&dark));
    let shadowed = render(&g, &mut r, &cam, &s);
    let luma = |px: &[u8]| {
        px.chunks(4)
            .map(|p| p[0] as f64 + p[1] as f64 + p[2] as f64)
            .sum::<f64>()
    };
    assert!(luma(&shadowed) < luma(&plain));
    r.set_light_maps(None, None);
    assert!(
        render(&g, &mut r, &cam, &s) == plain,
        "removing the maps restores the image"
    );
}

#[test]
fn missing_pages_fall_back_to_coarser_levels() {
    let g = gpu();
    let h = terrain(
        Terrain::Rolling,
        3,
        &world(),
        Region::on_grid(16.0, 0, 0, 1024, 1024),
    );
    let mut r = renderer(&g, 128);
    let layout = r.set_terrain_layout(h.region).expect("layout");
    assert_eq!(layout.max_level(), 2);
    let levels = terrane_view::pages::TerrainLevels::build(&layout, &h).expect("levels");
    // Only the coarsest level first: the terrain is drawn from it.
    let max = layout.max_level();
    for id in layout.pages_of_level(max) {
        let f = levels.level(max).expect("level");
        assert!(r.set_terrain_page(id, f).expect("page"));
    }
    let cam = iso(&r);
    let s = ViewSettings::default();
    let coarse = render(&g, &mut r, &cam, &s);
    assert!(r.stats().nodes > 0);
    // Then every level, page by page.
    r.set_terrain_levels(&levels).expect("levels");
    let full = render(&g, &mut r, &cam, &s);
    assert!(distinct_colours(&coarse) > 100);
    assert!(coarse != full, "the fine pages change the image");
}

/// The frame time of a 150k-triangle terrain at 800 x 500 on this adapter (the scene of A0's
/// software measurement; printed, the budget comes from A0's own number).
#[test]
fn software_frame_time_of_150k_triangles() {
    let g = gpu();
    let h = terrain(
        Terrain::Ridges,
        3,
        &world(),
        Region::on_grid(16.0, 0, 0, 1024, 1024),
    );
    let caps = Caps {
        triangle_budget: 150_000,
        msaa: 1,
        ..Caps::hardware().with_page_px(512)
    };
    let mut r = ViewRenderer::new(&g.device, &g.queue, FORMAT, caps);
    r.set_terrain_field(&h).expect("terrain");
    let mut cam = Camera::isometric(r.scene_bounds(), 1.6);
    cam.projection = Projection::Perspective;
    cam.elevation_deg = 25.0;
    cam.frame(r.scene_bounds(), 1.6);
    cam.distance *= 0.6;
    let t = OffscreenTarget::new(&g.device, FORMAT, [800, 500]);
    let s = ViewSettings::default();
    r.render(&cam, &s, &t.view, t.size);
    let _ = t.read_rgba8(&g.device, &g.queue).expect("warm-up");
    let mut ms = Vec::new();
    for _ in 0..5 {
        let t0 = Instant::now();
        r.render(&cam, &s, &t.view, t.size);
        g.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll");
        ms.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    ms.sort_by(f64::total_cmp);
    let st = r.stats();
    assert!(st.triangles <= 150_000 && st.triangles > 100_000, "{st:?}");
    println!(
        "800 x 500, {} nodes, {} triangles: median {:.1} ms (min {:.1}, max {:.1}); budget from this: {}",
        st.nodes,
        st.triangles,
        ms[2],
        ms[0],
        ms[4],
        Caps::software_budget(Some(ms[2] * 150_000.0 / st.triangles as f64))
    );
}

/// A steep perspective view that sees only terrain: no pixel shows the clear colour, so the
/// level transitions (morph, forced edges, skirts) leave no hole.
#[test]
fn level_transitions_leave_no_holes() {
    let g = gpu();
    let h = terrain(
        Terrain::Ridges,
        5,
        &world(),
        Region::on_grid(16.0, 0, 0, 1024, 1024),
    );
    let mut r = renderer(&g, 256);
    r.set_terrain_field(&h).expect("terrain");
    let b = r.scene_bounds();
    let cam = Camera {
        pivot: DVec3::new(8192.0, 8192.0, 800.0),
        azimuth_deg: 30.0,
        elevation_deg: 55.0,
        distance: 3500.0,
        projection: Projection::Perspective,
        fov_y_deg: 50.0,
        ortho_height: 1.0,
    };
    let s = ViewSettings {
        sky: false,
        clear: [1.0, 0.0, 1.0, 1.0],
        ..ViewSettings::default()
    };
    let px = render(&g, &mut r, &cam, &s);
    let st = r.stats();
    let (lo, hi) = st.levels.expect("levels");
    assert!(hi > lo, "several levels: {st:?}");
    let holes = px
        .chunks(4)
        .filter(|p| p[0] == 255 && p[1] == 0 && p[2] == 255)
        .count();
    assert_eq!(
        holes, 0,
        "{holes} pixels show the clear colour ({st:?}, bounds {b:?})"
    );
}
