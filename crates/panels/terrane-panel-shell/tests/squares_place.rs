//! Settings > Appearance > Calculation progress: the squares of a running preview in the graph
//! bar or in the status bar, in the real layout, drawn with K1's CPU renderer (no GPU).
//!
//! Set `TERRANE_PLACE_SHOTS=<folder>` to keep the pictures.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../../terrane-app-core/tests/common/gate_nodes.rs"]
mod gate_nodes;
#[path = "../../../terrane-ui-kit/tests/common/soft_render.rs"]
mod soft_render;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use egui::{Context, Event, PointerButton, RawInput, Rect, Vec2, ViewportId, pos2, vec2};
use egui_kittest::TestRenderer;
use gate_nodes::{OPEN, SERIAL};
use terrane_app_core::action::Action;
use terrane_app_core::core::{AppCore, shell_panels};
use terrane_app_core::ctx::{GpuHandles, HostInfo};
use terrane_app_core::layout::{Maximized, STATUS_BAR_H};
use terrane_app_core::panel::PanelId;
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_app_core::state::prefs::{Prefs, ProgressPlace};
use terrane_core::eval::threads::ThreadSetting;
use terrane_core::graph::PortRef;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_panel_graph::GraphPanel;
use terrane_panel_viewport::ViewportPanel;
use terrane_panel_viewport::options_bar::NAVIGATE_HINTS;
use terrane_ui_kit::hit::{HitEntry, HitRegistry};
use terrane_ui_kit::theme::{ThemeMode, tokens};

const WIDE: Vec2 = vec2(1600.0, 1000.0);
const NARROW: Vec2 = vec2(1440.0, 800.0);
/// The status bar has no free space at this width.
const SMALL: Vec2 = vec2(1000.0, 800.0);

struct App {
    core: AppCore,
    ctx: Context,
    renderer: soft_render::SoftRenderer,
    size: Vec2,
    scale: f32,
    frames: u32,
    nodes: usize,
    config: tempfile::TempDir,
    img: Option<image::RgbaImage>,
}

impl Drop for App {
    fn drop(&mut self) {
        OPEN.store(1_000_000, Ordering::SeqCst);
        self.core.app_mut().bridge.cancel();
    }
}

impl App {
    fn new(nodes: usize, place: ProgressPlace, mode: ThemeMode, size: Vec2, scale: f32) -> Self {
        OPEN.store(0, Ordering::SeqCst);
        let config = tempfile::tempdir().unwrap();
        let mut reg = Registry::new();
        gate_nodes::register(&mut reg);
        let shell = terrane_panel_sidebar::with_shell(shell_panels()).into_iter();
        let shell = shell.chain(terrane_panel_shell::panels());
        let panels = shell.map(|p| match p.id() {
            PanelId("viewport") => Box::new(ViewportPanel::new()) as _,
            PanelId("graph") => Box::new(GraphPanel::new()) as _,
            _ => p,
        });
        let state = AppState::new(Arc::new(reg))
            .with_config_dir(Some(config.path().join("config")))
            .with_autosave_dir(config.path().join("autosave"));
        let mut core = AppCore::new(panels.collect(), HostInfo::default()).with_state(state);
        let (g, ids) = gate_nodes::graph(nodes);
        let mut p = Project::new("Squares");
        p.graph = g;
        let app = core.app_mut();
        let start = terrane_panel_sidebar::about_start::PREF_AT_START;
        app.prefs.extra.insert(start.into(), false.into());
        app.prefs.ui.set_theme_mode(mode);
        app.prefs.ui.progress_place = place;
        app.prefs.perf.threads = ThreadSetting::Count(4);
        app.replace_document(Document::from_project(p, None));
        app.viewed = Some(PortRef::new(ids[nodes - 1], "height"));
        Self {
            core,
            ctx: Context::default(),
            renderer: soft_render::SoftRenderer::new(),
            size,
            scale,
            frames: 0,
            nodes,
            config,
            img: None,
        }
    }

