//! Widget tests outside the gallery (K1): toasts' buttons and events, the open-state queries of
//! popovers and context menus, small helpers.

mod common;

use common::soft_render::SoftRenderer;
use egui::Key;
use egui_kittest::Harness;
use terrane_ui_kit::hit::{HitRegistry, HitRole};
use terrane_ui_kit::theme::Theme;
use terrane_ui_kit::theme::controls::{self, Button};
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::{context_menu, popover, toast, tooltip};

#[derive(Default)]
struct State {
    toasts: toast::Toasts,
    events: Vec<toast::ToastEvent>,
    popover_open: bool,
    menu_open: bool,
    row_width: f32,
}

fn harness() -> Harness<'static, State> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(640.0, 400.0))
        .renderer(SoftRenderer::new())
        .with_context_setup(|ctx| Theme::dark().apply(ctx))
        .build_ui_state(
            |ui, s: &mut State| {
                let a = ui.add(Button::new("Anchor"));
                let _ = popover::popover(&a, "Pop", 200.0, |ui| {
                    tooltip::tooltip_ui(ui, "Inside", Some("Ctrl K"));
                });
                s.popover_open = popover::is_open(&a);
                let m = ui.add(Button::new("Menu owner"));
                let _ = context_menu::context_menu(ui, &m, |menu| {
                    let mut v = true;
                    menu.toggle("Snap", &mut v);
                    menu.disabled("Unavailable", None);
                    let _ = menu.ui();
                });
                s.menu_open = context_menu::is_open(ui, &m);
                let r = controls::ltr_row(ui, egui::vec2(120.0, 26.0), |ui| {
                    controls::label(ui, "Row");
                });
                s.row_width = r.response.rect.width();
                let ev = s.toasts.show(ui.ctx(), 36.0);
                s.events.extend(ev);
            },
            State::default(),
        );
    h.run_ok();
    h
}

fn focus(h: &mut Harness<'_, State>, label: &str) {
    let id = HitRegistry::frame(&h.ctx)
        .entries()
        .iter()
        .rev()
        .find(|e| e.label == label && e.role.is_interactive())
        .map(|e| e.id)
        .unwrap_or_else(|| panic!("{label}"));
    h.ctx.memory_mut(|m| m.request_focus(id));
    h.run_ok();
}

#[test]
fn toast_close_and_action_events() {
    let mut h = harness();
    let saved = h.state_mut().toasts.push(Status::Ok, "Saved");
    let build =
        h.state_mut()
            .toasts
            .push_full(Status::Info, "Build done", Some("Show".into()), None);
    h.run_ok();
    let r = HitRegistry::frame(&h.ctx);
    assert_eq!(r.by_role(HitRole::Toast).len(), 2);
    focus(&mut h, "Close Saved");
    h.key_press(Key::Enter);
    h.run_ok();
    assert_eq!(h.state().events, vec![toast::ToastEvent::Closed(saved)]);
    focus(&mut h, "Show");
    h.key_press(Key::Space);
    h.run_ok();
    assert_eq!(
        h.state().events.last(),
        Some(&toast::ToastEvent::Action(build, 0))
    );
    assert!(h.state().toasts.is_empty());
}

/// The keyboard focus stays with its toast: it does not pass to a toast that takes the place.
#[test]
fn the_focus_does_not_move_to_another_toast() {
    let mut h = harness();
    let info = Status::Info;
    let button = |s: &str| Some(s.to_string());
    let toasts = &mut h.state_mut().toasts;
    let offer = toasts.push_full(info, "Offer", button("Update"), None);
    h.run_ok();
    focus(&mut h, "Update");
    let had = h.ctx.memory(|m| m.focused());
    // a new toast is drawn above it
    let other = h
        .state_mut()
        .toasts
        .push_full(info, "Other", button("Show"), None);
    h.run_ok();
    assert_eq!(h.ctx.memory(|m| m.focused()), had);
    let r = HitRegistry::frame(&h.ctx);
    assert_eq!(r.by_label("Update").map(|e| e.id), had);
    // another toast replaces it
    h.state_mut().toasts.dismiss(other);
    h.state_mut().toasts.dismiss(offer);
    h.state_mut()
        .toasts
        .push_full(info, "Download", button("Cancel"), None);
    h.run_ok();
    h.key_press(Key::Enter);
    h.run_ok();
    assert!(h.state().events.is_empty(), "{:?}", h.state().events);
}

#[test]
fn toast_expires_with_time() {
    let mut h = harness();
    let id = h.state_mut().toasts.push(Status::Warning, "Low disk");
    h.run_ok();
    // Advance the input clock past the toast's life.
    for _ in 0..8 {
        h.input_mut().time = Some(h.input().time.unwrap_or(0.0) + 1.0);
        h.step();
    }
    assert!(
        h.state().events.contains(&toast::ToastEvent::Expired(id)),
        "{:?}",
        h.state().events
    );
}

