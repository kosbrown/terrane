//! Table editor (K2; `Table{columns, max_rows}` params, e.g. per-knot tables): a header row,
//! one row per entry with a cell per column and a delete button, then "Add row" and a count.
//!
//! Cells: numbers and text are single-line fields that commit on Enter or when focus leaves
//! (Escape restores the value). A number that does not parse keeps its text with an error
//! border and a message under the table until it is fixed (inline validation, plan section 4);
//! numbers out of range are clamped. Check-box cells toggle with a click, Space or Enter;
//! choice cells are pop-up menus. When a text or number cell gains focus its text is
//! selected, so typing replaces it.
//!
//! HitRegistry labels: `Row N Column` for each cell (text field, number field, toggle or menu
//! button with the cell's value), `Delete row N`, `Add row`.

use egui::{
    Align, CornerRadius, Id, Key, Response, Role, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2,
    WidgetInfo,
};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::icons::{self, Icon};
use crate::theme::controls::{Button, IconButton, focus_ring};
use crate::theme::tokens;
use crate::tokens::metrics;
use crate::widgets::popup_menu::PopupMenu;

/// Height of a table row.
pub const ROW_HEIGHT: f32 = 28.0;
/// Width of the leading row-number column.
pub const INDEX_WIDTH: f32 = 24.0;

/// The kind of a column.
#[derive(Clone, Debug, PartialEq)]
pub enum ColumnKind {
    /// A number with `decimals` decimals, clamped to `min..=max`.
    Float {
        /// Lowest value.
        min: f64,
        /// Highest value.
        max: f64,
        /// Decimals shown.
        decimals: usize,
    },
    /// A whole number clamped to `min..=max`.
    Int {
        /// Lowest value.
        min: i64,
        /// Highest value.
        max: i64,
    },
    /// A check box.
    Bool,
    /// Free text.
    Text,
    /// One of the options.
    Choice(Vec<String>),
}

/// One cell value.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    /// Number.
    Float(f64),
    /// Whole number.
    Int(i64),
    /// Check box.
    Bool(bool),
    /// Text.
    Text(String),
    /// Index of the chosen option.
    Choice(usize),
}

impl ColumnKind {
    /// The cell a new row gets: the number nearest 0 in range, false, empty, first option.
    pub fn default_cell(&self) -> Cell {
        match self {
            ColumnKind::Float { min, max, .. } => Cell::Float(clamp_f(0.0, *min, *max)),
            ColumnKind::Int { min, max } => Cell::Int(0.clamp(*min.min(max), *max.max(min))),
            ColumnKind::Bool => Cell::Bool(false),
            ColumnKind::Text => Cell::Text(String::new()),
            ColumnKind::Choice(_) => Cell::Choice(0),
        }
    }

