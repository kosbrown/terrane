//! Theme tokens (K1, plan section 4 "Theme"; reference `docs/mockup/theme.css`).
//!
//! Two token sets with the same structure: [`Tokens::dark`] (the work theme and the default:
//! deep neutrals with a small blue shift, values exactly as in `docs/mockup/theme.css`) and
//! [`Tokens::light`] (first cut).
//! [`Tokens::neon`] is the third set, for the graph only ([`GraphColors::Neon`]).
//! Sizes, radii and the type scale are in [`metrics`]. Six accent presets ([`AccentPreset`])
//! replace the accent group of either set. [`contrast_ratio`] and [`Tokens::text_pairs`] back the
//! 4.5:1 contrast test.

use egui::Color32;
use serde::{Deserialize, Serialize};

/// Shorthand for an opaque colour from a `0xRRGGBB` literal.
const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// Sizes, radii, type scale and motion (plan section 4; `theme.css` variables).
pub mod metrics {
    /// Corner radius of controls (buttons, fields, rows), px.
    pub const RADIUS_CONTROL: u8 = 4;
    /// Corner radius of cards, panels and menus, px.
    pub const RADIUS_SURFACE: u8 = 6;
    /// Corner radius of dialogs and sheets, px.
    pub const RADIUS_DIALOG: u8 = 8;
    /// Default control height (buttons, text fields), px (`--hit-min`).
    pub const CONTROL_HEIGHT: f32 = 28.0;
    /// Dense control height (toolbars, segments, numeric fields, rows), px (`--hit-dense`).
    pub const CONTROL_HEIGHT_DENSE: f32 = 26.0;
    /// The smallest interactive target in either direction, px.
    pub const MIN_TARGET: f32 = 24.0;
    /// Height of non-interactive rows (tags, captions), px.
    pub const ROW_STATIC: f32 = 20.0;
    /// Spacing grid unit, px.
    pub const GRID: f32 = 4.0;
    /// Border width, px.
    pub const BORDER: f32 = 1.0;
    /// Focus ring width, px.
    pub const FOCUS_RING: f32 = 2.0;
    /// Icon size, px (Lucide line icons).
    pub const ICON: f32 = 16.0;
    /// Small icon size, px.
    pub const ICON_SMALL: f32 = 12.0;
    /// Icon stroke width at 16 px, px.
    pub const ICON_STROKE: f32 = 1.5;
    /// Type scale, px: caption, label, body, title.
    pub const TEXT_CAPTION: f32 = 11.0;
    /// Control labels, buttons, numeric values.
    pub const TEXT_LABEL: f32 = 12.0;
    /// Body text, list rows, inputs.
    pub const TEXT_BODY: f32 = 13.0;
    /// Titles (sheet, inspector header).
    pub const TEXT_TITLE: f32 = 15.0;
    /// Port circle diameter, px.
    pub const PORT: f32 = 10.0;
    /// Wire width, px.
    pub const WIRE: f32 = 1.5;
    /// Node category bar height, px.
    pub const CATEGORY_BAR: f32 = 3.0;
    /// Category square in the library, px.
    pub const CATEGORY_SQUARE: f32 = 8.0;
    /// Graph dot grid spacing, px.
    pub const DOT_GRID: f32 = 16.0;
    /// Shadow under dialogs and floating panels: y offset, blur, alpha (0 12 32, 50 % black).
    pub const SHADOW_Y: i8 = 12;
    /// Shadow blur, px.
    pub const SHADOW_BLUR: u8 = 32;
    /// Shadow alpha (0-255).
    pub const SHADOW_ALPHA: u8 = 128;
    /// Fast motion, seconds (hover, press).
    pub const MOTION_FAST: f32 = 0.12;
    /// Base motion, seconds (open, close).
    pub const MOTION_BASE: f32 = 0.2;
    /// Hover delay before a tooltip shows, seconds (plan 4 "Tooltips ... after 600 ms").
    pub const TOOLTIP_DELAY: f32 = 0.6;
    /// Opacity of disabled controls.
    pub const DISABLED_OPACITY: f32 = 0.45;
    /// Selection tint: accent at this opacity.
    pub const TINT_ALPHA: f32 = 0.15;
    /// Lowest and highest UI scale (80-200 %).
    pub const UI_SCALE_MIN: f32 = 0.8;
    /// Highest UI scale.
    pub const UI_SCALE_MAX: f32 = 2.0;
}

/// How the graph shows its nodes and wires, and the squares of their progress. Each token set has
/// one, so the drawing code asks for a value and not for the look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphStyle {
    /// The colors of the categories, in the order of [`Category::ALL`].
    pub categories: [Color32; 11],
    /// The color of a node of no category; `None` is the secondary text.
    pub no_category: Option<Color32>,
    /// The colors of the data kinds, in the order of [`DataKind::ALL`].
    pub kinds: [Color32; 6],
    /// The color of a set of masks: far from the one mask's color, so that the two are not mixed up.
    pub mask_set: Color32,
    pub card: CardStyle,
    pub wire: WireStyle,
    pub squares: SquareStyle,
}

/// A node card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardStyle {
    /// The share of the category color in the title band, in the body and in the border.
    pub band: f32,
    pub body: f32,
    pub border: f32,
    /// Width of the border, pt.
    pub border_w: f32,
    /// The title has the text color; else white or black, whichever reads on the band.
    pub plain_title: bool,
    /// The names of the ports have the secondary text color.
    pub quiet_ports: bool,
    /// A selected card keeps its border, and the ring is so far outside it, pt. 0: the ring
    /// takes the place of the border.
    pub ring_gap: f32,
}

/// A wire.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WireStyle {
    /// Width, pt.
    pub width: f32,
    /// Opacity of a wire that is not selected.
    pub rest: f32,
    /// Width and opacity of the soft line under the wire (width 0: none).
    pub halo_w: f32,
    pub halo: f32,
}

