//! Settlements: [`model`] is the simulation (package P3), [`draw`] the pictures (package P1).
//!
//! Parts of the simulation: [`numbers`] (every fixed number), [`own`] (the places that a
//! person puts on the map), [`ground`] (what the simulation
//! reads, on the work grid), [`walk`] (walks and owners), `site` (how good each site is), `step` (ten years),
//! [`trade`] (links, markets, ore), `economy` (income, trade and learning of all places in one
//! step).

pub mod draw;
mod economy;
pub mod ground;
pub mod model;
pub mod numbers;
pub mod own;
mod site;
mod step;
pub mod trade;
pub mod walk;