    /// Parse typed text into a cell (numbers clamped into range). The error is a sentence for
    /// the user.
    pub fn parse(&self, text: &str) -> Result<Cell, String> {
        let s = text.trim();
        match self {
            ColumnKind::Float { min, max, .. } => match s.parse::<f64>() {
                Ok(v) if v.is_finite() => Ok(Cell::Float(clamp_f(v, *min, *max))),
                _ => Err(format!(
                    "Enter a number from {} to {}.",
                    fmt_num(min.min(*max)),
                    fmt_num(max.max(*min))
                )),
            },
            ColumnKind::Int { min, max } => {
                let lo = *min.min(max);
                let hi = *max.max(min);
                match s.parse::<i64>() {
                    Ok(v) => Ok(Cell::Int(v.clamp(lo, hi))),
                    Err(_) => Err(format!("Enter a whole number from {lo} to {hi}.")),
                }
            }
            ColumnKind::Bool => match s.to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" | "1" => Ok(Cell::Bool(true)),
                "false" | "no" | "off" | "0" | "" => Ok(Cell::Bool(false)),
                _ => Err("Enter yes or no.".into()),
            },
            ColumnKind::Text => Ok(Cell::Text(s.to_owned())),
            ColumnKind::Choice(opts) => opts
                .iter()
                .position(|o| o.eq_ignore_ascii_case(s))
                .map(Cell::Choice)
                .ok_or_else(|| format!("Pick one of: {}.", opts.join(", "))),
        }
    }

    /// The text a cell shows.
    pub fn format(&self, cell: &Cell) -> String {
        match (self, self.coerce(cell)) {
            (ColumnKind::Float { decimals, .. }, Cell::Float(v)) => {
                format!("{v:.*}", (*decimals).min(8))
            }
            (_, Cell::Int(v)) => v.to_string(),
            (_, Cell::Bool(b)) => if b { "Yes" } else { "No" }.to_owned(),
            (_, Cell::Text(s)) => s,
            (ColumnKind::Choice(opts), Cell::Choice(i)) => opts.get(i).cloned().unwrap_or_default(),
            (_, Cell::Float(v)) => v.to_string(),
            (_, Cell::Choice(i)) => i.to_string(),
        }
    }

    /// `cell` in this column's type and range (wrong types become the default cell).
    pub fn coerce(&self, cell: &Cell) -> Cell {
        match (self, cell) {
            (ColumnKind::Float { min, max, .. }, Cell::Float(v)) if v.is_finite() => {
                Cell::Float(clamp_f(*v, *min, *max))
            }
            (ColumnKind::Float { min, max, .. }, Cell::Int(v)) => {
                Cell::Float(clamp_f(*v as f64, *min, *max))
            }
            (ColumnKind::Int { min, max }, Cell::Int(v)) => {
                Cell::Int((*v).clamp(*min.min(max), *max.max(min)))
            }
            (ColumnKind::Bool, Cell::Bool(b)) => Cell::Bool(*b),
            (ColumnKind::Text, Cell::Text(s)) => Cell::Text(s.clone()),
            (ColumnKind::Choice(o), Cell::Choice(i)) if *i < o.len() => Cell::Choice(*i),
            _ => self.default_cell(),
        }
    }
}

/// The width that a column needs: a choice column shows each of its options in full.
fn least_width(ui: &Ui, kind: &ColumnKind) -> f32 {
    const LEAST: f32 = 48.0;
    let ColumnKind::Choice(options) = kind else {
        return LEAST;
    };
    let width = |o: &String| {
        let font = TextRole::Button.font();
        let color = egui::Color32::WHITE;
        let g = ui.painter().layout_no_wrap(o.clone(), font, color);
        PopupMenu::width_for(g.size().x).ceil()
    };
    options.iter().map(width).fold(LEAST, f32::max)
}

/// The width of each column. The flexible columns share `free`; one that needs more than its share
/// takes it from the others.
fn shared_widths(columns: &[TableColumn], least: &[f32], free: f32, flex: f32) -> Vec<f32> {
    let share = free / flex;
    let (mut left, mut others) = (free, flex);
    for (c, l) in columns.iter().zip(least) {
        if c.width <= 0.0 && *l > share {
            left -= l;
            others -= 1.0;
        }
    }
    let rest = left / others.max(1.0);
    (columns.iter().zip(least))
        .map(|(c, l)| match c.width > 0.0 {
            true => c.width,
            false if *l > share => *l,
            false => rest.max(*l),
        })
        .collect()
}

fn clamp_f(v: f64, a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return v;
    }
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    v.clamp(lo, hi)
}

fn fmt_num(v: f64) -> String {
    let s = format!("{v}");
    s.strip_suffix(".0").map(str::to_owned).unwrap_or(s)
}

/// A column: header label, kind and width (0: share the free width).
#[derive(Clone, Debug, PartialEq)]
pub struct TableColumn {
    /// Header text (sentence case); also the second part of each cell's label.
    pub label: String,
    /// Kind.
    pub kind: ColumnKind,
    /// Width in points, or 0 to share the free width.
    pub width: f32,
}