/// The squares of a running preview. Pairs are the fill and the line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SquareStyle {
    pub waiting: [Color32; 2],
    /// The dark and the light end of the pulse, and the line.
    pub running: [Color32; 3],
    /// The line of a failed square of the full error color; `None`: the error color with a
    /// darker fill, as a finished square.
    pub failed_line: Option<Color32>,
    /// The share of black in the fill of a finished square.
    pub shade: f32,
}

const GRAPH_DARK: GraphStyle = GraphStyle {
    categories: [
        hex(0x8FB86A),
        hex(0xD9895B),
        hex(0x4AA8E8),
        hex(0xB9C4D6),
        hex(0xA58F7A),
        hex(0xC78BF0),
        hex(0xE5708F),
        hex(0x58C27D),
        hex(0xC2378F),
        hex(0x58C27D),
        hex(0x9A9EA7),
    ],
    no_category: None,
    kinds: [
        hex(0xC9CCD3),
        hex(0x58C27D),
        hex(0x4AA8E8),
        hex(0xE58A5A),
        hex(0xC78BF0),
        hex(0xE5A73B),
    ],
    mask_set: hex(0x2FC6CF),
    card: CardStyle {
        // not quite the full color: the graph stays calmer than the terrain beside it
        band: 0.78,
        body: 0.12,
        border: 0.35,
        border_w: metrics::BORDER,
        plain_title: false,
        quiet_ports: false,
        ring_gap: 0.0,
    },
    wire: WireStyle {
        width: metrics::WIRE,
        rest: 0.85,
        halo_w: 0.0,
        halo: 0.0,
    },
    squares: SquareStyle {
        waiting: [hex(0x1C2026), hex(0x3B424D)],
        running: [hex(0x1F5FC0), hex(0x5C9DFD), hex(0x3D8BFD)],
        // dark red would look like a finished Color node
        failed_line: Some(Color32::WHITE),
        shade: 0.3,
    },
};

const GRAPH_LIGHT: GraphStyle = GraphStyle {
    categories: [
        hex(0x8FB86A),
        hex(0xD9895B),
        hex(0x4AA8E8),
        hex(0x8A97AD),
        hex(0xA58F7A),
        hex(0xC78BF0),
        hex(0xE5708F),
        hex(0x58C27D),
        hex(0xB0307A),
        hex(0x58C27D),
        hex(0x6E727B),
    ],
    kinds: [
        hex(0x6E727B),
        hex(0x58C27D),
        hex(0x4AA8E8),
        hex(0xE58A5A),
        hex(0xC78BF0),
        hex(0xE5A73B),
    ],
    mask_set: hex(0x128E99),
    card: CardStyle {
        band: 0.85,
        ..GRAPH_DARK.card
    },
    squares: SquareStyle {
        // quieter than every finished square, with a clear edge on the bar
        waiting: [hex(0xB4B8C0), hex(0x7A7F89)],
        running: [hex(0x1F5FC0), hex(0x5C9DFD), hex(0x0A6CDE)],
        failed_line: None,
        shade: 0.3,
    },
    ..GRAPH_DARK
};

const GRAPH_NEON: GraphStyle = GraphStyle {
    categories: [
        hex(0xB6FF00),
        hex(0xFF3DAC),
        hex(0x5FF5C6),
        hex(0xCFAEF5),
        hex(0x8D6BB5),
        hex(0xD2A8FF),
        hex(0xFF7AB8),
        hex(0x7FB800),
        hex(0xA95CFF),
        hex(0x7FB800),
        hex(0xF3E8FF),
    ],
    no_category: Some(hex(0x8D6BB5)),
    kinds: [
        hex(0xF3E8FF),
        hex(0xB6FF00),
        // near the mint of the points, a little deeper
        hex(0x35D8B8),
        hex(0xFF7AB8),
        hex(0xA95CFF),
        hex(0x5FF5C6),
    ],
    mask_set: hex(0x4DE1FF),
    card: CardStyle {
        band: 0.20,
        body: 0.05,
        border: 1.0,
        border_w: 1.2,
        plain_title: true,
        quiet_ports: true,
        ring_gap: 1.0,
    },
    wire: WireStyle {
        width: 2.0,
        rest: 1.0,
        halo_w: 7.0,
        halo: 0.16,
    },
    squares: SquareStyle {
        waiting: [hex(0x13051F), hex(0x4B2B70)],
        // blue means "calculating now" here too: no category has it
        running: [hex(0x1766C9), hex(0x4DB8FF), hex(0x38A6FF)],
        failed_line: Some(Color32::WHITE),
        shade: 0.0,
    },
};

/// Settings > Appearance > Graph colors: the colors of the graph and of the progress squares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum GraphColors {
    /// The colors of the theme.
    #[default]
    Standard,
    /// Flat and dark with soft neon colors, in both themes ([`Tokens::neon`]).
    Neon,
}

impl GraphColors {
    pub const ALL: [Self; 2] = [Self::Standard, Self::Neon];
    /// The label of the setting.
    pub const TITLE: &'static str = "Graph colors";
    /// The line under the setting.
    pub const NOTE: &'static str =
        "Neon shows the graph and the calculation progress in bright colors on a dark background.";

    /// The word on the switch.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Neon => "Neon",
        }
    }

    /// The word in the prefs file and in the script probe.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Neon => "neon",
        }
    }
}

impl From<String> for GraphColors {
    /// An unknown word is Standard, so that a newer prefs file does not lose the other prefs.
    fn from(word: String) -> Self {
        let mut all = Self::ALL.into_iter();
        all.find(|c| c.id() == word).unwrap_or_default()
    }
}

impl From<GraphColors> for String {
    fn from(c: GraphColors) -> Self {
        c.id().into()
    }
}

