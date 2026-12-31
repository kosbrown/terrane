//! eframe host: the window (plan 2.8). Owner: A0.
//!
//! A thin `eframe::App` around [`AppCore`]: it creates the [`ViewportDriver`] on the window's
//! egui-wgpu device (with the device-lost callback), opens the compute executor on its own
//! device on the same adapter, hands both to the core every frame, and carries out the core's
//! requests (window title, screenshot, close). `--screenshot` and `--dump-ui` act after
//! `--frames` frames (default 5) and then close the window unless a script runs.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

use egui::{ColorImage, ViewportCommand};
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::{ComputeHandles, GpuHandles, HostInfo, HostKind};
use terrane_panel_viewport::backend;
use terrane_ui_kit::theme::ThemeSettings;

use crate::cli::{Args, LossPlace, MIN_WINDOW};
use crate::gpu::{
    ComputeRequest, LostSignal, MEASURE_SIZE, ViewportDriver, measure_frame_time, open_compute,
};
use crate::kittest_host::viewport_json;
use crate::native_dialog::{DialogEvent, NativeDialogs};
use crate::record::{ScriptSession, WindowShots, prepare_core, window_after_frame};

/// Theme settings from the command line.
pub fn theme_settings(args: &Args) -> ThemeSettings {
    let mut s = ThemeSettings::default();
    if let Some(m) = args.theme {
        s.mode = m;
    }
    if let Some(u) = args.ui_scale {
        s.ui_scale = u;
    }
    if args.no_animations {
        s.reduce_motion = true;
    }
    s
}

/// Write a dump to a file or stdout (`-`).
pub fn write_dump(target: &str, text: &str) -> Result<(), String> {
    if target == "-" {
        println!("{text}");
        Ok(())
    } else {
        std::fs::write(target, text).map_err(|e| format!("cannot write {target}: {e}"))
    }
}

