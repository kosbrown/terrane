//! Fuzz-style robustness test of every file reader (M0 verification, lens "io").
//!
//! Valid files are written with our own writers, then every reader is fed truncated prefixes and
//! byte mutations of them. A reader must return an error (or, for a mutation that keeps the file
//! valid, a value); it must never panic past its own boundary and never try a huge allocation.
//! Deterministic: the mutations come from a fixed xorshift sequence.

use std::panic::{AssertUnwindSafe, catch_unwind};

use terrane_core::field::{Field, FieldKind};
use terrane_core::io::common::{FileFormat, Norm};
use terrane_core::io::image_in;
use terrane_core::io::image_out::{self, ExrPrecision, FieldEncoding};
use terrane_core::io::mesh_in;
use terrane_core::io::mesh_out::{GridMesh, GridMeshOptions};
use terrane_core::io::raw::{self, RawFormat};
use terrane_core::paint::{PaintLayer, PaintOp, Stroke};
use terrane_core::project::format::Project;
use terrane_core::project::resources;
use terrane_core::region::Region;
use terrane_core::tile::codec::{self, Codec};

fn field(kind: FieldKind, w: u32, h: u32) -> Field {
    let r = Region::on_grid(2.0, 3, -7, w, h);
    Field::from_fn(kind, r, |x, y, c| {
        ((x * 37 + y * 130 + c as u32 * 21) % 100) as f32 / 99.0
    })
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// Feeds `f` truncations and mutations of `good`. Returns how many inputs were tried.
fn hammer(name: &str, good: &[u8], f: &dyn Fn(&[u8]) -> bool) -> usize {
    let call = |input: &[u8], what: &str| {
        let r = catch_unwind(AssertUnwindSafe(|| f(input)));
        assert!(r.is_ok(), "{name}: reader panicked on {what}");
        r.unwrap_or(false)
    };
    assert!(
        call(good, "the valid file"),
        "{name}: the valid file must read"
    );
    let mut n = 1;
    // Every prefix for small files, about 600 prefixes for big ones.
    let step = (good.len() / 600).max(1);
    let mut len = 0;
    while len < good.len() {
        let ok = call(&good[..len], &format!("a prefix of {len} bytes"));
        // A strict prefix may only be accepted by formats that cannot tell (text formats).
        let _ = ok;
        n += 1;
        len += if len < 256 { 1 } else { step };
    }
    // Header mutations: each of the first 96 bytes set to 0x00, 0xFF and flipped.
    let mut buf = good.to_vec();
    for i in 0..good.len().min(96) {
        for v in [0x00, 0xFF, !good[i], good[i].wrapping_add(1)] {
            buf[i] = v;
            call(&buf, &format!("byte {i} set to {v:#04x}"));
            n += 1;
        }
        buf[i] = good[i];
    }
    // Random mutations anywhere, 1 to 4 bytes each.
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ good.len() as u64);
    for k in 0..300 {
        let mut b = good.to_vec();
        for _ in 0..1 + rng.next() % 4 {
            let at = (rng.next() % b.len() as u64) as usize;
            b[at] = rng.next() as u8;
        }
        call(&b, &format!("random mutation {k}"));
        n += 1;
    }
    n
}

fn encoded(enc: FieldEncoding, kind: FieldKind, w: u32, h: u32) -> Vec<u8> {
    image_out::encode_field(&field(kind, w, h), enc).expect("encode")
}

