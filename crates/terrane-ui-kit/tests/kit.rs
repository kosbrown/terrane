//! Kit tests (K1): snapshots of the gallery in both themes (CPU renderer, no GPU), pixel checks
//! against the dark tokens of `docs/mockup/theme.css`, the 24 x 24 rule, HitRegistry coverage,
//! AccessKit labels and keyboard operation of every widget.

mod common;

use common::gallery::{GalleryState, gallery};
use common::soft_render::SoftRenderer;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::Theme;
use terrane_ui_kit::tokens::{Status, Tokens, to_hex};

const W: f32 = 1280.0;
const H: f32 = 800.0;

fn harness(theme: Theme) -> Harness<'static, GalleryState> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(W, H))
        .with_pixels_per_point(1.0)
        .renderer(SoftRenderer::new())
        .with_context_setup(move |ctx| theme.apply(ctx))
        .build_ui_state(
            |ui, s: &mut GalleryState| {
                // Each run has the same number of frames: the endless bar moves with the time.
                ui.ctx().request_repaint();
                gallery(ui, s);
            },
            GalleryState::default(),
        );
    h.run_ok();
    h
}

fn reg(h: &Harness<'_, GalleryState>) -> HitRegistry {
    HitRegistry::frame(&h.ctx)
}

fn entry(h: &Harness<'_, GalleryState>, label: &str) -> HitEntry {
    reg(h)
        .by_label(label)
        .cloned()
        .unwrap_or_else(|| panic!("{label} not in the HitRegistry"))
}

fn step(h: &mut Harness<'_, GalleryState>) {
    h.run_ok();
}

#[test]
fn snapshot_gallery_dark() {
    let mut h = harness(Theme::dark());
    h.snapshot("gallery_dark");
}

#[test]
fn snapshot_gallery_light() {
    let mut h = harness(Theme::light());
    h.snapshot("gallery_light");
}

fn overlays(theme: Theme, name: &str) {
    let mut h = harness(theme);
    h.state_mut().show_sheet = true;
    h.state_mut()
        .toasts
        .push(Status::Ok, "Saved island-01.terrane");
    h.state_mut()
        .toasts
        .push(Status::Error, "Could not write tile 118: disk full");
    step(&mut h);
    h.snapshot(name);
}

#[test]
fn snapshot_overlays_dark() {
    overlays(Theme::dark(), "overlays_dark");
}

#[test]
fn snapshot_overlays_light() {
    overlays(Theme::light(), "overlays_light");
}