    fn frame(&mut self, events: Vec<Event>, render: bool) {
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), self.size)),
            time: Some(f64::from(self.frames) / 60.0),
            events,
            ..Default::default()
        };
        let window = raw.viewports.get_mut(&ViewportId::ROOT);
        window.unwrap().native_pixels_per_point = Some(self.scale);
        let core = &mut self.core;
        let mut out = self.ctx.run_ui(raw, |ui| core.ui(ui, &GpuHandles::none()));
        self.renderer.handle_delta(&mut out.textures_delta.clone());
        out.textures_delta.clear();
        self.frames += 1;
        if render {
            self.img = Some(self.renderer.render(&self.ctx, &out).unwrap());
        }
    }

    fn hits(&self) -> Vec<HitEntry> {
        HitRegistry::frame(&self.ctx).entries().to_vec()
    }

    fn pane(&self, name: &str) -> Rect {
        let reg = HitRegistry::frame(&self.ctx);
        reg.pane(name).unwrap_or_else(|| panic!("{name}")).rect
    }

    /// The squares that this frame shows; never two of them.
    fn squares(&self) -> Option<HitEntry> {
        let end = format!(" of {} nodes", self.nodes);
        let hits = self.hits().into_iter();
        let all: Vec<_> = hits.filter(|e| e.label.ends_with(&end)).collect();
        assert!(all.len() <= 1, "one place only: {all:?}");
        all.into_iter().next()
    }

    /// Frames until `done` nodes are finished and the squares show it. Returns the entries of
    /// the last frame without squares.
    fn run(&mut self, done: usize) -> Vec<HitEntry> {
        let end = Instant::now() + Duration::from_secs(30);
        let (mut before, mut opened) = (Vec::new(), false);
        loop {
            self.frame(Vec::new(), false);
            let label = self.squares().map(|s| s.label).unwrap_or_default();
            if label.is_empty() {
                before = self.hits();
            } else if !opened && self.frames > 6 && label.starts_with("0 of") {
                OPEN.store(done as i64, Ordering::SeqCst);
                opened = true;
            } else if label.starts_with(&format!("{done} of")) && self.frames > 6 {
                break;
            }
            assert!(Instant::now() < end, "no squares: {label:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
        // every running node begins
        std::thread::sleep(Duration::from_millis(60));
        self.frames += 54; // the light end of the pulse
        self.frame(Vec::new(), true);
        before
    }

    fn save(&self, name: &str) {
        if let Ok(dir) = std::env::var("TERRANE_PLACE_SHOTS") {
            let file = std::path::Path::new(&dir).join(format!("{name}.png"));
            self.img.as_ref().unwrap().save(file).unwrap();
        }
    }

    fn choose(&mut self, segment: &str) {
        let reg = HitRegistry::frame(&self.ctx);
        let all = reg.all_by_label(segment);
        let e = all.iter().find(|e| e.role.name() == "segment");
        let pos = e.unwrap_or_else(|| panic!("{segment}")).rect.center();
        self.frame(vec![Event::PointerMoved(pos)], false);
        for pressed in [true, false] {
            let press = Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            self.frame(vec![press], false);
        }
        // the frame after the click has the new prefs
        self.frame(Vec::new(), false);
    }

    /// The place of the squares with the pointer over each pane: the same for all of them.
    fn place_with_the_pointer_anywhere(&mut self) -> (String, Rect) {
        let mut all = Vec::new();
        for pane in ["editor", "viewport", "sidebar", "inspector", "editor"] {
            let reg = HitRegistry::frame(&self.ctx);
            let Some(rect) = reg.pane(pane).map(|e| e.rect) else {
                continue;
            };
            let at = Event::PointerMoved(rect.center());
            self.frame(vec![at], false);
            self.frame(Vec::new(), false);
            self.frame(Vec::new(), false);
            let s = self.squares();
            let s = s.unwrap_or_else(|| panic!("none over {pane}"));
            all.push((self.place(), s.rect));
        }
        assert!(
            all.windows(2).all(|w| w[0] == w[1]),
            "{:?} {all:?}",
            self.size
        );
        all.remove(0)
    }

    fn place(&self) -> String {
        let s = self.squares().expect("squares");
        let pane = s.pane.clone().unwrap();
        assert!(self.pane(&pane).contains_rect(s.rect), "{pane} {s:?}");
        pane
    }
}

/// The squares are in the free part of the status bar: nothing else moves or is under them.
fn in_status(name: &str, nodes: usize, done: usize, mode: ThemeMode, size: Vec2, scale: f32) {
    let mut a = App::new(nodes, ProgressPlace::StatusBar, mode, size, scale);
    let before = a.run(done);
    a.save(name);
    assert_eq!(a.place(), "statusbar", "{name}");
    let bar = a.pane("statusbar");
    assert!((bar.height() - STATUS_BAR_H).abs() < 0.01, "{bar:?}");
    let r = a.squares().unwrap().rect;
    let others = |v: &[HitEntry]| -> Vec<(String, Rect)> {
        let v = v.iter().filter(|e| bar.contains(e.center()));
        // the bar hides the mouse help while it has the squares
        let help = |e: &HitEntry| e.label == NAVIGATE_HINTS;
        v.filter(|e| !e.label.ends_with(" nodes") && e.role.name() != "pane" && !help(e))
            .map(|e| (e.label.clone(), e.rect))
            .collect()
    };
    let help = |v: &[HitEntry]| v.iter().any(|e| e.label == NAVIGATE_HINTS);
    assert!(
        !help(&a.hits()),
        "{name}: the squares have the place of the mouse help"
    );
    let with = others(&a.hits());
    assert!(with.iter().any(|(l, _)| l == "Issues"), "{with:?}");
    // the size of the cache in the first text changes; the squares themselves move nothing
    let before = others(&before);
    assert_eq!(with.len(), before.len(), "{name}");
    for ((label, r), (old, o)) in with.iter().zip(&before) {
        assert_eq!((label, r.y_range()), (old, o.y_range()), "{name}");
        assert!((r.right() - o.right()).abs() < 12.0, "{name}: {label}");
    }
    for (label, other) in &with {
        assert!(!other.intersects(r), "{name}: {label} {other:?} {r:?}");
    }
    // the tool and the keys are not in the registry: the space around the squares is empty
    let fill = tokens(&a.ctx).window;
    let img = a.img.as_ref().unwrap();
    for x in [2.0, 5.0, 8.0]
        .map(|d| [r.left() - d, r.right() + d])
        .concat()
    {
        for y in 3..STATUS_BAR_H as u32 - 3 {
            let y = bar.top() + y as f32 + 0.5;
            let p = img.get_pixel((x * scale) as u32, (y * scale) as u32).0;
            assert_eq!(p, fill.to_array(), "{name}: {x} {y}");
        }
    }
}

#[test]
fn the_status_bar_shows_the_squares_between_its_texts_and_its_keys() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for (mode, theme) in [(ThemeMode::Dark, "dark"), (ThemeMode::Light, "light")] {
        for (size, wide) in [(WIDE, "wide"), (NARROW, "narrow")] {
            for (nodes, done) in [(11, 4), (131, 52)] {
                let name = format!("status-{theme}-{nodes}-{wide}");
                in_status(&name, nodes, done, mode, size, 1.0);
            }
        }
    }
    for nodes in [1, 200] {
        let name = format!("status-dark-{nodes}-wide");
        in_status(&name, nodes, nodes / 3, ThemeMode::Dark, WIDE, 1.0);
    }
    for (scale, percent) in [(1.25, 125), (1.5, 150)] {
        let name = format!("status-dark-131-scale-{percent}");
        in_status(&name, 131, 52, ThemeMode::Dark, WIDE, scale);
    }
}

