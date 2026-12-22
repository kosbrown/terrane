//! Output-adjust group (HL18): optional pointwise changes the evaluator applies to the height
//! output of a node after its `eval`.
//!
//! Owner: HL18. Own design, textbook maths: the operations of a "levels" control, on heights
//! measured as a fraction `t` of the world's height range (`t = (h - lo) / (hi - lo)`), in
//! this order:
//!
//! 1. **Invert**: `t = 1 - t` (the world's highest point becomes its lowest).
//! 2. **Gain**: `t = gain * t` (scales the height above the world's floor).
//! 3. **Gamma**: `t = t^gamma` for `t > 0` (below 1 lifts the low ground, above 1 lowers it;
//!    values at or below the floor are kept, so the curve is continuous at 0).
//! 4. **Remap**: `t = low + t * (high - low)` (the range 0..1 onto `low..high`).
//! 5. **Clamp**: `t` limited to `0..1` (the world's height range).
//! 6. **Mix**: `out = lerp(primary_in, adjusted, mix)` with the node's primary input.
//!
//! The group is **pointwise only**: no smoothing, which would need a halo. So a tiled request
//! gives the same bits as a direct one. Its values are framework parameters (prefix
//! [`ADJUST_PREFIX`]) in the node's raw params, like the mask strength; an absent or all-default
//! group is the identity and the node's bits stay unchanged (the evaluator skips it). The
//! settings are part of the step's cache key. The group runs before the framework mask blend,
//! so a mask limits the adjusted result too, and on the final level of a Global node only.
//!
//! Which nodes get it: [`supports`] (the `NodeSpec::output_adjust` flag and a height output).
//! The volume-rule nodes (Surface pack and the other nodes whose conformance checks volume)
//! turn the flag off: a pointwise change would break their volume rule.

use crate::data::PortKind;
use crate::error::NodeError;
use crate::eval::cache::KeyHasher;
use crate::field::Field;
use crate::ops::fmath;
use crate::ops::par;
use crate::params::{ParamKind, ParamSpec, ParamValue, Params};
use crate::spec::NodeSpec;

/// Prefix of every parameter of the group (a framework name: packs never use `fx.`).
pub const ADJUST_PREFIX: &str = "fx.adjust.";
/// Label of the inspector group.
pub const GROUP_LABEL: &str = "Adjust";

/// Invert the height range (Bool).
pub const INVERT: &str = "fx.adjust.invert";
/// Multiply the height above the floor (Float).
pub const GAIN: &str = "fx.adjust.gain";
/// Gamma curve exponent (Float).
pub const GAMMA: &str = "fx.adjust.gamma";
/// Low end of the remapped range, fraction of the world height range (Float).
pub const REMAP_LOW: &str = "fx.adjust.remap_low";
/// High end of the remapped range, fraction of the world height range (Float).
pub const REMAP_HIGH: &str = "fx.adjust.remap_high";
/// Clamp to the world height range (Bool).
pub const CLAMP: &str = "fx.adjust.clamp";
/// Mix with the primary input: 0 = the input, 1 = the adjusted output (Float).
pub const MIX: &str = "fx.adjust.mix";

/// Hard range of Gain. 16x is far beyond any useful height scale; above it the result leaves
/// the world range for any input.
const GAIN_MAX: f64 = 16.0;
/// Soft (slider) range of Gain.
const GAIN_SOFT_MAX: f64 = 4.0;
/// Hard range of Gamma: 1/20..20. Outside it the curve is a step for 8-bit previews.
const GAMMA_MIN: f64 = 0.05;
const GAMMA_MAX: f64 = 20.0;
/// Soft (slider) range of Gamma: a factor 5 both ways covers ordinary contrast changes.
const GAMMA_SOFT_MIN: f64 = 0.2;
const GAMMA_SOFT_MAX: f64 = 5.0;
/// Hard range of the remap ends, fraction of the world height range: one range below the
/// floor to one range above the top.
const REMAP_MIN: f64 = -1.0;
const REMAP_MAX: f64 = 2.0;

