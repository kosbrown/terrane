//! The About Terrane window at start: it shows when the app has no document (no file argument,
//! no template, nothing loaded), in the middle of the window.
//!
//! The window belongs to the shell's Help panel (`terrane_panel_shell::help`), which depends on
//! this crate. The overlay host ([`crate::overlays`]) knows when the start is over and what
//! follows, so both share an [`AboutStart`] in `AppCtx::ext`: the host opens it, the Help panel
//! draws the window while [`AboutStart::is_open`] and tells when the user closed it. The
//! window closes by itself as soon as a document is opened, so it never stands in front of a
//! document. After both the host offers the tutorial.

use terrane_app_core::state::AppState;

/// Prefs key (`prefs.extra`) that turns the window at start off. The name is from the Welcome
/// sheet, which showed at start before: a saved setting stays valid.
pub const PREF_AT_START: &str = "welcome_at_start";

/// True when the app starts without a document: no path, no nodes, no changes, and the user has
/// not turned the window at start off.
pub fn show_at_start(app: &AppState) -> bool {
    let off = app.prefs.extra.get(PREF_AT_START).and_then(|v| v.as_bool()) == Some(false);
    !off && is_empty(app)
}

/// Whether the document is the empty one of the start.
fn is_empty(app: &AppState) -> bool {
    app.doc.path.is_none() && app.doc.project.graph.nodes.is_empty() && !app.doc.is_dirty()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    /// The app has not decided yet (the splash shows).
    #[default]
    Waiting,
    /// Open on the empty document of this generation ([`AppState::document_generation`]).
    Open(u64),
    /// The window closed; the host has not seen it yet.
    JustClosed(Closed),
    Closed,
}

/// What closed the window. The tutorial offer follows both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// Its Close button or Escape.
    ByUser,
    /// The user started to work beside it: a document was opened, or the empty one changed.
    ByDocument,
}

/// The About window at start (in `Extensions`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AboutStart(State);

impl AboutStart {
    /// The first frame after the splash: open the window when the app has no document.
    pub fn start(&mut self, app: &AppState) {
        if self.0 == State::Waiting {
            self.0 = if show_at_start(app) {
                State::Open(app.document_generation())
            } else {
                State::Closed
            };
        }
    }

    /// Whether the window shows.
    pub fn is_open(&self) -> bool {
        matches!(self.0, State::Open(_))
    }

    /// The user closed the window (Close button or Escape).
    pub fn close_by_user(&mut self) {
        if self.is_open() {
            self.0 = State::JustClosed(Closed::ByUser);
        }
    }

    /// What closed the window, once.
    pub fn take_closed(&mut self) -> Option<Closed> {
        let State::JustClosed(by) = self.0 else {
            return None;
        };
        self.0 = State::Closed;
        Some(by)
    }

    /// Close the window without an offer after it: something else takes its place, or the
    /// command line chose a document.
    pub fn close(&mut self) {
        self.0 = State::Closed;
    }

    /// Close the window when a document was opened or the empty one was changed.
    pub fn follow_document(&mut self, app: &AppState) {
        if let State::Open(generation) = self.0
            && (generation != app.document_generation() || !is_empty(app))
        {
            self.0 = State::JustClosed(Closed::ByDocument);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_app_core::state::document::Document;
    use terrane_core::graph::NodeDoc;

    #[test]
    fn it_opens_at_start_only_without_a_document() {
        let mut app = AppState::default();
        let mut a = AboutStart::default();
        assert!(!a.is_open(), "not before the start");
        a.start(&app);
        assert!(a.is_open());
        a.follow_document(&app);
        assert!(a.is_open());
        // a node in the empty document: the window closes
        app.doc.project.graph.add_node(NodeDoc::new("x"));
        a.follow_document(&app);
        assert!(!a.is_open());
        assert_eq!(a.take_closed(), Some(Closed::ByDocument));
        // started once: a later empty document does not reopen it
        a.start(&AppState::default());
        assert!(!a.is_open());
        let mut b = AboutStart::default();
        b.start(&app);
        assert!(!b.is_open(), "the app has a document");
    }

    #[test]
    fn a_new_empty_document_closes_it_too() {
        let mut app = AppState::default();
        let mut a = AboutStart::default();
        a.start(&app);
        app.replace_document(Document::new("Untitled"));
        a.follow_document(&app);
        assert!(!a.is_open());
    }

    #[test]
    fn the_old_setting_turns_it_off() {
        let mut app = AppState::default();
        app.prefs
            .extra
            .insert("welcome_at_start".into(), serde_json::Value::Bool(false));
        assert!(!show_at_start(&app));
        let mut a = AboutStart::default();
        a.start(&app);
        assert!(!a.is_open());
    }

    #[test]
    fn the_host_sees_once_that_the_user_closed_it() {
        let mut a = AboutStart::default();
        a.close_by_user();
        assert_eq!(a.take_closed(), None, "it was not open");
        a.start(&AppState::default());
        a.close_by_user();
        assert!(!a.is_open());
        assert_eq!(a.take_closed(), Some(Closed::ByUser));
        assert_eq!(a.take_closed(), None);
        // something else took its place: nothing to tell
        a.0 = State::Open(0);
        a.close();
        assert_eq!(a.take_closed(), None);
    }
}
