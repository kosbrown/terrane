//! What the four nodes share: builders for settings, the inputs of both phases and the outputs.

use crate::land::LandInput;
use crate::look::{HALO_PX, LandWater, WaterView};
use crate::names::port;
use std::sync::Arc;
use terrane_core::ctx::{ActionCtx, EvalCtx, PrepareCtx};
use terrane_core::data::{Data, PortKind};
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::maskset::MaskSet;
use terrane_core::node::{ConformanceCfg, InputPlan, InputRequest};
use terrane_core::ops::hash::combine_seeds;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::paths::PathSet;
use terrane_core::points::PointSet;
use terrane_core::region::Region;
use terrane_core::spec::{Combine, InputSpec, Locality, NodeSpec};
use terrane_core::world::WorldInfo;

/// The same grid for the preview, for a build and as the maximum.
pub const LOCALITY: Locality = Locality::Global {
    base_res: 1024,
    default_res: 1024,
    max_res: 1024,
};

/// Rain in a year (mm) and mean temperature (degrees C) of a node without these wires.
pub const DEFAULT_RAIN_MM: f64 = 800.0;
pub const DEFAULT_TEMPERATURE_C: f64 = 12.0;

/// A float setting with a hard range, a slider range and a unit.
pub const fn number(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
    unit: Unit,
) -> ParamSpec {
    stepped(
        id,
        label,
        (min, max),
        (soft_min, soft_max),
        default,
        unit,
        0.0,
    )
}

/// [`number`] with a step.
pub const fn stepped(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
    unit: Unit,
    step: f64,
) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Float {
            min,
            max,
            soft_min,
            soft_max,
            default,
            step,
            unit,
            log: false,
        },
    )
}

/// The ground, required.
pub const fn height_input() -> InputSpec {
    InputSpec::new(port::HEIGHT, "Height", PortKind::Height).combine(Combine::Ground)
}

pub const fn masks_input() -> InputSpec {
    InputSpec::new(port::MASKS, "Mask set", PortKind::Masks).optional()
}

/// An optional number map: a second wire takes the place of the first one.
pub const fn scalar_input(id: &'static str, label: &'static str) -> InputSpec {
    InputSpec::new(id, label, PortKind::Scalar)
        .optional()
        .combine(Combine::Choose)
}

/// Test sizes of all four nodes.
pub fn conformance() -> ConformanceCfg {
    ConformanceCfg {
        size: 128,
        param_sets_quick: 2,
        param_sets_full: 4,
        max_ns_per_px: None,
        no_primary: true,
        ..ConformanceCfg::for_locality(LOCALITY)
    }
}

/// The inputs of the tile phase: Height with the halo of the relief (only with `height`), and
/// Masks on the request itself, so that a mask that is passed on stays the same `Arc`.
/// `prepare` gets every input all the same.
pub fn tile_inputs(out: Region, height: bool) -> InputPlan {
    let request = |input, region| InputRequest {
        input,
        region,
        lod: 0,
    };
    let mut plan = Vec::with_capacity(2);
    if height {
        plan.push(request(port::HEIGHT, out.expand_px(HALO_PX)));
    }
    plan.push(request(port::MASKS, out));
    InputPlan::Explicit(plan)
}

/// What `prepare` and an action read in the same way.
pub trait Wires {
    fn field(&self, id: &str) -> Option<&Field>;
    fn masks(&self, id: &str) -> Option<&MaskSet>;
    fn points(&self, id: &str) -> Option<&PointSet>;
    fn world(&self) -> &WorldInfo;
    fn params(&self) -> &Params;
    fn seed(&self) -> u64;
    fn cancelled(&self) -> Result<(), NodeError>;
    fn progress(&self, share: f32);
}

macro_rules! wires {
    ($ctx:ident) => {
        impl Wires for $ctx<'_> {
            fn field(&self, id: &str) -> Option<&Field> {
                self.field(id)
            }
            fn masks(&self, id: &str) -> Option<&MaskSet> {
                self.masks(id)
            }
            fn points(&self, id: &str) -> Option<&PointSet> {
                self.points(id)
            }
            fn world(&self) -> &WorldInfo {
                self.world()
            }
            fn params(&self) -> &Params {
                self.p()
            }
            fn seed(&self) -> u64 {
                self.seed()
            }
            fn cancelled(&self) -> Result<(), NodeError> {
                self.cancelled()
            }
            fn progress(&self, share: f32) {
                self.progress(share);
            }
        }
    };
}

