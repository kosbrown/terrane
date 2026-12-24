//! Tutorial progress in the prefs (design C.3): `prefs.extra["tutorial"]` =
//! `{"lessons": {"<id>": {"version": 1, "step": "<step id>", "done": false}}, "offer_seen": true}`.
//!
//! Steps are stored by id, so a change of the text keeps the place; a step id that is gone
//! starts the lesson again, and so does a place saved by another version of the lesson (the
//! lesson's `version` goes up when its steps change their meaning). A finished lesson stays
//! done. Resuming walks back to the nearest checkpoint: when its condition
//! holds now (for example "a document with a Palette Map is open") the lesson goes on at the
//! saved step, else it starts again at that checkpoint.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::condition::Facts;
use super::lesson::Lesson;

/// The prefs key.
pub const PREF_KEY: &str = "tutorial";
/// The prefs key of the coach marks of M1: set means the first-run offer was seen.
pub const OLD_COACH_KEY: &str = "coach_marks_done";

/// The stored place in one lesson.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonProgress {
    pub version: u32,
    /// The id of the step shown last.
    pub step: String,
    pub done: bool,
}

/// Where a lesson stands, for the Tutorials window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    NotStarted,
    /// At this step (0-based index).
    AtStep(usize),
    Done,
}

/// Every lesson's place and the first-run offer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    #[serde(default)]
    pub lessons: BTreeMap<String, LessonProgress>,
    #[serde(default)]
    pub offer_seen: bool,
}

impl Progress {
    /// Read from the prefs' extra keys (a missing or unreadable value is no progress).
    pub fn from_prefs(extra: &Map<String, Value>) -> Self {
        let mut p: Progress = extra
            .get(PREF_KEY)
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        if extra.get(OLD_COACH_KEY).and_then(Value::as_bool) == Some(true) {
            p.offer_seen = true;
        }
        p
    }

    /// Write into the prefs' extra keys.
    pub fn write(&self, extra: &mut Map<String, Value>) {
        extra.insert(
            PREF_KEY.into(),
            serde_json::to_value(self).unwrap_or(Value::Null),
        );
    }

    /// Remember that `lesson` shows step `index`, or that it is done.
    pub fn record(&mut self, lesson: &Lesson, index: usize, done: bool) {
        let step = lesson
            .steps
            .get(index)
            .map(|s| s.id.clone())
            .unwrap_or_default();
        self.lessons.insert(
            lesson.id.clone(),
            LessonProgress {
                version: lesson.version,
                step,
                done,
            },
        );
    }

    /// The status of `lesson`.
    pub fn status(&self, lesson: &Lesson) -> Status {
        match self.lessons.get(&lesson.id) {
            None => Status::NotStarted,
            Some(p) if p.done => Status::Done,
            Some(p) if p.version != lesson.version => Status::NotStarted,
            Some(p) => lesson
                .step_index(&p.step)
                .map_or(Status::NotStarted, Status::AtStep),
        }
    }

    /// The step to start `lesson` at: 0 for a new or finished lesson or a step id that is gone;
    /// else the saved step when the nearest checkpoint at or before it holds now, or that
    /// checkpoint when it does not.
    pub fn resume_index(&self, lesson: &Lesson, now: &Facts) -> usize {
        let Status::AtStep(saved) = self.status(lesson) else {
            return 0;
        };
        let checkpoint = (0..=saved)
            .rev()
            .find(|i| lesson.steps[*i].checkpoint)
            .unwrap_or(0);
        if lesson.steps[checkpoint].done_when.holds(now, None) {
            saved
        } else {
            checkpoint
        }
    }

