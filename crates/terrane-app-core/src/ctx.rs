//! GpuHandles and host context (plan 2.8, 2.10). Owner: A0.
//!
//! What a host (the eframe window or the kittest host in `terrane-app`) hands to
//! [`crate::core::AppCore::ui`] each frame, and what the core asks back. Nothing here names a
//! wgpu or eframe type: the viewport texture is an egui [`TextureId`] the host registered with its
//! own egui-wgpu renderer, and the compute runtime is the engine's [`GpuExecutor`] trait object.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use egui::TextureId;
use serde::Serialize;
use terrane_core::gpu::cost::{CostModel, StaticCost};
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{ComputePolicy, GpuExecutor, GpuSetup};

use crate::native_dialog::NativeFileRequest;

/// The text of the banner shown after the viewport device was lost (plan 2.10).
pub const DEVICE_LOST_MESSAGE: &str = "The graphics device was reset. Restart Terrane to continue.";

/// The offscreen viewport image the host rendered and registered with its egui renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportTexture {
    /// Texture id to paint with `egui::Image`.
    pub id: TextureId,
    /// Size in physical pixels.
    pub size: [u32; 2],
}

/// Which host runs the core.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum HostKind {
    /// The eframe window.
    #[default]
    Window,
    /// The kittest host (own device, no window; tests and `--offscreen`).
    Kittest,
}

impl HostKind {
    /// Lower-case name for logs and the UI dump.
    pub const fn name(self) -> &'static str {
        match self {
            HostKind::Window => "window",
            HostKind::Kittest => "kittest",
        }
    }
}

/// The renderer of the viewport (the window's device or the kittest host's own device).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RendererInfo {
    /// Adapter name, e.g. `llvmpipe (LLVM 20.1.2, 256 bits)`.
    pub adapter: String,
    /// Backend name: `Vulkan` or `Gl`.
    pub backend: String,
    /// The adapter is a CPU (software) rasteriser.
    pub software: bool,
    /// Last measured GPU time of one viewport frame in milliseconds (render and wait), if any.
    pub frame_ms: Option<f64>,
}

/// The compute runtime handed to the core: the executor on its own device and the kernel
/// registry built with `terrane_gpu_kernels::attach`.
#[derive(Clone)]
pub struct ComputeHandles {
    pub executor: Arc<dyn GpuExecutor>,
    pub kernels: Arc<GpuRegistry>,
    /// The engine's cost model: GP2's measured model when a usable calibration is stored for
    /// this adapter and driver (`terrane_gpu::calibrate::install`), else the static rule.
    pub cost: Arc<dyn CostModel>,
}

impl ComputeHandles {
    /// Handles with the static cost model.
    pub fn new(executor: Arc<dyn GpuExecutor>, kernels: Arc<GpuRegistry>) -> Self {
        Self {
            executor,
            kernels,
            cost: Arc::new(StaticCost),
        }
    }

    /// The same handles with another cost model.
    pub fn with_cost(mut self, cost: Arc<dyn CostModel>) -> Self {
        self.cost = cost;
        self
    }

    /// The adapter name of the executor.
    pub fn adapter(&self) -> String {
        self.executor.caps().adapter_name.clone()
    }

    /// Whether the planner may use the executor at all (a software adapter is usable only when
    /// the user allowed it, `--gpu-allow-software`).
    pub fn usable(&self) -> bool {
        self.executor.caps().usable()
    }

    /// The engine's [`GpuSetup`] for a compute policy, with the handles' cost model.
    pub fn setup(&self, policy: ComputePolicy) -> GpuSetup {
        GpuSetup::new(
            self.executor.clone(),
            self.kernels.clone(),
            policy,
            self.cost.clone(),
        )
    }
}

impl fmt::Debug for ComputeHandles {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ComputeHandles")
            .field("adapter", &self.executor.caps().adapter_name)
            .field("usable", &self.usable())
            .field("kernels", &self.kernels.len())
            .finish()
    }
}

/// The GPU side of one frame, as the core sees it (plan 2.8: `AppCore::ui(.., gpu: &GpuHandles)`).
#[derive(Clone, Debug, Default)]
pub struct GpuHandles {
    /// The offscreen viewport image of this frame, if the host has one.
    pub viewport: Option<ViewportTexture>,
    /// The viewport renderer.
    pub renderer: RendererInfo,
    /// The compute executor and kernels; `None` when no Vulkan compute device exists.
    pub compute: Option<ComputeHandles>,
    /// Set once the viewport device was lost (message of the driver or of the simulation).
    pub device_lost: Option<String>,
}

impl GpuHandles {
    /// Handles with nothing: no viewport image, no compute (CPU only).
    pub fn none() -> Self {
        Self::default()
    }

    /// A one-line summary for the status bar: the compute adapter or `CPU`.
    pub fn compute_label(&self) -> String {
        match &self.compute {
            Some(c) if c.usable() => format!("GPU {}", c.adapter()),
            Some(c) => format!("CPU (GPU {} not used)", c.adapter()),
            None => "CPU".into(),
        }
    }
}

/// Facts about the host and the command line that the core and panels may read.
#[derive(Clone, Debug, Serialize)]
pub struct HostInfo {
    pub kind: HostKind,
    /// AccessKit was enabled (`--dump-ui` or a script).
    pub accesskit: bool,
    /// Threads of the evaluation pool (T).
    pub threads: u32,
    /// The compute policy from `--compute` or the default (Auto).
    #[serde(serialize_with = "ser_policy")]
    pub compute: ComputePolicy,
    /// Animations are off (`--no-animations`).
    pub no_animations: bool,
    /// The host can show the file dialog of the desktop. Off for scripts and tests, which use
    /// the browser of the app.
    pub native_dialogs: bool,
}

