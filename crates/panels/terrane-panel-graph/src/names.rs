//! The names of the ports of a card, so that they can always be read: an input and an output
//! share a row only when both names fit beside each other. An output that does not fit goes to
//! the next row that has room.
//!
//! The layout of a card is made without the fonts, so this module has its own table of the
//! letter widths; `tests/port_names.rs` compares it with the drawn text of every node.

use terrane_core::spec::NodeSpec;

use crate::model::{self, CARD_W, PortInfo, Side};

/// From the edge of the card to a port name.
pub const INSET: f32 = 10.0;
/// The least space between two names on one row.
pub const GAP: f32 = 10.0;
/// The room for the names of one row.
pub const ROOM: f32 = CARD_W - 2.0 * INSET - GAP;
/// The width of a letter that is not in [`WIDTHS`].
const OTHER: f32 = 11.0;
/// The widths of the characters from the space to `~`: Inter Regular at 11 px.
#[rustfmt::skip]
const WIDTHS: [f32; 95] = [
    3.10, 3.17, 5.13, 6.97, 7.06, 10.81, 7.09, 3.30, 4.02, 4.02, 5.52, 7.28,
    3.17, 5.06, 3.17, 3.97, 6.94, 4.48, 6.71, 6.80, 7.11, 6.69, 6.83, 6.23,
    6.81, 6.83, 3.17, 3.32, 7.28, 7.28, 7.28, 5.63, 10.63, 7.59, 7.20, 8.04,
    7.94, 6.62, 6.50, 8.21, 8.18, 2.96, 6.29, 7.40, 6.22, 9.94, 8.29, 8.42,
    7.03, 8.42, 7.08, 7.06, 7.11, 8.19, 7.59, 10.84, 7.51, 7.47, 6.92, 4.02,
    3.97, 4.02, 5.19, 5.02, 3.56, 6.18, 6.74, 6.29, 6.74, 6.42, 4.08, 6.75,
    6.51, 2.67, 2.67, 6.04, 2.67, 9.64, 6.50, 6.60, 6.74, 6.74, 4.15, 5.81,
    3.60, 6.51, 6.19, 9.01, 6.01, 6.19, 6.08, 4.69, 3.66, 4.69, 7.28,
];

/// The width of `text` in the size of the port names, in canvas units.
pub fn width(text: &str) -> f32 {
    let of = |c: char| {
        let i = (c as usize).checked_sub(' ' as usize)?;
        WIDTHS.get(i).copied()
    };
    text.chars().map(|c| of(c).unwrap_or(OTHER)).sum()
}

/// The name that a card draws: an open required input has a star.
pub fn drawn(p: &PortInfo, wired: bool) -> String {
    if p.required && !wired && p.side == Side::In {
        format!("{} *", p.label)
    } else {
        p.label.to_string()
    }
}

/// The widest name of a port: no port moves when its wire comes or goes.
fn widest(p: &PortInfo) -> f32 {
    width(&drawn(p, false))
}

/// The port rows of a card while it is laid out: the widths of the names at the left and at the
/// right.
#[derive(Default)]
pub struct Rows {
    sides: [Vec<Option<f32>>; 2],
}

impl Rows {
    /// Put `p` on the first row below the other ports of its side where its name fits.
    pub fn place(&mut self, p: &PortInfo) -> usize {
        let w = widest(p);
        let [ins, outs] = &mut self.sides;
        let (own, other) = match p.side {
            Side::In => (ins, outs),
            Side::Out => (outs, ins),
        };
        while let Some(Some(o)) = other.get(own.len())
            && o + w > ROOM
        {
            own.push(None);
        }
        own.push(Some(w));
        own.len() - 1
    }

    /// The number of rows.
    pub fn count(&self) -> usize {
        self.sides[0].len().max(self.sides[1].len())
    }
}

/// The most rows that a card of `spec` can have.
pub fn most_rows(spec: &NodeSpec) -> usize {
    let side = |s| {
        let ports = model::ports(spec, s);
        let w = ports.iter().map(widest).fold(0.0, f32::max);
        (ports.len(), w)
    };
    let ((ins, a), (outs, b)) = (side(Side::In), side(Side::Out));
    if a + b > ROOM {
        ins + outs
    } else {
        ins.max(outs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::data::PortKind;
    use terrane_core::spec::{InputSpec, OutputSpec};

    static LONG: NodeSpec = NodeSpec {
        inputs: &[
            InputSpec::new("a", "Height", PortKind::Height),
            InputSpec::new("b", "Harbours and Passes", PortKind::Points).optional(),
            InputSpec::new("c", "Soil", PortKind::Mask).optional(),
        ],
        outputs: &[
            OutputSpec::new("m", "Map", PortKind::Color),
            OutputSpec::new("n", "Natural Ways", PortKind::Mask),
            OutputSpec::new("t", "Total", PortKind::Mask),
        ],
        ..NodeSpec::new("t.long", "Long", "resources")
    };

    #[test]
    fn a_name_that_does_not_fit_goes_to_the_next_row() {
        let show = model::Show {
            preview: false,
            open: true,
        };
        for first in [&["a", "m"][..], &["a", "b", "m", "n"], &[]] {
            let l = model::layout(Some(&LONG), show, |p| first.contains(&p.id));
            let row = |side, id: &str| l.placed(side, id).map(|p| p.row);
            assert_eq!(row(Side::In, "b"), Some(1));
            assert_eq!(row(Side::Out, "m"), Some(0));
            assert_eq!(row(Side::Out, "n"), Some(2), "beside Soil");
            assert_eq!(row(Side::Out, "t"), Some(3));
            assert_eq!(l.rows, 4);
            assert!(l.rows <= most_rows(&LONG));
        }
    }
}
