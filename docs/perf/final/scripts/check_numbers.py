"""Checks the numbers of `docs/perf/final/README.md` against the raw measurement files.

    python3 check_numbers.py        # exit 0: every checked number traces to raw/ or node-costs.json

Checked: each row of the build table (measured time, both estimates, measured / estimate, peak
RSS, highest load), the summary of the estimate error (range, median, count within the bound),
the range of measured / planned peak memory at 4K-16K, and the node cost corrections named in
the text. A number in the README that the raw files do not give makes the check fail, so a
re-measurement that changes a raw file also has to update the README.
"""

import json
import re
import statistics
import sys
from pathlib import Path

FINAL = Path(__file__).resolve().parents[1]
README = FINAL / "README.md"
GIB = 2**30
# The bound for the estimate that the README counts against (Q1b: a factor of 2 either way).
ESTIMATE_BOUND = 2.0
# Sizes of the peak-memory comparison in the README text ("at 4K-16K").
MEMORY_SIZES = (4096, 8192, 16384)


def raw_builds() -> list[dict]:
    return [json.loads(f.read_text()) for f in sorted((FINAL / "raw" / "builds").glob("*.json"))]


def total_s(plan: dict | None) -> float | None:
    return plan["seconds"]["total"] if plan else None


def fmt_s(v: float) -> str:
    """Seconds as the README writes them: one decimal below 1000 s, else whole seconds."""
    return f"{v:.1f} s" if v < 1000 else f"{v:.0f} s"


def table_rows(text: str) -> dict:
    """The build table, keyed by (graph, size, tile, threads)."""
    rows = {}
    for line in text.splitlines():
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) != 10 or not cells[2].isdigit():
            continue
        size = int(cells[1].split()[0])
        rows[(cells[0], size, int(cells[2]), int(cells[3]))] = cells
    return rows


def check_table(text: str, builds: list[dict], errors: list[str]) -> None:
    rows = table_rows(text)
    for b in builds:
        key = (b["graph"], b["res"], b["tile"], b["threads"])
        cells = rows.get(key)
        if cells is None:
            errors.append(f"build table has no row for {key}")
            continue
        _, _, _, _, measured, before, after, ratio, rss, load = cells
        rss_gib = f"{b['peak_rss_bytes'] / GIB:.2f} GiB"
        expect = {"peak RSS": (rss, rss_gib), "load": (load, f"{b['load_max']:.1f}"),
                  "estimate after": (after, fmt_s(total_s(b.get("plan_after"))))}
        if b["exit"] == 0:
            expect["measured"] = (measured, f"{b['wall_s']:.1f} s")
            expect["measured / after"] = (
                ratio, f"{b['wall_s'] / total_s(b['plan_after']):.2f}")
        else:
            expect["killed after"] = (measured, f"after {b['wall_s']:.0f} s")
        if before != "-":
            expect["estimate before"] = (before, fmt_s(total_s(b["plan"])))
        for what, (got, want) in expect.items():
            if want not in got:
                errors.append(f"{key} {what}: README '{got}', raw '{want}'")


def check_error_summary(text: str, builds: list[dict], errors: list[str]) -> None:
    ratios = [b["wall_s"] / total_s(b["plan_after"]) for b in builds if b["exit"] == 0]
    within = sum(1 / ESTIMATE_BOUND <= r <= ESTIMATE_BOUND for r in ratios)
    want = [f"{min(ratios):.2f}-{max(ratios):.1f}", f"median {statistics.median(ratios):.2f}",
            f"{within} of {len(ratios)} finished builds"]
    for w in want:
        if w not in text:
            errors.append(f"estimate error summary: README lacks '{w}'")


def check_memory_ratio(text: str, builds: list[dict], errors: list[str]) -> None:
    r = [b["peak_rss_bytes"] / b["plan_after"]["bytes"]["peak"]
         for b in builds if b["exit"] == 0 and b["res"] in MEMORY_SIZES]
    want = f"{min(r):.2f}x-{max(r):.1f}x the plan's peak"
    if want not in text:
        errors.append(f"memory: README lacks '{want}' (measured / planned peak at 4K-16K)")


def check_corrections(text: str, errors: list[str]) -> None:
    """Every 'Label a -> b' in the node cost section matches node-costs.json."""
    nodes = json.loads((FINAL / "node-costs.json").read_text())["nodes"]
    by_label = {}
    for type_id, n in nodes.items():
        for inst in n.get("instances", []):
            label = inst["label"]
            # A fixture may give a label to a node of another type; the type named like the
            # label wins (River Channel -> water.river_channel).
            named = type_id.endswith("." + label.lower().replace(" ", "_"))
            if named or label not in by_label:
                by_label[label] = (type_id, n)
    section = text.split("## Node costs", 1)[-1].split("## ", 1)[0]
    found = re.findall(r"([A-Z][a-z]+(?:\s[A-Z][a-z]+)?) (\d+) -> (\d+)", section.replace("\n", " "))
    if not found:
        errors.append("node costs: no 'Label a -> b' corrections found")
    for label, before, after in found:
        hit = by_label.get(label.strip())
        if hit is None:
            errors.append(f"node costs: no measured node labelled '{label}'")
            continue
        type_id, n = hit
        got = (n["declared_before"], n["declared_after"])
        if got != (float(before), float(after)):
            errors.append(f"node costs: README {label} {before} -> {after}, "
                          f"node-costs.json {type_id} {got[0]:g} -> {got[1]:g}")


def main() -> int:
    text = README.read_text()
    builds = raw_builds()
    errors: list[str] = []
    check_table(text, builds, errors)
    check_error_summary(text, builds, errors)
    check_memory_ratio(text, builds, errors)
    check_corrections(text, errors)
    for e in errors:
        print(f"MISMATCH {e}")
    print(f"{len(builds)} raw builds checked, {len(errors)} mismatches")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
