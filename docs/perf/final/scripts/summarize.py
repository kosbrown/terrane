"""Q1b: writes `docs/perf/final/devbox.json` and `docs/perf/final/README.md` from the raw files.

    python3 summarize.py

Inputs (all measured on this machine by `measure.py`, `costs.py` and `terrane-bench`):
`kernels/baseline.json` (kernel thread scaling), `node-costs.json` (node costs), `raw/builds/*`
(measured builds with the estimate before and after the cost update), `raw/plans/*` (estimates
of sizes that are not built here), `gate-check/` (the regression gate against a slowed kernel).
"""

import json
import platform
import statistics
import subprocess
from datetime import datetime, timezone
from pathlib import Path

from projects import ROOT

FINAL = ROOT / "docs" / "perf" / "final"
RAW = FINAL / "raw"
GIB = 2**30
# A number taken while the 1-minute load average was above this is marked (task rule).
LOAD_MARK = 2.0
# The bound for the estimate: within a factor of 2 of the measured time either way (Q1b's own
# bound; the plan names none; M3 found 2x-25x too low).
ESTIMATE_BOUND = 2.0
# A graph without a finished measured build takes the error factor of its closest measured
# relative (the Mountain Range template is the alpine chain without rivers and lakes).
FACTOR_STAND_IN = {"mountain": "alpine"}
# The 8K budget of plan section 9: 50 % of the 15 GB RAM of the dev machine.
BUDGET_8K_BYTES = 7.5e9


def read_json(path: Path):
    return json.loads(path.read_text()) if path.exists() else None


def machine() -> dict:
    mem_kib = int(next(line.split()[1] for line in Path("/proc/meminfo").read_text().splitlines()
                       if line.startswith("MemTotal")))
    cpu = next((line.split(":", 1)[1].strip() for line in
                Path("/proc/cpuinfo").read_text().splitlines() if line.startswith("model name")),
               "unknown")
    commit = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT,
                            capture_output=True, text=True, check=False).stdout.strip()
    return {
        "name": "devbox", "cpu": cpu, "cores": len(list(Path("/sys/devices/system/cpu")
                                                       .glob("cpu[0-9]*"))),
        "mem_gb": round(mem_kib * 1024 / 1e9, 1), "kernel": platform.release(),
        "gpu": "none (lavapipe software adapter only; no GPU speed figure is recorded)",
        "git_commit": commit, "date_utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "note": "a shared machine: up to three other agents built and tested at the same time; "
                "the load is recorded next to every number",
    }


def kernels() -> dict | None:
    rep = read_json(FINAL / "kernels" / "baseline.json")
    if rep is None:
        return None
    rows = []
    for k in rep["kernels"]:
        by_t = {t["threads"]: t for t in k["threads"]}
        rows.append({
            "name": k["name"], "class": k["class"],
            "ns_per_px": {t: by_t[t]["ns_per_px"] for t in by_t},
            "speedup": {t: by_t[t]["speedup_vs_1"] for t in by_t},
            "estimate_speedup_4_vs_1": k["estimate_speedup_4_vs_1"],
            "foreign_cores_max": max((by_t[t]["foreign_cores"] or 0) for t in by_t),
            "load_max": max((by_t[t]["load_1min"] or 0) for t in by_t),
        })
    return {"source": "kernels/baseline.json (terrane-bench)", "machine": rep["machine"],
            "kernels": rows}


def build_row(rec: dict) -> dict:
    """One measured build: time, memory, disk, load and both estimates."""
    est_before = (rec.get("plan") or {}).get("seconds", {}).get("total")
    est_after = (rec.get("plan_after") or {}).get("seconds", {}).get("total")
    wall = rec["wall_s"]
    done = rec["exit"] == 0
    return {
        "graph": rec["graph"], "res": rec["res"], "tile": rec["tile"],
        "threads": rec["threads"], "context_res": rec.get("context_res"),
        "budget": rec.get("budget"), "finished": done,
        "killed_for_memory": rec.get("killed_for_memory", False),
        "timed_out": rec.get("timed_out", False), "exit": rec["exit"],
        "wall_s": wall, "peak_rss_bytes": rec["peak_rss_bytes"],
        "max_disk_bytes": rec["max_disk_bytes"], "output_bytes": rec.get("output_bytes"),
        "estimate_before_s": est_before, "estimate_after_s": est_after,
        "estimate_peak_bytes": (rec.get("plan_after") or rec.get("plan") or {})
        .get("bytes", {}).get("peak"),
        "measured_over_estimate_before": wall / est_before if done and est_before else None,
        "measured_over_estimate_after": wall / est_after if done and est_after else None,
        "load_before": rec["load_before"], "load_max": rec["load_max"],
        "load_marked": rec["load_max"] > LOAD_MARK, "date_utc": rec["date_utc"],
    }


