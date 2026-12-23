"""Q2: the scale verification campaign (plan 2.5 "What will and will not be proved", plan.json Q2).

    python3 tools/scale/verify.py list               # the runs and what each proves
    python3 tools/scale/verify.py light-16k          # one run (results/light-16k.json)
    python3 tools/scale/verify.py all                # every run except the optional ones
    python3 tools/scale/verify.py summary            # markdown table rows of the stored results

Every build goes through `run.build` (shared lock, RSS and disk watchdog). Outputs are RAW f32
(u16 for light-64k), written
to `target/q2-work/<run>/` and deleted after the checks (only the JSON results are kept, in
`tools/scale/results/`). Build first:

    tools/agent-env.sh Q2 headless -- cargo build --release -j 2 -p terrane-cli \\
        --no-default-features --bin terrane
    tools/agent-env.sh Q2 gpu -- cargo build --release -j 2 -p terrane-cli --bin terrane

The world of every graph is the fixtures' 16384 m square, so a 256K pixel is 6.25 cm.
"""

import json
import shutil
import sys
import time
from pathlib import Path

import checks
import graphs
import run

HERE = Path(__file__).resolve().parent
RESULTS = HERE / "results"
WORK = run.ROOT / "target" / "q2-work"
WORLD_M = 16384.0
TILE = 2048
# Window builds use one tile of this size, so the window is one direct request per block
# (BLOCK_PX of the build planner is 4096): the reference for "tiled = direct".
WINDOW_TILE = 4096
RES_256K = 262_144
# Engine memory budget of the large builds (the default is half the RAM; Q1b's light 16K build
# with the default reached 10.7 GiB resident).
MEM_BUDGET = "4G"
# Share of tiles after which the resume tests send SIGINT.
CANCEL_SHARE = 0.5
# Seam self-test: a step of this many control-line mean steps must fail the gate.
SELFTEST_STEP_REL = 1.0
LAVAPIPE_ICD = "/usr/share/vulkan/icd.d/lvp_icd.json"
# GPU against CPU at the end of the noise -> blur -> thermal chain: the loosest kernel tolerance
# of the chain, Thermal Erosion's `THERMAL_TOL` (crates/terrane-gpu-kernels/src/thermal.rs; plan
# 2.10 "Jacobi iterations"), as shares of the world height range.
GPU_CHAIN_MAX_REL = 1e-3
GPU_CHAIN_RMS_REL = 1e-4


def region_m(res: int, x0: int, y0: int, w: int, h: int) -> tuple:
    """World rectangle (metres) of a pixel block at `res` (origin in the south-west)."""
    px = WORLD_M / res
    return ((x0 * px, y0 * px), ((x0 + w) * px, (y0 + h) * px))


def out_dir(name: str) -> Path:
    """The output folder of a build of the campaign."""
    return WORK / name


def height_file(out: Path) -> Path:
    """The RAW height file of a build folder (`height.r32`, or `height.r16` for u16 graphs)."""
    r32 = out / "height.r32"
    return r32 if r32.exists() else out / "height.r16"


def clean(path: Path) -> None:
    """Deletes a build folder and its profile file (outputs are not kept)."""
    shutil.rmtree(path, ignore_errors=True)
    for p in path.parent.glob(f"{path.name}.profile.json"):
        p.unlink()


def build_and_check(project: Path, name: str, res: int, tile: int = TILE, *, region=None,
                    tile_check=True, **kw) -> dict:
    """One build plus manifest, value and seam checks of its RAW output."""
    out = out_dir(name)
    clean(out)
    rec = run.build(run.build_command(project, out, res, tile, region=region,
                                      mem_budget=MEM_BUDGET, **kw), out)
    rec["name"] = name
    if rec["exit"] != 0:
        return rec
    raw = height_file(out)
    rec["manifest"] = checks.manifest_summary(out)
    rec["values"] = checks.value_stats(raw)
    if tile_check:
        rec["seams"] = checks.seam_stats(raw, tile)
    rec["raw_blake2"] = checks.file_blake2(raw)
    return rec


