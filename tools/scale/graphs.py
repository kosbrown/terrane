"""Q2: the project files of the scale verification.

Each graph is written as a `.terrane` project next to the run's work folder; every one ends in a
single Output node that writes the height as a RAW file (`r32`, f32, no quantisation), so
tiled and direct results can be compared value by value and checked for seams.

- `light`: the plan 2.5 light graph, `tests/fixtures/m2/N01.terrane` (noise, masks, remap, clamp,
  blur) with its Output switched to RAW f32.
- `light_u16`: the same writing RAW u16 (`.r16`), for the 64K run.
- `erosion`: Mountains + Hills (from `tests/fixtures/m2/N11.terrane`) into one Hydraulic Erosion
  node at simulation resolution 1024, so every build above 1024 px runs refine levels.
- `gpu`: noise into Blur into Thermal Erosion: the three node types that have GPU kernels
  (GP3 noise, GP4a blur, GP4b thermal tile phase).
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "tests" / "fixtures" / "m2"

# Simulation resolution of the erosion graph (plan 2.5 point 1; the N11 fixture's value).
EROSION_SIM_RES = 1024
# Blur radius of the gpu graph in metres (wide enough to need a halo of many pixels at 8K).
GPU_BLUR_RADIUS_M = 40.0
# Thermal Erosion iterations of the gpu graph (the N11 fixture's value).
GPU_THERMAL_ITERATIONS = 120
# Simulation resolution of Thermal Erosion in the gpu graph (refine levels above it).
GPU_THERMAL_SIM_RES = 512


def _enum(v: str) -> dict:
    return {"t": "Enum", "v": v}


def raw_output_params(name: str, depth: str = "f32") -> dict:
    """Parameters of an Output node writing the height as RAW (`f32`: `<name>.r32`, `u16`:
    `<name>.r16`, world range) with its JSON sidecar."""
    return {
        "depth": _enum(depth),
        "format": _enum("raw"),
        "layout": _enum("single"),
        "name": {"t": "Text", "v": name},
        "normalization": _enum("world"),
        "port": _enum("height"),
    }


def _node(node_id: int, type_id: str, label: str, params: dict) -> dict:
    return {"bypass": False, "id": node_id, "label": label, "override_res": None,
            "pos": [float(node_id) * 200.0, 0.0], "params": params, "type": type_id}


def _edge(a: int, ap: str, b: int, bp: str) -> dict:
    return {"from": {"node": a, "port": ap}, "slot": 0, "to": {"node": b, "port": bp}}


def light(dst: Path, depth: str = "f32") -> Path:
    """The light graph with its Output node writing RAW (f32 by default)."""
    doc = json.loads((FIXTURES / "N01.terrane").read_text())
    for n in doc["graph"]["nodes"]:
        if n["type"] == "basic.output":
            n["params"] = raw_output_params("height", depth)
    return _write(doc, dst)


def light_u16(dst: Path) -> Path:
    """The light graph writing RAW u16 (the 64K run: plan 2.5 "64K of a light graph to u16";
    f32 would need 16 GiB of disk for the output alone)."""
    return light(dst, "u16")


def erosion(dst: Path) -> Path:
    """Mountains + Hills into Hydraulic Erosion (S = 1024) into a RAW f32 Output."""
    doc = json.loads((FIXTURES / "N11.terrane").read_text())
    keep = {"Mountains", "Hills", "Terrain"}
    nodes = [n for n in doc["graph"]["nodes"] if n["label"] in keep]
    by_label = {n["label"]: n["id"] for n in nodes}
    erode, out = 100, 101
    nodes.append(_node(erode, "erosion.hydraulic_erosion", "Hydraulic Erosion",
                       {"sim_res": {"t": "Int", "v": EROSION_SIM_RES}}))
    nodes.append(_node(out, "basic.output", "Output", raw_output_params("height")))
    edges = [e for e in doc["graph"]["edges"]
             if e["from"]["node"] in by_label.values() and e["to"]["node"] in by_label.values()]
    edges += [_edge(by_label["Terrain"], "height", erode, "height"),
              _edge(erode, "height", out, "height")]
    doc["graph"].update(nodes=nodes, edges=edges, next_id=out + 1)
    doc["name"] = "Q2 erosion graph"
    return _write(doc, dst)


def gpu(dst: Path) -> Path:
    """Noise into Blur into Thermal Erosion into a RAW f32 Output (all three have GPU kernels)."""
    base = json.loads((FIXTURES / "N01.terrane").read_text())
    ridged = next(n for n in base["graph"]["nodes"] if n["label"] == "Ridged Noise")
    nodes = [
        _node(0, "basic.noise", "Noise", ridged["params"]),
        _node(1, "basic.blur", "Blur", {"radius": {"t": "Float", "v": GPU_BLUR_RADIUS_M}}),
        _node(2, "erosion.thermal_erosion", "Thermal Erosion", {
            "iterations": {"t": "Int", "v": GPU_THERMAL_ITERATIONS},
            "sim_res": {"t": "Int", "v": GPU_THERMAL_SIM_RES}}),
        _node(3, "basic.output", "Output", raw_output_params("height")),
    ]
    edges = [_edge(0, "height", 1, "height"), _edge(1, "height", 2, "height"),
             _edge(2, "height", 3, "height")]
    base["graph"].update(nodes=nodes, edges=edges, next_id=4)
    base["name"] = "Q2 gpu graph"
    return _write(base, dst)


GRAPHS = {"light": light, "light_u16": light_u16, "erosion": erosion, "gpu": gpu}


def project(name: str, work: Path) -> Path:
    """Writes the project of graph `name` into `work` and returns its path."""
    work.mkdir(parents=True, exist_ok=True)
    return GRAPHS[name](work / f"{name}.terrane")


def _write(doc: dict, dst: Path) -> Path:
    dst.write_text(json.dumps(doc, indent=1))
    return dst
