//! The squares of a running preview in the real layout: in the bar with the Graph and Stack
//! tabs, else over the 3D view, drawn with K1's CPU renderer (no GPU).
//!
//! Set `TERRANE_SQUARES_SHOTS=<folder>` to keep the pictures.

mod common;

#[path = "../../../terrane-app-core/tests/common/gate_nodes.rs"]
mod gate_nodes;
#[path = "../../../terrane-ui-kit/tests/common/soft_render.rs"]
mod soft_render;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use egui::{Color32, Context, RawInput, Rect, ViewportId, pos2, vec2};
use egui_kittest::TestRenderer;
use gate_nodes::{OPEN, SERIAL};
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::{GpuHandles, HostInfo};
use terrane_app_core::panel::PanelId;
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_core::eval::threads::ThreadSetting;
use terrane_core::graph::PortRef;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_panel_viewport::ViewportPanel;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::{ThemeMode, ThemeSettings};
use terrane_ui_kit::tokens::{Tokens, mix};

struct Case {
    name: &'static str,
    nodes: usize,
    done: usize,
    size: egui::Vec2,
    scale: f32,
    mode: ThemeMode,
    graph: bool,
    /// The part of the window height that the graph takes.
    frac: Option<f32>,
    stack: bool,
}

const WIDE: egui::Vec2 = vec2(1600.0, 1000.0);
const NARROW: egui::Vec2 = vec2(1360.0, 800.0);
/// The smallest window.
const LEAST: egui::Vec2 = vec2(1100.0, 700.0);
/// The bar has no free space at this width.
const SMALL: egui::Vec2 = vec2(1000.0, 800.0);

impl Case {
    const fn new(name: &'static str, nodes: usize, done: usize) -> Self {
        Self {
            name,
            nodes,
            done,
            size: WIDE,
            scale: 1.0,
            mode: ThemeMode::Dark,
            graph: true,
            frac: None,
            stack: false,
        }
    }
}

struct Seen {
    img: image::RgbaImage,
    scale: f32,
    /// The entries before the squares came, and with them.
    before: Vec<HitEntry>,
    with: Vec<HitEntry>,
    label: String,
}

impl Seen {
    fn squares(&self) -> &HitEntry {
        let all: Vec<_> = self.with.iter().filter(|e| e.label == self.label).collect();
        assert_eq!(all.len(), 1, "one place only");
        all[0]
    }
    fn px(&self, x: f32, y: f32) -> Color32 {
        let at = |v: f32| (v * self.scale) as u32;
        let p = self.img.get_pixel(at(x), at(y)).0;
        Color32::from_rgb(p[0], p[1], p[2])
    }
}

