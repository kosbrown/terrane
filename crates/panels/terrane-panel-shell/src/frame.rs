//! The floating window of the shell's dialogs (Settings, Node guide, About): a panel on top
//! of the main window that does not block it (HIG checklist item 11: sheets only for decisions
//! that block). It has the dialog frame of the kit (panel fill, 1 px border, 8 px radius,
//! shadow), a title row with a Close button, closes on Escape, and registers itself in the
//! `HitRegistry` as a popover surface and as a pane, so scripts can address its controls with
//! `{"pane": "<name>"}` and take a golden of it.

use egui::{Context, CornerRadius, Frame, Id, Margin, Stroke};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::IconButton;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;

/// Inner margin of a dialog window (the kit's sheet uses the same 20 px).
const DIALOG_MARGIN: i8 = 20;

/// Distance of a new window from the top left of the main window, in points: below the menu bar
/// and toolbar (about 70 px), clear of the sidebar's search field.
const FIRST_POSITION: egui::Pos2 = egui::pos2(260.0, 90.0);

/// Height the window needs besides its body: title row, margins and the space under the window,
/// in points.
const CHROME_HEIGHT: f32 = 160.0;

/// A floating dialog window.
pub struct DialogWindow<'a> {
    /// Title (also the popover label in the `HitRegistry`).
    pub title: &'a str,
    /// Pane name in the `HitRegistry`.
    pub pane: &'a str,
    /// Content width in points.
    pub width: f32,
    /// Largest content height in points (the body scrolls beyond it); never more than the main
    /// window leaves below [`FIRST_POSITION`] and the window's own title row and margins.
    pub max_height: f32,
    /// Escape closes it. Not for a window that stays open while the user works beside it.
    pub close_on_escape: bool,
    /// In the middle of the main window (the start of the app), not near its top left corner.
    pub centred: bool,
}

/// What the window did this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowResponse {
    /// The user closed it (Close button or Escape).
    pub closed: bool,
}

impl DialogWindow<'_> {
    /// Show the window with `body` under the title row.
    pub fn show(self, ctx: &Context, body: impl FnOnce(&mut egui::Ui)) -> WindowResponse {
        self.show_parts(ctx, body, None::<fn(&mut egui::Ui)>)
    }

    /// [`Self::show`], with `footer` under the part that scrolls.
    pub fn show_with_footer(
        self,
        ctx: &Context,
        body: impl FnOnce(&mut egui::Ui),
        footer: impl FnOnce(&mut egui::Ui),
    ) -> WindowResponse {
        self.show_parts(ctx, body, Some(footer))
    }

    // no footer, no room for it: an empty one would add the space between two rows
    fn show_parts(
        self,
        ctx: &Context,
        body: impl FnOnce(&mut egui::Ui),
        footer: Option<impl FnOnce(&mut egui::Ui)>,
    ) -> WindowResponse {
        let t = tokens(ctx);
        let mut out = WindowResponse::default();
        let frame = Frame::new()
            .fill(t.panel)
            .stroke(Stroke::new(metrics::BORDER, t.control_border))
            .corner_radius(CornerRadius::same(metrics::RADIUS_DIALOG))
            .inner_margin(Margin::same(DIALOG_MARGIN))
            .shadow(ctx.style_of(ctx.theme()).visuals.window_shadow);
        // the footer keeps its place: the part that scrolls gives way (its size is known after
        // the first frame)
        let footer_id = Id::unique(("terrane-shell-footer", self.pane));
        let footer_height: f32 = ctx.data(|d| d.get_temp(footer_id)).unwrap_or(0.0);
        let room = ctx.content_rect().height() - FIRST_POSITION.y - CHROME_HEIGHT;
        let max_height = self.max_height.min(room - footer_height).max(CHROME_HEIGHT);
        let mut window = egui::Window::new(self.title);
        window = if self.centred {
            // a place of its own: the window opened from the menu later keeps its usual place
            let id = Id::unique(("terrane-shell-window-centred", self.pane));
            let area = ctx.content_rect();
            let before = ctx.data_mut(|d| {
                let before = d.get_temp::<egui::Rect>(id);
                d.insert_temp(id, area);
                before
            });
            window = window
                .id(id)
                .pivot(egui::Align2::CENTER_CENTER)
                .default_pos(area.center());
            // the main window got its size or changed it: back to the middle
            match before {
                Some(b) if b != area => window.current_pos(area.center()),
                _ => window,
            }
        } else {
            window
                .id(Id::unique(("terrane-shell-window", self.pane)))
                .default_pos(FIRST_POSITION)
        };
        let shown = window
            .title_bar(false)
            .collapsible(false)
            .auto_sized()
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(self.width);
                ui.spacing_mut().item_spacing.y = 8.0;
                out.closed |= title_row(ui, self.title);
                egui::ScrollArea::vertical()
                    .max_height(max_height)
                    .auto_shrink([false, true])
                    .show(ui, body);
                let Some(footer) = footer else { return };
                let height = ui.scope(footer).response.rect.height();
                if height != footer_height {
                    ui.data_mut(|d| d.insert_temp(footer_id, height));
                    ui.ctx().request_repaint();
                }
            });
        let mut layer = None;
        if let Some(r) = shown {
            layer = Some(r.response.layer_id);
            let rect = r.response.rect;
            HitRegistry::register(ctx, HitEntry::new(self.title, HitRole::Popover, rect));
            HitRegistry::register(
                ctx,
                HitEntry::new(self.pane, HitRole::Pane, rect).with_pane(self.pane),
            );
        }
        if self.close_on_escape
            && let Some(layer) = layer
        {
            out.closed |= terrane_ui_kit::escape::closes_on_top(ctx, layer);
        }
        out
    }
}

/// The title and the Close button; true when the button was pressed.
fn title_row(ui: &mut egui::Ui, title: &str) -> bool {
    let t = tokens(ui.ctx());
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label(TextRole::Title.rich(title).color(t.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            close = ui.add(IconButton::new(Icon::Close, "Close")).clicked();
        });
    });
    close
}
