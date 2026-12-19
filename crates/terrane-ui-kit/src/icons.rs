//! Icons (K1, plan section 4): Lucide line icons (ISC licence, `assets/icons/lucide/LICENSE`),
//! drawn at 16 px with a 1.5 px stroke. The SVG sources are compiled in, rasterised with resvg
//! at the screen's pixel density on first use (white, premultiplied alpha) and cached as egui
//! textures per context; [`paint`] tints them with any colour.

use egui::{Color32, ColorImage, Context, Rect, TextureHandle, TextureOptions, Ui, Vec2};
use std::collections::HashMap;

use crate::tokens::metrics;

/// Licence text of the Lucide icons.
pub static LICENSE: &str = include_str!("../../../assets/icons/lucide/LICENSE");

/// Errors of icon rasterisation.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum IconError {
    /// The SVG did not parse.
    #[error("icon {0}: SVG does not parse: {1}")]
    Parse(&'static str, String),
    /// The requested size is zero or too large.
    #[error("icon {0}: bad size {1} px")]
    Size(&'static str, u32),
}

/// The bundled icons (Lucide, ISC licence; `assets/icons/lucide/`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Icon {
    /// Lucide `plus`.
    Plus,
    /// Lucide `minus`.
    Minus,
    /// Lucide `mouse-pointer-2`.
    Pointer,
    /// Lucide `move`.
    Move,
    /// Lucide `spline`.
    Path,
    /// Lucide `brush`.
    Brush,
    /// Lucide `square-dashed`.
    Region,
    /// Lucide `pin`.
    Pin,
    /// Lucide `search`.
    Search,
    /// Lucide `chevron-down`.
    ChevronDown,
    /// Lucide `chevron-right`.
    ChevronRight,
    /// Lucide `chevron-up`.
    ChevronUp,
    /// Lucide `chevron-left`.
    ChevronLeft,
    /// Lucide `check`.
    Check,
    /// Lucide `x`.
    Close,
    /// Lucide `ellipsis`.
    More,
    /// Lucide `settings`.
    Settings,
    /// Lucide `eye`.
    Eye,
    /// Lucide `eye-off`.
    EyeOff,
    /// Lucide `lock`.
    Lock,
    /// Lucide `lock-open`.
    Unlock,
    /// Lucide `folder`.
    Folder,
    /// Lucide `folder-open`.
    FolderOpen,
    /// Lucide `file`.
    File,
    /// Lucide `save`.
    Save,
    /// Lucide `undo-2`.
    Undo,
    /// Lucide `redo-2`.
    Redo,
    /// Lucide `play`.
    Play,
    /// Lucide `pause`.
    Pause,
    /// Lucide `info`.
    Info,
    /// Lucide `triangle-alert`.
    Warning,
    /// Lucide `circle-alert`.
    Error,
    /// Lucide `circle-check`.
    Success,
    /// Lucide `trash-2`.
    Trash,
    /// Lucide `copy`.
    Copy,
    /// Lucide `clipboard`.
    Clipboard,
    /// Lucide `layers`.
    Layers,
    /// Lucide `grid-3x3`.
    Grid,
    /// Lucide `sun`.
    Sun,
    /// Lucide `moon`.
    Moon,
    /// Lucide `monitor`.
    Monitor,
    /// Lucide `zoom-in`.
    ZoomIn,
    /// Lucide `zoom-out`.
    ZoomOut,
    /// Lucide `maximize-2`.
    Maximize,
    /// Lucide `minimize-2`.
    Minimize,
    /// Lucide `refresh-cw`.
    Refresh,
    /// Lucide `download`.
    Download,
    /// Lucide `upload`.
    Upload,
    /// Lucide `sliders-horizontal`.
    Sliders,
    /// Lucide `funnel`.
    Filter,
    /// Lucide `star`.
    Star,
    /// Lucide `clock`.
    Clock,
    /// Lucide `circle-help`.
    Help,
    /// Lucide `menu`.
    Menu,
    /// Lucide `dices`.
    Dice,
    /// Lucide `mountain`.
    Mountain,
    /// Lucide `waves`.
    Waves,
    /// Lucide `map`.
    Map,
    /// Lucide `image`.
    Image,
    /// Lucide `box`.
    Box,
    /// Lucide `cpu`.
    Cpu,
    /// Lucide `rotate-ccw`.
    Rotate,
    /// Lucide `crosshair`.
    Crosshair,
    /// Lucide `scissors`.
    Scissors,
    /// Lucide `palette`.
    Palette,
    /// Lucide `droplet`.
    Droplet,
    /// Lucide `route`.
    Route,
    /// Lucide `paintbrush`.
    Paintbrush,
    /// Lucide `eraser`.
    Eraser,
    /// Lucide `link`.
    Link,
    /// Lucide `unlink`.
    Unlink,
    /// Lucide `list-tree`.
    Tree,
    /// Lucide `workflow`.
    Workflow,
    /// Lucide `house`.
    Home,
    /// Lucide `keyboard`.
    Keyboard,
    /// Lucide `bell`.
    Bell,
    /// Lucide `external-link`.
    ExternalLink,
    /// Lucide `circle-x`.
    Clear,
    /// Lucide `pencil`.
    Pencil,
}