def builds() -> list[dict]:
    return [build_row(json.loads(f.read_text()))
            for f in sorted((RAW / "builds").glob("*.json"))]


def thread_scaling(rows: list[dict]) -> list[dict]:
    """Builds that ran the same graph and size at several thread counts."""
    groups: dict[tuple, dict] = {}
    for r in rows:
        if r["finished"] and r["budget"] is None:
            groups.setdefault((r["graph"], r["res"], r["tile"]), {})[r["threads"]] = r["wall_s"]
    out = []
    for (graph, res, tile), times in sorted(groups.items()):
        if len(times) > 1 and 1 in times:
            out.append({"graph": graph, "res": res, "tile": tile, "wall_s": times,
                        "speedup_vs_1": {t: times[1] / s for t, s in times.items()}})
    return out


def error_factor(rows: list[dict], graph: str) -> float | None:
    """Median measured / estimate (after the cost update) of a graph's 4-thread builds."""
    f = [r["measured_over_estimate_after"] for r in rows
         if r["graph"] == graph and r["threads"] == 4 and r["measured_over_estimate_after"]]
    return statistics.median(f) if f else None


def projections(rows: list[dict]) -> list[dict]:
    """64K and 256K: the plan's estimate with the measured costs, corrected by the graph's
    measured error factor. These are projections (estimates), not measurements."""
    out = []
    for f in sorted((RAW / "plans").glob("*.json")):
        rec = json.loads(f.read_text())
        plan = rec.get("plan_after") or rec.get("plan")
        if not plan:
            continue
        est = plan["seconds"]["total"]
        factor_from = rec["graph"]
        factor = error_factor(rows, factor_from)
        if factor is None and rec["graph"] in FACTOR_STAND_IN:
            factor_from = FACTOR_STAND_IN[rec["graph"]]
            factor = error_factor(rows, factor_from)
        out.append({
            "graph": rec["graph"], "res": rec["res"], "tile": rec["tile"],
            "threads": rec["threads"], "estimate_s": est,
            "error_factor_applied": factor, "error_factor_from": factor_from,
            "projected_s": est * factor if factor else None,
            "projected_hours": est * factor / 3600 if factor else None,
            "estimate_peak_bytes": plan["bytes"]["peak"],
            "estimate_disk_bytes": plan["bytes"]["disk"],
            "kind": "estimate (projection from measured ns/px; not a measurement)",
        })
    return out


def budget_check(rows: list[dict]) -> dict:
    """Plan section 9: the Mountain Range template reaches the 8K rung within 7.5 GB."""
    runs = [r for r in rows if r["graph"] == "mountain" and r["res"] == 8192]
    if not runs:
        return {"result": "not run"}
    r = runs[-1]
    passed = r["finished"] and r["peak_rss_bytes"] <= BUDGET_8K_BYTES
    return {
        "result": "passed" if passed else "failed", "budget_bytes": BUDGET_8K_BYTES,
        "peak_rss_bytes": r["peak_rss_bytes"], "wall_s": r["wall_s"],
        "finished": r["finished"], "killed_for_memory": r["killed_for_memory"],
        "timed_out": r["timed_out"], "load_max": r["load_max"], "budget_flag": r["budget"],
        "context_res": r["context_res"], "tile": r["tile"],
    }


def gate() -> dict | None:
    out = {}
    for name in ("unchanged", "slowed"):
        g = read_json(FINAL / "gate-check" / name / "gate.json")
        if g is not None:
            out[name] = {"passed": g["passed"],
                         "kernels": {k["name"]: k["slowdown"] for k in g["kernels"]}}
    return out or None


def main():
    rows = builds()
    doc = {
        "schema": 1, "package": "Q1b", "machine": machine(),
        "estimate_bound": ESTIMATE_BOUND, "load_mark": LOAD_MARK,
        "kernels": kernels(), "node_costs": "node-costs.json",
        "builds": rows, "thread_scaling_builds": thread_scaling(rows),
        "error_factor_after": {g: error_factor(rows, g) for g in sorted({r["graph"] for r in rows})},
        "projections": projections(rows), "budget_check_8k": budget_check(rows),
        "regression_gate": gate(),
    }
    (FINAL / "devbox.json").write_text(json.dumps(doc, indent=1) + "\n")
    print(f"wrote {FINAL / 'devbox.json'}")


if __name__ == "__main__":
    main()
