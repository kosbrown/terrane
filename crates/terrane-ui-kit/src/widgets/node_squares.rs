//! One small square for each node of a running preview or build, with "52 of 131 nodes" beside it.
//!
//! Flat design: sharp corners, one solid colour with a 1 pt line inside the edge, no gradient,
//! no shadow. The line is the colour of the state (grey: not calculated yet, blue: calculating
//! now, the node's category colour: finished, red: failed or waiting for a failed node); the
//! fill is a darker tone of it. In the dark theme a failed square is full red with a white line,
//! because dark red is too near the finished Color nodes. The words beside the squares say how many nodes are finished, so
//! colour is not the only signal. The blue of a square that calculates fills it from the bottom to
//! the top, as far as the node is.
//!
//! The place is a pure function of the free space ([`in_bar`], [`in_status`], [`over_view`]). Every edge is on
//! a whole pixel and the squares are one mesh without smoothing, so they stay crisp at every
//! scale factor. Drawing only: nothing here takes pointer or key input.

use egui::{Color32, CornerRadius, Mesh, Painter, Pos2, Rangef, Rect, Vec2, pos2, vec2};

use crate::fonts::TextRole;
use crate::tokens::{Tokens, metrics, mix};

/// Gap between two squares, and the width of the line inside their edge.
const LINE: f32 = 1.0;
/// Most rows in the bar.
pub const BAR_ROWS: usize = 3;
/// The smallest square: the line stays visible around its fill.
pub const MIN_SIDE: f32 = 5.0;
/// The smallest square in the status bar, which is lower than the bar of the graph.
pub const STATUS_MIN_SIDE: f32 = 4.0;
/// The squares of a bar, the best first: for at most so many nodes, the side and the rows.
type Sizes = &'static [(usize, f32, usize)];
const BAR_SIZES: Sizes = &[
    (16, 12.0, 1),
    (16, 11.0, 1),
    (16, 10.0, 1),
    (16, 9.0, 1),
    (16, 8.0, 1),
    (48, 9.0, 2),
    (48, 8.0, 2),
    (48, 7.0, 2),
    (usize::MAX, 7.0, BAR_ROWS),
    (usize::MAX, 6.0, BAR_ROWS),
    (usize::MAX, MIN_SIDE, BAR_ROWS),
];
/// Two rows of 5 pt come after three: at some scale factors only two fit in the height.
const STATUS_SIZES: Sizes = &[
    (16, 12.0, 1),
    (16, 11.0, 1),
    (16, 10.0, 1),
    (16, 9.0, 1),
    (16, 8.0, 1),
    (48, 8.0, 2),
    (48, 7.0, 2),
    (usize::MAX, 6.0, 2),
    (usize::MAX, 5.0, BAR_ROWS),
    (usize::MAX, 5.0, 2),
    (usize::MAX, STATUS_MIN_SIDE, BAR_ROWS),
];
/// Free space at both ends of the bar's free part.
pub const BAR_PAD: f32 = 12.0;
/// Between the squares and the words.
const TEXT_GAP: f32 = 10.0;
/// With fewer squares than this, one square for several nodes says nothing useful.
const MIN_COUNT: usize = 12;
/// Side of the squares and most columns over the 3D view.
pub const VIEW_SIDE: f32 = 12.0;
pub const VIEW_COLS: usize = 33;
/// Inner margin of the plate over the 3D view, and the gap to its words.
const PLATE_PAD: Vec2 = vec2(12.0, 8.0);
const PLATE_TEXT_GAP: f32 = 6.0;
/// From the plate to the left and right edges of the view, and to other parts on it.
const PLATE_EDGE: f32 = 12.0;
const PLATE_GAP: f32 = 8.0;
/// A 3D view that is lower than this has no place for the plate. The lowest pane of the window
/// (240 pt) has a picture of 192 pt under its toolbar.
const VIEW_MIN_H: f32 = 192.0;

/// What a square shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Square {
    /// Not calculated yet.
    Waiting,
    /// Calculating now: the finished part, percent.
    Running(u8),
    /// Finished: the category colour of the node.
    Done(Color32),
    /// Failed, or waiting for a node that failed.
    Failed,
}

