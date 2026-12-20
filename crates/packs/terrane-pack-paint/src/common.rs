//! Shared helpers of the paint pack: reading a paint layer from a node's resource, the cancel
//! flag inside parallel bands, and parameter builders.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::Resource;
use terrane_core::error::NodeError;
use terrane_core::field::Unit;
use terrane_core::paint::PaintLayer;
use terrane_core::params::{ParamKind, ParamSpec};

/// A Float parameter (step 0, linear).
pub const fn num(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
    unit: Unit,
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
            step: 0.0,
            unit,
            log: false,
        },
    )
}

/// The cancel flag of a request, readable inside parallel bands.
#[derive(Clone, Debug, Default)]
pub struct Cancel(pub Option<Arc<AtomicBool>>);

impl Cancel {
    /// The flag of `ctx`'s request.
    pub fn of(ctx: &EvalCtx) -> Cancel {
        Cancel(ctx.cancel_handle())
    }

    /// True once the request is cancelled.
    #[inline]
    pub fn is_set(&self) -> bool {
        self.0.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
    }
}

/// What a paint parameter points at.
#[derive(Debug)]
pub enum LayerLookup {
    /// The parameter holds no layer yet (nothing painted).
    Unset,
    /// The parameter names a resource the project does not have (or could not load).
    Missing(u64),
    /// The decoded layer.
    Layer(PaintLayer),
}

/// Decodes the resource of a paint parameter. `None` for the resource means it is missing.
pub fn decode_layer(id: Option<u64>, res: Option<Arc<Resource>>) -> Result<LayerLookup, NodeError> {
    match (id, res) {
        (None, _) => Ok(LayerLookup::Unset),
        (Some(id), None) => Ok(LayerLookup::Missing(id)),
        (Some(_), Some(r)) => Ok(LayerLookup::Layer(PaintLayer::from_resource(&r)?)),
    }
}

/// The paint layer of parameter `param` of the node in `ctx`. A missing resource gives a
/// warning and `None` (the node then works as if nothing was painted); a damaged one an error.
pub fn layer_of(
    ctx: &mut EvalCtx,
    param: &str,
    node: &str,
) -> Result<Option<PaintLayer>, NodeError> {
    let id = ctx.p().paint(param)?;
    let res = id.and_then(|i| ctx.resource(i));
    match decode_layer(id.map(|i| i.0), res)? {
        LayerLookup::Unset => Ok(None),
        LayerLookup::Missing(i) => {
            ctx.warn(format!(
                "{node}: the strokes (resource {i}) are missing; nothing is painted"
            ));
            Ok(None)
        }
        LayerLookup::Layer(l) => Ok(Some(l)),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::paint::{PaintOp, Stroke};

    #[test]
    fn decode_layer_cases() {
        assert!(matches!(
            decode_layer(None, None).unwrap(),
            LayerLookup::Unset
        ));
        assert!(matches!(
            decode_layer(Some(7), None).unwrap(),
            LayerLookup::Missing(7)
        ));
        let mut l = PaintLayer::new();
        l.push(Stroke::dab(PaintOp::Paint, [10.0, 10.0], 5.0))
            .unwrap();
        let r = Arc::new(l.to_resource().unwrap());
        match decode_layer(Some(1), Some(r)).unwrap() {
            LayerLookup::Layer(d) => assert_eq!(d.strokes(), l.strokes()),
            other => panic!("{other:?}"),
        }
        let bad = Arc::new(Resource::Bytes {
            name: "paint.tpaint".into(),
            bytes: vec![1, 2, 3].into(),
        });
        assert!(decode_layer(Some(1), Some(bad)).is_err());
    }

    #[test]
    fn cancel_flag() {
        assert!(!Cancel::default().is_set());
        let f = Arc::new(AtomicBool::new(false));
        let c = Cancel(Some(f.clone()));
        assert!(!c.is_set());
        f.store(true, Ordering::Relaxed);
        assert!(c.is_set());
    }
}
