//! The rows of the setting My places: the only code that knows its columns.
//!
//! A row is one place, or one deleted place. Before an edit the tool keeps all places of the
//! present year ([`keep`]), as the action Keep places of Settlements does, so that one edit does
//! not move the others. Columns that this tool does not know stay as they are.

use glam::DVec2;
use terrane_core::params::{ParamKind, ParamValue, Params};
use terrane_core::points::PointSet;

/// What is at a place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    Hamlet,
    #[default]
    Village,
    Town,
    City,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Hamlet, Kind::Village, Kind::Town, Kind::City];

    pub const fn label(self) -> &'static str {
        match self {
            Kind::Hamlet => "Hamlet",
            Kind::Village => "Village",
            Kind::Town => "Town",
            Kind::City => "City",
        }
    }

    /// The value of the column `kind`.
    pub const fn id(self) -> &'static str {
        match self {
            Kind::Hamlet => "hamlet",
            Kind::Village => "village",
            Kind::Town => "town",
            Kind::City => "city",
        }
    }

    /// The people of a place of this kind when the user gives no number (as in Settlements).
    pub const fn people(self) -> f64 {
        match self {
            Kind::Hamlet => 40.0,
            Kind::Village => 250.0,
            Kind::Town => 2000.0,
            Kind::City => 10_000.0,
        }
    }

    /// The kind of a place with this many people (the borders of Settlements).
    pub fn of_people(people: f64) -> Self {
        match people {
            p if p < 150.0 => Kind::Hamlet,
            p if p < 1000.0 => Kind::Village,
            p if p < 5000.0 => Kind::Town,
            _ => Kind::City,
        }
    }

    /// The kind of a point of the output Places (column `class`); `None` for a ruin and for other
    /// points.
    pub const fn of_class(class: u16) -> Option<Self> {
        match class {
            301 => Some(Kind::Hamlet),
            302 => Some(Kind::Village),
            303 => Some(Kind::Town),
            304 => Some(Kind::City),
            _ => None,
        }
    }
}

const DELETED: &str = "deleted";
const BY_ITSELF: &str = "by_itself";
/// The class of a ruin in the output Places.
const RUIN: u16 = 305;

/// What a row says about its point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    /// The place grows and shrinks.
    ByItself,
    /// The number of people of the kind.
    Kind(Kind),
    /// Exactly this many people; the kind follows from the number.
    People(f64),
    /// No place may start here.
    Deleted,
}

impl What {
    /// The people that the place always has; `None` = it grows by itself.
    pub fn fixed_people(self) -> Option<f64> {
        match self {
            What::Kind(k) => Some(k.people()),
            What::People(n) => Some(n),
            What::ByItself | What::Deleted => None,
        }
    }
}

/// One point of the output Places: a place of the present year, or a ruin.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Live {
    pub pos: DVec2,
    /// `None` = a ruin.
    pub kind: Option<Kind>,
    pub people: f64,
    /// The people that the land and the trade feed.
    pub can_feed: Option<f64>,
    pub founded: f64,
    /// The level of the tools, as Settlements counts it; 0 = not known.
    pub level: f64,
    /// The people in the country around the place.
    pub around: f64,
    pub farmed: f64,
    pub field_people: f64,
    /// The point that the first people came from.
    pub mother: Option<usize>,
    /// The row in the table that this result was made from.
    pub row: Option<usize>,
}

/// The points of the output Places, in their order.
pub fn live(p: &PointSet) -> Vec<Live> {
    let value = |column: &str, i: usize| {
        let v = p.extra.column(column)?.get(i)?;
        // under 0 = not known
        (*v >= 0.0).then(|| f64::from(*v))
    };
    let index = |column: &str, i: usize| value(column, i).map(|v| v as usize);
    let one = |i: usize| {
        let class = p.class.get(i).copied().unwrap_or(0);
        let kind = Kind::of_class(class);
        (kind.is_some() || class == RUIN).then(|| Live {
            pos: DVec2::from(p.pos[i]),
            kind,
            people: value("people", i).unwrap_or(0.0),
            can_feed: value("can_feed", i),
            founded: value("founded", i).unwrap_or(0.0),
            level: value("level", i).unwrap_or(0.0),
            around: value("around", i).unwrap_or(0.0),
            farmed: value("farmed", i).unwrap_or(0.0),
            field_people: value("field_people", i).unwrap_or(0.0),
            mother: index("mother", i),
            row: index("row", i),
        })
    };
    (0..p.len()).filter_map(one).collect()
}