/// The dark gallery's pixels carry the token values of the mockup.
#[test]
fn dark_gallery_pixels_match_tokens() {
    let mut h = harness(Theme::dark());
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    let t = Tokens::dark();
    let px = |x: f32, y: f32| {
        let p = img.get_pixel(x.floor() as u32, y.floor() as u32);
        egui::Color32::from_rgb(p[0], p[1], p[2])
    };
    let r = reg(&h);
    let at = |label: &str, role: HitRole| -> HitEntry {
        r.entries()
            .iter()
            .rev()
            .find(|e| e.label == label && e.role == role)
            .cloned()
            .unwrap_or_else(|| panic!("{label}"))
    };
    let mut checks: Vec<(&str, egui::Color32, egui::Color32)> = Vec::new();
    // Canvas: an empty spot right of the showcase.
    checks.push(("canvas", px(W - 320.0 - 12.0, H - 60.0), t.canvas));
    // Panel: sidebar below the groups.
    checks.push(("panel", px(115.0, H - 60.0), t.panel));
    // Window: status bar, right end.
    checks.push(("window", px(W - 10.0, H - 6.0), t.window));
    // Primary button fill: the toolbar Build button, inside its left edge.
    let b = r
        .entries()
        .iter()
        .find(|e| e.label == "Build" && e.role == HitRole::Button)
        .cloned()
        .unwrap_or_else(|| panic!("Build"));
    checks.push((
        "accent_fill",
        px(b.rect.left() + 4.0, b.rect.center().y),
        t.accent_fill,
    ));
    // Secondary button: card fill and control border.
    let s = at("Show log", HitRole::Button);
    checks.push(("card", px(s.rect.left() + 4.0, s.rect.center().y), t.card));
    checks.push((
        "control_border",
        px(s.rect.left() + 0.2, s.rect.center().y),
        t.control_border,
    ));
    // Field: inside the search field, right of the icon.
    let f = at("Find a node", HitRole::Search);
    checks.push((
        "field",
        px(f.rect.right() - 6.0, f.rect.center().y),
        t.field,
    ));
    // Selected row tint over the panel.
    let m = at("Mountain", HitRole::Row);
    checks.push((
        "tint",
        px(m.rect.right() - 6.0, m.rect.center().y),
        t.tint_over(t.panel),
    ));
    // Selected segment: accent tint over the field.
    let n = at("Nodes", HitRole::Segment);
    checks.push((
        "segment",
        px(n.rect.left() + 3.0, n.rect.top() + 3.0),
        t.tint_over(t.field),
    ));
    let mut bad = Vec::new();
    for (name, got, want) in checks {
        if got != want {
            bad.push(format!("{name}: got {} want {}", to_hex(got), to_hex(want)));
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn no_interactive_target_under_24() {
    for theme in [Theme::dark(), Theme::light()] {
        let mut h = harness(theme);
        // Open the overlays too.
        h.state_mut().show_sheet = true;
        h.state_mut().toasts.push(Status::Info, "Hello");
        step(&mut h);
        let r = reg(&h);
        let small: Vec<String> = r
            .undersized_targets()
            .iter()
            .map(|e| format!("{} {:?} {:?}", e.label, e.role, e.rect.size()))
            .collect();
        assert!(small.is_empty(), "{small:?}");
        assert!(r.len() > 60, "only {} entries", r.len());
    }
}

#[test]
fn every_widget_registers_and_is_labelled() {
    let h = harness(Theme::dark());
    let r = reg(&h);
    let expect = [
        ("Node", HitRole::Button),
        ("Navigate", HitRole::Toggle),
        ("Move", HitRole::Button),
        ("Preview resolution", HitRole::MenuButton),
        ("Pin node", HitRole::Button),
        ("Profile", HitRole::MenuButton),
        ("Nodes", HitRole::Segment),
        ("Find a node", HitRole::Search),
        ("Landform", HitRole::Disclosure),
        ("Duration", HitRole::Slider),
        ("Duration value", HitRole::NumberField),
        ("Keep volume", HitRole::Toggle),
        ("Seed", HitRole::NumberField),
        ("Increase Seed", HitRole::Button),
        ("Decrease Seed", HitRole::Button),
        (
            "Segment 5 to 6 climbs 14 %. The limit is 10 %.",
            HitRole::Banner,
        ),
        ("Assist route 5 to 6", HitRole::Button),
        ("Height", HitRole::Thumbnail),
        ("Building", HitRole::Progress),
        ("Solving", HitRole::Progress),
        ("More tools", HitRole::Button),
        ("Narrow tools", HitRole::Toolbar),
        ("No nodes yet", HitRole::Label),
        ("Add a node", HitRole::Button),
        ("Over limit", HitRole::Label),
        ("Grid", HitRole::Toggle),
    ];
    for (label, role) in expect {
        assert!(
            r.entries()
                .iter()
                .any(|e| e.label == label && e.role == role),
            "missing {label} {role:?}"
        );
    }
    // AccessKit names for the same widgets.
    for label in [
        "Node",
        "Pin node",
        "Duration",
        "Duration value",
        "Keep volume",
        "Seed",
        "Find a node",
        "Landform",
        "Height",
        "More tools",
        "Add a node",
    ] {
        assert!(
            h.query_all_by_label(label).next().is_some(),
            "no AccessKit node labelled {label}"
        );
    }
    assert_eq!(
        r.by_label("Building")
            .and_then(|e| e.value.clone())
            .as_deref(),
        Some("37 %")
    );
    assert!(r.entries().iter().all(|e| !e.label.is_empty()));
}

/// Tab reaches every interactive entry.
#[test]
fn tab_reaches_every_interactive_widget() {
    let mut h = harness(Theme::dark());
    let r = reg(&h);
    let mut want: Vec<egui::Id> = r
        .entries()
        .iter()
        .filter(|e| e.role.is_interactive() && e.enabled && e.id != egui::Id::NULL)
        .map(|e| e.id)
        .collect();
    want.sort_by_key(|i| i.value());
    want.dedup();
    let mut seen = std::collections::HashSet::new();
    for _ in 0..(want.len() * 2 + 20) {
        h.key_press(Key::Tab);
        step(&mut h);
        if let Some(id) = h.ctx.memory(|m| m.focused()) {
            seen.insert(id);
        }
    }
    let missing: Vec<String> = r
        .entries()
        .iter()
        .filter(|e| want.contains(&e.id) && !seen.contains(&e.id))
        .map(|e| format!("{} {:?}", e.label, e.role))
        .collect();
    assert!(missing.is_empty(), "not reachable with Tab: {missing:?}");
}

/// Focus the topmost interactive HitRegistry entry with this label (as a script would).
fn focus(h: &mut Harness<'_, GalleryState>, label: &str) {
    focus_as(h, label, None);
}

/// Focus the entry with this label and role.
fn focus_as(h: &mut Harness<'_, GalleryState>, label: &str, role: Option<HitRole>) {
    let id = reg(h)
        .entries()
        .iter()
        .rev()
        .find(|e| e.label == label && e.role.is_interactive() && role.is_none_or(|r| r == e.role))
        .map(|e| e.id)
        .unwrap_or_else(|| panic!("no interactive {label}"));
    h.ctx.memory_mut(|m| m.request_focus(id));
    step(h);
    assert_eq!(
        reg(h).focused().map(|e| e.label.clone()).as_deref(),
        Some(label),
        "focus {label}"
    );
}

fn press(h: &mut Harness<'_, GalleryState>, key: Key) {
    h.key_press(key);
    step(h);
}

#[test]
fn keyboard_buttons_toggles_and_fields() {
    let mut h = harness(Theme::dark());
    // Button: Enter and Space click.
    focus_as(&mut h, "Node", Some(HitRole::Button));
    press(&mut h, Key::Enter);
    press(&mut h, Key::Space);
    assert_eq!(h.state().clicks, vec!["Node".to_owned(), "Node".to_owned()]);
    // Check box.
    focus(&mut h, "Keep volume");
    press(&mut h, Key::Space);
    assert!(!h.state().keep_volume);
    // Slider: Right, Shift+Right, Home, End.
    focus(&mut h, "Duration");
    press(&mut h, Key::ArrowRight);
    assert!(
        (h.state().duration - 0.63).abs() < 1e-9,
        "{}",
        h.state().duration
    );
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
    step(&mut h);
    assert!(
        (h.state().duration - 0.53).abs() < 1e-9,
        "{}",
        h.state().duration
    );
    press(&mut h, Key::End);
    assert_eq!(h.state().duration, 1.0);
    press(&mut h, Key::Home);
    assert_eq!(h.state().duration, 0.0);
    // Stepper buttons.
    focus(&mut h, "Increase Seed");
    press(&mut h, Key::Enter);
    assert_eq!(h.state().seed, 48214.0);
    focus(&mut h, "Decrease Seed");
    press(&mut h, Key::Space);
    assert_eq!(h.state().seed, 48213.0);
    // Segmented: Right moves the selection and the focus.
    focus(&mut h, "Nodes");
    press(&mut h, Key::ArrowRight);
    assert_eq!(h.state().sidebar_tab, 1);
    assert_eq!(
        reg(&h).focused().map(|e| e.label.clone()).as_deref(),
        Some("Templates")
    );
    press(&mut h, Key::ArrowLeft);
    assert_eq!(h.state().sidebar_tab, 0);
    // Thumbnail.
    focus(&mut h, "Wear");
    press(&mut h, Key::Enter);
    assert_eq!(h.state().thumb, 2);
    // Banner action.
    focus(&mut h, "Assist route 5 to 6");
    press(&mut h, Key::Enter);
    assert!(h.state().clicks.contains(&"Assist".to_owned()));
}

#[test]
fn keyboard_disclosure_and_search() {
    let mut h = harness(Theme::dark());
    assert!(reg(&h).by_label("Mountain").is_some());
    focus(&mut h, "Landform");
    press(&mut h, Key::ArrowLeft);
    assert!(reg(&h).by_label("Mountain").is_none(), "Left closes");
    press(&mut h, Key::ArrowRight);
    assert!(reg(&h).by_label("Mountain").is_some(), "Right opens");
    press(&mut h, Key::Enter);
    assert!(reg(&h).by_label("Mountain").is_none(), "Enter toggles");
    // Search: type, Escape clears, clear button appears with text.
    focus(&mut h, "Find a node");
    h.event(egui::Event::Text("ero".into()));
    step(&mut h);
    assert_eq!(h.state().search, "ero");
    assert!(reg(&h).by_label("Clear search").is_some());
    press(&mut h, Key::Escape);
    assert_eq!(h.state().search, "");
}

#[test]
fn keyboard_popup_menu() {
    let mut h = harness(Theme::dark());
    focus(&mut h, "Resolution");
    press(&mut h, Key::Enter);
    step(&mut h);
    let r = reg(&h);
    let items: Vec<_> = r
        .by_role(HitRole::MenuItem)
        .iter()
        .map(|e| e.label.clone())
        .collect();
    assert_eq!(items, vec!["No override", "512", "1024", "2048"]);
    assert_eq!(
        r.focused().map(|e| e.label.clone()).as_deref(),
        Some("No override")
    );
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::ArrowDown);
    assert_eq!(
        reg(&h).focused().map(|e| e.label.clone()).as_deref(),
        Some("1024")
    );
    press(&mut h, Key::Enter);
    step(&mut h);
    assert_eq!(h.state().resolution, 2);
    assert!(reg(&h).by_role(HitRole::MenuItem).is_empty(), "menu closed");
    assert_eq!(
        reg(&h).focused().map(|e| e.label.clone()).as_deref(),
        Some("Resolution")
    );
    // Escape closes without a change.
    press(&mut h, Key::Space);
    step(&mut h);
    assert!(!reg(&h).by_role(HitRole::MenuItem).is_empty());
    press(&mut h, Key::Escape);
    step(&mut h);
    assert!(reg(&h).by_role(HitRole::MenuItem).is_empty());
    assert_eq!(h.state().resolution, 2);
}

#[test]
fn keyboard_context_menu_and_overflow() {
    let mut h = harness(Theme::dark());
    focus(&mut h, "Context menu");
    h.key_press_modifiers(Modifiers::SHIFT, Key::F10);
    step(&mut h);
    step(&mut h);
    assert_eq!(
        reg(&h).focused().map(|e| e.label.clone()).as_deref(),
        Some("Copy")
    );
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::Enter);
    step(&mut h);
    assert!(
        h.state().clicks.contains(&"Paste".to_owned()),
        "{:?}",
        h.state().clicks
    );
    assert!(reg(&h).by_label("Copy").is_none(), "menu closed");
    // Toolbar overflow: the narrow toolbar shows "More tools"; its menu lists the rest.
    let narrow = entry(&h, "Narrow tools");
    let shown: usize = narrow
        .value
        .as_deref()
        .and_then(|v| v.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(99);
    assert!(shown < 5, "{narrow:?}");
    focus(&mut h, "More tools");
    press(&mut h, Key::Enter);
    step(&mut h);
    let r = reg(&h);
    let in_menu: Vec<_> = r
        .by_role(HitRole::MenuItem)
        .iter()
        .map(|e| e.label.clone())
        .collect();
    assert_eq!(in_menu.len(), 5 - shown, "{in_menu:?}");
    assert_eq!(in_menu.last().map(String::as_str), Some("Region"));
    focus(&mut h, "Region");
    press(&mut h, Key::Enter);
    assert!(
        h.state().clicks.contains(&"narrow 4".to_owned()),
        "{:?}",
        h.state().clicks
    );
}

#[test]
fn keyboard_sheet_never_defaults_to_destructive() {
    let mut h = harness(Theme::dark());
    focus(&mut h, "Open sheet");
    press(&mut h, Key::Enter);
    step(&mut h);
    assert!(h.state().show_sheet);
    assert!(reg(&h).by_role(HitRole::Sheet).len() == 1);
    // Focus starts on Cancel; Enter presses it (it is a cancel, not the destructive button).
    assert_eq!(
        reg(&h).focused().map(|e| e.label.clone()).as_deref(),
        Some("Cancel")
    );
    press(&mut h, Key::Enter);
    let res = h.state().sheet_result.clone().unwrap_or_default();
    assert!(res.cancelled && res.pressed == Some(1), "{res:?}");
    // Escape cancels.
    h.state_mut().show_sheet = true;
    step(&mut h);
    step(&mut h);
    press(&mut h, Key::Escape);
    let res = h.state().sheet_result.clone().unwrap_or_default();
    assert!(res.cancelled && res.pressed.is_none());
    assert!(!h.state().show_sheet);
}

#[test]
fn popover_opens_and_escape_closes() {
    let mut h = harness(Theme::dark());
    focus(&mut h, "Brush");
    press(&mut h, Key::Enter);
    step(&mut h);
    assert!(reg(&h).by_label("Brush options").is_some());
    assert!(reg(&h).by_label("Size").is_some());
    press(&mut h, Key::Escape);
    step(&mut h);
    assert!(reg(&h).by_label("Brush options").is_none());
}

#[test]
fn tooltip_shows_on_keyboard_focus() {
    let mut h = harness(Theme::dark());
    focus(&mut h, "Pin node");
    step(&mut h);
    let r = reg(&h);
    assert!(
        r.entries().iter().filter(|e| e.label == "Pin node").count() >= 2,
        "tooltip label registered"
    );
}