/// One complete colour set. Dark and Light share this structure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    /// `true` for the dark set.
    pub dark: bool,
    /// Window backdrop, title and status bar (`--bg-base`).
    pub window: Color32,
    /// Sidebar, inspector, toolbar (`--panel`).
    pub panel: Color32,
    /// Cards, node bodies, menus, buttons (`--panel-2`).
    pub card: Color32,
    /// Row and button hover (`--row-hover`).
    pub row_hover: Color32,
    /// Text fields, wells, segmented tracks (`--field-fill`).
    pub field: Color32,
    /// Viewport and graph canvas (`--canvas`).
    pub canvas: Color32,
    /// Separators and quiet borders (`--line`).
    pub separator: Color32,
    /// Control borders (`--line-strong`).
    pub control_border: Color32,
    /// Control border on hover.
    pub control_border_hover: Color32,
    /// Primary text (`--ink`).
    pub text: Color32,
    /// Secondary text, labels, captions (`--ink-dim`).
    pub text_secondary: Color32,
    /// Accent: selection, slider fill, focus, accent borders (`--accent`). Not for small text.
    pub accent: Color32,
    /// Fill of the one primary button (`--accent-dim`).
    pub accent_fill: Color32,
    /// Primary button fill on hover.
    pub accent_fill_hover: Color32,
    /// Accent as text (links, accent tags); meets 4.5:1 on every surface.
    pub accent_text: Color32,
    /// Text on the accent fill (`--on-accent`).
    pub on_accent: Color32,
    /// Focus ring (`--focus`).
    pub focus: Color32,
    /// Success (`--ok`).
    pub ok: Color32,
    /// Warning (`--warn`).
    pub warn: Color32,
    /// Error and destructive (`--danger`).
    pub error: Color32,
    /// Dot of the graph grid.
    pub dot_grid: Color32,
    /// Modal backdrop (`--scrim`, premultiplied).
    pub scrim: Color32,
    /// Fill of the camera gizmo that floats over the 3D view (`--viewport-bar`, translucent;
    /// egui has no backdrop blur).
    pub viewport_bar: Color32,
    /// The cards and wires of the graph, and the progress squares.
    pub graph: &'static GraphStyle,
}

impl Tokens {
    /// The dark work theme: exactly the values of `docs/mockup/theme.css`. The neutrals are deep
    /// and have a small blue shift (hue 215, the hue of the accent), so the chrome is quiet and
    /// the terrain colours stand out; text keeps high contrast.
    pub const fn dark() -> Self {
        Self {
            dark: true,
            window: hex(0x0D0F12),
            panel: hex(0x14161A),
            card: hex(0x1B1E23),
            row_hover: hex(0x22262C),
            field: hex(0x0A0B0E),
            canvas: hex(0x0F1115),
            separator: hex(0x23272E),
            control_border: hex(0x343A43),
            control_border_hover: hex(0x454C57),
            text: hex(0xE8EAEE),
            text_secondary: hex(0xA0A6B0),
            accent: hex(0x3D8BFD),
            accent_fill: hex(0x2F6FD0),
            accent_fill_hover: hex(0x2A62B8),
            accent_text: hex(0x8AB8FF),
            on_accent: hex(0xFFFFFF),
            focus: hex(0x3D8BFD),
            ok: hex(0x58C27D),
            warn: hex(0xE5A73B),
            error: hex(0xF0685F),
            dot_grid: hex(0x1E2127),
            // #0000008c: black at 55 %, premultiplied.
            scrim: Color32::from_rgba_premultiplied(0, 0, 0, 0x8C),
            // #0d0f12e0: the window colour at 88 %.
            viewport_bar: Color32::from_rgba_unmultiplied_const(0x0D, 0x0F, 0x12, 0xE0),
            graph: &GRAPH_DARK,
        }
    }

    /// The light set (first cut; plan section 4 values, the rest derived to the same structure).
    pub const fn light() -> Self {
        Self {
            dark: false,
            window: hex(0xECECEC),
            panel: hex(0xE3E3E5),
            card: hex(0xF6F6F7),
            row_hover: hex(0xD9D9DD),
            field: hex(0xFFFFFF),
            canvas: hex(0xDCDCDF),
            separator: hex(0xC9C9CD),
            control_border: hex(0xB4B4BA),
            control_border_hover: hex(0x9C9CA3),
            text: hex(0x1D1D1F),
            text_secondary: hex(0x5C5C61),
            accent: hex(0x0A6CDE),
            accent_fill: hex(0x0A6CDE),
            accent_fill_hover: hex(0x0960C6),
            accent_text: hex(0x0057B8),
            on_accent: hex(0xFFFFFF),
            focus: hex(0x0A6CDE),
            ok: hex(0x17673A),
            warn: hex(0x805300),
            error: hex(0xA8201A),
            dot_grid: hex(0xC4C4C9),
            scrim: Color32::from_rgba_premultiplied(0, 0, 0, 0x59),
            // #f6f6f7eb: the card colour at 92 %.
            viewport_bar: Color32::from_rgba_unmultiplied_const(0xF6, 0xF6, 0xF7, 0xEB),
            graph: &GRAPH_LIGHT,
        }
    }

    /// The neon set for the graph area, the same in both themes. It has its own accent.
    pub const fn neon() -> Self {
        Self {
            dark: true,
            window: hex(0x0A0314),
            panel: hex(0x1A0A2B),
            card: hex(0x13051F),
            row_hover: hex(0x2A1245),
            field: hex(0x0A0314),
            canvas: hex(0x0A0314),
            separator: hex(0x4B2B70),
            control_border: hex(0x4B2B70),
            control_border_hover: hex(0x6B449A),
            text: hex(0xF3E8FF),
            text_secondary: hex(0xCFAEF5),
            accent: hex(0xF3E8FF),
            accent_fill: hex(0x6B35B0),
            accent_fill_hover: hex(0x5C2C9A),
            accent_text: hex(0xD2A8FF),
            on_accent: hex(0xFFFFFF),
            focus: hex(0xF3E8FF),
            ok: hex(0x5FF5C6),
            warn: hex(0xFFC247),
            error: hex(0xFF6B5E),
            dot_grid: hex(0x2A1245),
            graph: &GRAPH_NEON,
            ..Self::dark()
        }
    }