#[test]
fn open_state_queries() {
    let mut h = harness();
    assert!(!h.state().popover_open && !h.state().menu_open);
    focus(&mut h, "Anchor");
    h.key_press(Key::Enter);
    h.run_ok();
    assert!(h.state().popover_open);
    assert!(HitRegistry::frame(&h.ctx).by_label("Pop").is_some());
    h.key_press(Key::Escape);
    h.run_ok();
    assert!(!h.state().popover_open);
    focus(&mut h, "Menu owner");
    h.key_press(Key::Menu);
    h.run_ok();
    h.run_ok();
    assert!(h.state().menu_open);
    let r = HitRegistry::frame(&h.ctx);
    assert_eq!(r.by_label("Snap").and_then(|e| e.selected), Some(true));
    assert_eq!(r.by_label("Unavailable").map(|e| e.enabled), Some(false));
    h.key_press(Key::Escape);
    h.run_ok();
    assert!(!h.state().menu_open);
    // The row reports the width its content used, at most the size asked for.
    assert!(h.state().row_width > 0.0 && h.state().row_width <= 120.0);
}

#[test]
fn tooltip_text_and_keyboard_focus() {
    assert_eq!(tooltip::tooltip_text("Pin", Some("Ctrl P")), "Pin  Ctrl P");
    let mut h = Harness::builder()
        .with_size(egui::vec2(300.0, 200.0))
        .renderer(SoftRenderer::new())
        .with_context_setup(|ctx| Theme::dark().apply(ctx))
        .build_ui(|ui| {
            let r = ui.add(Button::new("Save"));
            let _ = tooltip::tooltip(r, "Save the project", Some("Ctrl S"));
        });
    h.run_ok();
    assert!(
        HitRegistry::frame(&h.ctx)
            .by_label("Save the project")
            .is_none()
    );
    let id = HitRegistry::frame(&h.ctx).by_label("Save").map(|e| e.id);
    if let Some(id) = id {
        h.ctx.memory_mut(|m| m.request_focus(id));
    }
    h.run_ok();
    h.run_ok();
    assert!(
        HitRegistry::frame(&h.ctx)
            .by_label("Save the project")
            .is_some()
    );
}

/// A dropdown that also has a context menu (every parameter row of the inspector): a primary
/// click opens the list (egui's context menu used to close it again in the same pass, under the
/// same popup id), picking an option changes the value, and a secondary click opens the context
/// menu instead of the list.
#[test]
fn dropdown_with_a_context_menu_opens_on_click() {
    use terrane_ui_kit::widgets::popup_menu::PopupMenu;
    struct S {
        sel: usize,
        rect: egui::Rect,
        menu_open: bool,
        picked: Option<String>,
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(400.0, 300.0))
        .renderer(SoftRenderer::new())
        .with_context_setup(|ctx| Theme::dark().apply(ctx))
        .build_ui_state(
            |ui, s: &mut S| {
                let opts = ["Grow", "Shrink", "Open"];
                let r = ui.add(PopupMenu::new("Operation", &mut s.sel, &opts).width(160.0));
                s.rect = r.rect;
                if let Some(p) = context_menu::context_menu(ui, &r, |m| {
                    let _ = m.item("Reset", None);
                }) {
                    s.picked = Some(p);
                }
                s.menu_open = context_menu::is_open(ui, &r);
            },
            S {
                sel: 0,
                rect: egui::Rect::NOTHING,
                menu_open: false,
                picked: None,
            },
        );
    h.run_ok();
    let click = |h: &mut Harness<'_, S>, pos: egui::Pos2, button: egui::PointerButton| {
        h.input_mut().events.push(egui::Event::PointerMoved(pos));
        h.run_ok();
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            h.run_ok();
        }
    };
    let at = h.state().rect.center();
    click(&mut h, at, egui::PointerButton::Primary);
    let shrink = HitRegistry::frame(&h.ctx)
        .entries()
        .iter()
        .find(|e| e.label == "Shrink" && e.role == HitRole::MenuItem)
        .map(|e| e.rect.center());
    let shrink = shrink.expect("the list is open after a primary click");
    assert!(!h.state().menu_open, "the context menu stays closed");
    click(&mut h, shrink, egui::PointerButton::Primary);
    assert_eq!(h.state().sel, 1, "Shrink is picked");
    // a secondary click opens the context menu, not the list
    click(&mut h, at, egui::PointerButton::Secondary);
    assert!(h.state().menu_open, "the context menu opens");
    let r = HitRegistry::frame(&h.ctx);
    assert!(r.by_label("Reset").is_some());
    assert!(
        !r.entries()
            .iter()
            .any(|e| e.label == "Grow" && e.role == HitRole::MenuItem),
        "the list stays closed"
    );
    assert_eq!(h.state().picked, None);
}

