"""Q1b: measured node costs and the declared `NodeCost::ns_per_px` they replace.

    python3 costs.py snapshot   # raw/registry-before.json: declared costs before Q1b (once)
    python3 costs.py derive     # node-costs.json from raw/nodes/*.json
    python3 costs.py apply      # writes the measured values into the packs' NodeSpec literals
    python3 costs.py check      # after a rebuild: records the declared value the binary has now

How a measured value becomes a declared one. The build estimate of `terrane plan` (B2,
`crates/terrane-core/src/build/plan.rs`) is
`sum over nodes(ns_per_px x (pixels x padding + S^2 [Global nodes: prepare at S])) / threads`.
`terrane bench` at `--threads 1` gives each node's own single-thread time `t1` in a direct
request of R x R pixels. The machine was shared with up to three other agents during Q1b (2-3
foreign cores busy most of the time), so 4-thread wall times measure the load, not the node;
single-thread kernel times were a median 1.10x the quiet M0 baseline (0.94x-1.77x). The declared value
is therefore built from `t1` and the 4-thread speed-up of the node's class measured on the
**quiet** machine in M0 (`docs/perf/m0/baseline.json`, kernels named in CLASS_KERNELS):

    ns_per_px = t1 / (R^2 + S^2) x 4 / speedup_4(class)   (S^2 only for Global; S = 1.1 x default res)

i.e. the effective CPU cost on the 4-core machine: a class that scales perfectly is charged its
single-thread cost, one that does not is charged more. With several instances of one type the
median is taken. The 4-thread wall times under load are kept next to it
(`effective_ns_per_px_4t_loaded`) for transparency.

Costs are metadata (plan 2.3: `impl_version` stays). A type is rewritten only when the measured
value differs from the declared one by more than REWRITE_FACTOR, so small noise does not churn
every pack.
"""

import json
import re
import statistics
import subprocess
import sys
from pathlib import Path

from projects import ROOT

FINAL = ROOT / "docs" / "perf" / "final"
RAW = FINAL / "raw"
TERRANE = ROOT / "target" / "release" / "terrane"
PACKS = ROOT / "crates" / "packs"
# Threads of the measured runs the declared costs are fitted to (the dev box has 4 cores).
FIT_THREADS = 4
# Global nodes run `prepare` on S = default res plus the 5 % world margin on each side (plan 2.5
# point 4; B2's planner rounds 1024 to 1128).
PREPARE_MARGIN = 1.1
# Declared values that differ from the measurement by less than this factor are left alone.
REWRITE_FACTOR = 1.5
COMMENT = "// Q1b: measured, docs/perf/final/node-costs.json"
M0_BASELINE = ROOT / "docs" / "perf" / "m0" / "baseline.json"
# Kernels of the quiet M0 baseline whose median 4-thread speed-up stands for a node class. Pull
# nodes read their inputs through halos like the halo filters; Global nodes are dominated by
# their `prepare` solves, for which the flow kernels are the closest measured relatives. Vector
# nodes (paths) are cheap per pixel and run on one thread: speed-up 1.
CLASS_KERNELS = {
    "Pointwise": ["fbm8_value", "fbm8_gradient", "fbm8_simplex", "cellular_f1",
                  "warp1_fbm4_gradient", "par_for_rows_mut_sin_exp"],
    "Halo": ["blur_gaussian_sigma4", "blur_gaussian_sigma16", "low_pass_sigma64",
             "gradient_horn"],
    "Pull": ["blur_gaussian_sigma4", "blur_gaussian_sigma16", "low_pass_sigma64",
             "gradient_horn"],
    "Global": ["priority_flood", "route_rho8", "stack_accumulate_d", "mfd_accumulate"],
}