impl Icon {
    /// Every icon.
    pub const ALL: [Icon; 79] = [
        Icon::Plus,
        Icon::Minus,
        Icon::Pointer,
        Icon::Move,
        Icon::Path,
        Icon::Brush,
        Icon::Region,
        Icon::Pin,
        Icon::Search,
        Icon::ChevronDown,
        Icon::ChevronRight,
        Icon::ChevronUp,
        Icon::ChevronLeft,
        Icon::Check,
        Icon::Close,
        Icon::More,
        Icon::Settings,
        Icon::Eye,
        Icon::EyeOff,
        Icon::Lock,
        Icon::Unlock,
        Icon::Folder,
        Icon::FolderOpen,
        Icon::File,
        Icon::Save,
        Icon::Undo,
        Icon::Redo,
        Icon::Play,
        Icon::Pause,
        Icon::Info,
        Icon::Warning,
        Icon::Error,
        Icon::Success,
        Icon::Trash,
        Icon::Copy,
        Icon::Clipboard,
        Icon::Layers,
        Icon::Grid,
        Icon::Sun,
        Icon::Moon,
        Icon::Monitor,
        Icon::ZoomIn,
        Icon::ZoomOut,
        Icon::Maximize,
        Icon::Minimize,
        Icon::Refresh,
        Icon::Download,
        Icon::Upload,
        Icon::Sliders,
        Icon::Filter,
        Icon::Star,
        Icon::Clock,
        Icon::Help,
        Icon::Menu,
        Icon::Dice,
        Icon::Mountain,
        Icon::Waves,
        Icon::Map,
        Icon::Image,
        Icon::Box,
        Icon::Cpu,
        Icon::Rotate,
        Icon::Crosshair,
        Icon::Scissors,
        Icon::Palette,
        Icon::Droplet,
        Icon::Route,
        Icon::Paintbrush,
        Icon::Eraser,
        Icon::Link,
        Icon::Unlink,
        Icon::Tree,
        Icon::Workflow,
        Icon::Home,
        Icon::Keyboard,
        Icon::Bell,
        Icon::ExternalLink,
        Icon::Clear,
        Icon::Pencil,
    ];

