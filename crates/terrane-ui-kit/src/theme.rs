//! Dark and light theme (K1, plan section 4 "Theme").
//!
//! [`ThemeSettings`] is what the user chooses (mode Dark / Light / Match System, accent preset,
//! UI scale 80-200 %, Reduce motion, Increase contrast). [`Theme::resolve`] turns it into a
//! [`Theme`] with concrete [`Tokens`]; [`Theme::apply`] installs fonts and the egui style and
//! stores the theme in the context, where widgets read it with [`tokens`].
//!
//! [`controls`] holds the basic controls every other widget builds on (buttons, icon buttons,
//! check box, text field, key cap, tag, section header, focus ring). They live here because the
//! module list of the crate has no file for them.

use egui::{
    Color32, Context, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, Style, TextStyle,
    Visuals,
};
use serde::{Deserialize, Serialize};

use crate::fonts::{self, TextRole};
use crate::system_theme::{self, Source, SystemTheme};
use crate::tokens::{AccentPreset, GraphColors, Tokens, metrics};

/// The theme mode the user picks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ThemeMode {
    /// Dark: the designed theme and the default.
    #[default]
    Dark,
    /// Light (first cut).
    Light,
    /// Follow the window system (best effort on Linux).
    MatchSystem,
}

impl ThemeMode {
    /// All modes, in menu order.
    pub const ALL: [ThemeMode; 3] = [ThemeMode::Dark, ThemeMode::Light, ThemeMode::MatchSystem];

    /// Label as in Settings.
    pub const fn label(self) -> &'static str {
        match self {
            ThemeMode::Dark => "Dark",
            ThemeMode::Light => "Light",
            ThemeMode::MatchSystem => "Match system",
        }
    }

    /// Parse the `--theme` argument (`dark`, `light`, `system`).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(ThemeMode::Dark),
            "light" => Some(ThemeMode::Light),
            "system" | "match-system" | "match_system" => Some(ThemeMode::MatchSystem),
            _ => None,
        }
    }
}

/// The appearance settings (stored in prefs by A1).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeSettings {
    /// Dark, Light or Match System.
    pub mode: ThemeMode,
    /// Accent preset.
    pub accent: AccentPreset,
    /// UI scale, 0.8 to 2.0.
    pub ui_scale: f32,
    /// No animations.
    pub reduce_motion: bool,
    /// Stronger borders and secondary text.
    pub increase_contrast: bool,
    /// The colors of the graph and of the progress squares.
    pub graph_colors: GraphColors,
}

impl Default for ThemeSettings {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Dark,
            accent: AccentPreset::Blue,
            ui_scale: 1.0,
            reduce_motion: false,
            increase_contrast: false,
            graph_colors: GraphColors::Standard,
        }
    }
}

/// A resolved theme: settings plus the tokens they give.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// The settings it was resolved from.
    pub settings: ThemeSettings,
    /// The colour tokens.
    pub tokens: Tokens,
    /// The colour tokens of the graph area.
    pub graph: Tokens,
    /// Where Match System got its answer (`None` for Dark and Light).
    pub source: Option<Source>,
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

impl Theme {
    /// The default dark theme.
    pub fn dark() -> Self {
        Self::resolve_with(ThemeSettings::default(), SystemTheme::Dark)
    }

    /// The light theme with default settings.
    pub fn light() -> Self {
        Self::resolve_with(
            ThemeSettings {
                mode: ThemeMode::Light,
                ..ThemeSettings::default()
            },
            SystemTheme::Dark,
        )
    }

    /// Resolve `settings`; Match System asks the window theme of egui, then `gsettings`, then
    /// falls back to Dark (see [`system_theme::detect`]).
    pub fn resolve(settings: ThemeSettings, window: Option<egui::Theme>) -> Self {
        if settings.mode == ThemeMode::MatchSystem {
            let (sys, src) = system_theme::detect(window);
            let mut t = Self::resolve_with(settings, sys);
            t.source = Some(src);
            t
        } else {
            Self::resolve_with(settings, SystemTheme::Dark)
        }
    }

