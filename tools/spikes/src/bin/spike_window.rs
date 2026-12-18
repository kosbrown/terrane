//! E0a spike: an eframe window with the wgpu renderer on software Vulkan under Xvfb.
//!
//! Run in target-app:  xvfb-run -a tools/agent-env.sh E0a app -- cargo run --release -p terrane-spikes --features ui --bin spike-window
//! Shows a small UI for 90 frames, prints the adapter and frame times, then closes itself.

use std::time::Instant;

struct Spike {
    frames: u32,
    start: Option<Instant>,
    last: Option<Instant>,
    times_ms: Vec<f64>,
    printed: bool,
    value: f32,
}

impl eframe::App for Spike {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let now = Instant::now();
        if let Some(l) = self.last {
            self.times_ms.push((now - l).as_secs_f64() * 1e3);
        }
        self.last = Some(now);
        self.start.get_or_insert(now);
        if !self.printed {
            self.printed = true;
            match frame.wgpu_render_state() {
                Some(rs) => {
                    let i = rs.adapter.get_info();
                    println!(
                        "window: renderer=wgpu adapter={:?} type={:?} backend={:?} driver={:?} driver_info={:?} format={:?}",
                        i.name, i.device_type, i.backend, i.driver, i.driver_info, rs.target_format
                    );
                }
                None => println!("window: no wgpu render state"),
            }
        }
        ui.heading("Terrane window spike");
        ui.add(egui::Slider::new(&mut self.value, 0.0..=1.0).text("value"));
        self.value = (self.value + 0.01) % 1.0;
        for i in 0..20 {
            ui.label(format!("row {i}: frame {}", self.frames));
        }
        self.frames += 1;
        if self.frames == 90 {
            let mut t = self.times_ms.clone();
            t.sort_by(|a, b| a.total_cmp(b));
            let med = t.get(t.len() / 2).copied().unwrap_or(0.0);
            let max = t.last().copied().unwrap_or(0.0);
            println!(
                "window: frames={} frame_median_ms={med:.1} frame_max_ms={max:.1} total_s={:.2}",
                self.frames,
                self.start.map(|s| s.elapsed().as_secs_f64()).unwrap_or(0.0)
            );
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            ui.ctx().request_repaint();
        }
    }
}

fn main() -> Result<(), eframe::Error> {
    let t = Instant::now();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([800.0, 500.0])
            .with_title("Terrane spike"),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    let r = eframe::run_native(
        "terrane-spike-window",
        options,
        Box::new(|_cc| {
            Ok(Box::new(Spike {
                frames: 0,
                start: None,
                last: None,
                times_ms: Vec::new(),
                printed: false,
                value: 0.0,
            }))
        }),
    );
    println!(
        "window: run_native returned ok={} after {:.2} s",
        r.is_ok(),
        t.elapsed().as_secs_f64()
    );
    r
}
