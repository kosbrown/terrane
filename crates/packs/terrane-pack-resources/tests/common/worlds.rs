//! Test worlds: a height for each position, the water, trees and climate that go with it, and a
//! ready [`Land`], mask set and [`MemBackend`].
//!
//! Every value is a function of the world position, so a world has the same ground at any
//! resolution. Example: `worlds::good_plain().land()`.

// each test binary uses other worlds
#![allow(dead_code, clippy::unwrap_used)]

use glam::DVec2;
use std::sync::Arc;
use terrane_core::ctx::MemBackend;
use terrane_core::eval::global::prepare_region;
use terrane_core::field::{Field, FieldKind};
use terrane_core::maskset::MaskSet;
use terrane_core::ops::fmath;
use terrane_core::region::{DRect, Region};
use terrane_core::spec::NodeSpec;
use terrane_core::world::WorldInfo;
use terrane_pack_resources::land::{Land, LandInput, read};
use terrane_pack_resources::names::key;

pub type Value = Arc<dyn Fn(f64, f64) -> f64 + Send + Sync>;

/// Cells across the world of [`TestWorld::land`]: small, so that a debug build is quick.
pub const S: u32 = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    Dry,
    Fresh,
    Salt,
    Sea,
}

/// The kind of water at a position, for pixels of a size in metres (a river is never narrower
/// than one pixel).
pub type Water = Arc<dyn Fn(f64, f64, f64) -> Kind + Send + Sync>;

#[derive(Clone)]
pub struct TestWorld {
    pub name: &'static str,
    pub info: WorldInfo,
    pub height: Value,
    /// `None`: no water keys, the reader estimates the water.
    pub water: Option<Water>,
    /// 0 to 1; `None`: no key.
    pub trees: Option<Value>,
    pub soil: Option<Value>,
    /// Wires with mm in a year and degrees C.
    pub rainfall: Option<Value>,
    pub temperature: Option<Value>,
    /// The values without the wires.
    pub rain_mm: f64,
    pub temp_c: f64,
}

/// The inputs of a world on one region.
pub struct Fields {
    pub height: Field,
    pub masks: MaskSet,
    pub soil: Option<Field>,
    pub rainfall: Option<Field>,
    pub temperature: Option<Field>,
}

impl TestWorld {
    fn new(
        name: &'static str,
        min: DVec2,
        size: DVec2,
        height: impl Fn(f64, f64) -> f64 + Send + Sync + 'static,
    ) -> Self {
        Self {
            name,
            info: WorldInfo {
                rect: DRect::new(min, min + size),
                ..WorldInfo::default()
            },
            height: Arc::new(height),
            water: None,
            trees: None,
            soil: None,
            rainfall: None,
            temperature: None,
            rain_mm: 800.0,
            temp_c: 12.0,
        }
    }

    fn water(mut self, f: impl Fn(f64, f64, f64) -> Kind + Send + Sync + 'static) -> Self {
        self.water = Some(Arc::new(f));
        self
    }

    fn trees(mut self, f: impl Fn(f64, f64) -> f64 + Send + Sync + 'static) -> Self {
        self.trees = Some(Arc::new(f));
        self
    }

    /// Rain (mm in a year) and mean temperature (degrees C) of the whole world.
    pub fn climate(mut self, rain_mm: f64, temp_c: f64) -> Self {
        (self.rain_mm, self.temp_c) = (rain_mm, temp_c);
        self
    }

    /// The same world without water and tree keys: the reader has only the height.
    pub fn bare(mut self) -> Self {
        (self.water, self.trees) = (None, None);
        self
    }

    pub fn field(&self, kind: FieldKind, r: Region, f: &Value) -> Field {
        Field::from_fn(kind, r, |x, y, _| {
            let p = r.pixel_center(i64::from(x), i64::from(y));
            f(p.x, p.y) as f32
        })
    }