    /// The Lucide file name (without `.svg`).
    pub const fn name(self) -> &'static str {
        match self {
            Icon::Plus => "plus",
            Icon::Minus => "minus",
            Icon::Pointer => "mouse-pointer-2",
            Icon::Move => "move",
            Icon::Path => "spline",
            Icon::Brush => "brush",
            Icon::Region => "square-dashed",
            Icon::Pin => "pin",
            Icon::Search => "search",
            Icon::ChevronDown => "chevron-down",
            Icon::ChevronRight => "chevron-right",
            Icon::ChevronUp => "chevron-up",
            Icon::ChevronLeft => "chevron-left",
            Icon::Check => "check",
            Icon::Close => "x",
            Icon::More => "ellipsis",
            Icon::Settings => "settings",
            Icon::Eye => "eye",
            Icon::EyeOff => "eye-off",
            Icon::Lock => "lock",
            Icon::Unlock => "lock-open",
            Icon::Folder => "folder",
            Icon::FolderOpen => "folder-open",
            Icon::File => "file",
            Icon::Save => "save",
            Icon::Undo => "undo-2",
            Icon::Redo => "redo-2",
            Icon::Play => "play",
            Icon::Pause => "pause",
            Icon::Info => "info",
            Icon::Warning => "triangle-alert",
            Icon::Error => "circle-alert",
            Icon::Success => "circle-check",
            Icon::Trash => "trash-2",
            Icon::Copy => "copy",
            Icon::Clipboard => "clipboard",
            Icon::Layers => "layers",
            Icon::Grid => "grid-3x3",
            Icon::Sun => "sun",
            Icon::Moon => "moon",
            Icon::Monitor => "monitor",
            Icon::ZoomIn => "zoom-in",
            Icon::ZoomOut => "zoom-out",
            Icon::Maximize => "maximize-2",
            Icon::Minimize => "minimize-2",
            Icon::Refresh => "refresh-cw",
            Icon::Download => "download",
            Icon::Upload => "upload",
            Icon::Sliders => "sliders-horizontal",
            Icon::Filter => "funnel",
            Icon::Star => "star",
            Icon::Clock => "clock",
            Icon::Help => "circle-help",
            Icon::Menu => "menu",
            Icon::Dice => "dices",
            Icon::Mountain => "mountain",
            Icon::Waves => "waves",
            Icon::Map => "map",
            Icon::Image => "image",
            Icon::Box => "box",
            Icon::Cpu => "cpu",
            Icon::Rotate => "rotate-ccw",
            Icon::Crosshair => "crosshair",
            Icon::Scissors => "scissors",
            Icon::Palette => "palette",
            Icon::Droplet => "droplet",
            Icon::Route => "route",
            Icon::Paintbrush => "paintbrush",
            Icon::Eraser => "eraser",
            Icon::Link => "link",
            Icon::Unlink => "unlink",
            Icon::Tree => "list-tree",
            Icon::Workflow => "workflow",
            Icon::Home => "house",
            Icon::Keyboard => "keyboard",
            Icon::Bell => "bell",
            Icon::ExternalLink => "external-link",
            Icon::Clear => "circle-x",
            Icon::Pencil => "pencil",
        }
    }

    /// The SVG source.
    pub const fn svg(self) -> &'static str {
        match self {
            Icon::Plus => include_str!("../../../assets/icons/lucide/plus.svg"),
            Icon::Minus => include_str!("../../../assets/icons/lucide/minus.svg"),
            Icon::Pointer => include_str!("../../../assets/icons/lucide/mouse-pointer-2.svg"),
            Icon::Move => include_str!("../../../assets/icons/lucide/move.svg"),
            Icon::Path => include_str!("../../../assets/icons/lucide/spline.svg"),
            Icon::Brush => include_str!("../../../assets/icons/lucide/brush.svg"),
            Icon::Region => include_str!("../../../assets/icons/lucide/square-dashed.svg"),
            Icon::Pin => include_str!("../../../assets/icons/lucide/pin.svg"),
            Icon::Search => include_str!("../../../assets/icons/lucide/search.svg"),
            Icon::ChevronDown => include_str!("../../../assets/icons/lucide/chevron-down.svg"),
            Icon::ChevronRight => include_str!("../../../assets/icons/lucide/chevron-right.svg"),
            Icon::ChevronUp => include_str!("../../../assets/icons/lucide/chevron-up.svg"),
            Icon::ChevronLeft => include_str!("../../../assets/icons/lucide/chevron-left.svg"),
            Icon::Check => include_str!("../../../assets/icons/lucide/check.svg"),
            Icon::Close => include_str!("../../../assets/icons/lucide/x.svg"),
            Icon::More => include_str!("../../../assets/icons/lucide/ellipsis.svg"),
            Icon::Settings => include_str!("../../../assets/icons/lucide/settings.svg"),
            Icon::Eye => include_str!("../../../assets/icons/lucide/eye.svg"),
            Icon::EyeOff => include_str!("../../../assets/icons/lucide/eye-off.svg"),
            Icon::Lock => include_str!("../../../assets/icons/lucide/lock.svg"),
            Icon::Unlock => include_str!("../../../assets/icons/lucide/lock-open.svg"),
            Icon::Folder => include_str!("../../../assets/icons/lucide/folder.svg"),
            Icon::FolderOpen => include_str!("../../../assets/icons/lucide/folder-open.svg"),
            Icon::File => include_str!("../../../assets/icons/lucide/file.svg"),
            Icon::Save => include_str!("../../../assets/icons/lucide/save.svg"),
            Icon::Undo => include_str!("../../../assets/icons/lucide/undo-2.svg"),
            Icon::Redo => include_str!("../../../assets/icons/lucide/redo-2.svg"),
            Icon::Play => include_str!("../../../assets/icons/lucide/play.svg"),
            Icon::Pause => include_str!("../../../assets/icons/lucide/pause.svg"),
            Icon::Info => include_str!("../../../assets/icons/lucide/info.svg"),
            Icon::Warning => include_str!("../../../assets/icons/lucide/triangle-alert.svg"),
            Icon::Error => include_str!("../../../assets/icons/lucide/circle-alert.svg"),
            Icon::Success => include_str!("../../../assets/icons/lucide/circle-check.svg"),
            Icon::Trash => include_str!("../../../assets/icons/lucide/trash-2.svg"),
            Icon::Copy => include_str!("../../../assets/icons/lucide/copy.svg"),
            Icon::Clipboard => include_str!("../../../assets/icons/lucide/clipboard.svg"),
            Icon::Layers => include_str!("../../../assets/icons/lucide/layers.svg"),
            Icon::Grid => include_str!("../../../assets/icons/lucide/grid-3x3.svg"),
            Icon::Sun => include_str!("../../../assets/icons/lucide/sun.svg"),
            Icon::Moon => include_str!("../../../assets/icons/lucide/moon.svg"),
            Icon::Monitor => include_str!("../../../assets/icons/lucide/monitor.svg"),
            Icon::ZoomIn => include_str!("../../../assets/icons/lucide/zoom-in.svg"),
            Icon::ZoomOut => include_str!("../../../assets/icons/lucide/zoom-out.svg"),
            Icon::Maximize => include_str!("../../../assets/icons/lucide/maximize-2.svg"),
            Icon::Minimize => include_str!("../../../assets/icons/lucide/minimize-2.svg"),
            Icon::Refresh => include_str!("../../../assets/icons/lucide/refresh-cw.svg"),
            Icon::Download => include_str!("../../../assets/icons/lucide/download.svg"),
            Icon::Upload => include_str!("../../../assets/icons/lucide/upload.svg"),
            Icon::Sliders => include_str!("../../../assets/icons/lucide/sliders-horizontal.svg"),
            Icon::Filter => include_str!("../../../assets/icons/lucide/funnel.svg"),
            Icon::Star => include_str!("../../../assets/icons/lucide/star.svg"),
            Icon::Clock => include_str!("../../../assets/icons/lucide/clock.svg"),
            Icon::Help => include_str!("../../../assets/icons/lucide/circle-help.svg"),
            Icon::Menu => include_str!("../../../assets/icons/lucide/menu.svg"),
            Icon::Dice => include_str!("../../../assets/icons/lucide/dices.svg"),
            Icon::Mountain => include_str!("../../../assets/icons/lucide/mountain.svg"),
            Icon::Waves => include_str!("../../../assets/icons/lucide/waves.svg"),
            Icon::Map => include_str!("../../../assets/icons/lucide/map.svg"),
            Icon::Image => include_str!("../../../assets/icons/lucide/image.svg"),
            Icon::Box => include_str!("../../../assets/icons/lucide/box.svg"),
            Icon::Cpu => include_str!("../../../assets/icons/lucide/cpu.svg"),
            Icon::Rotate => include_str!("../../../assets/icons/lucide/rotate-ccw.svg"),
            Icon::Crosshair => include_str!("../../../assets/icons/lucide/crosshair.svg"),
            Icon::Scissors => include_str!("../../../assets/icons/lucide/scissors.svg"),
            Icon::Palette => include_str!("../../../assets/icons/lucide/palette.svg"),
            Icon::Droplet => include_str!("../../../assets/icons/lucide/droplet.svg"),
            Icon::Route => include_str!("../../../assets/icons/lucide/route.svg"),
            Icon::Paintbrush => include_str!("../../../assets/icons/lucide/paintbrush.svg"),
            Icon::Eraser => include_str!("../../../assets/icons/lucide/eraser.svg"),
            Icon::Link => include_str!("../../../assets/icons/lucide/link.svg"),
            Icon::Unlink => include_str!("../../../assets/icons/lucide/unlink.svg"),
            Icon::Tree => include_str!("../../../assets/icons/lucide/list-tree.svg"),
            Icon::Workflow => include_str!("../../../assets/icons/lucide/workflow.svg"),
            Icon::Home => include_str!("../../../assets/icons/lucide/house.svg"),
            Icon::Keyboard => include_str!("../../../assets/icons/lucide/keyboard.svg"),
            Icon::Bell => include_str!("../../../assets/icons/lucide/bell.svg"),
            Icon::ExternalLink => include_str!("../../../assets/icons/lucide/external-link.svg"),
            Icon::Clear => include_str!("../../../assets/icons/lucide/circle-x.svg"),
            Icon::Pencil => include_str!("../../../assets/icons/lucide/pencil.svg"),
        }
    }
}

