//! E0a spike: TIFF f32 round trip and BigTIFF above 4 GiB with the pinned `tiff` crate.
//!
//! Usage: spike-tiff <dir> [big_side]
//!   Writes a 1024 x 1024 f32 TIFF and reads it back bit-exact. With `big_side`
//!   (for example 33000: 33000^2 x 4 bytes = 4.36 GB) it also writes a BigTIFF in strips,
//!   reads it back strip by strip and checks every value. The files are deleted afterwards.

use std::error::Error;
use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::Path;
use std::time::Instant;

use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::encoder::{TiffEncoder, colortype::Gray32Float};

type Res<T> = Result<T, Box<dyn Error>>;

fn value(x: u32, y: u32) -> f32 {
    // Exactly representable pattern with a fractional part and negatives.
    (x as f32) * 0.25 - (y % 4096) as f32 * 0.5
}

fn small(dir: &Path) -> Res<()> {
    let (w, h) = (1024u32, 1024u32);
    let data: Vec<f32> = (0..h)
        .flat_map(|y| (0..w).map(move |x| value(x, y)))
        .collect();
    let p = dir.join("spike_f32.tif");
    let t = Instant::now();
    {
        let mut enc = TiffEncoder::new(BufWriter::new(File::create(&p)?))?;
        enc.write_image::<Gray32Float>(w, h, &data)?;
    }
    let mut dec = Decoder::new(BufReader::new(File::open(&p)?))?;
    let back = match dec.read_image()? {
        DecodingResult::F32(v) => v,
        _ => return Err("decoded TIFF is not f32".into()),
    };
    let same = back.len() == data.len()
        && back
            .iter()
            .zip(&data)
            .all(|(a, b)| a.to_bits() == b.to_bits());
    println!(
        "tiff_f32_1024: round_trip_bit_exact={same} bytes={} ms={}",
        std::fs::metadata(&p)?.len(),
        t.elapsed().as_millis()
    );
    std::fs::remove_file(&p)?;
    if !same {
        return Err("f32 round trip differs".into());
    }
    Ok(())
}

fn big(dir: &Path, side: u32) -> Res<()> {
    let p = dir.join("spike_big.tif");
    let rows_per_strip = 64u32;
    let t = Instant::now();
    {
        let mut enc = TiffEncoder::new_big(BufWriter::with_capacity(1 << 22, File::create(&p)?))?;
        let mut img = enc.new_image::<Gray32Float>(side, side)?;
        img.rows_per_strip(rows_per_strip)?;
        let mut y0 = 0u32;
        let mut strip = Vec::new();
        while y0 < side {
            let y1 = (y0 + rows_per_strip).min(side);
            strip.clear();
            for y in y0..y1 {
                strip.extend((0..side).map(|x| value(x, y)));
            }
            img.write_strip(&strip)?;
            y0 = y1;
        }
        img.finish()?;
    }
    let bytes = std::fs::metadata(&p)?.len();
    let write_s = t.elapsed().as_secs_f64();
    let t = Instant::now();
    let mut limits = Limits::default();
    limits.decoding_buffer_size = 1 << 30;
    limits.intermediate_buffer_size = 1 << 30;
    let mut dec =
        Decoder::new(BufReader::with_capacity(1 << 22, File::open(&p)?))?.with_limits(limits);
    let (w, h) = dec.dimensions()?;
    let strips = dec.strip_count()?;
    let mut checked = 0u64;
    for s in 0..strips {
        let v = match dec.read_chunk(s)? {
            DecodingResult::F32(v) => v,
            _ => return Err("BigTIFF strip is not f32".into()),
        };
        let y0 = s * rows_per_strip;
        for (i, val) in v.iter().enumerate() {
            let x = (i as u64 % u64::from(w)) as u32;
            let y = y0 + (i as u64 / u64::from(w)) as u32;
            if val.to_bits() != value(x, y).to_bits() {
                return Err(format!("BigTIFF mismatch at {x},{y}").into());
            }
            checked += 1;
        }
    }
    println!(
        "bigtiff: side={side} dims={w}x{h} file_bytes={bytes} above_4GiB={} strips={strips} values_checked={checked} all_equal=true write_s={write_s:.1} read_verify_s={:.1}",
        bytes > (4u64 << 30),
        t.elapsed().as_secs_f64()
    );
    std::fs::remove_file(&p)?;
    Ok(())
}

fn main() -> Res<()> {
    let mut args = std::env::args().skip(1);
    let dir = args.next().ok_or("usage: spike-tiff <dir> [big_side]")?;
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir)?;
    small(dir)?;
    if let Some(side) = args.next() {
        big(dir, side.parse()?)?;
    }
    Ok(())
}
