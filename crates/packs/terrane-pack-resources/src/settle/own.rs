//! My places (docs/dev/v127/P6.md): the rows of the setting `my_places`, that a person puts on the
//! map or that Keep places writes. The tool in the viewport changes the same rows.

use crate::common::number;
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::field::Unit;
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params, UiHint};

/// Id of the setting.
pub const MY_PLACES: &str = "my_places";
/// Most rows: more than the places and ruins of a full map.
pub const MAX_ROWS: u32 = 20_000;

/// Ids of the columns.
pub mod col {
    /// World position in metres.
    pub const X: &str = "x";
    pub const Y: &str = "y";
    pub const KIND: &str = "kind";
    /// People in the place; 0 = not given.
    pub const PEOPLE: &str = "people";
    /// Year in which the place begins.
    pub const FOUNDED: &str = "founded";
    /// The year of Keep places, also 0. A row is a kept one when it has an own number.
    pub const KEPT: &str = "kept";
    /// People in the year of Keep places; 0 = a ruin then.
    pub const KEPT_PEOPLE: &str = "kept_people";
    /// The own number of a kept place, from 1; 0 = none. It stays when other rows go.
    pub const NUMBER: &str = "number";
    /// The own number of the place that the first people came from; 0 = none.
    pub const MOTHER: &str = "mother";
    /// The rest is the state in the year of Keep places, for a map without a history.
    /// 1 to 5; 0 = not known.
    pub const LEVEL: &str = "level";
    /// People in the country around the place.
    pub const AROUND: &str = "around";
    /// People that live from the fields of the place.
    pub const FARMED: &str = "farmed";
    /// People that one km2 of its best fields feeds.
    pub const FIELD_PEOPLE: &str = "field_people";
    /// How far the drawing of the place is turned to the left (degrees).
    pub const TURN: &str = "turn";
    /// Each number is another drawing of the place.
    pub const LOOK: &str = "look";
}

/// Ids of the column `kind`.
pub mod kind {
    pub const BY_ITSELF: &str = "by_itself";
    pub const HAMLET: &str = "hamlet";
    pub const VILLAGE: &str = "village";
    pub const TOWN: &str = "town";
    pub const CITY: &str = "city";
    pub const DELETED: &str = "deleted";
}

// Words: docs/dev/v127/approve.md (this whole block)
static KINDS: &[(&str, &str)] = &[
    (kind::BY_ITSELF, "By itself"),
    (kind::HAMLET, "Hamlet"),
    (kind::VILLAGE, "Village"),
    (kind::TOWN, "Town"),
    (kind::CITY, "City"),
    (kind::DELETED, "Deleted"),
];

const FAR_M: f64 = 10_000_000.0;
/// The largest number of a look.
pub const MAX_LOOK: i64 = 1_000_000;

const fn kept(id: &'static str, label: &'static str) -> ParamSpec {
    number(id, label, (0.0, 1e9), (0.0, 1e6), 0.0, Unit::None).ui(UiHint::Hidden)
}

const fn whole(id: &'static str, label: &'static str, max: i64) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Int {
            min: 0,
            max,
            default: 0,
        },
    )
}

/// The columns of My places. A person does not see those after `people`: Keep places fills them, and
/// the tool in the viewport sets the last two.
pub static COLUMNS: &[ParamSpec] = &[
    number(
        col::X,
        "X",
        (-FAR_M, FAR_M),
        (0.0, 16_000.0),
        0.0,
        Unit::Metres,
    ),
    number(
        col::Y,
        "Y",
        (-FAR_M, FAR_M),
        (0.0, 16_000.0),
        0.0,
        Unit::Metres,
    ),
    ParamSpec::new(
        col::KIND,
        "Kind",
        ParamKind::Enum {
            options: KINDS,
            default: kind::BY_ITSELF,
        },
    )
    .help("By itself: the place grows and shrinks. Deleted: no place begins here."),
    whole(col::PEOPLE, "People", 1_000_000)
        .help("The place always has this many people. 0 uses the number of the kind."),
    whole(col::FOUNDED, "Founded", 2000).ui(UiHint::Hidden),
    whole(col::KEPT, "Kept", 2000).ui(UiHint::Hidden),
    kept(col::KEPT_PEOPLE, "Kept people"),
    whole(col::NUMBER, "Number", 1_000_000).ui(UiHint::Hidden),
    whole(col::MOTHER, "Mother", 1_000_000).ui(UiHint::Hidden),
    whole(col::LEVEL, "Level", 5).ui(UiHint::Hidden),
    kept(col::AROUND, "Around"),
    kept(col::FARMED, "Farmed"),
    kept(col::FIELD_PEOPLE, "Field people"),
    number(
        col::TURN,
        "Turn",
        (-360.0, 360.0),
        (0.0, 360.0),
        0.0,
        Unit::Degrees,
    )
    .ui(UiHint::Hidden),
    whole(col::LOOK, "Look", MAX_LOOK).ui(UiHint::Hidden),
];

