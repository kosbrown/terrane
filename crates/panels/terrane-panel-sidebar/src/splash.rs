//! The start-up splash (plan 4 "Theme": "The app opens with a plain splash screen (name, load
//! steps, progress line)"), then the About Terrane window ([`crate::about_start`]).
//!
//! The app (terrane-app) puts a [`Splash`] into `AppCtx::ext` before the first frame; the overlay
//! host ([`crate::overlays`]) draws it over the whole window and holds the About window back
//! until it is done. Without a `Splash` in `ext` (panel tests, other hosts) nothing changes.
//!
//! The load steps are real checks, done in order on the UI thread without waiting:
//! settings read, node types registered, graphics device reported by the host (or one frame
//! without one), file threads started. The progress line shows the share of steps done, but never
//! runs ahead of the minimum display time, so a fast start still shows the splash for
//! [`Splash::min_s`] seconds. With a minimum of 0 (automation: scripts, screenshots, UI dumps)
//! it is never drawn, so scripts and screenshots never see it.

use egui::{Align2, Context, CornerRadius, Id, LayerId, Order, Rect, Sense, pos2, vec2};
use terrane_app_core::panel::AppCtx;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::tokens;

/// Default minimum display time of the splash in the window, seconds.
pub const DEFAULT_MIN_S: f64 = 0.8;

/// The product name on the splash (docs/names.md).
pub const PRODUCT: &str = "Terrane";

/// One load step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadStep {
    pub label: &'static str,
    pub detail: String,
    pub done: bool,
}

/// The splash state (in `Extensions`).
#[derive(Clone, Debug, PartialEq)]
pub struct Splash {
    /// Minimum display time in seconds (0: hide as soon as every step is done).
    pub min_s: f64,
    /// Show the About Terrane window after the splash (false when the command line chose a
    /// document: a file or `--template`).
    pub about: bool,
    start: Option<f64>,
    frames: u32,
    done: bool,
    steps: Vec<LoadStep>,
}

impl Splash {
    /// A splash shown at least `min_s` seconds (negative or NaN = 0), then the About window.
    pub fn new(min_s: f64) -> Self {
        Self {
            min_s: if min_s.is_finite() {
                min_s.max(0.0)
            } else {
                0.0
            },
            about: true,
            start: None,
            frames: 0,
            done: false,
            steps: Vec::new(),
        }
    }

    /// Skip the About window after the splash.
    pub fn without_about(mut self) -> Self {
        self.about = false;
        self
    }

    /// The splash has closed.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// The load steps as last checked.
    pub fn steps(&self) -> &[LoadStep] {
        &self.steps
    }

    /// The progress line (0 ..= 1): the share of steps done, held back by the minimum time.
    pub fn progress(steps: &[LoadStep], elapsed: f64, min_s: f64) -> f32 {
        let total = steps.len().max(1);
        let real = steps.iter().filter(|s| s.done).count() as f64 / total as f64;
        let time = if min_s > 0.0 {
            (elapsed / min_s).clamp(0.0, 1.0)
        } else {
            1.0
        };
        real.min(time) as f32
    }

    /// Check the load steps (starts the file threads; never waits).
    pub fn check(&mut self, cx: &mut AppCtx<'_>) {
        let settings = match &cx.app.config_dir {
            Some(d) => d.display().to_string(),
            None => "Defaults".to_string(),
        };
        let n = cx.app.registry().len();
        let r = &cx.gpu.renderer;
        let (gpu_done, gpu) = if let Some(e) = &cx.gpu.device_lost {
            (true, format!("Lost: {e}"))
        } else if !r.adapter.is_empty() {
            (true, r.adapter.clone())
        } else if self.frames >= 1 {
            (true, "No graphics device".to_string())
        } else {
            (false, String::new())
        };
        let io = cx.app.io().is_some();
        self.steps = vec![
            LoadStep {
                label: "Settings",
                detail: settings,
                done: true,
            },
            LoadStep {
                label: "Nodes",
                detail: format!("{n} node types"),
                done: true,
            },
            LoadStep {
                label: "Graphics",
                detail: gpu,
                done: gpu_done,
            },
            LoadStep {
                label: "File threads",
                detail: if io { "Running" } else { "Not running" }.to_string(),
                // a failure is a toast; the splash does not wait for it
                done: true,
            },
        ];
    }

