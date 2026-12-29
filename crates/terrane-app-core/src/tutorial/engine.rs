//! The step engine of the guided tutorial (design C.3): one running lesson, its current step,
//! the baseline facts of that step and the moment its condition was met.
//!
//! The engine is pure: the card feeds it events (the buttons and one facts snapshot per frame)
//! and acts on the effects it returns (save the progress, announce a step to screen readers,
//! finish). Entering a step takes the next facts as its baseline; a step whose `skip_if` holds
//! then is passed at once. When the condition is met the card shows "Done" and the engine moves
//! on after [`AUTO_ADVANCE_S`], unless a control of the card has keyboard focus: then it waits
//! for Next, so the focus of a keyboard or screen-reader user never moves under them. The last
//! step always waits for Finish. While a picture or an action is still being calculated, the
//! engine waits for it: the step goes on [`AUTO_ADVANCE_S`] after the result is there.
//!
//! A baseline must carry the same watched parameters as the facts it is compared with (the
//! card builds the facts with every parameter of the lesson); when it does not, the engine takes
//! the facts as a new baseline instead of counting a missing value as a change. Back goes to the
//! nearest earlier step whose `skip_if` does not hold, so it never lands on a step that would
//! pass at once.

use std::sync::Arc;

use super::condition::{Condition, Facts};
use super::lesson::{Lesson, Step};

/// Seconds between "Done" and the next step.
pub const AUTO_ADVANCE_S: f64 = 1.0;

/// What the user or the frame did.
#[derive(Clone, Copy, Debug)]
pub enum Event<'a> {
    /// Next, or Finish on the last step.
    Next,
    Back,
    /// Pass the step without its condition.
    Skip,
    /// Close the card; the progress is kept.
    Close,
    /// The facts of this frame.
    Facts(&'a Facts),
}

/// What the card must do after an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Store the progress (the step changed, or the lesson finished).
    SaveProgress,
    /// Tell screen readers (a polite live region).
    Announce(String),
    /// The lesson is complete.
    Finish,
    /// The card closes; the lesson can resume later.
    Close,
}

/// A running lesson.
#[derive(Clone, Debug)]
pub struct Engine {
    lesson: Arc<Lesson>,
    step: usize,
    /// The facts when the step (or the current part of a sequence) started.
    baseline: Option<Facts>,
    /// Parts of a `sequence` condition met so far.
    sequence_done: usize,
    /// When the condition was met (app clock, seconds).
    met_at: Option<f64>,
    /// The facts of the last frame (Back checks the `skip_if` of earlier steps with them).
    last: Option<Facts>,
    finished: bool,
}

impl Engine {
    /// Run `lesson` from step `step` (clamped to the lesson).
    pub fn new(lesson: Arc<Lesson>, step: usize) -> Self {
        let step = step.min(lesson.steps.len().saturating_sub(1));
        Self {
            lesson,
            step,
            baseline: None,
            sequence_done: 0,
            met_at: None,
            last: None,
            finished: false,
        }
    }

    pub fn lesson(&self) -> &Arc<Lesson> {
        &self.lesson
    }

    /// The current step's index (0-based).
    pub fn index(&self) -> usize {
        self.step
    }

    pub fn step(&self) -> &Step {
        &self.lesson.steps[self.step]
    }

    /// The last step is shown.
    pub fn is_last(&self) -> bool {
        self.step + 1 == self.lesson.steps.len()
    }

    /// The condition was met (the card shows "Done").
    pub fn met(&self) -> bool {
        self.met_at.is_some()
    }

    /// Seconds until a met step goes on by itself (`None` when it does not: not met, the last
    /// step); the card asks for a repaint then.
    pub fn advance_in(&self, now: f64) -> Option<f64> {
        let met_at = self.met_at.filter(|_| !self.is_last())?;
        Some((met_at + AUTO_ADVANCE_S - now).max(0.0))
    }

