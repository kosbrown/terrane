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
        Some(&toast::ToastEvent::Action(build))
    );
    assert!(h.state().toasts.is_empty());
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