    /// The mask set as Water Bodies and Plant Cover make it.
    pub fn masks(&self, r: Region) -> MaskSet {
        let mut m = MaskSet::default();
        if let Some(w) = &self.water {
            let of = |kinds: &'static [Kind]| {
                Arc::new(Field::from_fn(FieldKind::Mask, r, |x, y, _| {
                    let p = r.pixel_center(i64::from(x), i64::from(y));
                    f32::from(kinds.contains(&w(p.x, p.y, r.px)))
                }))
            };
            m.insert(key::WATER, of(&[Kind::Fresh, Kind::Salt, Kind::Sea]))
                .unwrap();
            m.insert(key::FRESH_WATER, of(&[Kind::Fresh])).unwrap();
            m.insert(key::SALT_WATER, of(&[Kind::Salt, Kind::Sea]))
                .unwrap();
            m.insert(key::SEA, of(&[Kind::Sea])).unwrap();
        }
        if let Some(t) = &self.trees {
            let t = Arc::new(self.field(FieldKind::Mask, r, t));
            m.insert(key::TREES, t.clone()).unwrap();
            m.insert(key::VEGETATION, t).unwrap();
        }
        m
    }

    pub fn fields(&self, r: Region) -> Fields {
        let number = |f: &Value| self.field(FieldKind::Scalar, r, f);
        Fields {
            height: self.field(FieldKind::Height, r, &self.height),
            masks: self.masks(r),
            soil: self
                .soil
                .as_ref()
                .map(|f| self.field(FieldKind::Mask, r, f)),
            rainfall: self.rainfall.as_ref().map(number),
            temperature: self.temperature.as_ref().map(number),
        }
    }

    /// The input of the reader from `f`.
    pub fn input<'a>(&self, f: &'a Fields) -> LandInput<'a> {
        LandInput {
            height: &f.height,
            masks: Some(&f.masks),
            soil: f.soil.as_ref(),
            rainfall: f.rainfall.as_ref(),
            snowfall: None,
            temperature: f.temperature.as_ref(),
            exposure: None,
            volcanic: None,
            rain_mm: self.rain_mm,
            temp_c: self.temp_c,
        }
    }

    /// The ground on [`S`] cells across.
    pub fn land(&self) -> Land {
        self.land_at(S)
    }

    /// The ground on `s` cells across, read as a node reads it (with the margin of `prepare`).
    pub fn land_at(&self, s: u32) -> Land {
        let f = self.fields(prepare_region(&self.info, s));
        read(&self.input(&f), &self.info, &|| Ok(())).unwrap()
    }

    /// A backend for a node of this pack with every wire that this world and the node have.
    pub fn backend(&self, spec: &'static NodeSpec, r: Region) -> MemBackend {
        let f = self.fields(r);
        let has = |id: &str| spec.inputs.iter().any(|i| i.id == id);
        let mut b = MemBackend::new(spec, r)
            .with_world(self.info.clone())
            .input("height", f.height);
        if !f.masks.is_empty() {
            b = b.input("masks", f.masks);
        }
        for (id, field) in [
            ("soil", f.soil),
            ("rainfall", f.rainfall),
            ("temperature", f.temperature),
        ] {
            if let (Some(field), true) = (field, has(id)) {
                b = b.input(id, field);
            }
        }
        b
    }
}

const KM: f64 = 1000.0;

/// A plain that falls 0.5 % to a river in the middle, which runs south (to y = 0).
fn plain(name: &'static str, min: DVec2, size: DVec2) -> TestWorld {
    let middle = min.x + size.x / 2.0;
    TestWorld::new(name, min, size, move |x, y| {
        10.0 + 0.003 * (y - min.y) + 0.004 * (x - middle).abs()
    })
    .water(move |x, _, px| river(x - middle, 10.0, px))
    .trees(|_, _| 0.3)
    .climate(900.0, 11.0)
}

/// Fresh water at a distance `d` from the middle of a river of half the width `half`.
fn river(d: f64, half: f64, px: f64) -> Kind {
    if d.abs() < half.max(0.75 * px) {
        Kind::Fresh
    } else {
        Kind::Dry
    }
}

/// `exp(-(d / width)^2)`.
fn bump(d: f64, width: f64) -> f64 {
    let t = d / width;
    fmath::exp64(-t * t)
}

/// 16 km, 0.5 % slope, one river, mild and wet: good for people everywhere.
pub fn good_plain() -> TestWorld {
    plain("good_plain", DVec2::ZERO, DVec2::splat(16.0 * KM))
}

/// The same plain in a desert: the river comes from far away.
pub fn dry_river() -> TestWorld {
    TestWorld {
        name: "dry_river",
        ..good_plain().trees(|_, _| 0.0).climate(120.0, 24.0)
    }
}

/// Two valleys that run south, with a high ridge between them. The only pass is in the middle.
pub fn two_valleys() -> TestWorld {
    TestWorld::new(
        "two_valleys",
        DVec2::ZERO,
        DVec2::splat(16.0 * KM),
        |x, y| {
            let ridge =
                900.0 * bump(x - 8.0 * KM, 1500.0) * (1.0 - 0.8 * bump(y - 8.0 * KM, 900.0));
            let valley = (x - 4.0 * KM).abs().min((x - 12.0 * KM).abs());
            60.0 + 0.003 * y + 0.01 * valley + ridge
        },
    )
    .water(|x, _, px| match river(x - 4.0 * KM, 10.0, px) {
        Kind::Dry => river(x - 12.0 * KM, 10.0, px),
        wet => wet,
    })
    .trees(|_, _| 0.4)
}

