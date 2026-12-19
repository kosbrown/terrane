//! The command palette (Ctrl+K), built from the action table. Owner: A1.
//!
//! Every action without arguments is listed with its menu, label and shortcut. Typing filters by
//! a fuzzy subsequence match over "menu label id"; Up and Down move, Enter runs the selected
//! command, Escape closes. Disabled commands are listed last and do not run.

use egui::{Context, Id, Key, Modal};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitExt, HitRole};
use terrane_ui_kit::widgets::search_field::SearchField;

use crate::action::{ACTIONS, Action, Menu};
use crate::dispatch::is_enabled;
use crate::keymap::Keymap;
use crate::state::AppState;

/// Rows shown at most.
pub const MAX_ROWS: usize = 12;

/// One row of the palette.
#[derive(Clone, Debug, PartialEq)]
pub struct PaletteEntry {
    pub id: &'static str,
    pub label: &'static str,
    pub menu: &'static str,
    pub shortcut: Option<String>,
    pub enabled: bool,
    pub score: i32,
}

/// Fuzzy score of `query` in `text` (case-insensitive subsequence): higher is better, `None`
/// when not every query character is found in order. Consecutive matches and matches at word
/// starts score more; an empty query scores 0.
pub fn score(query: &str, text: &str) -> Option<i32> {
    let q: Vec<char> = query
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if q.is_empty() {
        return Some(0);
    }
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let mut qi = 0;
    let mut total = 0;
    let mut prev: Option<usize> = None;
    for (i, c) in t.iter().enumerate() {
        if qi < q.len() && *c == q[qi] {
            let mut s = 1;
            if prev.is_some_and(|p| p + 1 == i) {
                s += 4;
            }
            if i == 0 || matches!(t[i - 1], ' ' | '.' | '_' | '-') {
                s += 3;
            }
            total += s;
            prev = Some(i);
            qi += 1;
        }
    }
    (qi == q.len()).then(|| total - (t.len() as i32 / 8))
}

/// The commands matching `query`, best first (an enabled command before a disabled one of the
/// same score; disabled ones are shown greyed out).
pub fn search(query: &str, state: &AppState, keymap: &Keymap) -> Vec<PaletteEntry> {
    let mut v: Vec<PaletteEntry> = ACTIONS
        .iter()
        .filter(|i| !i.args && i.menu != Menu::Hidden)
        .filter_map(|i| {
            let hay = format!("{} {} {}", i.label, i.menu.title(), i.id);
            let label_score = score(query, i.label).map(|s| s + 10);
            let s = label_score.or_else(|| score(query, &hay))?;
            Some(PaletteEntry {
                id: i.id,
                label: i.label,
                menu: i.menu.title(),
                shortcut: keymap.shortcut_text(i.id),
                enabled: is_enabled(state, i.id),
                score: s,
            })
        })
        .collect();
    v.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(b.enabled.cmp(&a.enabled))
            .then(a.label.cmp(b.label))
    });
    v
}

#[derive(Clone, Default)]
struct PaletteUi {
    query: String,
    selected: usize,
}