/// The year that Keep places writes, when the setting is `year`: with My places only, kept rows
/// stay those of their year, or the history fills the years after `year` again. Of two places with
/// the same number the second one is a copy: a new place.
pub fn kept_year(rows: &[Row], year: f64, only_mine: bool) -> f64 {
    if !only_mine {
        return year;
    }
    let mut numbers = std::collections::BTreeSet::new();
    let kept = rows
        .iter()
        .filter(|r| r.number() > 0 && (r.is_deleted() || numbers.insert(r.number())));
    kept.map(|r| number_in(&r.all, "kept"))
        .reduce(f64::max)
        .unwrap_or(year)
}

/// The rows after Keep places in `year`: one row for each point, ruins included, then the rows
/// without a point. The second value has the new index of each old row.
pub fn keep(rows: &[Row], live: &[Live], year: f64) -> (Vec<Row>, Vec<usize>) {
    let whole = |v: f64| ParamValue::Int(v.max(0.0) as i64);
    let count = |v: usize| ParamValue::Int(v as i64);
    let mut new_index = vec![usize::MAX; rows.len()];
    let mut out = Vec::with_capacity(live.len());
    for (i, p) in live.iter().enumerate() {
        let old = p.row.filter(|r| *r < rows.len());
        if let Some(r) = old {
            new_index[r] = i;
        }
        let mut row = old.map_or_else(|| Row::new(p.pos, What::ByItself), |r| rows[r].clone());
        row.all.set("founded", whole(p.founded));
        row.all.set("kept", whole(year));
        row.all.set("kept_people", ParamValue::Float(p.people));
        row.all.set("level", whole(p.level));
        row.all.set("around", ParamValue::Float(p.around));
        row.all.set("farmed", ParamValue::Float(p.farmed));
        row.all
            .set("field_people", ParamValue::Float(p.field_people));
        row.all.set("number", count(i + 1));
        row.all.set("mother", count(p.mother.map_or(0, |m| m + 1)));
        out.push(row);
    }
    let without: Vec<usize> = (0..rows.len())
        .filter(|r| new_index[*r] == usize::MAX)
        .collect();
    let mut numbers = std::collections::BTreeMap::new();
    for (r, row) in rows.iter().enumerate() {
        if row.number() > 0 && new_index[r] != usize::MAX {
            numbers.entry(row.number()).or_insert(new_index[r] + 1);
        }
    }
    let mut next = live.len();
    for r in without.iter().filter(|r| rows[**r].number() > 0) {
        next += 1;
        numbers.entry(rows[*r].number()).or_insert(next);
    }
    let mut next = live.len();
    for r in without {
        new_index[r] = out.len();
        let mut row = rows[r].clone();
        if row.number() > 0 {
            next += 1;
            row.all.set("number", count(next));
        }
        let mother = numbers.get(&row.whole("mother")).copied();
        row.all.set("mother", count(mother.unwrap_or(0)));
        out.push(row);
    }
    (out, new_index)
}

/// One row.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub pos: DVec2,
    pub what: What,
    /// The row as it was, with the columns that this tool does not know.
    all: Params,
}

impl Row {
    pub fn new(pos: DVec2, what: What) -> Self {
        Self {
            pos,
            what,
            all: Params::new(),
        }
    }

    pub fn is_deleted(&self) -> bool {
        self.what == What::Deleted
    }

    /// The own number that Keep places gave the row; 0 = none.
    pub fn number(&self) -> usize {
        self.whole("number")
    }

    /// How far the drawing is turned to the left (degrees).
    pub fn turn(&self) -> f64 {
        number_in(&self.all, "turn")
    }

    pub fn set_turn(&mut self, deg: f64) {
        self.all.set("turn", ParamValue::Float(deg));
    }

    /// The number of the drawing.
    pub fn look(&self) -> i64 {
        number_in(&self.all, "look") as i64
    }

    pub fn set_look(&mut self, look: i64) {
        self.all.set("look", ParamValue::Int(look));
    }

    fn whole(&self, column: &str) -> usize {
        number_in(&self.all, column).max(0.0) as usize
    }

    /// Nobody lived here in the year of the last keep, and the user gave no number.
    pub fn is_ruin(&self) -> bool {
        let empty = number_in(&self.all, "kept_people") <= 0.0;
        self.what == What::ByItself && self.number() > 0 && empty
    }