    /// The set of the graph area beside panels of this set.
    pub const fn for_graph(self, colors: GraphColors) -> Self {
        match colors {
            GraphColors::Standard => self,
            GraphColors::Neon => Self::neon(),
        }
    }

    /// The ground that the colors of this set need on a panel of `app`: its own canvas when one
    /// of them is dark and the other light.
    pub fn ground_on(&self, app: &Tokens) -> Option<Color32> {
        (self.dark != app.dark).then_some(self.canvas)
    }

    /// The set for a resolved theme.
    pub const fn for_dark(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }

    /// Opacity of the selection tint: 15 % in the dark set (`--accent-tint`), 10 % in the
    /// light set (so secondary text keeps 4.5:1 on selected rows).
    pub fn tint_alpha(&self) -> f32 {
        if self.dark { metrics::TINT_ALPHA } else { 0.10 }
    }

    /// Accent tint over `base`, as an opaque colour (selected rows, pressed toggles).
    pub fn tint_over(&self, base: Color32) -> Color32 {
        mix(base, self.accent, self.tint_alpha())
    }

    /// Selection tint as a translucent, premultiplied colour (`--accent-tint`).
    pub fn selection_tint(&self) -> Color32 {
        self.accent.gamma_multiply(self.tint_alpha())
    }

    /// Background of a status banner or tag of `status` over `base` (status at 12 % in the
    /// dark set, 8 % in the light set).
    pub fn status_tint_over(&self, status: Status, base: Color32) -> Color32 {
        mix(
            base,
            self.status_color(status),
            if self.dark { 0.12 } else { 0.08 },
        )
    }

    /// Status-coloured text on a status tint (tags, banner words). The dark error colour is
    /// lightened so that it keeps 4.5:1 on its own tint.
    pub fn status_text(&self, status: Status) -> Color32 {
        match (status, self.dark) {
            (Status::Error, true) => hex(0xFF8F87),
            _ => self.status_color(status),
        }
    }

    /// The colour of a status (icon, word, border). Info uses the accent.
    pub fn status_color(&self, status: Status) -> Color32 {
        match status {
            Status::Info => self.accent_text,
            Status::Ok => self.ok,
            Status::Warning => self.warn,
            Status::Error => self.error,
        }
    }

    /// The same set with a different accent preset.
    pub fn with_accent(mut self, preset: AccentPreset) -> Self {
        let a = preset.colors(self.dark);
        self.accent = a.accent;
        self.focus = a.accent;
        self.accent_fill = a.fill;
        self.accent_fill_hover = a.fill_hover;
        self.accent_text = a.text;
        self
    }

    /// Increase contrast: stronger borders and separators, secondary text closer to primary.
    pub fn with_increased_contrast(mut self) -> Self {
        self.separator = self.control_border;
        self.control_border = self.control_border_hover;
        self.control_border_hover = mix(self.control_border_hover, self.text, 0.25);
        self.text_secondary = mix(self.text_secondary, self.text, 0.35);
        self
    }

    /// The colour of a data kind (ports, wires, kind chips).
    pub fn kind_color(&self, kind: DataKind) -> Color32 {
        self.graph.kinds[kind as usize]
    }

    /// The colour of a node category (3 px bar on node cards, 8 px square in the library).
    pub fn category_color(&self, category: Category) -> Color32 {
        self.graph.categories[category as usize]
    }

    /// As [`Self::category_color`], for a pack's category string.
    pub fn pack_color(&self, cat: &str) -> Color32 {
        let other = self.graph.no_category.unwrap_or(self.text_secondary);
        Category::of_pack(cat).map_or(other, |c| self.category_color(c))
    }

    /// Every text/background pair the kit draws; each must reach 4.5:1 (plan section 4).
    /// Accent-as-graphic pairs (focus ring, slider fill) are in [`Self::graphic_pairs`] (3:1).
    pub fn text_pairs(&self) -> Vec<ColorPair> {
        let surfaces = [
            ("window", self.window),
            ("panel", self.panel),
            ("card", self.card),
            ("row_hover", self.row_hover),
            ("field", self.field),
            ("canvas", self.canvas),
            ("selection_on_panel", self.tint_over(self.panel)),
        ];
        let mut out = Vec::new();
        for (bg_name, bg) in surfaces {
            out.push(ColorPair::new("text", self.text, bg_name, bg));
            out.push(ColorPair::new(
                "text_secondary",
                self.text_secondary,
                bg_name,
                bg,
            ));
        }
        for (bg_name, bg) in [
            ("window", self.window),
            ("panel", self.panel),
            ("card", self.card),
            ("field", self.field),
        ] {
            out.push(ColorPair::new("accent_text", self.accent_text, bg_name, bg));
            for status in [Status::Ok, Status::Warning, Status::Error] {
                out.push(ColorPair::new(
                    status.word(),
                    self.status_color(status),
                    bg_name,
                    bg,
                ));
            }
        }
        out.push(ColorPair::new(
            "text",
            self.text,
            "selection_on_card",
            self.tint_over(self.card),
        ));
        out.push(ColorPair::new(
            "on_accent",
            self.on_accent,
            "accent_fill",
            self.accent_fill,
        ));
        out.push(ColorPair::new(
            "on_accent",
            self.on_accent,
            "accent_fill_hover",
            self.accent_fill_hover,
        ));
        for status in Status::ALL {
            for (bg_name, bg) in [("panel", self.panel), ("card", self.card)] {
                let tinted = self.status_tint_over(status, bg);
                out.push(ColorPair::new("text", self.text, status.word(), tinted));
                if status != Status::Info {
                    out.push(ColorPair::new(
                        "status_text",
                        self.status_text(status),
                        bg_name,
                        tinted,
                    ));
                }
            }
        }
        out
    }

