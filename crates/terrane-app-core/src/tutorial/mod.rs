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
pub const LESSON_FILES: [(&str, &str); 13] = [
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
    // PROPOSED word: docs/dev/v127/words.md
    (
        "village-place",
        include_str!("../../../../assets/tutorials/village-place.json"),
    ),
    (
        "ore-to-trade",
        include_str!("../../../../assets/tutorials/ore-to-trade.json"),
    ),
    (
        "color-map",
        include_str!("../../../../assets/tutorials/color-map.json"),
    ),
    (
        "volcano",
        include_str!("../../../../assets/tutorials/volcano.json"),
    ),
    // the group Maps
    (
        "topographic-map",
        include_str!("../../../../assets/tutorials/topographic-map.json"),
    ),
    (
        "3d-picture",
        include_str!("../../../../assets/tutorials/3d-picture.json"),
    ),
    (
        "weather-map",
        include_str!("../../../../assets/tutorials/weather-map.json"),
    ),
    (
        "life-and-civilization",
        include_str!("../../../../assets/tutorials/life-and-civilization.json"),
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
                "how-nodes-work",
                "village-place",
                "ore-to-trade",
                "color-map",
                "volcano",
                "topographic-map",
                "3d-picture",
                "weather-map",
                "life-and-civilization"
            ]
        );
        let (maps, basic): (Vec<_>, Vec<_>) = l.lessons.iter().partition(|l| l.is_map());
        let minutes = |l: &[&Arc<Lesson>]| l.iter().map(|l| l.minutes).sum::<u32>();
        assert_eq!((basic.len(), maps.len()), (9, 4));
        let (basic, maps) = (minutes(&basic), minutes(&maps));
        assert!((75..=90).contains(&basic), "about 83 minutes: {basic}");
        assert!((40..=55).contains(&maps), "about 47 minutes: {maps}");
        assert!(l.get("color-and-render").is_some() && l.get("nope").is_none());
    }

    fn lessons() -> Lessons {
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        load(&Known {
            registry: &reg,
            templates: None,
            display_modes: None,
        })
    }

    /// The properties of a node show its settings and then the pictures of its outputs. When both
    /// have the same name, the target must say which kind of control it is: else the inspector
    /// scrolls to the picture.
    #[test]
    fn a_target_with_the_name_of_an_output_says_its_role() {
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        let mut errors = Vec::new();
        for lesson in lessons().lessons {
            for step in &lesson.steps {
                let Some(LessonTarget::Label {
                    label,
                    role: None,
                    pane: Some(pane),
                }) = &step.target
                else {
                    continue;
                };
                let twice = reg.iter().map(|n| n.spec()).find(|s| {
                    s.params.iter().any(|p| p.label == label)
                        && s.outputs.iter().any(|o| o.label == label)
                });
                if let Some(s) = twice.filter(|_| pane == "inspector") {
                    errors.push(format!("{} {}: {}", lesson.id, step.id, s.type_id));
                }
            }
        }
        assert_eq!(errors, Vec::<String>::new());
    }

    /// A wire made in an earlier step (out of order) is not a new wire, so a step that waits for
    /// a wire must pass by its `skip_if` when the wire is already there.
    #[test]
    fn a_step_that_waits_for_a_wire_is_skipped_when_the_wire_exists() {
        for lesson in lessons().lessons {
            for step in &lesson.steps {
                let skip: Vec<&Condition> = step.skip_if.iter().flat_map(|c| c.walk()).collect();
                for wire in step.done_when.walk() {
                    if matches!(wire, Condition::EdgeAdded { .. }) {
                        assert!(
                            skip.contains(&wire),
                            "{} {}: no skip_if for {wire:?}",
                            lesson.id,
                            step.id
                        );
                    }
                }
            }
        }
    }

    /// Both Layer Stack wires made in the step of the first one: the step of the second one
    /// passes at once.
    #[test]
    fn wires_made_out_of_order_do_not_stop_the_lesson() {
        let l = lessons();
        let lesson = l.get("from-scratch").expect("lesson").clone();
        let first = lesson.step_index("wire-landform").expect("step");
        let mut e = Engine::new(lesson.clone(), first);
        let edge = |from: &str| condition::EdgeFact {
            from_type: from.into(),
            from_port: "height".into(),
            to_type: "compose.layer_stack".into(),
            to_port: "layers".into(),
        };
        let mut f = Facts {
            nodes: vec![
                (0, "landform.landform".into()),
                (1, "basic.noise".into()),
                (2, "compose.layer_stack".into()),
            ],
            ..Facts::default()
        };
        e.on(Event::Facts(&f), 0.0);
        f.edges = vec![edge("landform.landform"), edge("basic.noise")];
        e.on(Event::Facts(&f), 0.1);
        e.on(Event::Facts(&f), 1.2);
        assert_eq!(
            lesson.steps[e.index()].id,
            "view-stack",
            "the Noise wire step is skipped"
        );
    }

    /// How nodes work keeps the open graph only when it has every node the lesson uses.
    #[test]
    fn how_nodes_work_opens_the_template_unless_the_graph_has_its_nodes() {
        let l = lessons();
        let lesson = l.get("how-nodes-work").expect("lesson");
        let skip = lesson.steps[0].skip_if.as_ref().expect("skip_if");
        let with = |types: &[&str]| Facts {
            nodes: types
                .iter()
                .enumerate()
                .map(|(i, t)| (i as u64, t.to_string()))
                .collect(),
            ..Facts::default()
        };
        assert!(!skip.holds(&with(&["landform.landform"]), None));
        let all = [
            "basic.noise",
            "landform.landform",
            "erosion.thermal_erosion",
            "basic.output",
        ];
        assert!(skip.holds(&with(&all), None));
    }
}
