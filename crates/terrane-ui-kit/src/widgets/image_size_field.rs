//! Two number fields for an image size, width x height in pixels, with their names above them.
//! The inspector and the Build tab show the same fields, so they look and work the same.
//!
//! A typed number counts on Enter or when the focus leaves the field, not at each digit: "800" is
//! then one change and not the sizes 8, 80 and 800. The click that takes the focus away can also
//! take the field away (another tab, another node). Then [`take_left_behind`] gives the number.

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::theme::tokens;
use crate::tokens::metrics;
use egui::{Align2, Context, DragValue, Id, Key, Rect, Sense, Ui, pos2, vec2};
use std::cell::Cell;
use std::ops::RangeInclusive;
use std::time::Duration;

/// The names of the two fields (also for scripts and screen readers).
pub const WIDTH_LABEL: &str = "Width, px";
pub const HEIGHT_LABEL: &str = "Height, px";
/// The sign between the fields.
const TIMES: &str = "x";
const TIMES_WIDTH: f32 = 12.0;
const GAP: f32 = 6.0;
/// Between a name and its field.
const NAME_GAP: f32 = 2.0;
/// Pixels for each point of a drag on a field.
const DRAG_SPEED: f64 = 4.0;

/// While the user types, the app looks this often for a field that went away.
const WATCH: Duration = Duration::from_millis(100);

/// A number that the user typed and that does not count yet.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Typed {
    field: Id,
    /// The size with the typed number.
    size: [u32; 2],
    /// The size that the fields showed.
    before: [u32; 2],
    /// The last pass that drew the field.
    pass: u64,
}

impl Default for Typed {
    fn default() -> Self {
        Self {
            field: Id::NULL,
            size: [0; 2],
            before: [0; 2],
            pass: 0,
        }
    }
}

fn typed_id() -> Id {
    Id::unique("terrane-image-size-typed")
}

/// The number that the user typed in a field that is not on the screen any more: the size before
/// and the new size. The app asks in each frame, and the answer comes one time.
pub fn take_left_behind(ctx: &Context) -> Option<([u32; 2], [u32; 2])> {
    let typed = ctx.data(|d| d.get_temp::<Typed>(typed_id()))?;
    if ctx.cumulative_pass_nr() <= typed.pass + 1 {
        ctx.request_repaint_after(WATCH);
        return None;
    }
    ctx.data_mut(|d| d.remove_temp::<Typed>(typed_id()));
    Some((typed.before, typed.size))
}

/// Draws the fields; returns the new size when one of them changed.
pub fn image_size_field(
    ui: &mut Ui,
    size: [u32; 2],
    range: RangeInclusive<u32>,
) -> Option<[u32; 2]> {
    let field_width =
        ((ui.available_width() - TIMES_WIDTH - 2.0 * GAP) / 2.0).max(metrics::MIN_TARGET);
    // Fixed places: the names are one row and the fields another, at exactly the same height.
    let names = ui.text_style_height(&egui::TextStyle::Body);
    let fields = metrics::CONTROL_HEIGHT_DENSE;
    let total = vec2(
        2.0 * field_width + TIMES_WIDTH + 2.0 * GAP,
        names + NAME_GAP + fields,
    );
    let (rect, _) = ui.allocate_exact_size(total, Sense::hover());
    let second = rect.left() + field_width + TIMES_WIDTH + 2.0 * GAP;
    let color = tokens(ui.ctx()).text_secondary;
    let row = rect.top() + names + NAME_GAP;
    let texts = [
        (
            rect.left(),
            rect.top() + names / 2.0,
            Align2::LEFT_CENTER,
            WIDTH_LABEL,
        ),
        (
            second,
            rect.top() + names / 2.0,
            Align2::LEFT_CENTER,
            HEIGHT_LABEL,
        ),
        (
            second - GAP - TIMES_WIDTH / 2.0,
            row + fields / 2.0,
            Align2::CENTER_CENTER,
            TIMES,
        ),
    ];
    for (x, y, align, text) in texts {
        let font = TextRole::Caption.font();
        ui.painter().text(pos2(x, y), align, text, font, color);
    }
    let field = |x| Rect::from_min_size(pos2(x, row), vec2(field_width, fields));
    let width = number(ui, WIDTH_LABEL, size, 0, range.clone(), field(rect.left()));
    let height = number(ui, HEIGHT_LABEL, size, 1, range, field(second));
    width.or(height).filter(|new| *new != size)
}