/// The fill and the line of a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SquareColors {
    pub fill: Color32,
    /// The part above the fill of a square that calculates, when it is not the fill.
    pub rest: Color32,
    pub line: Color32,
}

/// The colours of `s`. `pulse` is the place in the soft pulse of a running square (0 dark, 1
/// light); `None` is the still blue without animations. Blue means "calculating now", so it
/// stays blue with every accent colour of the user.
pub fn colors(t: &Tokens, s: Square, pulse: Option<f32>) -> SquareColors {
    let style = &t.graph.squares;
    let flat = |fill: Color32, line: Color32| SquareColors {
        fill,
        rest: fill,
        line,
    };
    let darker = |line: Color32| flat(mix(line, Color32::BLACK, style.shade), line);
    match s {
        Square::Waiting => {
            let [fill, line] = style.waiting;
            flat(fill, line)
        }
        Square::Running(_) => {
            let [low, high, line] = style.running;
            let fill = mix(low, high, pulse.unwrap_or(0.25));
            SquareColors {
                fill,
                // a dark blue that pulses too: a node that tells nothing still shows that it works
                rest: mix(style.waiting[0], fill, REST),
                line,
            }
        }
        Square::Done(c) => darker(c),
        Square::Failed => match style.failed_line {
            Some(line) => flat(t.error, line),
            None => darker(t.error),
        },
    }
}

/// How blue the part above the fill of a square that calculates is.
const REST: f32 = 0.2;

/// The top of the fill of a square with the inside `r` that is `percent` full, on a whole pixel.
/// A begun square shows one pixel, and only a finished one is full.
pub fn fill_top(r: Rect, percent: u8, ppp: f32) -> f32 {
    let px = (r.height() * ppp).round();
    let most = (px - 1.0).max(1.0);
    let full = (px * f32::from(percent.min(100)) / 100.0).round();
    r.bottom() - full.clamp(f32::from(percent.min(1)), most) / ppp
}

/// The pulse at time `now` in seconds: 0.9 s to the light end and 0.9 s back.
pub fn pulse(now: f64) -> f32 {
    let turn = (now / 1.8).rem_euclid(1.0);
    (0.5 - 0.5 * (turn * std::f64::consts::TAU).cos()) as f32
}

/// "52 of 131 nodes".
pub fn text(done: usize, nodes: usize) -> String {
    format!("{done} of {nodes} nodes")
}

/// Where the squares and their words are, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SquaresLayout {
    /// The left top corner of the first square.
    pub origin: Pos2,
    pub side: f32,
    pub gap: f32,
    pub cols: usize,
    pub rows: usize,
    /// Squares, and the nodes that one square stands for.
    pub count: usize,
    pub per: usize,
    /// Place of the words (their widest form).
    pub text: Rect,
    /// The plate over the 3D view; the bar has none.
    pub plate: Option<Rect>,
}

impl SquaresLayout {
    /// Square `i`; the rows fill from the left.
    pub fn square(&self, i: usize) -> Rect {
        let step = self.side + self.gap;
        let (col, row) = (i % self.cols.max(1), i / self.cols.max(1));
        let min = self.origin + vec2(col as f32 * step, row as f32 * step);
        Rect::from_min_size(min, Vec2::splat(self.side))
    }

    /// The squares without their words.
    pub fn grid(&self) -> Rect {
        Rect::from_min_size(
            self.origin,
            vec2(
                span(self.cols, self.side, self.gap),
                span(self.rows, self.side, self.gap),
            ),
        )
    }

    /// Everything that is drawn.
    pub fn rect(&self) -> Rect {
        self.grid()
            .union(self.text)
            .union(self.plate.unwrap_or(self.text))
    }
}

/// The length of `n` squares with their gaps.
fn span(n: usize, side: f32, gap: f32) -> f32 {
    n as f32 * (side + gap) - gap
}

/// How many squares fit in `room`.
fn fits(room: f32, side: f32, gap: f32) -> usize {
    ((room + gap) / (side + gap) + 1e-3).floor().max(0.0) as usize
}