    /// The first lesson of `lessons` that is not done (the Welcome card and the offer start it).
    pub fn first_open<'a>(&self, lessons: &'a [std::sync::Arc<Lesson>]) -> Option<&'a Lesson> {
        lessons
            .iter()
            .map(|l| l.as_ref())
            .find(|l| self.status(l) != Status::Done)
            .or_else(|| lessons.first().map(|l| l.as_ref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    fn lesson(id: &str) -> Lesson {
        let s = |id: &str, done: Value, checkpoint: bool| {
            json!({"id": id, "title": "Step", "body": ["Do it."], "done_when": done,
                   "checkpoint": checkpoint})
        };
        let v = json!({"id": id, "version": 2, "title": "T", "minutes": 5, "summary": ["S."],
        "steps": [
            s("open", json!({"kind": "node_exists", "type": "color.palette_map"}), true),
            s("b", json!({"kind": "manual"}), false),
            s("c", json!({"kind": "manual"}), false),
        ]});
        Lesson::parse(&v.to_string()).expect("lesson")
    }

    #[test]
    fn progress_round_trips_through_the_prefs() {
        let l = lesson("first");
        let mut p = Progress::default();
        p.record(&l, 2, false);
        p.offer_seen = true;
        let mut extra = Map::new();
        p.write(&mut extra);
        assert_eq!(
            extra[PREF_KEY],
            json!({"lessons": {"first": {"version": 2, "step": "c", "done": false}},
                   "offer_seen": true})
        );
        assert_eq!(Progress::from_prefs(&extra), p);
        assert_eq!(p.status(&l), Status::AtStep(2));
        p.record(&l, 2, true);
        assert_eq!(p.status(&l), Status::Done);
        assert_eq!(p.status(&lesson("other")), Status::NotStarted);
    }

    #[test]
    fn the_old_coach_marks_count_as_offer_seen() {
        let mut extra = Map::new();
        assert!(!Progress::from_prefs(&extra).offer_seen);
        extra.insert(OLD_COACH_KEY.into(), json!(true));
        assert!(Progress::from_prefs(&extra).offer_seen);
        extra.insert(PREF_KEY.into(), json!("garbage"));
        assert_eq!(Progress::from_prefs(&extra).lessons.len(), 0);
    }

    #[test]
    fn resume_goes_to_the_saved_step_only_when_its_checkpoint_holds() {
        let l = lesson("first");
        let mut p = Progress::default();
        let with_palette = Facts {
            nodes: vec![(0, "color.palette_map".into())],
            ..Facts::default()
        };
        assert_eq!(p.resume_index(&l, &with_palette), 0, "not started");
        p.record(&l, 2, false);
        assert_eq!(p.resume_index(&l, &with_palette), 2);
        assert_eq!(
            p.resume_index(&l, &Facts::default()),
            0,
            "back to the checkpoint"
        );
        p.lessons.get_mut("first").expect("saved").step = "gone".into();
        assert_eq!(
            p.resume_index(&l, &with_palette),
            0,
            "unknown step restarts"
        );
        p.record(&l, 1, true);
        assert_eq!(
            p.resume_index(&l, &with_palette),
            0,
            "done lessons start again"
        );
    }

    #[test]
    fn a_place_saved_by_another_version_of_the_lesson_starts_again() {
        let l = lesson("first");
        let mut p = Progress::default();
        p.record(&l, 2, false);
        p.lessons.get_mut("first").expect("saved").version = 1;
        assert_eq!(p.status(&l), Status::NotStarted);
        let with_palette = Facts {
            nodes: vec![(0, "color.palette_map".into())],
            ..Facts::default()
        };
        assert_eq!(p.resume_index(&l, &with_palette), 0);
        p.lessons.get_mut("first").expect("saved").done = true;
        assert_eq!(p.status(&l), Status::Done, "a finished lesson stays done");
    }

    #[test]
    fn the_first_open_lesson_is_the_first_not_done() {
        let all = [Arc::new(lesson("a")), Arc::new(lesson("b"))];
        let mut p = Progress::default();
        assert_eq!(p.first_open(&all).map(|l| l.id.as_str()), Some("a"));
        p.record(&all[0], 0, true);
        assert_eq!(p.first_open(&all).map(|l| l.id.as_str()), Some("b"));
        p.record(&all[1], 0, true);
        assert_eq!(p.first_open(&all).map(|l| l.id.as_str()), Some("a"));
    }
}