/// Largest raster edge, px (an icon at 200 % UI scale on a 2x screen is 64 px).
pub const MAX_PX: u32 = 256;

/// Rasterise `icon` to a `px` x `px` white image with premultiplied alpha. `stroke` is the
/// stroke width in px at this size (the plan's 1.5 px at 16 px is `1.5 * px / 16`).
pub fn rasterize(icon: Icon, px: u32, stroke: f32) -> Result<ColorImage, IconError> {
    if px == 0 || px > MAX_PX {
        return Err(IconError::Size(icon.name(), px));
    }
    let scale = px as f32 / 24.0;
    // Lucide draws in a 24 x 24 box with stroke-width 2; express the wanted stroke in that box.
    let stroke_in_box = (stroke / scale).clamp(0.25, 6.0);
    let svg = icon.svg().replace("currentColor", "#ffffff").replace(
        "stroke-width=\"2\"",
        &format!("stroke-width=\"{stroke_in_box:.3}\""),
    );
    let tree = resvg::usvg::Tree::from_str(
        &svg,
        &resvg::usvg::Options::default(),
        &resvg::usvg::Resolvers::default(),
    )
    .map_err(|e| IconError::Parse(icon.name(), e.to_string()))?;
    let mut pixmap =
        resvg::tiny_skia::Pixmap::new(px, px).ok_or(IconError::Size(icon.name(), px))?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Ok(ColorImage::from_rgba_premultiplied(
        [px as usize, px as usize],
        pixmap.data(),
    ))
}