    /// One frame: check the steps, draw the splash; returns true while it is showing.
    pub fn ui(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) -> bool {
        if self.done {
            return false;
        }
        if self.min_s <= 0.0 {
            // automation: the steps are recorded, nothing is drawn
            self.check(cx);
            self.done = true;
            return false;
        }
        let now = cx.app.clock();
        let start = *self.start.get_or_insert(now);
        self.check(cx);
        self.frames += 1;
        let elapsed = (now - start).max(0.0);
        let all = self.steps.iter().all(|s| s.done);
        if all && elapsed >= self.min_s {
            self.done = true;
            return false;
        }
        draw(
            ctx,
            &self.steps,
            Self::progress(&self.steps, elapsed, self.min_s),
        );
        ctx.request_repaint();
        true
    }
}

/// The splash over the whole window: name, steps, progress line. It takes the pointer so the
/// window under it is not clicked by accident.
fn draw(ctx: &Context, steps: &[LoadStep], progress: f32) {
    let t = tokens(ctx);
    let screen = ctx.content_rect();
    egui::Area::new(Id::unique("terrane-splash"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let _ = ui.allocate_rect(screen, Sense::click_and_drag());
        });
    let p = ctx.layer_painter(LayerId::new(
        Order::Foreground,
        Id::unique("terrane-splash-paint"),
    ));
    p.rect_filled(screen, 0.0, t.window);
    let c = screen.center();
    let w = 320.0_f32.min(screen.width() - 32.0).max(80.0);
    p.text(
        pos2(c.x, c.y - 64.0),
        Align2::CENTER_CENTER,
        PRODUCT,
        egui::FontId::proportional(28.0),
        t.text,
    );
    let mut y = c.y - 24.0;
    for s in steps {
        let x0 = c.x - w / 2.0;
        p.text(
            pos2(x0, y),
            Align2::LEFT_CENTER,
            s.label,
            TextRole::Label.font(),
            if s.done { t.text } else { t.text_secondary },
        );
        let word = if s.done {
            if s.detail.is_empty() {
                "Done".to_string()
            } else {
                s.detail.clone()
            }
        } else {
            "Loading".to_string()
        };
        p.text(
            pos2(x0 + w, y),
            Align2::RIGHT_CENTER,
            elide(&word, 40),
            TextRole::Caption.font(),
            t.text_secondary,
        );
        y += 20.0;
    }
    // progress line: 2 px, accent on the separator colour
    let line = Rect::from_min_size(pos2(c.x - w / 2.0, y + 8.0), vec2(w, 2.0));
    p.rect_filled(line, CornerRadius::same(1), t.separator);
    let mut fill = line;
    fill.set_width(w * progress.clamp(0.0, 1.0));
    p.rect_filled(fill, CornerRadius::same(1), t.accent);
    HitRegistry::register(
        ctx,
        HitEntry::new("Splash", HitRole::Progress, line).with_value(format!("{progress:.2}")),
    );
}

