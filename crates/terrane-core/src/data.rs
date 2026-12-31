//! Data kinds that flow along graph wires, port kinds and resources (plan 2.2).
//!
//! Owner: E0b.

use crate::field::{Field, FieldKind};
use crate::maskset::MaskSet;
use crate::paths::PathSet;
use crate::points::PointSet;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A value on a wire. Cheap to clone (shared).
#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    Field(Arc<Field>),
    Paths(Arc<PathSet>),
    Points(Arc<PointSet>),
    Masks(Arc<MaskSet>),
}

/// The kind of a port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PortKind {
    Height,
    Mask,
    Scalar,
    Vector2,
    Color,
    Path,
    Points,
    Masks,
}

/// How an output of one kind connects to an input of another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connect {
    /// Same kind.
    Direct,
    /// Implicit conversion: Mask to Scalar, Height to Scalar.
    Implicit,
    /// Needs a node tagged `convert` in between.
    NeedsConvert,
}

impl PortKind {
    /// The port kind of a field kind.
    pub const fn of_field(k: FieldKind) -> PortKind {
        match k {
            FieldKind::Height => PortKind::Height,
            FieldKind::Mask => PortKind::Mask,
            FieldKind::Scalar => PortKind::Scalar,
            FieldKind::Vector2 => PortKind::Vector2,
            FieldKind::Color => PortKind::Color,
        }
    }

    /// The field kind of a field port, `None` for Path, Points and Masks.
    pub const fn field_kind(self) -> Option<FieldKind> {
        match self {
            PortKind::Height => Some(FieldKind::Height),
            PortKind::Mask => Some(FieldKind::Mask),
            PortKind::Scalar => Some(FieldKind::Scalar),
            PortKind::Vector2 => Some(FieldKind::Vector2),
            PortKind::Color => Some(FieldKind::Color),
            PortKind::Path | PortKind::Points | PortKind::Masks => None,
        }
    }

    /// How an output of kind `self` connects to an input of kind `to` (plan 2.2).
    pub fn connect_to(self, to: PortKind) -> Connect {
        if self == to {
            Connect::Direct
        } else if to == PortKind::Scalar && matches!(self, PortKind::Mask | PortKind::Height) {
            Connect::Implicit
        } else {
            Connect::NeedsConvert
        }
    }
}

impl Data {
    /// The port kind of the value.
    pub fn kind(&self) -> PortKind {
        match self {
            Data::Field(f) => PortKind::of_field(f.kind),
            Data::Paths(_) => PortKind::Path,
            Data::Points(_) => PortKind::Points,
            Data::Masks(_) => PortKind::Masks,
        }
    }

    pub fn as_field(&self) -> Option<&Arc<Field>> {
        match self {
            Data::Field(f) => Some(f),
            _ => None,
        }
    }

    pub fn as_paths(&self) -> Option<&Arc<PathSet>> {
        match self {
            Data::Paths(p) => Some(p),
            _ => None,
        }
    }

    pub fn as_points(&self) -> Option<&Arc<PointSet>> {
        match self {
            Data::Points(p) => Some(p),
            _ => None,
        }
    }

    pub fn as_masks(&self) -> Option<&Arc<MaskSet>> {
        match self {
            Data::Masks(m) => Some(m),
            _ => None,
        }
    }

    /// Bytes held by the value (fields and mask maps; paths and points are estimated).
    pub fn bytes(&self) -> u64 {
        match self {
            Data::Field(f) => f.bytes(),
            Data::Masks(m) => m.maps.values().map(|f| f.bytes()).sum(),
            Data::Paths(p) => p.paths.iter().map(|c| c.knots.len() as u64 * 96).sum(),
            Data::Points(p) => p.len() as u64 * (34 + 4 * p.extra.len() as u64),
        }
    }
}

impl From<Field> for Data {
    fn from(f: Field) -> Self {
        Data::Field(Arc::new(f))
    }
}
impl From<Arc<Field>> for Data {
    fn from(f: Arc<Field>) -> Self {
        Data::Field(f)
    }
}
impl From<PathSet> for Data {
    fn from(p: PathSet) -> Self {
        Data::Paths(Arc::new(p))
    }
}
impl From<Arc<PathSet>> for Data {
    fn from(p: Arc<PathSet>) -> Self {
        Data::Paths(p)
    }
}
impl From<PointSet> for Data {
    fn from(p: PointSet) -> Self {
        Data::Points(Arc::new(p))
    }
}
impl From<Arc<PointSet>> for Data {
    fn from(p: Arc<PointSet>) -> Self {
        Data::Points(p)
    }
}
impl From<MaskSet> for Data {
    fn from(m: MaskSet) -> Self {
        Data::Masks(Arc::new(m))
    }
}
impl From<Arc<MaskSet>> for Data {
    fn from(m: Arc<MaskSet>) -> Self {
        Data::Masks(m)
    }
}

/// Id of a document resource (images, paint strokes, tables). The store is E6's
/// `project::resources`; the contract only needs the id and the value type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ResourceId(pub u64);

/// A resource value as nodes see it. `#[non_exhaustive]` since the contract freeze (E1b): new
/// variants (for example a decoded paint layer, request of E6) can be added later without
/// breaking matches outside terrane-core.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Resource {
    /// A raster, for example an imported image or a baked paint layer.
    Field(Arc<Field>),
    /// Raw bytes with a file name, for example an imported mesh.
    Bytes { name: String, bytes: Arc<[u8]> },
    /// Text.
    Text(String),
    /// Structured data.
    Json(serde_json::Value),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::Region;

    #[test]
    fn port_kinds_and_connect() {
        assert_eq!(
            PortKind::Mask.connect_to(PortKind::Scalar),
            Connect::Implicit
        );
        assert_eq!(
            PortKind::Height.connect_to(PortKind::Scalar),
            Connect::Implicit
        );
        assert_eq!(
            PortKind::Scalar.connect_to(PortKind::Height),
            Connect::NeedsConvert
        );
        assert_eq!(PortKind::Color.connect_to(PortKind::Color), Connect::Direct);
        for k in [
            FieldKind::Height,
            FieldKind::Mask,
            FieldKind::Scalar,
            FieldKind::Vector2,
            FieldKind::Color,
        ] {
            assert_eq!(PortKind::of_field(k).field_kind(), Some(k));
        }
        assert_eq!(PortKind::Masks.field_kind(), None);
    }

    #[test]
    fn data_conversions() {
        let f = Field::new(FieldKind::Mask, Region::on_grid(1.0, 0, 0, 2, 2));
        let d: Data = f.into();
        assert_eq!(d.kind(), PortKind::Mask);
        assert_eq!(d.bytes(), 16);
        assert!(d.as_field().is_some() && d.as_paths().is_none());
        let p: Data = PathSet::default().into();
        assert_eq!(p.kind(), PortKind::Path);
        assert!(p.as_paths().is_some());
        let q: Data = PointSet::default().into();
        assert_eq!(q.kind(), PortKind::Points);
        assert!(q.as_points().is_some());
        let m: Data = MaskSet::default().into();
        assert_eq!(m.kind(), PortKind::Masks);
        assert!(m.as_masks().is_some());
        assert_eq!(m.bytes(), 0);
    }
}
