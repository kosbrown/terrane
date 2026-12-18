//! E0a spike: the `zstd` crate builds (zstd-sys with cc) and round-trips a byte-shuffled
//! 1024 x 1024 f32 field at level 3, the build-layer setting of plan decision 7.

use std::error::Error;
use std::time::Instant;

fn shuffle(words: &[f32]) -> Vec<u8> {
    let n = words.len();
    let mut out = vec![0u8; n * 4];
    for (i, w) in words.iter().enumerate() {
        for (b, byte) in w.to_le_bytes().iter().enumerate() {
            out[b * n + i] = *byte;
        }
    }
    out
}

fn main() -> Result<(), Box<dyn Error>> {
    let side = 1024usize;
    let field: Vec<f32> = (0..side * side)
        .map(|i| {
            let (x, y) = ((i % side) as f32, (i / side) as f32);
            1000.0 + 0.37 * x + 0.21 * y + ((x * 0.05).floor() - (y * 0.07).floor()) * 3.0
        })
        .collect();
    let raw = shuffle(&field);
    let t = Instant::now();
    let packed = zstd::bulk::compress(&raw, 3)?;
    let c_ms = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    let back = zstd::bulk::decompress(&packed, raw.len())?;
    let d_ms = t.elapsed().as_secs_f64() * 1e3;
    let ok = back == raw;
    println!(
        "zstd: version={} level=3 raw={} packed={} ratio={:.2} compress_ms={c_ms:.1} decompress_ms={d_ms:.1} round_trip={ok}",
        zstd::zstd_safe::version_string(),
        raw.len(),
        packed.len(),
        raw.len() as f64 / packed.len() as f64
    );
    if !ok {
        return Err("zstd round trip differs".into());
    }
    Ok(())
}
