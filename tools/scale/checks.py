"""Q2: value checks on RAW build outputs (seams, tiled = direct, precision, manifests).

Every function streams the RAW file (`r32`, or `r16` for the 64K run) in bands of rows through a
read-only memory map, so a 32K f32 file (4 GiB) is checked in a few hundred MiB of memory.

Layout facts the checks rely on (plan 2.5 "Tile store", `crates/terrane-core/src/build/plan.rs`
`store_tiles`, `crates/terrane-core/src/io/raw.rs` `RawSidecar`):
- RAW rows are stored north first; tiles are cut from the south-west corner of the build region,
  so a tile border lies between rows `y` and `y + 1` (north-first indices) when
  `(height - 1 - y) % tile == 0` and `y + 1 < height`, i.e. counting rows from the south.
- The sidecar's `origin_px` is the world pixel index of the south-west pixel.

The seam metric is the one of `crates/terrane-testkit/src/seams.rs` (`seam_stats`): the mean jump
between 4-neighbours across tile borders against the mean jump inside tiles; 1 means seamless.
"""

import hashlib
import json
from pathlib import Path

import numpy as np

# Pixels per band when a RAW file is streamed (64 Mi pixels = 512 MiB as f64; a band of a 32K
# file is 2048 rows, of a 64K file 1024 rows).
BAND_PX = 64 << 20