/// Save an egui screenshot as PNG.
pub fn save_color_image(img: &ColorImage, path: &Path) -> Result<(), String> {
    let [w, h] = img.resolution();
    let raw: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
    let buf = image::RgbaImage::from_raw(w as u32, h as u32, raw)
        .ok_or_else(|| "screenshot: wrong buffer size".to_string())?;
    buf.save(path)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

type Shot = Arc<Mutex<Option<Arc<ColorImage>>>>;

/// The window app.
struct WindowApp {
    core: AppCore,
    driver: Option<ViewportDriver>,
    compute: Option<ComputeHandles>,
    args: Args,
    frames: u32,
    /// The frame number for `--simulate-device-loss`: a script ends first.
    loss_frame: u32,
    want: Option<[u32; 2]>,
    title: String,
    shot: Shot,
    shot_path: Option<PathBuf>,
    shot_asked: bool,
    dumped: bool,
    measured: bool,
    exit: Arc<AtomicI32>,
    /// The lost signal, once the app has ended normally.
    ended: Arc<Mutex<Option<LostSignal>>>,
    /// A2: `--script` / `--record-frames`.
    session: Option<ScriptSession>,
    shots: WindowShots,
    /// The render state and GPU handles of the last frame (for dumps between frames).
    rs: Option<egui_wgpu::RenderState>,
    last_gpu: GpuHandles,
    closing: bool,
    /// The file dialogs of the desktop.
    dialogs: NativeDialogs,
}

impl WindowApp {
    /// After a loss of the display device: save, and start Terrane again.
    fn leave_if_lost(&mut self) {
        let lost = self.driver.as_ref().and_then(|d| d.lost().get());
        if let Some(message) = lost {
            let empty = AppCore::new(Vec::new(), HostInfo::default());
            let core = std::mem::replace(&mut self.core, empty);
            crate::recover::leave(core, &self.args, &message);
        }
    }

    fn fail(&self, msg: String) {
        crate::log::error(&msg);
        self.exit.store(1, Ordering::SeqCst);
    }

    fn one_shots(&mut self, ctx: &egui::Context, frame: &eframe::Frame, gpu: &GpuHandles) {
        let settle = self.args.settle_frames();
        if self.frames < settle {
            ctx.request_repaint();
            return;
        }
        if self.args.measure_frame_time && !self.measured {
            self.measured = true;
            match frame.wgpu_render_state() {
                Some(rs) => match measure_frame_time(&rs.device, &rs.queue, MEASURE_SIZE, 60) {
                    Ok(s) => println!("{}", serde_json::to_string(&s).unwrap_or_default()),
                    Err(e) => self.fail(format!("frame time: {e}")),
                },
                None => self.fail("frame time: no wgpu renderer".into()),
            }
        }
        if let Some(target) = self.args.dump_ui.clone()
            && !self.dumped
        {
            self.dumped = true;
            let mut v = self.core.dump_ui(ctx, gpu);
            if let (Some(d), Some(rs)) = (&self.driver, frame.wgpu_render_state()) {
                v["viewport"] = viewport_json(d, rs);
            }
            if let Err(e) = write_dump(
                &target,
                &serde_json::to_string_pretty(&v).unwrap_or_default(),
            ) {
                self.fail(e);
            }
        }
        if let Some(p) = self.args.screenshot.clone()
            && !self.shot_asked
        {
            self.shot_asked = true;
            self.shot_path = Some(p);
            let slot = self.shot.clone();
            let c2 = ctx.clone();
            ctx.request_screenshot(move |img| {
                if let Ok(mut s) = slot.lock() {
                    *s = Some(img);
                }
                c2.request_repaint();
            });
        }
        let taken = self.shot.lock().ok().and_then(|mut s| s.take());
        if let Some(img) = taken
            && let Some(p) = self.shot_path.take()
            && let Err(e) = save_color_image(&img, &p)
        {
            self.fail(e);
        }
        let shot_done =
            self.args.screenshot.is_none() || (self.shot_asked && self.shot_path.is_none());
        let measure_only = self.args.measure_frame_time && self.args.script.is_none();
        if (self.args.one_shot() || measure_only) && shot_done {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else if !shot_done {
            ctx.request_repaint();
        }
    }
}

/// egui panics when it draws with a lost device. The panic drops the app before the painter, so
/// the work is saved here, and the painter is never dropped. Any other panic goes on.
impl Drop for WindowApp {
    fn drop(&mut self) {
        let ended = self.ended.lock().is_ok_and(|e| e.is_some());
        if std::thread::panicking() && !ended {
            self.leave_if_lost();
        }
    }
}

impl eframe::App for WindowApp {
    /// A2: the script runs between frames, where the `HitRegistry` holds the last pass of the
    /// previous frame (egui may run a discarded sizing pass first), then injects this frame's
    /// time and events.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        let Some(s) = &mut self.session else { return };
        if self.frames > 0 && !self.closing {
            let (driver, rs, gpu) = (&self.driver, &self.rs, &self.last_gpu);
            let dump = |core: &AppCore| {
                let mut v = core.dump_ui(ctx, gpu);
                if let (Some(d), Some(rs)) = (driver, rs) {
                    v["viewport"] = viewport_json(d, rs);
                }
                v
            };
            if let Some(code) = window_after_frame(s, &mut self.shots, ctx, &mut self.core, dump) {
                if code != 0 {
                    self.exit.store(code, Ordering::SeqCst);
                }
                self.closing = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
        // also after the end: the time continues from the virtual clock
        if let Some(r) = s.runner.as_mut() {
            r.before_frame(raw_input);
        }
    }

    fn on_exit(&mut self) {
        let automated = crate::startup::is_automation(&self.args);
        self.core.end_work(automated);
        if let (Some(d), Ok(mut ended)) = (&self.driver, self.ended.lock()) {
            *ended = Some(d.lost().clone());
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frames += 1;
        if self.args.simulate_crash.is_some_and(|n| self.frames > n) {
            panic!("Simulated crash (--simulate-crash)");
        }
        if self.session.as_ref().is_none_or(|s| s.code.is_some()) {
            self.loss_frame += 1;
        }
        let mut gpu = GpuHandles {
            compute: self.compute.clone(),
            ..GpuHandles::none()
        };
        if let (Some(d), Some(rs)) = (&mut self.driver, frame.wgpu_render_state()) {
            simulate_loss(&self.args, self.loss_frame, LossPlace::Start, &rs.device);
            d.prepare(rs, self.want, &mut gpu);
            simulate_loss(&self.args, self.loss_frame, LossPlace::Panels, &rs.device);
        }
        if gpu.device_lost.is_some() {
            self.leave_if_lost();
        }
        while let Some((id, event)) = self.dialogs.try_event() {
            match event {
                DialogEvent::Opened => self.core.file_dialog_opened(id),
                DialogEvent::Answer(answer) => self.core.file_dialog_answer(id, answer),
            }
        }
        self.core.ui(ui, &gpu);
        // the paint of this frame would panic
        self.leave_if_lost();
        if let Some(r) = self.session.as_ref().and_then(|s| s.runner.as_ref()) {
            r.paint(&ctx);
        }
        if self.session.is_some() {
            if self.rs.is_none() {
                self.rs = frame.wgpu_render_state().cloned();
            }
            self.last_gpu = gpu.clone();
            ctx.request_repaint();
        }
        let req = self.core.take_requests();
        if req.viewport_size.is_some() && req.viewport_size != self.want {
            self.want = req.viewport_size;
            ctx.request_repaint();
        }
        if let Some(p) = req.screenshot {
            self.args.screenshot = Some(p);
            self.shot_asked = false;
        }
        if let Some(question) = req.file_dialog {
            self.dialogs.open(question, frame, &ctx);
        }
        self.dialogs.keep_only(self.core.waiting_file_dialog());
        if req.close {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        let title = self.core.window_title();
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        self.one_shots(&ctx, frame, &gpu);
        self.leave_if_lost();
        if let Some(rs) = frame.wgpu_render_state() {
            simulate_loss(&self.args, self.loss_frame, LossPlace::Paint, &rs.device);
        }
    }
}

/// `--simulate-device-loss`: lose the device when this is the frame and the place for it.
pub fn simulate_loss(args: &Args, frame: u32, place: LossPlace, device: &wgpu::Device) {
    let next = args.simulate_device_loss.first();
    if next.is_some_and(|l| l.is_now(frame, place)) {
        crate::gpu::lose_device(device);
    }
}

/// Run the window; returns the exit code.
pub fn run(args: Args, host: HostInfo, notes: &mut Vec<String>) -> i32 {
    let session = match ScriptSession::from_args(&args) {
        Ok(s) => s,
        Err(e) => {
            notes.push(e);
            return 1;
        }
    };
    let [w, h] = args.window();
    let core_host = HostInfo {
        kind: HostKind::Window,
        ..host
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([w as f32, h as f32])
            .with_min_inner_size([MIN_WINDOW[0] as f32, MIN_WINDOW[1] as f32])
            .with_title("Untitled - Terrane")
            .with_app_id("terrane"),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    let exit = Arc::new(AtomicI32::new(0));
    let exit2 = exit.clone();
    let ended = Arc::new(Mutex::new(None::<LostSignal>));
    let ended2 = ended.clone();
    let log = Arc::new(Mutex::new(Vec::<String>::new()));
    let log2 = log.clone();
    let window = || {
        eframe::run_native(
            "terrane",
            options,
            Box::new(move |cc| {
                let mut core = AppCore::new(crate::render_bridge::panels(), core_host);
                if let Some(rs) = &cc.wgpu_render_state {
                    crate::render_bridge::install(&mut core, rs);
                }
                core.set_theme(theme_settings(&args));
                let mut core = prepare_core(core, &args);
                core.app_mut().bridge.watch_memory();
                if args.dump_ui.is_some() || args.script.is_some() {
                    core.enable_accesskit(&cc.egui_ctx);
                }
                let mut session = session;
                if let Some(r) = session.as_mut().and_then(|s| s.runner.as_mut()) {
                    r.set_time_origin(cc.egui_ctx.input(|i| i.time));
                    r.attach(&mut core);
                }
                let (driver, window_adapter) = match &cc.wgpu_render_state {
                    Some(rs) => {
                        let d = ViewportDriver::new(rs);
                        let i = rs.adapter.get_info();
                        if let Ok(mut l) = log2.lock() {
                            l.push(format!(
                                "window: {} ({:?}, {:?}), surface {:?}",
                                i.name, i.backend, i.device_type, rs.target_format
                            ));
                        }
                        (Some(d), Some(i.name))
                    }
                    None => (None, None),
                };
                if let Some(d) = &driver {
                    let wake = terrane_ui_kit::pace::waker(&cc.egui_ctx);
                    backend::connect(core.extensions(), wake, d.lost().check());
                }
                let app = core.app();
                let ram = Some(app.bridge.budget());
                let request = ComputeRequest::for_app(&args, &app.prefs.perf, window_adapter, ram);
                let open = open_compute(&request);
                // The background self-test applies its results itself; the handle is not joined.
                drop(open.selftest);
                if let Ok(mut l) = log2.lock() {
                    l.extend(open.notes);
                }
                Ok(Box::new(WindowApp {
                    core,
                    driver,
                    compute: open.handles,
                    args,
                    frames: 0,
                    loss_frame: 0,
                    want: None,
                    title: String::new(),
                    shot: Arc::new(Mutex::new(None)),
                    shot_path: None,
                    shot_asked: false,
                    dumped: false,
                    measured: false,
                    exit: exit2,
                    ended: ended2,
                    session,
                    shots: WindowShots::default(),
                    rs: None,
                    last_gpu: GpuHandles::none(),
                    closing: false,
                    dialogs: NativeDialogs::new(),
                }))
            }),
        )
    };
    let r = catch_unwind(AssertUnwindSafe(window)).unwrap_or_else(|panic| {
        // The end of a window with a lost device can panic too. The app has ended by then, so
        // that is no crash.
        let ended = ended.lock().ok().and_then(|e| e.clone());
        if ended.is_some_and(|signal| signal.get().is_some()) {
            return Ok(());
        }
        resume_unwind(panic)
    });
    if let Ok(l) = log.lock() {
        notes.extend(l.iter().cloned());
    }
    match r {
        Ok(()) => exit.load(Ordering::SeqCst),
        Err(e) => {
            notes.push(format!("window: {e}"));
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn theme_settings_follow_the_flags() {
        let a = Args::parse_from([
            "terrane-app",
            "--theme",
            "light",
            "--ui-scale",
            "1.5",
            "--no-animations",
        ]);
        let s = theme_settings(&a);
        assert_eq!(s.mode, terrane_ui_kit::theme::ThemeMode::Light);
        assert_eq!(s.ui_scale, 1.5);
        assert!(s.reduce_motion);
        assert_eq!(theme_settings(&Args::default()), ThemeSettings::default());
    }

    #[test]
    fn dumps_and_screenshots_are_written() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("dump.json");
        write_dump(p.to_str().unwrap(), "{}").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{}");
        assert!(write_dump("/proc/no-such/dir/x.json", "{}").is_err());
        let img = ColorImage::new([3, 2], vec![egui::Color32::from_rgb(1, 2, 3); 6]);
        let png = d.path().join("s.png");
        save_color_image(&img, &png).unwrap();
        let back = image::open(&png).unwrap().to_rgba8();
        assert_eq!(back.dimensions(), (3, 2));
        assert_eq!(back.get_pixel(0, 0).0, [1, 2, 3, 255]);
        assert!(save_color_image(&img, Path::new("/proc/no-such/s.png")).is_err());
    }
}