/// Run the app until the squares of `c` are there.
fn run(c: &Case) -> Seen {
    OPEN.store(0, Ordering::SeqCst);
    let dir = tempfile::tempdir().expect("temp dir");
    let mut reg = Registry::new();
    gate_nodes::register(&mut reg);
    let panels = common::panels()
        .into_iter()
        .map(|p| match p.id() {
            PanelId("viewport") => Box::new(ViewportPanel::new()) as _,
            _ => p,
        })
        .collect();
    let state = AppState::new(std::sync::Arc::new(reg))
        .with_config_dir(Some(dir.path().join("config")))
        .with_autosave_dir(dir.path().join("autosave"));
    let mut core = AppCore::new(panels, HostInfo::default()).with_state(state);
    core.set_theme(ThemeSettings {
        mode: c.mode,
        ..ThemeSettings::default()
    });
    let (g, ids) = gate_nodes::graph(c.nodes);
    let mut p = Project::new("Squares");
    p.graph = g;
    let app = core.app_mut();
    app.replace_document(Document::from_project(p, None));
    app.viewed = Some(PortRef::new(ids[c.nodes - 1], "height"));
    app.ui.layout.graph_visible = c.graph;
    app.ui.layout.graph_frac = c.frac;
    app.prefs.perf.threads = ThreadSetting::Count(4);
    let ctx = Context::default();
    let gpu = GpuHandles::none();
    let mut r = soft_render::SoftRenderer::new();
    let label = format!("{} of {} nodes", c.done, c.nodes);
    let (end, mut before, mut clicked) = (Instant::now() + Duration::from_secs(30), None, false);
    let (mut f, mut opened) = (0, false);
    let input = |time: f64| {
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), c.size)),
            time: Some(time),
            ..Default::default()
        };
        if let Some(v) = raw.viewports.get_mut(&ViewportId::ROOT) {
            v.native_pixels_per_point = Some(c.scale);
        }
        raw
    };
    loop {
        let mut raw = input(f64::from(f) / 60.0);
        if c.stack && f == 3 {
            let tab = HitRegistry::frame(&ctx)
                .by_label("Stack")
                .expect("tab")
                .rect;
            for pressed in [true, false] {
                raw.events.push(egui::Event::PointerButton {
                    pos: tab.center(),
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            clicked = true;
        }
        let mut out = ctx.run_ui(raw, |ui| core.ui(ui, &gpu));
        r.handle_delta(&mut out.textures_delta.clone());
        out.textures_delta.clear();
        f += 1;
        let hits = HitRegistry::frame(&ctx).entries().to_vec();
        // the nodes run when the last request of the start is there
        let empty = format!("0 of {} nodes", c.nodes);
        if !opened && f > 6 && hits.iter().any(|e| e.label == empty) {
            OPEN.store(c.done as i64, Ordering::SeqCst);
            opened = true;
        }
        let shown = hits
            .iter()
            .any(|e| e.label.ends_with(" nodes") && e.label.contains(" of "));
        if !shown && f > 6 {
            before = Some(hits.clone());
        } else if hits.iter().any(|e| e.label == label) && f > 6 {
            // two more frames: every running node began
            if clicked || !c.stack {
                std::thread::sleep(Duration::from_millis(60));
                // the light end of the pulse
                let raw = input(f64::from(f) / 60.0 + 0.9);
                let mut out = ctx.run_ui(raw, |ui| core.ui(ui, &gpu));
                r.handle_delta(&mut out.textures_delta.clone());
                out.textures_delta.clear();
                let img = r.render(&ctx, &out).expect("renders");
                if let Ok(dir) = std::env::var("TERRANE_SQUARES_SHOTS") {
                    let file = std::path::Path::new(&dir).join(format!("{}.png", c.name));
                    img.save(file).expect("png written");
                }
                let with = HitRegistry::frame(&ctx).entries().to_vec();
                OPEN.store(1_000_000, Ordering::SeqCst);
                core.app_mut().bridge.cancel();
                return Seen {
                    img,
                    scale: c.scale,
                    before: before.unwrap_or_default(),
                    with,
                    label,
                };
            }
        }
        let labels: Vec<&String> = hits.iter().map(|e| &e.label).collect();
        let b = &mut core.app_mut().bridge;
        let state = format!("{b:?}");
        let now = b.node_squares(Instant::now(), true);
        assert!(
            Instant::now() < end,
            "{}: no squares: {labels:?} {state} {now:?}",
            c.name
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The first square has the line and the darker fill of the landform colour, with crisp edges.
fn first_square_is_flat(s: &Seen, t: &Tokens, side: f32) {
    let r = s.squares().rect;
    let c = t.category_color(terrane_ui_kit::tokens::Category::Landform);
    let one = 1.0 / s.scale;
    // the words can be higher than one row of squares
    let top = (0..40)
        .map(|k| r.top() + k as f32 * one + one / 2.0)
        .find(|y| s.px(r.left() + one / 2.0, *y) == c)
        .expect("the line of the first square");
    assert_eq!(s.px(r.left() + side / 2.0, top), c, "the line");
    for (dx, dy) in [(0.5, 0.5), (0.3, 0.3)] {
        let fill = s.px(r.left() + side * dx, top + side * dy);
        assert_eq!(fill, mix(c, Color32::BLACK, 0.3), "one flat fill");
    }
    assert_eq!(s.px(r.left() - one / 2.0, top), t.panel, "a crisp edge");
}

fn in_bar(c: &Case, side: f32, t: &Tokens) {
    let s = run(c);
    let r = s.squares().rect;
    let editor = s
        .with
        .iter()
        .find(|e| e.role == HitRole::Pane && e.label == "editor");
    assert!(editor.expect("editor").rect.contains_rect(r), "{}", c.name);
    // every other item of the bar is where it was, and none is under the squares
    let bar = |v: &[HitEntry]| -> Vec<(String, Rect)> {
        v.iter()
            .filter(|e| e.role != HitRole::Pane && e.label != s.label)
            .filter(|e| e.rect.y_range().intersects(r.y_range()))
            .filter(|e| editor.expect("editor").rect.contains_rect(e.rect))
            .map(|e| (e.label.clone(), e.rect))
            .collect()
    };
    let with = bar(&s.with);
    assert!(with.iter().any(|(l, _)| l == "Stack"));
    assert_eq!(with, bar(&s.before), "{}: the bar does not move", c.name);
    for (label, other) in &with {
        assert!(!other.intersects(r), "{}: {label} {other:?} {r:?}", c.name);
    }
    first_square_is_flat(&s, t, side);
}

#[test]
fn the_squares_are_in_the_bar_of_the_graph_and_the_stack() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (dark, light) = (Tokens::dark(), Tokens::light());
    in_bar(&Case::new("dark-131-wide", 131, 52), 7.0, &dark);
    in_bar(&Case::new("dark-11-wide", 11, 4), 12.0, &dark);
    let narrow = Case {
        size: NARROW,
        ..Case::new("dark-131-narrow", 131, 52)
    };
    in_bar(&narrow, 5.0, &dark);
    let narrow = Case {
        size: NARROW,
        ..Case::new("dark-11-narrow", 11, 4)
    };
    in_bar(&narrow, 8.0, &dark);
    let l = Case {
        mode: ThemeMode::Light,
        ..Case::new("light-131-wide", 131, 52)
    };
    in_bar(&l, 7.0, &light);
    let l = Case {
        mode: ThemeMode::Light,
        ..Case::new("light-11-wide", 11, 4)
    };
    in_bar(&l, 12.0, &light);
    let s = Case {
        stack: true,
        ..Case::new("dark-131-stack", 131, 52)
    };
    in_bar(&s, 7.0, &dark);
    for (name, scale) in [("dark-131-scale-125", 1.25), ("dark-131-scale-150", 1.5)] {
        let c = Case {
            scale,
            ..Case::new(name, 131, 52)
        };
        in_bar(&c, 7.0, &dark);
    }
}

#[test]
fn without_the_graph_the_squares_are_over_the_view() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let view = |name, nodes, done| Case {
        graph: false,
        ..Case::new(name, nodes, done)
    };
    for c in [
        view("dark-131-view", 131, 52),
        view("dark-11-view", 11, 4),
        Case {
            mode: ThemeMode::Light,
            ..view("light-131-view", 131, 52)
        },
        // the graph is there, but there is no space in its bar
        Case {
            size: SMALL,
            ..Case::new("dark-131-full-bar", 131, 52)
        },
        // the 3D view is as low as it can be: the plate reaches the height of the gizmo
        Case {
            size: LEAST,
            frac: Some(0.6),
            ..Case::new("dark-131-low-view", 131, 52)
        },
    ] {
        let s = run(&c);
        let e = s.squares();
        assert_eq!(e.pane.as_deref(), Some("viewport"));
        let view = s
            .with
            .iter()
            .find(|e| e.role == HitRole::Pane && e.label == "viewport");
        let view = view.expect("viewport").rect;
        assert!(view.contains_rect(e.rect));
        // above the captions (they end 10 pt above the edge) and centred
        assert!(e.rect.bottom() <= view.bottom() - 40.0);
        for other in ["N", "NW", "W", "SW", "S", "Top"] {
            let part = s.with.iter().find(|e| e.label == other).expect(other);
            assert!(!part.rect.intersects(e.rect), "{}: {other}", c.name);
        }
        if c.frac.is_none() {
            assert!((e.rect.center().x - view.center().x).abs() <= 1.0);
        }
        assert!(e.rect.height() <= view.height() / 4.0);
    }
}