def band_rows(width: int) -> int:
    """Rows per streamed band for a file `width` pixels wide."""
    return max(16, BAND_PX // max(width, 1))
# Seam gate (see `seam_stats`): the mean step across real tile borders may exceed the mean step
# across control lines (the same layout shifted by half a tile, where no border exists) by at
# most 10 %, or by at most SEAM_Z_MAX standard errors of the difference. The second bound is
# for small builds: a 2 x 2 tile block has one border line each way (8190 pairs), and a
# bit-equal tiled result of the erosion graph measured a ratio of 1.10 there. Pairs along one
# line are correlated, so the standard error assumes more independent samples than there are:
# the z bound is a heuristic, not a significance test. The self-test `selftest_seam_metric`
# shows which step size the gate catches; the proof of "no seam" is the window comparison.
SEAM_CONTROL_FACTOR = 1.1
SEAM_Z_MAX = 4.0
# Rule 3 of the node contract (plan 2.3): Halo, Pull and Global tile phase may differ by at most
# 1e-5 of the value range between tiled and direct results (Pointwise: bit-exact).
RULE3_REL_TOL = 1e-5
# Chunk size for hashing a file (bytes).
HASH_CHUNK = 64 << 20


def sidecar(raw: Path) -> dict:
    """The JSON sidecar of a RAW file (`<file>.json`)."""
    return json.loads(Path(f"{raw}.json").read_text())


# Largest sample of an `r16` file (the sidecar's `max` is the height of this sample).
R16_MAX = 65535.0


class RawView:
    """A read-only (height, width) view of an `r32` or `r16` file; indexing returns metres as
    f64 (`r16`: `min + q / 65535 x (max - min)`, the sidecar's mapping)."""

    def __init__(self, raw: Path):
        meta = sidecar(raw)
        if meta["byte_order"] != "little" or meta["format"] not in ("r32", "r16"):
            raise ValueError(f"{raw}: expected little-endian r32 or r16, got {meta['format']}")
        dtype = "<f4" if meta["format"] == "r32" else "<u2"
        self.raw = np.memmap(raw, dtype=dtype, mode="r", shape=(meta["height"], meta["width"]))
        self.shape = self.raw.shape
        self.is_r16 = meta["format"] == "r16"
        self.lo, self.scale = meta["min"], (meta["max"] - meta["min"]) / R16_MAX

    def __getitem__(self, key) -> np.ndarray:
        v = np.asarray(self.raw[key], dtype=np.float64)
        return self.lo + v * self.scale if self.is_r16 else v


def open_raw(raw: Path) -> RawView:
    """A read-only view of a RAW output (see `RawView`)."""
    return RawView(raw)


def file_blake2(path: Path) -> str:
    """blake2b of a file (identity check of two outputs; the manifest has blake3)."""
    h = hashlib.blake2b(digest_size=32)
    with open(path, "rb") as f:
        while chunk := f.read(HASH_CHUNK):
            h.update(chunk)
    return h.hexdigest()


def _border_after(n: int, tile: int, from_south: bool, shift: int) -> np.ndarray:
    """Bool per neighbour pair (i, i + 1) of `n` samples: True when a tile border lies between.

    Columns count from the west; rows (north first) count from the south when `from_south`.
    `shift` moves the layout (0 for the real tiles, `tile // 2` for the control lines).
    """
    i = np.arange(n - 1)
    pos = (n - 1 - i) if from_south else (i + 1)
    return ((pos + shift) % tile) == 0


def seam_stats(raw: Path, tile: int) -> dict:
    """Seam statistics of a RAW output for a tile layout of `tile` pixels.

    Two numbers per line set (real tile borders, and control lines shifted by half a tile):
    - `jump`: the mean absolute difference of the two pixels on either side of a line (the
      metric of `terrane-testkit` `seam_stats`; it follows the terrain along the line).
    - `step`: the mean of |d0 - (d-1 + d+1) / 2|, where d0 is the signed difference across the
      line and d-1, d+1 the differences one pixel before and after it. Smooth terrain cancels
      (a third difference); a seam adds its full height. This is the gated number.
    The test passes when no value is non-finite and `step_ratio` (real / control) is at most
    `SEAM_CONTROL_FACTOR` or `step_z` (the excess in standard errors) at most `SEAM_Z_MAX`.
    """
    real = _line_stats(raw, tile, 0)
    control = _line_stats(raw, tile, tile // 2)
    ratio = real["mean_step"] / control["mean_step"] if control["mean_step"] > 0 else (
        1.0 if real["mean_step"] == 0 else float("inf"))
    se = (real["se_step"] ** 2 + control["se_step"] ** 2) ** 0.5
    excess = real["mean_step"] - control["mean_step"]
    z = excess / se if se > 0 else (0.0 if excess <= 0 else float("inf"))
    return {"tile": tile, "lines": real, "control": control, "step_ratio": ratio, "step_z": z,
            "jump_ratio_vs_control": (real["mean_jump"] / control["mean_jump"]
                                      if control["mean_jump"] > 0 else 0.0),
            "non_finite": real["non_finite"],
            "pass": real["non_finite"] == 0 and (ratio <= SEAM_CONTROL_FACTOR or z <= SEAM_Z_MAX)}


def _line_positions(n: int, tile: int, from_south: bool, shift: int) -> np.ndarray:
    """Indices i (north first / west first) with a line between samples i and i + 1, keeping
    only lines with a neighbour pair on both sides (1 <= i <= n - 3)."""
    i = np.arange(1, n - 2)
    pos = (n - 1 - i) if from_south else (i + 1)
    return i[((pos + shift) % tile) == 0]


class _LineAcc:
    """Running sums of jumps and steps across lines."""

    def __init__(self):
        self.pairs, self.jump, self.step, self.step_sq, self.max_step = 0, 0.0, 0.0, 0.0, 0.0

    def add(self, before: np.ndarray, at: np.ndarray, after: np.ndarray) -> None:
        """`at` = signed differences across the lines, `before`/`after` one pixel aside."""
        if at.size == 0:
            return
        step = np.abs(at - 0.5 * (before + after))
        self.pairs += int(at.size)
        self.jump += float(np.abs(at).sum())
        self.step += float(step.sum())
        self.step_sq += float((step * step).sum())
        self.max_step = max(self.max_step, float(step.max()))


def _line_stats(raw: Path, tile: int, shift: int) -> dict:
    """Jumps and steps across the lines of a tile layout shifted by `shift` pixels."""
    a = open_raw(raw)
    h, w = a.shape
    cols = _line_positions(w, tile, from_south=False, shift=shift)
    rows = _line_positions(h, tile, from_south=True, shift=shift)
    acc, non_finite = _LineAcc(), 0
    rows_per_band = band_rows(w)
    for y0 in range(0, h, rows_per_band):
        band = a[y0:min(h, y0 + rows_per_band)]
        non_finite += int((~np.isfinite(band)).sum())
        if cols.size:
            acc.add(band[:, cols] - band[:, cols - 1], band[:, cols + 1] - band[:, cols],
                    band[:, cols + 2] - band[:, cols + 1])
    for r in rows:
        y = a[r - 1:r + 3]
        acc.add(y[1] - y[0], y[2] - y[1], y[3] - y[2])
    n = max(acc.pairs, 1)
    mean = acc.step / n
    var = max(acc.step_sq / n - mean * mean, 0.0)
    return {"pairs": acc.pairs, "mean_jump": acc.jump / n, "mean_step": mean,
            "se_step": (var / n) ** 0.5,
            "max_step": acc.max_step, "non_finite": non_finite}


def selftest_seam_metric(raw: Path, tile: int, step_rel: float, work: Path) -> dict:
    """Adds a step of `step_rel` x the control lines' mean step to every tile at an odd tile
    column of a copy of `raw` and returns its seam statistics (the gate must then fail)."""
    src = open_raw(raw)
    if src.is_r16:
        raise ValueError("the seam self-test needs an r32 file")
    h, w = src.shape
    dst = work / "seam-selftest.r32"
    copy = np.memmap(dst, dtype="<f4", mode="w+", shape=(h, w))
    copy[:] = src.raw[:]
    step = step_rel * _line_stats(raw, tile, tile // 2)["mean_step"]
    for x0 in range(tile, w, 2 * tile):
        copy[:, x0:x0 + tile] += np.float32(step)
    copy.flush()
    Path(f"{dst}.json").write_text(Path(f"{raw}.json").read_text())
    result = seam_stats(dst, tile)
    dst.unlink()
    Path(f"{dst}.json").unlink()
    return {"step_m": step, "step_rel": step_rel, **result}


def value_stats(raw: Path) -> dict:
    """Range, finiteness and banding numbers of a RAW output (precision check).

    `zero_jump_fraction` is the share of east-west neighbours with exactly equal values: f32
    world positions near the far corner of a 256K grid would show as many equal neighbours
    (banding, plan 2.2), so it is compared between the origin and the far corner.
    """
    a = open_raw(raw)
    h, _ = a.shape
    lo, hi, non_finite, zero, pairs = np.inf, -np.inf, 0, 0, 0
    distinct_rows = []
    rows_per_band = band_rows(a.shape[1])
    for y0 in range(0, h, rows_per_band):
        band = a[y0:y0 + rows_per_band]
        finite = np.isfinite(band)
        non_finite += int((~finite).sum())
        if finite.any():
            lo, hi = min(lo, float(band[finite].min())), max(hi, float(band[finite].max()))
        dx = np.diff(band, axis=1)
        zero += int((dx == 0).sum())
        pairs += int(dx.size)
        distinct_rows.append(len(np.unique(band[0])) / band.shape[1])
    return {
        "min": lo, "max": hi, "non_finite": non_finite,
        "zero_jump_fraction": zero / pairs if pairs else 0.0,
        "distinct_per_row": float(np.mean(distinct_rows)),
    }


def window_diff(big: Path, window: Path) -> dict:
    """Compares a window build with the same pixels of a larger build (both RAW r32 on one grid).

    The window must lie inside `big`; the placement comes from the sidecars' `origin_px`.
    """
    mb, mw = sidecar(big), sidecar(window)
    if abs(mb["px_m"] - mw["px_m"]) > 1e-12:
        raise ValueError("window and build are on different grids")
    a, b = open_raw(big), open_raw(window)
    hb, wb = a.shape
    hw, ww = b.shape
    ox = mw["origin_px"][0] - mb["origin_px"][0]
    oy_south = mw["origin_px"][1] - mb["origin_px"][1]
    # North-first row of the window's top row inside the big array.
    top = hb - (oy_south + hw)
    if ox < 0 or oy_south < 0 or ox + ww > wb or top < 0:
        raise ValueError("window is not inside the build")
    max_abs, differing, sq = 0.0, 0, 0.0
    rows_per_band = band_rows(ww)
    for y0 in range(0, hw, rows_per_band):
        y1 = min(hw, y0 + rows_per_band)
        d = np.abs(a[top + y0:top + y1, ox:ox + ww] - b[y0:y1])
        max_abs = max(max_abs, float(np.nanmax(d)) if d.size else 0.0)
        differing += int((d != 0).sum())
        sq += float((d * d).sum())
    lo, hi = mb["min"], mb["max"]
    span = hi - lo if hi > lo else 1.0
    rel = max_abs / span
    rms = (sq / (hw * ww)) ** 0.5
    return {"window_origin_px": mw["origin_px"], "window_px": [ww, hw],
            "max_abs": max_abs, "max_rel_range": rel, "rms": rms, "rms_rel_range": rms / span,
            "differing_px": differing,
            "bit_equal": differing == 0, "within_rule3": rel <= RULE3_REL_TOL}


def coarse_diff(fine: Path, coarse: Path) -> dict:
    """A fine build box-filtered onto a coarser build's grid, against the coarser build.

    Used for refine levels: a 256K block reduced to 16K pixels against the same pixels of a 16K
    build shows whether the refine levels keep the structure solved at S.
    """
    mf, mc = sidecar(fine), sidecar(coarse)
    factor = int(round(mc["px_m"] / mf["px_m"]))
    f = open_raw(fine)[:, :]
    hf, wf = f.shape
    if hf % factor or wf % factor:
        raise ValueError("fine build is not a whole number of coarse pixels")
    down = f.reshape(hf // factor, factor, wf // factor, factor).mean(axis=(1, 3))
    c = open_raw(coarse)
    hc, _ = c.shape
    ox = mf["origin_px"][0] // factor - mc["origin_px"][0]
    oy = mf["origin_px"][1] // factor - mc["origin_px"][1]
    top = hc - (oy + down.shape[0])
    ref = c[top:top + down.shape[0], ox:ox + down.shape[1]]
    d = down - ref
    span = float(ref.max() - ref.min()) or 1.0
    return {"factor": factor, "max_abs": float(np.abs(d).max()),
            "rms": float(np.sqrt(np.mean(d * d))), "rms_rel_local_range": float(np.sqrt(np.mean(d * d))) / span,
            "local_range": span}


def manifest_summary(out_dir: Path) -> dict:
    """`complete`, tile count and output files of a build's `manifest.json`."""
    m = json.loads((out_dir / "manifest.json").read_text())
    build = m.get("info", {}).get("build", {})
    gpu = m.get("info", {}).get("gpu", {})
    return {"complete": bool(m.get("complete")), "tiles": build.get("tiles"),
            "region": build.get("region"), "files": [f.get("path") for f in m.get("files", [])],
            "backends": gpu.get("backends"), "fallbacks": gpu.get("fallbacks"),
            "devices": gpu.get("devices")}