/// Show the palette while `state.ui.palette_open`; queues the chosen action.
pub fn show(ctx: &Context, state: &mut AppState, keymap: &Keymap) {
    let id = Id::unique("terrane-command-palette");
    if !state.ui.palette_open {
        ctx.data_mut(|d| d.remove::<PaletteUi>(id));
        return;
    }
    let mut p: PaletteUi = ctx.data_mut(|d| d.get_temp(id).unwrap_or_default());
    let rows = search(&p.query, state, keymap);
    let (up, down, enter, esc) = ctx.input(|i| {
        (
            i.key_pressed(Key::ArrowUp),
            i.key_pressed(Key::ArrowDown),
            i.key_pressed(Key::Enter),
            i.key_pressed(Key::Escape),
        )
    });
    let n = rows.len().min(MAX_ROWS);
    if down && n > 0 {
        p.selected = (p.selected + 1) % n;
    }
    if up && n > 0 {
        p.selected = (p.selected + n - 1) % n;
    }
    if n > 0 {
        p.selected = p.selected.min(n - 1);
    }
    let mut run: Option<&'static str> = None;
    let modal = Modal::new(id.with("modal")).show(ctx, |ui| {
        ui.set_width(460.0);
        let before = p.query.clone();
        let r = ui.add(SearchField::new(&mut p.query, "Type a command").width(440.0));
        r.request_focus();
        if p.query != before {
            p.selected = 0;
        }
        ui.add_space(6.0);
        for (i, row) in rows.iter().take(MAX_ROWS).enumerate() {
            let text = format!("{}  \u{2014}  {}", row.label, row.menu);
            let mut b = egui::Button::new(TextRole::Body.rich(&text))
                .selected(i == p.selected)
                .min_size(egui::vec2(440.0, 26.0));
            if let Some(s) = &row.shortcut {
                b = b.shortcut_text(TextRole::Key.rich(s));
            }
            let r = ui
                .add_enabled(row.enabled, b)
                .hit(ui, row.label, HitRole::Row);
            if r.clicked() {
                run = Some(row.id);
            }
        }
        if rows.is_empty() {
            ui.label(TextRole::Caption.rich("No matching command"));
        }
    });
    if enter && let Some(row) = rows.get(p.selected).filter(|r| r.enabled) {
        run = Some(row.id);
    }
    if let Some(a) = run.and_then(|r| Action::from_id(r, &serde_json::Value::Null).ok()) {
        state.queue(a);
        state.ui.palette_open = false;
    } else if esc || modal.should_close() {
        state.ui.palette_open = false;
    }
    if state.ui.palette_open {
        ctx.data_mut(|d| d.insert_temp(id, p));
    } else {
        ctx.data_mut(|d| d.remove::<PaletteUi>(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_scores() {
        assert_eq!(score("", "Undo"), Some(0));
        assert!(score("und", "Undo").is_some());
        assert!(score("xyz", "Undo").is_none());
        assert!(score("sa", "Save as...") > score("sa", "Select all slowly maybe"));
        assert!(score("ou", "Undo").is_none(), "order matters");
    }

    #[test]
    fn search_lists_enabled_matches_first() {
        let st = AppState::default();
        let k = Keymap::new();
        let all = search("", &st, &k);
        assert!(all.len() > 50);
        assert!(all.iter().all(|e| !e.label.is_empty()));
        // undo is disabled on a new document but still the best match
        let r = search("undo", &st, &k);
        assert_eq!(r[0].id, "edit.undo");
        assert!(!r[0].enabled);
        let r = search("theme", &st, &k);
        assert_eq!(r[0].id, "view.theme");
        assert_eq!(r[0].shortcut.as_deref(), Some("Ctrl+Shift+D"));
        assert!(search("zzzz", &st, &k).is_empty());
    }

    #[test]
    fn the_palette_runs_a_command_with_enter() {
        let ctx = Context::default();
        let mut st = AppState::default();
        let k = Keymap::new();
        st.ui.palette_open = true;
        let frame = |ctx: &Context, st: &mut AppState, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| show(ui.ctx(), st, &k));
            out.textures_delta.clear();
        };
        frame(&ctx, &mut st, vec![]);
        frame(
            &ctx,
            &mut st,
            vec![egui::Event::Text("switch theme".into())],
        );
        let enter = egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut st, vec![enter]);
        assert!(!st.ui.palette_open);
        let q = st.take_queue();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].id(), "view.theme");
        // Escape closes without running
        st.ui.palette_open = true;
        let esc = egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut st, vec![]);
        frame(&ctx, &mut st, vec![esc]);
        assert!(!st.ui.palette_open && st.take_queue().is_empty());
    }
}
