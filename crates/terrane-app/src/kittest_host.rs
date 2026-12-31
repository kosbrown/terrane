//! Kittest host with its own lavapipe device (plan 2.8, UI tier A). Owner: A0.
//!
//! Runs [`AppCore`] in an `egui_kittest::Harness` whose egui-wgpu renderer sits on a device the
//! host creates itself (software adapters first, no X server needed). The viewport image is the
//! same [`ViewportDriver`] scene the window shows. Used by tests and by `terrane-app --offscreen`.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::Path;

use egui_kittest::Harness;
use egui_kittest::wgpu::{WgpuTestRenderer, default_wgpu_setup};
use serde_json::Value;
use terrane_app_core::automation::ScriptRunner;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::{ComputeHandles, GpuHandles, HostInfo, HostKind};
use terrane_panel_viewport::backend;

use crate::cli::{Args, LossPlace};
use crate::eframe_host::simulate_loss;
use crate::gpu::{
    ComputeRequest, FrameStats, MEASURE_SIZE, ViewportDriver, checksum, measure_frame_time,
};

/// Everything the harness closure owns.
pub struct HostState {
    pub core: AppCore,
    pub gpu: GpuHandles,
    pub driver: ViewportDriver,
    pub rs: egui_wgpu::RenderState,
    want: Option<[u32; 2]>,
    frames: u32,
    /// The command line, for `--simulate-device-loss`.
    args: Args,
    /// A2: the script runner (paints its caption inside the pass).
    pub script: Option<ScriptRunner>,
}

impl HostState {
    fn frame(&mut self, ui: &mut egui::Ui) {
        self.frames += 1;
        simulate_loss(&self.args, self.frames, LossPlace::Start, &self.rs.device);
        self.driver.prepare(&self.rs, self.want, &mut self.gpu);
        simulate_loss(&self.args, self.frames, LossPlace::Panels, &self.rs.device);
        // kittest puts the closure inside an 8 px margin; the app takes the whole window, as
        // in eframe, so both hosts lay out the same.
        let rect = ui.ctx().content_rect();
        let mut root = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        self.core.ui(&mut root, &self.gpu);
        if let Some(s) = &self.script {
            s.paint(ui.ctx());
        }
        let req = self.core.take_requests();
        if req.viewport_size.is_some() {
            self.want = req.viewport_size;
        }
        simulate_loss(&self.args, self.frames, LossPlace::Paint, &self.rs.device);
    }
}

/// Create the kittest host's own render state (software adapters first, as kittest does).
pub fn render_state() -> Result<egui_wgpu::RenderState, String> {
    let setup = default_wgpu_setup();
    let instance = pollster::block_on(setup.new_instance());
    pollster::block_on(egui_wgpu::RenderState::create(
        &egui_wgpu::WgpuConfiguration {
            wgpu_setup: setup,
            ..Default::default()
        },
        &instance,
        None,
        egui_wgpu::RendererOptions::PREDICTABLE,
    ))
    .map_err(|e| format!("kittest host: no wgpu device: {e}"))
}

/// The kittest host.
pub struct KittestHost {
    harness: Harness<'static, HostState>,
}

impl KittestHost {
    /// A host of `size` points running `core`, with `compute` handed to it.
    pub fn new(
        core: AppCore,
        size: [u32; 2],
        compute: Option<ComputeHandles>,
        accesskit: bool,
        args: &Args,
    ) -> Result<Self, String> {
        let rs = render_state()?;
        let driver = ViewportDriver::new(&rs);
        let mut core = core;
        crate::render_bridge::install(&mut core, &rs);
        let state = HostState {
            core,
            gpu: GpuHandles {
                compute,
                ..GpuHandles::none()
            },
            driver,
            rs: rs.clone(),
            want: None,
            frames: 0,
            args: args.clone(),
            script: None,
        };
        let harness = Harness::builder()
            .with_size(egui::vec2(size[0] as f32, size[1] as f32))
            .with_max_steps(64)
            .renderer(WgpuTestRenderer::from_render_state(rs))
            .build_ui_state(|ui, s: &mut HostState| s.frame(ui), state);
        let mut host = Self { harness };
        // egui_kittest makes a glyph no font has a panic (for its own snapshot tests); the
        // offscreen host is the app, so a CJK or emoji character in a name, a path or typed text
        // draws a box as in the window.
        host.harness
            .ctx
            .set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
        let wake = terrane_ui_kit::pace::waker(&host.harness.ctx);
        let state = host.harness.state_mut();
        let lost = state.driver.lost().check();
        backend::connect(state.core.extensions(), wake, lost);
        if accesskit {
            // kittest builds the AccessKit tree anyway; this adds the label capture for dumps.
            let ctx = host.harness.ctx.clone();
            host.harness.state_mut().core.enable_accesskit(&ctx);
        }
        Ok(host)
    }

