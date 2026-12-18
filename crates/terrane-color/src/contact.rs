//! Contact sheet: all palettes of a set drawn into one RGBA8 image for visual review
//! (plan 3.21, gate R1). Owner: E8. PNG encoding is left to the caller (see the
//! `contact_sheet` example).

use crate::oklab::Rgba;
use crate::palette::Palette;

/// An 8-bit sRGB RGBA image, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image8 {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl Image8 {
    /// Pixel at (x, y), or `None` outside the image.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = ((y as usize) * (self.width as usize) + x as usize) * 4;
        self.rgba.get(i..i + 4).and_then(|s| s.try_into().ok())
    }
}

/// Layout of a contact sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SheetLayout {
    /// Palettes per row (at least 1).
    pub columns: u32,
    /// Width of one cell's gradient strip.
    pub cell_width: u32,
    /// Height of the gradient strip.
    pub strip_height: u32,
    /// Height of the swatch row under the strip (0 hides it).
    pub swatch_height: u32,
    /// Gap between cells and around the sheet.
    pub gap: u32,
}

impl Default for SheetLayout {
    fn default() -> Self {
        Self {
            columns: 24,
            cell_width: 96,
            strip_height: 14,
            swatch_height: 8,
            gap: 4,
        }
    }
}

/// Background of the sheet: the app's window colour #17181B.
pub const SHEET_BACKGROUND: [u8; 4] = [0x17, 0x18, 0x1b, 0xff];

/// Draw palettes in reading order: each cell is the gradient (left 0, right 1) over a row of
/// equal-width swatches. Transparent colours are composited over the background.
pub fn render_contact_sheet(palettes: &[Palette], layout: SheetLayout) -> Image8 {
    let cols = layout.columns.max(1);
    let cw = layout.cell_width.max(2);
    let ch = layout.strip_height + layout.swatch_height;
    let rows = (palettes.len() as u32).div_ceil(cols).max(1);
    let gap = layout.gap;
    let width = gap + cols * (cw + gap);
    let height = gap + rows * (ch + gap);
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for _ in 0..(width as usize * height as usize) {
        rgba.extend_from_slice(&SHEET_BACKGROUND);
    }
    let bg = Rgba::from_srgb8(SHEET_BACKGROUND);
    let mut img = Image8 {
        width,
        height,
        rgba,
    };
    let put = |img: &mut Image8, x: u32, y: u32, c: Rgba| {
        let c = bg.lerp(Rgba { a: 1.0, ..c }, c.a.clamp(0.0, 1.0));
        let i = ((y as usize) * (width as usize) + x as usize) * 4;
        if let Some(px) = img.rgba.get_mut(i..i + 4) {
            px.copy_from_slice(&c.to_srgb8());
        }
    };
    for (n, p) in palettes.iter().enumerate() {
        let n = n as u32;
        let x0 = gap + (n % cols) * (cw + gap);
        let y0 = gap + (n / cols) * (ch + gap);
        let lut = p.gradient.lut(cw as usize);
        for x in 0..cw {
            let c = lut.entries()[x as usize];
            for y in 0..layout.strip_height {
                put(&mut img, x0 + x, y0 + y, c);
            }
        }
        if layout.swatch_height > 0 && !p.swatches.is_empty() {
            let k = p.swatches.len() as u32;
            for x in 0..cw {
                let s = ((x * k) / cw).min(k - 1);
                let c = p.swatches[s as usize].color;
                for y in 0..layout.swatch_height {
                    put(&mut img, x0 + x, y0 + layout.strip_height + y, c);
                }
            }
        }
    }
    img
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gradient::Gradient;
    use crate::palette::Swatch;

    #[test]
    fn layout_and_pixels() {
        let mut p = Palette::new("a", "A", Gradient::two(Rgba::BLACK, Rgba::WHITE));
        p.swatches = vec![
            Swatch::new(Rgba::from_hex("#ff0000").expect("hex")),
            Swatch::new(Rgba::WHITE),
        ];
        let ps = vec![p.clone(), p.clone(), p];
        let l = SheetLayout {
            columns: 2,
            cell_width: 10,
            strip_height: 4,
            swatch_height: 2,
            gap: 1,
        };
        let img = render_contact_sheet(&ps, l);
        assert_eq!((img.width, img.height), (1 + 2 * 11, 1 + 2 * 7));
        assert_eq!(img.rgba.len(), (img.width * img.height * 4) as usize);
        assert_eq!(img.pixel(0, 0), Some(SHEET_BACKGROUND));
        assert_eq!(img.pixel(1, 1), Some([0, 0, 0, 255]));
        assert_eq!(img.pixel(10, 1), Some([255, 255, 255, 255]));
        assert_eq!(img.pixel(1, 5), Some([255, 0, 0, 255]));
        assert_eq!(img.pixel(10, 6), Some([255, 255, 255, 255]));
        // empty third cell of the second row stays background
        assert_eq!(img.pixel(13, 9), Some(SHEET_BACKGROUND));
        assert_eq!(img.pixel(img.width, 0), None);
        let empty = render_contact_sheet(&[], SheetLayout::default());
        assert!(empty.width > 0 && empty.height > 0);
    }
}
