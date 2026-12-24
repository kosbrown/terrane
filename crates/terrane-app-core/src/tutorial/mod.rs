//! The guided tutorial (M4 guide, design `docs/dev/m4/guide-and-import-design.md` part C): a
//! non-modal step engine that runs lessons stored as data.
//!
//! - [`lesson`]: the lesson data (`assets/tutorials/*.json`), its parser and validation.
//! - [`condition`]: the closed set of completion conditions and the facts they read.
//! - [`engine`]: one running lesson, its step and baseline, the events and effects.
//! - [`progress`]: the place in each lesson and the first-run offer, kept in the prefs.
//!
//! The lesson files are built into the program ([`LESSON_FILES`]), so a lesson can never be
//! missing or out of step with the app; [`load`] parses and validates them once at start. The
//! user interface (card, spotlight, Tutorials window, offer) is in the sidebar panel crate.

pub mod condition;
pub mod engine;
pub mod lesson;
pub mod progress;

use std::sync::Arc;

pub use condition::{Condition, Facts};
pub use engine::{Effect, Engine, Event};
pub use lesson::{Known, Lesson, LessonTarget, Step, validate};
pub use progress::{Progress, Status};

/// The lessons in the order of the Tutorials window: (file stem, file content).
pub const LESSON_FILES: [(&str, &str); 5] = [
    (
        "first-terrain",
        include_str!("../../../../assets/tutorials/first-terrain.json"),
    ),
    (
        "import-and-refine",
        include_str!("../../../../assets/tutorials/import-and-refine.json"),
    ),
    (
        "color-and-render",
        include_str!("../../../../assets/tutorials/color-and-render.json"),
    ),
    (
        "from-scratch",
        include_str!("../../../../assets/tutorials/from-scratch.json"),
    ),
    (
        "how-nodes-work",
        include_str!("../../../../assets/tutorials/how-nodes-work.json"),
    ),
];

/// The lessons that can run, and a message for each one that cannot.
#[derive(Clone, Debug, Default)]
pub struct Lessons {
    pub lessons: Vec<Arc<Lesson>>,
    /// "<file>: <problem>", one per problem; such a lesson is left out.
    pub errors: Vec<String>,
}

impl Lessons {
    /// The lesson with this id.
    pub fn get(&self, id: &str) -> Option<&Arc<Lesson>> {
        self.lessons.iter().find(|l| l.id == id)
    }
}

/// Parse and validate every lesson of [`LESSON_FILES`].
pub fn load(known: &Known<'_>) -> Lessons {
    let mut out = Lessons::default();
    for (stem, text) in LESSON_FILES {
        match Lesson::parse(text) {
            Err(e) => out.errors.push(format!("{stem}.json: {e}")),
            Ok(lesson) => {
                let problems = validate(&lesson, stem, known);
                if problems.is_empty() {
                    out.lessons.push(Arc::new(lesson));
                } else {
                    out.errors
                        .extend(problems.into_iter().map(|p| format!("{stem}.json: {p}")));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::registry::Registry;

    #[test]
    fn every_lesson_file_is_valid_for_the_node_registry_and_the_actions() {
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        let known = Known {
            registry: &reg,
            templates: None,
            display_modes: None,
        };
        let l = load(&known);
        assert_eq!(l.errors, Vec::<String>::new());
        let ids: Vec<&str> = l.lessons.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "first-terrain",
                "import-and-refine",
                "color-and-render",
                "from-scratch",
                "how-nodes-work"
            ]
        );
        let minutes: u32 = l.lessons.iter().map(|l| l.minutes).sum();
        assert!((40..=55).contains(&minutes), "about 48 minutes: {minutes}");
        assert!(l.get("color-and-render").is_some() && l.get("nope").is_none());
    }
}