def windows(project: Path, big: Path, res: int, corners: list, prefix: str, **kw) -> list:
    """Direct window builds centred on tile corners of `big`, compared value by value."""
    rows = []
    for cx, cy in corners:
        x0, y0 = cx - WINDOW_TILE // 2, cy - WINDOW_TILE // 2
        name = f"{prefix}-win-{cx}-{cy}"
        out = out_dir(name)
        clean(out)
        rec = run.build(run.build_command(
            project, out, res, WINDOW_TILE, mem_budget=MEM_BUDGET,
            region=region_m(res, x0, y0, WINDOW_TILE, WINDOW_TILE), **kw), out)
        row = {"centre_px": [cx, cy], "exit": rec["exit"], "wall_s": rec["wall_s"],
               "peak_rss_gib": rec["peak_rss_gib"]}
        if rec["exit"] == 0:
            row["manifest_complete"] = checks.manifest_summary(out)["complete"]
            row.update(checks.window_diff(height_file(big), height_file(out)))
        rows.append(row)
        clean(out)
    return rows


def resume_test(project: Path, name: str, res: int, reference_blake2: str, **kw) -> dict:
    """SIGINT after half the tiles, then `--resume`; the output must equal an uninterrupted
    build bit for bit."""
    out = out_dir(name)
    clean(out)
    first = run.build(run.build_command(project, out, res, TILE, mem_budget=MEM_BUDGET, **kw),
                      out, cancel_after_share=CANCEL_SHARE)
    second = run.build(run.build_command(project, out, res, TILE, mem_budget=MEM_BUDGET,
                                         resume=True, **kw), out)
    rec = {"name": name, "cancel": _brief(first), "resume": _brief(second)}
    if second["exit"] == 0:
        rec["manifest"] = checks.manifest_summary(out)
        rec["raw_blake2"] = checks.file_blake2(height_file(out))
        rec["bit_equal_to_uninterrupted"] = rec["raw_blake2"] == reference_blake2
    clean(out)
    return rec


def _brief(r: dict) -> dict:
    """The few numbers of a build record kept for reference and resume builds."""
    d = r.get("done") or {}
    return {"exit": r["exit"], "wall_s": r["wall_s"], "peak_rss_gib": r["peak_rss_gib"],
            "cancelled_after_tiles": r["cancelled_after_tiles"],
            "tiles_written": d.get("tiles_written"), "tiles_skipped": d.get("tiles_skipped"),
            "tiles_total": d.get("tiles_total"), "outcome": d.get("outcome")}


def seam_selftest(raw: Path, tile: int) -> dict:
    """The seam gate on an output with an injected step (must fail)."""
    t = checks.selftest_seam_metric(raw, tile, SELFTEST_STEP_REL, raw.parent)
    return {"step_m": t["step_m"], "step_ratio": t["step_ratio"], "gate_failed": not t["pass"]}


# ---- the runs ----------------------------------------------------------------------------


def run_full(graph: str, res: int, corners: list, resume: bool, selftest: bool) -> dict:
    """A full tiled build of the whole world, windows at tile corners, optional resume."""
    project = graphs.project(graph, WORK)
    name = f"{graph}-{res // 1024}k"
    rec = build_and_check(project, name, res)
    if rec["exit"] == 0:
        big = out_dir(name)
        rec["windows"] = windows(project, big, res, corners, name)
        if selftest:
            rec["seam_selftest"] = seam_selftest(height_file(big), TILE)
        if resume:
            rec["resume_test"] = resume_test(project, f"{name}-resume", res, rec["raw_blake2"])
    clean(out_dir(name))
    return rec


def light_16k() -> dict:
    return run_full("light", 16384, [(2048, 2048), (8192, 8192), (14336, 14336)], True, True)


def light_32k() -> dict:
    return run_full("light", 32768, [(2048, 2048), (16384, 16384), (30720, 30720)], False, False)


def erosion_16k() -> dict:
    return run_full("erosion", 16384, [(8192, 8192), (14336, 2048)], True, False)


def erosion_32k() -> dict:
    return run_full("erosion", 32768, [(16384, 16384)], False, False)


def light_64k() -> dict:
    """Optional: the whole world at 64K to RAW u16 (8 GiB; f32 would be 16 GiB)."""
    return run_full("light_u16", 65536, [(32768, 32768)], False, False)