/// `side` and the gap on whole pixels (never smaller than asked).
fn cell(side: f32, ppp: f32) -> (f32, f32) {
    ((side * ppp - 1e-3).ceil() / ppp, line_px(ppp) / ppp)
}

fn line_px(ppp: f32) -> f32 {
    (LINE * ppp).round().max(1.0)
}

fn snap(p: Pos2, ppp: f32) -> Pos2 {
    pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp)
}

/// The place in the `free` part of the bar with the Graph and Stack tabs: at its left end, in
/// the middle of its height. `words` is the size of the widest text. A small graph has one row
/// of larger squares, a large one up to [`BAR_ROWS`] rows of small ones; with less space the
/// squares get smaller, then each stands for several nodes. `None` when that says nothing
/// useful.
pub fn in_bar(free: Rect, nodes: usize, words: Vec2, ppp: f32) -> Option<SquaresLayout> {
    in_row(free, nodes, words, ppp, BAR_SIZES, MIN_SIDE)
}

/// As [`in_bar`], with the smaller squares of the status bar.
pub fn in_status(free: Rect, nodes: usize, words: Vec2, ppp: f32) -> Option<SquaresLayout> {
    in_row(free, nodes, words, ppp, STATUS_SIZES, STATUS_MIN_SIDE)
}

fn in_row(
    free: Rect,
    nodes: usize,
    words: Vec2,
    ppp: f32,
    sizes: Sizes,
    min_side: f32,
) -> Option<SquaresLayout> {
    let room = free.width() - 2.0 * BAR_PAD - TEXT_GAP - words.x;
    if nodes == 0 || room <= 0.0 || free.height() < words.y {
        return None;
    }
    let fit = sizes
        .iter()
        .filter(|(most, _, _)| nodes <= *most)
        .map(|(_, side, rows)| (cell(*side, ppp), *rows))
        .find(|((side, gap), rows)| {
            fits(free.height(), *side, *gap) >= *rows && fits(room, *side, *gap) * rows >= nodes
        });
    let ((side, gap), rows, per) = match fit {
        Some((c, rows)) => (c, rows, 1),
        None => {
            let (side, gap) = cell(min_side, ppp);
            let rows = fits(free.height(), side, gap).min(BAR_ROWS);
            let most = fits(room, side, gap) * rows;
            if most < MIN_COUNT || nodes <= MIN_COUNT {
                return None;
            }
            ((side, gap), rows, nodes.div_ceil(most))
        }
    };
    let count = nodes.div_ceil(per);
    let cols = count.div_ceil(rows);
    let rows = count.div_ceil(cols);
    let left = free.left() + BAR_PAD;
    let mid = free.center().y;
    let origin = snap(pos2(left, mid - span(rows, side, gap) / 2.0), ppp);
    let text_x = origin.x + span(cols, side, gap) + TEXT_GAP;
    Some(SquaresLayout {
        origin,
        side,
        gap,
        cols,
        rows,
        count,
        per,
        text: Rect::from_min_size(snap(pos2(text_x, mid - words.y / 2.0), ppp), words),
        plate: None,
    })
}

/// The place over the 3D view `view`: a plate at the bottom centre that ends at `bottom` (above
/// the captions and the bar of the tool), never higher than a quarter of the view (one row of
/// squares always has space, also when it is a little higher). The words are
/// under the squares. In a small view the plate gets narrower and moves aside for `others`, the
/// parts of the view that must stay visible.
pub fn over_view(
    view: Rect,
    bottom: f32,
    others: &[Rect],
    nodes: usize,
    words: Vec2,
    ppp: f32,
) -> Option<SquaresLayout> {
    let place = |free: Rangef| plate(view, bottom, free, nodes, words, ppp);
    let all = view.x_range().shrink(PLATE_EDGE);
    let first = place(all)?;
    let hit = |l: &SquaresLayout| others.iter().any(|o| o.intersects(l.rect()));
    if !hit(&first) {
        return Some(first);
    }
    // the free part beside everything that the highest plate can reach
    let band = Rangef::new(bottom - plate_max_h(view, words, ppp), bottom);
    let mut free = all;
    for o in others.iter().filter(|o| o.y_range().intersects(band)) {
        if o.center().x < view.center().x {
            free.min = free.min.max(o.right() + PLATE_GAP);
        } else {
            free.max = free.max.min(o.left() - PLATE_GAP);
        }
    }
    place(free).filter(|l| !hit(l))
}