impl TableColumn {
    /// A column of `kind`.
    pub fn new(label: impl Into<String>, kind: ColumnKind) -> Self {
        Self {
            label: label.into(),
            kind,
            width: 0.0,
        }
    }

    /// A number column.
    pub fn float(label: impl Into<String>, min: f64, max: f64, decimals: usize) -> Self {
        Self::new(label, ColumnKind::Float { min, max, decimals })
    }

    /// A whole-number column.
    pub fn int(label: impl Into<String>, min: i64, max: i64) -> Self {
        Self::new(label, ColumnKind::Int { min, max })
    }

    /// A check-box column.
    pub fn bool(label: impl Into<String>) -> Self {
        Self::new(label, ColumnKind::Bool)
    }

    /// A text column.
    pub fn text(label: impl Into<String>) -> Self {
        Self::new(label, ColumnKind::Text)
    }

    /// A choice column.
    pub fn choice(label: impl Into<String>, options: &[&str]) -> Self {
        Self::new(
            label,
            ColumnKind::Choice(options.iter().map(|s| (*s).to_owned()).collect()),
        )
    }

    /// Fixed width in points.
    pub fn width(mut self, w: f32) -> Self {
        self.width = w.max(metrics::MIN_TARGET);
        self
    }
}

/// A new row with the default cell of every column.
pub fn default_row(columns: &[TableColumn]) -> Vec<Cell> {
    columns.iter().map(|c| c.kind.default_cell()).collect()
}

/// Bring `row` to the columns: one cell per column, each coerced to its kind. Returns whether
/// anything changed.
pub fn normalize_row(columns: &[TableColumn], row: &mut Vec<Cell>) -> bool {
    let fixed: Vec<Cell> = columns
        .iter()
        .enumerate()
        .map(|(i, c)| {
            row.get(i)
                .map_or_else(|| c.kind.default_cell(), |v| c.kind.coerce(v))
        })
        .collect();
    if *row != fixed {
        *row = fixed;
        true
    } else {
        false
    }
}

/// Label of a cell: `Row N Column` (N from 1).
pub fn cell_label(row: usize, column: &str) -> String {
    format!("Row {} {column}", row + 1)
}

/// What happened in a pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableEvent {
    /// A cell got a new value.
    CellEdited {
        /// Row index.
        row: usize,
        /// Column index.
        col: usize,
    },
    /// A row was added at this index.
    RowAdded(usize),
    /// The row at this index was deleted.
    RowRemoved(usize),
}

/// What [`TableEditor::show`] returns.
pub struct TableOutput {
    /// Response of the table (changed when anything changed).
    pub response: Response,
    /// Events of this pass.
    pub events: Vec<TableEvent>,
}

/// A table editor.
pub struct TableEditor<'a> {
    label: String,
    columns: &'a [TableColumn],
    rows: &'a mut Vec<Vec<Cell>>,
    max_rows: usize,
}

impl<'a> TableEditor<'a> {
    /// An editor for `rows` with `columns` (at most 64 rows until [`Self::max_rows`]).
    pub fn new(
        label: impl Into<String>,
        columns: &'a [TableColumn],
        rows: &'a mut Vec<Vec<Cell>>,
    ) -> Self {
        Self {
            label: label.into(),
            columns,
            rows,
            max_rows: 64,
        }
    }

    /// Most rows.
    pub fn max_rows(mut self, n: usize) -> Self {
        self.max_rows = n;
        self
    }

