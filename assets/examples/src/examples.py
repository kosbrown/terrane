#!/usr/bin/env python3
"""Sources of the Terrane node examples (package HL24, plan section 11 "Change of 2026-12-20").

One tiny example project per node type, written for Terrane (never copied from another tool).
Each example is a few nodes around the node it shows (its *subject*); the document setting
`examples.show` names the node and port whose result `terrane examples render` draws into the
node reference (`docs/nodes/examples/<type id>.png`), and optionally a height (`backdrop`) under
paths and points. The script writes the compact graph spec of each example (docs/dev/graph-spec.md)
to a temporary folder and turns it into `../<type id>.terrane` with `terrane spec make`.

    python3 assets/examples/src/examples.py make [--terrane PATH] [--only TYPE,...]
    python3 assets/examples/src/examples.py docs

`docs` puts (or refreshes) the picture of each example and its note under the node's heading
in `docs/nodes/<pack>.md`, between `<!-- example: TYPE -->` and `<!-- /example -->`; the
pictures themselves are written by `terrane examples render`.

Only node labels of docs/names.md are used: nodes keep the label of their type. Files the
examples read (the sample heightmap and a template thumbnail, both made by Terrane) live in
`assets/templates` and are named relative to this folder; `terrane examples render` resolves
them there. The two paint examples get their strokes from the N05 test fixture
(`tests/fixtures/m2/N05.assets`, strokes drawn for Terrane), copied into `<type id>.assets/`.
The test `crates/terrane-cli/src/cmd/examples.rs` checks that every registered node type has
exactly one example.
"""

import argparse
import json
import math
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
EXAMPLES_DIR = HERE.parent
ROOT = EXAMPLES_DIR.parent.parent

# The document setting that names the shown node and port (read by `terrane examples render`).
SHOW_SETTING = "examples.show"

# Files the examples read, relative to the examples folder.
SAMPLE_HEIGHTMAP = "../templates/imported-heightmap.files/heightmap.png"
SAMPLE_PHOTO = "../templates/planet-material-tile.png"

# Paint strokes of the N05 fixture (16 km world): resource file and display name.
PAINT_FIXTURE = ROOT / "tests/fixtures/m2/N05.assets"
RANGE_STROKES = ("r1-9f26317680be9e0d.tpaint", "Range strokes")
FOREST_STROKES = ("r3-3a612067f2005cb3.tpaint", "Forest strokes")

# World presets: (rect, height range, sea level), metres.
WORLD_8K = ((0, 0, 8192, 8192), (0, 2048), 0)
WORLD_16K = ((0, 0, 16384, 16384), (0, 4096), 0)
WORLD_COAST = ((0, 0, 8192, 8192), (-500, 1500), 0)
WORLD_2K = ((0, 0, 2048, 2048), (0, 512), 0)
WORLD_500 = ((0, 0, 512, 512), (0, 128), 0)
# The climate world: 400 km, so the climate changes across the map (plan 5.1).
WORLD_CLIMATE = ((0, 0, 409600, 409600), (-2000, 3000), 0)

# The world of the resource nodes: 16 km, so one value for rain and warmth is right.
WORLD_PEOPLE = ((0, 0, 16384, 16384), (-500, 1500), 0)


# ---------------------------------------------------------------------------------------------
# Value helpers.

def stops(*pairs):
    """A gradient value from (position, (r, g, b)) pairs in linear RGB."""
    return {"stops": [{"color": [r, g, b, 1.0], "pos": p} for p, (r, g, b) in pairs]}


def transform(rotate=0.0, scale=(1.0, 1.0), translate=(0.0, 0.0)):
    """A Transform2D value: degrees, scale factors and metres."""
    return {"rotate_deg": rotate, "scale": list(scale), "translate": list(translate)}


def knot(x, y, elevation=None):
    return {"attrs": [0.0, 0.0, 0.0, 0.0], "corner": False, "elevation": elevation,
            "handle_in": [0.0, 0.0], "handle_out": [0.0, 0.0], "pos": [x, y],
            "strength": 1.0, "width": 1.0}


def curve(points, closed=False, elevation=None):
    """One polyline through `points` (metres); every knot gets `elevation` when given."""
    return {"closed": closed, "kind": "Polyline",
            "knots": [knot(round(x, 1), round(y, 1), elevation) for x, y in points]}


def paths(*curves):
    return {"paths": list(curves)}


def towns(*places):
    """Towns for Road Network: one knot per (x, y, size); the knot width is the town size."""
    knots = [dict(knot(x, y), width=size) for x, y, size in places]
    return paths({"closed": False, "kind": "Polyline", "knots": knots})


def blob(cx, cy, radius, wobble=0.18, lobes=3, count=24):
    """Points of a closed, gently lobed loop around (cx, cy)."""
    out = []
    for i in range(count):
        a = 2.0 * math.pi * i / count
        r = radius * (1.0 + wobble * math.sin(lobes * a + 0.7))
        out.append((cx + r * math.cos(a), cy + r * math.sin(a)))
    return out


def stack_layer(name, mode="add", opacity=1.0, k=50.0, edge="extend", tf=None):
    """One row of the Layer Stack `layers` list."""
    return {
        "edge": {"t": "Enum", "v": edge},
        "k": {"t": "Float", "v": k},
        "mode": {"t": "Enum", "v": mode},
        "name": {"t": "Text", "v": name},
        "opacity": {"t": "Float", "v": opacity},
        "solo": {"t": "Bool", "v": False},
        "transform": {"t": "Transform2D", "v": tf or transform()},
        "visible": {"t": "Bool", "v": True},
        "z_offset": {"t": "Float", "v": 0.0},
        "z_scale": {"t": "Float", "v": 1.0},
    }


def colour_layer(blend="normal", opacity=1.0):
    """One row of the Color Layers `layers` list."""
    return {"blend": {"t": "Enum", "v": blend}, "opacity": {"t": "Float", "v": opacity},
            "solo": {"t": "Bool", "v": False}, "visible": {"t": "Bool", "v": True}}


# ---------------------------------------------------------------------------------------------
# Building blocks shared by many examples.

def n(name, type_id, /, **params):
    """A node: its name in the spec, its type id and the parameters it changes."""
    return {"name": name, "type": type_id, "params": params}


def hills(name="ground", seed=3, period=3000.0, amplitude=700.0, base=300.0, **more):
    return n(name, "basic.noise", seed=seed, period=period, octaves=7, amplitude=amplitude,
             base=base, **more)


def ridges(name="ground", seed=5, period=3500.0, amplitude=900.0, base=200.0):
    return n(name, "basic.noise", kind="ridged", seed=seed, period=period, octaves=7,
             amplitude=amplitude, base=base)


def peak(name="ground", size=5000.0, height=1200.0, kind="peak", seed=4):
    return n(name, "landform.landform", kind=kind, size=size, height=height, seed=seed)


def volcano(name="ground", size=3600.0, seed=5, **more):
    return n(name, "landform.volcano", size=size, seed=seed, **more)