/// The space of the plate beside its rows of squares.
fn plate_head(words: Vec2) -> f32 {
    2.0 * PLATE_PAD.y + PLATE_TEXT_GAP + words.y
}

/// The highest plate: a quarter of the view, or one row of squares in the lowest views. One pixel
/// more than the row: the plate is put on whole pixels.
fn plate_max_h(view: Rect, words: Vec2, ppp: f32) -> f32 {
    let (side, _) = cell(VIEW_SIDE, ppp);
    (view.height() / 4.0).max(plate_head(words) + side + 1.0 / ppp)
}

/// The plate of [`over_view`] in the `free` columns, as near to the centre as it can be.
fn plate(
    view: Rect,
    bottom: f32,
    free: Rangef,
    nodes: usize,
    words: Vec2,
    ppp: f32,
) -> Option<SquaresLayout> {
    let (side, gap) = cell(VIEW_SIDE, ppp);
    let room = free.max - free.min - 2.0 * PLATE_PAD.x;
    let most_cols = fits(room, side, gap).min(VIEW_COLS);
    let head = plate_head(words);
    // one pixel less: the plate is put on whole pixels
    let rows_h = plate_max_h(view, words, ppp) - head - 1.0 / ppp;
    // the row itself must not get lost in the rounding
    let most_rows = fits(rows_h + 0.01, side, gap);
    let few = most_cols < nodes.min(MIN_COUNT) || words.x > room;
    if nodes == 0 || few || most_rows == 0 || view.height() < VIEW_MIN_H {
        return None;
    }
    let per = nodes.div_ceil(most_cols * most_rows);
    let count = nodes.div_ceil(per);
    let cols = count.min(most_cols);
    let rows = count.div_ceil(cols);
    let grid = vec2(span(cols, side, gap), span(rows, side, gap));
    let size = vec2(grid.x.max(words.x) + 2.0 * PLATE_PAD.x, grid.y + head);
    let left = (view.center().x - size.x / 2.0)
        .min(free.max - size.x)
        .max(free.min);
    let corner = snap(pos2(left, bottom - size.y), ppp);
    let plate = Rect::from_min_size(corner, size);
    let at = |w: f32, y: f32| snap(pos2(plate.center().x - w / 2.0, y), ppp);
    let origin = at(grid.x, plate.top() + PLATE_PAD.y);
    let text = at(words.x, origin.y + grid.y + PLATE_TEXT_GAP);
    Some(SquaresLayout {
        origin,
        side,
        gap,
        cols,
        rows,
        count,
        per,
        text: Rect::from_min_size(text, words),
        plate: Some(plate),
    })
}

/// What one square shows for the nodes of `group`: a failure first, then work that began and is
/// not finished, and the most frequent colour when every node is finished.
pub fn merged(group: &[Square]) -> Square {
    if group.contains(&Square::Failed) {
        return Square::Failed;
    }
    if group.iter().all(|s| *s == Square::Waiting) {
        return Square::Waiting;
    }
    let colors: Vec<Color32> = group
        .iter()
        .filter_map(|s| match s {
            Square::Done(c) => Some(*c),
            _ => None,
        })
        .collect();
    if colors.len() < group.len() {
        let part = |s: &Square| match s {
            Square::Running(p) => usize::from(*p),
            Square::Done(_) => 100,
            _ => 0,
        };
        let sum: usize = group.iter().map(part).sum();
        return Square::Running((sum / group.len()) as u8);
    }
    let often = |c: &Color32| colors.iter().filter(|x| *x == c).count();
    let best = colors.iter().rev().max_by_key(|c| often(c));
    best.map_or(Square::Waiting, |c| Square::Done(*c))
}