#[derive(Clone, Default)]
struct IconCache {
    textures: HashMap<(Icon, u32), TextureHandle>,
}

/// The texture of `icon` for an on-screen size of `size` points, rasterised at the context's
/// pixel density and cached. `None` only if rasterisation failed (it does not for the bundled
/// icons; a test checks all of them).
pub fn texture(ctx: &Context, icon: Icon, size: f32) -> Option<TextureHandle> {
    let px = (size * ctx.pixels_per_point())
        .round()
        .clamp(1.0, MAX_PX as f32) as u32;
    let key = egui::Id::unique("terrane-ui-kit::icons");
    if let Some(t) = ctx.data(|d| {
        d.get_temp::<IconCache>(key)
            .and_then(|c| c.textures.get(&(icon, px)).cloned())
    }) {
        return Some(t);
    }
    let stroke = metrics::ICON_STROKE * px as f32 / metrics::ICON;
    let image = rasterize(icon, px, stroke).ok()?;
    let handle = ctx.load_texture(
        format!("icon-{}-{px}", icon.name()),
        image,
        TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<IconCache>(key)
            .textures
            .insert((icon, px), handle.clone());
    });
    Some(handle)
}

/// Paint `icon` centred in `rect` at `size` points, tinted `color`.
pub fn paint(ui: &Ui, rect: Rect, icon: Icon, size: f32, color: Color32) {
    if let Some(tex) = texture(ui.ctx(), icon, size) {
        let r = Rect::from_center_size(rect.center(), Vec2::splat(size));
        let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter().image(tex.id(), r, uv, color);
    }
}