    /// The step waits for the user to act (not manual, not met yet).
    pub fn waiting(&self) -> bool {
        !self.met() && !self.is_manual()
    }

    /// The step completes with Next only.
    pub fn is_manual(&self) -> bool {
        matches!(self.step().done_when, Condition::Manual)
    }

    /// The lesson was completed.
    pub fn finished(&self) -> bool {
        self.finished
    }

    /// The text screen readers hear when the step is shown: "<title>. <body>".
    pub fn announcement(&self) -> String {
        let s = self.step();
        let mut text = format!("{}.", s.title);
        for sentence in &s.body {
            text.push(' ');
            text.push_str(sentence);
        }
        text
    }

    /// Handle one event at app time `now` (seconds).
    pub fn on(&mut self, event: Event<'_>, now: f64) -> Vec<Effect> {
        if self.finished {
            return Vec::new();
        }
        match event {
            Event::Next if self.met() || self.is_manual() => self.advance(),
            Event::Next => Vec::new(),
            Event::Skip => self.advance(),
            Event::Back => match self.back_target() {
                Some(i) => {
                    self.enter(i);
                    vec![Effect::SaveProgress, Effect::Announce(self.announcement())]
                }
                None => Vec::new(),
            },
            Event::Close => vec![Effect::SaveProgress, Effect::Close],
            Event::Facts(facts) => self.on_facts(facts, now),
        }
    }

    /// The step Back goes to: the nearest earlier one whose `skip_if` does not hold with the
    /// facts of the last frame (a step that would pass at once is not a place to go back to).
    fn back_target(&self) -> Option<usize> {
        (0..self.step).rev().find(|&i| {
            let skip = self.lesson.steps[i].skip_if.as_ref();
            !skip.is_some_and(|c| self.last.as_ref().is_some_and(|f| c.holds(f, None)))
        })
    }

    fn on_facts(&mut self, facts: &Facts, now: f64) -> Vec<Effect> {
        if self.last.as_ref() != Some(facts) {
            self.last = Some(facts.clone());
        }
        let same_params = |b: &Facts| b.params.keys().eq(facts.params.keys());
        if self.met_at.is_none() && self.baseline.as_ref().is_some_and(|b| !same_params(b)) {
            // the facts watch other parameters than the baseline: compare from now on
            self.baseline = Some(facts.clone());
            return Vec::new();
        }
        let Some(base) = &self.baseline else {
            self.baseline = Some(facts.clone());
            let skip = self
                .step()
                .skip_if
                .as_ref()
                .is_some_and(|c| c.holds(facts, None));
            return if skip {
                self.advance_at(facts, now)
            } else {
                Vec::new()
            };
        };
        if let Some(met_at) = self.met_at {
            if facts.calculating {
                // the user must see what the step made: the time to look starts with the picture
                self.met_at = Some(now);
                return Vec::new();
            }
            let auto = !self.is_last() && !facts.card_focus && now - met_at >= AUTO_ADVANCE_S;
            return if auto {
                self.advance_at(facts, now)
            } else {
                Vec::new()
            };
        }
        let condition = &self.lesson.steps[self.step].done_when;
        let met = match condition {
            Condition::Sequence { of } => match of.get(self.sequence_done) {
                Some(part) if part.holds(facts, Some(base)) => {
                    self.sequence_done += 1;
                    self.baseline = Some(facts.clone());
                    self.sequence_done == of.len()
                }
                _ => false,
            },
            c => c.holds(facts, Some(base)),
        };
        if met {
            self.met_at = Some(now);
            return vec![Effect::Announce("Done.".into())];
        }
        Vec::new()
    }

    /// Go on by itself (a met condition, a skip_if) with `facts` as the new step's baseline:
    /// what the user does from this frame on counts for the new step.
    fn advance_at(&mut self, facts: &Facts, now: f64) -> Vec<Effect> {
        let mut effects = self.advance();
        if !self.finished {
            effects.extend(self.on_facts(facts, now));
        }
        effects
    }