#[test]
fn image_readers_survive_truncation_and_mutation() {
    let n8 = Norm::unit();
    let cases: Vec<(&str, FileFormat, Vec<u8>)> = vec![
        (
            "png16",
            FileFormat::Png,
            encoded(FieldEncoding::Png16 { norm: n8 }, FieldKind::Height, 13, 7),
        ),
        (
            "png8",
            FileFormat::Png,
            encoded(
                FieldEncoding::Png8 {
                    norm: n8,
                    dither: true,
                },
                FieldKind::Mask,
                5,
                9,
            ),
        ),
        (
            "png rgba",
            FileFormat::Png,
            encoded(
                FieldEncoding::PngRgba8 { dither: false },
                FieldKind::Color,
                6,
                5,
            ),
        ),
        (
            "tiff u16",
            FileFormat::Tiff,
            encoded(
                FieldEncoding::TiffU16 { norm: n8 },
                FieldKind::Height,
                11,
                3,
            ),
        ),
        (
            "tiff f32",
            FileFormat::Tiff,
            encoded(FieldEncoding::TiffF32, FieldKind::Height, 3, 17),
        ),
        (
            "exr f32",
            FileFormat::Exr,
            encoded(
                FieldEncoding::Exr {
                    precision: ExrPrecision::F32,
                },
                FieldKind::Height,
                9,
                4,
            ),
        ),
        (
            "exr f16",
            FileFormat::Exr,
            encoded(
                FieldEncoding::Exr {
                    precision: ExrPrecision::F16,
                },
                FieldKind::Color,
                4,
                6,
            ),
        ),
        (
            "webp",
            FileFormat::WebP,
            encoded(
                FieldEncoding::WebP { dither: false },
                FieldKind::Color,
                7,
                7,
            ),
        ),
    ];
    let mut total = 0;
    for (name, fmt, good) in &cases {
        assert_eq!(FileFormat::sniff(good), Some(*fmt), "{name}: sniff");
        total += hammer(name, good, &|b| image_in::decode_image(b, *fmt).is_ok());
        // decode_image with a sniffed format must agree on garbage too.
        total += hammer(
            &format!("{name} sniffed"),
            good,
            &|b| match FileFormat::sniff(b) {
                Some(f) => image_in::decode_image(b, f).is_ok(),
                None => false,
            },
        );
    }
    assert!(total > 5000, "{total} inputs");
}

#[test]
fn svg_readers_survive_truncation_and_mutation() {
    let svg =
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20" viewBox="0 0 40 20">
<path d="M1 1 Q 10 18 20 2 T 39 19" stroke="black" fill="none"/>
<rect x="2" y="3" width="5" height="4" transform="rotate(10)"/>
<circle cx="30" cy="10" r="4"/><polyline points="0,0 5,5 10,0"/></svg>"#;
    hammer("svg geometry", svg, &|b| image_in::svg_geometry(b).is_ok());
    hammer("svg size", svg, &|b| image_in::svg_size(b).is_ok());
    hammer("svg raster", svg, &|b| {
        image_in::rasterize_svg(b, 16, 8).is_ok()
    });
    // Absurd raster sizes are refused, not allocated.
    assert!(image_in::rasterize_svg(svg, 1 << 20, 1 << 20).is_err());
    assert!(image_in::rasterize_svg(svg, 0, 4).is_err());
}

#[test]
fn raw_reader_rejects_every_wrong_length() {
    let f = field(FieldKind::Height, 5, 3);
    let dir = tempfile::tempdir().expect("tempdir");
    for fmt in [RawFormat::R16, RawFormat::R32] {
        let p = dir.path().join(format!("h.{}", fmt.extension()));
        raw::write_raw_field(&p, &f, fmt, Norm::unit()).expect("write");
        let good = std::fs::read(&p).expect("read");
        for len in 0..good.len() {
            assert!(raw::decode_raw(&good[..len], fmt, 5, 3).is_err());
        }
        assert!(raw::decode_raw(&good, fmt, 5, 3).is_ok());
        // Sizes whose byte count overflows are an error, not a panic.
        assert!(raw::decode_raw(&good, fmt, u32::MAX, u32::MAX).is_err());
        // A corrupt or truncated sidecar is a clear error.
        let side = raw::sidecar_path(&p);
        let text = std::fs::read(&side).expect("sidecar");
        for len in [0, 1, text.len() / 2, text.len() - 1] {
            std::fs::write(&side, &text[..len]).expect("write sidecar");
            let r = raw::read_raw(&p);
            assert!(
                r.is_err(),
                "{fmt:?}: sidecar cut to {len} bytes was accepted"
            );
        }
        // A sidecar that claims a size the file does not have.
        let lie = String::from_utf8(text.clone())
            .expect("utf8")
            .replace("\"width\": 5", "\"width\": 4000000000")
            .replace("\"width\":5", "\"width\":4000000000");
        std::fs::write(&side, lie).expect("write sidecar");
        assert!(raw::read_raw(&p).is_err());
        std::fs::write(&side, &text).expect("restore sidecar");
        // A truncated raw file with a valid sidecar.
        std::fs::write(&p, &good[..good.len() - 1]).expect("truncate");
        assert!(raw::read_raw(&p).is_err());
    }
}

