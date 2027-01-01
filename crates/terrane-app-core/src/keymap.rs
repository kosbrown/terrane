//! The keymap table (plan 4 "Keyboard"). Owner: A1.
//!
//! One table maps key chords to action ids. Ctrl is the primary modifier. Single keys (tool keys
//! V W E R P B G, F, Delete, Tab) never act while a text field has focus; Tab quick-add acts only
//! in the editor pane (elsewhere Tab moves keyboard focus). No chord has two meanings (a unit test
//! checks it). egui turns Ctrl+C / Ctrl+X / Ctrl+V into copy, cut and paste events; those map to
//! the Edit actions as well.

use std::fmt;

use egui::{Event, Key, Modifiers};

/// A key with modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

impl Chord {
    /// A key without modifiers.
    pub const fn key(key: Key) -> Self {
        Self {
            ctrl: false,
            shift: false,
            alt: false,
            key,
        }
    }

    /// Parse "Ctrl+Shift+Z", "F6", "Ctrl+=", "Delete" (modifier names in any case).
    pub fn parse(s: &str) -> Option<Chord> {
        let mut c = Chord::key(Key::Escape);
        let parts: Vec<&str> = s.split('+').map(str::trim).collect();
        let (last, mods) = parts.split_last()?;
        for m in mods {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "cmd" | "command" => c.ctrl = true,
                "shift" => c.shift = true,
                "alt" | "option" => c.alt = true,
                _ => return None,
            }
        }
        c.key = Key::from_name(last)?;
        Some(c)
    }

    /// The chord of a key event with these modifiers (`command` counts as Ctrl).
    pub fn from_event(key: Key, m: Modifiers) -> Self {
        Self {
            ctrl: m.ctrl || m.command,
            shift: m.shift,
            alt: m.alt,
            key,
        }
    }

    /// True for a chord without Ctrl or Alt (acts like typing).
    pub fn is_plain(&self) -> bool {
        !self.ctrl && !self.alt
    }
}

impl fmt::Display for Chord {
    /// "Ctrl+Shift+Z" (the form menus and tooltips show).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ctrl {
            f.write_str("Ctrl+")?;
        }
        if self.alt {
            f.write_str("Alt+")?;
        }
        if self.shift {
            f.write_str("Shift+")?;
        }
        f.write_str(self.key.symbol_or_name())
    }
}

/// Where a binding acts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Everywhere, also while typing (it has Ctrl or Alt, or is a function key).
    Global,
    /// Not while a text field has focus.
    NotTyping,
    /// Only in this pane, and not while typing.
    Pane(&'static str),
}

/// One row of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub chord: Chord,
    pub action: &'static str,
    pub scope: Scope,
}

/// The state that decides which binding acts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyContext<'a> {
    /// The keys go to a focused widget: for a plain key any widget, for a chord with Ctrl or Alt
    /// only a text field (the app core decides per key).
    pub typing: bool,
    /// The pane with focus (`HitRegistry` pane names), if known.
    pub pane: Option<&'a str>,
}

/// The default bindings of plan 4: (chord, action id).
pub const DEFAULT_BINDINGS: &[(&str, &str)] = &[
    ("Ctrl+N", "file.new"),
    ("Ctrl+O", "file.open"),
    ("Ctrl+S", "file.save"),
    ("Ctrl+Shift+S", "file.save_as"),
    ("Ctrl+Shift+I", "file.import"),
    ("Ctrl+Q", "file.quit"),
    ("Ctrl+Z", "edit.undo"),
    ("Ctrl+Shift+Z", "edit.redo"),
    ("Ctrl+X", "edit.cut"),
    ("Ctrl+C", "edit.copy"),
    ("Ctrl+V", "edit.paste"),
    ("Ctrl+D", "edit.duplicate"),
    ("Ctrl+A", "edit.select_all"),
    ("Escape", "edit.escape"),
    ("Delete", "edit.delete"),
    ("Ctrl+,", "edit.settings"),
    ("Tab", "graph.quick_add"),
    ("Ctrl+K", "window.command_palette"),
    ("Ctrl+F", "window.library_search"),
    ("F", "view.frame"),
    ("Ctrl+1", "view.graph"),
    ("Ctrl+2", "view.stack"),
    ("Ctrl+L", "graph.tidy"),
    ("Ctrl+Shift+L", "graph.auto_connect"),
    ("Ctrl+Alt+S", "view.sidebar"),
    ("Ctrl+Alt+I", "view.inspector"),
    ("Ctrl+Alt+G", "view.graph_panel"),
    ("Ctrl+Alt+V", "view.maximize_viewport"),
    ("Ctrl+Alt+E", "view.maximize_graph"),
    ("Ctrl+Alt+M", "view.minimap"),
    ("Ctrl+Alt+0", "view.reset_layout"),
    ("Ctrl+B", "build.build"),
    ("Ctrl+.", "build.cancel"),
    ("Ctrl+=", "view.zoom_in"),
    ("Ctrl+-", "view.zoom_out"),
    ("Ctrl+0", "view.zoom_reset"),
    ("F6", "view.next_pane"),
    ("Shift+F6", "view.prev_pane"),
    ("Ctrl+Shift+D", "view.theme"),
    ("F1", "graph.help"),
    ("V", "tool.navigate"),
    ("W", "tool.move"),
    ("E", "tool.rotate"),
    ("R", "tool.scale"),
    ("P", "tool.path"),
    ("B", "tool.paint"),
    ("G", "tool.region"),
    ("T", "tool.places"),
    ("Ctrl+E", "graph.bypass"),
    ("Ctrl+P", "graph.pin"),
    ("Alt+1", "view.layer_shape"),
    ("Alt+2", "view.layer_color"),
    ("Alt+3", "view.layer_light"),
    ("Alt+4", "view.layer_water"),
    ("Alt+5", "view.layer_points"),
    ("Alt+6", "view.layer_mask"),
    ("Alt+7", "view.layer_contours"),
    ("Alt+G", "view.globe"),
];

