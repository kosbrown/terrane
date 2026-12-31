//! Compute executor and GpuRegistry set-up, the viewport device-lost handler and the offscreen
//! test scene (plan 2.7, 2.8, 2.10). Owner: A0.
//!
//! - [`open_compute`] opens the compute runtime of `terrane-gpu` on its own device, on the same
//!   adapter as the window unless the user chose another (`--gpu-adapter`,
//!   `TERRANE_GPU_ADAPTER`, Settings), with the GPU memory limit of the user, and builds the
//!   [`GpuRegistry`] with `terrane_gpu_kernels::attach`. A software adapter (lavapipe) is opened
//!   too, so the executor exists, but [`SoftwareGate`] reports it as not allowed unless
//!   `--gpu-allow-software` (or `TERRANE_GPU_ALLOW_SOFTWARE=1`) was given: the planner then
//!   answers `CpuReason::SoftwareAdapter` and Auto never uses it.
//! - Self-test (GP2, plan 2.10): once the executor may be used, the stored self-test results of
//!   this adapter and driver are loaded at once, and the missing kernels are probed on a
//!   background thread (`terrane-gpu-selftest`). Until a kernel has passed, its node runs on the
//!   CPU; the results take effect at the next backend snapshot (next edit or build).
//! - [`LostSignal`] and [`install_lost_handler`]: the device-lost callback of the viewport
//!   device; the host turns the signal into `GpuHandles::device_lost`, and the core autosaves and
//!   shows the restart banner. `--simulate-device-loss N` destroys the device ([`lose_device`]).
//! - [`Scene`]: the offscreen viewport image of the shell, a 150,152-triangle height field drawn
//!   with the default Isometric camera (orthographic, azimuth 45, elevation 35.264), the same in
//!   both hosts; [`measure_frame_time`] times it at 800 x 500 (the software triangle budget of
//!   plan 2.7). A7's render bridge replaces the scene with `terrane-view`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use terrane_core::eval::budget::Budget;
use terrane_core::eval::sched::CancelFlag;
use terrane_core::eval::threads::EvalPool;
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{GpuCaps, GpuError, GpuExecutor, GpuJob, GpuStatus, SelfTest};
use terrane_core::registry::Registry;
use terrane_gpu::adapter::{AdapterChoice, AdapterSelector};
use terrane_gpu::calibrate;
use terrane_gpu::device::poll;
use terrane_gpu::executor::{ExecutorOptions, WgpuExecutor, clamp_budget};
use terrane_gpu::selftest::{self, SelfTestReport};
use terrane_gpu::store::GpuStore;

use terrane_app_core::ctx::ComputeHandles;
use terrane_app_core::state::prefs::PerfPrefs;
use terrane_panel_viewport::backend::LostCheck;

use crate::cli::Args;

// ---------------------------------------------------------------------------------------------
// Compute

/// The executor as the engine sees it: the runtime with its software flag set to what the user
/// allowed, so the planner refuses a software adapter unless allowed.
pub struct SoftwareGate {
    inner: Arc<WgpuExecutor>,
    caps: GpuCaps,
}

impl SoftwareGate {
    /// Wrap `inner`; `allow_software` is the user's choice.
    pub fn new(inner: Arc<WgpuExecutor>, allow_software: bool) -> Self {
        let mut caps = inner.device().caps().clone();
        caps.allow_software = allow_software;
        Self { inner, caps }
    }
}

impl GpuExecutor for SoftwareGate {
    fn caps(&self) -> &GpuCaps {
        &self.caps
    }
    fn selftest(&self, type_id: &str, kernel_version: u32) -> SelfTest {
        self.inner.selftest(type_id, kernel_version)
    }
    fn run(&self, reserve_bytes: u64, job: &mut GpuJob<'_>) -> Result<(), GpuError> {
        self.inner.run(reserve_bytes, job)
    }
    fn run_cancellable(
        &self,
        reserve_bytes: u64,
        cancel: &dyn CancelFlag,
        job: &mut GpuJob<'_>,
    ) -> Result<(), GpuError> {
        self.inner.run_cancellable(reserve_bytes, cancel, job)
    }
    fn shrink(&self, bytes: u64) {
        self.inner.shrink(bytes)
    }
    fn status(&self) -> GpuStatus {
        self.inner.status()
    }
}

/// Inputs of [`open_compute`].
#[derive(Clone, Debug, Default)]
pub struct ComputeRequest {
    /// `--gpu-adapter` (a name substring or an index).
    pub adapter: Option<String>,
    /// `--gpu-allow-software`.
    pub allow_software: bool,
    /// Open no device: this run is on the CPU after graphics resets.
    pub off: bool,
    /// The window's adapter name: used when the user chose none.
    pub window_adapter: Option<String>,
    /// The pool for the CPU parts of kernels (`gx.cpu`); the GPU lane when `None`.
    pub eval_pool: Option<Arc<EvalPool>>,
    /// Folder of the self-test store; `None`: `TERRANE_GPU_STORE` or the user's cache folder.
    pub store_dir: Option<PathBuf>,
    /// The adapter of Settings (a name).
    pub setting_adapter: Option<String>,
    /// The GPU memory limit in MiB, not clamped: `--gpu-mem`, else Settings; `None`: automatic.
    pub budget_mib: Option<u64>,
    /// The RAM budget of the app's cache and nodes, for GPU memory that is RAM.
    pub ram_budget: Option<Budget>,
}

impl ComputeRequest {
    /// The request of the app, the same in both hosts: the flags, the Performance settings, the
    /// window's adapter (`None` without a window) and the RAM budget of the engine bridge.
    pub fn for_app(
        args: &Args,
        prefs: &PerfPrefs,
        window_adapter: Option<String>,
        ram: Option<Budget>,
    ) -> Self {
        Self {
            adapter: args.gpu_adapter.clone(),
            allow_software: args.gpu_allow_software,
            off: crate::recover::on_cpu(args),
            window_adapter,
            eval_pool: None,
            store_dir: None,
            setting_adapter: prefs.gpu_adapter.clone(),
            budget_mib: args.gpu_mem.map(|b| b >> 20).or(prefs.gpu_mem_budget),
            ram_budget: ram,
        }
    }
}

/// The result of [`open_compute`]: the handles (if any device opened) and log lines.
pub struct ComputeOpen {
    pub handles: Option<ComputeHandles>,
    pub notes: Vec<String>,
    /// The background self-test, when one was started (the executor may be used). It applies
    /// its results to the executor and logs a notice per failed kernel; join it only to wait.
    pub selftest: Option<JoinHandle<SelfTestReport>>,
}