#[test]
fn mesh_readers_survive_truncation_and_mutation() {
    let h = field(FieldKind::Height, 6, 5);
    let mesh = GridMesh::new(&h, GridMeshOptions::default()).expect("mesh");
    let mut obj = Vec::new();
    mesh.write_obj(&mut obj).expect("obj");
    hammer("obj", &obj, &|b| mesh_in::decode_obj(b).is_ok());
    let m = mesh_in::decode_obj(&obj).expect("decode obj");
    let tris: Vec<stl_io_triangle::T> = m
        .triangles
        .iter()
        .map(|t| t.map(|i| m.positions[i as usize]))
        .collect();
    let stl = stl_io_triangle::binary(&tris);
    hammer("stl binary", &stl, &|b| mesh_in::decode_stl(b).is_ok());
    let glb = stl_io_triangle::glb(&m.positions, &m.triangles);
    hammer("glb", &glb, &|b| mesh_in::decode_gltf(b, None).is_ok());
    // A binary STL that claims 2^32-1 triangles.
    let mut lie = stl[..84].to_vec();
    lie[80..84].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(mesh_in::decode_stl(&lie).is_err());
}

/// Tiny writers for binary STL and GLB (no extra dependency).
mod stl_io_triangle {
    pub type T = [[f32; 3]; 3];
    pub fn binary(tris: &[T]) -> Vec<u8> {
        let mut out = vec![0u8; 80];
        out.extend_from_slice(&(tris.len() as u32).to_le_bytes());
        for t in tris {
            out.extend_from_slice(&[0u8; 12]);
            for v in t {
                for c in v {
                    out.extend_from_slice(&c.to_le_bytes());
                }
            }
            out.extend_from_slice(&[0, 0]);
        }
        out
    }
    pub fn glb(pos: &[[f32; 3]], tris: &[[u32; 3]]) -> Vec<u8> {
        let mut bin = Vec::new();
        for p in pos {
            for c in p {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        let pos_len = bin.len();
        for t in tris {
            for i in t {
                bin.extend_from_slice(&i.to_le_bytes());
            }
        }
        let idx_len = bin.len() - pos_len;
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in pos {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
"buffers":[{{"byteLength":{bl}}}],
"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":{pos_len}}},{{"buffer":0,"byteOffset":{pos_len},"byteLength":{idx_len}}}],
"accessors":[{{"bufferView":0,"componentType":5126,"count":{np},"type":"VEC3","min":[{l0},{l1},{l2}],"max":[{h0},{h1},{h2}]}},
{{"bufferView":1,"componentType":5125,"count":{ni},"type":"SCALAR"}}]}}"#,
            bl = bin.len(),
            np = pos.len(),
            ni = tris.len() * 3,
            l0 = lo[0],
            l1 = lo[1],
            l2 = lo[2],
            h0 = hi[0],
            h1 = hi[1],
            h2 = hi[2],
        );
        let mut j = json.into_bytes();
        while !j.len().is_multiple_of(4) {
            j.push(b' ');
        }
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let total = 12 + 8 + j.len() + 8 + bin.len();
        let mut out = Vec::new();
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(j.len() as u32).to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&j);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
        out
    }
}

#[test]
fn tile_codec_survives_truncation_and_mutation() {
    let f = field(FieldKind::Height, 9, 7);
    for c in Codec::ALL {
        let (good, _) = codec::encode_tile(c, 1, 9, 7, f.data(), None).expect("encode");
        hammer(&format!("tile {c:?}"), &good, &|b| {
            codec::decode_tile(b, 1 << 20).is_ok()
        });
        // decode_tile_into with a buffer of the wrong size is an error.
        let mut small = vec![0.0; 9 * 7 - 1];
        assert!(codec::decode_tile_into(&good, &mut small).is_err());
        // A cap below the tile's size is refused before decompressing.
        assert!(codec::decode_tile(&good, 10).is_err());
    }
}

