//! The light settings shared by Light Bake and Camera View: sky radius, bounces, bounce radius
//! and the sun, turned into terrane-light's [`BakeSettings`] and [`SkyLight`] (plan 2.6, 3.20).
//!
//! **Halo.** A bake of a tile reads the heights inside its halo at full resolution and the coarse
//! world field beyond it (`context_inputs = ["height"]`). The halo is derived from metres, so on a
//! coarser grid it needs fewer pixels and the evaluator's halo fallback finds a level that fits
//! its cap:
//!
//! - the light part is the larger of the horizon march to `radius` (as Occlusion) and the sun
//!   sweep's reach ([`SHADOW_REACH_M`]), at most [`BUILD_HALO_PX`] and at least
//!   [`MIN_LIGHT_HALO_PX`];
//! - each bounce adds its gather radius (`bounce_radius` in pixels, at most [`MAX_BOUNCE_PX`])
//!   plus the bake's bilinear margin.
//!
//! **Units.** The sun outside the atmosphere has the irradiance [`SUN_SCALE`] times
//! `brightness`, so a white flat surface under a sun at the zenith (and no atmosphere) would
//! reflect a radiance of 1: the bake's values read like colours.

use terrane_core::ctx::Quality;
use terrane_core::error::NodeError;
use terrane_core::field::Unit;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_light::bake::{BakeSettings, Bounces, SkyLight};
use terrane_light::horizon::{BUILD_HALO_PX, HorizonParams};
use terrane_light::sky::{Atmosphere, SkyTable};
use terrane_light::sun_pos::SunDir;

use crate::common::{number, sun_of};

/// Group of the light params in the inspector.
pub const LIGHT_GROUP: &str = "Light";

/// How far the full-resolution shadow sweep looks up-sun, in metres, at most (beyond it the
/// coarse sweep of the context field takes over; the same reach as Sun Shadow).
pub const SHADOW_REACH_M: f64 = 8192.0;

/// Smallest light halo in pixels (the bake needs at least 8 px for the horizon and the sweep).
pub const MIN_LIGHT_HALO_PX: u32 = 8;

/// Largest bounce gather radius in pixels (each pixel gathers 16 azimuths over this many
/// pixels; beyond it the cost and the halo grow without much more light).
pub const MAX_BOUNCE_PX: u32 = 64;

/// Sun irradiance outside the atmosphere at brightness 1: pi, so a Lambert surface of albedo 1
/// facing the sun reflects radiance 1 (`L = albedo / pi * E`).
pub const SUN_SCALE: f32 = std::f32::consts::PI;

/// Options of "Bounces".
pub const BOUNCES: &[(&str, &str)] = &[("off", "Off"), ("one", "One"), ("two", "Two")];

/// The light params (after the sun params), in order.
pub const LIGHT_PARAMS: [ParamSpec; 3] = [
    number(
        "radius",
        "Radius",
        (10.0, 50_000.0),
        (200.0, 4000.0),
        1500.0,
        Unit::Metres,
    )
    .group(LIGHT_GROUP)
    .help("How far each point looks for hills that hide the sky, in metres. Larger values darken wide valleys too."),
    ParamSpec::new(
        "bounces",
        "Bounces",
        ParamKind::Enum {
            options: BOUNCES,
            default: "one",
        },
    )
    .group(LIGHT_GROUP)
    .help("Light reflected from one slope onto another. One bounce brightens shaded valley sides; two is a little brighter and slower; Off leaves only sun and sky."),
    number(
        "bounce_radius",
        "Bounce Radius",
        (1.0, 10_000.0),
        (50.0, 2000.0),
        500.0,
        Unit::Metres,
    )
    .group(LIGHT_GROUP)
    .help("How far reflected light travels between slopes, in metres. At most 64 pixels are used."),
];

/// The light settings of one evaluation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightSettings {
    pub sun: SunDir,
    pub softness_deg: f64,
    pub radius_m: f64,
    pub bounces: Bounces,
    pub bounce_radius_m: f64,
}

impl LightSettings {
    /// Reads the sun and light params.
    pub fn read(p: &Params) -> Result<Self, NodeError> {
        let bounces = match p.choice("bounces")? {
            "off" => Bounces::Off,
            "one" => Bounces::One,
            "two" => Bounces::Two,
            o => return Err(NodeError::bad_param("bounces", format!("unknown `{o}`"))),
        };
        Ok(LightSettings {
            sun: sun_of(p)?,
            softness_deg: p.float("softness")?,
            radius_m: p.float("radius")?,
            bounces,
            bounce_radius_m: p.float("bounce_radius")?,
        })
    }

    /// The bounce gather radius in pixels at pixel size `px` (1 ... [`MAX_BOUNCE_PX`]).
    pub fn bounce_px(&self, px: f64) -> u32 {
        if !(px > 0.0 && px.is_finite() && self.bounce_radius_m > 0.0) {
            return 1;
        }
        (self.bounce_radius_m / px)
            .ceil()
            .clamp(1.0, MAX_BOUNCE_PX as f64) as u32
    }