    /// Resolve with a known system theme (used by Match System only).
    pub fn resolve_with(settings: ThemeSettings, system: SystemTheme) -> Self {
        let dark = match settings.mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::MatchSystem => system.is_dark(),
        };
        let mut tokens = Tokens::for_dark(dark).with_accent(settings.accent);
        let mut graph = tokens.for_graph(settings.graph_colors);
        if settings.increase_contrast {
            tokens = tokens.with_increased_contrast();
            graph = graph.with_increased_contrast();
        }
        Self {
            settings,
            tokens,
            graph,
            source: None,
        }
    }

    /// The UI scale clamped to 80-200 %.
    pub fn ui_scale(&self) -> f32 {
        let s = self.settings.ui_scale;
        if s.is_finite() {
            s.clamp(metrics::UI_SCALE_MIN, metrics::UI_SCALE_MAX)
        } else {
            1.0
        }
    }

    /// A motion duration, 0 with Reduce motion.
    pub fn motion(&self, seconds: f32) -> f32 {
        if self.settings.reduce_motion {
            0.0
        } else {
            seconds
        }
    }

    /// The egui style of this theme.
    pub fn style(&self) -> Style {
        let mut style = Style {
            visuals: self.visuals(),
            animation_time: self.motion(metrics::MOTION_FAST),
            text_styles: [
                (TextStyle::Small, TextRole::Caption.font()),
                (TextStyle::Body, TextRole::Body.font()),
                (TextStyle::Button, TextRole::Button.font()),
                (TextStyle::Heading, TextRole::Title.font()),
                (TextStyle::Monospace, TextRole::Value.font()),
            ]
            .into(),
            ..Style::default()
        };
        style.drag_value_text_style = TextStyle::Monospace;
        let s = &mut style.spacing;
        s.item_spacing = egui::vec2(8.0, 6.0);
        s.button_padding = egui::vec2(12.0, 6.0);
        s.interact_size = egui::vec2(metrics::MIN_TARGET, metrics::CONTROL_HEIGHT);
        s.window_margin = Margin::same(16);
        s.menu_margin = Margin::same(4);
        s.indent = 16.0;
        s.slider_rail_height = 4.0;
        s.icon_width = 14.0;
        s.icon_width_inner = 8.0;
        s.icon_spacing = 8.0;
        s.combo_height = 300.0;
        s.tooltip_width = 320.0;
        s.menu_width = 200.0;
        s.text_edit_width = 200.0;
        s.scroll = egui::style::ScrollStyle::thin();
        style.interaction.tooltip_delay = metrics::TOOLTIP_DELAY;
        style.interaction.selectable_labels = false;
        style.url_in_tooltip = false;
        style
    }

    /// The egui visuals of this theme (flat: no gradients, shadows only under floating surfaces).
    pub fn visuals(&self) -> Visuals {
        let t = &self.tokens;
        let mut v = if t.dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        let r = CornerRadius::same(metrics::RADIUS_CONTROL);
        let line = |c: Color32| Stroke::new(metrics::BORDER, c);
        v.dark_mode = t.dark;
        v.override_text_color = None;
        v.weak_text_color = Some(t.text_secondary);
        v.hyperlink_color = t.accent_text;
        v.faint_bg_color = t.card;
        v.extreme_bg_color = t.field;
        v.text_edit_bg_color = Some(t.field);
        v.warn_fg_color = t.warn;
        v.error_fg_color = t.error;
        v.panel_fill = t.panel;
        v.window_fill = t.panel;
        v.window_stroke = line(t.control_border);
        v.window_corner_radius = CornerRadius::same(metrics::RADIUS_DIALOG);
        v.menu_corner_radius = CornerRadius::same(metrics::RADIUS_SURFACE);
        let shadow = Shadow {
            offset: [0, metrics::SHADOW_Y],
            blur: metrics::SHADOW_BLUR,
            spread: 0,
            color: Color32::from_black_alpha(if t.dark { metrics::SHADOW_ALPHA } else { 48 }),
        };
        v.window_shadow = shadow;
        v.popup_shadow = shadow;
        v.window_highlight_topmost = false;
        v.selection.bg_fill = t.accent.gamma_multiply(0.4);
        v.selection.stroke = Stroke::new(1.0, t.text);
        v.text_cursor.stroke = Stroke::new(2.0, t.accent);
        v.button_frame = true;
        v.collapsing_header_frame = false;
        v.indent_has_left_vline = false;
        v.slider_trailing_fill = true;
        v.handle_shape = egui::style::HandleShape::Circle;
        v.interact_cursor = Some(egui::CursorIcon::PointingHand);
        v.disabled_alpha = metrics::DISABLED_OPACITY;
        v.image_loading_spinners = false;

        let w = &mut v.widgets;
        w.noninteractive.bg_fill = t.panel;
        w.noninteractive.weak_bg_fill = t.panel;
        w.noninteractive.bg_stroke = line(t.separator);
        w.noninteractive.fg_stroke = Stroke::new(1.0, t.text);
        w.noninteractive.corner_radius = r;
        w.noninteractive.expansion = 0.0;

        w.inactive.bg_fill = t.field;
        w.inactive.weak_bg_fill = t.card;
        w.inactive.bg_stroke = line(t.control_border);
        w.inactive.fg_stroke = Stroke::new(1.0, t.text);
        w.inactive.corner_radius = r;
        w.inactive.expansion = 0.0;

        w.hovered.bg_fill = t.row_hover;
        w.hovered.weak_bg_fill = t.row_hover;
        w.hovered.bg_stroke = line(t.control_border_hover);
        w.hovered.fg_stroke = Stroke::new(1.0, t.text);
        w.hovered.corner_radius = r;
        w.hovered.expansion = 0.0;

        // `active` is also egui's look of keyboard focus: the 2 px accent ring.
        w.active.bg_fill = t.panel;
        w.active.weak_bg_fill = t.panel;
        w.active.bg_stroke = Stroke::new(metrics::FOCUS_RING, t.focus);
        w.active.fg_stroke = Stroke::new(1.0, t.text);
        w.active.corner_radius = r;
        w.active.expansion = 0.0;

        w.open.bg_fill = t.tint_over(t.card);
        w.open.weak_bg_fill = t.tint_over(t.card);
        w.open.bg_stroke = line(t.accent);
        w.open.fg_stroke = Stroke::new(1.0, t.text);
        w.open.corner_radius = r;
        w.open.expansion = 0.0;
        v
    }

    /// Install fonts, set the style for both egui themes, select the resolved one, set the UI
    /// scale and store the theme for the widgets.
    pub fn apply(&self, ctx: &Context) {
        fonts::install(ctx);
        let style = std::sync::Arc::new(self.style());
        ctx.set_style_of(egui::Theme::Dark, style.clone());
        ctx.set_style_of(egui::Theme::Light, style);
        ctx.set_theme(if self.tokens.dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
        let scale = self.ui_scale();
        if (ctx.zoom_factor() - scale).abs() > 1e-4 {
            ctx.set_zoom_factor(scale);
        }
        ctx.data_mut(|d| d.insert_temp(theme_id(), *self));
    }
}