    /// Show the table.
    pub fn show(self, ui: &mut Ui) -> TableOutput {
        let t = tokens(ui.ctx());
        let TableEditor {
            label,
            columns,
            rows,
            max_rows,
        } = self;
        let base = ui.make_persistent_id(("terrane-ui-kit::table", label.as_str()));
        let mut events = Vec::new();
        for r in rows.iter_mut() {
            normalize_row(columns, r);
        }
        let out = ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
            let w = ui.available_width().max(160.0);
            let fixed: f32 = columns.iter().map(|c| c.width).sum();
            let flex = columns.iter().filter(|c| c.width <= 0.0).count().max(1) as f32;
            let gaps = 4.0 * (columns.len() + 1) as f32;
            let free = (w - INDEX_WIDTH - metrics::CONTROL_HEIGHT_DENSE - fixed - gaps).max(0.0);
            let least: Vec<f32> = columns.iter().map(|c| least_width(ui, &c.kind)).collect();
            let widths = shared_widths(columns, &least, free, flex);
            // Header.
            ui.horizontal(|ui| {
                ui.add_space(INDEX_WIDTH);
                for (c, w) in columns.iter().zip(&widths) {
                    ui.add_sized(
                        Vec2::new(*w, 18.0),
                        egui::Label::new(TextRole::Caption.rich(&c.label).color(t.text_secondary))
                            .selectable(false)
                            .halign(Align::Min),
                    );
                }
            });
            let mut errors: Vec<String> = Vec::new();
            let mut remove: Option<usize> = None;
            for (ri, row) in rows.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.set_min_height(ROW_HEIGHT);
                    ui.add_sized(
                        Vec2::new(INDEX_WIDTH, ROW_HEIGHT),
                        egui::Label::new(
                            TextRole::Value
                                .rich(&(ri + 1).to_string())
                                .color(t.text_secondary),
                        )
                        .selectable(false),
                    );
                    for (ci, (col, w)) in columns.iter().zip(&widths).enumerate() {
                        let cl = cell_label(ri, &col.label);
                        let id = base.with(("cell", ri, ci));
                        let edited = match &col.kind {
                            ColumnKind::Bool => {
                                let mut on = matches!(row[ci], Cell::Bool(true));
                                if check_cell(ui, &cl, *w, &mut on) {
                                    row[ci] = Cell::Bool(on);
                                    true
                                } else {
                                    false
                                }
                            }
                            ColumnKind::Choice(opts) => {
                                let mut sel = match row[ci] {
                                    Cell::Choice(i) => i,
                                    _ => 0,
                                };
                                let names: Vec<&str> = opts.iter().map(String::as_str).collect();
                                let r =
                                    ui.add(PopupMenu::new(cl.as_str(), &mut sel, &names).width(*w));
                                if r.changed() {
                                    row[ci] = Cell::Choice(sel);
                                    true
                                } else {
                                    false
                                }
                            }
                            kind => {
                                let shown = kind.format(&row[ci]);
                                let numeric = !matches!(kind, ColumnKind::Text);
                                let (res, err) = text_cell(ui, id, &shown, *w, numeric, &cl, kind);
                                if let Some(e) = err {
                                    errors.push(format!("{cl}: {e}"));
                                }
                                match res {
                                    Some(c) if c != row[ci] => {
                                        row[ci] = c;
                                        true
                                    }
                                    _ => false,
                                }
                            }
                        };
                        if edited {
                            events.push(TableEvent::CellEdited { row: ri, col: ci });
                        }
                    }
                    let dl = format!("Delete row {}", ri + 1);
                    if ui.add(IconButton::new(Icon::Trash, dl)).clicked() {
                        remove = Some(ri);
                    }
                });
            }
            if let Some(ri) = remove
                && ri < rows.len()
            {
                rows.remove(ri);
                events.push(TableEvent::RowRemoved(ri));
                // Cell buffers of later rows belong to other rows now.
                ui.data_mut(|d| {
                    for r in ri..=rows.len() {
                        for c in 0..columns.len() {
                            d.remove::<String>(base.with(("cell", r, c)).with("bad"));
                        }
                    }
                });
            }
            for e in &errors {
                ui.add(
                    egui::Label::new(
                        TextRole::Caption
                            .rich(e)
                            .color(t.status_text(crate::tokens::Status::Error)),
                    )
                    .wrap(),
                );
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let n = rows.len();
                let add = ui.add_enabled(
                    n < max_rows,
                    Button::new("Add row").icon(Icon::Plus).dense(true),
                );
                if add.clicked() {
                    rows.push(default_row(columns));
                    events.push(TableEvent::RowAdded(n));
                }
                let n = rows.len();
                ui.add(
                    egui::Label::new(
                        TextRole::Caption
                            .rich(&format!("{n} of {max_rows} rows"))
                            .color(t.text_secondary),
                    )
                    .selectable(false),
                );
            });
        });
        let mut response = out.response;
        if !events.is_empty() {
            response.mark_changed();
        }
        TableOutput { response, events }
    }
}