    /// The A0 shell for the command line. `compute` opens the compute device for the core, which
    /// has the settings.
    pub fn for_args(
        args: &Args,
        host: HostInfo,
        compute: impl FnOnce(&AppCore) -> Option<ComputeHandles>,
    ) -> Result<Self, String> {
        let mut core = AppCore::new(
            crate::render_bridge::panels(),
            HostInfo {
                kind: HostKind::Kittest,
                ..host
            },
        );
        core.set_theme(crate::eframe_host::theme_settings(args));
        let core = crate::record::prepare_core(core, args);
        let compute = compute(&core);
        Self::new(
            core,
            args.window(),
            compute,
            args.dump_ui.is_some() || args.script.is_some(),
            args,
        )
    }

    /// Run `n` frames.
    pub fn step(&mut self, n: usize) {
        self.harness.run_steps(n);
    }

    pub fn state(&self) -> &HostState {
        self.harness.state()
    }

    pub fn state_mut(&mut self) -> &mut HostState {
        self.harness.state_mut()
    }

    pub fn ctx(&self) -> &egui::Context {
        &self.harness.ctx
    }

    /// The input of the next frame (A2: the script's virtual time and events).
    pub fn input_mut(&mut self) -> &mut egui::RawInput {
        self.harness.input_mut()
    }

    /// Render the window and write it as PNG.
    pub fn screenshot(&mut self, path: &Path) -> Result<(), String> {
        let img = self.harness.render()?;
        img.save(path)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))
    }

    /// Render the window to an image.
    pub fn render(&mut self) -> Result<image::RgbaImage, String> {
        self.harness.render()
    }

    /// The UI dump with the viewport image's checksum.
    pub fn dump_ui(&self) -> Value {
        let s = self.harness.state();
        let mut v = s.core.dump_ui(&self.harness.ctx, &s.gpu);
        v["viewport"] = viewport_json(&s.driver, &s.rs);
        v
    }

    /// Frame time of the 150k-triangle scene at 800 x 500 on this host's device.
    pub fn measure(&self, frames: usize) -> Result<FrameStats, String> {
        let rs = &self.harness.state().rs;
        measure_frame_time(&rs.device, &rs.queue, MEASURE_SIZE, frames)
    }
}

/// `{size, checksum, nonblank}` of the viewport image, or `{error}`.
pub fn viewport_json(driver: &ViewportDriver, rs: &egui_wgpu::RenderState) -> Value {
    match driver.read_back(rs) {
        Ok((size, px)) => serde_json::json!({
            "size": size,
            "checksum": format!("{:016x}", checksum(&px)),
            "triangles": driver.scene().map(|s| s.triangles()),
            "render_error": driver.error(),
        }),
        Err(e) => serde_json::json!({ "error": e }),
    }
}

/// Open the compute device of an offscreen run. The kittest device prefers software adapters;
/// compute keeps its own ranking.
fn open_compute(args: &Args, core: &AppCore) -> Option<ComputeHandles> {
    let app = core.app();
    let ram = Some(app.bridge.budget());
    let open = crate::gpu::open_compute(&ComputeRequest::for_app(args, &app.prefs.perf, None, ram));
    for n in &open.notes {
        crate::log::info(n);
    }
    // The background self-test applies its results itself; the handle is not joined.
    drop(open.selftest);
    open.handles
}

/// Run the first frames. After a loss of the device this run ends as the window's does.
fn step_or_leave(h: &mut KittestHost, args: &Args) {
    for _ in 0..args.settle_frames() {
        let stepped = catch_unwind(AssertUnwindSafe(|| h.step(1)));
        if let Some(message) = h.state().driver.lost().get() {
            let empty = AppCore::new(Vec::new(), HostInfo::default());
            let core = std::mem::replace(&mut h.state_mut().core, empty);
            crate::recover::leave(core, args, &message);
        }
        if let Err(panic) = stepped {
            resume_unwind(panic);
        }
    }
}

