//! Pass buffers of the camera renderer (plan 3.20).
//!
//! Owner: L2.
//!
//! A camera render writes one image per requested [`Pass`]. Every image is a [`Field`] of kind
//! `Scalar` on a 1 m pixel grid at the origin, `width x height` pixels, with the pass's channel
//! count. Unlike world fields, **row 0 of a pass image is the top row of the picture** (images
//! are written top-down), and channels are interleaved.
//!
//! The light passes split the beauty exactly: for a terrain hit without water,
//! `beauty = (direct + sky + bounce) * transmittance + fog`, where `fog` is the light that
//! aerial perspective and fog scatter into the view ray. Colour passes are linear RGB scaled by
//! the light of [`crate::bake::SkyLight`]; [`crate::tonemap`] turns them into display values.

use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::region::Region;

/// One output image of a camera render.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Pass {
    /// The final picture: lit surface, water, sky, aerial perspective and fog (RGB).
    Beauty,
    /// Surface albedo, linear RGB (0 for the sky).
    Albedo,
    /// Direct sunlight reflected by the surface (RGB).
    Direct,
    /// Skylight reflected by the surface (RGB).
    Sky,
    /// Light reflected once (or twice) between terrain surfaces (RGB).
    Bounce,
    /// Lit fraction of the sun, 0 shadow ... 1 full sun.
    Shadow,
    /// Sky visibility, 0 ... 1.
    Ao,
    /// Light scattered into the view ray by aerial perspective and fog (RGB).
    Fog,
    /// Distance from the camera along the view ray in metres; infinite for the sky.
    Depth,
    /// Unit surface normal in world axes (x east, y north, z up); 0 for the sky.
    Normal,
    /// Coverage of the water surface, 0 ... 1.
    Water,
}

impl Pass {
    /// Every pass in output order.
    pub const ALL: [Pass; 11] = [
        Pass::Beauty,
        Pass::Albedo,
        Pass::Direct,
        Pass::Sky,
        Pass::Bounce,
        Pass::Shadow,
        Pass::Ao,
        Pass::Fog,
        Pass::Depth,
        Pass::Normal,
        Pass::Water,
    ];

    /// Channels of the pass image.
    pub const fn channels(self) -> u8 {
        match self {
            Pass::Shadow | Pass::Ao | Pass::Depth | Pass::Water => 1,
            _ => 3,
        }
    }

    /// The pass's file name part (plan 3.20 names).
    pub const fn name(self) -> &'static str {
        match self {
            Pass::Beauty => "beauty",
            Pass::Albedo => "albedo",
            Pass::Direct => "direct",
            Pass::Sky => "sky",
            Pass::Bounce => "bounce",
            Pass::Shadow => "shadow",
            Pass::Ao => "ao",
            Pass::Fog => "fog",
            Pass::Depth => "depth",
            Pass::Normal => "normal",
            Pass::Water => "water",
        }
    }

    /// The pass with this [`Pass::name`].
    pub fn from_name(name: &str) -> Option<Pass> {
        Pass::ALL.into_iter().find(|p| p.name() == name)
    }

    /// Reads this pass's values from a pixel result.
    pub(crate) fn values(self, px: &PixelValues) -> &[f32] {
        match self {
            Pass::Beauty => &px.beauty,
            Pass::Albedo => &px.albedo,
            Pass::Direct => &px.direct,
            Pass::Sky => &px.sky,
            Pass::Bounce => &px.bounce,
            Pass::Shadow => std::slice::from_ref(&px.shadow),
            Pass::Ao => std::slice::from_ref(&px.ao),
            Pass::Fog => &px.fog,
            Pass::Depth => std::slice::from_ref(&px.depth),
            Pass::Normal => &px.normal,
            Pass::Water => std::slice::from_ref(&px.water),
        }
    }
}

/// The values of every pass at one pixel (or one sample of it).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PixelValues {
    pub beauty: [f32; 3],
    pub albedo: [f32; 3],
    pub direct: [f32; 3],
    pub sky: [f32; 3],
    pub bounce: [f32; 3],
    pub shadow: f32,
    pub ao: f32,
    pub fog: [f32; 3],
    /// Metres; `f32::INFINITY` for the sky.
    pub depth: f32,
    pub normal: [f32; 3],
    pub water: f32,
}

impl PixelValues {
    /// The mean of `samples` (all with the same weight). Depth is the mean over the samples that
    /// hit a surface, infinite if none did, so the edge of a ridge against the sky keeps a finite
    /// depth.
    pub fn mean(samples: &[PixelValues]) -> PixelValues {
        let n = samples.len().max(1) as f32;
        let mut m = PixelValues::default();
        let mut hits = 0u32;
        let mut depth_sum = 0.0f32;
        for s in samples {
            add3(&mut m.beauty, s.beauty);
            add3(&mut m.albedo, s.albedo);
            add3(&mut m.direct, s.direct);
            add3(&mut m.sky, s.sky);
            add3(&mut m.bounce, s.bounce);
            add3(&mut m.fog, s.fog);
            add3(&mut m.normal, s.normal);
            m.shadow += s.shadow;
            m.ao += s.ao;
            m.water += s.water;
            if s.depth.is_finite() {
                hits += 1;
                depth_sum += s.depth;
            }
        }
        for v in [
            &mut m.beauty,
            &mut m.albedo,
            &mut m.direct,
            &mut m.sky,
            &mut m.bounce,
            &mut m.fog,
            &mut m.normal,
        ] {
            v.iter_mut().for_each(|c| *c /= n);
        }
        m.shadow /= n;
        m.ao /= n;
        m.water /= n;
        m.depth = if hits == 0 {
            f32::INFINITY
        } else {
            depth_sum / hits as f32
        };
        m
    }
}

