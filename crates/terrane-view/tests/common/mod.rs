//! The shared harness of the headless render tests (`tests/render.rs`, `tests/features.rs`):
//! the device, the test scene, renders, cameras and the golden check.
//!
//! Goldens: each set has its own directory and `manifest.json` (the adapter's driver string and
//! `LP_NUM_THREADS`). A golden whose driver differs from the manifest is skipped (printed), not
//! failed (plan 2.7). `TERRANE_BLESS=1` writes the goldens and the manifest; on a mismatch the
//! actual image is written next to the golden as `<name>.actual.png`.
//!
//! Flat hashes (Globe view, `docs/dev/globe/design.md` 2.6): the goldens allow a difference of
//! 2 per channel, but the flat view must stay bit-equal while the Globe view is added. So every
//! golden render is also compared, byte for byte, with its BLAKE3 hash in
//! `tests/golden/flat-hashes.txt` (recorded on the commit before the Globe view, on the golden
//! driver). `TERRANE_BLESS_HASHES=1` records the hash of each render that it checks.

// Each test file uses a part of the harness.
#![allow(dead_code)]

use std::path::PathBuf;

use glam::DVec2;
use terrane_core::field::Field;
use terrane_core::region::{DRect, Region};
use terrane_core::world::WorldInfo;
use terrane_light::horizon::{HorizonParams, horizon_scan};
use terrane_light::sky::Atmosphere;
use terrane_light::sun_pos::SunDir;
use terrane_light::sun_sweep::{SunShadowParams, sun_shadow};
use terrane_testkit::fixtures::{Terrain, terrain};
use terrane_testkit::golden::bless_requested;
use terrane_testkit::images::encode_png;
use terrane_view::camera::Camera;
use terrane_view::lighting::SkyLighting;
use terrane_view::renderer::{
    Caps, OffscreenTarget, ViewRenderer, ViewSettings, device_descriptor,
};

pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
pub const SIZE: [u32; 2] = [320, 200];
/// Side of the square test world in metres.
pub const WORLD_M: f64 = 16384.0;
/// Largest channel difference (of 255) a golden match allows.
const GOLDEN_TOL: u8 = 2;

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub info: wgpu::AdapterInfo,
}

/// The first Vulkan adapter (lavapipe here) with the viewport's device descriptor.
pub fn gpu() -> Gpu {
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

pub fn world() -> WorldInfo {
    WorldInfo {
        rect: DRect::new(DVec2::ZERO, DVec2::splat(WORLD_M)),
        ..WorldInfo::default()
    }
}

/// The region of the test terrains: 256 x 256 pixels of 64 m.
pub fn region() -> Region {
    Region::on_grid(64.0, 0, 0, 256, 256)
}

pub fn height(t: Terrain) -> Field {
    terrain(t, 3, &world(), region())
}

pub fn sun() -> SunDir {
    SunDir::new(300.0, 35.0)
}

/// Sky visibility and sun shadow of a field (terrane-light CPU kernels), as the viewport panel
/// computes them.
pub fn light_maps(h: &Field, sun: SunDir) -> (Field, Field) {
    let hp = HorizonParams::for_quality(terrane_core::ctx::Quality::Preview, 2000.0);
    let ao = horizon_scan(h, h.region, None, &hp, None).expect("ao").ao;
    let lit = sun_shadow(h, h.region, None, &SunShadowParams::new(sun), None).expect("lit");
    (ao, lit)
}

/// A renderer with `caps`, lit by [`sun`].
pub fn renderer_with(g: &Gpu, caps: Caps) -> ViewRenderer {
    let mut r = ViewRenderer::new(&g.device, &g.queue, FORMAT, caps);
    r.set_lighting(SkyLighting::new(sun(), Atmosphere::default()));
    r
}

/// Renders one frame of [`SIZE`] and reads it back as RGBA8. `TERRANE_VIEW_DUMP=<dir>` writes
/// every render (debugging).
pub fn render(g: &Gpu, r: &mut ViewRenderer, cam: &Camera, s: &ViewSettings) -> Vec<u8> {
    let t = OffscreenTarget::new(&g.device, FORMAT, SIZE);
    r.render(cam, s, &t.view, t.size);
    let px = t.read_rgba8(&g.device, &g.queue).expect("readback");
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

pub fn iso(r: &ViewRenderer) -> Camera {
    Camera::isometric(r.scene_bounds(), SIZE[0] as f64 / SIZE[1] as f64)
}

/// Largest channel difference and the number of pixels differing by more than `tol`.
pub fn diff(a: &[u8], b: &[u8], tol: u8) -> (u8, usize) {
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

/// The adapter's driver string as the golden manifests store it.
pub fn driver(g: &Gpu) -> String {
    format!(
        "{} | {} | {}",
        g.info.name, g.info.driver, g.info.driver_info
    )
}

/// A set of goldens with its own directory and manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoldenSet {
    /// The renderer goldens (`tests/golden`).
    V1,
    /// The feature goldens (`tests/golden/v2`); `TERRANE_V2_SHOTS=<dir>` also writes every
    /// golden render as `<dir>/m2-V2-<name>.png`.
    V2,
    /// The Globe view goldens (`tests/golden/globe`); not flat renders, so no flat hash.
    Globe,
}

impl GoldenSet {
    fn subdir(self) -> &'static str {
        match self {
            GoldenSet::V1 => "tests/golden",
            GoldenSet::V2 => "tests/golden/v2",
            GoldenSet::Globe => "tests/golden/globe",
        }
    }

    fn dir(self) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(self.subdir())
    }
}