/// Land in the west and the sea in the east. The straight coast is open; in the middle a narrow
/// bay goes 3 km into the land.
pub fn coast() -> TestWorld {
    // how far a place is behind the coast; below 0 in the sea
    let inland = |x: f64, y: f64| 10.0 * KM - 3.0 * KM * bump(y - 8.0 * KM, 700.0) - x;
    TestWorld::new(
        "coast",
        DVec2::ZERO,
        DVec2::splat(16.0 * KM),
        move |x, y| {
            let d = inland(x, y);
            if d > 0.0 {
                1.0 + 0.01 * d
            } else {
                0.01 * d - 1.0
            }
        },
    )
    .water(move |x, y, _| {
        if inland(x, y) > 0.0 {
            Kind::Dry
        } else {
            Kind::Sea
        }
    })
    .trees(|_, _| 0.3)
}

/// Steep mountains up to about 2.5 km high.
pub fn mountains() -> TestWorld {
    TestWorld::new("mountains", DVec2::ZERO, DVec2::splat(16.0 * KM), |x, y| {
        let (u, v) = (x / KM, y / KM);
        let a = fmath::sin64(1.1 * u + 0.4 * v) * fmath::cos64(0.9 * v - 0.3 * u);
        let b = fmath::sin64(2.7 * v + 1.3 * u + 0.8);
        let c = fmath::sin64(5.3 * u - 3.1 * v);
        1300.0 + 800.0 * a + 280.0 * b + 110.0 * c
    })
}

/// A dry bowl without a way out, with a salt lake of 4 km in the middle.
pub fn salt_basin() -> TestWorld {
    let r = |x: f64, y: f64| DVec2::new(x - 8.0 * KM, y - 8.0 * KM).length();
    TestWorld::new(
        "salt_basin",
        DVec2::ZERO,
        DVec2::splat(16.0 * KM),
        move |x, y| {
            let d = r(x, y) / (2.0 * KM);
            200.0 + 15.0 * d * d
        },
    )
    .water(move |x, y, _| {
        if r(x, y) < 2.0 * KM {
            Kind::Salt
        } else {
            Kind::Dry
        }
    })
    .trees(|_, _| 0.0)
    .climate(200.0, 20.0)
}

pub fn all_sea() -> TestWorld {
    TestWorld::new("all_sea", DVec2::ZERO, DVec2::splat(16.0 * KM), |_, _| {
        -50.0
    })
    .water(|_, _, _| Kind::Sea)
}

/// Level bare rock without soil, trees or a river.
pub fn flat_rock() -> TestWorld {
    let mut w = TestWorld::new("flat_rock", DVec2::ZERO, DVec2::splat(16.0 * KM), |_, _| {
        100.0
    })
    .water(|_, _, _| Kind::Dry)
    .trees(|_, _| 0.0);
    w.soil = Some(Arc::new(|_, _| 0.0));
    w
}

/// A plain of 2 km.
pub fn small() -> TestWorld {
    plain("small", DVec2::ZERO, DVec2::splat(2.0 * KM))
}

/// A continent of 1000 km with mountains, the sea in the east and a real climate: dry in the west
/// and wet in the east, warm in the south and cold in the north.
pub fn large() -> TestWorld {
    let ground = |x: f64, y: f64| {
        let (u, v) = (x / (1000.0 * KM), y / (1000.0 * KM));
        let hills = fmath::sin64(23.0 * u + 5.0 * v) * fmath::cos64(19.0 * v - 7.0 * u);
        900.0 * (0.8 - u) + 1800.0 * bump(u - 0.35, 0.09) + 150.0 * hills
    };
    let mut w = TestWorld::new("large", DVec2::ZERO, DVec2::splat(1000.0 * KM), ground);
    w.rainfall = Some(Arc::new(|x, _| 150.0 + 1500.0 * x / (1000.0 * KM)));
    w.temperature = Some(Arc::new(|_, y| 24.0 - 20.0 * y / (1000.0 * KM)));
    w
}

/// 16 x 48 km.
pub fn long() -> TestWorld {
    plain("long", DVec2::ZERO, DVec2::new(16.0 * KM, 48.0 * KM))
}

/// 16 x 96 km.
pub fn very_long() -> TestWorld {
    plain("very_long", DVec2::ZERO, DVec2::new(16.0 * KM, 96.0 * KM))
}

/// The good plain with its corner at -30 km.
pub fn negative() -> TestWorld {
    plain(
        "negative",
        DVec2::splat(-30.0 * KM),
        DVec2::splat(16.0 * KM),
    )
}

/// All worlds.
pub fn all() -> Vec<TestWorld> {
    vec![
        good_plain(),
        dry_river(),
        two_valleys(),
        coast(),
        mountains(),
        salt_basin(),
        all_sea(),
        flat_rock(),
        small(),
        large(),
        long(),
        very_long(),
        negative(),
    ]
}