/// A 24 px check-box cell centred in `width`. Returns whether it toggled.
fn check_cell(ui: &mut Ui, label: &str, width: f32, on: &mut bool) -> bool {
    let t = tokens(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(width.max(metrics::MIN_TARGET), ROW_HEIGHT),
        Sense::hover(),
    );
    let hit = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 12.0, rect.center().y),
        Vec2::splat(metrics::MIN_TARGET),
    );
    let resp = ui.interact(hit, resp.id.with("check"), Sense::click());
    let mut changed = false;
    if resp.clicked() {
        *on = !*on;
        changed = true;
    }
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *on, label));
    if ui.is_rect_visible(hit) {
        let b = egui::Rect::from_center_size(hit.center(), Vec2::splat(14.0));
        let (fill, border) = if *on {
            (t.accent, t.accent)
        } else if resp.hovered() {
            (t.field, t.control_border_hover)
        } else {
            (t.field, t.control_border)
        };
        ui.painter().rect(
            b,
            CornerRadius::same(3),
            fill,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        if *on {
            icons::paint(ui, b, Icon::Check, 12.0, egui::Color32::WHITE);
        }
        focus_ring(ui, b, &resp);
    }
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(label, HitRole::Toggle, &resp).with_selected(*on),
    );
    changed
}

/// A single-line field that edits a copy of `shown` and hands it back when the edit ends.
pub(crate) struct Buffered {
    /// The field's response.
    pub response: Response,
    /// Text committed this pass (Enter or focus left; Escape cancels). Only valid text.
    pub committed: Option<String>,
    /// Invalid text kept in the field (shown with an error border until fixed or cancelled).
    pub bad: Option<String>,
    /// Text the field shows now.
    pub text: String,
}