def island(name="ground"):
    """An island in the sea of the coast world (-500 .. 1500 m, sea 0)."""
    return n(name, "landform.landform", kind="isle", size=5500.0, height=700.0,
             base_level=-300.0, seed=6)


def people_island(**erosion):
    """An island with a coast, valleys and mountains for the resource nodes (16 km world)."""
    return [n("seabed", "basic.noise", seed=21, period=5000.0, octaves=6, amplitude=200.0,
              base=-300.0),
            n("island", "landform.landform", kind="isle", size=9000.0, height=1000.0, seed=6),
            n("ground", "erosion.hydraulic_erosion", iterations=30, seed=2, **erosion)]


# The wires of `people_island`.
PEOPLE_ISLAND = ["seabed.height -> island.base", "island.height -> ground.height"]


def palette(name="colour", **more):
    """Natural colours from height and slope."""
    return n(name, "color.palette_map", mode="natural", **more)


# ---------------------------------------------------------------------------------------------
# The examples, keyed by the type id they show. Keys: note (of the subject node), nodes, links,
# show (node, port), optional backdrop (node, port), world, resources (node -> paint strokes).

def ex(note, nodes, links, show, world=WORLD_8K, backdrop=None, subject=None, resources=None):
    return {"note": note, "nodes": nodes, "links": links, "show": show, "world": world,
            "backdrop": backdrop, "subject": subject or show[0], "resources": resources or {}}