/// The kernel registry of the registered nodes, with every built-in kernel attached (and the
/// trial pack's with the feature `trial-nodes`). Problems go to `notes`.
pub fn kernel_registry(nodes: &Registry, notes: &mut Vec<String>) -> GpuRegistry {
    let mut kernels = GpuRegistry::for_nodes(nodes);
    terrane_gpu_kernels::attach(&mut kernels);
    #[cfg(feature = "trial-nodes")]
    terrane_pack_trial::attach_gpu(&mut kernels);
    for p in kernels.problems() {
        notes.push(format!("compute: kernel not attached: {p}"));
    }
    kernels
}

/// Every registered node (the registry the kernels are attached against).
fn node_registry() -> Registry {
    let mut nodes = Registry::new();
    terrane_nodes::register_all(&mut nodes);
    nodes
}

/// Who chose an adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AdapterSource {
    /// `--gpu-adapter`.
    Flag,
    /// `TERRANE_GPU_ADAPTER`.
    Variable,
    /// Settings > Performance.
    Settings,
    /// The adapter that draws the window.
    Window,
    /// The best one (`None` as the selector).
    Ranking,
}

/// The adapters to try, in order. The flag and the variable are orders for this run: when that
/// adapter is not there, no other one takes its place. A stored setting can name a card that is
/// gone: then the adapter of the window is used, as without a setting.
fn adapter_order(
    req: &ComputeRequest,
    variable: Option<AdapterSelector>,
) -> Vec<(AdapterSource, Option<AdapterSelector>)> {
    let flag = req.adapter.as_deref().and_then(AdapterSelector::parse);
    if let Some(s) = flag {
        return vec![(AdapterSource::Flag, Some(s))];
    }
    if let Some(s) = variable {
        return vec![(AdapterSource::Variable, Some(s))];
    }
    let named = |name: &Option<String>| {
        let name = name.as_deref().map(str::trim).filter(|n| !n.is_empty());
        name.map(|n| AdapterSelector::Name(n.into()))
    };
    let mut order = Vec::new();
    if let Some(s) = named(&req.setting_adapter) {
        order.push((AdapterSource::Settings, Some(s)));
    }
    if let Some(s) = named(&req.window_adapter) {
        order.push((AdapterSource::Window, Some(s)));
    }
    order.push((AdapterSource::Ranking, None));
    order
}

/// Open the compute executor on its own device. Never panics: with no usable Vulkan adapter it
/// returns no handles and a note.
pub fn open_compute(req: &ComputeRequest) -> ComputeOpen {
    let mut notes = Vec::new();
    if req.off {
        notes.push("compute: CPU after graphics resets".into());
        return ComputeOpen {
            handles: None,
            notes,
            selftest: None,
        };
    }
    let env = AdapterChoice::from_env();
    let allow = req.allow_software || env.allow_software;
    if req.adapter.as_deref().is_some_and(|a| a.trim().is_empty()) {
        notes.push("compute: --gpu-adapter is empty; ignored".into());
    }
    let budget = req
        .budget_mib
        .map(|mib| clamp_budget(mib.saturating_mul(1 << 20)));
    let mut last_err = String::new();
    for (source, selector) in adapter_order(req, env.selector) {
        let opts = ExecutorOptions {
            // The executor is opened with software allowed so that it exists on lavapipe; the
            // gate below tells the planner what the user allowed.
            choice: AdapterChoice {
                selector,
                allow_software: true,
            },
            budget,
            eval_pool: req.eval_pool.clone(),
            ..ExecutorOptions::default()
        };
        match WgpuExecutor::open(opts) {
            Ok(exec) => {
                let exec = Arc::new(exec);
                // Before the first job, so that every buffer is counted.
                if let Some(ram) = &req.ram_budget {
                    exec.set_ram_budget(ram.clone());
                }
                let nodes = node_registry();
                let kernels = Arc::new(kernel_registry(&nodes, &mut notes));
                let gate = SoftwareGate::new(exec.clone(), allow);
                let caps = gate.caps().clone();
                // GP2: the stored calibration of this adapter and driver gives the measured
                // cost model (else the static rule), its strip height and the bench report.
                let store = match &req.store_dir {
                    Some(d) => Some(GpuStore::new(d.clone())),
                    None => GpuStore::from_env(),
                };
                let installed = calibrate::install(&exec, store.as_ref());
                notes.push(installed.note());
                if let Some(e) = &installed.store_error {
                    notes.push(format!("compute: GPU store not used: {e}"));
                }
                notes.push(format!(
                    "compute: GPU memory limit {} MiB ({})",
                    exec.budget().limit() >> 20,
                    if budget.is_some() { "set" } else { "automatic" }
                ));
                notes.push(format!(
                    "compute: {} ({} kernels){}",
                    terrane_gpu::caps::summary_line(&caps),
                    kernels.len(),
                    if caps.usable() {
                        ""
                    } else {
                        "; software adapter: Auto stays on the CPU (--gpu-allow-software to use it)"
                    }
                ));
                // A kernel runs on the GPU only after it passed the self-test on this adapter
                // and driver; without this nothing would ever be planned on the GPU. Not
                // started when the planner may not use the executor (software, not allowed).
                let selftest = if caps.usable() && !kernels.is_empty() {
                    start_selftest(exec, nodes, kernels.clone(), store, &mut notes)
                } else {
                    None
                };
                return ComputeOpen {
                    handles: Some(
                        ComputeHandles::new(Arc::new(gate), kernels).with_cost(installed.cost),
                    ),
                    notes,
                    selftest,
                };
            }
            Err(e) => {
                last_err = e.to_string();
                if source == AdapterSource::Settings {
                    notes.push(format!(
                        "compute: the GPU adapter of Settings is not used ({last_err})"
                    ));
                }
            }
        }
    }
    notes.push(format!(
        "compute: no Vulkan compute device ({last_err}); CPU"
    ));
    ComputeOpen {
        handles: None,
        notes,
        selftest: None,
    }
}

