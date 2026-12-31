//! Easy ground, harbours, passes and boat rivers of Natural Ways. Filled by package P4
//! (docs/dev/v127/P4.md); until then all values are 0.
//!
//! Resource Map and Settlements call [`ways`] with the first settings when Natural Ways is not
//! connected. It has no seed.

use crate::land::{Cancel, Land};
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::params::Params;

/// A harbour, a river landing or a pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WayPlace {
    pub pos: DVec2,
    /// 201 to 203 (`names::class`).
    pub class: u16,
    /// How good it is, 0 to 1.
    pub score: f32,
}

/// The settings of Natural Ways. `Default` = the first values of the node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaySettings {
    pub harbours: f64,
    pub passes: f64,
    /// m3 per second.
    pub boat_river: f64,
}

impl Default for WaySettings {
    fn default() -> Self {
        Self {
            harbours: 1.0,
            passes: 1.0,
            boat_river: 3.0,
        }
    }
}

impl WaySettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            harbours: p.float("harbours_amount")?,
            passes: p.float("passes_amount")?,
            boat_river: p.float("boat_river")?,
        })
    }
}

/// The natural ways of a world. The maps are on the grid S, 0 to 1.
#[derive(Clone, Debug, Default)]
pub struct Ways {
    /// The best of the next four.
    pub value: Vec<f32>,
    pub easy: Vec<f32>,
    pub harbour: Vec<f32>,
    pub pass: Vec<f32>,
    pub boat: Vec<f32>,
    pub places: Vec<WayPlace>,
}

pub fn ways(land: &Land, _s: &WaySettings, cancel: Cancel) -> Result<Ways, NodeError> {
    cancel()?;
    let zero = vec![0.0; land.len()];
    Ok(Ways {
        value: zero.clone(),
        easy: zero.clone(),
        harbour: zero.clone(),
        pass: zero.clone(),
        boat: zero,
        places: Vec::new(),
    })
}