/// The parameters of the group, in inspector order. Defaults are the identity.
pub static PARAMS: [ParamSpec; 7] = [
    ParamSpec::new(INVERT, "Invert", ParamKind::Bool { default: false })
        .group(GROUP_LABEL)
        .help("Turn the heights upside down within the world's height range."),
    soft_float(GAIN, "Gain", 0.0, GAIN_MAX, 0.0, GAIN_SOFT_MAX, 1.0)
        .group(GROUP_LABEL)
        .help("Multiply the height above the world's floor. 1 keeps it."),
    soft_float(
        GAMMA,
        "Gamma",
        GAMMA_MIN,
        GAMMA_MAX,
        GAMMA_SOFT_MIN,
        GAMMA_SOFT_MAX,
        1.0,
    )
    .group(GROUP_LABEL)
    .help("Bend the height curve: below 1 lifts low ground, above 1 lowers it. 1 keeps it."),
    soft_float(REMAP_LOW, "Remap low", REMAP_MIN, REMAP_MAX, 0.0, 1.0, 0.0)
        .group(GROUP_LABEL)
        .help("Where the world's floor goes, as a fraction of the world's height range."),
    soft_float(
        REMAP_HIGH,
        "Remap high",
        REMAP_MIN,
        REMAP_MAX,
        0.0,
        1.0,
        1.0,
    )
    .group(GROUP_LABEL)
    .help("Where the world's top goes, as a fraction of the world's height range."),
    ParamSpec::new(CLAMP, "Clamp", ParamKind::Bool { default: false })
        .group(GROUP_LABEL)
        .help("Keep the result inside the world's height range."),
    ParamSpec::float(MIX, "Mix with input", 0.0, 1.0, 1.0)
        .group(GROUP_LABEL)
        .help("Blend the adjusted result with the node's input: 0 gives the input, 1 the result."),
];

/// A float spec with a soft range inside the hard one.
const fn soft_float(
    id: &'static str,
    label: &'static str,
    min: f64,
    max: f64,
    soft_min: f64,
    soft_max: f64,
    default: f64,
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
            unit: crate::field::Unit::None,
            log: false,
        },
    )
}

/// The output the group adjusts: the node's first height output, if the node has the group.
pub fn adjusted_output(spec: &NodeSpec) -> Option<&'static str> {
    if !spec.output_adjust {
        return None;
    }
    spec.outputs
        .iter()
        .find(|o| o.kind == PortKind::Height)
        .map(|o| o.id)
}

/// True if the node shows and runs the group.
pub fn supports(spec: &NodeSpec) -> bool {
    adjusted_output(spec).is_some()
}

/// The input that "Mix with input" blends with: the primary input, when the primary pair is a
/// height input and the adjusted output.
pub fn mix_input(spec: &NodeSpec) -> Option<&'static str> {
    let out = adjusted_output(spec)?;
    let (input, primary_out) = spec.primary?;
    let is_height = spec
        .input(input)
        .is_some_and(|i| i.kind == PortKind::Height);
    (primary_out == out && is_height).then_some(input)
}

/// The settings of the group, parsed once from a node's raw params.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adjust {
    pub invert: bool,
    pub gain: f32,
    pub gamma: f32,
    pub remap_low: f32,
    pub remap_high: f32,
    pub clamp: bool,
    pub mix: f32,
}

impl Default for Adjust {
    fn default() -> Self {
        Self {
            invert: false,
            gain: 1.0,
            gamma: 1.0,
            remap_low: 0.0,
            remap_high: 1.0,
            clamp: false,
            mix: 1.0,
        }
    }
}

impl Adjust {
    /// The group of `raw` (values checked and clamped like node params); `None` when it is the
    /// identity, so the evaluator leaves the output alone. A value of the wrong type is a
    /// `BadParam` error.
    pub fn from_raw(raw: &Params) -> Result<Option<Self>, NodeError> {
        if !raw.iter().any(|(id, _)| id.starts_with(ADJUST_PREFIX)) {
            return Ok(None);
        }
        let p = Params::normalize(&PARAMS, raw)?;
        let a = Self {
            invert: p.bool(INVERT)?,
            gain: p.float32(GAIN)?,
            gamma: p.float32(GAMMA)?,
            remap_low: p.float32(REMAP_LOW)?,
            remap_high: p.float32(REMAP_HIGH)?,
            clamp: p.bool(CLAMP)?,
            mix: p.float32(MIX)?,
        };
        Ok((!a.is_identity()).then_some(a))
    }

