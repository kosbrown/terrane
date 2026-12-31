//! terrane-view: wgpu viewport renderer, no egui (plan 2.7).
//!
//! - [`renderer`]: the renderer, its caps and passes (sky, terrain, features), offscreen targets.
//! - [`camera`]: orbit camera, projections, the LOD metric and picking rays.
//! - [`cdlod`]: CDLOD quadtree and node selection within a triangle budget.
//! - [`globe`]: the Globe view: the terrain wrapped onto a sphere, its camera and culling.
//! - [`pages`]: array-texture pages of the terrain and their page table.
//! - [`lighting`]: sun, sky light, the sky table and light maps.
//! - [`modes`]: display modes, the Flat 2D map and the feature passes (bind group 1).
//! - [`water`], [`points`], [`lines`], [`overlay`], [`reference`], [`mesh_proxy`],
//!   [`topographic`]: the feature passes and their CPU preparation.
//! - [`uploads`]: the textures, and the count of what is sent to the GPU.

pub mod camera;
pub mod cdlod;
pub mod globe;
pub(crate) mod globe_sea;
pub mod lighting;
pub mod lines;
pub mod mesh_proxy;
pub mod modes;
pub mod overlay;
pub mod pages;
pub mod points;
pub mod reference;
pub mod renderer;
pub mod topographic;
pub mod uploads;
pub mod water;