#[test]
fn the_status_bar_does_not_need_the_graph_and_a_narrow_one_leaves_the_squares_to_the_view() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let status = ProgressPlace::StatusBar;
    let mut a = App::new(131, status, ThemeMode::Dark, WIDE, 1.0);
    a.core.app_mut().ui.layout.graph_visible = false;
    a.run(52);
    assert_eq!(a.place(), "statusbar");
    a.save("status-dark-131-graph-closed");
    a.core.app_mut().ui.layout.graph_visible = true;
    for pane in [Maximized::Graph, Maximized::Viewport] {
        a.core.app_mut().ui.layout.maximized = Some(pane);
        a.frame(Vec::new(), false);
        a.frame(Vec::new(), false);
        assert_eq!(a.place(), "statusbar", "{pane:?}");
    }
    drop(a);
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let mut a = App::new(131, status, mode, SMALL, 1.0);
        a.run(52);
        assert_eq!(a.place(), "viewport");
        let dark = mode == ThemeMode::Dark;
        a.save(if dark {
            "view-dark-131-small"
        } else {
            "view-light-131-small"
        });
    }
}

#[test]
fn the_setting_moves_the_squares_while_the_preview_calculates() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for (mode, theme) in [(ThemeMode::Dark, "dark"), (ThemeMode::Light, "light")] {
        let mut a = App::new(131, ProgressPlace::default(), mode, WIDE, 1.0);
        a.run(52);
        assert_eq!(a.place(), "editor", "the default");
        a.core.app_mut().queue(Action::Settings);
        for _ in 0..3 {
            a.frame(Vec::new(), false);
        }
        assert_eq!(a.place(), "editor");
        a.choose("Status bar");
        assert_eq!(
            a.core.app().prefs.ui.progress_place,
            ProgressPlace::StatusBar
        );
        assert_eq!(a.place(), "statusbar");
        let s = a.squares().unwrap();
        assert_eq!(s.label, "52 of 131 nodes", "the count goes on");
        for _ in 0..20 {
            a.frame(Vec::new(), false);
        }
        a.frame(Vec::new(), true);
        a.save(&format!("settings-{theme}-status-bar"));
        // saved on another thread
        let dir = a.config.path().join("config");
        let end = Instant::now() + Duration::from_secs(10);
        while Prefs::load(&dir).0.ui.progress_place != ProgressPlace::StatusBar {
            assert!(Instant::now() < end, "not saved");
            a.frame(Vec::new(), false);
            std::thread::sleep(Duration::from_millis(5));
        }
        a.choose("Graph bar");
        assert_eq!(a.place(), "editor");
    }
}

