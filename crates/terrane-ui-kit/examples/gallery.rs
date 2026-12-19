//! The kit gallery in a real window (K1). Build it in the app target and run it under Xvfb:
//!
//! ```sh
//! xvfb-run -a tools/agent-env.sh K1 app -- cargo run -p terrane-ui-kit --features gallery \
//!     --example gallery -- --theme dark --screenshot /tmp/gallery.png
//! ```
//!
//! `--screenshot <png>` saves the window after a few frames and exits; `--theme dark|light|system`;
//! `--size <w>x<h>` (default 1280x800).

#[path = "../tests/common/gallery.rs"]
mod gallery;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use terrane_ui_kit::theme::{Theme, ThemeMode, ThemeSettings};

struct App {
    state: gallery::GalleryState,
    theme: Theme,
    screenshot: Option<String>,
    frames: u32,
    requested: bool,
    done: Arc<AtomicBool>,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if self.frames == 0 {
            if let Some(rs) = frame.wgpu_render_state() {
                let info = rs.adapter.get_info();
                println!(
                    "adapter: {} ({:?}, {:?})",
                    info.name, info.device_type, info.backend
                );
            }
            if let Some(src) = self.theme.source {
                println!("match system: {src:?}");
            }
        }
        self.theme.apply(ui.ctx());
        gallery::gallery(ui, &mut self.state);
        self.frames += 1;
        if let Some(path) = &self.screenshot {
            if self.frames >= 6 && !self.requested {
                self.requested = true;
                let path = path.clone();
                let done = self.done.clone();
                ui.ctx().request_screenshot(move |img| {
                    let [w, h] = img.resolution();
                    let mut bytes = Vec::with_capacity(w * h * 4);
                    for p in img.pixels() {
                        bytes.extend_from_slice(&p.to_array());
                    }
                    match image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                        Some(buf) => match buf.save(&path) {
                            Ok(()) => println!("screenshot: {path} ({w}x{h})"),
                            Err(e) => eprintln!("screenshot: cannot write {path}: {e}"),
                        },
                        None => eprintln!("screenshot: bad image size"),
                    }
                    done.store(true, Ordering::SeqCst);
                });
            }
            if self.done.load(Ordering::SeqCst) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ui.ctx().request_repaint();
        }
    }
}

fn main() -> Result<(), String> {
    let mut settings = ThemeSettings::default();
    let mut screenshot = None;
    let mut size = [1280.0f32, 800.0];
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--theme" => {
                let v = args.next().unwrap_or_default();
                settings.mode = ThemeMode::parse(&v).ok_or(format!("bad --theme {v}"))?;
            }
            "--screenshot" => screenshot = args.next(),
            "--size" => {
                let v = args.next().unwrap_or_default();
                let mut it = v.split('x').map(str::parse::<f32>);
                match (it.next(), it.next()) {
                    (Some(Ok(w)), Some(Ok(h))) => size = [w, h],
                    _ => return Err(format!("bad --size {v}")),
                }
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let theme = Theme::resolve(settings, None);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(size)
            .with_title("Terrane kit gallery"),
        ..Default::default()
    };
    eframe::run_native(
        "Terrane kit gallery",
        options,
        Box::new(move |_cc| {
            Ok(Box::new(App {
                state: gallery::GalleryState::default(),
                theme,
                screenshot,
                frames: 0,
                requested: false,
                done: Arc::new(AtomicBool::new(false)),
            }))
        }),
    )
    .map_err(|e| e.to_string())
}