fn theme_id() -> egui::Id {
    egui::Id::unique("terrane-ui-kit::theme")
}

/// The theme last applied to `ctx` (the dark default if none was).
pub fn current(ctx: &Context) -> Theme {
    ctx.data(|d| d.get_temp::<Theme>(theme_id()))
        .unwrap_or_default()
}

/// The tokens of the theme last applied to `ctx`.
pub fn tokens(ctx: &Context) -> Tokens {
    current(ctx).tokens
}

/// The tokens of the graph area: those of the theme, or the set of Settings > Graph colors.
pub fn graph_tokens(ctx: &Context) -> Tokens {
    current(ctx).graph
}

/// A font of a role (shorthand for widgets).
pub fn font(role: TextRole) -> FontId {
    role.font()
}

/// `true` if `family` is one of the kit's Inter families.
pub fn is_inter(family: &FontFamily) -> bool {
    *family == FontFamily::Proportional
        || *family == fonts::medium()
        || *family == fonts::semibold()
}

pub mod controls {
    //! Basic controls: [`Button`], [`IconButton`], [`Link`], [`checkbox`], [`text_field`],
    //! [`key_cap`], [`tag`], [`section_header`], [`separator`] and the [`focus_ring`] all kit
    //! widgets draw.
    //! Every interactive control is at least 24 x 24, keyboard operable (Tab, Enter, Space),
    //! labelled for AccessKit and registered in the HitRegistry.

    use egui::{
        Align2, Color32, CornerRadius, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2,
        Widget, WidgetInfo, WidgetText,
    };

    use super::tokens;
    use crate::fonts::TextRole;
    use crate::hit::{HitEntry, HitExt, HitRegistry, HitRole};
    use crate::icons::{self, Icon};
    use crate::tokens::{Status, Tokens, metrics};

    /// Paint the 2 px accent focus ring around `rect` when `response` has keyboard focus.
    pub fn focus_ring(ui: &Ui, rect: Rect, response: &Response) {
        if response.has_focus() {
            let t = tokens(ui.ctx());
            ui.painter().rect_stroke(
                rect.expand(1.0),
                CornerRadius::same(metrics::RADIUS_CONTROL + 1),
                Stroke::new(metrics::FOCUS_RING, t.focus),
                StrokeKind::Outside,
            );
        }
    }

    /// Paint a drag grip: two columns of three dots around `center`, `dx` points left and right
    /// of it, 4 points apart vertically, row by row from the top.
    pub fn paint_grip(
        painter: &egui::Painter,
        center: egui::Pos2,
        dx: f32,
        radius: f32,
        color: Color32,
    ) {
        for dy in [-4.0, 0.0, 4.0] {
            for x in [-dx, dx] {
                painter.circle_filled(center + Vec2::new(x, dy), radius, color);
            }
        }
    }

