"""Tests of the Q2 checks on small synthetic RAW files.

    python3 -m unittest discover -s tools/scale -p 'test_*.py'
"""

import json
import tempfile
import unittest
from pathlib import Path

import numpy as np

import checks
import graphs
import verify

# A smooth synthetic terrain: heights in metres on a 512 x 512 grid with 64 px tiles.
SIZE, TILE = 512, 64
# Low-pass cut-off of the synthetic terrain (cycles per pixel) and its seed.
CUTOFF, SEED = 0.25, 7
# Injected seam height in metres: about 3 x the mean third difference of the synthetic terrain
# (34 m), the size the gate is meant to catch (see docs/verification.md section 2).
STEP_M = 100.0


def smooth_field(size: int = SIZE) -> np.ndarray:
    """Seeded white noise, low-passed in the frequency domain: stationary like terrain (a single
    sinusoid is not: its third difference depends on where a line cuts it)."""
    rng = np.random.default_rng(SEED)
    f = np.fft.fft2(rng.standard_normal((size, size)))
    k = np.fft.fftfreq(size)
    mask = (k[:, None] ** 2 + k[None, :] ** 2) < CUTOFF ** 2
    a = np.real(np.fft.ifft2(f * mask))
    return (1000.0 + 100.0 * a / a.std()).astype(np.float32)


def write_raw(folder: Path, name: str, a: np.ndarray, origin=(0, 0), px_m=1.0,
              fmt="r32", lo=0.0, hi=4096.0) -> Path:
    path = folder / name
    if fmt == "r32":
        a.astype("<f4").tofile(path)
    else:
        q = np.round((a.astype(np.float64) - lo) / (hi - lo) * checks.R16_MAX)
        q.astype("<u2").tofile(path)
    side = {"format": fmt, "width": a.shape[1], "height": a.shape[0], "byte_order": "little",
            "row_order": "north_first", "min": lo, "max": hi, "px_m": px_m,
            "origin_px": list(origin)}
    Path(f"{path}.json").write_text(json.dumps(side))
    return path


class SeamTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_smooth_field_passes(self):
        raw = write_raw(self.dir, "a.r32", smooth_field())
        s = checks.seam_stats(raw, TILE)
        self.assertTrue(s["pass"], s)
        self.assertEqual(s["non_finite"], 0)

    def test_step_on_tile_columns_fails(self):
        a = smooth_field()
        a[:, TILE:2 * TILE] += STEP_M
        s = checks.seam_stats(write_raw(self.dir, "a.r32", a), TILE)
        self.assertFalse(s["pass"], s)

    def test_step_on_tile_rows_counted_from_the_south_fails(self):
        a = smooth_field()
        # North-first rows: the southmost tile row is the last TILE rows.
        a[SIZE - TILE:, :] += STEP_M
        s = checks.seam_stats(write_raw(self.dir, "a.r32", a), TILE)
        self.assertFalse(s["pass"], s)

    def test_selftest_fails_the_gate_and_removes_its_file(self):
        raw = write_raw(self.dir, "a.r32", smooth_field())
        t = checks.selftest_seam_metric(raw, TILE, 3.0, self.dir)
        self.assertFalse(t["pass"], t)
        self.assertFalse((self.dir / "seam-selftest.r32").exists())

    def test_non_finite_fails(self):
        a = smooth_field()
        a[10, 10] = np.nan
        self.assertFalse(checks.seam_stats(write_raw(self.dir, "a.r32", a), TILE)["pass"])

    def test_line_positions_skip_lines_without_both_neighbours(self):
        self.assertEqual(list(checks._line_positions(8, 4, False, 0)), [3])
        self.assertEqual(list(checks._line_positions(8, 4, True, 0)), [3])


class ValueTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_window_equal_and_different(self):
        a = smooth_field()
        big = write_raw(self.dir, "big.r32", a)
        # The window's south-west pixel is (32, 16); north-first rows SIZE-16-64 .. SIZE-16.
        win = a[SIZE - 16 - 64:SIZE - 16, 32:96].copy()
        same = write_raw(self.dir, "w.r32", win, origin=(32, 16))
        self.assertTrue(checks.window_diff(big, same)["bit_equal"])
        win[0, 0] += 1.0
        diff = checks.window_diff(big, write_raw(self.dir, "w2.r32", win, origin=(32, 16)))
        self.assertEqual(diff["differing_px"], 1)
        self.assertAlmostEqual(diff["max_abs"], 1.0, places=3)

    def test_window_outside_is_refused(self):
        big = write_raw(self.dir, "big.r32", smooth_field())
        win = write_raw(self.dir, "w.r32", smooth_field(64), origin=(SIZE - 32, 0))
        with self.assertRaises(ValueError):
            checks.window_diff(big, win)

    def test_value_stats_and_r16_view(self):
        a = smooth_field()
        v32 = checks.value_stats(write_raw(self.dir, "a.r32", a))
        v16 = checks.value_stats(write_raw(self.dir, "a.r16", a, fmt="r16"))
        self.assertEqual(v32["non_finite"], 0)
        quantum = 4096.0 / checks.R16_MAX
        self.assertLess(abs(v32["min"] - v16["min"]), quantum)
        self.assertLess(abs(v32["max"] - v16["max"]), quantum)

    def test_coarse_diff_of_a_constant_is_zero(self):
        fine = write_raw(self.dir, "f.r32", np.full((64, 64), 500.0, np.float32), px_m=0.25)
        coarse = write_raw(self.dir, "c.r32", np.full((32, 32), 500.0, np.float32), px_m=1.0)
        d = checks.coarse_diff(fine, coarse)
        self.assertEqual(d["factor"], 4)
        self.assertEqual(d["max_abs"], 0.0)


class CampaignTests(unittest.TestCase):
    def test_region_and_block_arithmetic(self):
        self.assertEqual(verify.region_m(16384, 0, 0, 16384, 16384), ((0.0, 0.0), (16384.0, 16384.0)))
        far = verify.block_origins(4096)["far"]
        self.assertEqual(far, (verify.RES_256K - 4096,) * 2)
        (_, _), (x1, y1) = verify.region_m(verify.RES_256K, *far, 4096, 4096)
        self.assertEqual((x1, y1), (verify.WORLD_M, verify.WORLD_M))

    def test_graphs_have_one_raw_output(self):
        with tempfile.TemporaryDirectory() as d:
            for name in graphs.GRAPHS:
                doc = json.loads(graphs.project(name, Path(d)).read_text())
                outs = [n for n in doc["graph"]["nodes"] if n["type"] == "basic.output"]
                self.assertEqual(len(outs), 1, name)
                self.assertEqual(outs[0]["params"]["format"]["v"], "raw", name)


if __name__ == "__main__":
    unittest.main()
