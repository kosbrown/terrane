//! Criterion benches of the Import node on 512 x 512 pixels of 16 m (all threads), reading the
//! fixture files of `tests/fixtures/m2/N09-files/`.
//! `cargo bench -p terrane-pack-import --bench import`. The single-thread figures of the docs
//! come from `tests/speed.rs`.

#![allow(clippy::unwrap_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use std::path::Path;
use terrane_core::ctx::MemBackend;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_pack_import::import::{Import, SPEC};

fn file(name: &str) -> ParamValue {
    ParamValue::FilePath(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/fixtures/m2/N09-files")
            .join(name)
            .to_string_lossy()
            .into_owned(),
    )
}

fn benches(c: &mut Criterion) {
    let out = Region::on_grid(16.0, 33, 21, 512, 512);
    for (name, f) in [
        ("import_png16_512", "heightmap16.png"),
        ("import_webp8_deband_512", "heightmap8.webp"),
        ("import_svg_512", "drawing.svg"),
        ("import_obj_volcano_512", "volcano.obj"),
    ] {
        let p = Params::defaults(SPEC.params).with("file", file(f));
        let mut b = MemBackend::new(&SPEC, out).with_params(&p).unwrap();
        c.bench_function(name, |x| x.iter(|| b.run(&Import).unwrap()));
    }
}

criterion_group!(g, benches);
criterion_main!(g);
