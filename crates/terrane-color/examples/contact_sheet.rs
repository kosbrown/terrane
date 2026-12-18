//! Write the contact sheet of the built-in palette library as a PNG for visual review.
//!
//! ```sh
//! cargo run -p terrane-color --example contact_sheet -- [out.png] [curated|generated|all]
//! ```
//! Default output: `$CARGO_TARGET_DIR/review/palettes-contact-sheet.png` (or `target/review/...`).

use std::path::PathBuf;

use terrane_color::contact::{SheetLayout, render_contact_sheet};
use terrane_color::library::{Library, curated};
use terrane_color::palette::PaletteSource;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = match args.next() {
        Some(p) => PathBuf::from(p),
        None => {
            let base = std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| "target".into());
            base.join("review").join("palettes-contact-sheet.png")
        }
    };
    let which = args.next().unwrap_or_else(|| "all".into());
    let lib = Library::builtin()?;
    let set: Vec<_> = match which.as_str() {
        "curated" => curated()?,
        "generated" => lib
            .palettes()
            .iter()
            .filter(|p| p.source == PaletteSource::Generated)
            .cloned()
            .collect(),
        _ => lib.palettes().to_vec(),
    };
    let img = render_contact_sheet(&set, SheetLayout::default());
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = std::io::BufWriter::new(std::fs::File::create(&out)?);
    let mut enc = png::Encoder::new(file, img.width, img.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::High);
    enc.write_header()?.write_image_data(&img.rgba)?;
    println!(
        "{} palettes, {} x {} px -> {}",
        set.len(),
        img.width,
        img.height,
        out.display()
    );
    Ok(())
}