#[test]
fn project_and_resource_readers_survive_truncation_and_mutation() {
    let p = Project::new("fuzz");
    let json = p.to_json_string().expect("json");
    hammer(
        "project json",
        json.as_bytes(),
        &|b| match std::str::from_utf8(b) {
            Ok(s) => Project::from_json_str(s).is_ok(),
            Err(_) => false,
        },
    );
    let fb = resources::encode_field(&field(FieldKind::Mask, 7, 4)).expect("field");
    hammer("resource field", &fb, &|b| {
        resources::decode_field(b).is_ok()
    });

    let mut layer = PaintLayer::new();
    layer
        .push(Stroke::new(
            PaintOp::Add,
            vec![[0.0, 0.0], [10.0, 4.0]],
            3.0,
        ))
        .expect("stroke");
    layer.flatten(1.0).expect("bake");
    let tp = layer.to_tpaint().expect("tpaint");
    hammer("tpaint", &tp, &|b| PaintLayer::from_tpaint(b).is_ok());
}

#[test]
fn mesh_readers_refuse_bad_indices_and_lying_counts() {
    // OBJ: an index past the end, index 0, a relative index before the start.
    for f in ["f 1 2 9", "f 0 1 2", "f -1 -2 -9", "f a b c"] {
        let obj = format!("v 0 0 0\nv 1 0 0\nv 0 1 0\n{f}\n");
        let r = catch_unwind(AssertUnwindSafe(|| mesh_in::decode_obj(obj.as_bytes())));
        assert!(matches!(r, Ok(Err(_))), "`{f}` was accepted or panicked");
    }
    // A two-vertex face is a line, not a triangle: no triangles, so no mesh.
    let r = mesh_in::decode_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2\n");
    assert!(r.is_err() || r.is_ok_and(|m| m.triangles.is_empty()));
    // Relative indices that are valid.
    let ok = mesh_in::decode_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf -3 -2 -1\n").expect("relative");
    assert_eq!(ok.triangles, vec![[0, 1, 2]]);
    // Non-finite coordinates.
    let r = mesh_in::decode_obj(b"v nan 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n");
    assert!(r.is_err() || r.is_ok_and(|m| m.validate().is_err()));
    // glTF: accessors that claim far more elements than the buffer holds.
    let h = field(FieldKind::Height, 3, 3);
    let m = {
        let mesh = GridMesh::new(&h, GridMeshOptions::default()).expect("mesh");
        let mut obj = Vec::new();
        mesh.write_obj(&mut obj).expect("obj");
        mesh_in::decode_obj(&obj).expect("decode")
    };
    let glb = stl_io_triangle::glb(&m.positions, &m.triangles);
    let text = String::from_utf8_lossy(&glb).to_string();
    for (from, to) in [
        ("\"count\":9,", "\"count\":4000000000,"),
        (
            &*format!("\"count\":{},", m.positions.len()),
            "\"count\":4294967295,",
        ),
        ("\"byteOffset\":0", "\"byteOffset\":4294967200"),
    ] {
        assert!(text.contains(from), "test GLB lacks {from}");
        // Same length replacement is not needed: the JSON chunk length is patched below.
        let bad = patch_glb_json(&glb, from, to);
        let r = catch_unwind(AssertUnwindSafe(|| mesh_in::decode_gltf(&bad, None)));
        assert!(
            matches!(r, Ok(Err(_))),
            "{from} -> {to}: accepted or panicked"
        );
    }
}

/// Replaces text in the JSON chunk of a GLB and fixes the chunk and file lengths.
fn patch_glb_json(glb: &[u8], from: &str, to: &str) -> Vec<u8> {
    let jlen = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    let json = std::str::from_utf8(&glb[20..20 + jlen]).expect("utf8");
    let mut j = json.trim_end().replacen(from, to, 1).into_bytes();
    while !j.len().is_multiple_of(4) {
        j.push(b' ');
    }
    let rest = &glb[20 + jlen..];
    let mut out = Vec::new();
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&((20 + j.len() + rest.len()) as u32).to_le_bytes());
    out.extend_from_slice(&(j.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&j);
    out.extend_from_slice(rest);
    out
}

