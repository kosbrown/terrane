//! The color of a node card: how much of the color of its category the card shows.
//!
//! [`TINT`] picks one of the variants. In each of them the texts keep a contrast of at least 4.5:1
//! in both themes, the category also stands as a word at the bottom of the card, and a bypassed
//! card has no tint, so that it looks switched off. For a test of another variant, set the
//! environment variable `TERRANE_CARD_TINT` to `bar`, `card`, `header` or `edge`.

use std::collections::HashMap;
use std::sync::OnceLock;

use egui::Color32;
use terrane_ui_kit::tokens::{Status, Tokens, contrast_ratio, metrics, mix};

use crate::model::HEADER_H;

/// How a card shows its category.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    /// A thin bar at the top, and no tint.
    Bar,
    /// A strong tint of the whole card under that bar.
    Card,
    /// The header in the color, and a light tint.
    Header,
    /// A strong left edge and a colored border, and a tint.
    Edge,
}

/// The variant of the app.
pub const TINT: Tint = Tint::Header;

impl Tint {
    pub const ALL: [Tint; 4] = [Tint::Bar, Tint::Card, Tint::Header, Tint::Edge];

    fn word(self) -> &'static str {
        match self {
            Tint::Bar => "bar",
            Tint::Card => "card",
            Tint::Header => "header",
            Tint::Edge => "edge",
        }
    }

    /// [`TINT`], or the variant that the environment asks for.
    pub fn current() -> Tint {
        static CHOSEN: OnceLock<Tint> = OnceLock::new();
        *CHOSEN.get_or_init(|| {
            let word = std::env::var("TERRANE_CARD_TINT").unwrap_or_default();
            let named = Self::ALL.into_iter().find(|t| t.word() == word);
            named.unwrap_or(TINT)
        })
    }
}

/// The least contrast of the texts on a card.
pub const TEXT_CONTRAST: f32 = 4.5;
/// Width of the left edge of [`Tint::Edge`], canvas units.
pub const EDGE_W: f32 = 5.0;

/// The colors of one card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The theme for what is drawn on the card: its card color is the tinted one.
    pub tokens: Tokens,
    /// The color at the top of the card, and its height in canvas units (0: none).
    pub top: Color32,
    pub top_h: f32,
    /// The color of the left edge.
    pub edge: Option<Color32>,
    pub border: Color32,
    pub border_w: f32,
    /// The title and the main choice after it.
    pub title: Color32,
    pub choice: Color32,
    /// The names of the ports.
    pub ports: Color32,
    /// The status word needs a plate, because the header has a strong color.
    pub plate: bool,
}

impl Look {
    /// The look of a card of the category color `cat`; `muted` for a bypassed node.
    pub fn new(t: &Tokens, cat: Color32, tint: Tint, muted: bool) -> Self {
        let s = &t.graph.card;
        let plain = Look {
            tokens: *t,
            top: cat,
            top_h: metrics::CATEGORY_BAR,
            edge: None,
            border: t.control_border,
            border_w: s.border_w,
            title: t.text,
            choice: t.text_secondary,
            ports: if s.quiet_ports {
                t.text_secondary
            } else {
                t.text
            },
            plate: false,
        };
        let tinted = |most: f32| Tokens {
            card: tinted(t, cat, most),
            ..*t
        };
        match tint {
            _ if muted => plain,
            Tint::Bar => plain,
            Tint::Card => Look {
                tokens: tinted(0.34),
                border: mix(t.control_border, cat, 0.35),
                ..plain
            },
            Tint::Header => {
                let top = mix(t.card, cat, s.band);
                let ink = if s.plain_title { t.text } else { ink(top) };
                Look {
                    tokens: tinted(s.body),
                    top,
                    top_h: HEADER_H,
                    border: mix(t.control_border, cat, s.border),
                    title: ink,
                    choice: ink,
                    plate: true,
                    ..plain
                }
            }
            Tint::Edge => Look {
                tokens: tinted(0.18),
                top_h: 0.0,
                edge: Some(cat),
                border: mix(t.control_border, cat, 0.7),
                ..plain
            },
        }
    }
}

/// The looks made so far: a graph has many cards and few categories.
#[derive(Default)]
pub struct Looks {
    theme: Option<Tokens>,
    made: HashMap<(Color32, bool), Look>,
}