EXAMPLES = {
    # --- aeolian -------------------------------------------------------------------------
    "aeolian.snow_cover": ex(
        "Snow above 900 m; it gathers in hollows and slides off the steep faces.",
        [ridges(amplitude=1300.0), n("snow", "aeolian.snow_cover", snow_line=900.0,
                                     transition=250.0)],
        ["ground.height -> snow.height"], ("snow", "snow")),
    "aeolian.wind_sand": ex(
        "Wind from the west builds dunes on a flat desert floor.",
        [hills(amplitude=60.0, base=200.0), n("dunes", "aeolian.wind_sand", sand_depth=15.0,
                                              iterations=200, seed=2)],
        ["ground.height -> dunes.height"], ("dunes", "height"), world=WORLD_2K),

    # --- climate -------------------------------------------------------------------------
    "climate.climate": ex(
        "The Map output (rainfall of the whole year) of a 400 km island: dry sea, wet mountains.",
        [n("ground", "landform.landform", kind="isle", size=300000.0, height=2600.0,
           base_level=-400.0, seed=6),
         n("climate", "climate.climate", latitude=45.0)],
        ["ground.height -> climate.height"], ("climate", "map"), world=WORLD_CLIMATE),
    "climate.weather_state": ex(
        "The Map output (cloud cover) of a 400 km island at two in the afternoon on a summer day.",
        [n("ground", "landform.landform", kind="isle", size=300000.0, height=2600.0,
           base_level=-400.0, seed=6),
         n("weather", "climate.weather_state", latitude=45.0)],
        ["ground.height -> weather.height"], ("weather", "map"), world=WORLD_CLIMATE),

    # --- resources -----------------------------------------------------------------------
    "resources.mineral_deposits": ex(
        "Rocks and ore places of a 400 km island, with the rain and the warmth of Climate.",
        [n("seabed", "basic.noise", seed=21, period=100000.0, octaves=6, amplitude=500.0,
           base=-900.0),
         n("island", "landform.landform", kind="isle", size=230000.0, height=2800.0,
           irregularity=0.7, irregularity_scale=50000.0, warp_amount=0.6, warp_scale=60000.0,
           detail_scale=24000.0, roughness=0.6, seed=6),
         n("ground", "erosion.hydraulic_erosion", iterations=30, seed=2),
         n("water", "water.water_bodies"),
         n("climate", "climate.climate", latitude=45.0),
         n("minerals", "resources.mineral_deposits", seed=1)],
        PEOPLE_ISLAND + ["ground.height -> water.height",
                         "ground.height -> climate.height",
         "water.height -> minerals.height", "water.masks -> minerals.masks",
         "climate.rainfall -> minerals.rainfall", "climate.snowfall -> minerals.snowfall",
         "climate.temperature -> minerals.temperature"],
        ("minerals", "map"), world=WORLD_CLIMATE),
    "resources.natural_ways": ex(
        "Where people and boats pass easily on an island: easy ground, passes and harbours.",
        people_island() + [
         n("water", "water.water_bodies"),
         n("ways", "resources.natural_ways")],
        PEOPLE_ISLAND + ["ground.height -> water.height", "water.height -> ways.height",
         "water.masks -> ways.masks"],
        ("ways", "map"), world=WORLD_PEOPLE),
    "resources.resource_map": ex(
        "The total of all needs on an island. Dark places are good for people.",
        people_island() + [
         n("water", "water.water_bodies"), n("plants", "life.plant_cover", spacing=40.0),
         n("resources", "resources.resource_map")],
        PEOPLE_ISLAND + ["ground.height -> water.height", "water.height -> plants.height",
         "water.masks -> plants.masks", "water.height -> resources.height",
         "plants.masks -> resources.masks"],
        ("resources", "map"), world=WORLD_PEOPLE),
    "resources.settlements": ex(
        "Villages, fields and forest on an island after 800 years.",
        people_island(sim_res=1024) + [
         # a fixed size: a preview and a build then have the same places
         n("water", "water.water_bodies", sim_res=1024), n("plants", "life.plant_cover", spacing=40.0),
         n("minerals", "resources.mineral_deposits", seed=7),
         n("resources", "resources.resource_map"),
         n("people", "resources.settlements", years=800.0),
         # not in the picture: the trade routes of docs/nodes/route.md
         n("roads", "route.road_network")],
        PEOPLE_ISLAND + ["ground.height -> water.height", "water.height -> plants.height",
         "water.masks -> plants.masks", "water.height -> minerals.height",
         "plants.masks -> minerals.masks", "water.height -> resources.height",
         "minerals.masks -> resources.masks", "minerals.places -> resources.mineral_places",
         "water.height -> people.height", "resources.masks -> people.masks",
         "resources.places -> people.mineral_places",
         "water.height -> roads.height", "people.places -> roads.towns",
         "people.trade_links -> roads.trade_links", "water.water -> roads.lakes_and_rivers"],
        ("people", "map"), world=WORLD_PEOPLE),

    # --- basic ---------------------------------------------------------------------------
    "basic.band_select": ex(
        "Selects the heights between 750 m and 900 m.",
        [hills(), n("band", "basic.band_select", low=750.0, high=900.0, falloff=40.0)],
        ["ground.height -> band.height"], ("band", "mask")),
    "basic.blur": ex(
        "Softens sharp ridges with a 120 m radius.",
        [ridges(), n("blur", "basic.blur", radius=120.0)],
        ["ground.height -> blur.height"], ("blur", "height")),
    "basic.clamp": ex(
        "Cuts the hills off at 700 m and fills the lows up to 300 m, with soft edges.",
        [hills(), n("clamp", "basic.clamp", low=300.0, high=700.0, smoothness=60.0)],
        ["ground.height -> clamp.height"], ("clamp", "height")),
    "basic.constant": ex(
        "A flat 450 m level; Field Math (Max) lifts every lower place to it.",
        [hills(), n("level", "basic.constant", height=450.0),
         n("floor", "basic.field_math", operation="max")],
        ["ground.height -> floor.a", "level.height -> floor.b"], ("floor", "height"),
        subject="level"),
    "basic.convert": ex(
        "Turns height into a mask: 0 at the bottom of the world range, 1 at the top.",
        [hills(), n("convert", "basic.convert")],
        ["ground.height -> convert.height"], ("convert", "mask")),
    "basic.field_math": ex(
        "Smooth Max of two noises: the higher one wins, with a rounded seam.",
        [hills(), ridges(name="ridges", amplitude=700.0),
         n("math", "basic.field_math", operation="smooth_max", smoothness=150.0)],
        ["ground.height -> math.a", "ridges.height -> math.b"], ("math", "height")),
    "basic.frequency_bands": ex(
        "Turns the broad shapes down and the fine detail up.",
        [hills(), n("bands", "basic.frequency_bands", base_scale=60.0, band_1=2.0, band_2=1.6,
                    band_5=0.4, band_6=0.3)],
        ["ground.height -> bands.height"], ("bands", "height")),
    "basic.invert": ex(
        "Turns ridges into valleys around the middle of the world range.",
        [ridges(), n("invert", "basic.invert")],
        ["ground.height -> invert.height"], ("invert", "height")),
    "basic.mask_blend": ex(
        "Ridges where the mask is white, rolling hills where it is black.",
        [hills(name="soft", amplitude=400.0), ridges(name="sharp"),
         hills(name="pattern", seed=11, period=6000.0, amplitude=2048.0, base=0.0),
         n("to_mask", "basic.convert"),
         n("blend", "basic.mask_blend")],
        ["soft.height -> blend.a", "sharp.height -> blend.b", "pattern.height -> to_mask.height",
         "to_mask.mask -> blend.mask"], ("blend", "height")),
    "basic.combine_masks": ex(
        "Joins the steep ground and the high ground into one mask.",
        [hills(), n("steep", "basic.band_select", by="slope", low=11.0, high=90.0, falloff=2.0),
         n("high", "basic.band_select", low=660.0, high=3000.0, falloff=20.0),
         n("both", "basic.combine_masks")],
        ["ground.height -> steep.height", "ground.height -> high.height",
         "steep.mask -> both.masks", "high.mask -> both.masks slot 1"], ("both", "mask")),
    "basic.mask_morphology": ex(
        "Opens the mask of the high ground: small specks go, the big areas stay.",
        [hills(), n("band", "basic.band_select", low=650.0, high=3000.0, falloff=20.0),
         n("open", "basic.mask_morphology", operation="open", radius=150.0, feather=40.0)],
        ["ground.height -> band.height", "band.mask -> open.mask"], ("open", "mask")),
    "basic.mask_regions": ex(
        "Keeps only the largest area of high ground.",
        [hills(), n("band", "basic.band_select", low=650.0, high=3000.0, falloff=20.0),
         n("regions", "basic.mask_regions", mode="keep_largest")],
        ["ground.height -> band.height", "band.mask -> regions.mask"], ("regions", "mask")),
    "basic.noise": ex(
        "Ridged noise: sharp crests, 3.5 km apart.",
        [ridges(name="noise")], [], ("noise", "height")),
    "basic.output": ex(
        "Marks the height a build writes (here height.png); it passes the height on.",
        [hills(), n("out", "basic.output", name="height")],
        ["ground.height -> out.height"], ("out", "height")),
    "basic.receive": ex(
        "Receives the height sent on the channel \"ground\" and blurs it.",
        [hills(), n("send", "basic.send", channel="ground"),
         n("receive", "basic.receive", channel="ground"), n("blur", "basic.blur", radius=60.0)],
        ["ground.height -> send.height", "receive.height -> blur.height"], ("receive", "height")),
    "basic.remap": ex(
        "Bends the heights with a curve: low ground flattens, peaks stay sharp.",
        [hills(), n("remap", "basic.remap", in_max=1200.0, out_max=1200.0,
                    curve=[[0.0, 0.0], [0.5, 0.2], [1.0, 1.0]])],
        ["ground.height -> remap.height"], ("remap", "height")),
    "basic.send": ex(
        "Sends the height on the channel \"ground\"; a Receive gives it out again.",
        [hills(), n("send", "basic.send", channel="ground"),
         n("receive", "basic.receive", channel="ground"),
         n("terraces", "surface.step_terraces", step=80.0)],
        ["ground.height -> send.height", "receive.height -> terraces.height"],
        ("terraces", "height"), subject="send"),
    "basic.switch": ex(
        "Index 2 picks B, the ridged noise.",
        [hills(), ridges(name="ridges"), n("switch", "basic.switch", index=2)],
        ["ground.height -> switch.a", "ridges.height -> switch.b"], ("switch", "height")),
    "basic.wire_point": ex(
        "A dot on the wire: it passes the height on unchanged.",
        [ridges(), n("dot", "basic.wire_point"), n("blur", "basic.blur", radius=40.0)],
        ["ground.height -> dot.height", "dot.height -> blur.height"], ("dot", "height")),

    # --- carto ---------------------------------------------------------------------------
    "carto.map_sheet": ex(
        "A topographic sheet: contours every 50 m, hillshade, scale bar and north arrow.",
        [peak(), n("map", "carto.map_sheet", interval=50.0)],
        ["ground.height -> map.height"], ("map", "color")),
    "carto.value_lines": ex(
        "Lines around an island: a coastline and four ripple lines in the sea, fainter further out.",
        [island(), n("water", "water.water_bodies"),
         n("ripples", "carto.value_lines", source="mask_edge", side="inside", first=0.0,
           interval=8.0, count=5, width=2.0, fade=0.7)],
        ["ground.height -> water.height", "water.sea -> ripples.mask"], ("ripples", "lines"),
        world=WORLD_COAST),

    # --- color ---------------------------------------------------------------------------
    "color.color_layers": ex(
        "Lays a snow colour over the natural colours where the ground is high.",
        [peak(), palette(),
         n("band", "basic.band_select", low=900.0, high=5000.0, falloff=120.0),
         n("white", "color.palette_map", colors=stops((0.0, (0.85, 0.88, 0.92)),
                                                      (1.0, (0.95, 0.96, 0.98)))),
         n("layers", "color.color_layers", layers=[colour_layer(opacity=0.9)])],
        ["ground.height -> colour.value", "ground.height -> band.height",
         "ground.height -> white.value", "colour.color -> layers.base",
         "white.color -> layers.layers", "band.mask -> layers.layer_masks"],
        ("layers", "color")),
    "color.lookup_map": ex(
        "Colour from height (X) and slope (Y): green lowlands, grey steep rock.",
        [ridges(), n("slope", "datamaps.slope"),
         n("lookup", "color.lookup_map",
           bottom=stops((0.0, (0.10, 0.20, 0.05)), (1.0, (0.45, 0.40, 0.25))),
           top=stops((0.0, (0.25, 0.22, 0.18)), (1.0, (0.55, 0.55, 0.55))))],
        ["ground.height -> slope.height", "ground.height -> lookup.x", "slope.slope -> lookup.y"],
        ("lookup", "color")),
    "color.palette_map": ex(
        "Natural colours from height, slope and water flow.",
        [peak(), palette(name="palette")],
        ["ground.height -> palette.value"], ("palette", "color")),
    "color.photo_gradient": ex(
        "A gradient taken from a picture (the planet map of a template), applied by height.",
        [peak(), n("photo", "color.photo_gradient", file=SAMPLE_PHOTO, count=6)],
        ["ground.height -> photo.value"], ("photo", "color")),
    "color.water_tint": ex(
        "Tints the colours under the lakes and the sea by water depth.",
        [island(), n("water", "water.water_bodies"), palette(),
         # the values of a node that a user adds; a file keeps the old defaults
         n("tint", "color.water_tint", river="bright_lake", lake="bright_lake",
           depth_shading=1.0)],
        ["ground.height -> water.height", "water.height -> colour.value",
         "colour.color -> tint.color", "water.water_depth -> tint.water_depth",
         "water.water_type -> tint.water_type"], ("tint", "color"), world=WORLD_COAST),

    "color.lava_tint": ex(
        "Lava glows near the crater and turns to dark rock with white steam at the sea.",
        [n("seabed", "basic.constant", height=-150.0),
         volcano(size=5000.0, natural_height=False, height=1500.0),
         n("lava", "landform.lava_flow", flows=5, length=6500.0, width=400.0, runny=1.0),
         n("sea", "water.water_bodies"),
         palette(range="land"), n("water", "color.water_tint"),
         n("tint", "color.lava_tint", crust_scale=150.0)],
        ["seabed.height -> ground.base", "ground.height -> lava.height",
         "ground.crater -> lava.vents", "lava.height -> sea.height", "lava.lava -> sea.lava",
         "sea.height -> colour.value", "colour.color -> water.color",
         "sea.water_depth -> water.water_depth", "sea.water_type -> water.water_type",
         "water.color -> tint.color", "lava.lava -> tint.lava", "lava.heat -> tint.heat",
         "lava.steam -> tint.steam"], ("tint", "color"), world=WORLD_COAST),

    # --- compose -------------------------------------------------------------------------
    "compose.cliff_boost": ex(
        "Makes slopes steeper than 25 degrees steeper still.",
        [hills(amplitude=900.0), n("boost", "compose.cliff_boost", threshold=25.0, gain=2.5)],
        ["ground.height -> boost.height"], ("boost", "height")),
    "compose.detail_transfer": ex(
        "Puts the fine detail of ridged noise onto a smooth dome.",
        [peak(kind="dome", size=6000.0), ridges(name="detail", period=900.0, amplitude=300.0),
         n("transfer", "compose.detail_transfer", scale=300.0)],
        ["ground.height -> transfer.target", "detail.height -> transfer.source"],
        ("transfer", "height")),
    "compose.gradient_blend": ex(
        "Blends hills into ridges across a mask without a visible seam.",
        [hills(name="soft", amplitude=400.0), ridges(name="sharp"),
         n("tilt", "landform.plane", level=0.0, tilt=14.0),
         n("to_mask", "basic.convert"),
         n("blend", "compose.gradient_blend")],
        ["soft.height -> blend.a", "sharp.height -> blend.b", "tilt.height -> to_mask.height",
         "to_mask.mask -> blend.mask"], ("blend", "height")),
    "compose.layer_stack": ex(
        "Three layers: hills, a peak (Max) and a mesa (Smooth max), each placed by hand.",
        [hills(name="hills", amplitude=300.0), peak(name="peak", size=3500.0),
         peak(name="mesa", kind="tableland", size=2500.0, height=600.0),
         n("stack", "compose.layer_stack",
           layers=[stack_layer("Peak", mode="max", tf=transform(translate=(-1500.0, 1000.0))),
                   stack_layer("Mesa", mode="smooth_max", k=120.0,
                               tf=transform(rotate=20.0, translate=(1800.0, -1600.0)))])],
        ["hills.height -> stack.base", "peak.height -> stack.layers",
         "mesa.height -> stack.layers slot 1"], ("stack", "height")),
    "compose.placement": ex(
        "Turns a peak by 30 degrees, shrinks it and moves it to the north-east.",
        [peak(kind="range"), n("place", "compose.placement",
                               transform=transform(rotate=30.0, scale=(0.6, 0.6),
                                                   translate=(1500.0, 1500.0)))],
        ["ground.height -> place.height"], ("place", "height")),
    "compose.point_stamp": ex(
        "Stamps craters about 1.5 km apart onto rolling ground.",
        [hills(amplitude=250.0), n("stamp", "compose.point_stamp", radius=500.0, height=150.0,
                                   spacing=1500.0, seed=3)],
        ["ground.height -> stamp.height"], ("stamp", "height")),
    "compose.seamless_tile": ex(
        "Cross-fades the borders so the height tiles without a seam.",
        [ridges(), n("tile", "compose.seamless_tile", mode="cross_fade")],
        ["ground.height -> tile.height"], ("tile", "height")),

    # --- datamaps ------------------------------------------------------------------------
    "datamaps.coastal_fetch": ex(
        "How far open water reaches each shore: long fetch is bright.",
        [island(), n("fetch", "datamaps.coastal_fetch", max_fetch=6000.0)],
        ["ground.height -> fetch.height"], ("fetch", "fetch"), world=WORLD_COAST),
    "datamaps.curvature": ex(
        "Curvature: concave valleys bright, convex ridges dark.",
        [ridges(), n("curvature", "datamaps.curvature", scale=80.0)],
        ["ground.height -> curvature.height"], ("curvature", "curvature")),
    "datamaps.direction_hue": ex(
        "The flow direction of Rill Lines as colour: the hue is the direction.",
        [hills(), n("rills", "erosion.rill_lines"), n("hue", "datamaps.direction_hue")],
        ["ground.height -> rills.height", "rills.flow_dir -> hue.vector",
         "ground.height -> hue.height"], ("hue", "color")),
    "datamaps.drainage_metrics": ex(
        "Wetness index: wet valley floors bright, dry ridges dark.",
        [ridges(), n("drainage", "datamaps.drainage_metrics")],
        ["ground.height -> drainage.height"], ("drainage", "wetness")),
    "datamaps.feature_select": ex(
        "Selects the valleys.",
        [ridges(), n("select", "datamaps.feature_select", mode="valley")],
        ["ground.height -> select.height"], ("select", "mask")),
    "datamaps.landform_classes": ex(
        "Classes from peak to pit; each class is one grey level.",
        [ridges(), n("classes", "datamaps.landform_classes")],
        ["ground.height -> classes.height"], ("classes", "class")),
    "datamaps.map_clusters": ex(
        "Four clusters of height and slope.",
        [ridges(), n("slope", "datamaps.slope"), n("clusters", "datamaps.map_clusters")],
        ["ground.height -> slope.height", "ground.height -> clusters.a",
         "slope.slope -> clusters.b"], ("clusters", "class")),
    "datamaps.occlusion": ex(
        "Sky seen from each place: open ridges bright, deep valleys dark.",
        [ridges(), n("occlusion", "datamaps.occlusion", radius=800.0, contrast=3.0)],
        ["ground.height -> occlusion.height"], ("occlusion", "mask")),
    "datamaps.slope": ex(
        "Slope from flat (black) to 45 degrees and more (white).",
        [ridges(), n("slope", "datamaps.slope")],
        ["ground.height -> slope.height"], ("slope", "mask")),
    "datamaps.soil_cover": ex(
        "Where soil stays: on gentle slopes and in hollows.",
        [ridges(), n("soil", "datamaps.soil_cover")],
        ["ground.height -> soil.height"], ("soil", "mask")),
    "datamaps.sun_exposure": ex(
        "Hours of sun on midsummer day at 45 degrees north.",
        [ridges(), n("sun", "datamaps.sun_exposure")],
        ["ground.height -> sun.height"], ("sun", "hours")),
    "datamaps.sun_shadow": ex(
        "Light and cast shadows of an afternoon sun from the west-north-west, 25 degrees high.",
        [ridges(), n("shadow", "datamaps.sun_shadow")],
        ["ground.height -> shadow.height"], ("shadow", "light")),
    "datamaps.terrain_metrics": ex(
        "Position index: above the surroundings bright, below dark.",
        [ridges(), n("metrics", "datamaps.terrain_metrics")],
        ["ground.height -> metrics.height"], ("metrics", "metric")),

    # --- erosion -------------------------------------------------------------------------
    "erosion.cut_deepen": ex(
        "Cuts the stream channels deeper into the ridges.",
        [ridges(), n("cut", "erosion.cut_deepen", iterations=24)],
        ["ground.height -> cut.height"], ("cut", "height")),
    "erosion.debris_settle": ex(
        "Loose debris rolls down and settles at the foot of the slopes.",
        [ridges(period=500.0, amplitude=120.0, base=40.0),
         n("settle", "erosion.debris_settle", depth=2.0)],
        ["ground.height -> settle.height"], ("settle", "height"), world=WORLD_2K),
    "erosion.hydraulic_erosion": ex(
        "Water carves branching valleys and drops sediment in the lows.",
        [ridges(), n("erosion", "erosion.hydraulic_erosion")],
        ["ground.height -> erosion.height"], ("erosion", "height")),
    "erosion.rill_lines": ex(
        "Fine rills run down every slope.",
        [hills(period=800.0, amplitude=120.0, base=60.0),
         n("rills", "erosion.rill_lines", strength=2.0, depth="metres")],
        ["ground.height -> rills.height"], ("rills", "height"), world=WORLD_2K),
    "erosion.talus_apron": ex(
        "Debris aprons at the foot of the cliffs of a tableland.",
        [peak(kind="tableland", size=700.0, height=200.0),
         n("apron", "erosion.talus_apron")],
        ["ground.height -> apron.height"], ("apron", "height"), world=WORLD_2K),
    "erosion.thermal_erosion": ex(
        "Steep slopes crumble towards the talus angle of 33 degrees.",
        [ridges(amplitude=1300.0), n("thermal", "erosion.thermal_erosion")],
        ["ground.height -> thermal.height"], ("thermal", "height")),

    # --- form3d --------------------------------------------------------------------------
    "form3d.pattern": ex(
        "Masonry: blocks with grooves and bevelled edges.",
        [n("pattern", "form3d.pattern", tile_size=512.0, count=6, depth=10.0)], [],
        ("pattern", "height"), world=WORLD_2K),
    "form3d.sphere_noise": ex(
        "Noise on a sphere, unrolled: the map wraps left to right without a seam.",
        [n("sphere", "form3d.sphere_noise", period=3000.0, amplitude=900.0, base=600.0)], [],
        ("sphere", "height"), world=((0, 0, 8192, 4096), (0, 2048), 0)),
    "form3d.terrain_resynthesis": ex(
        "Rebuilds the imported heightmap from its own patches: the same landforms, rearranged.",
        [n("import", "import.import", file=SAMPLE_HEIGHTMAP, high=1200.0),
         n("resynth", "form3d.terrain_resynthesis", seed=2)],
        ["import.height -> resynth.height"], ("resynth", "height")),
    "form3d.variant": ex(
        "Moves and reshuffles small pieces of the ridges: same character, new layout.",
        [ridges(), n("variant", "form3d.variant", seed=4, shift=600.0)],
        ["ground.height -> variant.height"], ("variant", "height")),
    "form3d.volume_displace": ex(
        "Pushes a scarp's wall sideways so it bulges.",
        [peak(kind="scarp", size=1200.0, height=300.0),
         n("displace", "form3d.volume_displace", amplitude=25.0, scale=60.0, steep_only=1.0)],
        ["ground.height -> displace.height"], ("displace", "height"), world=WORLD_2K),

    # --- ice -----------------------------------------------------------------------------
    "ice.ice_carve": ex(
        "Glaciers carve U-shaped valleys into the ridges.",
        [ridges(amplitude=1600.0, base=300.0), n("carve", "ice.ice_carve")],
        ["ground.height -> carve.height"], ("carve", "height"), world=WORLD_16K),
    "ice.ice_flow": ex(
        "Ice above 1200 m flows down the valleys; shown is where ice lies.",
        [ridges(amplitude=1600.0, base=300.0), n("flow", "ice.ice_flow", ela=1200.0)],
        ["ground.height -> flow.height"], ("flow", "ice"), world=WORLD_16K),
    "ice.pack_ice": ex(
        "Plates of floating ice on the sea around an island.",
        [island(), n("pack", "ice.pack_ice", plate_size=250.0)],
        ["ground.height -> pack.height"], ("pack", "height"), world=WORLD_COAST),

    # --- import --------------------------------------------------------------------------
    "import.import": ex(
        "Reads a 16-bit heightmap and maps it to 0 .. 1200 m.",
        [n("import", "import.import", file=SAMPLE_HEIGHTMAP, high=1200.0)], [],
        ("import", "height")),

    # --- landform ------------------------------------------------------------------------
    "landform.landform": ex(
        "A mountain range across the middle of the world.",
        [peak(name="landform", kind="range", size=6000.0)], [], ("landform", "height")),
    "landform.plane": ex(
        "A plane at 500 m, tilted by 6 degrees towards the east.",
        [n("plane", "landform.plane", tilt=6.0, direction=90.0)], [], ("plane", "height")),
    "landform.volcano": ex(
        "A steep volcano with a crater, gullies and three small cones.",
        [volcano(name="volcano")], [], ("volcano", "height")),
    "landform.lava_flow": ex(
        "The Heat output: lava runs from the crater of a volcano down its sides. White is hot.",
        [volcano(), n("lava", "landform.lava_flow", flows=5, length=2600.0, width=260.0)],
        ["ground.height -> lava.height", "ground.crater -> lava.vents"], ("lava", "heat")),

    # --- life ----------------------------------------------------------------------------
    "life.fragment_scatter": ex(
        "Boulders and blocks on the steep ground of a small mesa.",
        [peak(kind="tableland", size=220.0, height=45.0),
         n("fragments", "life.fragment_scatter", spacing=6.0, size=4.0)],
        ["ground.height -> fragments.height"], ("fragments", "height"), world=WORLD_500),
    "life.habitat_layers": ex(
        "Tree, shrub and grass layers (the built-in table); shown is the tree layer.",
        [peak(size=6000.0, height=2600.0), n("habitat", "life.habitat_layers", spacing=40.0)],
        ["ground.height -> habitat.height"], ("habitat", "layer_0"), world=WORLD_16K),
    "life.mask_collector": ex(
        "Collects the snow and water masks into one set; each key gets its own colour.",
        [peak(), n("snow", "aeolian.snow_cover", snow_line=800.0, transition=200.0),
         n("water", "water.water_bodies"), n("collect", "life.mask_collector")],
        ["ground.height -> snow.height", "ground.height -> water.height",
         "snow.masks -> collect.masks", "water.masks -> collect.masks_2"],
        ("collect", "masks")),
    "life.mask_split": ex(
        "Takes the snow mask out of the mask set of Snow Cover.",
        [peak(), n("snow", "aeolian.snow_cover", snow_line=800.0, transition=200.0),
         n("split", "life.mask_split")],
        ["ground.height -> snow.height", "snow.masks -> split.masks"], ("split", "snow")),
    "life.plant_cover": ex(
        "Temperate forest, shrubs and grass by height, slope and moisture.",
        [peak(size=6000.0, height=2600.0), n("plants", "life.plant_cover", spacing=40.0)],
        ["ground.height -> plants.height"], ("plants", "color"), world=WORLD_16K),
    "life.rock_scatter": ex(
        "Rocks at the foot of a small mesa's cliffs; drawn as points over the hillshade.",
        [peak(kind="tableland", size=220.0, height=45.0),
         n("rocks", "life.rock_scatter", spacing=8.0, size=4.0, amount=1.0)],
        ["ground.height -> rocks.height"], ("rocks", "points"), world=WORLD_500,
        backdrop=("rocks", "height")),

    # --- paint ---------------------------------------------------------------------------
    "paint.paint_mask": ex(
        "A painted mask (forest strokes), feathered by 300 m.",
        [n("paint", "paint.paint_mask", feather=300.0)], [], ("paint", "mask"),
        world=WORLD_16K, resources={"paint": FOREST_STROKES}),
    "paint.sketch_height": ex(
        "A mountain range sketched with a few strokes, then made natural.",
        [n("sketch", "paint.sketch_height", base=300.0, profile="sharp", naturalize=0.5,
           detail_size=2000.0, seed=11)], [], ("sketch", "height"),
        world=WORLD_16K, resources={"sketch": RANGE_STROKES}),

    # --- path ----------------------------------------------------------------------------
    "path.contour_surface": ex(
        "The smoothest surface through three contour loops at 200, 500 and 800 m.",
        [n("contours", "path.path",
           paths=paths(curve(blob(4096, 4096, 3200, lobes=3), True, 200.0),
                       curve(blob(4300, 4000, 2000, lobes=2), True, 500.0),
                       curve(blob(4500, 3900, 800, lobes=4), True, 800.0))),
         n("surface", "path.contour_surface")],
        ["contours.path -> surface.contours"], ("surface", "height")),
    "path.distance_field": ex(
        "Distance to a winding curve, up to 1 km.",
        [n("curve", "path.path", paths=paths(curve(
            [(800, 1500), (2500, 3200), (4000, 2600), (5600, 4800), (7400, 6600)]))),
         n("distance", "path.distance_field")],
        ["curve.path -> distance.path"], ("distance", "distance")),
    "path.flatten_area": ex(
        "Levels a building pad into the hills, with banks.",
        [hills(), n("pad", "path.path",
                    paths=paths(curve(blob(4096, 4096, 1300, wobble=0.1), True))),
         n("flatten", "path.flatten_area")],
        ["ground.height -> flatten.height", "pad.path -> flatten.area"],
        ("flatten", "height")),
    "path.path": ex(
        "Two curves drawn by hand: an open trail and a closed loop.",
        [n("path", "path.path", paths=paths(
            curve([(900, 1200), (2600, 3600), (4300, 3000), (6000, 5600), (7200, 7000)]),
            curve(blob(5600, 2200, 1100), True)))], [], ("path", "path")),
    "path.path_offset": ex(
        "Two parallel curves 400 m to each side of a trail.",
        [n("trail", "path.path", paths=paths(curve(
            [(900, 1200), (2600, 3600), (4300, 3000), (6000, 5600), (7200, 7000)]))),
         n("offset", "path.path_offset", distance=400.0, sides="both")],
        ["trail.path -> offset.path"], ("offset", "path")),
    "path.path_resample": ex(
        "Knots every 600 m along the curve.",
        [n("trail", "path.path", paths=paths(curve(
            [(900, 1200), (2600, 3600), (4300, 3000), (6000, 5600), (7200, 7000)]))),
         n("resample", "path.path_resample", spacing=600.0)],
        ["trail.path -> resample.path"], ("resample", "path")),
    "path.path_roughen": ex(
        "A straight line made to meander like a river.",
        [n("trail", "path.path", paths=paths(curve([(600, 4096), (7600, 4096)]))),
         n("roughen", "path.path_roughen", mode="meander", amplitude=500.0,
           wavelength=1800.0)],
        ["trail.path -> roughen.path"], ("roughen", "path")),
    "path.profile_sweep": ex(
        "Sweeps a round ridge 200 m high along a curve over the hills.",
        [hills(amplitude=200.0), n("trail", "path.path", paths=paths(curve(
            [(900, 1200), (2600, 3600), (4300, 3000), (6000, 5600), (7200, 7000)]))),
         n("sweep", "path.profile_sweep", shape="round", width=600.0, height=200.0,
           mode="add")],
        ["ground.height -> sweep.base", "trail.path -> sweep.path"], ("sweep", "height")),
    "path.region_mask": ex(
        "The inside of a closed loop as a mask, feathered by 150 m.",
        [n("loop", "path.path", paths=paths(curve(blob(4096, 4096, 2600), True))),
         n("region", "path.region_mask", feather=150.0)],
        ["loop.path -> region.path"], ("region", "mask")),

    # --- render --------------------------------------------------------------------------
    "render.camera_view": ex(
        "A camera over the island; the picture shows the colour it passes on (Render makes "
        "the camera picture).",
        [island(), palette(), n("camera", "render.camera_view", width=640, height=400)],
        ["ground.height -> colour.value", "ground.height -> camera.height",
         "colour.color -> camera.color"], ("camera", "color"), world=WORLD_COAST),
    "render.light_bake": ex(
        "Sun, sky and one bounce baked onto the natural colours.",
        [peak(), palette(), n("bake", "render.light_bake")],
        ["ground.height -> colour.value", "ground.height -> bake.height",
         "colour.color -> bake.color"], ("bake", "combined")),
    "render.relief_shade": ex(
        "A map relief shade from the north-west over the natural colours.",
        [peak(), palette(), n("shade", "render.relief_shade", exaggeration=4.0, strength=1.0)],
        ["ground.height -> colour.value", "ground.height -> shade.height",
         "colour.color -> shade.color"], ("shade", "color")),

    # --- rock ----------------------------------------------------------------------------
    "rock.branching_gullies": ex(
        "Branching gullies cut into the slopes of a dome.",
        [peak(kind="dome", size=1500.0, height=300.0),
         n("gullies", "rock.branching_gullies", depth=15.0, spacing=200.0)],
        ["ground.height -> gullies.height"], ("gullies", "height"), world=WORLD_2K),
    "rock.gully_carve": ex(
        "Parallel gullies run down the steep slopes.",
        [peak(kind="dome", size=1500.0, height=300.0),
         n("gullies", "rock.gully_carve", depth=10.0, spacing=80.0)],
        ["ground.height -> gullies.height"], ("gullies", "height"), world=WORLD_2K),
    "rock.rock_masses": ex(
        "Faceted rock masses stand out of a gentle slope.",
        [hills(period=1500.0, amplitude=150.0, base=100.0),
         n("rocks", "rock.rock_masses", spacing=200.0, height=40.0)],
        ["ground.height -> rocks.height"], ("rocks", "height"), world=WORLD_2K),

    # --- route ---------------------------------------------------------------------------
    "route.road_network": ex(
        "Roads link nine towns over the hills. The big towns are linked first; the roads of "
        "the small towns join them.",
        [hills(period=2500.0, amplitude=300.0, base=200.0),
         n("network", "route.road_network",
           drawn_towns=towns((1200, 1500, 20.0), (6900, 6600, 20.0), (6600, 1400, 8.0),
                             (1500, 6800, 8.0), (4100, 4000, 5.0), (2900, 2500, 2.0),
                             (5200, 5600, 2.0), (2600, 5300, 1.0), (5900, 2900, 1.0)))],
        ["ground.height -> network.height"], ("network", "roads"),
        backdrop=("ground", "height")),
    "route.route_grade": ex(
        "A road over the hills: graded, with cuts and fills.",
        [hills(period=1500.0, amplitude=120.0, base=100.0),
         n("route", "path.path", paths=paths(curve([(150, 300), (700, 900), (1300, 800),
                                                    (1900, 1750)]))),
         n("road", "route.route_grade", width=24.0, shoulder=3.0)],
        ["ground.height -> road.height", "route.path -> road.route"], ("road", "height"),
        world=WORLD_2K),

    # --- surface -------------------------------------------------------------------------
    "surface.deposit_smooth": ex(
        "Smooths the gentle slopes where sediment would settle; steep rock stays rough.",
        [ridges(period=800.0, amplitude=200.0, base=50.0),
         n("smooth", "surface.deposit_smooth", radius=40.0)],
        ["ground.height -> smooth.height"], ("smooth", "height"), world=WORLD_2K),
    "surface.fine_detail": ex(
        "Adds fine ridged detail to a smooth hill.",
        [peak(kind="dome", size=1500.0, height=300.0),
         n("detail", "surface.fine_detail", kind="ridged", scale=40.0, amplitude=4.0)],
        ["ground.height -> detail.height"], ("detail", "height"), world=WORLD_2K),
    "surface.rock_joints": ex(
        "Two sets of joints split the rock into blocks.",
        [peak(kind="dome", size=1500.0, height=300.0),
         n("joints", "surface.rock_joints", spacing=60.0, crack_depth=6.0)],
        ["ground.height -> joints.height"], ("joints", "height"), world=WORLD_2K),
    "surface.rock_layers": ex(
        "Hard and soft layers make ledges on the slopes.",
        [peak(kind="dome", size=1500.0, height=300.0),
         n("layers", "surface.rock_layers", thickness=25.0)],
        ["ground.height -> layers.height"], ("layers", "height"), world=WORLD_2K),
    "surface.step_terraces": ex(
        "Terraces 20 m high with sharp edges.",
        [peak(kind="dome", size=1500.0, height=300.0),
         n("terraces", "surface.step_terraces", step=20.0)],
        ["ground.height -> terraces.height"], ("terraces", "height"), world=WORLD_2K),
    "surface.surface_style": ex(
        "The Desert rock style: layers, joints and weathering in one node.",
        [peak(kind="dome", size=1500.0, height=300.0),
         n("style", "surface.surface_style", style="desert_rock", scale=40.0)],
        ["ground.height -> style.height"], ("style", "height"), world=WORLD_2K),

    # --- water ---------------------------------------------------------------------------
    "water.coastline_shaper": ex(
        "Gives the island a shoreface, a beach berm and a shelf.",
        [island(), n("coast", "water.coastline_shaper")],
        ["ground.height -> coast.height"], ("coast", "height"), world=WORLD_COAST),
    "water.river_channel": ex(
        "A river that follows the valley, with lakes in the hollows; shown is the water mask.",
        [hills(amplitude=300.0), n("river", "water.river_channel", width=60.0, depth=5.0,
                                   max_cut=30.0, meander_steps=400, belt=500.0)],
        ["ground.height -> river.height"], ("river", "water")),
    "water.water_bodies": ex(
        "Lakes in the basins and streams along the valleys.",
        [hills(), n("water", "water.water_bodies")],
        ["ground.height -> water.height"], ("water", "water")),
    "water.water_flow": ex(
        "An hour of heavy rain: the water runs into streams and fills the hollows.",
        [hills(), n("flow", "water.water_flow", duration=3600.0, wet_depth=0.2)],
        ["ground.height -> flow.height"], ("flow", "water")),

    # --- weather -------------------------------------------------------------------------
    "weather.mineral_staining": ex(
        "Iron streaks run down the steep faces below their sources.",
        [ridges(period=800.0, amplitude=200.0, base=50.0), palette(),
         n("stain", "weather.mineral_staining")],
        ["ground.height -> colour.value", "ground.height -> stain.height",
         "colour.color -> stain.color"], ("stain", "color"), world=WORLD_2K),
    "weather.pigment_transport": ex(
        "Water carries the colour of the rock down into the valleys.",
        [ridges(), n("erosion", "erosion.hydraulic_erosion"),
         n("colour", "color.palette_map", colors=stops((0.0, (0.25, 0.12, 0.05)),
                                                        (0.5, (0.45, 0.40, 0.32)),
                                                        (1.0, (0.70, 0.68, 0.62)))),
         n("pigment", "weather.pigment_transport")],
        ["ground.height -> erosion.height", "erosion.height -> colour.value",
         "colour.color -> pigment.color", "erosion.height -> pigment.height",
         "erosion.wear -> pigment.wear", "erosion.deposit -> pigment.deposit"],
        ("pigment", "color")),
}