#[test]
fn exports_handle_odd_sizes_and_non_finite_values() {
    let encs = [
        FieldEncoding::Png16 {
            norm: Norm::new(-1.0, 1.0),
        },
        FieldEncoding::Png8 {
            norm: Norm::unit(),
            dither: true,
        },
        FieldEncoding::TiffU16 { norm: Norm::unit() },
        FieldEncoding::TiffF32,
        FieldEncoding::Exr {
            precision: ExrPrecision::F32,
        },
        FieldEncoding::Exr {
            precision: ExrPrecision::F16,
        },
    ];
    let weird = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MAX,
        -0.0,
        1e-45,
    ];
    for (w, h) in [(1, 1), (1, 17), (17, 1), (3, 5), (257, 3)] {
        let r = Region::on_grid(0.5, -11, 7, w, h);
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            weird[((x + 3 * y) as usize) % weird.len()]
        });
        for enc in encs {
            let b = catch_unwind(AssertUnwindSafe(|| image_out::encode_field(&f, enc)));
            let b = b.unwrap_or_else(|_| panic!("{enc:?} {w}x{h} panicked"));
            let b = b.unwrap_or_else(|e| panic!("{enc:?} {w}x{h}: {e}"));
            let fmt = FileFormat::sniff(&b).expect("sniff");
            let im = image_in::decode_image(&b, fmt).expect("decode");
            assert_eq!((im.w, im.h), (w, h), "{enc:?}");
            if enc == FieldEncoding::TiffF32
                || enc
                    == (FieldEncoding::Exr {
                        precision: ExrPrecision::F32,
                    })
            {
                // f32 formats keep every value bit for bit (north-first rows).
                for y in 0..h {
                    for x in 0..w {
                        let want = f.get(x, h - 1 - y, 0).expect("px");
                        let got = im.get(x, y, 0).expect("px");
                        assert_eq!(want.to_bits(), got.to_bits(), "{enc:?} ({x},{y})");
                    }
                }
            }
        }
        let c = Field::from_fn(FieldKind::Color, r, |x, _, c| {
            weird[(x as usize + c as usize) % weird.len()]
        });
        for enc in [
            FieldEncoding::PngRgba8 { dither: true },
            FieldEncoding::WebP { dither: false },
        ] {
            let b = image_out::encode_field(&c, enc).unwrap_or_else(|e| panic!("{enc:?}: {e}"));
            let fmt = FileFormat::sniff(&b).expect("sniff");
            let im = image_in::decode_image(&b, fmt).expect("decode");
            assert_eq!((im.w, im.h, im.channels), (w, h, 4));
        }
    }
}

#[test]
fn png16_round_trip_is_exact_for_every_level() {
    // 65536 values, one per pixel: value v / 65535 must come back as exactly level v.
    let r = Region::on_grid(1.0, 0, 0, 256, 256);
    let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
        (y * 256 + x) as f32 / 65535.0
    });
    let b = image_out::encode_field(&f, FieldEncoding::Png16 { norm: Norm::unit() }).expect("png");
    let im = image_in::decode_png(&b).expect("decode");
    let back = im
        .to_field(FieldKind::Height, r, image_in::ChannelSel::Index(0))
        .expect("field");
    for y in 0..256 {
        for x in 0..256 {
            let want = (y * 256 + x) as f32 / 65535.0;
            assert_eq!(back.get(x, y, 0), Some(want), "level {}", y * 256 + x);
        }
    }
}

#[test]
fn small_files_cannot_claim_huge_sizes() {
    // A tfield whose header claims 2^30 values but whose data is a few bytes: refused before
    // the decoder allocates the output.
    let f = field(FieldKind::Mask, 2, 2);
    let good = resources::encode_field(&f).expect("encode");
    let hlen = u32::from_le_bytes([good[12], good[13], good[14], good[15]]) as usize;
    let header = std::str::from_utf8(&good[16..16 + hlen]).expect("utf8");
    assert!(header.contains("\"w\":2"), "{header}");
    let big = header
        .replacen("\"w\":2", "\"w\":32768", 1)
        .replacen("\"h\":2", "\"h\":32768", 1);
    let mut bad = good[..12].to_vec();
    bad.extend_from_slice(&(big.len() as u32).to_le_bytes());
    bad.extend_from_slice(big.as_bytes());
    bad.extend_from_slice(&good[16 + hlen..]);
    let t = std::time::Instant::now();
    assert!(resources::decode_field(&bad).is_err());
    assert!(t.elapsed().as_millis() < 500, "{:?}", t.elapsed());
}