impl Looks {
    /// [`Look::new`] for the variant of the app.
    pub fn of(&mut self, t: &Tokens, cat: Color32, muted: bool) -> Look {
        if self.theme != Some(*t) {
            self.theme = Some(*t);
            self.made.clear();
        }
        let new = || Look::new(t, cat, Tint::current(), muted);
        *self.made.entry((cat, muted)).or_insert_with(new)
    }
}

/// White where it reads, else black. One of them always has 4.5:1.
fn ink(on: Color32) -> Color32 {
    if contrast_ratio(Color32::WHITE, on) >= TEXT_CONTRAST {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

/// The card color with at most `most` of `cat`: less when a text on it would have too little
/// contrast.
fn tinted(t: &Tokens, cat: Color32, most: f32) -> Color32 {
    let reads = |card: Color32| {
        let status = Status::ALL.map(|s| t.status_text(s));
        let texts = [t.text, t.text_secondary, t.accent_text]
            .into_iter()
            .chain(status);
        texts
            .into_iter()
            .all(|c| contrast_ratio(c, card) >= TEXT_CONTRAST)
    };
    (0..=20)
        .map(|i| mix(t.card, cat, most * (1.0 - i as f32 / 20.0)))
        .find(|c| reads(*c))
        .unwrap_or(t.card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::category_color;
    use terrane_ui_kit::tokens::AccentPreset;

    const CATEGORIES: [&str; 14] = [
        "landform",
        "erosion",
        "water",
        "ice",
        "rock",
        "route",
        "color",
        "life",
        "mask",
        "resources",
        "output",
        "render",
        "basic",
        "unknown",
    ];

    fn themes() -> Vec<Tokens> {
        let both = [Tokens::dark(), Tokens::light()];
        let accents = both
            .iter()
            .flat_map(|t| AccentPreset::ALL.map(|a| t.with_accent(a)));
        accents
            .chain([Tokens::neon()])
            .flat_map(|t| [t, t.with_increased_contrast()])
            .collect()
    }

    fn check(what: &str, text: Color32, on: Color32) {
        let c = contrast_ratio(text, on);
        assert!(c >= TEXT_CONTRAST, "{what}: {c}");
    }

    #[test]
    fn every_text_on_a_card_has_contrast() {
        for t in themes() {
            for cat in CATEGORIES {
                for tint in Tint::ALL {
                    let what = format!("{cat}, {tint:?}, dark {}", t.dark);
                    let l = Look::new(&t, category_color(&t, cat), tint, false);
                    let card = l.tokens.card;
                    check(&what, t.text, card);
                    check(&what, t.text_secondary, card);
                    for s in Status::ALL {
                        check(&what, t.status_text(s), if l.plate { t.card } else { card });
                        check(&what, t.status_text(s), card);
                    }
                    let head = if l.top_h > metrics::CATEGORY_BAR {
                        l.top
                    } else {
                        card
                    };
                    check(&what, l.title, head);
                    check(&what, l.choice, head);
                    check(&what, l.ports, card);
                }
            }
        }
    }

    #[test]
    fn a_tint_can_be_seen_and_a_bypassed_card_has_none() {
        for t in [Tokens::dark(), Tokens::light(), Tokens::neon()] {
            let apart = |a: Color32, b: Color32| {
                let d = |x: u8, y: u8| i32::from(x.abs_diff(y));
                d(a.r(), b.r()) + d(a.g(), b.g()) + d(a.b(), b.b())
            };
            for cat in [
                "landform",
                "erosion",
                "water",
                "resources",
                "route",
                "color",
            ] {
                let (c, s) = (category_color(&t, cat), t.graph.card);
                for tint in [Tint::Card, Tint::Header, Tint::Edge] {
                    let l = Look::new(&t, c, tint, false);
                    assert!(
                        apart(l.tokens.card, t.card) >= if s.body < 0.1 { 6 } else { 15 },
                        "{cat} {tint:?} {}",
                        t.dark
                    );
                    assert_eq!(Look::new(&t, c, tint, true).tokens.card, t.card);
                }
                // the selection ring can be seen on the graph around each card
                assert!(contrast_ratio(t.accent, t.canvas) >= 3.0);
            }
        }
    }
}
