//! Window overlays, hosted by the status bar (drawn in every layout, even with both side panels
//! hidden): the start-up splash (when the app put one in), the Welcome sheet, the template opener and its "Discard changes?" sheet, the coach
//! marks, and file drop (an overlay while files hover, then [`DropHandler`]).

use std::path::PathBuf;

use egui::{Color32, Context, CornerRadius, Stroke, StrokeKind};
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::panel::AppCtx;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::theme::tokens;

use crate::coach::Coach;
use crate::drop::{DropHandler, hover_text};
use crate::splash::Splash;
use crate::statusbar::WELCOME_ID;
use crate::templates_ui::Opener;
use crate::welcome::{Closed, Welcome};

/// The overlays' state.
#[derive(Default)]
pub struct Overlays {
    pub welcome: Welcome,
    pub coach: Coach,
    pub drops: DropHandler,
    coach_pending: bool,
}

impl Overlays {
    /// One frame of every overlay.
    pub fn ui(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        // Help > Welcome
        for a in cx.app.take_panel_actions(WELCOME_ID) {
            if let Ok(f) = a.into_any().downcast::<Forwarded>()
                && matches!(f.action, Action::Welcome)
            {
                self.welcome.open(cx.app);
            }
        }
        // templates being opened
        let mut opener = cx.ext.remove::<Opener>().unwrap_or_default();
        opener.poll(cx.app);
        opener.ui(ctx, cx.app);
        let loading = opener.busy();
        let opened = opener.opened.clone();
        cx.ext.insert(opener);
        // files over the window, files dropped
        let (hovered, dropped): (Vec<PathBuf>, Vec<PathBuf>) = ctx.input(|i| {
            (
                i.raw
                    .hovered_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect(),
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .collect(),
            )
        });
        if !ctx.input(|i| i.raw.hovered_files.is_empty()) {
            drop_overlay(ctx, &hover_text(&hovered));
        }
        if !dropped.is_empty() {
            self.drops.handle(cx.app, &dropped);
        }
        self.drops.poll(cx.app);
        // The start-up splash (put in by the app), then Welcome, then coach marks
        let mut splash_on = false;
        if let Some(mut sp) = cx.ext.remove::<Splash>() {
            let was_done = sp.is_done();
            splash_on = sp.ui(ctx, cx);
            if !splash_on && !was_done && !sp.welcome {
                self.welcome.skip_start();
            }
            cx.ext.insert(sp);
        }
        if !splash_on {
            if self.coach_pending {
                self.coach_pending = false;
                self.coach.start(cx.app);
            }
            if let Some(Closed::ByUser) = self.welcome.ui(ctx, cx) {
                self.coach_pending = true;
            }
            if !self.welcome.is_open() {
                self.coach.ui(ctx, cx.app);
            }
        }
        if loading || self.drops.busy() {
            ctx.request_repaint();
        }
        cx.ext.get_or_default::<ScriptProbes>().set(
            "welcome",
            serde_json::json!({
                "open": self.welcome.is_open(),
                "splash": splash_on,
                "template": self.welcome.template(),
                "coach": self.coach.step(),
                "loading": loading,
                "opened": opened,
                "busy": loading || self.drops.busy(),
                "last_drop": self.drops.last.iter().map(|(n, w)| format!("{n}: {w}")).collect::<Vec<_>>(),
            }),
        );
    }
}

/// The overlay while files hover over the window: a dimmed window with an accent outline and
/// what a drop will do.
fn drop_overlay(ctx: &Context, text: &str) {
    let t = tokens(ctx);
    let screen = ctx.content_rect();
    let p = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("terrane-drop-overlay"),
    ));
    p.rect_filled(screen, 0.0, Color32::from_black_alpha(140));
    p.rect_stroke(
        screen.shrink(8.0),
        CornerRadius::same(8),
        Stroke::new(2.0, t.accent),
        StrokeKind::Inside,
    );
    p.text(
        screen.center(),
        egui::Align2::CENTER_CENTER,
        text,
        TextRole::Title.font(),
        t.text,
    );
}
