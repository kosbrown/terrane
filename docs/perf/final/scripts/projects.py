"""Q1b: the reference projects of the measurements.

The example chains of `tests/fixtures/m2` have no Output node; `with_output` writes a copy with a
16-bit PNG height Output node reading the chain's last height node (the same edit as the B4
tests in `crates/terrane-cli/tests/build_cli.rs`). N01 has its own Output node.
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
FIXTURES = ROOT / "tests" / "fixtures" / "m2"

# Reference graphs: name -> (fixture file, label of the node the Output reads, or None when the
# fixture has its own Output node). "light" is the plan 2.5 light graph (noise, masks, blur);
# "alpine" is the heavy chain with full simulations (erosion, rivers, lakes, snow).
REFERENCE_GRAPHS = {
    "light": ("N01.terrane", None),
    "dunes": ("chain-dunes.terrane", "Wind Sand"),
    "canyon": ("chain-canyon.terrane", "Gully Carve"),
    "alpine": ("chain-alpine.terrane", "Snow Cover"),
    # D3's Mountain Range template (plan section 9: the 8K budget check).
    "mountain": ("../../../assets/templates/mountain-range.terrane", None),
}


def with_output(src: Path, label: str, dst: Path) -> Path:
    """Copies `src` to `dst` with an Output node reading the height of the node `label`."""
    doc = json.loads(src.read_text())
    graph = doc["graph"]
    source = next(n["id"] for n in graph["nodes"] if n.get("label") == label)
    node_id = graph["next_id"]
    graph["next_id"] = node_id + 1
    graph["nodes"].append({
        "bypass": False, "id": node_id, "label": "Output", "override_res": None,
        "pos": [0.0, 0.0], "type": "basic.output",
        "params": {
            "depth": {"t": "Enum", "v": "u16"}, "format": {"t": "Enum", "v": "png"},
            "layout": {"t": "Enum", "v": "single"}, "name": {"t": "Text", "v": dst.stem},
            "port": {"t": "Enum", "v": "height"},
        },
    })
    graph["edges"].append({
        "from": {"node": source, "port": "height"}, "slot": 0,
        "to": {"node": node_id, "port": "height"},
    })
    dst.write_text(json.dumps(doc, indent=1))
    return dst


def reference_project(name: str, work: Path) -> Path:
    """The buildable project file of a reference graph (a copy in `work` when edited)."""
    fixture, label = REFERENCE_GRAPHS[name]
    if label is None:
        return FIXTURES / fixture
    work.mkdir(parents=True, exist_ok=True)
    return with_output(FIXTURES / fixture, label, work / f"{name}.terrane")