fn ser_policy<S: serde::Serializer>(p: &ComputePolicy, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(policy_name(*p))
}

/// The command-line name of a compute policy.
pub const fn policy_name(p: ComputePolicy) -> &'static str {
    match p {
        ComputePolicy::Auto => "auto",
        ComputePolicy::CpuOnly => "cpu",
        ComputePolicy::GpuPreferred => "gpu",
    }
}

impl Default for HostInfo {
    fn default() -> Self {
        Self {
            kind: HostKind::Window,
            accesskit: false,
            threads: 1,
            compute: ComputePolicy::Auto,
            no_animations: false,
            native_dialogs: false,
        }
    }
}

/// What the core asks the host to do after a frame. The host takes it with
/// [`crate::core::AppCore::take_requests`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HostRequests {
    /// The viewport rectangle in physical pixels: the host renders the next image at this size.
    pub viewport_size: Option<[u32; 2]>,
    /// Write a screenshot of the next frame to this file.
    pub screenshot: Option<PathBuf>,
    /// Show the file dialog of the desktop; the answer goes to
    /// [`crate::core::AppCore::file_dialog_answer`].
    pub file_dialog: Option<NativeFileRequest>,
    /// Close the window / end the offscreen run.
    pub close: bool,
    /// Ask for another frame soon (animations, pending work).
    pub repaint: bool,
}

impl HostRequests {
    /// Merge `later` into `self` (later values win, flags are or-ed).
    pub fn merge(&mut self, later: HostRequests) {
        if later.viewport_size.is_some() {
            self.viewport_size = later.viewport_size;
        }
        if later.screenshot.is_some() {
            self.screenshot = later.screenshot;
        }
        if later.file_dialog.is_some() {
            self.file_dialog = later.file_dialog;
        }
        self.close |= later.close;
        self.repaint |= later.repaint;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::gpu::types::{AdapterKind, GpuCaps, GpuError, GpuJob, GpuStatus, SelfTest};

    struct FakeExec(GpuCaps);
    impl GpuExecutor for FakeExec {
        fn caps(&self) -> &GpuCaps {
            &self.0
        }
        fn selftest(&self, _: &str, _: u32) -> SelfTest {
            SelfTest::Pending
        }
        fn run(&self, _: u64, _: &mut GpuJob<'_>) -> Result<(), GpuError> {
            Ok(())
        }
        fn shrink(&self, _: u64) {}
        fn status(&self) -> GpuStatus {
            GpuStatus::default()
        }
    }

    fn handles(kind: AdapterKind, allow: bool) -> ComputeHandles {
        let mut caps = GpuCaps::portable("test adapter", kind);
        caps.allow_software = allow;
        ComputeHandles::new(Arc::new(FakeExec(caps)), Arc::new(GpuRegistry::new()))
    }

    #[test]
    fn compute_label_names_cpu_or_the_adapter() {
        let mut g = GpuHandles::none();
        assert_eq!(g.compute_label(), "CPU");
        g.compute = Some(handles(AdapterKind::Software, false));
        assert_eq!(g.compute_label(), "CPU (GPU test adapter not used)");
        g.compute = Some(handles(AdapterKind::Software, true));
        assert_eq!(g.compute_label(), "GPU test adapter");
        g.compute = Some(handles(AdapterKind::Discrete, false));
        assert_eq!(g.compute_label(), "GPU test adapter");
    }

    #[test]
    fn compute_handles_build_a_setup_with_the_policy() {
        let h = handles(AdapterKind::Discrete, false);
        assert!(h.usable());
        assert_eq!(h.adapter(), "test adapter");
        let s = h.setup(ComputePolicy::CpuOnly);
        assert_eq!(s.policy, ComputePolicy::CpuOnly);
        assert!(format!("{h:?}").contains("test adapter"));
    }

    #[test]
    fn requests_merge_keeps_later_values_and_ors_flags() {
        let mut a = HostRequests {
            viewport_size: Some([10, 10]),
            repaint: true,
            ..Default::default()
        };
        a.merge(HostRequests {
            viewport_size: Some([20, 30]),
            screenshot: Some("x.png".into()),
            ..Default::default()
        });
        assert_eq!(a.viewport_size, Some([20, 30]));
        assert_eq!(a.screenshot, Some(PathBuf::from("x.png")));
        assert!(a.repaint && !a.close);
        a.merge(HostRequests::default());
        assert_eq!(a.viewport_size, Some([20, 30]));
    }

    #[test]
    fn names_are_stable() {
        assert_eq!(HostKind::Window.name(), "window");
        assert_eq!(HostKind::Kittest.name(), "kittest");
        assert_eq!(policy_name(ComputePolicy::Auto), "auto");
        assert_eq!(policy_name(ComputePolicy::CpuOnly), "cpu");
        assert_eq!(policy_name(ComputePolicy::GpuPreferred), "gpu");
        let j = serde_json::to_value(HostInfo::default()).unwrap();
        assert_eq!(j["compute"], "auto");
        assert!(DEVICE_LOST_MESSAGE.starts_with("The graphics device was reset."));
    }
}
