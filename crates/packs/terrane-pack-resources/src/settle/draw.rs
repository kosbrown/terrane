//! The pictures of the settlements. Filled by package P1 (docs/dev/v127/P1.md); until then the
//! map is the plain relief. Everything is a pure function of the world position, so tiles agree.

use super::model::History;
use crate::land::{Cancel, Land};
use crate::look::{self, WaterView};
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;

/// What the Map output shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Show {
    #[default]
    Settlements,
    /// The scarcest need of each cell.
    Need,
}

/// Outlines, fields, paths and houses of all places. Made once in `prepare`, because a tile sees
/// only a small part of the ground.
#[derive(Clone, Debug, Default)]
pub struct Plan {}

impl Plan {
    pub fn bytes(&self) -> u64 {
        0
    }
}

/// The plan of the places of `h` on `land`. Ground steeper than `farm_slope_percent` has no
/// fields.
pub fn plan(
    _h: &History,
    _land: &Land,
    _farm_slope_percent: f32,
    _seed: u64,
    cancel: Cancel,
) -> Result<Plan, NodeError> {
    cancel()?;
    Ok(Plan::default())
}

/// All that the pictures need.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub history: &'a History,
    pub plan: &'a Plan,
    /// The ground with `look::HALO_PX` more pixels on each side.
    pub height: &'a Field,
    pub water: &'a WaterView<'a>,
    pub world: &'a WorldInfo,
    pub show: Show,
    pub cancel: Cancel<'a>,
}

/// The Map output on `r`.
pub fn map(s: &Scene, r: Region) -> Result<Field, NodeError> {
    look::to_color(r, &look::relief(s.height, s.water, r, s.world))
}

/// Ground with houses on `r`, 0 to 1.
pub fn buildings(_s: &Scene, r: Region) -> Result<Field, NodeError> {
    Ok(Field::new(FieldKind::Mask, r))
}

/// Ground in use as fields on `r`, 0 to 1.
pub fn fields(_s: &Scene, r: Region) -> Result<Field, NodeError> {
    Ok(Field::new(FieldKind::Mask, r))
}