/// The keymap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap {
    bindings: Vec<Binding>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::new()
    }
}

fn scope_of(chord: &Chord, action: &str) -> Scope {
    if action == "graph.quick_add" {
        return Scope::Pane("editor");
    }
    if crate::action::ViewLayer::from_action_id(action).is_some() {
        // the layer keys act over the viewport, as its camera digits
        return Scope::Pane("viewport");
    }
    let function_key = matches!(
        chord.key,
        Key::F1 | Key::F2 | Key::F3 | Key::F4 | Key::F5 | Key::F6 | Key::F7 | Key::F8
    );
    if !chord.is_plain() || function_key {
        Scope::Global
    } else {
        Scope::NotTyping
    }
}

impl Keymap {
    /// The default keymap.
    pub fn new() -> Self {
        let bindings = DEFAULT_BINDINGS
            .iter()
            .filter_map(|(k, a)| {
                Chord::parse(k).map(|c| Binding {
                    scope: scope_of(&c, a),
                    chord: c,
                    action: a,
                })
            })
            .collect();
        Self { bindings }
    }

    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// The action of a chord in a context, if any.
    pub fn lookup(&self, chord: Chord, cx: KeyContext<'_>) -> Option<&'static str> {
        // Escape always reaches the app unless a text field takes it (egui ends editing).
        self.bindings
            .iter()
            .find(|b| {
                b.chord == chord
                    && match b.scope {
                        Scope::Global => true,
                        Scope::NotTyping => !cx.typing,
                        Scope::Pane(p) => !cx.typing && cx.pane == Some(p),
                    }
            })
            .map(|b| b.action)
    }

    /// The chord shown for an action in menus and tooltips ("Ctrl+Z").
    pub fn shortcut_text(&self, action: &str) -> Option<String> {
        self.bindings
            .iter()
            .find(|b| b.action == action)
            .map(|b| b.chord.to_string())
    }

    /// Chords bound to more than one action (must be empty: one meaning per key).
    pub fn conflicts(&self) -> Vec<(Chord, &'static str, &'static str)> {
        let mut out = Vec::new();
        for (i, a) in self.bindings.iter().enumerate() {
            for b in &self.bindings[i + 1..] {
                if a.chord == b.chord && a.action != b.action {
                    out.push((a.chord, a.action, b.action));
                }
            }
        }
        out
    }

    /// The action ids triggered by this frame's input events. Copy, cut and paste events (egui's
    /// form of Ctrl+C, X, V) count as those chords. Repeated keys are ignored except for zoom.
    pub fn actions_for(&self, events: &[Event], cx: KeyContext<'_>) -> Vec<&'static str> {
        let mut out = Vec::new();
        for e in events {
            let chord = match e {
                Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } => {
                    let c = Chord::from_event(*key, *modifiers);
                    if *repeat && !matches!(c.key, Key::Equals | Key::Minus | Key::Plus) {
                        continue;
                    }
                    c
                }
                Event::Copy => ctrl(Key::C),
                Event::Cut => ctrl(Key::X),
                Event::Paste(_) => ctrl(Key::V),
                _ => continue,
            };
            // Text fields handle their own copy, cut, paste and select all (Ctrl+A selects the
            // field's text, not every node of the graph).
            if cx.typing
                && (matches!(e, Event::Copy | Event::Cut | Event::Paste(_))
                    || chord == ctrl(Key::A))
            {
                continue;
            }
            if let Some(a) = self.lookup(chord, cx) {
                out.push(a);
            }
        }
        out
    }
}

fn ctrl(key: Key) -> Chord {
    Chord {
        ctrl: true,
        ..Chord::key(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::{Action, info};

    #[test]
    fn every_default_binding_parses_names_a_real_action_and_has_one_meaning() {
        let k = Keymap::new();
        assert_eq!(k.bindings().len(), DEFAULT_BINDINGS.len());
        for b in k.bindings() {
            assert!(info(b.action).is_some(), "{}", b.action);
            assert!(Action::from_id(b.action, &serde_json::Value::Null).is_ok());
        }
        assert!(k.conflicts().is_empty(), "{:?}", k.conflicts());
        // every action has at most one chord (the menu shows one)
        let mut seen = std::collections::BTreeSet::new();
        for b in k.bindings() {
            assert!(seen.insert(b.action), "{} bound twice", b.action);
        }
        assert_eq!(Keymap::default(), k);
    }

    #[test]
    fn parse_and_display() {
        let c = Chord::parse("ctrl+shift+z").expect("parse");
        assert!(c.ctrl && c.shift && !c.alt && c.key == Key::Z);
        assert_eq!(c.to_string(), "Ctrl+Shift+Z");
        assert_eq!(Chord::parse("Ctrl+=").map(|c| c.key), Some(Key::Equals));
        assert_eq!(
            Chord::parse("Ctrl+Alt+I").map(|c| c.to_string()).as_deref(),
            Some("Ctrl+Alt+I")
        );
        assert!(Chord::parse("Hyper+Z").is_none());
        assert!(Chord::parse("Ctrl+Nope").is_none());
        assert_eq!(
            Keymap::new().shortcut_text("edit.undo").as_deref(),
            Some("Ctrl+Z")
        );
        assert_eq!(Keymap::new().shortcut_text("file.new_window"), None);
    }

    fn key(k: Key, m: Modifiers) -> Event {
        Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: m,
        }
    }

    #[test]
    fn ctrl_shift_i_imports_a_heightmap_anywhere() {
        let k = Keymap::new();
        let chord = [key(Key::I, Modifiers::CTRL | Modifiers::SHIFT)];
        for pane in ["viewport", "editor", "inspector"] {
            let cx = KeyContext {
                typing: true,
                pane: Some(pane),
            };
            assert_eq!(k.actions_for(&chord, cx), vec!["file.import"], "{pane}");
        }
        assert_eq!(
            k.shortcut_text("file.import").as_deref(),
            Some("Ctrl+Shift+I")
        );
    }

    #[test]
    fn layer_keys_act_over_the_viewport_only() {
        let k = Keymap::new();
        let alt = Modifiers::ALT;
        let over = |pane, typing| KeyContext {
            typing,
            pane: Some(pane),
        };
        assert_eq!(
            k.actions_for(&[key(Key::Num2, alt)], over("viewport", false)),
            vec!["view.layer_color"]
        );
        // a text field in the viewport keeps Alt+digit (AltGr can type a character with it)
        assert!(
            k.actions_for(&[key(Key::Num7, alt)], over("viewport", true))
                .is_empty()
        );
        assert!(
            k.actions_for(&[key(Key::Num2, alt)], over("editor", false))
                .is_empty()
        );
        assert_eq!(
            k.shortcut_text("view.layer_shape").as_deref(),
            Some("Alt+1")
        );
    }

    #[test]
    fn single_letters_never_act_in_a_text_field_and_tab_only_in_the_editor() {
        let k = Keymap::new();
        let none = Modifiers::NONE;
        let free = KeyContext {
            typing: false,
            pane: Some("viewport"),
        };
        let typing = KeyContext {
            typing: true,
            pane: Some("viewport"),
        };
        assert_eq!(
            k.actions_for(&[key(Key::B, none)], free),
            vec!["tool.paint"]
        );
        assert!(k.actions_for(&[key(Key::B, none)], typing).is_empty());
        assert!(k.actions_for(&[key(Key::Delete, none)], typing).is_empty());
        assert_eq!(
            k.actions_for(&[key(Key::Z, Modifiers::CTRL)], typing),
            vec!["edit.undo"]
        );
        assert_eq!(
            k.actions_for(&[key(Key::F6, none)], typing),
            vec!["view.next_pane"]
        );
        assert!(k.actions_for(&[key(Key::Tab, none)], free).is_empty());
        let editor = KeyContext {
            typing: false,
            pane: Some("editor"),
        };
        assert_eq!(
            k.actions_for(&[key(Key::Tab, none)], editor),
            vec!["graph.quick_add"]
        );
        assert_eq!(
            k.actions_for(&[Event::Copy, Event::Cut, Event::Paste("x".into())], free),
            vec!["edit.copy", "edit.cut", "edit.paste"]
        );
        assert!(k.actions_for(&[Event::Copy], typing).is_empty());
        assert!(
            k.actions_for(&[key(Key::A, Modifiers::CTRL)], typing)
                .is_empty(),
            "Ctrl+A in a text field selects its text"
        );
        assert_eq!(
            k.actions_for(&[key(Key::A, Modifiers::CTRL)], free),
            vec!["edit.select_all"]
        );
        let shift = Modifiers {
            shift: true,
            ..Modifiers::NONE
        };
        assert_eq!(
            k.actions_for(&[key(Key::F6, shift)], free),
            vec!["view.prev_pane"]
        );
        let rep = Event::Key {
            key: Key::Z,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: Modifiers::CTRL,
        };
        assert!(k.actions_for(&[rep], free).is_empty());
        let rep_zoom = Event::Key {
            key: Key::Equals,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: Modifiers::CTRL,
        };
        assert_eq!(k.actions_for(&[rep_zoom], free), vec!["view.zoom_in"]);
        assert!(Chord::key(Key::A).is_plain());
        assert_eq!(
            Chord::from_event(Key::A, Modifiers::COMMAND).to_string(),
            "Ctrl+A"
        );
    }
}
