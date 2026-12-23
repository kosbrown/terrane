//! M4 viewport layers: the cost of the colour that comes with the previewed height.
//!
//! Opens a template, previews its default target with the default preview prefs (ladder up to
//! 1024 px, simulation at 1024 px) with the Color layer off and on, three times each on a new
//! bridge (an empty cache), and prints the median time from the request to the last rung. It
//! also checks that the height is the same bits with and without the colour.
//!
//! ```sh
//! flock /tmp/terrane-bigeval.lock tools/agent-env.sh <ID> headless -- cargo test --release \
//!   -p terrane-app-core --test viewport_layers_perf -- --ignored --nocapture
//! ```
//!
//! `TEMPLATE=glacial-valley` picks another template (file stem; default `canyon`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use terrane_app_core::engine_bridge::EngineBridge;
use terrane_app_core::state::document::Document;
use terrane_app_core::state::prefs::{PerfPrefs, PreviewPrefs};
use terrane_core::data::Data;
use terrane_core::gpu::types::ComputePolicy;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

/// Runs per setting; the median is reported.
const RUNS: usize = 3;
/// Longest wait for one preview ladder.
const WAIT: Duration = Duration::from_secs(1800);

fn template(stem: &str) -> Document {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/templates");
    std::env::set_current_dir(&dir).unwrap();
    let path = dir.join(format!("{stem}.terrane"));
    let loaded = Project::load(&path).unwrap_or_else(|e| panic!("{stem}: {e}"));
    Document::from_project(loaded.project, Some(path))
}

/// One preview ladder on a new bridge: the time to the last rung, the height and the colour.
fn preview(reg: &Arc<Registry>, doc: &Document, colour: bool) -> (Duration, Data, Option<Data>) {
    let mut b = EngineBridge::new(reg.clone());
    let perf = PerfPrefs {
        compute: ComputePolicy::CpuOnly,
        ..PerfPrefs::default()
    };
    b.set_prefs(&perf, &PreviewPrefs::default());
    b.set_color_wanted(colour, doc);
    let t0 = Instant::now();
    assert!(b.request_preview(doc, None, false).is_some());
    assert!(b.wait_idle(WAIT), "the preview did not finish");
    let time = t0.elapsed();
    let l = b.latest().expect("a rung");
    assert_eq!(l.res, PreviewPrefs::default().res_cap);
    (time, l.data.clone(), l.color().cloned())
}

fn bits(d: &Data) -> Vec<u32> {
    d.as_field()
        .expect("a field")
        .data()
        .iter()
        .map(|v| v.to_bits())
        .collect()
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

#[test]
#[ignore = "perf: several template previews at 1024 px"]
fn preview_time_with_and_without_the_colour() {
    let stem = std::env::var("TEMPLATE").unwrap_or_else(|_| "canyon".into());
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    let reg = Arc::new(r);
    let doc = template(&stem);
    let mut times = [Vec::new(), Vec::new()];
    let mut heights = Vec::new();
    for _ in 0..RUNS {
        for (i, colour) in [false, true].into_iter().enumerate() {
            let (time, height, drape) = preview(&reg, &doc, colour);
            assert_eq!(
                drape.is_some(),
                colour,
                "{stem}: the colour comes only when asked"
            );
            times[i].push(time);
            heights.push(bits(&height));
        }
    }
    assert!(
        heights.windows(2).all(|w| w[0] == w[1]),
        "{stem}: the height differs with the colour"
    );
    let [off, on] = times.map(median);
    let extra = (on.as_secs_f64() / off.as_secs_f64() - 1.0) * 100.0;
    println!(
        "{stem}: preview to {} px, median of {RUNS}: Color off {:.2} s, Color on {:.2} s ({extra:+.1} %)",
        PreviewPrefs::default().res_cap,
        off.as_secs_f64(),
        on.as_secs_f64(),
    );
}