/// `--offscreen`: run the shell in the kittest host, do the one-shot outputs, return the exit
/// code.
pub fn run(args: &Args, host: HostInfo) -> i32 {
    let mut h = match KittestHost::for_args(args, host, |core| open_compute(args, core)) {
        Ok(h) => h,
        Err(e) => {
            crate::log::error(&e);
            return 1;
        }
    };
    let session = match crate::record::ScriptSession::from_args(args) {
        Ok(s) => s,
        Err(e) => {
            crate::log::error(&e);
            return 1;
        }
    };
    step_or_leave(&mut h, args);
    let mut code = 0;
    if args.measure_frame_time {
        match h.measure(60) {
            Ok(s) => println!("{}", serde_json::to_string(&s).unwrap_or_default()),
            Err(e) => {
                crate::log::error(&format!("frame time: {e}"));
                code = 1;
            }
        }
    }
    if let Some(target) = &args.dump_ui {
        let text = serde_json::to_string_pretty(&h.dump_ui()).unwrap_or_default();
        if let Err(e) = crate::eframe_host::write_dump(target, &text) {
            crate::log::error(&e.to_string());
            code = 1;
        }
    }
    if let Some(p) = &args.screenshot
        && let Err(e) = h.screenshot(p)
    {
        crate::log::error(&format!("screenshot: {e}"));
        code = 1;
    }
    if let Some(s) = session {
        let c = crate::record::run_kittest(&mut h, s, args.settle_frames());
        if c != 0 {
            code = c;
        }
    }
    h.state_mut().core.end_work(true);
    code
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use terrane_app_core::ctx::DEVICE_LOST_MESSAGE;
    use terrane_app_core::panel::Slot;
    use terrane_ui_kit::hit::{HitRegistry, HitRole};

    fn host(loss: Option<u32>) -> Option<KittestHost> {
        let core = AppCore::shell(HostInfo {
            kind: HostKind::Kittest,
            ..HostInfo::default()
        });
        let losses = loss.map(|n| format!("--simulate-device-loss={n}"));
        let args = Args::parse_from(std::iter::once("terrane-app".to_string()).chain(losses));
        match KittestHost::new(core, [1600, 1000], None, true, &args) {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("{e}: skipped");
                None
            }
        }
    }

    #[test]
    fn kittest_host_shows_the_offscreen_viewport_texture() {
        let Some(mut h) = host(None) else { return };
        h.step(4);
        let s = h.state();
        let tex = s.gpu.viewport.expect("viewport texture");
        let reg = HitRegistry::frame(h.ctx());
        let pane = reg.pane(Slot::Viewport.pane()).expect("viewport pane").rect;
        let ppp = h.ctx().pixels_per_point();
        assert_eq!(
            tex.size,
            [
                (pane.width() * ppp).round() as u32,
                (pane.height() * ppp).round() as u32
            ]
        );
        assert!(s.driver.info().frame_ms.is_some());
        let img = h.render().expect("render");
        // The pixel in the middle of the viewport pane equals the offscreen image's middle.
        let (size, px) = h.state().driver.read_back(&h.state().rs).unwrap();
        let (cx, cy) = (size[0] / 2, size[1] / 2);
        let i = ((cy * size[0] + cx) * 4) as usize;
        let x = (pane.min.x * ppp).round() as u32 + cx;
        let y = (pane.min.y * ppp).round() as u32 + cy;
        let p = img.get_pixel(x, y).0;
        for c in 0..3 {
            assert!(
                (i32::from(p[c]) - i32::from(px[i + c])).abs() <= 2,
                "window {p:?} vs offscreen {:?}",
                &px[i..i + 4]
            );
        }
        assert_ne!(&p[0..3], &[0x12, 0x13, 0x16], "terrain, not canvas");
        // Every slot of the Main screen is there.
        for slot in Slot::ALL {
            assert!(reg.pane(slot.pane()).is_some(), "{slot:?}");
        }
        assert!(reg.undersized_targets().is_empty());
        let dump = h.dump_ui();
        assert_eq!(dump["host"]["kind"], "Kittest");
        assert!(dump["viewport"]["checksum"].is_string());
        assert!(
            dump["accesskit"]
                .as_array()
                .is_some_and(|a| a.iter().any(|n| n["label"] == "Build"))
        );
    }

    #[test]
    fn text_without_a_glyph_draws_a_box_instead_of_panicking() {
        let Some(mut h) = host(None) else { return };
        h.step(1);
        h.state_mut()
            .core
            .toasts()
            .push(terrane_ui_kit::tokens::Status::Info, "漢字 🙂 ✓");
        h.step(3);
        assert_eq!(
            h.ctx().missing_glyph_policy(),
            egui::MissingGlyphPolicy::Tofu
        );
    }

    #[test]
    fn simulated_device_loss_autosaves_and_shows_the_banner() {
        let d = tempfile::tempdir().unwrap();
        let Some(mut h) = host(Some(2)) else { return };
        h.state_mut().core = AppCore::shell(HostInfo::default()).with_autosave(Box::new(
            terrane_app_core::core::ProjectAutosave {
                project: terrane_core::project::format::Project::default(),
                dir: Some(d.path().to_path_buf()),
            },
        ));
        h.step(6);
        let s = h.state();
        assert!(s.gpu.device_lost.is_some());
        assert!(s.gpu.viewport.is_none());
        let saved = match &s.core.device_lost().autosave {
            Some(Ok(p)) => p.clone(),
            other => panic!("autosave: {other:?}"),
        };
        assert!(saved.exists());
        let reg = HitRegistry::frame(h.ctx());
        let banner = reg.by_role(HitRole::Banner);
        assert!(
            banner
                .iter()
                .any(|b| b.label.starts_with(DEVICE_LOST_MESSAGE))
        );
    }
}