    /// Go to the next step, or finish after the last one.
    fn advance(&mut self) -> Vec<Effect> {
        if self.is_last() {
            self.finished = true;
            return vec![Effect::SaveProgress, Effect::Finish];
        }
        self.enter(self.step + 1);
        vec![Effect::SaveProgress, Effect::Announce(self.announcement())]
    }

    /// Show step `i`; its baseline is taken from the next facts (or from the facts that moved
    /// it on, see [`Engine::advance_at`]).
    fn enter(&mut self, i: usize) {
        self.step = i;
        self.baseline = None;
        self.sequence_done = 0;
        self.met_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Steps: 0 manual (checkpoint), 1 node_added blur, 2 sequence of two views, 3 skipped
    /// when a Palette Map exists, 4 manual.
    fn lesson() -> Arc<Lesson> {
        let s = |id: &str, done: serde_json::Value| json!({"id": id, "title": "Step", "body": ["Do it."], "done_when": done});
        let mut steps = vec![
            s("a", json!({"kind": "manual"})),
            s("b", json!({"kind": "node_added", "type": "basic.blur"})),
            s(
                "c",
                json!({"kind": "sequence", "of": [
                    {"kind": "node_viewed", "type": "landform.landform"},
                    {"kind": "node_viewed", "type": "basic.output"}]}),
            ),
            s("d", json!({"kind": "manual"})),
            s("e", json!({"kind": "manual"})),
        ];
        steps[0]["checkpoint"] = json!(true);
        steps[3]["skip_if"] = json!({"kind": "node_exists", "type": "color.palette_map"});
        let v = json!({"id": "t", "version": 1, "title": "T", "minutes": 5,
                       "summary": ["S."], "steps": steps});
        Arc::new(Lesson::parse(&v.to_string()).expect("lesson"))
    }

    fn with_nodes(types: &[&str]) -> Facts {
        Facts {
            nodes: types
                .iter()
                .enumerate()
                .map(|(i, t)| (i as u64, t.to_string()))
                .collect(),
            ..Facts::default()
        }
    }

    #[test]
    fn next_back_and_skip_move_between_steps() {
        let mut e = Engine::new(lesson(), 0);
        let f = Facts::default();
        assert!(e.on(Event::Facts(&f), 0.0).is_empty());
        assert!(e.is_manual() && !e.waiting());
        let fx = e.on(Event::Next, 0.1);
        assert_eq!(fx[0], Effect::SaveProgress);
        assert!(matches!(&fx[1], Effect::Announce(t) if t == "Step. Do it."));
        assert_eq!(e.index(), 1);
        assert!(e.waiting());
        assert!(
            e.on(Event::Next, 0.2).is_empty(),
            "Next waits for the condition"
        );
        e.on(Event::Skip, 0.3);
        assert_eq!(e.index(), 2);
        e.on(Event::Back, 0.4);
        assert_eq!(e.index(), 1);
        e.on(Event::Back, 0.5);
        e.on(Event::Back, 0.6);
        assert_eq!(e.index(), 0, "Back stops at step 1");
        assert_eq!(
            e.on(Event::Close, 0.7),
            [Effect::SaveProgress, Effect::Close]
        );
    }

    #[test]
    fn a_met_condition_advances_after_a_second_unless_the_card_has_focus() {
        let mut e = Engine::new(lesson(), 1);
        let before = with_nodes(&["basic.noise"]);
        e.on(Event::Facts(&before), 0.0);
        e.on(Event::Facts(&before), 0.1);
        assert!(!e.met());
        let mut after = with_nodes(&["basic.noise", "basic.blur"]);
        assert_eq!(
            e.on(Event::Facts(&after), 1.0),
            [Effect::Announce("Done.".into())]
        );
        assert!(e.met() && !e.waiting());
        after.card_focus = true;
        e.on(Event::Facts(&after), 5.0);
        assert_eq!(e.index(), 1, "focus on the card: wait for Next");
        after.card_focus = false;
        e.on(Event::Facts(&after), 1.5);
        assert_eq!(e.index(), 1, "not yet a second");
        e.on(Event::Facts(&after), 2.0);
        assert_eq!(e.index(), 2);
        // the facts that moved it on are the new step's baseline: the next change counts
        let mut viewed = after.clone();
        viewed.viewed = Some((7, "landform.landform".into()));
        e.on(Event::Facts(&viewed), 2.1);
        viewed.viewed = Some((8, "basic.output".into()));
        e.on(Event::Facts(&viewed), 2.2);
        assert!(e.met(), "both views of the sequence counted");
    }

    #[test]
    fn back_takes_a_new_baseline() {
        let mut e = Engine::new(lesson(), 1);
        let one_blur = with_nodes(&["basic.blur"]);
        e.on(Event::Facts(&one_blur), 0.0);
        e.on(Event::Skip, 0.1);
        e.on(Event::Back, 0.2);
        let two = with_nodes(&["basic.blur", "basic.blur"]);
        e.on(Event::Facts(&two), 0.3);
        assert!(!e.met(), "the blur added before Back is the new baseline");
        let three = with_nodes(&["basic.blur", "basic.blur", "basic.blur"]);
        e.on(Event::Facts(&three), 0.4);
        assert!(e.met());
    }

    #[test]
    fn a_sequence_counts_its_parts_in_order() {
        let mut e = Engine::new(lesson(), 2);
        let mut f = with_nodes(&["landform.landform", "basic.output"]);
        f.viewed = Some((1, "basic.output".into()));
        e.on(Event::Facts(&f), 0.0);
        e.on(Event::Facts(&f), 0.1);
        assert!(!e.met(), "the Output must come after the Landform");
        f.viewed = Some((0, "landform.landform".into()));
        e.on(Event::Facts(&f), 0.2);
        assert!(!e.met());
        f.viewed = Some((1, "basic.output".into()));
        e.on(Event::Facts(&f), 0.3);
        assert!(e.met());
    }

    /// Facts that watch the height of the Landform nodes (`None`: the key is missing).
    fn heights(v: Option<f64>) -> Facts {
        let mut f = with_nodes(&["landform.landform"]);
        if let Some(v) = v {
            f.params.insert(
                crate::tutorial::condition::param_key("landform.landform", "height"),
                vec![json!(v)],
            );
        }
        f
    }

    #[test]
    fn a_change_step_after_an_automatic_advance_waits_for_a_real_change() {
        let s = |id: &str, done: serde_json::Value| json!({"id": id, "title": "Step", "body": ["Do it."], "done_when": done});
        let v = json!({"id": "t", "version": 1, "title": "T", "minutes": 5, "summary": ["S."],
            "steps": [
                s("select", json!({"kind": "node_selected", "type": "landform.landform"})),
                s("change", json!({"kind": "param_changed", "type": "landform.landform", "param": "height"})),
                s("end", json!({"kind": "manual"}))]});
        let lesson = Arc::new(Lesson::parse(&v.to_string()).expect("lesson"));
        let mut e = Engine::new(lesson, 0);
        // a facts builder that watched only the current step's params: the key is missing
        let mut f = heights(None);
        e.on(Event::Facts(&f), 0.0);
        f.selected_type = Some("landform.landform".into());
        e.on(Event::Facts(&f), 0.1);
        assert!(e.met());
        e.on(Event::Facts(&f), 1.2);
        assert_eq!(e.index(), 1, "moved on by itself");
        let mut g = heights(Some(2400.0));
        g.selected_type = f.selected_type.clone();
        for t in [1.3, 1.4, 3.0] {
            e.on(Event::Facts(&g), t);
        }
        assert!(
            !e.met(),
            "the parameter appeared in the facts, it did not change"
        );
        let mut h = heights(Some(1800.0));
        h.selected_type = g.selected_type.clone();
        e.on(Event::Facts(&h), 3.1);
        assert!(e.met(), "a real change counts");
    }

    #[test]
    fn back_passes_over_a_step_that_its_skip_if_would_pass() {
        let mut e = Engine::new(lesson(), 4);
        let f = with_nodes(&["color.palette_map"]);
        e.on(Event::Facts(&f), 0.0);
        let fx = e.on(Event::Back, 0.1);
        assert_eq!(e.index(), 2, "step 3 is skipped while a Palette Map exists");
        assert_eq!(fx.len(), 2);
        e.on(Event::Facts(&f), 0.2);
        assert_eq!(e.index(), 2, "and stays there");
        // without the Palette Map, Back goes to step 3 again
        let mut e = Engine::new(lesson(), 4);
        let none = with_nodes(&[]);
        e.on(Event::Facts(&none), 0.0);
        e.on(Event::Back, 0.1);
        assert_eq!(e.index(), 3);
    }

    #[test]
    fn back_does_nothing_when_every_earlier_step_would_be_skipped() {
        let s = |id: &str| {
            json!({"id": id, "title": "Step", "body": ["Do it."], "done_when": {"kind": "manual"},
                                 "skip_if": {"kind": "node_exists", "type": "color.palette_map"}})
        };
        let mut steps = vec![s("a"), s("b")];
        steps[1].as_object_mut().expect("object").remove("skip_if");
        let v = json!({"id": "t", "version": 1, "title": "T", "minutes": 5, "summary": ["S."],
                       "steps": steps});
        let lesson = Arc::new(Lesson::parse(&v.to_string()).expect("lesson"));
        let mut e = Engine::new(lesson, 1);
        let f = with_nodes(&["color.palette_map"]);
        e.on(Event::Facts(&f), 0.0);
        assert!(
            e.on(Event::Back, 0.1).is_empty(),
            "no announcement, no save"
        );
        assert_eq!(e.index(), 1);
    }

    #[test]
    fn advance_in_counts_down_to_the_automatic_advance() {
        let mut e = Engine::new(lesson(), 1);
        e.on(Event::Facts(&with_nodes(&[])), 0.0);
        assert_eq!(e.advance_in(0.0), None);
        e.on(Event::Facts(&with_nodes(&["basic.blur"])), 2.0);
        assert_eq!(e.advance_in(2.25), Some(0.75));
        assert_eq!(e.advance_in(9.0), Some(0.0));
    }

    #[test]
    fn a_step_goes_on_only_after_its_picture_is_there() {
        let mut e = Engine::new(lesson(), 1);
        e.on(Event::Facts(&with_nodes(&[])), 0.0);
        let mut f = with_nodes(&["basic.blur"]);
        f.calculating = true;
        assert_eq!(
            e.on(Event::Facts(&f), 2.0),
            [Effect::Announce("Done.".into())]
        );
        for t in [3.0, 10.0, 20.0] {
            assert!(e.on(Event::Facts(&f), t).is_empty());
        }
        assert_eq!(e.index(), 1, "the picture is not there");
        f.calculating = false;
        assert!(e.on(Event::Facts(&f), 20.5).is_empty(), "time to look");
        e.on(Event::Facts(&f), 21.1);
        assert_eq!(e.index(), 2);
    }

    #[test]
    fn skip_if_passes_a_step_on_entry_and_the_last_step_finishes() {
        let mut e = Engine::new(lesson(), 3);
        let f = with_nodes(&["color.palette_map"]);
        let fx = e.on(Event::Facts(&f), 0.0);
        assert_eq!(e.index(), 4);
        assert_eq!(fx[0], Effect::SaveProgress);
        assert!(e.is_last());
        e.on(Event::Facts(&f), 0.1);
        assert_eq!(
            e.on(Event::Next, 0.2),
            [Effect::SaveProgress, Effect::Finish]
        );
        assert!(e.finished());
        assert!(e.on(Event::Next, 0.3).is_empty());
    }
}