    /// Non-text graphics that carry meaning (focus ring, accent borders, slider fill, status
    /// icons); each must reach 3:1 against the surfaces it is drawn on (WCAG 1.4.11).
    pub fn graphic_pairs(&self) -> Vec<ColorPair> {
        let mut out = Vec::new();
        for (bg_name, bg) in [
            ("window", self.window),
            ("panel", self.panel),
            ("card", self.card),
            ("field", self.field),
        ] {
            out.push(ColorPair::new("focus", self.focus, bg_name, bg));
            out.push(ColorPair::new("accent", self.accent, bg_name, bg));
        }
        out
    }
}

impl Default for Tokens {
    fn default() -> Self {
        Self::dark()
    }
}

/// A named foreground/background pair for the contrast tests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorPair {
    /// Name of the foreground token.
    pub fg_name: &'static str,
    /// Foreground colour.
    pub fg: Color32,
    /// Name of the background token.
    pub bg_name: &'static str,
    /// Background colour (opaque).
    pub bg: Color32,
}

impl ColorPair {
    /// A pair.
    pub const fn new(
        fg_name: &'static str,
        fg: Color32,
        bg_name: &'static str,
        bg: Color32,
    ) -> Self {
        Self {
            fg_name,
            fg,
            bg_name,
            bg,
        }
    }

    /// The WCAG contrast ratio of the pair.
    pub fn ratio(&self) -> f32 {
        contrast_ratio(self.fg, self.bg)
    }
}

/// Status of a banner, toast or tag. Each status also has a word (colour is never the only
/// signal).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Status {
    /// Neutral information.
    Info,
    /// Success.
    Ok,
    /// Warning.
    Warning,
    /// Error.
    Error,
}

impl Status {
    /// All statuses.
    pub const ALL: [Status; 4] = [Status::Info, Status::Ok, Status::Warning, Status::Error];

    /// The word shown with the status.
    pub const fn word(self) -> &'static str {
        match self {
            Status::Info => "Info",
            Status::Ok => "Done",
            Status::Warning => "Warning",
            Status::Error => "Error",
        }
    }
}

/// Data kinds of ports and wires (plan 2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DataKind {
    /// Height field.
    Height,
    /// Mask.
    Mask,
    /// Water.
    Water,
    /// Colour.
    Color,
    /// Path.
    Path,
    /// Points.
    Points,
}

impl DataKind {
    /// All kinds.
    pub const ALL: [DataKind; 6] = [
        DataKind::Height,
        DataKind::Mask,
        DataKind::Water,
        DataKind::Color,
        DataKind::Path,
        DataKind::Points,
    ];

    /// Lower-case label (ports also show it; colour is never the only signal).
    pub const fn label(self) -> &'static str {
        match self {
            DataKind::Height => "height",
            DataKind::Mask => "mask",
            DataKind::Water => "water",
            DataKind::Color => "color",
            DataKind::Path => "path",
            DataKind::Points => "points",
        }
    }
}

/// Node categories (plan section 3) as coloured in the library and on node cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Category {
    /// Landform.
    Landform,
    /// Erosion.
    Erosion,
    /// Water.
    Water,
    /// Snow, sand and wind.
    SnowSand,
    /// Rock.
    Rock,
    /// Route and path.
    RoutePath,
    /// Colour.
    Color,
    /// Life.
    Life,
    /// Resources and settlements.
    Resources,
    /// Mask.
    Mask,
    /// Output.
    Output,
}

impl Category {
    /// The category of a pack's category string (`None` for others, such as the trial pack's
    /// `trial`).
    pub fn of_pack(cat: &str) -> Option<Category> {
        // case-insensitive: packs write "Weather", "Compose", ...
        Some(match cat.trim().to_ascii_lowercase().as_str() {
            "landform" => Category::Landform,
            "erosion" => Category::Erosion,
            "water" => Category::Water,
            "snow" | "sand" | "aeolian" | "ice" | "weather" | "snow_sand" => Category::SnowSand,
            "rock" => Category::Rock,
            "route" | "path" => Category::RoutePath,
            "color" | "colour" => Category::Color,
            "life" => Category::Life,
            "resources" => Category::Resources,
            "mask" => Category::Mask,
            "output" => Category::Output,
            _ => return None,
        })
    }

    /// All categories.
    pub const ALL: [Category; 11] = [
        Category::Landform,
        Category::Erosion,
        Category::Water,
        Category::SnowSand,
        Category::Rock,
        Category::RoutePath,
        Category::Color,
        Category::Life,
        Category::Resources,
        Category::Mask,
        Category::Output,
    ];

    /// Sentence-case label as in the library.
    pub const fn label(self) -> &'static str {
        match self {
            Category::Landform => "Landform",
            Category::Erosion => "Erosion",
            Category::Water => "Water",
            Category::SnowSand => "Wind and snow",
            Category::Rock => "Rock",
            Category::RoutePath => "Route and path",
            Category::Color => "Color",
            Category::Life => "Life",
            // Words: docs/dev/v127/approve.md
            Category::Resources => "Resources",
            Category::Mask => "Mask",
            Category::Output => "Output",
        }
    }
}

/// The six accent presets (plan section 4). Blue is the designed default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AccentPreset {
    /// #3D8BFD, the default.
    #[default]
    Blue,
    /// Purple.
    Purple,
    /// Pink.
    Pink,
    /// Orange.
    Orange,
    /// Green.
    Green,
    /// Graphite (neutral).
    Graphite,
}