    /// The pixels the bounces read around the output (also the halo of the colour input).
    pub fn bounce_halo_px(&self, px: f64) -> u32 {
        self.bounces.count() * self.bake_template(Quality::Draft, px).bounce_reach_px()
    }

    /// The light part of the halo at pixel size `px`: horizon march to `radius` or the sun
    /// sweep's reach, whichever is larger, within [`MIN_LIGHT_HALO_PX`] ... [`BUILD_HALO_PX`].
    pub fn light_halo_px(&self, px: f64) -> u32 {
        if !(px > 0.0 && px.is_finite()) {
            return MIN_LIGHT_HALO_PX;
        }
        let mut hp = HorizonParams::for_quality(Quality::Draft, self.radius_m);
        hp.fine_radius_px = (self.radius_m / px).ceil().clamp(0.0, 1.0e6) as u32;
        let horizon = hp.halo_px();
        let shadow = (SHADOW_REACH_M / px).ceil().min(1.0e6) as u32;
        horizon.max(shadow).clamp(MIN_LIGHT_HALO_PX, BUILD_HALO_PX)
    }

    /// The height halo of a bake at pixel size `px`.
    pub fn halo_px(&self, px: f64) -> u32 {
        self.light_halo_px(px) + self.bounce_halo_px(px)
    }

    /// Bake settings for a quality at pixel size `px`; with `halo`, limited to that halo (tiles),
    /// else unlimited (a whole field).
    pub fn bake_settings(
        &self,
        q: Quality,
        px: f64,
        halo: Option<u32>,
    ) -> Result<BakeSettings, NodeError> {
        let s = self.bake_template(q, px);
        let s = match halo {
            Some(h) => s.with_halo(h)?,
            None => s,
        };
        s.validate()?;
        Ok(s)
    }

    fn bake_template(&self, q: Quality, px: f64) -> BakeSettings {
        let mut s = BakeSettings::for_quality(q, self.sun, self.radius_m);
        s.bounces = self.bounces;
        s.bounce_radius_px = self.bounce_px(px);
        s.shadow.disc_radius_deg = self.softness_deg;
        s
    }

    /// Sun and sky of the default atmosphere at `brightness` (sun irradiance
    /// `SUN_SCALE * brightness` outside the atmosphere).
    pub fn sky_light(&self, brightness: f32) -> SkyLight {
        let atm = Atmosphere::default();
        SkyLight::from_table(SkyTable::new(self.sun, &atm), &atm, SUN_SCALE * brightness)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::params::ParamValue;

    fn settings() -> LightSettings {
        let mut all: Vec<ParamSpec> = crate::common::SUN_PARAMS.to_vec();
        all.extend(LIGHT_PARAMS);
        let specs: &'static [ParamSpec] = Box::leak(all.into_boxed_slice());
        let p = Params::normalize(specs, &Params::new()).unwrap();
        LightSettings::read(&p).unwrap()
    }

    #[test]
    fn defaults_read() {
        let s = settings();
        assert_eq!(s.bounces, Bounces::One);
        assert_eq!((s.radius_m, s.bounce_radius_m), (1500.0, 500.0));
        let mut all: Vec<ParamSpec> = crate::common::SUN_PARAMS.to_vec();
        all.extend(LIGHT_PARAMS);
        let specs: &'static [ParamSpec] = Box::leak(all.into_boxed_slice());
        let p = Params::normalize(specs, &Params::new())
            .unwrap()
            .with("bounces", ParamValue::Enum("two".into()));
        assert_eq!(LightSettings::read(&p).unwrap().bounces, Bounces::Two);
        let bad = p.with("bounces", ParamValue::Enum("x".into()));
        assert!(LightSettings::read(&bad).is_err());
    }

    #[test]
    fn halo_follows_metres() {
        let s = settings();
        assert_eq!(s.bounce_px(16.0), 32);
        assert_eq!(s.bounce_px(1.0), MAX_BOUNCE_PX);
        assert_eq!(s.bounce_px(4096.0), 1);
        assert_eq!(s.light_halo_px(16.0), BUILD_HALO_PX);
        assert!(s.light_halo_px(4096.0) < 16);
        // The halo fallback finds a level under the conformance cap of 32 px.
        let two = LightSettings {
            bounces: Bounces::Two,
            ..s
        };
        assert!(two.halo_px(4096.0) <= 32, "{}", two.halo_px(4096.0));
        assert!(s.halo_px(16.0) > BUILD_HALO_PX);
        let off = LightSettings {
            bounces: Bounces::Off,
            ..s
        };
        assert_eq!(off.bounce_halo_px(16.0), 0);
    }

    #[test]
    fn bake_settings_fit_the_halo() {
        let s = settings();
        for px in [1.0, 16.0, 300.0, 4096.0] {
            let halo = s.halo_px(px);
            let b = s.bake_settings(Quality::Preview, px, Some(halo)).unwrap();
            assert!(b.halo_px() <= halo, "{px}: {} > {halo}", b.halo_px());
            assert_eq!(b.shadow.disc_radius_deg, s.softness_deg);
        }
        assert!(s.bake_settings(Quality::Final, 16.0, None).is_ok());
        let light = s.sky_light(1.0);
        assert!((light.scale() - SUN_SCALE).abs() < 1e-6);
    }
}