# ---------------------------------------------------------------------------------------------
# Spec writing.

def value_text(v):
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, float):
        return repr(v)
    if isinstance(v, int):
        return str(v)
    if isinstance(v, str):
        return v if v.isidentifier() else json.dumps(v)
    return json.dumps(v, separators=(",", ":"))


def node_index(example, name):
    """Id of a node in the made project: nodes are numbered in spec order."""
    return [x["name"] for x in example["nodes"]].index(name)


def show_setting(example):
    node, port = example["show"]
    show = {"node": node_index(example, node), "port": port}
    if example["backdrop"]:
        bnode, bport = example["backdrop"]
        show["backdrop"] = {"node": node_index(example, bnode), "port": bport}
    return show


def spec_text(type_id, example):
    (x0, y0, x1, y1), (lo, hi), sea = example["world"]
    lines = [
        "# Terrane graph spec (docs/dev/graph-spec.md). Written by assets/examples/src/"
        "examples.py; edit that file.",
        "terrane-spec 1",
        f"name {json.dumps('Example: ' + type_id)}",
        f"world rect {x0} {y0} {x1} {y1}",
        f"world height {lo} {hi}",
        f"world sea {sea}",
        "world seed 0",
        "settings " + json.dumps({SHOW_SETTING: show_setting(example)}, separators=(",", ":")),
        "",
    ]
    for node in example["nodes"]:
        lines.append(f"{node['name']}: {node['type']}")
        for k, v in node["params"].items():
            lines.append(f"  {k} = {value_text(v)}")
        if node["name"] in example["resources"]:
            lines.append("  strokes = 1")
        if node["name"] == example["subject"]:
            lines.append(f"  note {json.dumps(example['note'])}")
        lines.append("")
    lines.extend(example["links"])
    return "\n".join(lines) + "\n"