/// Load the stored self-test results of this adapter and driver now, and probe the missing
/// kernels on a background thread named `terrane-gpu-selftest`.
fn start_selftest(
    exec: Arc<WgpuExecutor>,
    nodes: Registry,
    kernels: Arc<GpuRegistry>,
    store: Option<GpuStore>,
    notes: &mut Vec<String>,
) -> Option<JoinHandle<SelfTestReport>> {
    match &store {
        Some(s) => match selftest::load_stored(&exec, &kernels, s) {
            Ok(n) => notes.push(format!(
                "compute: self-test: {n} of {} kernels known on this adapter",
                kernels.len()
            )),
            Err(e) => notes.push(format!("compute: self-test store not used: {e}")),
        },
        None => notes.push("compute: self-test: no store folder; results are not kept".into()),
    }
    let nodes = Arc::new(nodes);
    let spawned = std::thread::Builder::new()
        .name("terrane-gpu-selftest".into())
        .spawn(move || {
            let dynexec: Arc<dyn GpuExecutor> = exec.clone();
            let report = selftest::run(&dynexec, &nodes, &kernels, store.as_ref());
            report.apply(&exec);
            if report.probes_run() > 0 {
                crate::log::info(&format!(
                    "compute: self-test ran {} probe(s) on {}",
                    report.probes_run(),
                    report.key.adapter_name
                ));
            }
            for n in report.notices() {
                crate::log::warn(&n);
            }
            if let Some(e) = &report.store_error {
                crate::log::warn(&format!("compute: self-test store: {e}"));
            }
            report
        });
    match spawned {
        Ok(h) => Some(h),
        Err(e) => {
            notes.push(format!("compute: self-test not started ({e}); CPU"));
            None
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Device loss

/// Set once when the viewport device is lost (by the driver callback or the simulation).
#[derive(Clone, Debug, Default)]
pub struct LostSignal(Arc<Mutex<Option<String>>>);

impl LostSignal {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a loss (the first message is kept).
    pub fn signal(&self, message: impl Into<String>) {
        if let Ok(mut g) = self.0.lock()
            && g.is_none()
        {
            *g = Some(message.into());
        }
    }

    /// [`LostSignal::get`] as a function for the 3D view.
    pub fn check(&self) -> LostCheck {
        let signal = self.clone();
        Arc::new(move || signal.get())
    }

    /// The loss message, if lost.
    pub fn get(&self) -> Option<String> {
        self.0.lock().ok().and_then(|g| g.clone())
    }
}

/// Lose the device as a graphics reset does (`--simulate-device-loss`): it is destroyed, and a
/// poll makes wgpu call the device-lost callback. Whoever draws with it after that panics.
pub fn lose_device(device: &wgpu::Device) {
    device.destroy();
    let wait = wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(WAIT),
    };
    if let Err(e) = terrane_gpu::device::poll(device, wait) {
        crate::log::warn(&format!("--simulate-device-loss: {e}"));
    }
}

/// Install the device-lost callback of the viewport device.
pub fn install_lost_handler(device: &wgpu::Device, signal: LostSignal) {
    device.set_device_lost_callback(move |reason, message| {
        signal.signal(format!("{reason:?}: {message}"));
    });
}

// ---------------------------------------------------------------------------------------------
// Offscreen test scene

/// Quads per side of the scene grid: 2 x 274^2 = 150,152 triangles.
pub const SCENE_GRID: u32 = 274;
/// Size of the frame-time measurement (plan 2.7, A0).
pub const MEASURE_SIZE: [u32; 2] = [800, 500];
/// Colour format of the offscreen image. egui-wgpu samples native textures as gamma-encoded
/// data, so the shader writes sRGB-encoded values into a plain `Rgba8Unorm` target (no view
/// formats: the GL backend has none).
pub const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Wait limit of one scene frame.
const WAIT: Duration = Duration::from_secs(30);
/// Isometric elevation in degrees (atan(1 / sqrt 2)).
pub const ISO_ELEVATION_DEG: f32 = 35.264;
/// Isometric azimuth in degrees.
pub const ISO_AZIMUTH_DEG: f32 = 45.0;
/// Canvas colour #0F1115, sRGB-encoded (the clear colour).
const CANVAS: [f64; 3] = [15.0 / 255.0, 17.0 / 255.0, 21.0 / 255.0];
/// Height of the water plane in scene units.
const SEA: f32 = 0.02;

const SCENE_WGSL: &str = r#"
struct U { right: vec4<f32>, up: vec4<f32>, dir: vec4<f32>, scale: vec4<f32>, sun: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
struct VIn { @location(0) pos: vec3<f32>, @location(1) nrm: vec3<f32> };
struct VOut { @builtin(position) clip: vec4<f32>, @location(0) nrm: vec3<f32>, @location(1) h: f32 };

@vertex fn vs(v: VIn) -> VOut {
    var o: VOut;
    let x = dot(u.right.xyz, v.pos) * u.scale.x;
    let y = (dot(u.up.xyz, v.pos) - u.scale.z) * u.scale.y;
    let z = 0.5 - dot(u.dir.xyz, v.pos) * 0.2;
    o.clip = vec4<f32>(x, y, z, 1.0);
    o.nrm = v.nrm;
    o.h = v.pos.y;
    return o;
}

fn encode(c: vec3<f32>) -> vec4<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = x * 12.92;
    let hi = 1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055;
    return vec4<f32>(select(hi, lo, x <= vec3<f32>(0.0031308)), 1.0);
}

@fragment fn fs(i: VOut) -> @location(0) vec4<f32> {
    let n = normalize(i.nrm);
    let lambert = max(dot(n, normalize(u.sun.xyz)), 0.0);
    let sky = 0.5 + 0.5 * n.y;
    if (i.h <= u.sun.w + 0.0005) {
        let water = vec3<f32>(0.02, 0.12, 0.25);
        return encode(water * (0.6 + 0.4 * lambert));
    }
    let t = clamp((i.h - u.sun.w) / 0.33, 0.0, 1.0);
    let sand = vec3<f32>(0.42, 0.36, 0.22);
    let grass = vec3<f32>(0.10, 0.20, 0.06);
    let rock = vec3<f32>(0.20, 0.15, 0.11);
    let snow = vec3<f32>(0.80, 0.82, 0.86);
    var c = mix(sand, grass, smoothstep(0.0, 0.08, t));
    c = mix(c, rock, smoothstep(0.35, 0.6, t));
    c = mix(c, snow, smoothstep(0.72, 0.85, t) * smoothstep(0.5, 0.8, n.y));
    return encode(c * (0.2 * sky + 0.85 * lambert));
}
"#;

/// The scene's height at a grid point in [-1, 1]^2 (an island, scene units; at least [`SEA`]).
pub fn scene_height(x: f32, z: f32) -> f32 {
    let r = (x * x + z * z).sqrt();
    // A ragged coast: the radius of the island wobbles with the angle and a little noise.
    let wobble =
        0.12 * (3.0 * x + 1.7).sin() * (2.6 * z - 0.4).cos() + 0.06 * (7.3 * x - 2.1 * z).sin();
    let edge = (1.0 - r / (0.9 + wobble)).clamp(0.0, 1.0);
    let island = edge * edge * (3.0 - 2.0 * edge);
    let ridges = 0.45
        + 0.25 * (5.1 * x + 1.3).sin() * (4.3 * z - 0.7).cos()
        + 0.16 * ((11.7 * x + 3.0 * z).sin() * (9.1 * z - 2.0 * x).cos()).abs()
        + 0.07 * (23.0 * x + 1.0).sin() * (19.0 * z + 2.0).sin()
        + 0.03 * (47.0 * x - 13.0 * z).sin() * (41.0 * z + 7.0 * x).cos();
    let peak = (-((x - 0.1).powi(2) + (z + 0.05).powi(2)) * 5.0).exp();
    (0.42 * island * ridges * (0.45 + 0.9 * peak)).max(SEA)
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 3],
    nrm: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    right: [f32; 4],
    up: [f32; 4],
    dir: [f32; 4],
    scale: [f32; 4],
    sun: [f32; 4],
}

fn mesh() -> (Vec<Vertex>, Vec<u32>) {
    let n = SCENE_GRID + 1;
    let step = 2.0 / SCENE_GRID as f32;
    let e = step * 0.5;
    let mut verts = Vec::with_capacity((n * n) as usize);
    for j in 0..n {
        for i in 0..n {
            let x = -1.0 + i as f32 * step;
            let z = -1.0 + j as f32 * step;
            let h = scene_height(x, z);
            let dx = scene_height(x + e, z) - scene_height(x - e, z);
            let dz = scene_height(x, z + e) - scene_height(x, z - e);
            let nv = [-dx, 2.0 * e, -dz];
            let l = (nv[0] * nv[0] + nv[1] * nv[1] + nv[2] * nv[2]).sqrt();
            verts.push(Vertex {
                pos: [x, h, z],
                nrm: [nv[0] / l, nv[1] / l, nv[2] / l],
            });
        }
    }
    let mut idx = Vec::with_capacity((SCENE_GRID * SCENE_GRID * 6) as usize);
    for j in 0..SCENE_GRID {
        for i in 0..SCENE_GRID {
            let a = j * n + i;
            let b = a + 1;
            let c = a + n;
            let d = c + 1;
            idx.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    (verts, idx)
}

/// The camera vectors of an orbit view toward the origin: (right, up, toward the camera).
pub fn orbit_basis(azimuth_deg: f32, elevation_deg: f32) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let (az, el) = (azimuth_deg.to_radians(), elevation_deg.to_radians());
    let dir = [el.cos() * az.sin(), el.sin(), el.cos() * az.cos()];
    // right = normalize(cross(world up, dir)) = (dir.z, 0, -dir.x) / |..|
    let l = (dir[0] * dir[0] + dir[2] * dir[2]).sqrt().max(1e-6);
    let right = [dir[2] / l, 0.0, -dir[0] / l];
    // up = cross(dir, right)
    let up = [
        dir[1] * right[2] - dir[2] * right[1],
        dir[2] * right[0] - dir[0] * right[2],
        dir[0] * right[1] - dir[1] * right[0],
    ];
    (right, up, dir)
}

fn uniform(size: [u32; 2]) -> Uniform {
    let (right, up, dir) = orbit_basis(ISO_AZIMUTH_DEG, ISO_ELEVATION_DEG);
    let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
    // Frame the island: about 1.25 wide either side and 0.95 up and down.
    let half_h = (0.95f32).max(1.25 / aspect) * 1.04;
    let half_w = half_h * aspect;
    Uniform {
        right: [right[0], right[1], right[2], 0.0],
        up: [up[0], up[1], up[2], 0.0],
        dir: [dir[0], dir[1], dir[2], 0.0],
        scale: [1.0 / half_w, 1.0 / half_h, 0.08, 0.0],
        sun: [-0.45, 0.7, 0.35, SEA],
    }
}

struct Target {
    size: [u32; 2],
    color: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
}

/// The offscreen test scene.
pub struct Scene {
    pipeline: wgpu::RenderPipeline,
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    index_count: u32,
    ubuf: wgpu::Buffer,
    bind: wgpu::BindGroup,
    target: Option<Target>,
}

impl Scene {
    /// Build the mesh and pipeline on `device`.
    pub fn new(device: &wgpu::Device) -> Self {
        use wgpu::util::DeviceExt;
        let (verts, idx) = mesh();
        let vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("terrane-scene-vertices"),
            contents: bytemuck::cast_slice(&verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let ibuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("terrane-scene-indices"),
            contents: bytemuck::cast_slice(&idx),
            usage: wgpu::BufferUsages::INDEX,
        });
        let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrane-scene-uniform"),
            size: std::mem::size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("terrane-scene"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("terrane-scene"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: ubuf.as_entire_binding(),
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("terrane-scene"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("terrane-scene"),
            source: wgpu::ShaderSource::Wgsl(SCENE_WGSL.into()),
        });
        let attrs = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 12,
                shader_location: 1,
            },
        ];
        let targets = [Some(wgpu::ColorTargetState {
            format: SCENE_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("terrane-scene"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            vbuf,
            ibuf,
            index_count: idx.len() as u32,
            ubuf,
            bind,
            target: None,
        }
    }

    /// Triangles drawn per frame.
    pub fn triangles(&self) -> u32 {
        self.index_count / 3
    }

    /// The current target size.
    pub fn size(&self) -> Option<[u32; 2]> {
        self.target.as_ref().map(|t| t.size)
    }

    /// The colour texture view for the egui renderer (gamma-encoded bytes).
    pub fn view(&self) -> Option<&wgpu::TextureView> {
        self.target.as_ref().map(|t| &t.color_view)
    }

    /// Make the target `size` (clamped to 1 ..= the device's limit); true if it was recreated.
    pub fn ensure_target(&mut self, device: &wgpu::Device, size: [u32; 2]) -> bool {
        let max = device.limits().max_texture_dimension_2d.max(1);
        let size = [size[0].clamp(1, max), size[1].clamp(1, max)];
        if self.size() == Some(size) {
            return false;
        }
        let extent = wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        };
        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("terrane-scene-color"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("terrane-scene-depth"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        self.target = Some(Target {
            size,
            color_view: color.create_view(&Default::default()),
            depth_view: depth.create_view(&Default::default()),
            color,
        });
        true
    }

    /// Record and submit one frame into the target (none if there is no target).
    pub fn render(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Option<wgpu::SubmissionIndex> {
        let t = self.target.as_ref()?;
        queue.write_buffer(&self.ubuf, 0, bytemuck::bytes_of(&uniform(t.size)));
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("terrane-scene"),
        });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("terrane-scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: CANVAS[0],
                            g: CANVAS[1],
                            b: CANVAS[2],
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.set_vertex_buffer(0, self.vbuf.slice(..));
            pass.set_index_buffer(self.ibuf.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
        }
        Some(queue.submit([enc.finish()]))
    }

    /// Render and wait; returns the wall time of the frame.
    pub fn render_and_wait(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Duration, String> {
        let t0 = Instant::now();
        let idx = self.render(device, queue).ok_or("no target")?;
        wait_for(device, idx)?;
        Ok(t0.elapsed())
    }

    /// Read the colour target back as tightly packed RGBA8 rows (top row first).
    pub fn read_back(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Vec<u8>, String> {
        let t = self.target.as_ref().ok_or("no target")?;
        let [w, h] = t.size;
        let row = w * 4;
        let padded =
            row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrane-scene-readback"),
            size: u64::from(padded) * u64::from(h),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &t.color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let idx = queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buf.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        wait_for(device, idx)?;
        match rx.recv_timeout(WAIT) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(format!("map: {e}")),
            Err(_) => return Err("map: no answer".into()),
        }
        let mut out = Vec::with_capacity((row * h) as usize);
        {
            let view = buf.get_mapped_range(..).map_err(|e| format!("map: {e}"))?;
            for y in 0..h as usize {
                let start = y * padded as usize;
                out.extend_from_slice(&view[start..start + row as usize]);
            }
        }
        buf.unmap();
        Ok(out)
    }
}

/// Wait for a submission of the window's device; a loss is an error here, not a panic.
fn wait_for(device: &wgpu::Device, index: wgpu::SubmissionIndex) -> Result<(), String> {
    let wait = wgpu::PollType::Wait {
        submission_index: Some(index),
        timeout: Some(WAIT),
    };
    poll(device, wait)
        .map(|_| ())
        .map_err(|e| format!("wait: {e}"))
}

/// The viewport image of a host: the scene on the host's egui-wgpu device, registered as a
/// native texture, re-rendered when its size changes (software mode repaints on change), and the
/// device-lost state. Both hosts use it, so both show the same offscreen image.
pub struct ViewportDriver {
    scene: Option<Scene>,
    texture: Option<egui::TextureId>,
    dirty: bool,
    lost: LostSignal,
    info: terrane_app_core::ctx::RendererInfo,
    error: Option<String>,
}

impl ViewportDriver {
    /// A driver for a host whose egui renderer runs on `rs`; installs the device-lost callback.
    pub fn new(rs: &egui_wgpu::RenderState) -> Self {
        let lost = LostSignal::new();
        install_lost_handler(&rs.device, lost.clone());
        let i = rs.adapter.get_info();
        Self {
            scene: None,
            texture: None,
            dirty: true,
            lost,
            info: terrane_app_core::ctx::RendererInfo {
                adapter: i.name,
                backend: backend_name(i.backend),
                software: i.device_type == wgpu::DeviceType::Cpu,
                frame_ms: None,
            },
            error: None,
        }
    }

    /// The loss signal.
    pub fn lost(&self) -> &LostSignal {
        &self.lost
    }

    /// The renderer facts and the last frame time.
    #[cfg(test)]
    pub fn info(&self) -> &terrane_app_core::ctx::RendererInfo {
        &self.info
    }

    /// The last render error, if any.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The scene (for read-back in tests and dumps).
    pub fn scene(&self) -> Option<&Scene> {
        self.scene.as_ref()
    }

    /// Bring the image to `want` pixels (default [`MEASURE_SIZE`]) and fill the GPU part of the
    /// frame's handles: the texture, the renderer facts and the loss message.
    pub fn prepare(
        &mut self,
        rs: &egui_wgpu::RenderState,
        want: Option<[u32; 2]>,
        gpu: &mut terrane_app_core::ctx::GpuHandles,
    ) {
        gpu.renderer = self.info.clone();
        if let Some(m) = self.lost.get() {
            if let Some(id) = self.texture.take() {
                rs.renderer.write().free_texture(&id);
            }
            self.scene = None;
            gpu.viewport = None;
            gpu.device_lost = Some(m);
            return;
        }
        let scene = self.scene.get_or_insert_with(|| Scene::new(&rs.device));
        let size = want.unwrap_or(MEASURE_SIZE);
        if scene.ensure_target(&rs.device, size) {
            self.dirty = true;
        }
        if self.dirty {
            match scene.render_and_wait(&rs.device, &rs.queue) {
                Ok(d) => {
                    self.info.frame_ms = Some(d.as_secs_f64() * 1e3);
                    self.error = None;
                }
                Err(e) => self.error = Some(e),
            }
            if let Some(view) = scene.view() {
                let mut r = rs.renderer.write();
                match self.texture {
                    Some(id) => r.update_egui_texture_from_wgpu_texture(
                        &rs.device,
                        view,
                        wgpu::FilterMode::Linear,
                        id,
                    ),
                    None => {
                        self.texture = Some(r.register_native_texture(
                            &rs.device,
                            view,
                            wgpu::FilterMode::Linear,
                        ))
                    }
                }
            }
            self.dirty = false;
        }
        gpu.renderer = self.info.clone();
        gpu.viewport = match (self.texture, scene.size()) {
            (Some(id), Some(size)) => Some(terrane_app_core::ctx::ViewportTexture { id, size }),
            _ => None,
        };
        gpu.device_lost = None;
    }

    /// The image as RGBA8 rows with its size and checksum (for `--dump-ui` and tests).
    pub fn read_back(&self, rs: &egui_wgpu::RenderState) -> Result<([u32; 2], Vec<u8>), String> {
        let scene = self.scene.as_ref().ok_or("no viewport image")?;
        let size = scene.size().ok_or("no viewport image")?;
        Ok((size, scene.read_back(&rs.device, &rs.queue)?))
    }
}

/// FNV-1a 64 of `bytes` (to compare viewport images between hosts).
pub fn checksum(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Frame times of the test scene.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct FrameStats {
    pub triangles: u32,
    pub size: [u32; 2],
    pub frames: usize,
    /// The first frame (pipeline compile on a software adapter), excluded from the others.
    pub first_ms: f64,
    pub median_ms: f64,
    pub p90_ms: f64,
    pub min_ms: f64,
    pub max_ms: f64,
}

/// Render the scene `frames` times at `size` (after one warm-up frame) and report the times.
pub fn measure_frame_time(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    size: [u32; 2],
    frames: usize,
) -> Result<FrameStats, String> {
    let mut scene = Scene::new(device);
    scene.ensure_target(device, size);
    let first = scene.render_and_wait(device, queue)?;
    let mut ms = Vec::with_capacity(frames);
    for _ in 0..frames.max(1) {
        ms.push(scene.render_and_wait(device, queue)?.as_secs_f64() * 1e3);
    }
    Ok(stats(
        scene.triangles(),
        size,
        first.as_secs_f64() * 1e3,
        ms,
    ))
}

fn stats(triangles: u32, size: [u32; 2], first_ms: f64, mut ms: Vec<f64>) -> FrameStats {
    ms.sort_by(f64::total_cmp);
    let n = ms.len();
    let at = |q: f64| {
        ms.get(((n as f64 - 1.0) * q).round() as usize)
            .copied()
            .unwrap_or(0.0)
    };
    FrameStats {
        triangles,
        size,
        frames: n,
        first_ms,
        median_ms: at(0.5),
        p90_ms: at(0.9),
        min_ms: ms.first().copied().unwrap_or(0.0),
        max_ms: ms.last().copied().unwrap_or(0.0),
    }
}

/// The backend name as the UI shows it (`Vulkan`, `Gl`).
pub fn backend_name(b: wgpu::Backend) -> String {
    format!("{b:?}")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use terrane_core::eval::backend::{BackendSnapshot, CpuReason, JobSize, NodeQuery};
    use terrane_core::gpu::types::ComputePolicy;
    use terrane_core::params::Params;
    use terrane_core::spec::NodeSpec;

    /// A device on lavapipe for tests (own instance), or `None` without Vulkan.
    pub(crate) fn test_device() -> Option<(wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::VULKAN;
        let inst = wgpu::Instance::new(desc);
        let adapter =
            pollster::block_on(inst.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .ok()?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
        Some((adapter, device, queue))
    }

    #[test]
    fn scene_mesh_has_the_planned_triangle_count() {
        let (v, i) = mesh();
        assert_eq!(v.len(), 275 * 275);
        assert_eq!(i.len() / 3, 150_152);
        assert!(i.iter().all(|&k| (k as usize) < v.len()));
        assert!(v.iter().all(|p| p.pos[1] >= SEA && p.pos[1] < 0.6));
        assert!(scene_height(2.0, 2.0) == SEA, "outside the island is sea");
        assert!(scene_height(0.1, -0.05) > 0.2, "the peak");
    }

    #[test]
    fn isometric_basis_is_orthonormal() {
        let (r, u, d) = orbit_basis(ISO_AZIMUTH_DEG, ISO_ELEVATION_DEG);
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        for (a, b) in [(r, u), (u, d), (r, d)] {
            assert!(dot(a, b).abs() < 1e-5);
        }
        for a in [r, u, d] {
            assert!((dot(a, a) - 1.0).abs() < 1e-5);
        }
        // Isometric: the three axes project with equal length.
        let len = |axis: [f32; 3]| (dot(axis, r).powi(2) + dot(axis, u).powi(2)).sqrt();
        let (x, y, z) = (
            len([1.0, 0.0, 0.0]),
            len([0.0, 1.0, 0.0]),
            len([0.0, 0.0, 1.0]),
        );
        assert!((x - y).abs() < 1e-3 && (y - z).abs() < 1e-3, "{x} {y} {z}");
        let un = uniform([800, 500]);
        assert!(un.scale[0] > 0.0 && un.scale[1] > 0.0);
    }

    #[test]
    fn stats_and_checksum() {
        let s = stats(10, [8, 5], 100.0, vec![3.0, 1.0, 2.0, 5.0, 4.0]);
        assert_eq!(
            (s.median_ms, s.min_ms, s.max_ms, s.frames),
            (3.0, 1.0, 5.0, 5)
        );
        assert_eq!(s.p90_ms, 5.0);
        assert_eq!(checksum(b""), 0xcbf2_9ce4_8422_2325);
        assert_ne!(checksum(b"a"), checksum(b"b"));
        assert_eq!(backend_name(wgpu::Backend::Vulkan), "Vulkan");
    }

    #[test]
    fn lost_signal_keeps_the_first_message() {
        let s = LostSignal::new();
        assert!(s.get().is_none());
        s.signal("first");
        s.clone().signal("second");
        assert_eq!(s.get().as_deref(), Some("first"));
    }

    #[test]
    fn a_destroyed_device_raises_the_lost_signal() {
        let Some((_a, device, _q)) = test_device() else {
            eprintln!("no Vulkan adapter: skipped");
            return;
        };
        let s = LostSignal::new();
        install_lost_handler(&device, s.clone());
        device.destroy();
        let _ = device.poll(wgpu::PollType::Poll);
        assert!(
            s.get().is_some_and(|m| m.starts_with("Destroyed")),
            "{:?}",
            s.get()
        );
    }

    #[test]
    fn scene_renders_the_island_on_the_canvas() {
        let Some((_a, device, queue)) = test_device() else {
            eprintln!("no Vulkan adapter: skipped");
            return;
        };
        let mut scene = Scene::new(&device);
        assert_eq!(scene.triangles(), 150_152);
        assert!(scene.render(&device, &queue).is_none());
        assert!(scene.read_back(&device, &queue).is_err());
        assert!(scene.ensure_target(&device, [200, 120]));
        assert!(!scene.ensure_target(&device, [200, 120]));
        assert_eq!(scene.size(), Some([200, 120]));
        assert!(scene.view().is_some());
        scene.render_and_wait(&device, &queue).unwrap();
        let px = scene.read_back(&device, &queue).unwrap();
        assert_eq!(px.len(), 200 * 120 * 4);
        // Corner: canvas #0F1115; centre: terrain.
        assert_eq!(&px[0..4], &[0x0f, 0x11, 0x15, 0xff]);
        let c = (60 * 200 + 100) * 4;
        assert_ne!(&px[c..c + 3], &[0x0f, 0x11, 0x15]);
        // Deterministic on the same device.
        scene.render_and_wait(&device, &queue).unwrap();
        assert_eq!(
            checksum(&px),
            checksum(&scene.read_back(&device, &queue).unwrap())
        );
        let st = measure_frame_time(&device, &queue, [80, 50], 3).unwrap();
        assert_eq!((st.frames, st.triangles), (3, 150_152));
    }

    #[test]
    fn the_request_of_the_app_has_the_flags_and_the_settings() {
        use clap::Parser;
        let prefs = PerfPrefs {
            gpu_adapter: Some("Card B".into()),
            gpu_mem_budget: Some(1024),
            ..PerfPrefs::default()
        };
        let ram = Budget::new(1 << 30);
        let window = Some("Card A".to_string());
        let args = Args::parse_from(["terrane-app"]);
        let r = ComputeRequest::for_app(&args, &prefs, window.clone(), Some(ram.clone()));
        assert_eq!((&r.adapter, r.allow_software), (&None, false));
        assert_eq!(r.setting_adapter.as_deref(), Some("Card B"));
        assert_eq!(r.window_adapter, window);
        assert_eq!(r.budget_mib, Some(1024));
        assert!(r.ram_budget.is_some_and(|b| b.same(&ram)));
        // a flag is kept apart from the setting; the limit of the flag wins
        let args = Args::parse_from([
            "terrane-app",
            "--gpu-adapter",
            "1",
            "--gpu-mem",
            "2G",
            "--gpu-allow-software",
        ]);
        let r = ComputeRequest::for_app(&args, &prefs, None, None);
        assert_eq!(r.adapter.as_deref(), Some("1"));
        assert_eq!(r.setting_adapter.as_deref(), Some("Card B"));
        assert!(r.allow_software && r.window_adapter.is_none() && r.ram_budget.is_none());
        assert_eq!(r.budget_mib, Some(2048));
        let r = ComputeRequest::for_app(&Args::default(), &PerfPrefs::default(), None, None);
        assert_eq!((r.setting_adapter, r.budget_mib), (None, None));
    }

    #[test]
    fn compute_opens_on_lavapipe_but_auto_does_not_use_it() {
        let store = tempfile::tempdir().unwrap();
        let open = open_compute(&ComputeRequest {
            store_dir: Some(store.path().to_path_buf()),
            ..Default::default()
        });
        let Some(h) = open.handles else {
            // No Vulkan: nothing panics, the app runs on the CPU.
            assert!(
                open.notes.iter().any(|n| n.contains("CPU")),
                "{:?}",
                open.notes
            );
            return;
        };
        let caps = h.executor.caps().clone();
        if caps.kind != terrane_core::gpu::types::AdapterKind::Software
            || std::env::var("TERRANE_GPU_ALLOW_SOFTWARE").is_ok()
        {
            return;
        }
        assert!(!h.usable(), "software adapter not allowed");
        assert!(
            open.selftest.is_none(),
            "not allowed: no self-test burns the CPU"
        );
        static SPEC: NodeSpec = NodeSpec::new("test.node", "Test", "test");
        let params = Params::default();
        let snap = BackendSnapshot::take(Some(&h.setup(ComputePolicy::Auto)), JobSize::new(64, 64));
        let d = snap.plan(&NodeQuery::eval(&SPEC, &params, &["height"]));
        assert_eq!(d.cpu_reason, Some(CpuReason::SoftwareAdapter));
        // With --gpu-allow-software the gate opens.
        let dir = tempfile::tempdir().unwrap();
        let open = open_compute(&ComputeRequest {
            allow_software: true,
            store_dir: Some(dir.path().to_path_buf()),
            ..Default::default()
        });
        assert!(open.selftest.is_some(), "allowed: the self-test starts");
        let h2 = open.handles.expect("opened before");
        assert!(h2.usable());
        assert!(h2.executor.status().adapter.is_empty() || !h2.adapter().is_empty());
    }

    /// M2 verify gpu: with `--gpu-allow-software` the app self-tests the kernels in the
    /// background and then plans Noise, Blur and Thermal Erosion on the GPU (before, no kernel
    /// was ever self-tested in the app, so every node stayed on the CPU: `SelfTestPending`).
    /// A second start reads the stored results and runs no probe.
    #[test]
    fn allowed_software_adapter_runs_the_kernels_after_the_selftest() {
        let dir = tempfile::tempdir().unwrap();
        let req = ComputeRequest {
            allow_software: true,
            store_dir: Some(dir.path().to_path_buf()),
            ..Default::default()
        };
        let open = open_compute(&req);
        let Some(h) = open.handles else {
            eprintln!("no Vulkan compute device: skipped");
            return;
        };
        let report = open
            .selftest
            .expect("the self-test starts on a usable executor")
            .join()
            .expect("the self-test thread does not panic");
        let nodes = node_registry();
        let size = JobSize::new(2048, 2048);
        for (type_id, out) in [
            ("basic.noise", "height"),
            ("basic.blur", "height"),
            ("erosion.thermal_erosion", "height"),
        ] {
            let r = report
                .get(type_id)
                .unwrap_or_else(|| panic!("{type_id} probed"));
            assert_eq!(
                r.outcome,
                selftest::Outcome::Passed,
                "{type_id}: {:?}",
                r.record
            );
            assert!(r.ran);
            let spec = nodes.spec(type_id).unwrap();
            let params = Params::defaults(spec.params);
            for policy in [ComputePolicy::Auto, ComputePolicy::GpuPreferred] {
                let snap = BackendSnapshot::take(Some(&h.setup(policy)), size);
                let d = snap.plan(&NodeQuery::eval(spec, &params, &[out]));
                assert!(d.tag.is_gpu(), "{type_id} {policy:?}: {d:?}");
            }
            let snap = BackendSnapshot::take(Some(&h.setup(ComputePolicy::CpuOnly)), size);
            let d = snap.plan(&NodeQuery::eval(spec, &params, &[out]));
            assert_eq!(d.cpu_reason, Some(CpuReason::Policy));
        }
        // A second start: the stored results apply at once, no probe runs again.
        let again = open_compute(&req);
        let h2 = again.handles.expect("opened before");
        let spec = nodes.spec("basic.noise").unwrap();
        let params = Params::defaults(spec.params);
        let snap = BackendSnapshot::take(Some(&h2.setup(ComputePolicy::Auto)), size);
        assert!(
            snap.plan(&NodeQuery::eval(spec, &params, &["height"]))
                .tag
                .is_gpu()
        );
        let rep2 = again.selftest.expect("started").join().unwrap();
        assert_eq!(rep2.probes_run(), 0);
    }

    /// GP2 gap: the stored calibration reaches the engine. A calibration that says the CPU is
    /// far faster for Noise turns the Auto plan at 2048 px to the CPU (`Cost`), where the
    /// static rule plans the GPU (see the test above).
    #[test]
    fn a_stored_calibration_gives_the_engine_the_measured_cost_model() {
        use terrane_core::gpu::cost::{CostTable, KernelCost};
        let dir = tempfile::tempdir().unwrap();
        let req = ComputeRequest {
            allow_software: true,
            store_dir: Some(dir.path().to_path_buf()),
            ..Default::default()
        };
        let open = open_compute(&req);
        let Some(h) = open.handles else {
            eprintln!("no Vulkan compute device: skipped");
            return;
        };
        assert!(
            open.notes.iter().any(|n| n.contains("cost model static")),
            "{:?}",
            open.notes
        );
        open.selftest.expect("started").join().expect("self-test");
        let nodes = node_registry();
        let spec = nodes.spec("basic.noise").unwrap();
        let params = Params::defaults(spec.params);
        let size = JobSize::new(2048, 2048);
        let plan =
            |h: &ComputeHandles| {
                BackendSnapshot::take(Some(&h.setup(ComputePolicy::Auto)), size)
                    .plan(&NodeQuery::eval(spec, &params, &["height"]))
            };
        assert!(plan(&h).tag.is_gpu(), "static rule: GPU");
        let kspec = h
            .kernels
            .lookup("basic.noise")
            .expect("noise kernel")
            .spec();
        let mut table = CostTable {
            up_rate: 1e9,
            down_rate: 1e9,
            t_fixed_ns: 1e6,
            ..CostTable::default()
        };
        table.set(
            kspec,
            KernelCost {
                gpu_ns_per_px: 100.0,
                cpu_wall_ns_per_px: 1.0,
            },
        );
        let caps = h.executor.caps().clone();
        let c = calibrate::Calibration {
            table,
            kernels: Vec::new(),
            strip_rows: 64,
            side: 1024,
            cpu_threads: 3,
            software: caps.is_software(),
            adapter_kind: caps.kind,
            notes: Vec::new(),
        };
        let store = GpuStore::new(dir.path());
        calibrate::store_calibration(&store, &caps, &c).unwrap();
        let again = open_compute(&req);
        assert!(
            again
                .notes
                .iter()
                .any(|n| n.contains("cost model measured")),
            "{:?}",
            again.notes
        );
        let h2 = again.handles.expect("opened before");
        if let Some(t) = again.selftest {
            t.join().expect("self-test");
        }
        let d = plan(&h2);
        assert_eq!(d.cpu_reason, Some(CpuReason::Cost), "{d:?}");
    }

    #[test]
    fn a_bad_adapter_name_leaves_compute_off() {
        let open = open_compute(&ComputeRequest {
            adapter: Some("no-such-adapter-xyz".into()),
            ..Default::default()
        });
        assert!(open.handles.is_none());
        assert!(open.notes.iter().any(|n| n.contains("CPU")));
    }

    /// A compute device on the software adapter with the limit `mib`, or `None` without Vulkan.
    fn opened(req: ComputeRequest) -> Option<(ComputeHandles, Vec<String>)> {
        let store = tempfile::tempdir().expect("temp dir");
        let open = open_compute(&ComputeRequest {
            store_dir: Some(store.path().to_path_buf()),
            ..req
        });
        if open.handles.is_none() {
            eprintln!("no Vulkan compute device: skipped");
        }
        Some((open.handles?, open.notes))
    }

    #[test]
    fn the_order_of_the_adapters() {
        use AdapterSource::*;
        let name = |n: &str| Some(AdapterSelector::Name(n.into()));
        let order =
            |flag: Option<&str>, var: Option<&str>, set: Option<&str>, win: Option<&str>| {
                let own = |s: Option<&str>| s.map(str::to_string);
                let req = ComputeRequest {
                    adapter: own(flag),
                    setting_adapter: own(set),
                    window_adapter: own(win),
                    ..Default::default()
                };
                adapter_order(&req, var.and_then(AdapterSelector::parse))
            };
        let (f, v, s, w) = (Some("F"), Some("V"), Some("S"), Some("W"));
        assert_eq!(order(f, v, s, w), [(Flag, name("F"))]);
        assert_eq!(order(None, v, s, w), [(Variable, name("V"))]);
        assert_eq!(
            order(None, None, s, w),
            [(Settings, name("S")), (Window, name("W")), (Ranking, None)]
        );
        assert_eq!(
            order(None, None, None, w),
            [(Window, name("W")), (Ranking, None)]
        );
        assert_eq!(
            order(None, None, s, None),
            [(Settings, name("S")), (Ranking, None)]
        );
        assert_eq!(order(None, None, None, None), [(Ranking, None)]);
        // an empty flag is no choice; a setting is always a name, also when it is a number
        assert_eq!(order(Some(" "), v, s, w), [(Variable, name("V"))]);
        assert_eq!(
            order(Some("1"), None, None, None),
            [(Flag, Some(AdapterSelector::Index(1)))]
        );
        assert_eq!(
            order(None, None, Some("1"), None),
            [(Settings, name("1")), (Ranking, None)]
        );
        assert_eq!(order(None, None, Some(""), None), [(Ranking, None)]);
    }

    #[test]
    fn the_memory_limit_of_the_settings_reaches_the_executor() {
        for (mib, bytes) in [(256, 268_435_456), (1, 256 << 20), (u64::MAX, 16 << 30)] {
            let Some((h, notes)) = opened(ComputeRequest {
                budget_mib: Some(mib),
                ..Default::default()
            }) else {
                return;
            };
            assert_eq!(h.executor.status().budget_bytes, bytes, "{mib} MiB");
            let line = format!("GPU memory limit {} MiB (set)", bytes >> 20);
            assert!(notes.iter().any(|n| n.contains(&line)), "{notes:?}");
        }
    }

    #[test]
    fn a_build_lowers_the_limit_and_its_end_gives_the_old_one_back() {
        let Some((h, _)) = opened(ComputeRequest {
            budget_mib: Some(1024),
            ..Default::default()
        }) else {
            return;
        };
        let mut app = terrane_app_core::state::AppState::default();
        app.bridge.set_compute(Some(&h));
        let limit = || h.executor.status().budget_bytes >> 20;
        assert_eq!(limit(), 1024);
        // a limit that is changed now is for the next start, also when a build ends
        app.prefs.perf.gpu_mem_budget = Some(512);
        let (perf, preview) = (app.prefs.perf.clone(), app.prefs.preview.clone());
        app.bridge.set_prefs(&perf, &preview);
        app.bridge.set_build_running(true);
        assert_eq!(limit(), 256, "while a build runs");
        app.bridge.set_build_running(false);
        assert_eq!(limit(), 1024);
    }

    #[test]
    fn gpu_memory_that_is_ram_counts_in_the_budget_of_the_app() {
        let app = terrane_app_core::state::AppState::default();
        let ram = app.bridge.budget();
        let Some((h, _)) = opened(ComputeRequest {
            ram_budget: Some(ram.clone()),
            ..Default::default()
        }) else {
            return;
        };
        if h.executor.caps().kind != terrane_core::gpu::types::AdapterKind::Software {
            return;
        }
        let before = ram.used();
        h.executor
            .run(0, &mut |gx| gx.alloc(1 << 20, 1, 1).map(|_| ()))
            .expect("a job");
        let pool = h.executor.status().pool_bytes;
        assert!(pool >= 4 << 20);
        assert_eq!(ram.used() - before, pool);
    }

    #[test]
    fn a_stored_adapter_that_is_gone_leaves_the_adapter_of_the_window() {
        let gone = || Some("no-such-adapter-xyz".to_string());
        let Some((h, notes)) = opened(ComputeRequest {
            setting_adapter: gone(),
            ..Default::default()
        }) else {
            return;
        };
        assert!(
            notes.iter().any(|n| n.contains("no-such-adapter-xyz")),
            "{notes:?}"
        );
        // a stored adapter that is there is used without a note
        let (_, notes) = opened(ComputeRequest {
            setting_adapter: Some(h.adapter()),
            window_adapter: gone(),
            ..Default::default()
        })
        .expect("opened before");
        assert!(notes.iter().all(|n| !n.contains("Settings")), "{notes:?}");
        // the flag is an order: no other adapter in its place
        let open = open_compute(&ComputeRequest {
            adapter: gone(),
            setting_adapter: Some(h.adapter()),
            ..Default::default()
        });
        assert!(open.handles.is_none());
    }

    #[test]
    fn kernel_registry_has_no_problems() {
        let mut notes = Vec::new();
        let _k = kernel_registry(&node_registry(), &mut notes);
        assert!(notes.is_empty(), "{notes:?}");
    }
}