def registry() -> dict:
    out = subprocess.run([str(TERRANE), "nodes", "--compact"], capture_output=True, text=True,
                         check=True).stdout
    nodes = json.loads(out)["nodes"]
    return {
        n["type_id"]: {
            "pack": n["pack"],
            "class": n["locality"]["class"],
            "default_res": n["locality"].get("default_res"),
            "ns_per_px": n["cost"]["ns_per_px"],
            "mem_layers": n["cost"]["mem_layers"],
        }
        for n in nodes
    }


def snapshot():
    target = RAW / "registry-before.json"
    target.write_text(json.dumps(registry(), indent=1, sort_keys=True))
    print(f"wrote {target}")


def bench_points(threads: int) -> dict:
    """(fixture, node id) -> node record of every `terrane bench` run at `threads`."""
    out = {}
    for f in sorted((RAW / "nodes").glob(f"*-{threads}t.json")):
        rec = json.loads(f.read_text())
        if rec.get("exit") != 0 or not rec.get("result"):
            continue
        px = rec["result"]["px"]
        for n in rec["result"]["nodes"]:
            if n.get("cpu") and n["cpu"].get("ms") is not None:
                out[(rec["fixture"], n["id"])] = {
                    "type_id": n["type_id"], "label": n["label"], "ms": n["cpu"]["ms"],
                    "px": px, "res": rec["res"], "load": rec["load_max"],
                }
    return out


def fit_px(info: dict, res: int) -> float:
    """Pixels the estimate charges a node for one direct request of res x res."""
    px = float(res * res)
    if info["class"] == "Global" and info.get("default_res"):
        px += (PREPARE_MARGIN * info["default_res"]) ** 2
    return px


def class_speedups() -> dict:
    """Median 4-vs-1-thread speed-up per node class from the quiet M0 kernel baseline."""
    m0 = {k["name"]: k["measured_speedup_4_vs_1"]
          for k in json.loads(M0_BASELINE.read_text())["kernels"]}
    out = {c: statistics.median(m0[k] for k in names) for c, names in CLASS_KERNELS.items()}
    out["Vector"] = 1.0
    return out


def derive():
    before = json.loads((RAW / "registry-before.json").read_text())
    speedup = class_speedups()
    p1, p4 = bench_points(1), bench_points(FIT_THREADS)
    per_type: dict[str, list] = {}
    for key, n4 in p4.items():
        n1 = p1.get(key)
        info = before.get(n4["type_id"])
        if info is None:
            continue
        charged = fit_px(info, n4["res"])
        per_type.setdefault(n4["type_id"], []).append({
            "fixture": key[0], "label": n4["label"],
            "effective_ns_per_px_4t_loaded": FIT_THREADS * n4["ms"] * 1e6 / charged,
            "one_thread_ns_per_px": n1["ms"] * 1e6 / charged if n1 else None,
            "speedup_4_vs_1": n1["ms"] / n4["ms"] if n1 and n4["ms"] > 0 else None,
            "load_1t": n1["load"] if n1 else None, "load_4t": n4["load"],
        })
    table = {}
    for type_id, inst in sorted(per_type.items()):
        cls = before[type_id]["class"]
        loaded = statistics.median(i["effective_ns_per_px_4t_loaded"] for i in inst)
        one = [i["one_thread_ns_per_px"] for i in inst if i["one_thread_ns_per_px"]]
        t1 = statistics.median(one) if one else None
        eff = t1 * FIT_THREADS / speedup[cls] if t1 else loaded
        declared = before[type_id]["ns_per_px"]
        table[type_id] = {
            "class": cls,
            "declared_before": declared,
            "class_speedup_4_vs_1_m0": speedup[cls],
            "measured_one_thread_ns_per_px": t1,
            "effective_ns_per_px": eff,
            "effective_ns_per_px_4t_loaded": loaded,
            "measured_over_declared": eff / declared if declared else None,
            "declared_after": round_cost(eff) if needs_rewrite(cls, eff, declared) else declared,
            "instances": inst,
        }
    unmeasured = sorted(set(before) - set(table))
    doc = {
        "method": __doc__.split("How a measured value")[1].split("Costs are metadata")[0].strip(),
        "fit_threads": FIT_THREADS, "rewrite_factor": REWRITE_FACTOR,
        "class_speedup_4_vs_1_m0": speedup, "class_kernels": CLASS_KERNELS,
        "nodes": table, "not_measured": unmeasured,
    }
    (FINAL / "node-costs.json").write_text(json.dumps(doc, indent=1, sort_keys=True))
    changed = sum(1 for t in table.values() if t["declared_after"] != t["declared_before"])
    print(f"{len(table)} types measured, {changed} to rewrite, {len(unmeasured)} not measured")