/// The field of side `side` (0 the width, 1 the height); returns the size with its new number.
fn number(
    ui: &mut Ui,
    label: &str,
    size: [u32; 2],
    side: usize,
    range: RangeInclusive<u32>,
    rect: Rect,
) -> Option<[u32; 2]> {
    let shown = f64::from(size[side]);
    let new = Cell::new(None);
    // the text changed in this frame, and whether it is a number
    let text = Cell::new(None);
    // The range counts only for what the user types or drags: a size that comes from a world
    // outside it is shown as it is.
    let drag = DragValue::from_get_set(|v| {
        if v.is_some() {
            new.set(v);
        }
        shown
    })
    .custom_parser(|t| {
        let number = parse(t);
        text.set(Some(number.is_some()));
        number
    })
    .range(f64::from(*range.start())..=f64::from(*range.end()))
    .clamp_existing_to_range(false)
    .max_decimals(0)
    .speed(DRAG_SPEED);
    let field = ui.put(rect, drag).accessible_name(label);
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(label, HitRole::NumberField, &field)
            .with_value(size[side].to_string()),
    );

    let with = |v: f64| {
        let mut s = size;
        s[side] = v.round() as u32;
        s
    };
    let typed = ui.data(|d| d.get_temp::<Typed>(typed_id()));
    let mine = typed.filter(|t| t.field == field.id && t.before == size);
    let forget = || ui.data_mut(|d| d.remove_temp::<Typed>(typed_id()));
    if field.has_focus() && (text.get().is_some() || new.get().is_none()) {
        // The user types: remember the number, it counts later.
        let before = size;
        let pass = ui.ctx().cumulative_pass_nr(); // not inside `data_mut`: both lock the context
        let size = match (text.get(), new.get()) {
            (Some(true), Some(v)) => Some(with(v)),
            (Some(false), _) => None,
            _ => mine.map(|t| t.size),
        };
        match size {
            Some(new) => ui.data_mut(|d| {
                d.insert_temp(
                    typed_id(),
                    Typed {
                        field: field.id,
                        size: new,
                        before,
                        pass,
                    },
                );
            }),
            None if mine.is_some() => {
                forget();
            }
            None => {}
        }
        return None;
    }
    if mine.is_some() {
        forget();
    }
    let cancelled = ui.input(|i| i.key_pressed(Key::Escape));
    let left = mine.filter(|_| !cancelled).map(|t| t.size);
    new.get().map(with).or(left)
}

/// The number in `text`; spaces do not count ("16 000").
fn parse(text: &str) -> Option<f64> {
    let digits: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    digits.parse().ok().filter(|v: &f64| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};

    /// A window with the fields, which `visible` can take away.
    struct Window {
        ctx: Context,
        size: [u32; 2],
        visible: bool,
        time: f64,
        left_behind: Vec<([u32; 2], [u32; 2])>,
    }

    impl Window {
        fn new() -> Self {
            let ctx = Context::default();
            Theme::default().apply(&ctx);
            let mut w = Self {
                ctx,
                size: [1024, 768],
                visible: true,
                time: 0.0,
                left_behind: Vec::new(),
            };
            w.frame(vec![]);
            w
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 0.02;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300.0, 200.0))),
                time: Some(self.time),
                events,
                ..RawInput::default()
            };
            let ctx = self.ctx.clone();
            let mut out = ctx.run_ui(input, |ui| {
                self.left_behind.extend(take_left_behind(ui.ctx()));
                if self.visible
                    && let Some(new) = image_size_field(ui, self.size, 16..=262_144)
                {
                    self.size = new;
                }
            });
            out.textures_delta.clear();
        }

        fn click(&mut self, pos: Pos2) {
            self.frame(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::default(),
                }]);
            }
            self.frame(vec![]);
        }

        fn click_field(&mut self, label: &str) {
            let pos = HitRegistry::frame(&self.ctx)
                .by_label(label)
                .expect(label)
                .center();
            self.click(pos);
        }

        /// The click selected the old number, so the text replaces it.
        fn type_text(&mut self, text: &str) {
            for c in text.chars() {
                self.frame(vec![Event::Text(c.to_string())]);
            }
        }

        fn key(&mut self, key: Key) {
            for pressed in [true, false] {
                self.frame(vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::default(),
                }]);
            }
            self.frame(vec![]);
        }
    }

    #[test]
    fn a_number_counts_on_enter_and_on_a_click_beside_the_field() {
        let mut w = Window::new();
        w.click_field(WIDTH_LABEL);
        w.type_text("800");
        assert_eq!(w.size, [1024, 768], "not at each digit");
        w.key(Key::Enter);
        assert_eq!(w.size, [800, 768]);
        w.click_field(HEIGHT_LABEL);
        w.type_text("600");
        w.click(pos2(150.0, 180.0));
        assert_eq!(w.size, [800, 600]);
        assert!(w.left_behind.is_empty());
    }

    #[test]
    fn escape_and_text_that_is_no_number_change_nothing() {
        let mut w = Window::new();
        w.click_field(WIDTH_LABEL);
        w.type_text("800");
        w.key(Key::Escape);
        assert_eq!(w.size, [1024, 768]);
        for text in ["abc", "8 x 6", "NaN", "inf", "80x"] {
            w.click_field(WIDTH_LABEL);
            w.type_text(text);
            w.key(Key::Enter);
            assert_eq!(w.size, [1024, 768], "{text}");
        }
        assert!(w.left_behind.is_empty());
    }

    #[test]
    fn a_number_of_a_field_that_goes_away_is_not_lost() {
        for (label, new) in [(WIDTH_LABEL, [800, 768]), (HEIGHT_LABEL, [1024, 800])] {
            let mut w = Window::new();
            w.click_field(label);
            w.type_text("800");
            w.visible = false;
            for _ in 0..5 {
                w.frame(vec![]);
            }
            assert_eq!(w.left_behind, [([1024, 768], new)], "one time");
        }
        // an open field without a new number leaves nothing
        let mut w = Window::new();
        w.click_field(WIDTH_LABEL);
        w.visible = false;
        for _ in 0..5 {
            w.frame(vec![]);
        }
        assert!(w.left_behind.is_empty());
    }
}
