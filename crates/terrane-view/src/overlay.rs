//! Mask overlay (plan 2.7): a mask drawn over the terrain in a colour. Owner: V2.
//!
//! The mask is a field of values 0 ... 1 over any world rectangle; it is stored like a light map
//! (8 bits, at most [`MASK_CAP`] pixels per side, box-filtered when larger; see
//! [`crate::lighting::LightMap`]) and blended in the terrain shader:
//! `colour = mix(colour, mask colour, mask * opacity)`. It shows in the Mask overlay mode, or in
//! every mode with [`crate::modes::DisplaySettings::mask_always`]. Contour lines need no
//! resource: the terrain shader draws them from the height (see `shaders/overlay.wgsl`).

use glam::DVec2;
use terrane_core::field::Field;
use terrane_core::region::DRect;

use crate::lighting::LightMap;

/// Largest side of the overlay mask on the GPU (pixels).
pub const MASK_CAP: u32 = 2048;

/// The default overlay colour (linear RGB, opacity 0.6): the mask colour of the interface.
pub const DEFAULT_MASK_COLOR: [f32; 4] = [0.10, 0.55, 0.20, 0.6];

/// A mask ready for upload (built in a job for a large field).
#[derive(Clone, Debug, PartialEq)]
pub struct MaskImage {
    pub map: LightMap,
    /// Linear RGB colour and opacity.
    pub color: [f32; 4],
}

impl MaskImage {
    /// Channel 0 of `mask` (non-finite values read as 0) in `color`, at most `cap` pixels per
    /// side. `None` for an empty field.
    pub fn from_field(mask: &Field, color: [f32; 4], cap: u32) -> Option<MaskImage> {
        let mut clean = mask.clone();
        for v in clean.data_mut() {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
        let map = LightMap::from_field(&clean, cap)?;
        Some(MaskImage {
            map,
            color: sanitize_color(color),
        })
    }
}

/// Clamps a colour to 0 ... 1 (non-finite values become 0).
pub fn sanitize_color(c: [f32; 4]) -> [f32; 4] {
    c.map(|v| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    })
}

/// The mask on the GPU.
pub(crate) struct MaskOverlay {
    view: wgpu::TextureView,
    rect: Option<DRect>,
    color: [f32; 4],
}

impl MaskOverlay {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> MaskOverlay {
        let t = crate::modes::texture_2d(
            device,
            queue,
            "terrane-mask",
            wgpu::TextureFormat::R8Unorm,
            [1, 1],
            1,
            &[0],
        );
        MaskOverlay {
            view: t.create_view(&wgpu::TextureViewDescriptor::default()),
            rect: None,
            color: DEFAULT_MASK_COLOR,
        }
    }

    pub fn set(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, m: Option<&MaskImage>) {
        match m {
            Some(m) => {
                let t = crate::modes::texture_2d(
                    device,
                    queue,
                    "terrane-mask",
                    wgpu::TextureFormat::R8Unorm,
                    [m.map.w, m.map.h],
                    1,
                    &m.map.texels,
                );
                self.view = t.create_view(&wgpu::TextureViewDescriptor::default());
                self.rect = Some(m.map.rect);
                self.color = m.color;
            }
            None => {
                *self = MaskOverlay::new(device, queue);
            }
        }
    }

    pub fn present(&self) -> bool {
        self.rect.is_some()
    }

    pub fn rect(&self) -> Option<DRect> {
        self.rect
    }

    pub fn color(&self) -> [f32; 4] {
        self.color
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }
}

/// The mask value at world point `p` as the shader reads it at texel centres (nearest texel;
/// 0 outside). For tests and probes.
pub fn mask_value_at(m: &MaskImage, p: DVec2) -> f32 {
    let r = m.map.rect;
    let s = r.size();
    if !r.contains(p) || s.x <= 0.0 || s.y <= 0.0 {
        return 0.0;
    }
    let x = (((p.x - r.min.x) / s.x * f64::from(m.map.w)) as u32).min(m.map.w - 1);
    let y = (((p.y - r.min.y) / s.y * f64::from(m.map.h)) as u32).min(m.map.h - 1);
    f32::from(m.map.texels[(y * m.map.w + x) as usize]) / 255.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::field::FieldKind;
    use terrane_core::region::Region;

    #[test]
    fn masks_are_capped_cleaned_and_coloured() {
        let f = Field::from_fn(
            FieldKind::Mask,
            Region::on_grid(2.0, 0, 0, 100, 40),
            |x, _, _| if x < 50 { 0.0 } else { 1.0 },
        );
        let m = MaskImage::from_field(&f, [2.0, -1.0, f32::NAN, 0.5], MASK_CAP).expect("mask");
        assert_eq!((m.map.w, m.map.h), (100, 40));
        assert_eq!(m.color, [1.0, 0.0, 0.0, 0.5]);
        assert_eq!(mask_value_at(&m, DVec2::new(10.0, 10.0)), 0.0);
        assert_eq!(mask_value_at(&m, DVec2::new(150.0, 10.0)), 1.0);
        assert_eq!(mask_value_at(&m, DVec2::new(-1.0, 10.0)), 0.0);
        let small = MaskImage::from_field(&f, DEFAULT_MASK_COLOR, 25).expect("mask");
        assert_eq!((small.map.w, small.map.h), (25, 10));
        let mut nan = f.clone();
        nan.data_mut()[99] = f32::NAN;
        let n = MaskImage::from_field(&nan, DEFAULT_MASK_COLOR, MASK_CAP).expect("mask");
        assert_eq!(n.map.texels[99], 0, "NaN reads as no mask");
        let empty = Field::new(FieldKind::Mask, Region::on_grid(1.0, 0, 0, 0, 0));
        assert!(MaskImage::from_field(&empty, DEFAULT_MASK_COLOR, MASK_CAP).is_none());
    }
}