fn add3(a: &mut [f32; 3], b: [f32; 3]) {
    for (x, y) in a.iter_mut().zip(b) {
        *x += y;
    }
}

/// The images of one render, one per requested pass, in [`Pass::ALL`] order.
#[derive(Clone, Debug)]
pub struct PassSet {
    images: Vec<(Pass, Field)>,
}

impl PassSet {
    /// Empty images (zeros) for `passes` at `width x height`. Duplicates are dropped. Errors on
    /// an empty size or an empty pass list.
    pub fn new(width: u32, height: u32, passes: &[Pass]) -> Result<PassSet, NodeError> {
        if width == 0 || height == 0 {
            return Err(NodeError::bad_param(
                "size",
                "the image needs at least 1 x 1 pixels",
            ));
        }
        let mut list: Vec<Pass> = passes.to_vec();
        list.sort();
        list.dedup();
        if list.is_empty() {
            return Err(NodeError::bad_param("passes", "choose at least one pass"));
        }
        let region = Region::on_grid(1.0, 0, 0, width, height);
        let images = list
            .into_iter()
            .map(|p| {
                (
                    p,
                    Field::with_channels(FieldKind::Scalar, region, p.channels()),
                )
            })
            .collect();
        Ok(PassSet { images })
    }

    /// Image width in pixels.
    pub fn width(&self) -> u32 {
        self.images.first().map_or(0, |(_, f)| f.w())
    }

    /// Image height in pixels.
    pub fn height(&self) -> u32 {
        self.images.first().map_or(0, |(_, f)| f.h())
    }

    /// The requested passes.
    pub fn passes(&self) -> impl Iterator<Item = Pass> + '_ {
        self.images.iter().map(|(p, _)| *p)
    }

    /// The image of `pass`, if it was requested.
    pub fn get(&self, pass: Pass) -> Option<&Field> {
        self.images.iter().find(|(p, _)| *p == pass).map(|(_, f)| f)
    }

    /// Every pass with its image.
    pub fn iter(&self) -> impl Iterator<Item = (Pass, &Field)> + '_ {
        self.images.iter().map(|(p, f)| (*p, f))
    }

    /// The passes and their images for writing.
    pub(crate) fn parts_mut(&mut self) -> (Vec<Pass>, Vec<&mut Field>) {
        self.images.iter_mut().map(|(p, f)| (*p, f)).unzip()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for p in Pass::ALL {
            assert_eq!(Pass::from_name(p.name()), Some(p));
        }
        assert_eq!(Pass::from_name("points"), None);
    }

    #[test]
    fn pass_set_keeps_requested_passes_in_order_without_duplicates() {
        let set = PassSet::new(4, 3, &[Pass::Depth, Pass::Beauty, Pass::Depth]).unwrap();
        let passes: Vec<Pass> = set.passes().collect();
        assert_eq!(passes, vec![Pass::Beauty, Pass::Depth]);
        assert_eq!((set.width(), set.height()), (4, 3));
        assert_eq!(set.get(Pass::Beauty).unwrap().channels, 3);
        assert_eq!(set.get(Pass::Depth).unwrap().channels, 1);
        assert!(set.get(Pass::Normal).is_none());
        assert_eq!(set.iter().count(), 2);
    }

    #[test]
    fn pass_set_rejects_empty_requests() {
        assert!(PassSet::new(0, 3, &[Pass::Beauty]).is_err());
        assert!(PassSet::new(3, 3, &[]).is_err());
    }

    #[test]
    fn mean_averages_values_and_keeps_finite_depth() {
        let hit = PixelValues {
            beauty: [1.0, 2.0, 3.0],
            depth: 10.0,
            water: 1.0,
            ..Default::default()
        };
        let sky = PixelValues {
            depth: f32::INFINITY,
            ..Default::default()
        };
        let m = PixelValues::mean(&[hit, sky]);
        assert_eq!(m.beauty, [0.5, 1.0, 1.5]);
        assert_eq!(m.depth, 10.0);
        assert_eq!(m.water, 0.5);
        assert_eq!(PixelValues::mean(&[sky, sky]).depth, f32::INFINITY);
    }

    #[test]
    fn every_pass_reads_its_channel_count() {
        let px = PixelValues::default();
        for p in Pass::ALL {
            assert_eq!(p.values(&px).len(), p.channels() as usize, "{p:?}");
        }
    }
}
