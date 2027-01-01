//! `terrane plan` (plan 2.5 "Build time", 2.9, 2.10 "Builds"). Owner: B4.
//!
//! A dry run of `terrane build`: the same profile resolution, setup and planner
//! ([`crate::cmd::build::prepare`]), then the plan is printed instead of run. Nothing is
//! evaluated except the kernel self-test with a GPU, and nothing is written.
//!
//! The plan shows the region and tiles; the bytes of the outputs, the scratch store, the refine
//! levels and the memory peak; the disk preflight; the thread count the build will get and the
//! tile workers that fit the budget; the backend of every node; and the time formula of plan
//! 2.5: `seconds = sum(ns_per_px x px x padding) / threads + gpu_seconds + scratch / disk_rate`.
//! Without a stored GPU calibration the nodes planned on the GPU are counted with their CPU
//! figure and the GPU time is marked as an estimate. `--json` prints the same as one JSON object.

use crate::cmd::build::{Prepared, ProfileArgs, memory_json, memory_text, prepare};
use crate::{CliError, EvalFlags, emit};
use clap::Args;
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::path::PathBuf;
use terrane_core::build::estimate::{DISK_RATE, Preflight, preflight};
use terrane_core::build::plan::BuildPlan;

/// Bytes in one mebibyte, for the text output.
const MIB: f64 = (1u64 << 20) as f64;

/// `terrane plan`.
#[derive(Args, Debug)]
#[command(
    about = "Print the build plan: tiles, bytes, scratch, backends, threads and the time estimate.",
    long_about = "Print the build plan of a project without building it: tiles, output, scratch \
    and refine bytes, peak memory, disk preflight, threads and workers, the backend of every node \
    and the time estimate (seconds = CPU ns/px x px x padding / threads + GPU seconds + scratch / \
    disk rate). GPU seconds are labelled as an estimate when no calibration is stored."
)]
pub struct PlanArgs {
    /// The project file (`.terrane`).
    pub project: PathBuf,
    #[command(flatten)]
    pub profile: ProfileArgs,
    /// Print the plan as one JSON object.
    #[arg(long)]
    pub json: bool,
    #[command(flatten)]
    pub flags: EvalFlags,
}

/// Runs `terrane plan`.
pub fn main(a: &PlanArgs) -> Result<(), CliError> {
    let p = prepare(&a.project, &a.profile, &a.flags, false)?;
    for n in &p.setup.notes {
        eprintln!("terrane: {n}");
    }
    let v = plan_json(&p);
    if a.json {
        emit(&format!("{v}\n"))
    } else {
        emit(&plan_text(&v))
    }
}

/// The nodes planned on the GPU.
fn gpu_nodes(plan: &BuildPlan) -> usize {
    plan.nodes
        .values()
        .filter(|n| n.backend.starts_with("gpu"))
        .count()
}