#[test]
fn the_pointer_does_not_move_the_squares_and_a_maximised_graph_has_them_too() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (status, graph) = (ProgressPlace::StatusBar, ProgressPlace::GraphBar);
    // the window, the setting, the place in the normal layout
    for (w, place, normal) in [
        (1100.0, graph, "viewport"),
        (1100.0, status, "viewport"),
        (1280.0, status, "viewport"),
        (1360.0, status, "viewport"),
        (1440.0, status, "statusbar"),
        (1600.0, status, "statusbar"),
    ] {
        for nodes in [11, 131] {
            let mut a = App::new(nodes, place, ThemeMode::Dark, vec2(w, 800.0), 1.0);
            a.run(4);
            let name = format!("{w} {place:?} {nodes}");
            assert_eq!(a.place_with_the_pointer_anywhere().0, normal, "{name}");
            // the 3D view is hidden: the squares are in a bar, else over the graph
            a.core.app_mut().ui.layout.maximized = Some(Maximized::Graph);
            a.frame(Vec::new(), false);
            a.frame(Vec::new(), true);
            let (pane, rect) = a.place_with_the_pointer_anywhere();
            let max = if normal == "viewport" {
                "editor"
            } else {
                normal
            };
            assert_eq!(pane, max, "{name}");
            let under_header = rect.top() > a.pane("editor").top() + 40.0;
            assert_eq!(
                pane == "editor" && under_header,
                w < 1200.0,
                "{name}: {rect:?}"
            );
            if place == status && nodes == 131 && w < 1300.0 {
                a.save(&format!("graph-maximised-dark-131-{w}"));
            }
        }
    }
}
