//! The ring around the selected place, with a handle to turn it and one to change its size.
//!
//! The ring has a fixed form on the screen, so a person can take the handles at each camera angle.
//! Its radius is the number of people on a logarithmic scale. The handle Turn lies outside the
//! ring, in the direction of the place on the ground; 0 degrees is north.

use egui::{Pos2, Rect, Stroke, Vec2, vec2};
use glam::DVec2;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::{self, Icon};
use terrane_ui_kit::theme::tokens;

use super::rows::Kind;
use super::{Mark, REACH_PT};
use crate::options_bar::bar_rect;
use crate::tools::transform::ToolCx;

/// The ring of the smallest place, and how much it grows for ten times the people (points).
const RING_PT: f32 = 38.0;
const DECADE_PT: f32 = 16.0;
/// The people of the smallest and of the largest place that the handle gives.
const LEAST: f64 = 20.0;
const MOST: f64 = super::card::MOST_PEOPLE;
/// From the ring to the handle Turn: the two handles never cover each other.
const STEM_PT: f32 = 30.0;
/// The radius of a handle on the screen.
const KNOB_PT: f32 = 10.0;
/// The radius of the drawing of a place on the map: this times people^GROWTH (as Settlements).
pub(super) const DRAWN_M: f64 = 75.0;
pub(super) const DRAWN_GROWTH: f64 = 0.22;

/// What a handle changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Turn,
    Size,
}

/// The ring on the screen.
#[derive(Clone, Copy, Debug)]
pub struct Ring {
    pub middle: Pos2,
    pub radius: f32,
    /// `None` where a turn changes nothing.
    pub turn: Option<Pos2>,
    pub size: Pos2,
    pub sides: Sides,
}

/// Where a handle is: quarters of a circle from its first direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sides {
    turn: u8,
    size: u8,
}

/// `way` after `quarters` of a circle.
fn rotated(way: Vec2, quarters: u8) -> Vec2 {
    match quarters {
        0 => way,
        1 => way.rot90(),
        2 => -way,
        _ => -way.rot90(),
    }
}

/// The side for a handle at `first` from the middle: this one, the opposite one, or a side between
/// them. It is in the view, and not under the card or the bar of the tool when that is possible.
fn free_side(middle: Pos2, first: Vec2, view: Rect, card: Option<Rect>) -> u8 {
    const WAYS: [u8; 4] = [0, 2, 3, 1];
    let at = |side: &u8| middle + rotated(first, *side);
    let seen = |side: &u8| view.shrink(KNOB_PT).contains(at(side));
    let free = |side: &u8| {
        let p = at(side);
        let covered = card.is_some_and(|c| c.expand(KNOB_PT + 4.0).contains(p));
        seen(side) && !covered && p.y < bar_rect(view, 0.0).top() - KNOB_PT
    };
    let find = |f: &dyn Fn(&u8) -> bool| WAYS.into_iter().find(f);
    find(&free).or_else(|| find(&seen)).unwrap_or(0)
}

/// The radius of the ring for this many people.
pub fn radius_of(people: f64) -> f32 {
    let p = people.clamp(LEAST, MOST);
    RING_PT + DECADE_PT * (p / LEAST).log10() as f32
}

/// The people for a radius of the ring: whole numbers with two digits that count.
pub fn people_at(radius: f32) -> f64 {
    let p = LEAST * 10f64.powf(f64::from((radius - RING_PT) / DECADE_PT));
    let p = p.clamp(LEAST, MOST);
    let unit = 10f64.powf(p.log10().floor() - 1.0).max(1.0);
    (p / unit).round() * unit
}

/// The people for a radius of the ring, from a place with `before` people. To the outside the number
/// never gets smaller, to the inside never larger, also when `before` is not on the scale.
pub fn people_for(radius: f32, before: f64) -> f64 {
    let people = people_at(radius);
    let start = radius_of(before);
    match radius.total_cmp(&start) {
        std::cmp::Ordering::Less => people.min(before),
        std::cmp::Ordering::Equal => before,
        std::cmp::Ordering::Greater => people.max(before),
    }
}

/// An angle from 0 to 360 degrees, in whole degrees.
pub fn whole_turn(deg: f64) -> f64 {
    deg.round().rem_euclid(360.0)
}

/// The direction on the ground for a turn: north first, then to the left.
fn way_of(turn_deg: f64) -> DVec2 {
    let (sin, cos) = turn_deg.to_radians().sin_cos();
    DVec2::new(-sin, cos)
}

/// The turn for a direction on the ground.
pub fn turn_of(way: DVec2) -> f64 {
    (-way.x).atan2(way.y).to_degrees()
}

impl Ring {
    /// The space that the ring and its handles need around the middle.
    pub fn reach(people: f64) -> f32 {
        radius_of(people) + STEM_PT + REACH_PT
    }