/// The text of a golden manifest.
fn manifest_json(driver: &str, lp: &str) -> String {
    format!(
        "{{\n  \"driver\": {driver:?},\n  \"lp_num_threads\": {lp:?},\n  \"note\": \"viewport goldens are skipped when the driver differs (plan 2.7)\"\n}}\n"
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

/// Compares an image with its golden in `set`; `false` if skipped (driver mismatch).
pub fn check_golden(g: &Gpu, set: GoldenSet, name: &str, px: &[u8]) -> bool {
    let png_bytes = encode_png(SIZE[0], SIZE[1], 4, px).expect("png");
    if set == GoldenSet::V2
        && let Ok(dir) = std::env::var("TERRANE_V2_SHOTS")
    {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(
            PathBuf::from(dir).join(format!("m2-V2-{name}.png")),
            &png_bytes,
        );
    }
    let dir = set.dir();
    let man = dir.join("manifest.json");
    let drv = driver(g);
    let lp = std::env::var("LP_NUM_THREADS").unwrap_or_default();
    let png_path = dir.join(format!("{name}.png"));
    if bless_requested() {
        std::fs::create_dir_all(&dir).expect("golden dir");
        std::fs::write(&man, manifest_json(&drv, &lp)).expect("manifest");
        std::fs::write(&png_path, &png_bytes).expect("golden");
        println!("blessed {name}");
        return true;
    }
    let m = std::fs::read_to_string(&man).unwrap_or_else(|e| {
        panic!("{}/manifest.json (bless first): {e}", set.subdir());
    });
    if !m.contains(&format!("\"driver\": {drv:?}")) {
        println!("SKIPPED golden {name}: driver `{drv}` differs from the manifest");
        return false;
    }
    let bytes = std::fs::read(&png_path).expect("golden png (run with TERRANE_BLESS=1)");
    let (w, h, gold) = decode_png(&bytes).expect("golden is RGBA8 PNG");
    assert_eq!([w, h], SIZE, "golden size");
    let (max, n) = diff(px, &gold, GOLDEN_TOL);
    if n > 0 {
        let actual = dir.join(format!("{name}.actual.png"));
        let _ = std::fs::write(&actual, &png_bytes);
        panic!(
            "golden {name}: {n} pixels differ by more than {GOLDEN_TOL}/255 (max {max}); see {actual:?}"
        );
    }
    println!("golden {name}: match (max difference {max}/255)");
    if set != GoldenSet::Globe {
        check_flat_hash(set, name, px);
    }
    true
}

/// The file of the flat render hashes, one line `<set>/<name> <blake3 hex>` a render.
fn flat_hash_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/flat-hashes.txt")
}

/// Compares the BLAKE3 hash of a golden render with the recorded flat hash (bit-equality of the
/// flat view). Called only on the golden driver. `TERRANE_BLESS_HASHES=1` records the hash.
fn check_flat_hash(set: GoldenSet, name: &str, px: &[u8]) {
    let key = format!("{}/{name}", set.subdir());
    let hash = blake3::hash(px).to_hex().to_string();
    let path = flat_hash_path();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_owned)
        .collect();
    let recorded = lines
        .iter()
        .find_map(|l| l.strip_prefix(&format!("{key} ")).map(str::to_owned));
    if std::env::var("TERRANE_BLESS_HASHES").as_deref() == Ok("1") {
        lines.retain(|l| !l.starts_with(&format!("{key} ")));
        lines.push(format!("{key} {hash}"));
        lines.sort();
        std::fs::write(&path, lines.join("\n") + "\n").expect("flat hashes");
        println!("recorded the flat hash of {key}");
        return;
    }
    match recorded {
        Some(r) => assert_eq!(
            r, hash,
            "{key}: the flat render is not bit-equal to the recorded flat hash"
        ),
        None => println!("no flat hash for {key} (TERRANE_BLESS_HASHES=1 records it)"),
    }
}
