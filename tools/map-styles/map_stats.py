#!/usr/bin/env python3
"""Colour statistics of a finished top-down map picture, for the map styles work.

The same image-only measures run on a reference picture and on our render, so the Match
phase compares like with like (docs/dev/map-styles/design.md, part G). Nothing here knows
the geography: land, sea, lakes, rivers and relief classes are found from the colours.

    python3 -I tools/map-styles/map_stats.py natural  picture.png [--json out.json]
    python3 -I tools/map-styles/map_stats.py inverse  picture.png [--json out.json]
    python3 -I tools/map-styles/map_stats.py compare  natural ours.json reference.json

Only numpy and Pillow are needed. Distances in pixels are scaled to a 2000 px picture
(REFERENCE_PX), so pictures of other sizes give comparable numbers.
"""

import argparse
import json
import sys

import numpy as np
from PIL import Image

#: Picture width the pixel measures are scaled to (the size of the owner's references).
REFERENCE_PX = 2000
#: Pixels sampled for k-means (enough for stable centres, fast on 4 cores).
KMEANS_SAMPLES = 60000
#: Rounds of Lloyd's algorithm.
KMEANS_ROUNDS = 30
#: Window radius (px at REFERENCE_PX) of the relief proxy: the local spread of lightness.
RELIEF_WINDOW_PX = 16
#: Relief proxy limits between lowland, hills and mountains (L* units, measured on the
#: natural reference: its quartiles are 6.6, 9.5 and 12.1).
RELIEF_HILLS = 5.0
RELIEF_MOUNTAINS = 10.0
#: High-pass threshold (L*) of lit and shadowed relief pixels, for the light direction.
SHADE_HP = 10.0


# ---------------------------------------------------------------- colour and image helpers

def srgb_to_lab(rgb):
    """sRGB 0..255 to CIE L*a*b* (D65)."""
    c = rgb / 255.0
    c = np.where(c > 0.04045, ((c + 0.055) / 1.055) ** 2.4, c / 12.92)
    m = np.array([[0.4124, 0.3576, 0.1805], [0.2126, 0.7152, 0.0722], [0.0193, 0.1192, 0.9505]])
    xyz = c @ m.T / np.array([0.95047, 1.0, 1.08883])
    f = np.where(xyz > 0.008856, np.cbrt(xyz), 7.787 * xyz + 16 / 116)
    return np.stack([116 * f[..., 1] - 16, 500 * (f[..., 0] - f[..., 1]),
                     200 * (f[..., 1] - f[..., 2])], -1)


def kmeans(points, k, seed=1):
    """Plain Lloyd k-means on a sample; returns (centres, shares) sorted by lightness."""
    rng = np.random.default_rng(seed)
    if len(points) > KMEANS_SAMPLES:
        points = points[rng.choice(len(points), KMEANS_SAMPLES, replace=False)]
    centres = points[rng.choice(len(points), k, replace=False)]
    for _ in range(KMEANS_ROUNDS):
        label = ((points[:, None, :] - centres[None]) ** 2).sum(-1).argmin(1)
        centres = np.array([points[label == i].mean(0) if (label == i).any() else centres[i]
                            for i in range(k)])
    share = np.bincount(label, minlength=k) / len(label)
    order = np.argsort(centres[:, 0])
    return centres[order], share[order]


def box_blur(a, r):
    """Two passes of a box blur of radius r (close to a Gaussian of sigma about 0.8 r)."""
    if r < 1:
        return a
    for _ in range(2):
        for axis in (0, 1):
            pad = [(r + 1, r) if i == axis else (0, 0) for i in range(2)]
            c = np.cumsum(np.pad(a, pad, mode="edge"), axis=axis)
            n = c.shape[axis]
            a = (np.take(c, range(2 * r + 1, n), axis=axis)
                 - np.take(c, range(0, n - 2 * r - 1), axis=axis)) / (2 * r + 1)
    return a


def grow(mask, steps=1):
    """4-neighbour dilation."""
    m = mask.copy()
    for _ in range(steps):
        p = np.pad(m, 1)
        m = p[1:-1, 1:-1] | p[:-2, 1:-1] | p[2:, 1:-1] | p[1:-1, :-2] | p[1:-1, 2:]
    return m


def distance_to(mask, limit):
    """City-block distance in px to the nearest pixel of mask, up to limit (limit + 1 beyond)."""
    d = np.full(mask.shape, limit + 1, np.int32)
    reached = mask.copy()
    d[reached] = 0
    for i in range(1, limit + 1):
        nxt = grow(reached)
        d[nxt & ~reached] = i
        reached = nxt
    return d