/// The column `kind`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    ByItself,
    Hamlet,
    Village,
    Town,
    City,
    Deleted,
}

impl Kind {
    const ALL: [Kind; 6] = [
        Kind::ByItself,
        Kind::Hamlet,
        Kind::Village,
        Kind::Town,
        Kind::City,
        Kind::Deleted,
    ];

    pub fn id(self) -> &'static str {
        KINDS[self as usize].0
    }

    fn of(id: &str) -> Self {
        let found = Self::ALL.into_iter().find(|k| k.id() == id);
        found.unwrap_or_default()
    }

    /// People in a place of this kind when the row has no number.
    pub fn people(self) -> Option<f64> {
        match self {
            Kind::Hamlet => Some(40.0),
            Kind::Village => Some(250.0),
            Kind::Town => Some(2000.0),
            Kind::City => Some(10_000.0),
            Kind::ByItself | Kind::Deleted => None,
        }
    }
}

/// One row of My places.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OwnPlace {
    pub pos: DVec2,
    pub kind: Kind,
    pub people: u32,
    pub founded: u32,
    pub kept: u32,
    pub kept_people: f64,
    pub number: u32,
    pub mother: u32,
    pub level: u32,
    pub around: f64,
    pub farmed: f64,
    pub field_people: f64,
    pub turn: f64,
    pub look: u32,
}

impl OwnPlace {
    /// A place that grows by itself.
    pub fn at(pos: DVec2) -> Self {
        Self {
            pos,
            ..Self::default()
        }
    }

    pub fn is_deleted(&self) -> bool {
        self.kind == Kind::Deleted
    }

    /// The row comes from Keep places. The year alone does not say it: a person can keep year 0.
    pub fn is_kept(&self) -> bool {
        self.number > 0
    }

    /// The people that the place always has; `None` = it grows by itself.
    pub fn fixed_people(&self) -> Option<f64> {
        match (self.kind, self.people) {
            (Kind::Deleted, _) => None,
            (kind, 0) => kind.people(),
            (_, people) => Some(people.into()),
        }
    }

    fn from_row(r: &Params) -> Result<Self, NodeError> {
        let whole = |id: &str| r.int(id).map(|v| v.max(0) as u32);
        Ok(Self {
            pos: DVec2::new(r.float(col::X)?, r.float(col::Y)?),
            kind: Kind::of(r.choice(col::KIND)?),
            people: whole(col::PEOPLE)?,
            founded: whole(col::FOUNDED)?,
            kept: whole(col::KEPT)?,
            kept_people: r.float(col::KEPT_PEOPLE)?,
            number: whole(col::NUMBER)?,
            mother: whole(col::MOTHER)?,
            level: whole(col::LEVEL)?,
            around: r.float(col::AROUND)?,
            farmed: r.float(col::FARMED)?,
            field_people: r.float(col::FIELD_PEOPLE)?,
            turn: r.float(col::TURN)?,
            look: whole(col::LOOK)?,
        })
    }

    fn to_row(self) -> Params {
        let whole = |v: u32| ParamValue::Int(v.into());
        Params::new()
            .with(col::X, ParamValue::Float(self.pos.x))
            .with(col::Y, ParamValue::Float(self.pos.y))
            .with(col::KIND, ParamValue::Enum(self.kind.id().into()))
            .with(col::PEOPLE, whole(self.people))
            .with(col::FOUNDED, whole(self.founded))
            .with(col::KEPT, whole(self.kept))
            .with(col::KEPT_PEOPLE, ParamValue::Float(self.kept_people))
            .with(col::NUMBER, whole(self.number))
            .with(col::MOTHER, whole(self.mother))
            .with(col::LEVEL, whole(self.level))
            .with(col::AROUND, ParamValue::Float(self.around))
            .with(col::FARMED, ParamValue::Float(self.farmed))
            .with(col::FIELD_PEOPLE, ParamValue::Float(self.field_people))
            .with(col::TURN, ParamValue::Float(self.turn))
            .with(col::LOOK, whole(self.look))
    }
}

/// The rows of the setting.
pub fn read(p: &Params) -> Result<Vec<OwnPlace>, NodeError> {
    p.list(MY_PLACES)?.iter().map(OwnPlace::from_row).collect()
}

/// The value of the setting.
pub fn write(rows: &[OwnPlace]) -> ParamValue {
    ParamValue::List(rows.iter().map(|r| r.to_row()).collect())
}