def run(cmd):
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit(f"failed: {' '.join(map(str, cmd))}\n{r.stderr}")
    return r


def attach_strokes(project_path, strokes):
    """Copies a paint stroke resource of the N05 fixture next to the project and lists it in
    the project file under id 1 (the fixture's entry, with its hash)."""
    file_name, display_name = strokes
    fixture = json.loads(PAINT_FIXTURE.with_suffix(".terrane").read_text())
    entry = next(r for r in fixture["resources"] if r["file"] == file_name)
    assets = project_path.with_suffix(".assets")
    assets.mkdir(exist_ok=True)
    shutil.copyfile(PAINT_FIXTURE / file_name, assets / file_name)
    project = json.loads(project_path.read_text())
    project["resources"] = [dict(entry, id=1, name=display_name)]
    project_path.write_text(json.dumps(project, indent=2, sort_keys=True) + "\n")


def check_subject(type_id, example):
    subject = next(x for x in example["nodes"] if x["name"] == example["subject"])
    if subject["type"] != type_id:
        sys.exit(f"{type_id}: the subject node has the type {subject['type']}")


def example_path(type_id):
    """The example project of a node type: `<type id>.terrane` in the examples folder."""
    return EXAMPLES_DIR / f"{type_id}.terrane"


def make(terrane, chosen):
    with tempfile.TemporaryDirectory() as tmp:
        for type_id in chosen:
            example = EXAMPLES[type_id]
            check_subject(type_id, example)
            src = Path(tmp) / f"{type_id}.tspec"
            src.write_text(spec_text(type_id, example))
            out = example_path(type_id)
            run([terrane, "spec", "make", str(src), "--out", str(out), "--force"])
            for strokes in example["resources"].values():
                attach_strokes(out, strokes)
            print(f"made {out.name}")


