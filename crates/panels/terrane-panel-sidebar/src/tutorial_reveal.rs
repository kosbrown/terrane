//! A lesson step whose control is in the inspector but scrolled away: the inspector scrolls to it
//! one time. After that the user has the scroll position; the card says where to look.

use egui::{Context, Rect};
use terrane_app_core::state::AppState;
use terrane_app_core::tutorial::LessonTarget;
use terrane_core::graph::NodeId;
use terrane_ui_kit::hit::{HitEntry, HitRegistry};

/// The pane of the hit registry whose content scrolls.
const INSPECTOR: &str = "inspector";
/// A control must stand still for this many frames first: in the frame after a click on a node the
/// inspector can still show the last node, or grow.
const STILL_FRAMES: u8 = 3;

/// What one scroll counts for: a step and the selected nodes, because the control of a step often
/// comes only when the user selects its node.
type Place = (String, usize, Vec<NodeId>);

#[derive(Default)]
pub struct Reveal {
    place: Option<Place>,
    done: bool,
    last: Option<Rect>,
    still: u8,
}

impl Reveal {
    /// The rectangle that the inspector should show now, at most one time for each place.
    pub fn ask(
        &mut self,
        ctx: &Context,
        app: &AppState,
        reg: &HitRegistry,
        step: (&str, usize),
        target: Option<&LessonTarget>,
    ) -> Option<Rect> {
        let nodes: Vec<NodeId> = app.selection.nodes().iter().copied().collect();
        let place = (step.0.to_string(), step.1, nodes);
        let entry = target.and_then(|t| inspector_entry(reg, t));
        let user_moves =
            ctx.input(|i| i.pointer.any_down() || i.smooth_scroll_delta() != egui::Vec2::ZERO);
        let ask = self.next(
            place,
            entry.map(|e| (e.rect, e.is_fully_shown())),
            user_moves,
        );
        if entry.is_some() && !self.done {
            ctx.request_repaint();
        }
        ask
    }

    /// The rule without egui: `control` is the rectangle of the control and if all of it shows.
    fn next(
        &mut self,
        place: Place,
        control: Option<(Rect, bool)>,
        user_moves: bool,
    ) -> Option<Rect> {
        if self.place.as_ref() != Some(&place) {
            *self = Self {
                place: Some(place),
                ..Self::default()
            };
        }
        let (rect, shown) = control?;
        if self.done {
            return None;
        }
        self.still = if self.last == Some(rect) && !user_moves {
            self.still + 1
        } else {
            0
        };
        self.last = Some(rect);
        if self.still < STILL_FRAMES {
            return None;
        }
        self.done = true;
        (!shown).then_some(rect)
    }
}

/// The control of `target` in the inspector, also when it is above or below the part on screen.
fn inspector_entry<'a>(reg: &'a HitRegistry, target: &LessonTarget) -> Option<&'a HitEntry> {
    let LessonTarget::Label {
        label,
        role,
        pane: Some(pane),
    } = target
    else {
        return None;
    };
    if pane != INSPECTOR {
        return None;
    }
    let columns = reg.pane(INSPECTOR)?.rect.x_range();
    reg.all_by_label(label)
        .into_iter()
        .filter(|e| role.as_deref().is_none_or(|r| e.role.name() == r))
        .rfind(|e| columns.contains(e.center().x))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};
    use terrane_ui_kit::hit::HitRole;

    fn at(y: f32) -> Rect {
        Rect::from_min_size(pos2(10.0, y), vec2(100.0, 24.0))
    }

    fn place(step: usize, node: u64) -> Place {
        ("lesson".into(), step, vec![NodeId(node)])
    }

    /// The answers of `frames` frames with the same control.
    fn frames(r: &mut Reveal, p: Place, control: (Rect, bool), moves: bool) -> Vec<Rect> {
        (0..10)
            .filter_map(|_| r.next(p.clone(), Some(control), moves))
            .collect()
    }

    #[test]
    fn a_hidden_control_is_asked_for_one_time_in_each_step_and_for_each_node() {
        let mut r = Reveal::default();
        assert_eq!(
            frames(&mut r, place(1, 1), (at(900.0), false), false),
            [at(900.0)]
        );
        // the user scrolls away: nothing more in this step
        assert!(frames(&mut r, place(1, 1), (at(1200.0), false), false).is_empty());
        assert_eq!(
            frames(&mut r, place(1, 2), (at(900.0), false), false).len(),
            1
        );
        assert_eq!(
            frames(&mut r, place(2, 2), (at(900.0), false), false).len(),
            1
        );
    }

    #[test]
    fn a_control_in_view_uses_the_one_time_up() {
        let mut r = Reveal::default();
        assert!(frames(&mut r, place(1, 1), (at(100.0), true), false).is_empty());
        assert!(frames(&mut r, place(1, 1), (at(900.0), false), false).is_empty());
    }

    #[test]
    fn it_waits_for_the_control_and_for_the_user() {
        let mut r = Reveal::default();
        assert_eq!(r.next(place(1, 1), None, false), None);
        assert!(frames(&mut r, place(1, 1), (at(900.0), false), true).is_empty());
        // the inspector still grows
        for y in [901.0, 910.0, 920.0, 930.0, 940.0] {
            assert_eq!(r.next(place(1, 1), Some((at(y), false)), false), None);
        }
        assert_eq!(
            frames(&mut r, place(1, 1), (at(940.0), false), false),
            [at(940.0)]
        );
    }

    #[test]
    fn only_a_control_of_the_inspector_counts() {
        let pane = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 500.0));
        let reg = HitRegistry::from_entries(vec![
            HitEntry::new(INSPECTOR, HitRole::Pane, pane).with_pane(INSPECTOR),
            HitEntry::new("Amplitude", HitRole::Slider, at(900.0)),
            HitEntry::new("Amplitude", HitRole::Label, at(880.0)),
            HitEntry::new(
                "Amplitude",
                HitRole::Slider,
                at(900.0).translate(vec2(400.0, 0.0)),
            ),
        ]);
        let target = |pane: &str| LessonTarget::Label {
            label: "Amplitude".into(),
            role: Some("slider".into()),
            pane: Some(pane.into()),
        };
        let found = inspector_entry(&reg, &target(INSPECTOR)).map(|e| e.rect);
        assert_eq!(found, Some(at(900.0)));
        assert!(inspector_entry(&reg, &target("viewport")).is_none());
    }
}