    /// The ring of the mark `m`. `turns`: the node draws houses and has the column for it. A
    /// handle goes to a side that is in the view and not under the `card`, or stays at its side in
    /// `held`.
    pub(super) fn of(
        cx: &mut ToolCx<'_>,
        m: &Mark,
        turns: bool,
        card: Option<Rect>,
        held: Option<Sides>,
    ) -> Option<Self> {
        let ground = cx.drape(m.pos);
        let middle = cx.map.project(ground)?;
        let radius = radius_of(m.people.unwrap_or(Kind::default().people()));
        let turn = turns.then(|| {
            let step = 40.0 * cx.map.metres_per_point(ground);
            let to = ground + (way_of(m.turn) * step).extend(0.0);
            let way = cx.map.project(to).map(|p| (p - middle).normalized());
            let way = way.filter(|w| w.is_finite() && *w != Vec2::ZERO);
            way.unwrap_or(vec2(0.0, -1.0)) * (radius + STEM_PT)
        });
        let size = vec2(radius, 0.0);
        let side = |first: Vec2| free_side(middle, first, cx.map.rect, card);
        let sides = held.unwrap_or_else(|| Sides {
            turn: turn.map_or(0, side),
            size: side(size),
        });
        Some(Self {
            middle,
            radius,
            turn: turn.map(|way| middle + rotated(way, sides.turn)),
            size: middle + rotated(size, sides.size),
            sides,
        })
    }

    /// The handle under `p`.
    pub fn part_at(&self, p: Pos2) -> Option<Part> {
        let away = |q: Pos2| q.distance(p);
        let parts = [(self.turn, Part::Turn), (Some(self.size), Part::Size)];
        let near = |(at, part): (Option<Pos2>, Part)| Some((away(at?), part));
        (parts.into_iter().filter_map(near))
            .filter(|(d, _)| *d <= REACH_PT)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, part)| part)
    }

    /// The ring and its handles; `hot` has the pointer.
    pub fn draw(&self, cx: &ToolCx<'_>, hot: Option<Part>) {
        let t = tokens(cx.ui.ctx());
        let painter = cx.painter();
        let dark = egui::Color32::from_black_alpha(150);
        let lines = [(4.5, dark), (2.5, t.accent)];
        for (wide, color) in lines {
            painter.circle_stroke(self.middle, self.radius, Stroke::new(wide, color));
        }
        if let Some(turn) = self.turn {
            let way = (turn - self.middle).normalized();
            let from = self.middle + way * (self.radius + 2.0);
            for (wide, color) in lines {
                painter.line_segment([from, turn], Stroke::new(wide, color));
            }
        }
        let size = (
            Some(self.size),
            Part::Size,
            Icon::Maximize,
            "Size of the settlement",
        );
        let turn = (self.turn, Part::Turn, Icon::Rotate, "Turn the settlement");
        for (at, part, icon, name) in [size, turn] {
            let Some(at) = at.filter(|p| cx.map.rect.contains(*p)) else {
                continue;
            };
            let on = hot == Some(part);
            let r = if on { KNOB_PT + 2.0 } else { KNOB_PT };
            painter.circle_filled(at, r + 2.5, dark);
            painter.circle(at, r, t.card, Stroke::new(2.0, t.accent));
            let place = Rect::from_center_size(at, Vec2::splat(2.0 * r));
            icons::paint(cx.ui, place, icon, 12.0, t.text);
            HitRegistry::register(
                cx.ui.ctx(),
                HitEntry::new(
                    name,
                    HitRole::Button,
                    Rect::from_center_size(at, Vec2::splat(2.0 * REACH_PT)),
                )
                .with_pane("viewport"),
            );
        }
    }
}