wires!(PrepareCtx);
wires!(ActionCtx);

/// The seed of a node with the setting Seed `own` (0 for a node without one).
pub fn node_seed(ctx: &impl Wires, own: u64) -> u64 {
    combine_seeds(ctx.seed(), own)
}

/// The wires of a node as input of the shared reader. A node without an input of that name gets
/// `None`.
pub fn land_input<'a>(
    ctx: &'a impl Wires,
    rain_mm: f64,
    temp_c: f64,
) -> Result<LandInput<'a>, NodeError> {
    Ok(LandInput {
        height: ctx
            .field(port::HEIGHT)
            .ok_or_else(|| NodeError::MissingInput(port::HEIGHT.into()))?,
        masks: ctx.masks(port::MASKS),
        soil: ctx.field(port::SOIL),
        rainfall: ctx.field(port::RAINFALL),
        snowfall: ctx.field(port::SNOWFALL),
        temperature: ctx.field(port::TEMPERATURE),
        exposure: ctx.field(port::EXPOSURE),
        volcanic: ctx.field(port::VOLCANIC),
        rain_mm,
        temp_c,
    })
}

/// The ground of the tile phase (with the halo).
pub fn tile_height<'a>(ctx: &'a EvalCtx) -> Result<&'a Field, NodeError> {
    ctx.field(port::HEIGHT)
        .ok_or_else(|| NodeError::MissingInput(port::HEIGHT.into()))
}

/// The water of the tile phase.
pub fn tile_water<'a>(ctx: &'a EvalCtx, coarse: &'a LandWater) -> WaterView<'a> {
    WaterView {
        coarse,
        region: ctx.region(),
        masks: ctx.masks(port::MASKS),
    }
}

/// Shared empty values for the outputs of one request.
pub struct Empty {
    region: Region,
    mask: Arc<Field>,
}

impl Empty {
    pub fn new(region: Region) -> Self {
        Self {
            region,
            mask: Arc::new(Field::new(FieldKind::Mask, region)),
        }
    }

    /// A mask of 0. Every call gives the same `Arc`.
    pub fn mask(&self) -> Arc<Field> {
        self.mask.clone()
    }

    /// An empty value of a port kind.
    pub fn of(&self, kind: PortKind) -> Data {
        match kind {
            PortKind::Mask => self.mask().into(),
            PortKind::Masks => MaskSet::default().into(),
            PortKind::Path => PathSet::default().into(),
            PortKind::Points => PointSet::default().into(),
            PortKind::Height => Field::new(FieldKind::Height, self.region).into(),
            PortKind::Scalar => Field::new(FieldKind::Scalar, self.region).into(),
            PortKind::Vector2 => Field::new(FieldKind::Vector2, self.region).into(),
            PortKind::Color => Field::new(FieldKind::Color, self.region).into(),
        }
    }
}

/// Set every output of `spec` to an empty value. A build finer than S also evaluates the levels
/// between S and the request; nobody reads them, so they cost nothing this way.
pub fn set_empty(ctx: &mut EvalCtx, spec: &NodeSpec) {
    let empty = Empty::new(ctx.region());
    for o in spec.outputs {
        ctx.set(o.id, empty.of(o.kind));
    }
}

/// The input set (all maps of it, or the maps of `keep`) with the maps `own` added. Equal maps
/// stay one `Arc`.
pub fn mask_set(
    input: Option<&MaskSet>,
    keep: Option<&[&str]>,
    own: impl IntoIterator<Item = (&'static str, Arc<Field>)>,
) -> Result<MaskSet, NodeError> {
    let mut out = MaskSet::default();
    for (k, f) in input.into_iter().flat_map(|m| &m.maps) {
        if keep.is_none_or(|keep| keep.contains(&k.as_ref())) {
            out.maps.insert(k.clone(), f.clone());
        }
    }
    for (k, f) in own {
        out.insert(k, f)?;
    }
    Ok(out)
}

/// The metres of the halo of `input` on pixels of `px` metres.
pub fn halo_m(px: f64, input: &str) -> f64 {
    if input == port::HEIGHT {
        f64::from(HALO_PX) * px
    } else {
        0.0
    }
}

/// The world is so wide that one value for the climate is no longer right.
pub fn needs_climate(world: &WorldInfo) -> bool {
    world.rect.size().x >= crate::names::ONE_CLIMATE_BELOW_M
}