# ---------------------------------------------------------------------------------------------
# Docs pages.

DOCS = ROOT / "docs/nodes"
EXAMPLE_BLOCK = re.compile(r"<!-- example: (\S+) -->\n.*?<!-- /example -->\n\n?", re.S)


def example_block(type_id, label):
    note = EXAMPLES[type_id]["note"]
    return (f"<!-- example: {type_id} -->\n"
            f"![{label} example](examples/{type_id}.png)\n\n"
            f"*Example (`assets/examples/{type_id}.terrane`): {note}*\n"
            "<!-- /example -->\n\n")


def heading_end(text, label):
    """Index just after the blank line that follows the node's `## ` heading: the heading that
    is the label, else one that starts with it, else one that holds it as a word. A page
    without such a heading (one node per page) gets the block before its first `## ` heading."""
    word = re.escape(label)
    for heading in (word, word + r"\b.*", r".*\b" + word + r"\b.*"):
        m = re.compile(r"^## " + heading + r"\n\n", re.M).search(text)
        if m:
            return m.end()
    m = re.compile(r"^(?=## )", re.M).search(text)
    if not m:
        sys.exit(f"no place for the {label} example")
    return m.end()


def docs(terrane):
    labels = {t: spec["label"] for t, spec in registry(terrane).items()}
    by_pack = {}
    for type_id in sorted(EXAMPLES):
        by_pack.setdefault(type_id.split(".")[0], []).append(type_id)
    for pack, type_ids in by_pack.items():
        page = DOCS / f"{pack}.md"
        text = EXAMPLE_BLOCK.sub("", page.read_text())
        for type_id in type_ids:
            at = heading_end(text, labels[type_id])
            text = text[:at] + example_block(type_id, labels[type_id]) + text[at:]
        page.write_text(text)
        print(f"docs/nodes/{pack}.md: {len(type_ids)} example(s)")


def registry(terrane):
    nodes = json.loads(run([terrane, "nodes"]).stdout)["nodes"]
    return {node["type_id"]: node for node in nodes}


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("command", choices=["make", "docs"])
    p.add_argument("--terrane", default=str(ROOT / "target/release/terrane"))
    p.add_argument("--only", default="", help="comma-separated type ids")
    a = p.parse_args()
    chosen = [t for t in a.only.split(",") if t] or sorted(EXAMPLES)
    unknown = [t for t in chosen if t not in EXAMPLES]
    if unknown:
        sys.exit(f"no example for {', '.join(unknown)}")
    if a.command == "docs":
        docs(a.terrane)
    else:
        make(a.terrane, chosen)


if __name__ == "__main__":
    main()