/// The colours an accent preset sets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AccentColors {
    /// Accent (graphics, focus).
    pub accent: Color32,
    /// Primary button fill.
    pub fill: Color32,
    /// Primary button fill on hover.
    pub fill_hover: Color32,
    /// Accent as text.
    pub text: Color32,
}

impl AccentPreset {
    /// All presets.
    pub const ALL: [AccentPreset; 6] = [
        AccentPreset::Blue,
        AccentPreset::Purple,
        AccentPreset::Pink,
        AccentPreset::Orange,
        AccentPreset::Green,
        AccentPreset::Graphite,
    ];

    /// Sentence-case label.
    pub const fn label(self) -> &'static str {
        match self {
            AccentPreset::Blue => "Blue",
            AccentPreset::Purple => "Purple",
            AccentPreset::Pink => "Pink",
            AccentPreset::Orange => "Orange",
            AccentPreset::Green => "Green",
            AccentPreset::Graphite => "Graphite",
        }
    }

    /// The colours of this preset in the dark or the light set.
    pub const fn colors(self, dark: bool) -> AccentColors {
        let (accent, fill, fill_hover, text) = match (self, dark) {
            (AccentPreset::Blue, true) => (0x3D8BFD, 0x2F6FD0, 0x2A62B8, 0x8AB8FF),
            (AccentPreset::Purple, true) => (0x9B7BFF, 0x6E4FD8, 0x6244C2, 0xC2B0FF),
            (AccentPreset::Pink, true) => (0xF06BA8, 0xB8336F, 0xA42C62, 0xF7A8CC),
            (AccentPreset::Orange, true) => (0xF08A3E, 0xA9501A, 0x964716, 0xF6B98A),
            (AccentPreset::Green, true) => (0x45B36B, 0x2A7A45, 0x246A3C, 0x8FD9A8),
            (AccentPreset::Graphite, true) => (0xA0A4AD, 0x5B5F68, 0x50545C, 0xC9CCD3),
            (AccentPreset::Blue, false) => (0x0A6CDE, 0x0A6CDE, 0x0960C6, 0x0057B8),
            (AccentPreset::Purple, false) => (0x7A4FE0, 0x6A3FD0, 0x5E37BA, 0x5B2FC0),
            (AccentPreset::Pink, false) => (0xC8306F, 0xB8336F, 0xA42C62, 0xA02660),
            (AccentPreset::Orange, false) => (0xB4500F, 0xA9501A, 0x964716, 0x8F4210),
            (AccentPreset::Green, false) => (0x227A44, 0x25784A, 0x1F6A41, 0x1D6A3D),
            (AccentPreset::Graphite, false) => (0x5B5F68, 0x5B5F68, 0x50545C, 0x4A4E56),
        };
        AccentColors {
            accent: hex(accent),
            fill: hex(fill),
            fill_hover: hex(fill_hover),
            text: hex(text),
        }
    }
}