def autocorrelation(values, mask, shifts):
    """Horizontal autocorrelation of values inside mask at the given pixel shifts."""
    z = np.where(mask, values - values[mask].mean(), 0.0)
    out = {}
    for s in shifts:
        a, b = z[:, :-s], z[:, s:]
        out[s] = float((a * b).sum() / np.sqrt((a * a).sum() * (b * b).sum()))
    return out


def light_direction(lightness, land, scale):
    """Azimuth (degrees clockwise from up/north) the light comes from: lit relief pixels have
    their shadow on the side away from the light. Returns (best azimuth, score by azimuth)."""
    hp = lightness - box_blur(lightness, max(1, round(10 * scale)))
    lit, shadow = land & (hp > SHADE_HP), land & (hp < -SHADE_HP)
    r = max(2, round(6 * scale))
    score = {}
    for az in range(0, 360, 10):
        t = np.radians(az)
        dx, dy = int(round(r * np.sin(t))), int(round(-r * np.cos(t)))
        away = np.roll(np.roll(shadow, dy, 0), dx, 1)
        score[az] = float((lit & away).sum() / max(1, lit.sum()))
    return max(score, key=score.get), score


def percentiles(values, qs=(1, 5, 25, 50, 75, 95, 99)):
    return {str(q): float(v) for q, v in zip(qs, np.percentile(values, qs))}


def rgb_list(c):
    return [round(float(x), 1) for x in c]


# ---------------------------------------------------------------- natural look