def needs_rewrite(cls: str, measured: float, declared: float) -> bool:
    """Vector nodes (paths) declare 0: their cost is per path point, not per pixel."""
    if cls == "Vector":
        return False
    if declared <= 0:
        return True
    ratio = measured / declared
    return ratio > REWRITE_FACTOR or ratio < 1 / REWRITE_FACTOR


def round_cost(v: float) -> float:
    """Two significant digits, at least 1 ns/px (the costs are estimates of a mean)."""
    if v < 1:
        return 1.0
    digits = len(str(int(v))) - 2
    step = 10 ** max(digits, 0)
    return float(round(v / step) * step)


# One `NodeSpec` literal: `static NAME: NodeSpec = NodeSpec { ... };` (the packs' layout).
SPEC_RE = re.compile(r"static \w+: NodeSpec = NodeSpec \{.*?\n\};", re.S)
TYPE_RE = re.compile(r'(?:NodeSpec::new\(|type_id:\s*)"([a-z0-9_]+\.[a-z0-9_]+)"')
COST_RE = re.compile(r"ns_per_px:\s*([0-9_.]+),?[^\n]*")


def apply():
    """Rewrites `ns_per_px: <v>` after each spec's `type_id` in the pack sources."""
    doc = json.loads((FINAL / "node-costs.json").read_text())
    want = {t: n["declared_after"] for t, n in doc["nodes"].items()
            if n["declared_after"] != n["declared_before"]}
    done = set()
    for path in sorted(PACKS.glob("*/src/**/*.rs")):
        text = path.read_text()
        new = rewrite_file(text, want, done)
        if new != text:
            path.write_text(new)
            print(f"rewrote {path.relative_to(ROOT)}")
    missing = sorted(set(want) - done)
    if missing:
        print("not found in a spec literal (left alone):", ", ".join(missing), file=sys.stderr)


def rewrite_file(text: str, want: dict, done: set) -> str:
    """Replaces the cost literal inside each `NodeSpec` literal whose type is in `want`."""
    out, pos = [], 0
    for spec in SPEC_RE.finditer(text):
        ty = TYPE_RE.search(spec.group(0))
        cost = COST_RE.search(spec.group(0))
        if ty is None or cost is None or ty.group(1) not in want:
            continue
        start = spec.start() + cost.start()
        out.append(text[pos:start])
        out.append(f"ns_per_px: {want[ty.group(1)]:.1f}, {COMMENT}")
        pos = spec.start() + cost.end()
        done.add(ty.group(1))
    out.append(text[pos:])
    return "".join(out)


def check():
    """Adds `declared_now` (from the rebuilt binary) to every row of node-costs.json; a row
    whose `declared_after` was not applied (a shared cost constant, a file with other agents'
    open edits) is listed in `not_applied`."""
    path = FINAL / "node-costs.json"
    doc = json.loads(path.read_text())
    now = registry()
    for type_id, row in doc["nodes"].items():
        row["declared_now"] = now[type_id]["ns_per_px"]
    doc["not_applied"] = sorted(t for t, r in doc["nodes"].items()
                                if r["declared_now"] != r["declared_after"])
    path.write_text(json.dumps(doc, indent=1, sort_keys=True))
    print("not applied:", ", ".join(doc["not_applied"]) or "none")


if __name__ == "__main__":
    {"snapshot": snapshot, "derive": derive, "apply": apply, "check": check}[sys.argv[1]]()