/// Linear interpolation of two opaque colours in sRGB space (`t` = share of `top`), like CSS
/// alpha compositing of `top` at opacity `t` over `base`. The result is opaque.
pub fn mix(base: Color32, top: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |a: u8, b: u8| -> u8 {
        let v = f32::from(a) * (1.0 - t) + f32::from(b) * t;
        v.round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(
        ch(base.r(), top.r()),
        ch(base.g(), top.g()),
        ch(base.b(), top.b()),
    )
}

/// Relative luminance of an sRGB colour (WCAG 2.x), ignoring alpha.
pub fn relative_luminance(c: Color32) -> f32 {
    fn lin(v: u8) -> f32 {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            // Exact enough for a contrast check; UI code is not bound by the determinism rules.
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// WCAG contrast ratio between two colours, 1.0 to 21.0 (order does not matter).
pub fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Parse `#RRGGBB` or `#RRGGBBAA` (the notation of `theme.css`) into an unmultiplied colour.
pub fn parse_hex(s: &str) -> Option<Color32> {
    let h = s.strip_prefix('#')?;
    if !h.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    match h.len() {
        6 => Some(Color32::from_rgb(byte(0)?, byte(2)?, byte(4)?)),
        8 => Some(Color32::from_rgba_unmultiplied(
            byte(0)?,
            byte(2)?,
            byte(4)?,
            byte(6)?,
        )),
        _ => None,
    }
}

/// `#rrggbb` of an opaque colour.
pub fn to_hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dark set against the variables of `docs/mockup/theme.css` (read at test time).
    #[test]
    fn dark_tokens_match_mockup_css() {
        let css = include_str!("../../../docs/mockup/theme.css");
        let var = |name: &str| -> Color32 {
            let key = format!("{name}:");
            let line = css
                .lines()
                .find(|l| l.trim_start().starts_with(&key))
                .unwrap_or_else(|| panic!("{name} missing in theme.css"));
            let value = line
                .split(':')
                .nth(1)
                .unwrap_or("")
                .trim()
                .trim_end_matches(';');
            parse_hex(value.trim()).unwrap_or_else(|| panic!("{name}: bad value {value}"))
        };
        let t = Tokens::dark();
        let expect = [
            ("--bg-base", t.window),
            ("--panel", t.panel),
            ("--panel-2", t.card),
            ("--row-hover", t.row_hover),
            ("--field-fill", t.field),
            ("--canvas", t.canvas),
            ("--line", t.separator),
            ("--line-strong", t.control_border),
            ("--ink", t.text),
            ("--ink-dim", t.text_secondary),
            ("--accent", t.accent),
            ("--accent-dim", t.accent_fill),
            ("--on-accent", t.on_accent),
            ("--focus", t.focus),
            ("--ok", t.ok),
            ("--warn", t.warn),
            ("--danger", t.error),
        ];
        for (name, got) in expect {
            assert_eq!(to_hex(var(name)), to_hex(got), "{name}");
        }
        for kind in DataKind::ALL {
            let name = format!("--k-{}", kind.label());
            assert_eq!(to_hex(var(&name)), to_hex(t.kind_color(kind)), "{name}");
        }
        let cats = [
            ("--c-landform", Category::Landform),
            ("--c-erosion", Category::Erosion),
            ("--c-water", Category::Water),
            ("--c-snow", Category::SnowSand),
            ("--c-sand", Category::SnowSand),
            ("--c-rock", Category::Rock),
            ("--c-route", Category::RoutePath),
            ("--c-path", Category::RoutePath),
            ("--c-color", Category::Color),
            ("--c-life", Category::Life),
            ("--c-output", Category::Output),
            ("--c-mask", Category::Mask),
        ];
        for (name, cat) in cats {
            assert_eq!(to_hex(var(name)), to_hex(t.category_color(cat)), "{name}");
        }
        // The tint is accent at 15 % (#3d8bfd26: 0x26 = 38 = 15 % of 255).
        let tint = parse_hex("#3d8bfd26").map(|c| c.a());
        assert_eq!(tint, Some((metrics::TINT_ALPHA * 255.0).round() as u8));
        // The bar over the 3D view is the window colour at 88 % (0xe0 = 224 = 88 % of 255).
        assert_eq!(var("--viewport-bar"), t.viewport_bar);
        assert_eq!(t.viewport_bar.a(), (0.88_f32 * 255.0).round() as u8);
    }

    /// The work theme: the values of the approved layout (deep neutrals, hue 215).
    #[test]
    fn dark_work_theme_values() {
        let t = Tokens::dark();
        for (got, want) in [
            (t.window, "#0d0f12"),
            (t.panel, "#14161a"),
            (t.card, "#1b1e23"),
            (t.row_hover, "#22262c"),
            (t.field, "#0a0b0e"),
            (t.canvas, "#0f1115"),
            (t.separator, "#23272e"),
            (t.control_border, "#343a43"),
            (t.control_border_hover, "#454c57"),
            (t.text, "#e8eaee"),
            (t.text_secondary, "#a0a6b0"),
            (t.accent, "#3d8bfd"),
            (t.accent_fill, "#2f6fd0"),
            (t.accent_fill_hover, "#2a62b8"),
            (t.accent_text, "#8ab8ff"),
            (t.dot_grid, "#1e2127"),
        ] {
            assert_eq!(to_hex(got), want);
        }
        // the neutrals lean to blue: blue is the largest channel of each surface
        for c in [t.window, t.panel, t.card, t.row_hover, t.field, t.canvas] {
            assert!(c.b() > c.r() && c.b() >= c.g(), "{}", to_hex(c));
        }
    }

    /// Secondary text on the bar over the 3D view keeps 4.5:1 over the darkest and the lightest
    /// sky of the view (#2a3d51, #c8d0d8), in both sets, every accent preset, with and without
    /// Increase contrast.
    #[test]
    fn viewport_bar_text_contrast_over_the_sky() {
        // a premultiplied fill over an opaque colour
        let over = |top: Color32, base: Color32| -> Color32 {
            let k = 1.0 - top.a() as f32 / 255.0;
            let ch = |t: u8, b: u8| (t as f32 + b as f32 * k).round().min(255.0) as u8;
            Color32::from_rgb(
                ch(top.r(), base.r()),
                ch(top.g(), base.g()),
                ch(top.b(), base.b()),
            )
        };
        for base in [Tokens::dark(), Tokens::light()] {
            for preset in AccentPreset::ALL {
                for hc in [false, true] {
                    let mut t = base.with_accent(preset);
                    if hc {
                        t = t.with_increased_contrast();
                    }
                    for sky in [hex(0x2A3D51), hex(0xC8D0D8)] {
                        let bg = over(t.viewport_bar, sky);
                        for (name, fg) in [("text", t.text), ("text_secondary", t.text_secondary)] {
                            let r = contrast_ratio(fg, bg);
                            assert!(
                                r >= 4.5,
                                "dark={} {preset:?} hc={hc}: {name} on the bar over {} = {r:.2}",
                                t.dark,
                                to_hex(sky)
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn light_tokens_match_plan_values() {
        let t = Tokens::light();
        for (got, want) in [
            (t.window, "#ececec"),
            (t.panel, "#e3e3e5"),
            (t.card, "#f6f6f7"),
            (t.canvas, "#dcdcdf"),
            (t.field, "#ffffff"),
            (t.separator, "#c9c9cd"),
            (t.text, "#1d1d1f"),
            (t.text_secondary, "#5c5c61"),
            (t.accent, "#0a6cde"),
        ] {
            assert_eq!(to_hex(got), want);
        }
        assert!(!t.dark && Tokens::dark().dark);
        assert_eq!(Tokens::for_dark(false), t);
        assert_eq!(Tokens::default(), Tokens::dark());
    }

    /// 4.5:1 for every text/background pair, in both sets, every accent preset, with and
    /// without Increase contrast; 3:1 for the accent graphics.
    #[test]
    fn contrast_of_every_text_pair() {
        for base in [Tokens::dark(), Tokens::light()] {
            for preset in AccentPreset::ALL {
                for hc in [false, true] {
                    let mut t = base.with_accent(preset);
                    if hc {
                        t = t.with_increased_contrast();
                    }
                    for p in t.text_pairs() {
                        assert!(
                            p.ratio() >= 4.5,
                            "dark={} {preset:?} hc={hc}: {} {} on {} {} = {:.2}",
                            t.dark,
                            p.fg_name,
                            to_hex(p.fg),
                            p.bg_name,
                            to_hex(p.bg),
                            p.ratio()
                        );
                    }
                    for p in t.graphic_pairs() {
                        assert!(
                            p.ratio() >= 3.0,
                            "dark={} {preset:?}: {} on {} = {:.2}",
                            t.dark,
                            p.fg_name,
                            p.bg_name,
                            p.ratio()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn contrast_ratio_known_values() {
        assert!((contrast_ratio(Color32::WHITE, Color32::BLACK) - 21.0).abs() < 1e-3);
        assert!((contrast_ratio(Color32::BLACK, Color32::BLACK) - 1.0).abs() < 1e-6);
        let a = contrast_ratio(hex(0x9A9EA7), hex(0x26282D));
        let b = contrast_ratio(hex(0x26282D), hex(0x9A9EA7));
        assert!((a - b).abs() < 1e-6 && (a - 5.49).abs() < 0.01, "{a}");
        assert!(relative_luminance(Color32::WHITE) > 0.999);
        assert_eq!(relative_luminance(Color32::BLACK), 0.0);
    }

    #[test]
    fn mix_and_tints() {
        let t = Tokens::dark();
        assert_eq!(mix(Color32::BLACK, Color32::WHITE, 0.0), Color32::BLACK);
        assert_eq!(mix(Color32::BLACK, Color32::WHITE, 1.0), Color32::WHITE);
        assert_eq!(mix(Color32::BLACK, Color32::WHITE, 2.0), Color32::WHITE);
        assert_eq!(to_hex(t.tint_over(t.panel)), "#1a283c");
        assert_eq!(t.selection_tint().a(), 38);
        let banner = t.status_tint_over(Status::Error, t.panel);
        assert_ne!(banner, t.panel);
        assert_eq!(t.status_color(Status::Info), t.accent_text);
        assert_eq!(t.status_color(Status::Error), t.error);
    }

    #[test]
    fn parse_and_format_hex() {
        assert_eq!(parse_hex("#3d8bfd"), Some(hex(0x3D8BFD)));
        assert_eq!(parse_hex("3d8bfd"), None);
        assert_eq!(parse_hex("#3d8bf"), None);
        assert_eq!(parse_hex("#zz8bfd"), None);
        assert_eq!(parse_hex("#ééé"), None);
        assert_eq!(parse_hex("#00000080").map(|c| c.a()), Some(128));
        assert_eq!(to_hex(hex(0x0A6CDE)), "#0a6cde");
    }

    #[test]
    fn presets_labels_and_colours() {
        let mut labels: Vec<_> = AccentPreset::ALL.iter().map(|p| p.label()).collect();
        labels.dedup();
        assert_eq!(labels.len(), 6);
        assert_eq!(AccentPreset::default(), AccentPreset::Blue);
        assert_eq!(
            Tokens::dark().with_accent(AccentPreset::Blue),
            Tokens::dark()
        );
        assert_eq!(
            Tokens::light().with_accent(AccentPreset::Blue),
            Tokens::light()
        );
        let p = Tokens::dark().with_accent(AccentPreset::Green);
        assert_eq!(p.focus, p.accent);
        assert_eq!(p.accent, AccentPreset::Green.colors(true).accent);
        for c in Category::ALL {
            assert!(!c.label().is_empty());
            assert_ne!(Tokens::dark().category_color(c), Color32::TRANSPARENT);
        }
        for k in DataKind::ALL {
            assert!(!k.label().is_empty());
            assert_ne!(Tokens::light().kind_color(k), Color32::TRANSPARENT);
        }
        for s in Status::ALL {
            assert!(!s.word().is_empty());
        }
    }

    #[test]
    fn increased_contrast_raises_secondary_text() {
        let t = Tokens::dark();
        let h = t.with_increased_contrast();
        assert!(
            contrast_ratio(h.text_secondary, h.card) > contrast_ratio(t.text_secondary, t.card)
        );
        assert_eq!(h.separator, t.control_border);
    }

    #[test]
    fn metrics_are_on_the_grid() {
        use metrics::*;
        const { assert!(MIN_TARGET >= 24.0) };
        const { assert!(CONTROL_HEIGHT_DENSE >= MIN_TARGET) };
        assert_eq!(RADIUS_CONTROL, 4);
        assert_eq!(RADIUS_SURFACE, 6);
        assert_eq!(RADIUS_DIALOG, 8);
        assert_eq!(GRID * 4.0, 16.0);
    }

    #[test]
    fn neon_is_readable_and_has_the_approved_colors() {
        for t in [Tokens::neon(), Tokens::neon().with_increased_contrast()] {
            for p in t.text_pairs() {
                let r = p.ratio();
                assert!(r >= 4.5, "{} on {}: {r:.2}", p.fg_name, p.bg_name);
            }
            for p in t.graphic_pairs() {
                assert!(p.ratio() >= 3.0, "{} on {}", p.fg_name, p.bg_name);
            }
            for k in DataKind::ALL {
                let r = contrast_ratio(t.kind_color(k), t.canvas);
                assert!(r >= 3.0, "{k:?}: {r:.2}");
            }
            // the border of a card
            for c in Category::ALL {
                let r = contrast_ratio(t.category_color(c), t.canvas);
                assert!(r >= 3.0, "{c:?}: {r:.2}");
            }
        }
        let t = Tokens::neon();
        let is = |cat: &str, want: &str| assert_eq!(to_hex(t.pack_color(cat)), want, "{cat}");
        is("landform", "#b6ff00");
        is("erosion", "#ff3dac");
        is("water", "#5ff5c6");
        is("life", "#7fb800");
        is("mask", "#7fb800");
        is("color", "#ff7ab8");
        is("resources", "#a95cff");
        is("route", "#d2a8ff");
        is("snow", "#cfaef5");
        is("rock", "#8d6bb5");
        is("render", "#8d6bb5");
        is("output", "#f3e8ff");
    }

    #[test]
    fn neon_is_the_same_beside_both_themes_and_standard_is_the_theme() {
        for t in [Tokens::dark(), Tokens::light()] {
            assert_eq!(t.for_graph(GraphColors::Standard), t);
            assert_eq!(t.for_graph(GraphColors::Neon), Tokens::neon());
        }
    }
}