    /// Equal but for the last bits of the people: the points have single precision.
    #[cfg(test)]
    pub fn is_like(&self, o: &Row) -> bool {
        let same = |c: &str| {
            let (a, b) = (number_in(&self.all, c), number_in(&o.all, c));
            (a - b).abs() <= 1e-6 * a.abs().max(b.abs())
        };
        let columns = ["founded", "kept", "kept_people", "number", "mother"];
        let columns = columns
            .into_iter()
            .chain(["level", "around", "farmed", "field_people"])
            .chain(["turn", "look"]);
        self.pos == o.pos && self.what == o.what && columns.into_iter().all(same)
    }

    /// The place begins after `year`.
    pub fn begins_after(&self, year: f64) -> bool {
        number_in(&self.all, "founded") > year
    }

    fn read(p: &Params) -> Self {
        let number = |k: &str| number_in(p, k);
        let kind = match p.get("kind") {
            Some(ParamValue::Enum(k)) => k.as_str(),
            _ => "",
        };
        let people = number("people");
        let known = Kind::ALL.into_iter().find(|k| k.id() == kind);
        let what = match known {
            _ if kind == DELETED => What::Deleted,
            _ if people > 0.0 => What::People(people),
            Some(k) => What::Kind(k),
            None => What::ByItself,
        };
        Self {
            pos: DVec2::new(number("x"), number("y")),
            what,
            all: p.clone(),
        }
    }

    fn write(&self) -> Params {
        let (kind, people) = match self.what {
            What::ByItself => (BY_ITSELF, 0.0),
            What::Kind(k) => (k.id(), 0.0),
            What::People(n) => (Kind::of_people(n).id(), n),
            What::Deleted => (DELETED, 0.0),
        };
        let mut p = self.all.clone();
        p.set("x", ParamValue::Float(self.pos.x));
        p.set("y", ParamValue::Float(self.pos.y));
        p.set("people", ParamValue::Int(people as i64));
        p.set("kind", ParamValue::Enum(kind.into()));
        p
    }
}

fn number_in(p: &Params, column: &str) -> f64 {
    match p.get(column) {
        Some(ParamValue::Float(v)) => *v,
        Some(ParamValue::Int(v)) => *v as f64,
        _ => 0.0,
    }
}

/// Whether the table can turn a place and give it another look.
pub fn has_turn(k: &ParamKind) -> bool {
    let ParamKind::Table { columns, .. } = k else {
        return false;
    };
    let has = |id: &str| columns.iter().any(|c| c.id == id);
    has("turn") && has("look")
}

/// The largest number of rows of the table.
pub fn max_rows(k: &ParamKind) -> usize {
    match k {
        ParamKind::Table { max_rows, .. } => *max_rows as usize,
        _ => 0,
    }
}

pub fn read(v: &ParamValue) -> Vec<Row> {
    match v {
        ParamValue::List(rows) => rows.iter().map(Row::read).collect(),
        _ => Vec::new(),
    }
}

pub fn write(rows: &[Row]) -> ParamValue {
    ParamValue::List(rows.iter().map(Row::write).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_come_back_as_they_were() {
        let at = DVec2::new(120.5, -7.0);
        let rows: Vec<Row> = [
            What::ByItself,
            What::Kind(Kind::City),
            What::People(320.0),
            What::Deleted,
        ]
        .map(|w| Row::new(at, w))
        .to_vec();
        let back = read(&write(&rows));
        let what = |r: &[Row]| r.iter().map(|r| (r.pos, r.what)).collect::<Vec<_>>();
        assert_eq!(what(&back), what(&rows));
    }

    #[test]
    fn unknown_columns_stay() {
        let p = Params::new()
            .with("x", ParamValue::Float(1.0))
            .with("founded", ParamValue::Float(230.0));
        let mut rows = read(&ParamValue::List(vec![p]));
        rows[0].pos.x = 5.0;
        let ParamValue::List(out) = write(&rows) else {
            panic!("a list")
        };
        assert_eq!(out[0].get("founded"), Some(&ParamValue::Float(230.0)));
        assert_eq!(out[0].get("x"), Some(&ParamValue::Float(5.0)));
    }

    #[test]
    fn the_kind_follows_the_number() {
        let kinds = [40.0, 150.0, 1000.0, 5000.0].map(Kind::of_people);
        assert_eq!(kinds, Kind::ALL);
        for k in Kind::ALL {
            assert_eq!(Kind::of_people(k.people()), k);
        }
    }
}