    /// True if every setting is at its default.
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }

    /// Add the settings to a cache key.
    pub fn hash_into(&self, h: &mut KeyHasher) {
        h.str("adjust", "v1")
            .u64("invert", u64::from(self.invert))
            .f64("gain", f64::from(self.gain))
            .f64("gamma", f64::from(self.gamma))
            .f64("remap_low", f64::from(self.remap_low))
            .f64("remap_high", f64::from(self.remap_high))
            .u64("clamp", u64::from(self.clamp))
            .f64("mix", f64::from(self.mix));
    }

    /// The adjusted copy of `out`. `height_range` is the world's `(lo, hi)`; `primary_in` is
    /// the node's primary input (cropped to `out`'s region here), needed when `mix < 1`.
    pub fn apply(
        &self,
        out: &Field,
        primary_in: Option<&Field>,
        height_range: (f32, f32),
    ) -> Result<Field, NodeError> {
        let (lo, hi) = height_range;
        let span = hi - lo;
        if !(span.is_finite() && span > 0.0) {
            return Err(NodeError::Contract(format!(
                "Adjust: the world height range {lo}..{hi} is empty; set a valid range in the \
                 document properties"
            )));
        }
        let input = self.mix_source(out, primary_in)?;
        let mut res = out.clone();
        let ch = res.channels as usize;
        let w = res.w() as usize;
        let input_data = input.as_ref().map(Field::data);
        par::for_rows_mut(&mut res, |rows, band| {
            let start = rows.start as usize * w * ch;
            for (i, v) in band.iter_mut().enumerate() {
                let adjusted = lo + self.adjust_fraction((*v - lo) / span) * span;
                *v = match input_data {
                    Some(d) => mix_exact(d[start + i], adjusted, self.mix),
                    None => adjusted,
                };
            }
        });
        Ok(res)
    }

    /// Steps 1-5 on a height as a fraction of the world range.
    fn adjust_fraction(&self, t: f32) -> f32 {
        let mut t = if self.invert { 1.0 - t } else { t };
        t *= self.gain;
        if self.gamma != 1.0 && t > 0.0 {
            t = fmath::powf(t, self.gamma);
        }
        t = self.remap_low + t * (self.remap_high - self.remap_low);
        if self.clamp { t.clamp(0.0, 1.0) } else { t }
    }

    /// The primary input on `out`'s region when the mix needs it.
    fn mix_source(
        &self,
        out: &Field,
        primary_in: Option<&Field>,
    ) -> Result<Option<Field>, NodeError> {
        if self.mix >= 1.0 {
            return Ok(None);
        }
        let Some(input) = primary_in else {
            return Ok(None);
        };
        if input.channels != out.channels {
            return Err(NodeError::Contract(format!(
                "Adjust: the input has {} channels, the output {}",
                input.channels, out.channels
            )));
        }
        input.crop(&out.region).map(Some)
    }
}

/// `(1 - t) * a + t * b`, exact at `t = 0` and `t = 1` also for non-finite values.
fn mix_exact(a: f32, b: f32, t: f32) -> f32 {
    if t <= 0.0 {
        a
    } else if t >= 1.0 {
        b
    } else {
        (1.0 - t) * a + t * b
    }
}