/// The plan as JSON (see the module documentation).
pub fn plan_json(p: &Prepared) -> Value {
    let plan = &p.plan;
    let e = &plan.estimate;
    let (needed, free, refused) = match preflight(e, &p.out_dir, false) {
        Preflight::Ok { needed, free } => (needed, free, false),
        Preflight::Refused { needed, free } => (needed, Some(free), true),
    };
    let gpu = gpu_nodes(plan);
    json!({
        "project": p.project.name,
        "profile": plan.profile.name,
        "res": plan.profile.res,
        "context_res": plan.profile.context_res,
        "region_px": [plan.region.w, plan.region.h],
        "tile": plan.tile_px,
        "tiles": plan.tiles.len(),
        "blocks": plan.blocks.len(),
        "direct": plan.direct,
        "out_dir": p.out_dir.display().to_string(),
        "outputs": plan.outputs.iter().map(|o| json!({
            "node": o.node.0,
            "label": o.label,
            "layers": o.layers.iter().map(|l| l.layer.clone()).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "threads": e.threads,
        "cores": p.setup.cores,
        "workers": e.workers,
        "policy": format!("{:?}", plan.policy),
        "device": plan.device.as_ref().map(|d| format!("{} ({})", d.adapter, d.driver)),
        "bytes": {
            "output": e.output_bytes,
            "scratch": e.scratch_bytes,
            "live_scratch": e.live_scratch_bytes,
            "refine": e.refine_bytes,
            "disk": e.disk_bytes(),
            "prepare": e.prepare_bytes,
            "peak_worker": e.peak_worker_bytes,
            "tile_cache": e.tile_cache_bytes,
            "peak": e.peak_bytes,
            "least": e.least_bytes,
            "largest_job": e.largest_job_bytes,
            "budget": e.budget,
        },
        "memory": memory_json(p),
        "preflight": {"needed": needed, "free": free, "refused": refused},
        "seconds": {
            "total": e.seconds,
            "cpu": e.cpu_seconds,
            "gpu": e.gpu_seconds,
            "disk": e.disk_seconds,
            "disk_rate": DISK_RATE,
            "gpu_nodes": gpu,
            "gpu_calibrated": e.gpu_calibrated,
            "gpu_estimate": gpu > 0 && !e.gpu_calibrated,
        },
        "nodes": plan.nodes.iter().map(|(id, n)| json!({
            "id": id.0,
            "label": n.label,
            "type_id": n.type_id,
            "class": n.class,
            "backend": n.backend,
            "padding": n.padding,
            "materialised": n.materialised,
            "sim_res": n.sim_res,
            "refine_levels": n.refine_levels,
            "ns_per_px": n.ns_per_px,
        })).collect::<Vec<_>>(),
        "notices": plan.notices,
        "key": plan.key,
    })
}

fn mib(v: &Value) -> String {
    format!("{:.1} MiB", v.as_f64().unwrap_or(0.0) / MIB)
}

/// The plan JSON as text for people.
pub fn plan_text(v: &Value) -> String {
    let mut s = String::new();
    let b = &v["bytes"];
    let t = &v["seconds"];
    let _ = writeln!(
        s,
        "Profile {} at {} px (context {} px), region {} x {} px",
        v["profile"], v["res"], v["context_res"], v["region_px"][0], v["region_px"][1]
    );
    let _ = writeln!(
        s,
        "Tiles: {} of {} px in {} blocks{}",
        v["tiles"],
        v["tile"],
        v["blocks"],
        if v["direct"] == true { " (direct)" } else { "" }
    );
    let _ = writeln!(
        s,
        "Bytes: output {}, scratch {} (live {}), refine levels {}",
        mib(&b["output"]),
        mib(&b["scratch"]),
        mib(&b["live_scratch"]),
        mib(&b["refine"])
    );
    let _ = writeln!(
        s,
        "Memory: peak {} of the budget {} (tile cache {}, prepare {}, worker {})",
        mib(&b["peak"]),
        mib(&b["budget"]),
        mib(&b["tile_cache"]),
        mib(&b["prepare"]),
        mib(&b["peak_worker"])
    );
    let m = &v["memory"];
    let _ = writeln!(
        s,
        "Memory check: must have {}, free {}",
        mib(&m["needed"]),
        if m["free"].is_null() {
            "unknown".into()
        } else {
            mib(&m["free"])
        }
    );
    if m["refused"] == true {
        let _ = writeln!(s, "Memory: {}", memory_text(m));
    }
    let pf = &v["preflight"];
    let _ = writeln!(
        s,
        "Disk: needs {}, free {}{}",
        mib(&pf["needed"]),
        if pf["free"].is_null() {
            "unknown".into()
        } else {
            mib(&pf["free"])
        },
        if pf["refused"] == true {
            " - the build would be refused (use --force)"
        } else {
            ""
        }
    );
    let _ = writeln!(
        s,
        "Threads: {} of {} cores, {} tile workers; compute {}",
        v["threads"], v["cores"], v["workers"], v["policy"]
    );
    let _ = writeln!(
        s,
        "Seconds: {:.1} = CPU {:.1} + GPU {:.1} + disk {:.1} (scratch at {:.0} MB/s)",
        t["total"].as_f64().unwrap_or(0.0),
        t["cpu"].as_f64().unwrap_or(0.0),
        t["gpu"].as_f64().unwrap_or(0.0),
        t["disk"].as_f64().unwrap_or(0.0),
        t["disk_rate"].as_f64().unwrap_or(0.0) / 1e6
    );
    if t["gpu_estimate"] == true {
        let _ = writeln!(
            s,
            "GPU times are estimates: no calibration is stored for this adapter, so the {} GPU \
             nodes count with their CPU figure (run `terrane gpu bench`).",
            t["gpu_nodes"]
        );
    }
    let _ = writeln!(s, "Nodes:");
    for n in v["nodes"].as_array().into_iter().flatten() {
        let _ = writeln!(
            s,
            "  {:>4} {:<28} {:<9} {:<8} {}{}",
            n["id"],
            n["label"].as_str().unwrap_or(""),
            n["class"].as_str().unwrap_or(""),
            n["backend"]
                .as_str()
                .unwrap_or("")
                .split('/')
                .next()
                .unwrap_or(""),
            format_args!("{:.1} ns/px", n["ns_per_px"].as_f64().unwrap_or(0.0)),
            if n["materialised"] == true {
                ", stored"
            } else {
                ""
            }
        );
    }
    for n in v["notices"].as_array().into_iter().flatten() {
        let _ = writeln!(s, "Notice: {}", n.as_str().unwrap_or(""));
    }
    let _ = writeln!(s, "Output folder: {}", v["out_dir"].as_str().unwrap_or(""));
    s
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn text_names_tiles_bytes_scratch_seconds_and_gpu_estimates() {
        let v = json!({
            "profile": "Draft 1K", "res": 1024, "context_res": 1024, "region_px": [1024, 1024],
            "tiles": 4, "tile": 512, "blocks": 1, "direct": false,
            "bytes": {"output": 1u64 << 21, "scratch": 1u64 << 22, "live_scratch": 0,
                "refine": 0, "peak": 1u64 << 30, "budget": 1u64 << 32, "tile_cache": 0,
                "prepare": 0, "peak_worker": 0},
            "preflight": {"needed": 1, "free": null, "refused": false},
            "threads": 4, "cores": 4, "workers": 4, "policy": "Auto",
            "seconds": {"total": 3.5, "cpu": 3.0, "gpu": 0.0, "disk": 0.5, "disk_rate": 4e8,
                "gpu_nodes": 2, "gpu_estimate": true},
            "nodes": [{"id": 1, "label": "Noise", "class": "pointwise",
                "backend": "gpu/1/abc", "ns_per_px": 5.0, "materialised": true}],
            "notices": ["n1"], "out_dir": "o",
        });
        let t = plan_text(&v);
        for want in [
            "Tiles: 4 of 512 px",
            "scratch 4.0 MiB",
            "output 2.0 MiB",
            "Seconds: 3.5",
            "GPU times are estimates",
            "gpu ",
            "Notice: n1",
            "free unknown",
        ] {
            assert!(t.contains(want), "missing {want:?} in\n{t}");
        }
    }
}
