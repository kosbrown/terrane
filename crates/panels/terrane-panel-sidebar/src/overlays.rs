//! Window overlays, hosted by the status bar (drawn in every layout, even with both side panels
//! hidden): the start-up splash (when the app put one in), when the About window of the
//! start shows ([`AboutStart`]), the Welcome sheet, the template
//! opener and its "Discard changes?" sheet, the guided tutorial (its card, the Tutorials window
//! and the first-run offer, [`Tutorial`]), and file drop (an overlay while files hover, then
//! [`DropHandler`]).

use std::path::PathBuf;

use egui::{Color32, Context, CornerRadius, Stroke, StrokeKind};
use terrane_app_core::action::{Action, TutorialStep};
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::panel::AppCtx;
use terrane_app_core::tutorial::Event;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::pace;
use terrane_ui_kit::theme::tokens;

use crate::about_start::{self, AboutStart};
use crate::drop::{DropHandler, hover_text};
use crate::splash::Splash;
use crate::statusbar::{TUTORIAL_ID, WELCOME_ID};
use crate::templates_ui::Opener;
use crate::tutorial_card::Tutorial;
use crate::welcome::{Closed, Welcome};

/// The overlays' state.
#[derive(Default)]
pub struct Overlays {
    pub welcome: Welcome,
    pub tutorial: Tutorial,
    pub drops: DropHandler,
    /// The About window of the start or the Welcome sheet closed: offer the tutorial in the next
    /// frame.
    offer_pending: bool,
}

impl Overlays {
    /// One frame of every overlay.
    pub fn ui(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        // Help > Welcome
        for a in cx.app.take_panel_actions(WELCOME_ID) {
            if let Ok(f) = a.into_any().downcast::<Forwarded>()
                && matches!(f.action, Action::Welcome)
            {
                // the sheet takes the place of the About window at start; the offer of the
                // tutorial follows when the sheet closes
                cx.ext.get_or_default::<AboutStart>().close();
                self.welcome.open(cx.app);
            }
        }
        self.tutorial_actions(ctx, cx);
        // templates being opened
        let mut opener = cx.ext.remove::<Opener>().unwrap_or_default();
        let waited = opener.busy() || self.drops.busy();
        opener.poll(cx.app);
        opener.ui(ctx, cx.app);
        let loading = opener.busy();
        let opened = opener.current(cx.app);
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
        // The start-up splash (put in by the app), then About Terrane or Welcome, then the
        // tutorial
        let mut splash_on = false;
        if let Some(mut sp) = cx.ext.remove::<Splash>() {
            let was_done = sp.is_done();
            splash_on = sp.ui(ctx, cx);
            if !splash_on && !was_done && !sp.about {
                cx.ext.get_or_default::<AboutStart>().close();
            }
            cx.ext.insert(sp);
        }
        let mut about_open = false;
        if !splash_on {
            let about = cx.ext.get_or_default::<AboutStart>();
            about.start(cx.app);
            about.follow_document(cx.app);
            if self.tutorial.is_running() {
                about.close();
            }
            let closed = about.take_closed();
            self.offer_pending |= closed.is_some();
            about_open = about.is_open();
            if self.offer_pending {
                self.offer_pending = false;
                let seen = self.tutorial.offer_seen(cx.app);
                if !self.tutorial.is_running() {
                    // the user already works on a document: the card leaves the keyboard alone
                    let focus = closed != Some(about_start::Closed::ByDocument);
                    self.tutorial.offer.start(seen, focus);
                }
            }
            self.welcome.tutorial_minutes = Some(self.tutorial.minutes(cx.app).0);
            if let Some(Closed::ByUser) = self.welcome.ui(ctx, cx) {
                self.offer_pending = true;
            }
            if self.welcome.take_tutorial_request() {
                self.offer_pending = false;
                self.tutorial.set_offer_seen(cx.app);
                let probes = cx.ext.get_or_default::<ScriptProbes>().clone();
                self.tutorial.start_first_open(cx.app, ctx, &probes);
            }
            if !self.welcome.is_open() {
                self.tutorial.ui(ctx, cx, opened.clone());
            }
        }
        cx.app.ui.lesson_running = self.tutorial.is_lesson();
        if loading || self.drops.busy() {
            pace::wait_frame(ctx);
        } else if waited {
            pace::settle(ctx);
        }
        cx.ext.get_or_default::<ScriptProbes>().set(
            "welcome",
            serde_json::json!({
                "open": self.welcome.is_open(),
                "about": about_open,
                "splash": splash_on,
                "template": self.welcome.template(),
                "coach": self.tutorial.offer.step(),
                "loading": loading,
                "opened": opened,
                "busy": loading || self.drops.busy(),
                "last_drop": self.drops.last.iter().map(|(n, w)| format!("{n}: {w}")).collect::<Vec<_>>(),
            }),
        );
    }
}

impl Overlays {
    /// Help > Tutorials..., `help.start_lesson` and the card's actions (`tutorial.next`, ...).
    fn tutorial_actions(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        for a in cx.app.take_panel_actions(TUTORIAL_ID) {
            let Ok(f) = a.into_any().downcast::<Forwarded>() else {
                continue;
            };
            match f.action {
                Action::Tutorials => self.tutorial.window.open(),
                Action::Tour(type_id) => {
                    let opener = cx.ext.get_or_default::<Opener>();
                    self.tutorial
                        .start_tour(cx.app, opener, type_id.as_deref(), false);
                }
                Action::StartLesson { lesson, from_start } => {
                    let probes = cx.ext.get_or_default::<ScriptProbes>().clone();
                    self.tutorial
                        .start(cx.app, &lesson, from_start, ctx, &probes);
                }
                Action::TutorialStep(step) => {
                    let event = match step {
                        TutorialStep::Next => Event::Next,
                        TutorialStep::Back => Event::Back,
                        TutorialStep::Skip => Event::Skip,
                        TutorialStep::Close => Event::Close,
                    };
                    self.tutorial.command(cx.app, event);
                }
                _ => {}
            }
        }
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