/// Allocate `size` x `size` points (not interactive) and paint `icon` there.
pub fn show(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    paint(ui, rect, icon, size, color);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_rasterises_with_ink() {
        for icon in Icon::ALL {
            let img = rasterize(icon, 16, 1.5).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(img.resolution(), [16, 16]);
            let ink: u32 = img.pixels().iter().map(|p| u32::from(p.a())).sum();
            assert!(ink > 255 * 4, "{} has almost no ink ({ink})", icon.name());
            // White, premultiplied: r == g == b == a everywhere.
            assert!(
                img.pixels()
                    .iter()
                    .all(|p| p.r() == p.a() && p.g() == p.a())
            );
        }
    }

    #[test]
    fn names_are_unique_and_licence_is_bundled() {
        let mut names: Vec<_> = Icon::ALL.iter().map(|i| i.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Icon::ALL.len());
        assert!(LICENSE.contains("ISC License"));
        for i in Icon::ALL {
            assert!(i.svg().contains("<svg"));
        }
    }

    #[test]
    fn rasterise_is_deterministic_and_checks_size() {
        let a = rasterize(Icon::Mountain, 32, 3.0);
        let b = rasterize(Icon::Mountain, 32, 3.0);
        assert_eq!(
            a.as_ref().map(|i| i.pixels().to_vec()).ok(),
            b.map(|i| i.pixels().to_vec()).ok()
        );
        assert_eq!(
            rasterize(Icon::Plus, 0, 1.5).err(),
            Some(IconError::Size("plus", 0))
        );
        assert!(rasterize(Icon::Plus, MAX_PX + 1, 1.5).is_err());
        // A thicker stroke has more ink.
        let ink = |s: f32| -> u32 {
            rasterize(Icon::Plus, 16, s)
                .map(|i| i.pixels().iter().map(|p| u32::from(p.a())).sum())
                .unwrap_or(0)
        };
        assert!(ink(2.5) > ink(1.0));
    }

    #[test]
    fn texture_is_cached_per_size() {
        let ctx = Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let a = texture(ui.ctx(), Icon::Search, 16.0).map(|t| t.id());
            let b = texture(ui.ctx(), Icon::Search, 16.0).map(|t| t.id());
            let c = texture(ui.ctx(), Icon::Search, 12.0).map(|t| t.id());
            assert!(a.is_some());
            assert_eq!(a, b);
            assert_ne!(a, c);
            let r = show(ui, Icon::Pin, 16.0, Color32::WHITE);
            assert_eq!(r.rect.size(), Vec2::splat(16.0));
            paint(ui, r.rect, Icon::Pin, 12.0, Color32::RED);
        });
        out.textures_delta.clear();
    }
}