/// The raw value of a group parameter, or its default.
pub fn raw_value(raw: &Params, id: &str) -> Option<ParamValue> {
    let spec = PARAMS.iter().find(|p| p.id == id)?;
    Some(raw.get(id).cloned().unwrap_or_else(|| spec.default_value()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::FieldKind;
    use crate::region::Region;
    use crate::spec::{InputSpec, OutputSpec};

    const RANGE: (f32, f32) = (0.0, 100.0);

    fn line(values: &[f32]) -> Field {
        let r = Region::on_grid(1.0, 3, -2, values.len() as u32, 1);
        Field::from_vec(FieldKind::Height, r, 1, values).unwrap()
    }

    fn with(id: &str, v: ParamValue) -> Adjust {
        Adjust::from_raw(&Params::new().with(id, v))
            .unwrap()
            .unwrap()
    }

    fn apply(a: Adjust, values: &[f32]) -> Vec<f32> {
        a.apply(&line(values), None, RANGE).unwrap().data().to_vec()
    }

    /// Equal within f32 rounding of the normalise-adjust-denormalise round trip.
    fn assert_close(got: &[f32], want: &[f32]) {
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() <= 1e-4, "{got:?} != {want:?}");
        }
    }

    #[test]
    fn absent_or_default_group_is_the_identity() {
        assert_eq!(Adjust::from_raw(&Params::new()).unwrap(), None);
        let defaults = Params::defaults(&PARAMS);
        assert_eq!(Adjust::from_raw(&defaults).unwrap(), None);
        let other = Params::new().with("v", ParamValue::Float(3.0));
        assert_eq!(Adjust::from_raw(&other).unwrap(), None);
    }

    #[test]
    fn wrong_value_type_is_a_bad_param() {
        let raw = Params::new().with(GAIN, ParamValue::Bool(true));
        assert!(matches!(
            Adjust::from_raw(&raw),
            Err(NodeError::BadParam { .. })
        ));
    }

    #[test]
    fn values_are_clamped_to_the_hard_range() {
        let a = with(GAIN, ParamValue::Float(1e9));
        assert_eq!(a.gain, GAIN_MAX as f32);
    }

    #[test]
    fn invert_mirrors_the_world_range() {
        let a = with(INVERT, ParamValue::Bool(true));
        assert_eq!(apply(a, &[0.0, 25.0, 100.0]), vec![100.0, 75.0, 0.0]);
    }

    #[test]
    fn gain_scales_the_height_above_the_floor() {
        let a = with(GAIN, ParamValue::Float(2.0));
        assert_close(&apply(a, &[10.0, 60.0]), &[20.0, 120.0]);
    }

    #[test]
    fn gamma_bends_the_curve_and_keeps_the_ends() {
        let a = with(GAMMA, ParamValue::Float(2.0));
        assert_eq!(
            apply(a, &[0.0, 50.0, 100.0, -10.0]),
            vec![0.0, 25.0, 100.0, -10.0]
        );
    }

    #[test]
    fn remap_moves_the_range_and_clamp_limits_it() {
        let raw = Params::new()
            .with(REMAP_LOW, ParamValue::Float(0.2))
            .with(REMAP_HIGH, ParamValue::Float(0.6));
        let a = Adjust::from_raw(&raw).unwrap().unwrap();
        assert_close(&apply(a, &[0.0, 50.0, 100.0]), &[20.0, 40.0, 60.0]);
        let c = with(CLAMP, ParamValue::Bool(true));
        assert_eq!(apply(c, &[-5.0, 50.0, 150.0]), vec![0.0, 50.0, 100.0]);
    }

    #[test]
    fn mix_blends_with_the_primary_input_and_is_exact_at_the_ends() {
        let a = Adjust {
            invert: true,
            mix: 0.5,
            ..Adjust::default()
        };
        let input = line(&[10.0, f32::NAN]);
        let out = line(&[30.0, 40.0]);
        let r = a.apply(&out, Some(&input), RANGE).unwrap();
        assert_eq!(r.data()[0], 0.5 * 10.0 + 0.5 * 70.0);
        let none = Adjust { mix: 0.0, ..a };
        let r = none.apply(&out, Some(&input), RANGE).unwrap();
        assert_eq!(r.data()[0], 10.0);
        assert!(r.data()[1].is_nan());
    }

    #[test]
    fn mix_without_an_input_keeps_the_adjusted_output() {
        let a = Adjust {
            invert: true,
            mix: 0.5,
            ..Adjust::default()
        };
        assert_eq!(apply(a, &[30.0]), vec![70.0]);
    }

    #[test]
    fn an_empty_height_range_is_an_error() {
        let a = with(INVERT, ParamValue::Bool(true));
        assert!(a.apply(&line(&[1.0]), None, (5.0, 5.0)).is_err());
    }

    #[test]
    fn different_settings_give_different_keys() {
        let key = |a: Adjust| {
            let mut h = KeyHasher::new("t");
            a.hash_into(&mut h);
            h.finish()
        };
        let a = with(GAIN, ParamValue::Float(2.0));
        let b = with(GAIN, ParamValue::Float(3.0));
        assert_ne!(key(a), key(b));
        assert_eq!(key(a), key(a));
    }

    static HEIGHT_IN: [InputSpec; 1] = [InputSpec::new("a", "A", PortKind::Height)];
    static OUTS: [OutputSpec; 2] = [
        OutputSpec::new("mask", "Mask", PortKind::Mask),
        OutputSpec::new("height", "Height", PortKind::Height),
    ];

    #[test]
    fn the_first_height_output_is_adjusted_and_the_primary_input_mixed() {
        let spec = NodeSpec {
            inputs: &HEIGHT_IN,
            outputs: &OUTS,
            primary: Some(("a", "height")),
            ..NodeSpec::new("t.n", "N", "t")
        };
        assert_eq!(adjusted_output(&spec), Some("height"));
        assert_eq!(mix_input(&spec), Some("a"));
        let off = NodeSpec {
            output_adjust: false,
            ..spec
        };
        assert!(!supports(&off));
        let no_height = NodeSpec {
            outputs: &OUTS[..1],
            ..spec
        };
        assert!(!supports(&no_height));
    }

    #[test]
    fn group_ids_are_framework_names() {
        for p in &PARAMS {
            assert!(p.id.starts_with(ADJUST_PREFIX), "{}", p.id);
            assert_eq!(p.group, GROUP_LABEL);
            assert!(!p.help.is_empty());
        }
        assert_eq!(
            raw_value(&Params::new(), GAMMA),
            Some(ParamValue::Float(1.0))
        );
        assert_eq!(raw_value(&Params::new(), "fx.adjust.unknown"), None);
    }
}