def block_origins(block: int) -> dict:
    """Sparse 256K blocks: origin, centre and far corner (plan 2.5)."""
    return {"origin": (0, 0), "centre": (RES_256K // 2 - block // 2,) * 2,
            "far": (RES_256K - block,) * 2}


def sparse_256k(graph: str, coarse_res=None) -> dict:
    """2 x 2 tile blocks at 256K, each against a direct build of the same block; for the
    erosion graph also against a coarser full build (refine levels keep the structure)."""
    project = graphs.project(graph, WORK)
    block = 2 * TILE
    rec = {"name": f"{graph}-256k-blocks", "blocks": {}}
    coarse = None
    if coarse_res:
        coarse = build_and_check(project, f"{graph}-{coarse_res}-ref", coarse_res, tile_check=False)
        rec["coarse_reference"] = _brief(coarse) | {"res": coarse_res}
    for where, (x0, y0) in block_origins(block).items():
        name = f"{graph}-256k-{where}"
        reg = region_m(RES_256K, x0, y0, block, block)
        b = build_and_check(project, name, RES_256K, region=reg)
        if b["exit"] == 0:
            raw = height_file(out_dir(name))
            b["windows"] = windows(project, out_dir(name), RES_256K, [(x0 + TILE, y0 + TILE)], name)
            if coarse is not None and coarse["exit"] == 0:
                b["coarse_diff"] = checks.coarse_diff(
                    raw, height_file(out_dir(f"{graph}-{coarse_res}-ref")))
        rec["blocks"][where] = b
        clean(out_dir(name))
    if coarse_res:
        clean(out_dir(f"{graph}-{coarse_res}-ref"))
    return rec


def light_256k_blocks() -> dict:
    return sparse_256k("light", coarse_res=16384)


def erosion_256k_blocks() -> dict:
    return sparse_256k("erosion", coarse_res=16384)


def light_256k_row() -> dict:
    """One full 256K tile row (262144 x 2048 px) of the light graph at the south edge."""
    project = graphs.project("light", WORK)
    name = "light-256k-row"
    rec = build_and_check(project, name, RES_256K, region=region_m(RES_256K, 0, 0, RES_256K, TILE))
    if rec["exit"] == 0:
        # Windows of one tile row high are not possible with square window tiles, so the
        # window is a 4096 x 4096 direct build whose south half overlaps the row.
        rec["windows"] = _row_windows(project, out_dir(name))
    clean(out_dir(name))
    return rec


def _row_windows(project: Path, row: Path) -> list:
    rows = []
    for cx in (TILE, RES_256K // 2, RES_256K - TILE):
        name = f"light-256k-row-win-{cx}"
        out = out_dir(name)
        clean(out)
        reg = region_m(RES_256K, cx - TILE, 0, WINDOW_TILE, TILE)
        r = run.build(run.build_command(project, out, RES_256K, WINDOW_TILE, region=reg,
                                        mem_budget=MEM_BUDGET), out)
        item = {"centre_px": [cx, 0], "exit": r["exit"], "wall_s": r["wall_s"]}
        if r["exit"] == 0:
            item.update(checks.window_diff(height_file(row), height_file(out)))
        rows.append(item)
        clean(out)
    return rows


def gpu_8k() -> dict:
    """8K tiled build of noise -> blur -> thermal on the CPU and with the GPU path forced on
    lavapipe in strict mode; difference, seams and the backends the manifest records."""
    project = graphs.project("gpu", WORK)
    env = {"TERRANE_GPU_STRICT": "1", "VK_ICD_FILENAMES": LAVAPIPE_ICD, "LP_NUM_THREADS": "2"}
    rec = {"name": "gpu-8k"}
    for backend in ("cpu", "gpu"):
        name = f"gpu-8k-{backend}"
        out = out_dir(name)
        clean(out)
        r = run.build(run.build_command(project, out, 8192, TILE, mem_budget=MEM_BUDGET,
                                        compute=backend, gpu=True), out, env=env)
        if r["exit"] == 0:
            raw = height_file(out)
            r["manifest"] = checks.manifest_summary(out)
            r["values"] = checks.value_stats(raw)
            r["seams"] = checks.seam_stats(raw, TILE)
        rec[backend] = r
    if rec["cpu"]["exit"] == 0 and rec["gpu"]["exit"] == 0:
        d = checks.window_diff(height_file(out_dir("gpu-8k-cpu")),
                               height_file(out_dir("gpu-8k-gpu")))
        d["within_chain_tol"] = (d["max_rel_range"] <= GPU_CHAIN_MAX_REL
                                 and d["rms_rel_range"] <= GPU_CHAIN_RMS_REL)
        rec["gpu_vs_cpu"] = d
    for backend in ("cpu", "gpu"):
        clean(out_dir(f"gpu-8k-{backend}"))
    return rec


RUNS = {
    "light-16k": (light_16k, "full 16K tiled, 3 direct windows on tile corners, resume, seam self-test"),
    "light-32k": (light_32k, "full 32K tiled, 3 direct windows on tile corners"),
    "erosion-16k": (erosion_16k, "erosion graph (S 1024, refine levels) full 16K, windows, resume"),
    "light-256k-blocks": (light_256k_blocks, "2x2 tile blocks at 256K: origin, centre, far corner + 16K reference"),
    "erosion-256k-blocks": (erosion_256k_blocks, "erosion 2x2 tile blocks at 256K (refine levels) + 16K reference"),
    "light-256k-row": (light_256k_row, "one full 256K tile row of the light graph"),
    "gpu-8k": (gpu_8k, "8K tiled noise/blur/thermal, GPU forced on lavapipe (strict) vs CPU"),
}
OPTIONAL = {
    "erosion-32k": (erosion_32k, "erosion graph full 32K tiled"),
    "light-64k": (light_64k, "optional overnight 64K of the light graph"),
}


def _build_row(label: str, b: dict) -> str:
    """One markdown table row of a build record: time, memory, disk, manifest and checks."""
    if b.get("exit") != 0:
        return f"| {label} | exit {b.get('exit')} | | | | | | |"
    region = b["manifest"]["region"]
    seams = b.get("seams", {})
    wins = b.get("windows", [])
    eq = sum(1 for w in wins if w.get("bit_equal"))
    return (f"| {label} | {region['w']} x {region['h']} | {b['manifest']['tiles']} "
            f"| {b['wall_s']:.0f} s | {b['peak_rss_gib']:.2f} GiB "
            f"| {b['max_disk_bytes'] / 1e9:.2f} GB | {b['manifest']['complete']} "
            f"| {seams.get('step_ratio', float('nan')):.3f} ({'pass' if seams.get('pass') else 'FAIL'}) "
            f"| {eq} of {len(wins)} bit-equal |")


def summary_rows(rec: dict) -> list[str]:
    """Markdown rows of one stored result (the tables of docs/verification.md)."""
    if "blocks" in rec:
        return [_build_row(f"{rec['name']} {k}", b) for k, b in rec["blocks"].items()]
    if rec.get("name") == "gpu-8k":
        return [_build_row(f"gpu-8k {k}", rec[k]) for k in ("cpu", "gpu") if k in rec]
    return [_build_row(rec.get("name", "?"), rec)]


def run_named(name: str) -> dict:
    fn = {**RUNS, **OPTIONAL}[name][0]
    t0 = time.time()
    rec = fn()
    rec["campaign_wall_s"] = round(time.time() - t0, 1)
    rec["date_utc"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    RESULTS.mkdir(exist_ok=True)
    (RESULTS / f"{name}.json").write_text(json.dumps(rec, indent=1, default=str))
    return rec


def main(argv: list[str]) -> int:
    if not argv or argv[0] == "list":
        for k, (_, what) in {**RUNS, **OPTIONAL}.items():
            print(f"{k:22} {what}{' (optional)' if k in OPTIONAL else ''}")
        return 0
    if argv[0] == "summary":
        for p in sorted(RESULTS.glob("*.json")):
            for line in summary_rows(json.loads(p.read_text())):
                print(line)
        return 0
    names = list(RUNS) if argv[0] == "all" else argv
    for n in names:
        print(f"== {n}", flush=True)
        rec = run_named(n)
        print(json.dumps(rec, default=str)[:2000], flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