def natural_stats(rgb):
    h, w, _ = rgb.shape
    scale = w / REFERENCE_PX
    lab = srgb_to_lab(rgb)
    r, g, b = rgb[..., 0], rgb[..., 1], rgb[..., 2]
    water = box_blur(((b > r + 15) & (b > g - 5)).astype(float), 2) > 0.5
    lake = box_blur(((b > 170) & (r < 90) & (g > 90)).astype(float), 1) > 0.5
    land = ~water
    sea = water & ~grow(lake, 2)
    inland = land & ~grow(lake, 3)
    s = {"look": "natural", "size": [w, h], "land_share": float(land.mean()),
         "sea_share": float(sea.mean()), "lake_share": float(lake.mean())}
    s["lake_rgb"] = rgb_list(rgb[lake].mean(0)) if lake.any() else None
    # sea lightness by distance to the coast (coarse grid of 4 px for reach)
    coarse = land[: h // 4 * 4, : w // 4 * 4].reshape(h // 4, 4, w // 4, 4).any(axis=(1, 3))
    dist = np.kron(distance_to(coarse, int(180 * scale)), np.ones((4, 4), np.int32)) * 4 / scale
    dist = np.pad(dist, ((0, h - dist.shape[0]), (0, w - dist.shape[1])), mode="edge")
    bands = [(4, 16), (16, 32), (32, 64), (64, 128), (128, 256), (256, 512), (512, 10**6)]
    s["sea_by_coast_distance"] = []
    for lo, hi in bands:
        m = sea & (dist >= lo) & (dist < hi)
        if m.sum() > 100:
            s["sea_by_coast_distance"].append(
                {"from_px": lo, "to_px": hi, "L_median": float(np.median(lab[..., 0][m])),
                 "rgb": rgb_list(rgb[m].mean(0))})
    sea_far = sea & (dist > 96)
    if sea_far.any():
        s["sea_autocorr"] = autocorrelation(lab[..., 0], sea_far,
                                            [max(1, round(x * scale)) for x in (16, 64, 128, 256)])
    s["sea_L"] = percentiles(lab[..., 0][sea]) if sea.any() else None
    centres, share = kmeans(rgb[sea], 5) if sea.sum() > 100 else (np.zeros((0, 3)), [])
    s["sea_clusters_rgb"] = [{"rgb": rgb_list(c), "share": float(p)} for c, p in zip(centres, share)]
    # land: relief classes from the spread of lightness, then clusters per class
    smooth = box_blur(lab[..., 0], max(1, round(3 * scale)))
    win = max(2, round(RELIEF_WINDOW_PX * scale))
    relief = np.sqrt(np.maximum(box_blur(smooth ** 2, win) - box_blur(smooth, win) ** 2, 0))
    core = inland & (distance_to(water, 20) > 12)
    s["land_L"] = percentiles(lab[..., 0][land])
    s["relief_classes"] = {}
    for name, m in [("lowland", relief < RELIEF_HILLS),
                    ("hills", (relief >= RELIEF_HILLS) & (relief < RELIEF_MOUNTAINS)),
                    ("mountains", relief >= RELIEF_MOUNTAINS)]:
        cls = core & m
        if cls.sum() < 100:
            continue
        c, p = kmeans(lab[cls], 4)
        s["relief_classes"][name] = {
            "share_of_land": float(cls.sum() / core.sum()),
            "mean_lab": rgb_list(lab[cls].mean(0)), "mean_rgb": rgb_list(rgb[cls].mean(0)),
            "clusters_lab": [{"lab": rgb_list(x), "share": float(y)} for x, y in zip(c, p)]}
    hue = np.degrees(np.arctan2(lab[..., 2], lab[..., 1])) % 360
    chroma = np.hypot(lab[..., 1], lab[..., 2])
    s["land_shadow_share"] = float((inland & (lab[..., 0] < 25)).sum() / inland.sum())
    rock = inland & (relief >= RELIEF_MOUNTAINS) & (lab[..., 0] > 45) & ((hue < 75) | (chroma < 14))
    s["lit_rock_share"] = float(rock.sum() / inland.sum())
    s["lit_rock_rgb"] = rgb_list(rgb[rock].mean(0)) if rock.any() else None
    river = inland & (hue > 180) & (hue < 260) & (lab[..., 0] > 30) & (chroma > 8)
    s["river_share_of_land"] = float(river.sum() / inland.sum())
    s["river_rgb"] = rgb_list(rgb[river].mean(0)) if river.any() else None
    az, score = light_direction(lab[..., 0], inland, scale)
    s["light_from_deg"] = az
    s["light_score"] = score
    fine = lab[..., 0] - box_blur(lab[..., 0], max(1, round(2 * scale)))
    flat = core & (relief < RELIEF_HILLS)
    s["grain_std_lowland"] = float(fine[flat].std()) if flat.any() else None
    s["grain_std_land"] = float(fine[core].std())
    return s


# ---------------------------------------------------------------- inverse greyscale look

def inverse_stats(rgb):
    h, w, _ = rgb.shape
    scale = w / REFERENCE_PX
    grey = rgb.mean(-1)
    smooth = box_blur(grey, max(1, round(3 * scale)))
    land, water = smooth < 110, smooth > 150
    land_core = land & (distance_to(~land, 12) > 8)
    water_core = water & (distance_to(~water, 12) > 8)
    s = {"look": "inverse", "size": [w, h], "land_share": float(land.mean()),
         "water_share": float(water.mean()),
         "max_channel_spread_p99": float(np.percentile(rgb.max(-1) - rgb.min(-1), 99))}
    shifts = [max(1, round(x * scale)) for x in (2, 8, 32, 64, 128)]
    for name, m in [("land", land_core), ("water", water_core)]:
        s[name + "_grey"] = percentiles(grey[m])
        s[name + "_grey_std"] = float(grey[m].std())
        s[name + "_autocorr"] = autocorrelation(grey, m, shifts)
    # coastline profile across the mid-grey boundary, in px at REFERENCE_PX
    inside = smooth < 130
    d_out, d_in = distance_to(inside, 14), distance_to(~inside, 14)
    profile = {}
    for k in range(10, 0, -1):
        m = inside & (d_in == k)
        profile[-k / scale] = float(grey[m].mean()) if m.any() else None
    for k in range(1, 15):
        m = ~inside & (d_out == k)
        profile[k / scale] = float(grey[m].mean()) if m.any() else None
    s["coast_profile"] = {f"{k:+.1f}": v for k, v in profile.items()}
    stroke = [k for k, v in profile.items() if v is not None and 100 <= v <= 165]
    s["coast_stroke_width_px"] = (max(stroke) - min(stroke) + 1 / scale) if stroke else 0.0
    s["coast_stroke_grey"] = float(np.median([profile[k] for k in stroke])) if stroke else None
    river = land & (grey > 95) & (distance_to(~land, 6) > 3)
    s["river_share_of_land"] = float(river.sum() / land.sum())
    s["river_grey"] = percentiles(grey[river], (50, 90)) if river.any() else None
    return s


# ---------------------------------------------------------------- comparison

#: Targets of the Match phase (design.md, part G): (measure, limit, description).
TARGETS = {
    "natural": [
        ("land_share", 0.10, "abs difference of the land share (only when the geography matches)"),
        ("relief_mean_dE", 6.0, "mean CIE76 colour distance of the relief-class means"),
        ("land_L_p50", 4.0, "median land lightness, L*"),
        ("land_L_p5", 5.0, "5th percentile land lightness (shadow depth), L*"),
        ("sea_L_p50", 2.5, "median sea lightness, L*"),
        ("sea_band_rms", 2.0, "RMS of sea lightness by coast distance, L*"),
        ("lake_dE", 10.0, "lake colour distance, CIE76"),
        ("shadow_share", 0.04, "share of land darker than L* 25"),
        ("light_from_deg", 25.0, "light azimuth difference, degrees"),
        ("grain_ratio", 0.35, "abs(log) ratio of lowland grain std"),
    ],
    "inverse": [
        ("land_grey_p50", 6.0, "median land grey"),
        ("water_grey_p50", 6.0, "median water grey"),
        ("land_grey_std", 4.0, "spread of the land mottle"),
        ("water_grey_std", 4.0, "spread of the water clouds"),
        ("water_autocorr_32", 0.15, "water cloud size: autocorrelation at 32 px"),
        ("land_autocorr_8", 0.15, "land mottle size: autocorrelation at 8 px"),
        ("coast_stroke_width_px", 1.5, "coastline stroke width, px at 2000"),
        ("coast_stroke_grey", 12.0, "coastline stroke grey"),
    ],
}


def lab_of_rgb(c):
    return srgb_to_lab(np.array(c, dtype=float)[None, None, :])[0, 0]


def measures(s):
    """The scalar measures of a stats dict that TARGETS names."""
    m = {}
    if s["look"] == "natural":
        m["land_share"] = s["land_share"]
        m["land_L_p50"], m["land_L_p5"] = s["land_L"]["50"], s["land_L"]["5"]
        m["sea_L_p50"] = s["sea_L"]["50"] if s["sea_L"] else None
        m["shadow_share"] = s["land_shadow_share"]
        m["light_from_deg"] = s["light_from_deg"]
        m["grain"] = s["grain_std_lowland"]
    else:
        for k in ("land", "water"):
            m[k + "_grey_p50"] = s[k + "_grey"]["50"]
            m[k + "_grey_std"] = s[k + "_grey_std"]
        m["water_autocorr_32"] = list(s["water_autocorr"].values())[2]
        m["land_autocorr_8"] = list(s["land_autocorr"].values())[1]
        m["coast_stroke_width_px"] = s["coast_stroke_width_px"]
        m["coast_stroke_grey"] = s["coast_stroke_grey"]
    return m


def compare(look, ours, ref):
    a, b = measures(ours), measures(ref)
    diff = {}
    for k, va in a.items():
        vb = b.get(k)
        if va is None or vb is None:
            continue
        if k == "light_from_deg":
            diff[k] = abs((va - vb + 180) % 360 - 180)
        elif k == "grain":
            diff["grain_ratio"] = abs(float(np.log(max(va, 1e-6) / max(vb, 1e-6))))
        else:
            diff[k] = abs(va - vb)
    if look == "natural":
        de = [float(np.linalg.norm(np.array(ours["relief_classes"][c]["mean_lab"])
                                   - np.array(ref["relief_classes"][c]["mean_lab"])))
              for c in ref["relief_classes"] if c in ours["relief_classes"]]
        if de:
            diff["relief_mean_dE"] = float(np.mean(de))
        if ours.get("lake_rgb") and ref.get("lake_rgb"):
            diff["lake_dE"] = float(np.linalg.norm(lab_of_rgb(ours["lake_rgb"])
                                                   - lab_of_rgb(ref["lake_rgb"])))
        bands_a = {x["from_px"]: x["L_median"] for x in ours["sea_by_coast_distance"]}
        bands_b = {x["from_px"]: x["L_median"] for x in ref["sea_by_coast_distance"]}
        common = sorted(set(bands_a) & set(bands_b))
        if common:
            diff["sea_band_rms"] = float(np.sqrt(np.mean(
                [(bands_a[k] - bands_b[k]) ** 2 for k in common])))
    rows, passed = [], True
    for key, limit, text in TARGETS[look]:
        if key not in diff:
            rows.append((key, None, limit, "n/a", text))
            continue
        ok = diff[key] <= limit
        passed &= ok
        rows.append((key, diff[key], limit, "pass" if ok else "FAIL", text))
    return rows, passed


def main(argv):
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = p.add_subparsers(dest="cmd", required=True)
    for look in ("natural", "inverse"):
        q = sub.add_parser(look)
        q.add_argument("image")
        q.add_argument("--json")
    q = sub.add_parser("compare")
    q.add_argument("look", choices=["natural", "inverse"])
    q.add_argument("ours")
    q.add_argument("reference")
    a = p.parse_args(argv)
    if a.cmd == "compare":
        with open(a.ours) as f:
            ours = json.load(f)
        with open(a.reference) as f:
            ref = json.load(f)
        rows, passed = compare(a.look, ours, ref)
        for key, value, limit, verdict, text in rows:
            shown = "-" if value is None else f"{value:.3f}"
            print(f"{verdict:4}  {key:24} {shown:>9}  (limit {limit})  {text}")
        print("MATCH" if passed else "NO MATCH")
        return 0 if passed else 1
    rgb = np.asarray(Image.open(a.image).convert("RGB")).astype(np.float64)
    stats = natural_stats(rgb) if a.cmd == "natural" else inverse_stats(rgb)
    text = json.dumps(stats, indent=1)
    if a.json:
        with open(a.json, "w") as f:
            f.write(text + "\n")
    print(text)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