    /// Kind of a text button (`theme.css` `.tl-btn` variants).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub enum ButtonKind {
        /// Card fill, control border.
        #[default]
        Secondary,
        /// Solid accent fill, white text: one per window.
        Primary,
        /// No fill or border until hover.
        Plain,
        /// Error-coloured text and border; never the default button.
        Destructive,
    }

    /// A text button with an optional leading icon and trailing key cap.
    #[derive(Clone, Debug)]
    pub struct Button {
        label: String,
        /// The name for screen readers and scripts, when it is not the label.
        name: Option<String>,
        kind: ButtonKind,
        icon: Option<Icon>,
        shortcut: Option<String>,
        dense: bool,
        selected: bool,
        min_width: f32,
    }

    impl Button {
        /// A secondary button.
        pub fn new(label: impl Into<String>) -> Self {
            Self {
                label: label.into(),
                name: None,
                kind: ButtonKind::Secondary,
                icon: None,
                shortcut: None,
                dense: false,
                selected: false,
                min_width: 0.0,
            }
        }

        /// The primary (accent) button.
        pub fn primary(label: impl Into<String>) -> Self {
            Self::new(label).kind(ButtonKind::Primary)
        }

        /// Set the kind.
        pub fn kind(mut self, kind: ButtonKind) -> Self {
            self.kind = kind;
            self
        }

        /// The name for screen readers, when two buttons in one window have the same label. It starts
        /// with the label.
        pub fn name(mut self, name: impl Into<String>) -> Self {
            self.name = Some(name.into());
            self
        }

        /// Leading icon.
        pub fn icon(mut self, icon: Icon) -> Self {
            self.icon = Some(icon);
            self
        }

        /// Trailing key cap (e.g. `"Tab"`, `"Ctrl 1"`).
        pub fn shortcut(mut self, keys: impl Into<String>) -> Self {
            self.shortcut = Some(keys.into());
            self
        }

        /// 26 px instead of 28 px.
        pub fn dense(mut self, dense: bool) -> Self {
            self.dense = dense;
            self
        }

        /// Toggle state (accent tint and border).
        pub fn selected(mut self, selected: bool) -> Self {
            self.selected = selected;
            self
        }

        /// Minimum width.
        pub fn min_width(mut self, w: f32) -> Self {
            self.min_width = w;
            self
        }
    }

    impl Widget for Button {
        fn ui(self, ui: &mut Ui) -> Response {
            let t = tokens(ui.ctx());
            let height = if self.dense {
                metrics::CONTROL_HEIGHT_DENSE
            } else {
                metrics::CONTROL_HEIGHT
            };
            let pad = if self.dense { 8.0 } else { 12.0 };
            let font = if self.kind == ButtonKind::Primary {
                crate::fonts::inter(metrics::TEXT_LABEL, crate::fonts::Weight::SemiBold)
            } else {
                TextRole::Button.font()
            };
            let text_color = match self.kind {
                ButtonKind::Primary => t.on_accent,
                ButtonKind::Destructive => t.error,
                ButtonKind::Plain => t.text_secondary,
                ButtonKind::Secondary => t.text,
            };
            // Laid out with the placeholder colour: the colour is chosen when painting (hover
            // brightens plain buttons; the key cap of a primary button is white on the fill).
            let galley =
                ui.painter()
                    .layout_no_wrap(self.label.clone(), font, Color32::PLACEHOLDER);
            let key = self.shortcut.as_ref().map(|k| {
                ui.painter()
                    .layout_no_wrap(k.clone(), TextRole::Key.font(), Color32::PLACEHOLDER)
            });
            let mut width = pad * 2.0 + galley.size().x;
            if self.icon.is_some() {
                width += metrics::ICON + 6.0;
            }
            if let Some(k) = &key {
                width += 6.0 + k.size().x + 8.0;
            }
            let width = width.max(self.min_width).max(metrics::MIN_TARGET);
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
            let name = self.name.as_ref().unwrap_or(&self.label);
            response.widget_info(|| {
                WidgetInfo::selected(Role::Button, ui.is_enabled(), self.selected, name)
            });
            if ui.is_rect_visible(rect) {
                let hovered = response.hovered() || response.has_focus();
                let pressed = response.is_pointer_button_down_on();
                let (fill, border) = button_colors(&t, self.kind, hovered, pressed, self.selected);
                let painter = ui.painter();
                painter.rect(
                    rect,
                    CornerRadius::same(metrics::RADIUS_CONTROL),
                    fill,
                    Stroke::new(metrics::BORDER, border),
                    StrokeKind::Inside,
                );
                let text_color = if self.kind == ButtonKind::Plain && hovered {
                    t.text
                } else {
                    text_color
                };
                let mut x = rect.left() + pad;
                let content_w = width - 2.0 * pad;
                let natural = galley.size().x
                    + self.icon.map_or(0.0, |_| metrics::ICON + 6.0)
                    + key.as_ref().map_or(0.0, |k| 6.0 + k.size().x + 8.0);
                x += ((content_w - natural) * 0.5).max(0.0);
                if let Some(icon) = self.icon {
                    let r = Rect::from_min_size(
                        egui::pos2(x, rect.center().y - metrics::ICON * 0.5),
                        Vec2::splat(metrics::ICON),
                    );
                    icons::paint(ui, r, icon, metrics::ICON, text_color);
                    x += metrics::ICON + 6.0;
                }
                let gy = rect.center().y - galley.size().y * 0.5;
                painter.galley(egui::pos2(x, gy), galley.clone(), text_color);
                x += galley.size().x;
                if let Some(k) = key {
                    let kr = Rect::from_min_size(
                        egui::pos2(x + 6.0, rect.center().y - 8.0),
                        egui::vec2(k.size().x + 8.0, 16.0),
                    );
                    let kc = if self.kind == ButtonKind::Primary {
                        Color32::from_white_alpha(102)
                    } else {
                        t.control_border
                    };
                    painter.rect_stroke(
                        kr,
                        CornerRadius::same(3),
                        Stroke::new(1.0, kc),
                        StrokeKind::Inside,
                    );
                    let c = if self.kind == ButtonKind::Primary {
                        t.on_accent
                    } else {
                        t.text_secondary
                    };
                    painter.galley(kr.center() - k.size() * 0.5, k, c);
                }
                focus_ring(ui, rect, &response);
            }
            let role = if self.selected {
                HitRole::Toggle
            } else {
                HitRole::Button
            };
            let entry = HitEntry::from_response(name.as_str(), role, &response);
            let entry = if self.selected {
                entry.with_selected(true)
            } else {
                entry
            };
            HitRegistry::register(ui.ctx(), entry);
            response
        }
    }

    /// Fill and border of a button in a state.
    pub fn button_colors(
        t: &Tokens,
        kind: ButtonKind,
        hovered: bool,
        pressed: bool,
        selected: bool,
    ) -> (Color32, Color32) {
        if selected {
            return (t.tint_over(t.card), t.accent);
        }
        match kind {
            ButtonKind::Primary => {
                let f = if hovered && !pressed {
                    t.accent_fill_hover
                } else {
                    t.accent_fill
                };
                (f, f)
            }
            ButtonKind::Secondary => {
                if pressed {
                    (t.panel, t.control_border_hover)
                } else if hovered {
                    (t.row_hover, t.control_border_hover)
                } else {
                    (t.card, t.control_border)
                }
            }
            ButtonKind::Plain => {
                if hovered {
                    (t.row_hover, Color32::TRANSPARENT)
                } else {
                    (Color32::TRANSPARENT, Color32::TRANSPARENT)
                }
            }
            ButtonKind::Destructive => {
                if hovered {
                    (t.error.gamma_multiply(0.12), t.error)
                } else {
                    (Color32::TRANSPARENT, t.error.gamma_multiply(0.5))
                }
            }
        }
    }

    /// A 26 x 26 icon-only button (`.tr-ibtn`); `label` is its accessible name and tooltip.
    #[derive(Clone, Debug)]
    pub struct IconButton {
        icon: Icon,
        label: String,
        selected: bool,
        size: f32,
        tooltip: bool,
    }

    impl IconButton {
        /// An icon button.
        pub fn new(icon: Icon, label: impl Into<String>) -> Self {
            Self {
                icon,
                label: label.into(),
                selected: false,
                size: metrics::CONTROL_HEIGHT_DENSE,
                tooltip: true,
            }
        }

        /// Toggle state.
        pub fn selected(mut self, selected: bool) -> Self {
            self.selected = selected;
            self
        }

        /// Edge length (at least 24).
        pub fn size(mut self, size: f32) -> Self {
            self.size = size.max(metrics::MIN_TARGET);
            self
        }

        /// Show the label as a tooltip on hover (default on).
        pub fn tooltip(mut self, on: bool) -> Self {
            self.tooltip = on;
            self
        }
    }

    impl Widget for IconButton {
        fn ui(self, ui: &mut Ui) -> Response {
            let t = tokens(ui.ctx());
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(self.size), Sense::click());
            response.widget_info(|| {
                WidgetInfo::selected(Role::Button, ui.is_enabled(), self.selected, &self.label)
            });
            if ui.is_rect_visible(rect) {
                let hovered = response.hovered() || response.has_focus();
                let (fill, border, color) = if self.selected {
                    (t.tint_over(t.panel), t.accent, t.text)
                } else if hovered {
                    (t.row_hover, Color32::TRANSPARENT, t.text)
                } else {
                    (Color32::TRANSPARENT, Color32::TRANSPARENT, t.text_secondary)
                };
                ui.painter().rect(
                    rect,
                    CornerRadius::same(metrics::RADIUS_CONTROL),
                    fill,
                    Stroke::new(metrics::BORDER, border),
                    StrokeKind::Inside,
                );
                icons::paint(ui, rect, self.icon, metrics::ICON, color);
                focus_ring(ui, rect, &response);
            }
            let mut entry = HitEntry::from_response(
                self.label.as_str(),
                if self.selected {
                    HitRole::Toggle
                } else {
                    HitRole::Button
                },
                &response,
            );
            if self.selected {
                entry = entry.with_selected(true);
            }
            HitRegistry::register(ui.ctx(), entry);
            if self.tooltip {
                let label = self.label;
                response.on_hover_ui(move |ui| {
                    ui.label(TextRole::Caption.rich(&label));
                })
            } else {
                response
            }
        }
    }

    /// A text link: accent text with an optional leading icon, underlined on hover and focus.
    /// It opens a page or a window; it does not change the document. The target is
    /// at least 24 px high. AccessKit role Link; HitRegistry role Button under its text.
    #[derive(Clone, Debug)]
    pub struct Link {
        label: String,
        icon: Option<Icon>,
    }

    impl Link {
        /// A link with the text `label`.
        pub fn new(label: impl Into<String>) -> Self {
            Self {
                label: label.into(),
                icon: None,
            }
        }

        /// Leading icon.
        pub fn icon(mut self, icon: Icon) -> Self {
            self.icon = Some(icon);
            self
        }
    }

    impl Widget for Link {
        fn ui(self, ui: &mut Ui) -> Response {
            let t = tokens(ui.ctx());
            let galley = ui.painter().layout_no_wrap(
                self.label.clone(),
                TextRole::Label.font(),
                t.accent_text,
            );
            let icon_w = self.icon.map_or(0.0, |_| metrics::ICON + 6.0);
            let width = (icon_w + galley.size().x + 4.0).max(metrics::MIN_TARGET);
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(width, metrics::MIN_TARGET), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Link, ui.is_enabled(), &self.label));
            if ui.is_rect_visible(rect) {
                let hovered = response.hovered() || response.has_focus();
                let color = t.accent_text;
                let mut x = rect.left() + 2.0;
                if let Some(icon) = self.icon {
                    let r = Rect::from_min_size(
                        egui::pos2(x, rect.center().y - metrics::ICON * 0.5),
                        Vec2::splat(metrics::ICON),
                    );
                    icons::paint(ui, r, icon, metrics::ICON, color);
                    x += icon_w;
                }
                let top = rect.center().y - galley.size().y * 0.5;
                let text = Rect::from_min_size(egui::pos2(x, top), galley.size());
                ui.painter().galley(text.min, galley, color);
                if hovered {
                    ui.painter().hline(
                        text.x_range(),
                        text.bottom() - 1.0,
                        Stroke::new(metrics::BORDER, color),
                    );
                }
                focus_ring(ui, rect, &response);
            }
            HitRegistry::register(
                ui.ctx(),
                HitEntry::from_response(self.label.as_str(), HitRole::Button, &response),
            );
            if response.hovered() && response.enabled() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            response
        }
    }

    /// A check box with a label; the whole row (at least 24 px high) toggles it.
    pub fn checkbox(ui: &mut Ui, checked: &mut bool, label: &str) -> Response {
        let t = tokens(ui.ctx());
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), TextRole::Body.font(), t.text);
        let size = egui::vec2(
            14.0 + 8.0 + galley.size().x + 2.0,
            metrics::MIN_TARGET.max(galley.size().y),
        );
        let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
        if response.clicked() {
            *checked = !*checked;
            response.mark_changed();
        }
        response
            .widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *checked, label));
        if ui.is_rect_visible(rect) {
            let box_rect = Rect::from_center_size(
                egui::pos2(rect.left() + 7.0, rect.center().y),
                Vec2::splat(14.0),
            );
            let hovered = response.hovered();
            let (fill, border) = if *checked {
                (t.accent, t.accent)
            } else if hovered {
                (t.field, t.control_border_hover)
            } else {
                (t.field, t.control_border)
            };
            let p = ui.painter();
            p.rect(
                box_rect,
                CornerRadius::same(3),
                fill,
                Stroke::new(1.0, border),
                StrokeKind::Inside,
            );
            if *checked {
                icons::paint(ui, box_rect, Icon::Check, 12.0, Color32::WHITE);
            }
            p.galley(
                egui::pos2(
                    box_rect.right() + 8.0,
                    rect.center().y - galley.size().y * 0.5,
                ),
                galley,
                t.text,
            );
            focus_ring(ui, box_rect, &response);
        }
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(label, HitRole::Toggle, &response).with_selected(*checked),
        );
        response
    }

    /// A single-line text field (28 px) with a hint; registered under `label`.
    pub fn text_field(ui: &mut Ui, text: &mut String, label: &str, hint: &str) -> Response {
        let t = tokens(ui.ctx());
        let response = ui.add(
            egui::TextEdit::singleline(text)
                .hint_text(egui::RichText::new(hint).color(t.text_secondary))
                .font(TextRole::Body.font())
                .min_size(egui::vec2(metrics::MIN_TARGET, metrics::CONTROL_HEIGHT))
                .margin(egui::vec2(8.0, 5.0))
                .align(egui::Align2::LEFT_CENTER),
        );
        let response = response.accessible_name(label);
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(label, HitRole::TextField, &response).with_value(text.clone()),
        );
        response
    }

    /// A key cap (`.tl-key`): JetBrains Mono 11 px in a 16 px outlined box. Not interactive.
    pub fn key_cap(ui: &mut Ui, keys: &str) -> Response {
        let t = tokens(ui.ctx());
        let g =
            ui.painter()
                .layout_no_wrap(keys.to_owned(), TextRole::Key.font(), t.text_secondary);
        let size = egui::vec2((g.size().x + 8.0).max(16.0), 16.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(3),
            Stroke::new(1.0, t.control_border),
            StrokeKind::Inside,
        );
        ui.painter()
            .galley(rect.center() - g.size() * 0.5, g, t.text_secondary);
        response
    }

    /// A 20 px tag (`.tl-tag`): neutral, or coloured by a status. The text is the signal.
    pub fn tag(ui: &mut Ui, text: &str, status: Option<Status>) -> Response {
        let t = tokens(ui.ctx());
        let (fg, bg, border) = match status {
            None => (t.text_secondary, t.card, t.control_border),
            Some(s) => {
                let c = t.status_color(s);
                (
                    t.status_text(s),
                    t.status_tint_over(s, t.card),
                    c.gamma_multiply(0.45),
                )
            }
        };
        let g = ui
            .painter()
            .layout_no_wrap(text.to_owned(), TextRole::Caption.font(), fg);
        let size = egui::vec2(g.size().x + 12.0, metrics::ROW_STATIC);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect(
            rect,
            CornerRadius::same(metrics::RADIUS_CONTROL),
            bg,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        ui.painter().galley(rect.center() - g.size() * 0.5, g, fg);
        let _ = response.clone().hit(ui, text, HitRole::Label);
        response
    }

    /// A section header (`.tr-sec`): 11/600 uppercase secondary text, the only uppercase text.
    pub fn section_header(ui: &mut Ui, text: &str) -> Response {
        let t = tokens(ui.ctx());
        ui.add(
            egui::Label::new(TextRole::Section.rich(text).color(t.text_secondary))
                .selectable(false),
        )
    }

    /// A label in a role and colour.
    pub fn label(ui: &mut Ui, text: impl Into<WidgetText>) -> Response {
        ui.add(egui::Label::new(text).selectable(false))
    }

    /// A 1 px separator in the separator colour (horizontal in vertical layouts and vice versa).
    pub fn separator(ui: &mut Ui) -> Response {
        let t = tokens(ui.ctx());
        let vertical = ui.layout().main_dir().is_horizontal();
        let size = if vertical {
            egui::vec2(1.0, 16.0)
        } else {
            egui::vec2(ui.available_width(), 1.0)
        };
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(rect, 0.0, t.separator);
        response
    }

    /// Paint a text galley centred vertically at `x` (helper for widgets).
    pub fn paint_text(
        ui: &Ui,
        x: f32,
        center_y: f32,
        text: &str,
        role: TextRole,
        color: Color32,
    ) -> f32 {
        let g = ui
            .painter()
            .layout_no_wrap(text.to_owned(), role.font(), color);
        let w = g.size().x;
        ui.painter()
            .galley(egui::pos2(x, center_y - g.size().y * 0.5), g, color);
        w
    }

    /// Text width in a role.
    pub fn text_width(ui: &Ui, text: &str, role: TextRole) -> f32 {
        ui.painter()
            .layout_no_wrap(text.to_owned(), role.font(), Color32::WHITE)
            .size()
            .x
    }

    /// A left-to-right row of exactly `size` (also inside right-to-left layouts, where
    /// `Ui::horizontal` would reverse the order of the parts).
    pub fn ltr_row<R>(
        ui: &mut Ui,
        size: Vec2,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> egui::InnerResponse<R> {
        ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), add)
    }

    /// Anchor for painting text right-aligned.
    pub const RIGHT_CENTER: Align2 = Align2::RIGHT_CENTER;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The painted colour of every text shape, by its text.
    fn text_colors(out: &egui::FullOutput) -> Vec<(String, Color32)> {
        out.shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => {
                    let own = t
                        .galley
                        .job
                        .sections
                        .first()
                        .map_or(Color32::PLACEHOLDER, |s| s.format.color);
                    let c = t
                        .override_text_color
                        .unwrap_or(if own == Color32::PLACEHOLDER {
                            t.fallback_color
                        } else {
                            own
                        });
                    Some((t.galley.text().to_owned(), c))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_primary_buttons_key_cap_is_readable_on_its_fill() {
        for theme in [Theme::dark(), Theme::light()] {
            let t = theme.tokens;
            let ctx = egui::Context::default();
            theme.apply(&ctx);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.add(controls::Button::primary("Build").shortcut("Ctrl B"));
            });
            out.textures_delta.clear();
            let colors = text_colors(&out);
            let key = colors.iter().find(|(s, _)| s == "Ctrl B").map(|c| c.1);
            let label = colors.iter().find(|(s, _)| s == "Build").map(|c| c.1);
            assert_eq!(key, Some(t.on_accent), "dark {}", t.dark);
            assert_eq!(label, Some(t.on_accent), "dark {}", t.dark);
            assert!(crate::tokens::contrast_ratio(t.on_accent, t.accent_fill) >= 4.5);
        }
    }

    #[test]
    fn a_link_is_a_readable_target_with_its_text_as_name() {
        for theme in [Theme::dark(), Theme::light()] {
            let t = theme.tokens;
            let ctx = egui::Context::default();
            theme.apply(&ctx);
            let mut out = egui::FullOutput::default();
            for _ in 0..2 {
                crate::hit::HitRegistry::begin_pass(&ctx);
                out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    ui.add(
                        controls::Link::new("Open in Node Guide").icon(crate::icons::Icon::Help),
                    );
                });
                out.textures_delta.clear();
            }
            let colors = text_colors(&out);
            let text = colors.iter().find(|(s, _)| s == "Open in Node Guide");
            assert_eq!(text.map(|c| c.1), Some(t.accent_text), "dark {}", t.dark);
            for bg in [t.panel, t.card] {
                assert!(crate::tokens::contrast_ratio(t.accent_text, bg) >= 4.5);
            }
            let reg = crate::hit::HitRegistry::frame(&ctx);
            let e = reg.by_label("Open in Node Guide").expect("registered");
            assert_eq!(e.role, crate::hit::HitRole::Button);
            assert!(e.rect.height() >= crate::tokens::metrics::MIN_TARGET);
            assert!(reg.undersized_targets().is_empty());
        }
    }

    #[test]
    fn mode_labels_and_parse() {
        assert_eq!(ThemeMode::parse("Dark"), Some(ThemeMode::Dark));
        assert_eq!(ThemeMode::parse("light"), Some(ThemeMode::Light));
        assert_eq!(ThemeMode::parse("system"), Some(ThemeMode::MatchSystem));
        assert_eq!(ThemeMode::parse("blue"), None);
        assert_eq!(ThemeMode::default(), ThemeMode::Dark);
        assert_eq!(ThemeMode::MatchSystem.label(), "Match system");
        assert_eq!(ThemeMode::ALL.len(), 3);
    }

    #[test]
    fn resolve_modes() {
        let d = Theme::dark();
        assert!(d.tokens.dark && d.source.is_none());
        assert_eq!(d.tokens, Tokens::dark());
        assert!(!Theme::light().tokens.dark);
        let sys = ThemeSettings {
            mode: ThemeMode::MatchSystem,
            ..ThemeSettings::default()
        };
        assert!(!Theme::resolve_with(sys, SystemTheme::Light).tokens.dark);
        let r = Theme::resolve(sys, Some(egui::Theme::Light));
        assert_eq!(r.source, Some(Source::Window));
        assert!(!r.tokens.dark);
        let hc = ThemeSettings {
            increase_contrast: true,
            accent: AccentPreset::Green,
            ..ThemeSettings::default()
        };
        let t = Theme::resolve(hc, None);
        assert_eq!(
            t.tokens,
            Tokens::dark()
                .with_accent(AccentPreset::Green)
                .with_increased_contrast()
        );
        assert_eq!(Theme::default(), Theme::dark());
    }

    #[test]
    fn scale_and_motion() {
        let mut t = Theme::dark();
        t.settings.ui_scale = 5.0;
        assert_eq!(t.ui_scale(), 2.0);
        t.settings.ui_scale = f32::NAN;
        assert_eq!(t.ui_scale(), 1.0);
        t.settings.ui_scale = 0.1;
        assert_eq!(t.ui_scale(), 0.8);
        assert_eq!(t.motion(0.2), 0.2);
        t.settings.reduce_motion = true;
        assert_eq!(t.motion(0.2), 0.0);
        assert_eq!(t.style().animation_time, 0.0);
    }

    #[test]
    fn style_uses_tokens() {
        let t = Theme::dark();
        let s = t.style();
        let v = &s.visuals;
        assert_eq!(v.panel_fill, t.tokens.panel);
        assert_eq!(v.extreme_bg_color, t.tokens.field);
        assert_eq!(v.widgets.inactive.weak_bg_fill, t.tokens.card);
        assert_eq!(v.widgets.inactive.bg_stroke.color, t.tokens.control_border);
        assert_eq!(v.widgets.active.bg_stroke.width, 2.0);
        assert_eq!(v.window_corner_radius, CornerRadius::same(8));
        assert_eq!(v.window_shadow.offset, [0, 12]);
        assert_eq!(v.window_shadow.blur, 32);
        assert!(s.spacing.interact_size.y >= metrics::MIN_TARGET);
        // plan 4: tooltips after 600 ms
        assert_eq!(s.interaction.tooltip_delay, 0.6);
        assert_eq!(Theme::light().style().interaction.tooltip_delay, 0.6);
        assert_eq!(
            s.text_styles.get(&TextStyle::Body).map(|f| f.size),
            Some(13.0)
        );
        assert!(is_inter(&s.text_styles[&TextStyle::Button].family));
        assert!(!is_inter(&FontFamily::Monospace));
        assert_eq!(font(TextRole::Body), TextRole::Body.font());
        assert!(!Theme::light().visuals().dark_mode);
    }

    #[test]
    fn apply_stores_theme_and_scale() {
        let ctx = Context::default();
        assert_eq!(current(&ctx), Theme::dark());
        let mut t = Theme::light();
        t.settings.ui_scale = 1.25;
        t.apply(&ctx);
        assert_eq!(tokens(&ctx), Tokens::light());
        assert_eq!(ctx.theme(), egui::Theme::Light);
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert_eq!(ui.visuals().panel_fill, Tokens::light().panel);
            });
            out.textures_delta.clear();
        }
        assert!(
            (ctx.zoom_factor() - 1.25).abs() < 1e-6,
            "{}",
            ctx.zoom_factor()
        );
    }

    #[test]
    fn settings_serde_roundtrip_and_defaults() {
        let s = ThemeSettings {
            mode: ThemeMode::MatchSystem,
            accent: AccentPreset::Pink,
            ui_scale: 1.5,
            reduce_motion: true,
            increase_contrast: true,
            graph_colors: GraphColors::Neon,
        };
        let j = serde_json::to_string(&s).unwrap_or_default();
        let back: ThemeSettings = serde_json::from_str(&j).unwrap_or_default();
        assert_eq!(back, s);
        let partial: ThemeSettings =
            serde_json::from_str("{\"mode\":\"Light\"}").unwrap_or_default();
        assert_eq!(partial.mode, ThemeMode::Light);
        assert_eq!(partial.ui_scale, 1.0);
    }
}