/// At most `n` characters: the end of `s` after an ellipsis (a long path keeps its folder name).
fn elide(s: &str, n: usize) -> String {
    let count = s.chars().count();
    if count <= n {
        s.to_string()
    } else {
        let mut o = String::from('\u{2026}');
        o.extend(s.chars().skip(count - n.saturating_sub(1)));
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_app_core::core::AppCore;
    use terrane_app_core::ctx::{GpuHandles, HostInfo};
    use terrane_app_core::panel::{Panel, PanelId, Slot};

    fn step(done: bool) -> LoadStep {
        LoadStep {
            label: "x",
            detail: String::new(),
            done,
        }
    }

    #[test]
    fn progress_follows_steps_and_time() {
        let s = [step(true), step(true), step(false), step(false)];
        assert_eq!(Splash::progress(&s, 10.0, 0.8), 0.5);
        assert_eq!(Splash::progress(&s, 0.0, 0.0), 0.5);
        assert_eq!(Splash::progress(&s, 0.2, 0.8), 0.25);
        let all = [step(true), step(true)];
        assert_eq!(Splash::progress(&all, 0.4, 0.8), 0.5);
        assert_eq!(Splash::progress(&all, 0.8, 0.8), 1.0);
        assert_eq!(Splash::progress(&[], 1.0, 0.0), 0.0);
        assert_eq!(Splash::new(-1.0).min_s, 0.0);
        assert_eq!(Splash::new(f64::NAN).min_s, 0.0);
        assert!(Splash::new(0.5).about);
        assert!(!Splash::new(0.5).without_about().about);
        assert_eq!(elide("abcdef", 4), "\u{2026}def");
        assert_eq!(elide("abc", 4), "abc");
    }

    /// A panel that draws only the splash (as the overlay host does).
    struct Host(Splash, Vec<bool>);
    impl Panel for Host {
        fn id(&self) -> PanelId {
            PanelId("statusbar")
        }
        fn title(&self) -> &str {
            "Status"
        }
        fn slot(&self) -> Slot {
            Slot::StatusBar
        }
        fn ui(&mut self, ui: &mut egui::Ui, cx: &mut AppCtx<'_>) {
            let ctx = ui.ctx().clone();
            let on = self.0.ui(&ctx, cx);
            self.1.push(on);
            cx.ext.insert(self.0.clone());
        }
    }

    fn run(ctx: &Context, core: &mut AppCore, now: f64) {
        core.set_virtual_clock(Some(now));
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            core.ui(ui, &GpuHandles::none())
        });
        out.textures_delta.clear();
    }

    #[test]
    fn the_splash_shows_its_steps_then_closes_after_the_minimum_time() {
        let ctx = Context::default();
        let mut core = AppCore::new(
            vec![Box::new(Host(Splash::new(0.8), Vec::new()))],
            HostInfo::default(),
        );
        run(&ctx, &mut core, 0.0);
        let s = core.extensions().get::<Splash>().cloned().expect("splash");
        let labels: Vec<&str> = s.steps().iter().map(|s| s.label).collect();
        assert_eq!(labels, ["Settings", "Nodes", "Graphics", "File threads"]);
        // no graphics device reported yet on the first frame
        assert!(!s.steps()[2].done);
        assert!(!s.is_done());
        let reg = HitRegistry::frame(&ctx);
        assert_eq!(
            reg.by_label("Splash").map(|e| e.role),
            Some(HitRole::Progress)
        );
        run(&ctx, &mut core, 0.4);
        let s = core.extensions().get::<Splash>().cloned().expect("splash");
        assert!(s.steps().iter().all(|s| s.done), "{:?}", s.steps());
        assert_eq!(s.steps()[2].detail, "No graphics device");
        assert!(!s.is_done());
        run(&ctx, &mut core, 0.9);
        let s = core.extensions().get::<Splash>().cloned().expect("splash");
        assert!(s.is_done());
        assert!(HitRegistry::frame(&ctx).by_label("Splash").is_none());
    }

    #[test]
    fn without_a_minimum_time_the_splash_is_never_drawn() {
        let ctx = Context::default();
        let mut core = AppCore::new(
            vec![Box::new(Host(Splash::new(0.0), Vec::new()))],
            HostInfo::default(),
        );
        run(&ctx, &mut core, 0.0);
        let s = core.extensions().get::<Splash>().cloned().expect("splash");
        assert!(s.is_done());
        assert_eq!(s.steps().len(), 4);
        assert!(HitRegistry::frame(&ctx).by_label("Splash").is_none());
    }
}
