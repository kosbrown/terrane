//! The pictures of the settlements. Filled by package P1 (docs/dev/v127/P1.md); until then the
//! map is the plain relief. Everything is a pure function of the world position, so tiles agree.

use super::model::History;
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

/// All that the pictures need.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub history: &'a History,
    /// The ground with `look::HALO_PX` more pixels on each side.
    pub height: &'a Field,
    pub water: &'a WaterView<'a>,
    pub world: &'a WorldInfo,
    /// Steeper ground has no fields.
    pub farm_slope_percent: f32,
    pub show: Show,
    pub seed: u64,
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