/// A slider whose start means Auto names it in the field ("Auto (7.5 GiB)", not "0.00 GiB")
/// for scripts and screen readers, and shows the number with its unit once moved off the start.
#[test]
fn slider_field_names_its_start_value() {
    use egui_kittest::kittest::Queryable;
    use terrane_ui_kit::widgets::slider_field::SliderField;

    let mut h = Harness::builder()
        .with_size(egui::vec2(360.0, 120.0))
        .renderer(SoftRenderer::new())
        .with_context_setup(|ctx| Theme::dark().apply(ctx))
        .build_ui_state(
            |ui, gib: &mut f64| {
                ui.add(
                    SliderField::new("Memory budget", gib, 0.0..=8.0)
                        .step(0.25)
                        .suffix(" GiB")
                        .start_text("Auto (7.5 GiB)"),
                );
            },
            0.0,
        );
    h.run_ok();
    let value = |h: &Harness<'_, f64>, label: &str| {
        HitRegistry::frame(&h.ctx)
            .by_label(label)
            .and_then(|e| e.value.clone())
    };
    assert_eq!(
        value(&h, "Memory budget").as_deref(),
        Some("Auto (7.5 GiB)")
    );
    assert_eq!(
        value(&h, "Memory budget value").as_deref(),
        Some("Auto (7.5 GiB)")
    );
    let shown = |h: &Harness<'_, f64>| h.get_by_label("Memory budget value").value();
    assert_eq!(shown(&h).as_deref(), Some("Auto (7.5 GiB)"), "AccessKit");
    *h.state_mut() = 2.5;
    h.run_ok();
    assert_eq!(value(&h, "Memory budget value").as_deref(), Some("2.50"));
    assert_eq!(shown(&h).as_deref(), Some("2.50 GiB"));
}

/// A list with more rows than the window has room for (owner's report of 2026-12-30: the
/// palettes of Palette Map): it stays inside the window and opens at the current option; the
/// mouse wheel and the arrow keys reach every option.
#[test]
fn a_list_taller_than_the_window_scrolls_to_every_option() {
    use terrane_ui_kit::widgets::popup_menu::PopupMenu;
    // the first palettes of the app
    const NAMES: [&str; 44] = [
        "None",
        "Alpine dawn",
        "Highland summer",
        "Northern pines",
        "Lichen plateau",
        "Blue ice valley",
        "Dune noon",
        "Gravel plain",
        "Dry season grass",
        "Wind steppe",
        "Olive hills",
        "Canopy deep",
        "Cinder cone",
        "Striped hills",
        "White pan",
        "Shore grass",
        "Reed bed",
        "Heather moor",
        "Canyon walls",
        "Limestone towers",
        "Mesa sunset",
        "Yellow earth",
        "Frost desert",
        "Cloud canopy",
        "Maple slopes",
        "Granite coast",
        "Black sand isle",
        "Ochre outback",
        "Pine and granite",
        "Spring valley",
        "Late snow",
        "Atlas classic",
        "Atlas muted",
        "Relief green",
        "Bathymetric deep",
        "Shelf and land",
        "Sepia survey",
        "Blueprint",
        "Contour paper",
        "Pastel relief",
        "Dusk relief",
        "Moor survey",
        "Night chart",
        "Lowland emphasis",
    ];
    const WINDOW: egui::Vec2 = egui::vec2(360.0, 420.0);
    struct S {
        sel: usize,
    }
    let state = S { sel: 20 };
    let mut h = Harness::builder()
        .with_size(WINDOW)
        .renderer(SoftRenderer::new())
        .with_context_setup(|ctx| Theme::dark().apply(ctx))
        .build_ui_state(
            |ui, s: &mut S| {
                ui.add_space(120.0);
                ui.add(PopupMenu::new("Palette", &mut s.sel, &NAMES).width(200.0));
            },
            state,
        );
    h.run_ok();
    let button = |h: &Harness<'_, S>| {
        HitRegistry::frame(&h.ctx)
            .by_label("Palette")
            .map(|e| e.rect)
            .expect("the button")
    };
    // the rows of the list inside the window and below the button
    let row = |h: &Harness<'_, S>, i: usize| {
        let list = egui::Rect::from_min_max(egui::pos2(0.0, button(h).bottom()), WINDOW.to_pos2());
        HitRegistry::frame(&h.ctx)
            .by_label(NAMES[i])
            .map(|e| e.rect)
            .filter(|r| list.contains_rect(*r))
    };
    let click = |h: &mut Harness<'_, S>, pos: egui::Pos2| {
        h.input_mut().events.push(egui::Event::PointerMoved(pos));
        h.run_ok();
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            h.run_ok();
        }
    };
    let at = button(&h).center();
    click(&mut h, at);
    assert!(
        row(&h, 20).is_some(),
        "the list opens at the current option"
    );
    assert!(row(&h, 0).is_none() && row(&h, 43).is_none());

    // the keyboard: the focused row stays in view
    for i in 21..=32 {
        h.key_press(Key::ArrowDown);
        h.run_ok();
        assert!(row(&h, i).is_some(), "row {i} is in view");
    }

    // the mouse wheel: to the last row, then pick it
    let over = row(&h, 32).expect("in view").center();
    h.input_mut().events.push(egui::Event::PointerMoved(over));
    for _ in 0..12 {
        h.input_mut().events.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -200.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_ok();
    }
    let last = row(&h, 43).expect("the wheel reaches the last row");
    if let Ok(path) = std::env::var("LIST_PICTURE") {
        h.render().expect("picture").save(path).expect("saved");
    }
    click(&mut h, last.center());
    assert_eq!(h.state().sel, 43);
}