/// The outline of the drawing on the ground, and a line in the direction of the turn: a light
/// preview while a person drags, because the map follows only at the end.
pub(super) fn draw_outline(cx: &mut ToolCx<'_>, m: &Mark, turns: bool) {
    const CORNERS: usize = 48;
    let people = m.people.unwrap_or(Kind::default().people());
    let radius = DRAWN_M * people.max(1.0).powf(DRAWN_GROWTH);
    let ground = cx.drape(m.pos);
    let mut line: Vec<Pos2> = Vec::with_capacity(CORNERS + 1);
    for k in 0..=CORNERS {
        let way = way_of(360.0 * k as f64 / CORNERS as f64) * radius;
        line.extend(cx.map.project(ground + way.extend(0.0)));
    }
    let way = way_of(m.turn) * radius;
    let ends = [-way, way].map(|w| cx.map.project(ground + w.extend(0.0)));
    let painter = cx.painter();
    for (wide, color) in [
        (3.0, egui::Color32::from_black_alpha(150)),
        (1.5, egui::Color32::WHITE),
    ] {
        painter.extend(egui::Shape::dashed_line(
            &line,
            Stroke::new(wide, color),
            5.0,
            4.0,
        ));
        if let ([Some(a), Some(b)], true) = (ends, turns) {
            painter.extend(egui::Shape::dashed_line(
                &[a, b],
                Stroke::new(wide, color),
                5.0,
                4.0,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_is_a_scale_of_people() {
        for (people, kind) in [
            (40.0, Kind::Hamlet),
            (250.0, Kind::Village),
            (2000.0, Kind::Town),
            (20_000.0, Kind::City),
        ] {
            let back = people_at(radius_of(people));
            assert!((back / people - 1.0).abs() < 0.02, "{people} {back}");
            assert_eq!(Kind::of_people(back), kind);
        }
        assert_eq!(people_at(0.0), LEAST);
        assert_eq!(people_at(1e4), MOST);
        // a point of the screen is a small step
        let (a, b) = (people_at(80.0), people_at(81.0));
        assert!(b > a && b < 1.2 * a, "{a} {b}");
    }

    #[test]
    fn a_turn_is_an_angle_from_north_to_the_left() {
        for deg in [0.0, 30.0, 90.0, 200.0, 359.0] {
            assert_eq!(whole_turn(turn_of(way_of(deg))), deg);
        }
        assert!(way_of(90.0).distance(DVec2::new(-1.0, 0.0)) < 1e-9);
        assert_eq!(whole_turn(-90.0), 270.0);
        assert_eq!(whole_turn(359.8), 0.0);
    }

    #[test]
    fn the_handles_have_targets_of_28_points_that_do_not_cover_each_other() {
        let middle = Pos2::new(300.0, 300.0);
        let ring = Ring {
            middle,
            radius: 50.0,
            turn: Some(middle + vec2(50.0 + STEM_PT, 0.0)),
            size: middle + vec2(50.0, 0.0),
            sides: Sides { turn: 0, size: 0 },
        };
        assert_eq!(ring.part_at(ring.size - vec2(13.0, 0.0)), Some(Part::Size));
        assert_eq!(ring.part_at(ring.size + vec2(13.0, 0.0)), Some(Part::Size));
        let turn = ring.turn.unwrap();
        assert_eq!(ring.part_at(turn - vec2(13.0, 0.0)), Some(Part::Turn));
        assert_eq!(ring.part_at(middle), None);
        assert!(radius_of(1.0) - REACH_PT > REACH_PT, "the mark stays free");
    }

    #[test]
    fn the_handle_size_is_never_under_the_card() {
        let view = Rect::from_min_size(Pos2::ZERO, vec2(700.0, 500.0));
        let middle = Pos2::new(350.0, 250.0);
        let first = vec2(90.0, 0.0);
        let at = |middle, card| rotated(first, free_side(middle, first, view, card));
        assert_eq!(at(middle, None), first);
        let right = Rect::from_min_size(Pos2::new(376.0, 150.0), vec2(300.0, 180.0));
        assert_eq!(at(middle, Some(right)), -first);
        assert_eq!(at(Pos2::new(660.0, 250.0), None), -first);
    }

    #[test]
    fn the_handle_turn_is_always_in_the_view() {
        let view = Rect::from_min_size(Pos2::ZERO, vec2(700.0, 500.0));
        for deg in 0..36 {
            let first = Vec2::angled((10 * deg) as f32 * std::f32::consts::TAU / 360.0) * 120.0;
            for (x, y) in [(15.0, 15.0), (350.0, 60.0), (690.0, 250.0), (350.0, 480.0)] {
                let middle = Pos2::new(x, y);
                let p = middle + rotated(first, free_side(middle, first, view, None));
                let corner = x < 20.0;
                assert!(corner || view.contains(p), "{deg} {middle} {p}");
            }
        }
    }

    /// The field People takes numbers that the ring cannot give.
    #[test]
    fn a_drag_outward_never_makes_a_place_smaller() {
        for before in [1.0, 12.0, 12_345.0, 200_000.0, 1_000_000.0] {
            let r = radius_of(before);
            assert_eq!(people_for(r, before), before);
            for d in [0.2, 5.0, 60.0] {
                assert!(people_for(r + d, before) >= before, "{before} {d}");
                assert!(people_for(r - d, before) <= before, "{before} {d}");
            }
        }
        assert!(people_for(radius_of(2e5) + 8.0, 2e5) > 4e5);
    }

    /// The outline is the drawing of Settlements.
    #[test]
    fn the_outline_has_the_size_of_the_drawing() {
        use terrane_pack_resources::settle::draw::place;
        assert_eq!((DRAWN_M, DRAWN_GROWTH), (place::RADIUS_M, place::GROWTH));
    }
}