/// Buffered single-line field: while focused it edits its own text; when focus leaves (Enter,
/// Tab, click elsewhere) the text is committed if `valid`, else kept as `bad`; Escape restores
/// `shown`. When the field gains focus its text is selected, so typing replaces it.
pub(crate) fn buffered_text(
    ui: &mut Ui,
    id: Id,
    shown: &str,
    size: Vec2,
    valid: impl Fn(&str) -> bool,
    style: impl FnOnce(TextEdit<'_>) -> TextEdit<'_>,
) -> Buffered {
    let t = tokens(ui.ctx());
    let buf_id = id.with("buf");
    let bad_id = id.with("bad");
    let focused = ui.memory(|m| m.has_focus(id));
    let escape = ui.input(|i| i.key_pressed(Key::Escape));
    let stored: Option<String> = ui.data(|d| d.get_temp(buf_id));
    let bad_before: Option<String> = ui.data(|d| d.get_temp(bad_id));
    let mut buf = stored
        .clone()
        .or_else(|| bad_before.clone())
        .unwrap_or_else(|| shown.to_owned());
    let response = ui.add_sized(size, style(TextEdit::singleline(&mut buf).id(id)));
    if response.gained_focus()
        && let Some(mut state) = TextEdit::load_state(ui.ctx(), id)
    {
        let n = buf.chars().count();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(n),
            )));
        state.store(ui.ctx(), id);
    }
    // egui drops focus on Escape at the start of the pass, so also look at lost_focus.
    let cancelled = escape && (focused || response.lost_focus());
    let mut committed = None;
    if cancelled {
        ui.data_mut(|d| {
            d.remove::<String>(buf_id);
            d.remove::<String>(bad_id);
        });
        buf = shown.to_owned();
    } else if response.has_focus() || focused {
        ui.data_mut(|d| d.insert_temp(buf_id, buf.clone()));
    }
    if !cancelled && response.lost_focus() {
        let b = ui.data(|d| d.get_temp::<String>(buf_id));
        ui.data_mut(|d| d.remove::<String>(buf_id));
        if let Some(b) = b {
            if valid(&b) {
                ui.data_mut(|d| d.remove::<String>(bad_id));
                committed = Some(b);
            } else {
                ui.data_mut(|d| d.insert_temp(bad_id, b));
            }
        }
    } else if !response.has_focus() && !focused {
        ui.data_mut(|d| d.remove::<String>(buf_id));
    }
    let bad: Option<String> = ui.data(|d| d.get_temp(bad_id));
    if bad.is_some() {
        ui.painter().rect_stroke(
            response.rect,
            CornerRadius::same(metrics::RADIUS_CONTROL),
            Stroke::new(metrics::FOCUS_RING, t.error),
            StrokeKind::Inside,
        );
    }
    let text = if response.has_focus() {
        buf
    } else if let Some(b) = &bad {
        b.clone()
    } else if committed.is_some() {
        committed.clone().unwrap_or_default()
    } else {
        shown.to_owned()
    };
    Buffered {
        response,
        committed,
        bad,
        text,
    }
}