/// The size of the widest text for `nodes` nodes, so the words keep their place while they count.
pub fn words_size(painter: &Painter, nodes: usize) -> Vec2 {
    let wide: String = text(nodes, nodes)
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    painter
        .layout_no_wrap(wide, TextRole::Caption.font(), Color32::WHITE)
        .size()
}

/// Draw `squares` (one for each node) at `l`, the squares in the colours of `graph` and the words
/// in those of `t`. `plate` is the fill of the plate, if `l` has one.
pub fn paint(
    painter: &Painter,
    t: &Tokens,
    graph: &Tokens,
    l: &SquaresLayout,
    squares: &[Square],
    pulse: Option<f32>,
    plate: Color32,
) {
    if let Some(r) = l.plate {
        painter.rect_filled(r, CornerRadius::same(metrics::RADIUS_CONTROL), plate);
    }
    if let Some(ground) = graph.ground_on(t) {
        painter.rect_filled(l.grid().expand(2.0), 2.0, ground);
    }
    let ppp = painter.pixels_per_point();
    let line = line_px(ppp) / ppp;
    let mut mesh = Mesh::default();
    for (i, group) in squares.chunks(l.per.max(1)).enumerate() {
        let (r, s) = (l.square(i), merged(group));
        let (c, mut inside) = (colors(graph, s, pulse), r.shrink(line));
        mesh.add_colored_rect(r, c.line);
        if let Square::Running(percent) = s {
            mesh.add_colored_rect(inside, c.rest);
            inside.min.y = fill_top(inside, percent, ppp);
        }
        mesh.add_colored_rect(inside, c.fill);
    }
    painter.add(mesh);
    let done = squares
        .iter()
        .filter(|s| matches!(s, Square::Done(_)))
        .count();
    let words = painter.layout_no_wrap(text(done, squares.len()), TextRole::Caption.font(), t.text);
    let x = match l.plate {
        // under the squares: in the middle
        Some(_) => snap(
            pos2(l.text.center().x - words.size().x / 2.0, l.text.top()),
            ppp,
        ),
        None => l.text.min,
    };
    painter.galley(x, words, t.text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::AccentPreset;
    use crate::tokens::{Category, contrast_ratio};

    const WORDS: Vec2 = vec2(96.0, 14.0);
    const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 2.0, 3.0];

    fn bar(w: f32) -> Rect {
        Rect::from_min_size(pos2(203.0, 604.0), vec2(w, 28.0))
    }

    fn whole(v: f32, ppp: f32) -> bool {
        (v * ppp - (v * ppp).round()).abs() < 0.01
    }

    fn check(l: &SquaresLayout, nodes: usize, ppp: f32) {
        assert!(l.count * l.per >= nodes && (l.count - 1) * l.per < nodes);
        assert!(l.cols * l.rows >= l.count && l.cols * (l.rows - 1) < l.count);
        for i in 0..l.count {
            let r = l.square(i);
            for v in [r.left(), r.right(), r.top(), r.bottom()] {
                assert!(whole(v, ppp), "{v} at {ppp}");
            }
            assert!(!r.expand(-0.01).intersects(l.text));
            assert!(l.rect().expand(0.01).contains_rect(r));
        }
        assert!(l.gap * ppp > 0.99);
        assert!(l.square(0).right() < l.square(1 % l.count).left() || l.count == 1);
    }

    #[test]
    fn the_bar_holds_every_graph_or_nothing() {
        for ppp in SCALES {
            for nodes in [1, 2, 11, 16, 17, 48, 49, 131, 400, 2000] {
                for w in [0.0, 100.0, 180.0, 300.0, 460.0, 700.0, 1400.0] {
                    let Some(l) = in_bar(bar(w), nodes, WORDS, ppp) else {
                        assert!(w <= 300.0, "{nodes} nodes need a place in {w}");
                        continue;
                    };
                    check(&l, nodes, ppp);
                    assert!(
                        bar(w).contains_rect(l.rect()),
                        "{nodes} in {w} at {ppp}: {l:?}"
                    );
                    assert!(l.side >= MIN_SIDE - 0.01 && l.rows <= BAR_ROWS);
                    assert_eq!(l.plate, None);
                }
            }
        }
    }

    #[test]
    fn the_status_bar_holds_every_graph_in_its_height() {
        for ppp in SCALES {
            for nodes in 1..=200 {
                for w in [180.0, 300.0, 460.0, 700.0, 1400.0] {
                    let free = Rect::from_min_size(pos2(456.0, 978.0), vec2(w, 18.0));
                    let Some(l) = in_status(free, nodes, WORDS, ppp) else {
                        assert!(w <= 300.0, "{nodes} nodes need a place in {w}");
                        continue;
                    };
                    check(&l, nodes, ppp);
                    assert!(free.contains_rect(l.rect()), "{nodes} in {w}, {ppp}: {l:?}");
                    assert!(l.side >= STATUS_MIN_SIDE - 0.01);
                    assert!(l.per == 1 || w < 700.0, "{nodes} in {w} at {ppp}: {l:?}");
                }
            }
        }
    }

    #[test]
    fn the_bar_uses_the_squares_of_the_sketch() {
        let at = |w: f32, nodes: usize| in_bar(bar(w), nodes, WORDS, 1.0).unwrap();
        let l = at(700.0, 131);
        assert_eq!((l.side, l.cols, l.rows, l.per), (7.0, 44, 3, 1));
        let l = at(700.0, 11);
        assert_eq!((l.side, l.cols, l.rows), (12.0, 11, 1));
        assert_eq!(at(700.0, 1).count, 1);
        // less space: smaller squares first, then one square for several nodes
        let l = at(440.0, 131);
        assert_eq!((l.side, l.per), (6.0, 1));
        let l = at(300.0, 131);
        assert_eq!((l.side, l.per), (5.0, 2));
        assert!(at(700.0, 2000).per > 1);
        assert_eq!(in_bar(bar(150.0), 131, WORDS, 1.0), None);
        assert_eq!(in_bar(bar(700.0), 0, WORDS, 1.0), None);
    }

    #[test]
    fn the_plate_stays_small_and_centred() {
        for ppp in SCALES {
            for nodes in [1, 11, 131, 400, 2000] {
                for size in [vec2(400.0, 300.0), vec2(956.0, 520.0), vec2(1900.0, 1000.0)] {
                    let view = Rect::from_min_size(pos2(10.0, 40.0), size);
                    let bottom = view.bottom() - 82.0;
                    let l = over_view(view, bottom, &[], nodes, WORDS, ppp).unwrap();
                    check(&l, nodes, ppp);
                    let p = l.plate.unwrap();
                    assert!(p.height() <= size.y / 4.0, "{nodes} in {size:?}: {l:?}");
                    assert!(view.contains_rect(p) && p.bottom() <= bottom + 0.5);
                    assert!((p.center().x - view.center().x).abs() <= 1.0);
                    assert!(p.contains_rect(l.rect()));
                    assert!(l.cols <= VIEW_COLS && (l.side - VIEW_SIDE).abs() < 1.0);
                }
            }
        }
        // the picture of the lowest pane under its toolbar: one row, not nothing
        for ppp in SCALES {
            for nodes in [1, 11, 131, 400] {
                let view = Rect::from_min_size(pos2(230.0, 120.0), vec2(480.0, 192.0));
                let gizmo = Rect::from_min_size(pos2(598.0, 132.0), vec2(96.0, 96.0));
                let l = over_view(view, view.bottom() - 82.0, &[gizmo], nodes, WORDS, ppp);
                let l = l.unwrap();
                check(&l, nodes, ppp);
                assert_eq!(l.rows, 1);
                assert!(view.contains_rect(l.rect()) && !gizmo.intersects(l.rect()));
                assert!(l.rect().height() <= 52.0, "{l:?}");
            }
        }
        let low = Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 120.0));
        assert_eq!(over_view(low, 40.0, &[], 11, WORDS, 1.0), None);
    }

    #[test]
    fn the_plate_goes_aside_for_other_parts_of_the_view() {
        let at = |w: f32, h: f32, others: &[Rect], nodes: usize| {
            let view = Rect::from_min_size(pos2(200.0, 60.0), vec2(w, h));
            over_view(view, view.bottom() - 82.0, others, nodes, WORDS, 1.0)
        };
        let part = |l: f32, t: f32, w: f32, h: f32| {
            Rect::from_min_size(pos2(200.0 + l, 60.0 + t), vec2(w, h))
        };
        for (w, h) in [(480.0, 240.0), (580.0, 240.0), (720.0, 500.0)] {
            // a gizmo at the right top, a card at the right bottom, a card at the left top
            let gizmo = part(w - 112.0, 60.0, 96.0, 96.0);
            let card = part(w - 212.0, h - 150.0, 200.0, 84.0);
            let left = part(12.0, 68.0, 80.0, 196.0);
            for others in [&[gizmo][..], &[card], &[gizmo, card], &[gizmo, left]] {
                for nodes in [1, 11, 131, 400] {
                    let l = at(w, h, others, nodes).unwrap();
                    check(&l, nodes, 1.0);
                    for o in others {
                        assert!(!o.intersects(l.rect()), "{nodes} in {w} x {h}: {l:?} {o:?}");
                    }
                    assert!(part(0.0, 0.0, w, h).contains_rect(l.rect()));
                    assert!(l.rect().height() <= h / 4.0);
                }
            }
            // a small plate that touches nothing stays at the centre
            let l = at(w, h, &[gizmo], 1).unwrap();
            assert!((l.rect().center().x - (200.0 + w / 2.0)).abs() <= 1.0);
        }
        // no space beside them: no squares
        let all = part(0.0, 0.0, 480.0, 240.0);
        assert_eq!(at(480.0, 240.0, &[all], 11), None);
    }

    #[test]
    fn each_state_has_its_colour() {
        for t in [Tokens::dark(), Tokens::light()] {
            let done = |c| Square::Done(t.category_color(c));
            for c in Category::ALL {
                let got = colors(&t, done(c), None);
                assert_eq!(got.line, t.category_color(c));
                assert_eq!(got.fill, mix(Color32::BLACK, got.line, 0.7));
            }
            let failed = colors(&t, Square::Failed, None);
            assert_eq!(if t.dark { failed.fill } else { failed.line }, t.error);
            assert_eq!(
                colors(&t, Square::Running(50), Some(0.0)).fill,
                Color32::from_rgb(0x1F, 0x5F, 0xC0)
            );
            assert_eq!(
                colors(&t, Square::Running(50), Some(1.0)).fill,
                Color32::from_rgb(0x5C, 0x9D, 0xFD)
            );
            // blue is blue with every accent
            let pink = t.with_accent(AccentPreset::Pink);
            assert_eq!(
                colors(&pink, Square::Running(50), None),
                colors(&t, Square::Running(50), None)
            );
            // a square is visible on the bar by its fill or its line
            let seen = |s| {
                let c = colors(&t, s, None);
                contrast_ratio(c.fill, t.panel).max(contrast_ratio(c.line, t.panel))
            };
            for s in Category::ALL.map(done) {
                assert!(seen(s) >= 3.0, "dark {}: {s:?} {:.2}", t.dark, seen(s));
            }
            assert!(seen(Square::Running(50)) >= 3.0 && seen(Square::Failed) >= 3.0);
            // waiting is quieter than finished
            let min = if t.dark { 1.7 } else { 3.0 };
            assert!(seen(Square::Waiting) >= min, "{:.2}", seen(Square::Waiting));
            let (wait, out) = (
                colors(&t, Square::Waiting, None).fill,
                colors(&t, done(Category::Output), None).fill,
            );
            assert!(contrast_ratio(wait, out) >= 3.0);
        }
        // the dark waiting grey is darker than the grey of a finished Output node
        let t = Tokens::dark();
        let wait = colors(&t, Square::Waiting, None);
        assert!(wait.line.r() < t.category_color(Category::Output).r() / 2);
        // a failed square is brighter than a finished Color node, with a white line
        let failed = colors(&t, Square::Failed, None);
        assert_eq!(failed.line, Color32::WHITE);
        let color = colors(&t, Square::Done(t.category_color(Category::Color)), None);
        assert!(contrast_ratio(failed.fill, color.fill) >= 1.5);
        assert!(contrast_ratio(failed.line, color.line) >= 2.5);
    }

    #[test]
    fn the_neon_squares_show_on_their_ground_and_on_the_dark_bar() {
        let t = Tokens::neon();
        let done = |c| Square::Done(t.category_color(c));
        for bg in [t.canvas, Tokens::dark().panel] {
            let seen = |s| {
                let c = colors(&t, s, None);
                contrast_ratio(c.fill, bg).max(contrast_ratio(c.line, bg))
            };
            for s in Category::ALL.map(done) {
                assert!(seen(s) >= 3.0, "{s:?} {:.2}", seen(s));
            }
            assert!(seen(Square::Running(50)) >= 3.0 && seen(Square::Failed) >= 3.0);
            assert!(seen(Square::Waiting) >= 1.5, "{:.2}", seen(Square::Waiting));
        }
        // flat: the finished square is the plain color of its card
        let c = t.category_color(Category::Landform);
        assert_eq!(
            colors(&t, Square::Done(c), None),
            SquareColors {
                fill: c,
                rest: c,
                line: c
            }
        );
        // the light bar is no ground for the neon colors
        assert_eq!(t.ground_on(&Tokens::light()), Some(t.canvas));
        assert_eq!(t.ground_on(&Tokens::dark()), None);
    }

    #[test]
    fn the_pulse_takes_nine_tenths_of_a_second_each_way() {
        assert!(pulse(0.0) < 0.001 && pulse(0.9) > 0.999 && pulse(1.8) < 0.001);
        assert!((pulse(0.45) - 0.5).abs() < 0.001);
    }

    #[test]
    fn a_square_for_several_nodes_is_finished_with_all_of_them() {
        let (a, b) = (Color32::RED, Color32::GREEN);
        let done = Square::Done;
        assert_eq!(merged(&[done(a), done(b), done(b)]), done(b));
        assert_eq!(merged(&[done(a), done(b)]), done(a));
        assert_eq!(merged(&[done(a), Square::Waiting]), Square::Running(50));
        let part = [
            Square::Running(20),
            Square::Waiting,
            done(a),
            Square::Waiting,
        ];
        assert_eq!(merged(&part), Square::Running(30));
        assert_eq!(merged(&[Square::Waiting; 3]), Square::Waiting);
        assert_eq!(
            merged(&[Square::Running(50), Square::Failed]),
            Square::Failed
        );
        assert_eq!(text(52, 131), "52 of 131 nodes");
    }

    #[test]
    fn a_square_fills_from_the_bottom_on_whole_pixels() {
        for ppp in SCALES {
            for side in [3.0, 5.0, 10.0] {
                let side = (side * ppp).round() / ppp;
                let r = Rect::from_min_size(pos2(8.0, 16.0), vec2(side, side));
                let tops: Vec<f32> = (0..=100).map(|p| fill_top(r, p, ppp)).collect();
                assert_eq!(tops[0], r.bottom(), "nothing yet");
                assert!((r.bottom() - tops[1]) * ppp > 0.99, "begun");
                assert!(tops.is_sorted_by(|a, b| a >= b), "it only rises");
                assert!((tops[100] - r.top()) * ppp > 0.99, "full is for finished");
                assert!(tops.iter().all(|t| whole(*t, ppp)));
                let half = (r.bottom() - tops[50]) * ppp - side * ppp / 2.0;
                assert!(half.abs() <= 0.51, "{half}");
            }
        }
    }

    #[test]
    fn the_part_that_is_not_full_looks_different() {
        for t in [Tokens::dark(), Tokens::light(), Tokens::neon()] {
            for pulse in [None, Some(0.0), Some(1.0)] {
                let c = colors(&t, Square::Running(50), pulse);
                // in the light theme, at the light end of the pulse, it is blue on grey
                let min = if t.dark { 1.8 } else { 1.2 };
                let got = contrast_ratio(c.fill, c.rest);
                assert!(got >= min, "dark {}: {got:.2} {c:?}", t.dark);
            }
            let c = colors(&t, Square::Waiting, None);
            assert_eq!(c.fill, c.rest);
        }
    }
}