/// A text or number cell. Returns the committed cell (if any) and the current error message.
fn text_cell(
    ui: &mut Ui,
    id: Id,
    shown: &str,
    width: f32,
    numeric: bool,
    label: &str,
    kind: &ColumnKind,
) -> (Option<Cell>, Option<String>) {
    let font = if numeric {
        TextRole::Value.font()
    } else {
        TextRole::Body.font()
    };
    let b = buffered_text(
        ui,
        id,
        shown,
        Vec2::new(width, metrics::CONTROL_HEIGHT_DENSE),
        |s| kind.parse(s).is_ok(),
        |te| {
            te.font(font).margin(Vec2::new(6.0, 4.0)).align(if numeric {
                egui::Align2::RIGHT_CENTER
            } else {
                egui::Align2::LEFT_CENTER
            })
        },
    );
    let resp = b.response.accessible_name(label);
    let out = b.committed.as_deref().and_then(|s| kind.parse(s).ok());
    let err = b.bad.as_deref().and_then(|s| kind.parse(s).err());
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(
            label,
            if numeric {
                HitRole::NumberField
            } else {
                HitRole::TextField
            },
            &resp,
        )
        .with_value(b.text),
    );
    (out, err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cols() -> Vec<TableColumn> {
        vec![
            TableColumn::float("Width", 0.0, 100.0, 1),
            TableColumn::int("Count", -5, 5),
            TableColumn::bool("Closed"),
            TableColumn::text("Name").width(80.0),
            TableColumn::choice("Mode", &["Add", "Max"]),
        ]
    }

    /// Each option of a choice column can be read, also in a narrow table.
    #[test]
    fn a_choice_column_shows_its_longest_option() {
        let columns = [
            TableColumn::float("X", 0.0, 1.0, 0),
            TableColumn::choice("Kind", &["By itself", "Town"]),
            TableColumn::int("People", 0, 5),
        ];
        let least = [48.0, 90.0, 48.0];
        let wide = shared_widths(&columns, &least, 300.0, 3.0);
        assert_eq!(wide, [100.0; 3]);
        let narrow = shared_widths(&columns, &least, 210.0, 3.0);
        assert_eq!(narrow, [60.0, 90.0, 60.0]);
        assert_eq!(shared_widths(&columns, &least, 120.0, 3.0), least);
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx);
        let run = |f: &mut dyn FnMut(&mut Ui)| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| f(ui));
            out.textures_delta.clear();
        };
        run(&mut |_| ());
        run(&mut |ui| {
            let font = TextRole::Button.font();
            let text = "By itself".to_owned();
            let g = ui
                .painter()
                .layout_no_wrap(text, font, egui::Color32::WHITE);
            // the button cuts its text 8 points before its right side
            assert!(least_width(ui, &columns[1].kind) >= g.size().x + 16.0);
            assert_eq!(least_width(ui, &columns[0].kind), 48.0);
        });
    }

    #[test]
    fn defaults_and_parse() {
        let c = cols();
        assert_eq!(
            default_row(&c),
            vec![
                Cell::Float(0.0),
                Cell::Int(0),
                Cell::Bool(false),
                Cell::Text(String::new()),
                Cell::Choice(0)
            ]
        );
        assert_eq!(c[0].kind.parse(" 42.5 "), Ok(Cell::Float(42.5)));
        assert_eq!(c[0].kind.parse("500"), Ok(Cell::Float(100.0)));
        assert_eq!(
            c[0].kind.parse("abc"),
            Err("Enter a number from 0 to 100.".into())
        );
        assert!(c[0].kind.parse("NaN").is_err());
        assert_eq!(c[1].kind.parse("-9"), Ok(Cell::Int(-5)));
        assert_eq!(
            c[1].kind.parse("1.5"),
            Err("Enter a whole number from -5 to 5.".into())
        );
        assert_eq!(c[2].kind.parse("Yes"), Ok(Cell::Bool(true)));
        assert!(c[2].kind.parse("maybe").is_err());
        assert_eq!(c[3].kind.parse(" a b "), Ok(Cell::Text("a b".into())));
        assert_eq!(c[4].kind.parse("max"), Ok(Cell::Choice(1)));
        assert_eq!(c[4].kind.parse("min"), Err("Pick one of: Add, Max.".into()));
        assert_eq!(c[3].width, 80.0);
        let far = TableColumn::float("F", 5.0, 9.0, 0);
        assert_eq!(far.kind.default_cell(), Cell::Float(5.0));
        let ints = TableColumn::int("I", 3, 9);
        assert_eq!(ints.kind.default_cell(), Cell::Int(3));
    }

    #[test]
    fn format_and_coerce() {
        let c = cols();
        assert_eq!(c[0].kind.format(&Cell::Float(2.25)), "2.2");
        assert_eq!(c[0].kind.format(&Cell::Text("x".into())), "0.0");
        assert_eq!(c[1].kind.format(&Cell::Int(3)), "3");
        assert_eq!(c[2].kind.format(&Cell::Bool(true)), "Yes");
        assert_eq!(c[4].kind.format(&Cell::Choice(1)), "Max");
        assert_eq!(c[4].kind.coerce(&Cell::Choice(7)), Cell::Choice(0));
        assert_eq!(c[0].kind.coerce(&Cell::Int(300)), Cell::Float(100.0));
        assert_eq!(c[0].kind.coerce(&Cell::Float(f64::NAN)), Cell::Float(0.0));
        let mut row = vec![Cell::Float(5.0), Cell::Text("no".into())];
        assert!(normalize_row(&c, &mut row));
        assert_eq!(row.len(), 5);
        assert_eq!(row[1], Cell::Int(0));
        assert!(!normalize_row(&c, &mut row));
        assert_eq!(cell_label(1, "Width"), "Row 2 Width");
        assert_eq!(fmt_num(2.0), "2");
        assert_eq!(clamp_f(5.0, f64::NEG_INFINITY, f64::INFINITY), 5.0);
        assert_eq!(clamp_f(5.0, 3.0, 1.0), 3.0);
        assert_eq!(clamp_f(5.0, f64::NAN, 1.0), 5.0);
    }
}
