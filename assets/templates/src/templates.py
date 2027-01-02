#!/usr/bin/env python3
"""Sources of the Terrane templates (package D3, plan section 4 "Onboarding").

Each template is written here as a list of steps. A step becomes one titled frame on the graph
canvas (document setting `graph.frames`); its nodes are stacked in one column of the frame. The
frames of the four map templates (`maps.py`) can have more columns, in the order of the wires,
and their document setting `guide.graph` says which node has which key of the lesson.
Every node carries a short note (HL13) that says what to change first. The script writes the
compact graph spec of each template (`src/<slug>.tspec`, docs/dev/graph-spec.md) and turns it
into the template document with `terrane spec make` (`../<slug>.terrane`).

    python3 assets/templates/src/templates.py make   [--terrane PATH] [--only SLUG,...]
    python3 assets/templates/src/templates.py thumbs [--terrane PATH] [--res 1024] [--only ...]
                                                     [--big DIR]

`make` also draws the sample image of the Imported Heightmap template. `thumbs` adds a Camera
View to a temporary copy of each template whose Global nodes simulate at `--res` (as a Draft 1K
build), renders it with `terrane render` and writes the thumbnail `../<slug>.png`
(`THUMB_SIZE`); `--big DIR` keeps the full render too. The test
`crates/terrane-nodes/tests/templates.rs` checks the documents and evaluates them. Only node
labels of docs/names.md are used: nodes keep the label of their type.
"""

import argparse
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from maps import MAPS

HERE = Path(__file__).resolve().parent
TEMPLATES = HERE.parent
ROOT = TEMPLATES.parent.parent

# Canvas layout, in graph canvas units (crates/panels/terrane-panel-graph/src/model.rs).
CARD_W = 184.0
HEADER_H = 26.0
ROW_H = 20.0
PAD = 6.0
INFO_H = 18.0
FRAME_MARGIN = 24.0  # frames.rs MARGIN
FRAME_TITLE_H = 28.0  # frames.rs TITLE_H
STEP_GAP = 72.0  # free canvas between two frames
COLUMN_GAP = 56.0  # free canvas between two columns of one frame
NODE_GAP = 40.0  # free canvas between two cards of one frame

# The sample image of the Imported Heightmap template, relative to the templates folder (the
# app's template loader resolves it there), and the size it is written at.
HEIGHTMAP_FILE = "imported-heightmap.files/heightmap.png"
HEIGHTMAP_RES = 512

# Thumbnail of the template grid: the render size and the stored size, in pixels.
RENDER_SIZE = (768, 480)
THUMB_SIZE = (384, 240)


def stops(*pairs):
    """A gradient value from (position, (r, g, b)) pairs in linear RGB; a fourth number is alpha."""
    return {"stops": [{"color": [*c, 1.0][:4], "pos": p} for p, c in pairs]}


def transform(rotate=0.0, scale=(1.0, 1.0), translate=(0.0, 0.0)):
    """A Transform2D value: degrees, scale factors and metres."""
    return {"rotate_deg": rotate, "scale": list(scale), "translate": list(translate)}


def polyline(*points, strength=None):
    """A Paths value with one open polyline through `points` (metres). `strength` gives each knot
    its own strength (1.0 when it is left out)."""
    knot = {"attrs": [0.0, 0.0, 0.0, 0.0], "corner": False, "elevation": None,
            "handle_in": [0.0, 0.0], "handle_out": [0.0, 0.0], "strength": 1.0, "width": 1.0}
    return {"paths": [{"closed": False, "kind": "Polyline",
                       "knots": [dict(knot, pos=[x, y], strength=k) for (x, y), k in
                                 zip(points, strength or [1.0] * len(points), strict=True)]}]}


def layer(name, mode="add", opacity=1.0, k=50.0, edge="extend", tf=None, z_scale=1.0):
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
        "z_scale": {"t": "Float", "v": z_scale},
    }


def node(key, type_id, note, /, **params):
    """A node: its name in the spec, its type id, its note and the parameters it changes."""
    return {"name": key, "type": type_id, "note": note, "params": params}


def output(key, port, file_name, note):
    """An Output node; colour goes to an 8-bit PNG (a PNG holds 16-bit grey, not colour)."""
    if port == "color":
        return node(key, "basic.output", note, port=port, name=file_name, depth="u8")
    return node(key, "basic.output", note, port=port, name=file_name)


# A file keeps the old defaults of Water Tint. These are the values of a node that a user adds.
NEW_WATER = {"river": "bright_lake", "lake": "bright_lake", "depth_shading": 1.0}


def colour_outputs():
    return [
        output("height_out", "height", "height", "Writes the height map when you build."),
        output("colour_out", "color", "colour", "Writes the colour map when you build."),
    ]


# ---------------------------------------------------------------------------------------------
# The templates. Keys: name (docs/names.md), world (rect, height, sea), steps, links, camera
# (Camera View parameters of the thumbnail render).

MOUNTAIN_RANGE = {
    "name": "Mountain Range",
    "world": {"rect": (0, 0, 16384, 16384), "height": (0, 4096), "sea": 0},
    "steps": [
        ("Shape", [
            node("hills", "basic.noise",
                 "Rolling ground the range stands on. Change Seed for other foothills.",
                 seed=5, period=6000.0, octaves=8, amplitude=500.0, base=150.0),
            node("range", "landform.landform",
                 "The main range. Turn it with Placement; Height sets the summits.",
                 kind="range", size=11000.0, height=2400.0, seed=3,
                 placement=transform(rotate=30.0)),
        ]),
        ("Erosion", [
            node("water", "erosion.hydraulic_erosion",
                 "Rivers cut valleys and leave fans. More Iterations cut deeper.",
                 iterations=40, seed=1),
            node("slopes", "erosion.thermal_erosion",
                 "Loose rock slides until slopes are stable.", iterations=60),
        ]),
        ("Snow and colour", [
            node("snow", "aeolian.snow_cover",
                 "Snow above the snow line; it slides off steep faces.",
                 snow_line=1700.0, transition=300.0),
            node("colour", "color.palette_map",
                 "Natural colours from height, slope and the river flow.",
                 mode="natural", range="world"),
        ]),
        ("Outputs", colour_outputs()),
    ],
    "links": [
        "hills.height -> range.base",
        "range.height -> water.height",
        "water.height -> slopes.height",
        "slopes.height -> snow.height",
        "snow.height -> colour.value",
        "water.flow -> colour.flow",
        "snow.height -> height_out.height",
        "colour.color -> colour_out.color",
    ],
    "render": ("snow.height", "colour.color"),
    "camera": {"view_azimuth": 210.0, "view_elevation": 32.0, "distance": 1.15},
}

CANYON = {
    "name": "Canyon",
    "world": {"rect": (0, 0, 8192, 8192), "height": (0, 2048), "sea": 0},
    "steps": [
        ("Shape", [
            node("plateau", "basic.noise",
                 "The flat high ground the canyon cuts into.",
                 seed=4, period=6000.0, octaves=6, amplitude=60.0, base=900.0),
            node("gorge", "landform.landform",
                 "The canyon. Placement turns and stretches it; Height is its depth.",
                 kind="gorge", size=7000.0, height=600.0, seed=8, irregularity=0.35,
                 placement=transform(rotate=20.0, scale=(1.0, 0.75))),
        ]),
        ("Rock", [
            node("strata", "surface.rock_layers",
                 "Hard and soft beds; the hard beds stand out as ledges.", thickness=25.0),
            node("benches", "surface.step_terraces",
                 "Steps the walls into benches.", step=40.0, sharpness=0.6),
            node("gullies", "rock.gully_carve",
                 "Small gullies down the walls.", depth=10.0),
        ]),
        ("Colour", [
            node("colour", "color.palette_map",
                 "Banded red rock from the floor to the rim. Change the stops in Colors.",
                 colors=stops(
                     (0.0, (0.30, 0.14, 0.06)), (0.15, (0.50, 0.22, 0.09)),
                     (0.30, (0.72, 0.38, 0.18)), (0.45, (0.55, 0.26, 0.11)),
                     (0.60, (0.80, 0.50, 0.28)), (0.75, (0.62, 0.32, 0.15)),
                     (0.90, (0.78, 0.42, 0.20)), (1.0, (0.70, 0.36, 0.17)))),
        ]),
        ("Outputs", colour_outputs()),
    ],
    "links": [
        "plateau.height -> gorge.base",
        "gorge.height -> strata.height",
        "strata.height -> benches.height",
        "benches.height -> gullies.height",
        "gullies.height -> colour.value",
        "gullies.height -> height_out.height",
        "colour.color -> colour_out.color",
    ],
    "render": ("gullies.height", "colour.color"),
    "camera": {"view_azimuth": 110.0, "view_elevation": 40.0, "distance": 1.0},
}

DUNE_FIELD = {
    "name": "Dune Field",
    "world": {"rect": (0, 0, 8192, 8192), "height": (0, 1024), "sea": 0},
    "steps": [
        ("Ground", [
            node("floor", "basic.noise",
                 "The desert floor under the sand.",
                 seed=9, period=5000.0, octaves=5, amplitude=80.0, base=200.0),
        ]),
        ("Sand", [
            node("dunes", "aeolian.wind_sand",
                 "Wind builds dunes. Wind from sets the direction; Sand depth the dune size.",
                 sand_depth=15.0, iterations=300, seed=2),
        ]),
        ("Colour", [
            node("colour", "color.palette_map",
                 "Sand colours from dark troughs to bright crests.",
                 colors=stops((0.0, (0.55, 0.38, 0.22)), (0.5, (0.82, 0.64, 0.40)),
                              (1.0, (0.95, 0.85, 0.65)))),
        ]),
        ("Outputs", colour_outputs()),
    ],
    "links": [
        "floor.height -> dunes.height",
        "dunes.height -> colour.value",
        "dunes.height -> height_out.height",
        "colour.color -> colour_out.color",
    ],
    "render": ("dunes.height", "colour.color"),
    "camera": {"view_azimuth": 220.0, "view_elevation": 30.0, "distance": 1.1},
}

RIVER_VALLEY = {
    "name": "River Valley",
    "world": {"rect": (0, 0, 8192, 8192), "height": (0, 2048), "sea": 0},
    "steps": [
        ("Shape", [
            node("hills", "basic.noise",
                 "The hills on both sides of the valley.",
                 seed=12, period=3000.0, octaves=7, amplitude=250.0, base=500.0),
            node("course", "path.path",
                 "The course of the valley and the river. Edit it with the Path tool.",
                 # The valley gets deeper to the east, so the river runs through all of it.
                 paths=polyline((-3000.0, 1200.0), (2400.0, 3600.0), (5200.0, 3000.0),
                                (11000.0, 6600.0), strength=(0.5, 0.85, 1.15, 1.7))),
            node("valley", "path.profile_sweep",
                 "Sweeps a broad valley along the course. Width (half the valley) and "
                 "Height (its depth, below zero) set its size.",
                 shape="ridge", width=1800.0, height=-280.0, caps="flat"),
        ]),
        ("Erosion", [
            node("water", "erosion.hydraulic_erosion",
                 "Side streams cut into the hills.", iterations=30, seed=4),
        ]),
        ("River", [
            node("river", "water.river_channel",
                 "The river follows the main valley and grows bends. Connect the course to "
                 "Guide to lead it along the path instead.",
                 width=50.0, depth=4.0, floodplain=250.0, valley=800.0, seed=3,
                 max_cut=30.0, meander_steps=400, belt=500.0),
            node("lakes", "water.water_bodies",
                 "Fills the river and the hollows with water.", sea="none", min_area=0.3),
        ]),
        ("Colour", [
            node("colour", "color.palette_map",
                 "Natural colours from height, slope and the river flow.",
                 mode="natural", range="land"),
            node("depth", "basic.field_math",
                 "Joins the river's water with the lakes' water.", operation="max"),
            node("tint", "color.water_tint",
                 "Colours the water by its depth.", **NEW_WATER),
        ]),
        ("Outputs", colour_outputs()),
    ],
    "links": [
        "hills.height -> valley.base",
        "course.path -> valley.path",
        "valley.height -> water.height",
        "water.height -> river.height",
        "river.height -> lakes.height",
        "lakes.height -> colour.value",
        "water.flow -> colour.flow",
        "colour.color -> tint.color",
        "lakes.water_depth -> depth.a",
        "river.water_depth -> depth.b",
        "depth.height -> tint.water_depth",
        "lakes.water_type -> tint.water_type",
        "lakes.height -> height_out.height",
        "tint.color -> colour_out.color",
    ],
    "render": ("lakes.height", "tint.color"),
    "camera": {"view_azimuth": 160.0, "view_elevation": 58.0, "distance": 1.0},
}

ISLAND_AND_COAST = {
    "name": "Island and Coast",
    "world": {"rect": (0, 0, 16384, 16384), "height": (-1000, 2000), "sea": 0},
    "steps": [
        ("Shape", [
            node("seabed", "basic.noise",
                 "The sea floor around the island.",
                 seed=21, period=5000.0, octaves=6, amplitude=200.0, base=-300.0),
            node("island", "landform.landform",
                 "The island. Size and Height shape it; change Seed for another outline.",
                 kind="isle", size=9000.0, height=1000.0, seed=6),
        ]),
        ("Erosion", [
            node("water", "erosion.hydraulic_erosion",
                 "Streams cut the slopes and carry sand to the shore.",
                 iterations=30, seed=2),
        ]),
        ("Coast", [
            node("shore", "water.coastline_shaper",
                 "Shapes beaches and a shelf along the sea level."),
            node("sea", "water.water_bodies",
                 "The sea at the world's sea level, plus lakes inland."),
        ]),
        ("Colour", [
            node("colour", "color.palette_map",
                 "Natural colours with beaches near the sea level.",
                 mode="natural", range="land"),
            node("tint", "color.water_tint",
                 "Colours the sea and the lakes by their depth.", **NEW_WATER),
        ]),
        ("Outputs", colour_outputs()),
    ],
    "links": [
        "seabed.height -> island.base",
        "island.height -> water.height",
        "water.height -> shore.height",
        "shore.height -> sea.height",
        "sea.height -> colour.value",
        "water.flow -> colour.flow",
        "colour.color -> tint.color",
        "sea.water_depth -> tint.water_depth",
        "sea.water_type -> tint.water_type",
        "sea.height -> height_out.height",
        "tint.color -> colour_out.color",
    ],
    "render": ("sea.height", "tint.color"),
    "camera": {"view_azimuth": 200.0, "view_elevation": 40.0, "distance": 1.2},
}

VOLCANO_ISLAND = {
    # Words: docs/dev/v127/approve.md
    "name": "Volcano Island",
    "world": {"rect": (0, 0, 16384, 16384), "height": (-1000, 2600), "sea": 0},
    "steps": [
        ("Shape", [
            node("seabed", "basic.noise",
                 "The sea floor. The volcano stands on it.",
                 seed=21, period=5000.0, octaves=6, amplitude=140.0, base=-170.0),
            node("volcano", "landform.volcano",
                 "The volcano. Change Shape for another kind, and Seed for other valleys.",
                 shape="steep_cone", size=6800.0, natural_height=False, height=2300.0,
                 gullies=0.8, breach=0.3, seed=3),
        ]),
        ("Erosion", [
            node("water", "erosion.hydraulic_erosion",
                 "Rain cuts valleys into the sides. The lava comes later, so it stays fresh.",
                 iterations=30, seed=2),
        ]),
        ("Lava", [
            node("lava", "landform.lava_flow",
                 "Lava runs out of the crater. Runny and Length change its streams.",
                 flows=9, length=8000.0, width=330.0, thickness=22.0, runny=0.8,
                 crater_lake=0.6),
        ]),
        ("Water", [
            node("sea", "water.water_bodies",
                 "The sea around the island. The Lava wire keeps water out of the crater."),
        ]),
        ("Color", [
            node("color", "color.palette_map",
                 "Natural colors of the ground, from the sea to the top.",
                 mode="natural", range="land"),
            node("tint", "color.water_tint",
                 "Colors the sea by its depth.", **NEW_WATER),
            node("glow", "color.lava_tint",
                 "Colors the lava. Glow makes more of it hot."),
        ]),
        ("Outputs", [
            output("height_out", "height", "height", "Writes the height map when you build."),
            output("color_out", "color", "color", "Writes the color map when you build."),
        ]),
    ],
    "links": [
        "seabed.height -> volcano.base",
        "volcano.height -> water.height",
        "water.height -> lava.height",
        "volcano.crater -> lava.vents",
        "lava.height -> sea.height",
        "lava.lava -> sea.lava",
        "sea.height -> color.value",
        "water.flow -> color.flow",
        "color.color -> tint.color",
        "sea.water_depth -> tint.water_depth",
        "sea.water_type -> tint.water_type",
        "tint.color -> glow.color",
        "lava.lava -> glow.lava",
        "lava.heat -> glow.heat",
        "lava.steam -> glow.steam",
        "sea.height -> height_out.height",
        "glow.color -> color_out.color",
    ],
    "render": ("sea.height", "glow.color"),
    "camera": {"view_azimuth": 200.0, "view_elevation": 44.0, "distance": 1.1},
}

ISLAND_WITH_CLIMATE = {
    "name": "Island with climate",
    "world": {"rect": (0, 0, 204800, 204800), "height": (-2000, 3000), "sea": 0},
    "steps": [
        ("Shape", [
            node("seabed", "basic.noise",
                 "The sea floor around the island.",
                 seed=21, period=50000.0, octaves=6, amplitude=500.0, base=-900.0),
            node("island", "landform.landform",
                 "A mountain island in a 200 km sea. Change Seed for another outline.",
                 kind="isle", size=115000.0, height=2800.0, irregularity=0.7,
                 irregularity_scale=25000.0, warp_amount=0.6, warp_scale=30000.0,
                 detail_scale=12000.0, roughness=0.6,
                 placement=transform(rotate=15.0, scale=(0.55, 1.0)), seed=6),
        ]),
        ("Climate", [
            node("climate", "climate.climate",
                 "One year of weather. Latitude and Wind change where the rain falls.",
                 latitude=45.0),
        ]),
        ("Erosion", [
            node("water", "erosion.hydraulic_erosion",
                 "The climate's rain mask: rivers cut deeper on the wet side.",
                 iterations=30, seed=2),
            node("snow", "aeolian.snow_cover",
                 "The climate's snowfall mask decides where snow lies.",
                 snow_line=600.0, transition=600.0),
        ]),
        ("Coast and colour", [
            node("sea", "water.water_bodies",
                 "The sea at the world's sea level, plus lakes inland."),
            node("colour", "color.palette_map",
                 "Natural colours with beaches near the sea level.",
                 mode="natural", range="world"),
            node("tint", "color.water_tint",
                 "Colours the sea and the lakes by their depth.", **NEW_WATER),
        ]),
        ("Outputs", colour_outputs() + [
            output("climate_out", "color", "climate",
                   "Writes the climate map (Map of the Climate node) when you build."),
        ]),
    ],
    "links": [
        "seabed.height -> island.base",
        "island.height -> climate.height",
        "island.height -> water.height",
        "climate.rain_mask -> water.rain",
        "water.height -> snow.height",
        "climate.snowfall_mask -> snow.snowfall",
        "snow.height -> sea.height",
        "sea.height -> colour.value",
        "water.flow -> colour.flow",
        "colour.color -> tint.color",
        "sea.water_depth -> tint.water_depth",
        "sea.water_type -> tint.water_type",
        "sea.height -> height_out.height",
        "tint.color -> colour_out.color",
        "climate.map -> climate_out.color",
    ],
    "render": ("sea.height", "tint.color"),
    "camera": {"view_azimuth": 200.0, "view_elevation": 40.0, "distance": 1.2},
}

GLACIAL_VALLEY = {
    "name": "Glacial Valley",
    "world": {"rect": (0, 0, 16384, 16384), "height": (0, 4096), "sea": 0},
    "steps": [
        ("Shape", [
            node("mountains", "basic.noise",
                 "Sharp mountains for the ice to carve.",
                 kind="ridged", seed=31, period=10000.0, octaves=6, amplitude=2400.0,
                 base=600.0),
        ]),
        ("Ice", [
            node("carve", "ice.ice_carve",
                 "Past glaciers widen the valleys into U shapes and leave moraines."),
            node("slopes", "erosion.thermal_erosion",
                 "Loose rock slides off the steep valley walls.", iterations=40),
            node("glacier", "ice.ice_flow",
                 "Today's glaciers. Lower ELA for more ice.", ela=2200.0),
        ]),
        ("Snow and colour", [
            node("snow", "aeolian.snow_cover",
                 "Snow above the snow line.", snow_line=2600.0, transition=300.0),
            node("colour", "color.palette_map",
                 "Natural colours from height and slope.", mode="natural", range="world"),
            node("ice_colour", "color.palette_map",
                 "Glacier ice: blue where it is deep, white where it is thin.",
                 range="auto", reverse=True, colors=stops(
                     (0.0, (0.35, 0.55, 0.75)), (1.0, (0.85, 0.90, 0.95)))),
            node("layers", "color.color_layers",
                 "Lays the ice colour over the ground where the glacier is.",
                 layers=[{"blend": {"t": "Enum", "v": "normal"},
                          "opacity": {"t": "Float", "v": 0.9},
                          "solo": {"t": "Bool", "v": False},
                          "visible": {"t": "Bool", "v": True}}]),
        ]),
        ("Outputs", colour_outputs()),
    ],
    "links": [
        "mountains.height -> carve.height",
        "carve.height -> slopes.height",
        "slopes.height -> glacier.height",
        "glacier.height -> snow.height",
        "snow.height -> colour.value",
        "glacier.ice_depth -> ice_colour.value",
        "colour.color -> layers.base",
        "ice_colour.color -> layers.layers",
        "glacier.ice -> layers.layer_masks",
        "snow.height -> height_out.height",
        "layers.color -> colour_out.color",
    ],
    "render": ("snow.height", "layers.color"),
    "camera": {"view_azimuth": 210.0, "view_elevation": 32.0, "distance": 1.15},
}

IMPORTED_HEIGHTMAP = {
    "name": "Imported Heightmap",
    "world": {"rect": (0, 0, 8192, 8192), "height": (0, 2048), "sea": 0},
    "steps": [
        ("Import", [
            node("heightmap", "import.import",
                 "Choose your own height image in File. Low and High set its height range.",
                 file=HEIGHTMAP_FILE, high=800.0),
        ]),
        ("Erosion", [
            node("water", "erosion.hydraulic_erosion",
                 "Adds rivers and fans to the imported ground.", iterations=30, seed=6),
            node("slopes", "erosion.thermal_erosion",
                 "Loose rock slides until slopes are stable.", iterations=40),
        ]),
        ("Colour", [
            node("lakes", "water.water_bodies",
                 "Fills the hollows with lakes.", sea="none"),
            node("colour", "color.palette_map",
                 "Natural colours from height, slope and the river flow.",
                 mode="natural", range="land"),
            node("tint", "color.water_tint", "Colours the lakes by their depth.", **NEW_WATER),
        ]),
        ("Outputs", colour_outputs()),
    ],
    "links": [
        "heightmap.height -> water.height",
        "water.height -> slopes.height",
        "slopes.height -> lakes.height",
        "lakes.height -> colour.value",
        "water.flow -> colour.flow",
        "colour.color -> tint.color",
        "lakes.water_depth -> tint.water_depth",
        "lakes.water_type -> tint.water_type",
        "lakes.height -> height_out.height",
        "tint.color -> colour_out.color",
    ],
    "render": ("lakes.height", "tint.color"),
    "camera": {"view_azimuth": 210.0, "view_elevation": 35.0, "distance": 1.1},
}

ROCK_OUTCROP = {
    "name": "Rock Outcrop",
    "world": {"rect": (0, 0, 2048, 2048), "height": (0, 512), "sea": 0},
    "steps": [
        ("Shape", [
            node("ground", "basic.noise",
                 "Gentle ground around the rock.",
                 seed=3, period=800.0, octaves=6, amplitude=20.0, base=60.0),
            node("outcrop", "landform.landform",
                 "The body of the outcrop. Kind Dome or Spire gives other rocks.",
                 kind="tableland", size=800.0, height=220.0, seed=4,
                 detail_scale=200.0, irregularity_scale=300.0, warp_amount=60.0,
                 warp_scale=600.0, skirt=80.0),
        ]),
        ("Rock", [
            node("boulders", "rock.rock_masses",
                 "Faceted rock masses on the slopes.",
                 spacing=90.0, density=0.35, height=25.0, seed=7),
            node("joints", "surface.rock_joints",
                 "Cracks split the rock into blocks.", spacing=14.0, crack_depth=2.0),
        ]),
        ("Scree", [
            node("scree", "erosion.talus_apron",
                 "Scree collects at the foot of the walls."),
        ]),
        ("Colour", [
            node("colour", "color.palette_map",
                 "Natural colours: bare rock on steep ground, grass on the flat.",
                 mode="natural", range="world", rock_slope=35.0),
        ]),
        ("Outputs", colour_outputs()),
    ],
    "links": [
        "ground.height -> outcrop.base",
        "outcrop.height -> boulders.height",
        "boulders.height -> joints.height",
        "joints.height -> scree.height",
        "scree.height -> colour.value",
        "scree.height -> height_out.height",
        "colour.color -> colour_out.color",
    ],
    "render": ("scree.height", "colour.color"),
    "camera": {"view_azimuth": 210.0, "view_elevation": 30.0, "distance": 1.0},
}

CLIFF_FACE = {
    "name": "Cliff Face",
    "world": {"rect": (0, 0, 2048, 2048), "height": (0, 1024), "sea": 0},
    "steps": [
        ("Shape", [
            node("ground", "basic.noise",
                 "The ground above and below the cliff.",
                 seed=8, period=700.0, octaves=6, amplitude=15.0, base=100.0),
            node("scarp", "landform.landform",
                 "The cliff: a scarp. Height is the cliff height; Placement turns it.",
                 kind="scarp", size=1600.0, height=300.0, seed=2,
                 detail_scale=200.0, irregularity_scale=400.0,
                 placement=transform(rotate=180.0)),
        ]),
        ("Rock", [
            node("strata", "surface.rock_layers",
                 "Rock beds in the wall; hard beds stand out. Slope range keeps them on "
                 "the steep ground.",
                 thickness=12.0, tilt=2.0, slope_range=[30.0, 90.0]),
            node("joints", "surface.rock_joints",
                 "Vertical cracks split the wall into pillars.", spacing=25.0,
                 slope_range=[30.0, 90.0]),
            node("bulges", "form3d.volume_displace",
                 "Pushes the wall sideways: bulges, hollows and small overhangs. The top "
                 "surface stays a height map.",
                 amplitude=15.0, scale=60.0, steep_only=1.0, smoothing=8.0),
        ]),
        ("Scree", [
            node("scree", "erosion.talus_apron",
                 "Scree collects at the foot of the cliff."),
        ]),
        ("Colour", [
            node("colour", "color.palette_map",
                 "Natural colours: bare rock on the wall, grass above and below.",
                 mode="natural", range="world", rock_slope=35.0),
        ]),
        ("Outputs", colour_outputs()),
    ],
    "links": [
        "ground.height -> scarp.base",
        "scarp.height -> strata.height",
        "strata.height -> joints.height",
        "joints.height -> bulges.height",
        "bulges.height -> scree.height",
        "scree.height -> colour.value",
        "scree.height -> height_out.height",
        "colour.color -> colour_out.color",
    ],
    "render": ("scree.height", "colour.color"),
    "camera": {"view_azimuth": 270.0, "view_elevation": 20.0, "distance": 0.8},
}

LAYERED_CONSTRUCTION = {
    "name": "Layered Construction",
    "world": {"rect": (0, 0, 16384, 16384), "height": (0, 4096), "sea": 0},
    "steps": [
        ("Parts", [
            node("hills", "basic.noise",
                 "The base: rolling hills under every layer.",
                 seed=14, period=5000.0, octaves=7, amplitude=300.0, base=200.0),
            node("peak", "landform.landform",
                 "Layer 1: a peak. The Layer Stack moves it.",
                 kind="peak", size=6000.0, height=1800.0, seed=5),
            node("ridges", "basic.noise",
                 "Layer 2: ridges, added at 80 % opacity.",
                 kind="ridged", seed=7, period=2500.0, amplitude=900.0, warp=300.0),
            node("mesa", "landform.landform",
                 "Layer 3: a table mountain, blended in smoothly.",
                 kind="tableland", size=4000.0, height=900.0, seed=9),
        ]),
        ("Stack", [
            node("stack", "compose.layer_stack",
                 "Each row is one layer: its mode, opacity and placement. Open the Stack "
                 "view to edit the rows.",
                 layers=[
                     layer("Peak", mode="max", tf=transform(translate=(-2500.0, 1500.0))),
                     layer("Ridges", mode="add", opacity=0.8),
                     layer("Mesa", mode="smooth_max", k=150.0, edge="cut",
                           tf=transform(rotate=15.0, translate=(3500.0, -3000.0))),
                 ]),
            node("style", "erosion.thermal_erosion",
                 "Loose rock slides over the seams, so the layers become one terrain.",
                 iterations=30),
        ]),
        ("Colour", [
            node("colour", "color.palette_map",
                 "Natural colours from height and slope.", mode="natural", range="world"),
        ]),
        ("Outputs", colour_outputs()),
    ],
    "links": [
        "hills.height -> stack.base",
        "peak.height -> stack.layers",
        "ridges.height -> stack.layers slot 1",
        "mesa.height -> stack.layers slot 2",
        "stack.height -> style.height",
        "style.height -> colour.value",
        "style.height -> height_out.height",
        "colour.color -> colour_out.color",
    ],
    "render": ("style.height", "colour.color"),
    "camera": {"view_azimuth": 210.0, "view_elevation": 32.0, "distance": 1.15},
}

LAYERED_EROSION = {
    "name": "Layered Erosion",
    "world": {"rect": (0, 0, 16384, 16384), "height": (0, 4096), "sea": 0},
    "steps": [
        ("Shape", [
            node("hills", "basic.noise",
                 "Rolling ground under the range.",
                 seed=11, period=6000.0, octaves=8, amplitude=500.0, base=200.0),
            node("range", "landform.landform",
                 "The range that the erosion steps wear down.",
                 kind="range", size=12000.0, height=2600.0, seed=6,
                 placement=transform(rotate=-20.0)),
        ]),
        ("Rivers", [
            node("rivers", "erosion.hydraulic_erosion",
                 "Step 1: rivers cut the first valleys.", iterations=30, seed=1),
        ]),
        ("Ice", [
            node("ice", "ice.ice_carve",
                 "Step 2 (optional): glaciers widen the high valleys. Bypass it for a "
                 "landscape without ice."),
        ]),
        ("Slopes", [
            node("slopes", "erosion.thermal_erosion",
                 "Step 3: loose rock slides off the walls the ice left.", iterations=50),
        ]),
        ("Rivers again", [
            node("rework", "erosion.hydraulic_erosion",
                 "Step 4: rivers rework the valleys and spread the debris.",
                 iterations=12, seed=2),
        ]),
        ("Colour", [
            node("colour", "color.palette_map",
                 "Natural colours from height, slope and the river flow.",
                 mode="natural", range="world"),
        ]),
        ("Outputs", colour_outputs()),
    ],
    "links": [
        "hills.height -> range.base",
        "range.height -> rivers.height",
        "rivers.height -> ice.height",
        "ice.height -> slopes.height",
        "slopes.height -> rework.height",
        "rework.height -> colour.value",
        "rework.flow -> colour.flow",
        "rework.height -> height_out.height",
        "colour.color -> colour_out.color",
    ],
    "render": ("rework.height", "colour.color"),
    "camera": {"view_azimuth": 200.0, "view_elevation": 32.0, "distance": 1.15},
}

PLANET_MATERIAL_TILE = {
    "name": "Planet / Material Tile",
    "world": {"rect": (0, 0, 8192, 4096), "height": (0, 2048), "sea": 0},
    "steps": [
        ("Planet", [
            node("planet", "form3d.sphere_noise",
                 "A planet map: noise on a sphere, unrolled. East and west edges join.",
                 period=1200.0, octaves=8, amplitude=700.0, base=600.0, seed=3),
            node("colour", "color.palette_map",
                 "Map colours: sea below 30 % of the height range, then land and ice.",
                 range="world", colors=stops(
                     (0.0, (0.01, 0.03, 0.12)), (0.285, (0.04, 0.16, 0.35)),
                     (0.29, (0.50, 0.45, 0.28)), (0.30, (0.10, 0.22, 0.05)),
                     (0.40, (0.20, 0.26, 0.08)), (0.50, (0.32, 0.22, 0.12)),
                     (0.58, (0.85, 0.85, 0.88)), (1.0, (1.0, 1.0, 1.0)))),
        ]),
        ("Material tile", [
            node("bricks", "form3d.pattern",
                 "A material: stone blocks. Pattern picks bricks, planks, cells and more.",
                 pattern="masonry", tile_size=1024.0, count=8, depth=12.0, seed=2),
            node("wear", "surface.fine_detail",
                 "Worn stone detail on the blocks."),
            node("tile", "compose.seamless_tile",
                 "Makes the material repeat without seams.", mode="cross_fade"),
        ]),
        ("Outputs", [
            output("planet_out", "height", "planet_height",
                   "Writes the planet height map when you build."),
            output("colour_out", "color", "planet_colour",
                   "Writes the planet colour map when you build."),
            output("tile_out", "height", "tile_height",
                   "Writes the material tile when you build."),
        ]),
    ],
    "links": [
        "planet.height -> colour.value",
        "planet.height -> planet_out.height",
        "colour.color -> colour_out.color",
        "bricks.height -> wear.height",
        "wear.height -> tile.height",
        "tile.height -> tile_out.height",
    ],
    "render": ("planet.height", "colour.color"),
    "flat_thumbnail": "colour",
}

# The world of the trials of 1.2.7 (docs/dev/v127/trial/main.tspec): a range in the north, a plain
# with rivers and a coast in the south. No Climate node: it warns under 200 km, and one value of
# rain and of temperature is right for 16 km.
FIRST_VILLAGE = {
    "name": "First Village",
    "new_column": ("map",),  # so that Color Layers is on the screen when the graph opens
    # the first view of the app: from the south, with the coast in front of the mountains
    "settings": {"viewport.camera": {
        "pivot": [8192.0, 8192.0, 200.0], "azimuth_deg": 0.0, "elevation_deg": 62.0,
        "distance": 24000.0, "projection": "orthographic", "fov_y_deg": 45.0,
        "ortho_height": 16200.0},
        # the color image has shadows and water of its own, so the view has a high sun, no AO and
        # no water, which would hide the boat routes
        "viewport.view": {"sun_elevation_deg": 65.0, "ao": False, "water": False}},
    "world": {"rect": (0, 0, 16384, 16384), "height": (-600, 2600), "sea": 0},
    "steps": [
        ("Land", [
            node("slope", "landform.plane",
                 "The land falls to the south, so the sea is there.",
                 level=75.0, tilt=1.05, direction=0.0),
            node("hills", "basic.noise",
                 "Low hills, bays and islands. Change Seed for another coast.",
                 seed=21, period=6500.0, octaves=7, amplitude=460.0, base=-215.0),
            node("sum", "basic.field_math", "Puts the hills on the slope."),
            node("range", "landform.landform",
                 "Mountains in the north. People find little good land there.",
                 kind="range", size=6800.0, height=1300.0, irregularity=0.6,
                 irregularity_scale=2048.0, warp_amount=819.2, warp_scale=3276.8,
                 detail_scale=1489.5, skirt=1024.0, seed=4,
                 placement=transform(rotate=12.0, scale=(1.0, 0.62), translate=(1800.0, 4600.0))),
            node("erosion", "erosion.hydraulic_erosion",
                 "Rivers cut valleys and leave flat ground for fields.",
                 iterations=24, seed=2, channel_area=0.5, sim_res=1024),
        ]),
        ("Water and plants", [
            node("water", "water.water_bodies",
                 "The sea, the lakes and the rivers. People need fresh water.",
                 min_depth=1.0, stream_area=2.0, stream_width=10.0, sim_res=1024),
            node("soil", "datamaps.soil_cover", "Deep soil is good for fields."),
            node("waves", "datamaps.coastal_fetch",
                 "Shows where the sea is calm enough for a harbour."),
            node("plants", "life.plant_cover",
                 "The forest gives firewood and wood for houses.",
                 biome="temperate", spacing=40.0),
        ]),
        ("Resources", [
            node("minerals", "resources.mineral_deposits",
                 "This seed has ore. About half of such maps have none.", seed=34),
            node("ways", "resources.natural_ways",
                 "Easy ground, passes and harbours. These are not roads."),
            node("resources", "resources.resource_map",
                 "On a map of 200 km or more, connect Climate here."),
        ]),
        ("People", [
            node("people", "resources.settlements",
                 "A coast with a plain and mountains. Move Years to see people settle.",
                 years=800.0, seed=1, draw_towns=False),
            node("roads", "route.road_network",
                 "Roads between places that trade. They go around lakes and steep ground."),
        ]),
        ("Map", [
            node("road_line", "path.distance_field",
                 "Makes the roads wide enough to see on the map.", max_distance=40.0),
            # the tone of the streets, a thin dark edge, transparent outside
            node("road_color", "color.palette_map", "Light roads with a thin dark edge.",
                 range="manual", low=0.0, high=1.0,
                 colors=stops((0.15, (0.09, 0.05, 0.025, 0.0)), (0.36, (0.09, 0.05, 0.025, 1.0)),
                              (0.64, (0.09, 0.05, 0.025, 1.0)), (0.8, (0.88, 0.78, 0.56)),
                              (1.0, (0.88, 0.78, 0.56)))),
            node("boat_line", "path.distance_field",
                 "Makes the boat routes wide enough to see on the map.", max_distance=45.0),
            node("boat_color", "color.palette_map", "One dark blue for the boat routes.",
                 colors=stops((0.0, (0.05, 0.17, 0.36)), (1.0, (0.05, 0.17, 0.36)))),
            node("map", "color.color_layers",
                 "Puts roads, boat routes and towns on the map. The eye of a layer turns it on or off.",
                 layers=[{"name": {"t": "Text", "v": name}, "visible": {"t": "Bool", "v": True},
                          "solo": {"t": "Bool", "v": False}, "opacity": {"t": "Float", "v": 1.0},
                          "blend": {"t": "Enum", "v": "normal"}} for name in ("Roads", "Boats", "Towns")]),
        ]),
        ("Outputs", [
            output("height_out", "height", "height", "Writes the height map when you build."),
            output("colour_out", "color", "colour", "Writes the color map when you build."),
        ]),
    ],
    "links": [
        "slope.height -> sum.a",
        "hills.height -> sum.b",
        "sum.height -> range.base",
        "range.height -> erosion.height",
        "erosion.height -> water.height",
        "water.height -> soil.height",
        "water.height -> waves.height",
        "water.sea -> waves.water",
        "water.height -> plants.height",
        "water.fresh_water -> plants.water",
        "water.masks -> plants.masks",
        "water.height -> minerals.height",
        "plants.masks -> minerals.masks",
        "water.height -> ways.height",
        "minerals.masks -> ways.masks",
        "waves.exposure -> ways.exposure",
        "water.height -> resources.height",
        "ways.masks -> resources.masks",
        "soil.mask -> resources.soil",
        "minerals.places -> resources.mineral_places",
        "ways.places -> resources.harbours_and_passes",
        "ways.ways -> resources.natural_ways",
        "water.height -> people.height",
        "resources.masks -> people.masks",
        "resources.places -> people.mineral_places",
        "people.places -> roads.towns",
        "water.height -> roads.height",
        "people.trade_links -> roads.trade_links",
        "water.water -> roads.lakes_and_rivers",
        "roads.roads -> road_line.path",
        "road_line.falloff -> road_color.value",
        "people.map -> map.base",
        "road_color.color -> map.layers",
        "roads.boat_routes -> boat_line.path",
        "water.height -> boat_color.value",
        "boat_color.color -> map.layers slot 1",
        "boat_line.falloff -> map.layer_masks slot 1",
        "people.town_layer -> map.layers slot 2",
        "water.height -> height_out.height",
        "map.color -> colour_out.color",
    ],
    "render": ("water.height", "map.color"),
    "camera": {"view_azimuth": 180.0, "view_elevation": 52.0, "distance": 1.05},
}

TEMPLATES_LIST = [
    MOUNTAIN_RANGE, CANYON, DUNE_FIELD, RIVER_VALLEY, ISLAND_AND_COAST, GLACIAL_VALLEY,
    IMPORTED_HEIGHTMAP, ROCK_OUTCROP, CLIFF_FACE, LAYERED_CONSTRUCTION, LAYERED_EROSION,
    PLANET_MATERIAL_TILE, *MAPS, ISLAND_WITH_CLIMATE, FIRST_VILLAGE,
    VOLCANO_ISLAND,
]


# ---------------------------------------------------------------------------------------------
# Spec writing and layout.

def slug(name):
    """File stem of a template name (as `templates::slug` in terrane-panel-sidebar)."""
    out, dash = [], False
    for c in name:
        if c.isascii() and c.isalnum():
            out.append(c.lower())
            dash = False
        elif not dash and out:
            out.append("-")
            dash = True
    return "".join(out).strip("-")


def registry(terrane):
    nodes = json.loads(run([terrane, "nodes"]).stdout)["nodes"]
    return {n["type_id"]: n for n in nodes}


def card_height(spec):
    """Card height of a node type (model::card_size; maskable nodes show the mask input too).

    `terrane nodes` lists the mask input since version 1.1.3; older programs only say maskable.
    """
    ids = [i["id"] for i in spec["inputs"]]
    inputs = len(ids) + (1 if spec.get("maskable") and "fx.mask" not in ids else 0)
    rows = max(inputs, len(spec["outputs"]), 1)
    return HEADER_H + PAD * 2 + ROW_H * rows + INFO_H


def columns(template, nodes):
    """The nodes of a frame in columns: one column, or in a map template a node stands one column
    to the right of the nodes of the frame that feed it. A node in `new_column` starts a column."""
    if "new_column" in template:
        found = [[]]
        for n in nodes:
            if n["name"] in template["new_column"]:
                found.append([])
            found[-1].append(n)
        return found
    if "map" not in template:
        return [nodes]
    depth = {n["name"]: 0 for n in nodes}
    wires = [tuple(p.split(".")[0] for p in link.split(" -> ")) for link in template["links"]]
    for _ in nodes:  # as many rounds as the longest chain can have
        for a, b in wires:
            if a in depth and b in depth:
                depth[b] = max(depth[b], depth[a] + 1)
    found = [[n for n in nodes if depth[n["name"]] == d] for d in range(len(nodes))]
    return [c for c in found if c]


def layout(template, reg):
    """Positions of the nodes and the frames, one frame per step, left to right."""
    positions, frames = {}, []
    x = 0.0
    ids = {}
    for title, nodes in template["steps"]:
        left, bottom = x, 0.0
        for n in nodes:
            ids[n["name"]] = len(ids)
        for i, column in enumerate(columns(template, nodes)):
            x = left + i * (CARD_W + COLUMN_GAP)
            y = 0.0
            for n in column:
                positions[n["name"]] = (x, y)
                y += card_height(reg[n["type"]]) + NODE_GAP
            bottom = max(bottom, y - NODE_GAP)
        frames.append({
            "id": len(frames) + 1,
            "title": title,
            "rect": [left - FRAME_MARGIN, -FRAME_MARGIN - FRAME_TITLE_H,
                     x + CARD_W + FRAME_MARGIN, bottom + FRAME_MARGIN],
            "nodes": [ids[n["name"]] for n in nodes],
        })
        x += CARD_W + 2 * FRAME_MARGIN + STEP_GAP
    return positions, frames


def map_keys(template):
    """The document setting `guide.graph` (crates/terrane-app-core/src/guide/maps.rs): the id of
    each key, and the wires, so that the lesson card can bring back a wire that it removed."""
    keys = [n["name"] for _, nodes in template["steps"] for n in nodes]
    wires = []
    for link in template["links"]:
        a, rest = link.split(" -> ")
        b, _, slot = rest.partition(" slot ")
        wires.append([a, b, int(slot or 0)])
    return {"map": template["map"], "nodes": {k: i for i, k in enumerate(keys)}, "wires": wires}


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


def spec_text(template, reg, extra_nodes=(), extra_links=(), sim_res=None):
    """The spec of `template`; `sim_res` sets the simulation resolution of every Global node
    that leaves it at its default (for the thumbnail renders only)."""
    positions, frames = layout(template, reg)
    w = template["world"]
    settings = {"graph.frames": frames}
    if "map" in template:
        settings["guide.graph"] = map_keys(template)
    settings.update(template.get("settings", {}))
    lines = [
        "# Terrane graph spec (docs/dev/graph-spec.md). Written by assets/templates/src/"
        "templates.py; edit that file, not this one.",
        "terrane-spec 1",
        f"name {json.dumps(template['name'])}",
        "world rect {} {} {} {}".format(*w["rect"]),
        "world height {} {}".format(*w["height"]),
        f"world sea {w['sea']}",
        "world seed 0",
        "settings " + json.dumps(settings, separators=(",", ":")),
        "",
    ]
    for _, nodes in template["steps"]:
        for n in list(nodes):
            lines.append(f"{n['name']}: {n['type']}")
            params = dict(n["params"])
            if sim_res and any(p["id"] == "sim_res" for p in reg[n["type"]]["params"]):
                params.setdefault("sim_res", sim_res)
            for k, v in params.items():
                lines.append(f"  {k} = {value_text(v)}")
            x, y = positions[n["name"]]
            lines.append(f"  at {x:g} {y:g}")
            lines.append(f"  note {json.dumps(n['note'])}")
            lines.append("")
    for n in extra_nodes:
        lines.append(f"{n['name']}: {n['type']}")
        for k, v in n["params"].items():
            lines.append(f"  {k} = {value_text(v)}")
        lines.append("")
    lines.extend(template["links"])
    lines.extend(extra_links)
    return "\n".join(lines) + "\n"


def run(cmd, cwd=None, check=True):
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    if check and r.returncode != 0:
        sys.exit(f"failed: {' '.join(map(str, cmd))}\n{r.stderr}")
    return r


# The graph that draws the sample image of the Imported Heightmap template: branching valleys
# (Dendritic noise) over broad hills. Only pointwise nodes, so `terrane eval` stays small.
HEIGHTMAP_SOURCE = """terrane-spec 1
name "Sample heightmap"
world rect 0 0 8192 8192
world height 0 2048
valleys: basic.noise
  kind = dendritic
  seed = 17
  period = 3500.0
  amplitude = 900.0
  base = 300.0
hills: basic.noise
  seed = 23
  period = 6000.0
  octaves = 6
  amplitude = 400.0
sum: basic.field_math
  operation = add
valleys.height -> sum.a
hills.height -> sum.b
"""


def make_heightmap(terrane):
    """Draws the sample image of the Imported Heightmap template (16-bit grey PNG)."""
    out = TEMPLATES / HEIGHTMAP_FILE
    out.parent.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        spec = Path(tmp) / "heightmap.tspec"
        spec.write_text(HEIGHTMAP_SOURCE)
        project = Path(tmp) / "heightmap.terrane"
        run([terrane, "spec", "make", str(spec), "--out", str(project)])
        run([terrane, "eval", str(project), "--node", "basic.field_math", "--res", str(HEIGHTMAP_RES),
             "--out", str(out), "--no-hillshade", "--norm", "measured"])
    print(f"drew {HEIGHTMAP_FILE}")


def make(terrane, chosen, reg):
    if any(t is IMPORTED_HEIGHTMAP for t in chosen):
        make_heightmap(terrane)
    for t in chosen:
        s = slug(t["name"])
        src = HERE / f"{s}.tspec"
        src.write_text(spec_text(t, reg))
        run([terrane, "spec", "make", str(src), "--out", str(TEMPLATES / f"{s}.terrane"),
             "--force"])
        print(f"made {s}.terrane")


# ---------------------------------------------------------------------------------------------
# Check and thumbnails.

def node_id(template, key):
    """Id of a node in the made project: nodes are numbered in spec order."""
    keys = [n["name"] for _, nodes in template["steps"] for n in nodes]
    return keys.index(key)


def render_picture(terrane, template, reg, res, tmp):
    """A Camera View render of a temporary copy of the template; returns the picture path."""
    s = slug(template["name"])
    height, colour = template["render"]
    cam = node("camera", "render.camera_view", "", **template["camera"])
    spec = tmp / f"{s}.tspec"
    spec.write_text(spec_text(template, reg, [cam], [
        f"{height} -> camera.height", f"{colour} -> camera.color"], sim_res=res))
    project = tmp / f"{s}.terrane"
    run([terrane, "spec", "make", str(spec), "--out", str(project), "--force"])
    run([terrane, "render", str(project), "--res", str(res), "--out", str(tmp / s),
         "--width", str(RENDER_SIZE[0]), "--height", str(RENDER_SIZE[1]), "--samples", "4"],
        cwd=TEMPLATES)
    return tmp / s / "render_beauty.png"


def flat_picture(terrane, template, res, tmp):
    """The colour map of the template seen from above (for maps such as the planet)."""
    s = slug(template["name"])
    pic = tmp / f"{s}-flat.png"
    key = template["flat_thumbnail"]
    run([terrane, "eval", str(TEMPLATES / f"{s}.terrane"), "--node",
         f"{node_id(template, key)}:color", "--res", str(res), "--out", str(pic),
         "--no-hillshade"], cwd=TEMPLATES)
    return pic


def camera_picture(terrane, template, reg, res, tmp):
    """The picture of the template's own Camera View node."""
    s = slug(template["name"])
    spec, project = tmp / f"{s}.tspec", tmp / f"{s}.terrane"
    spec.write_text(spec_text(template, reg, sim_res=res))
    run([terrane, "spec", "make", str(spec), "--out", str(project), "--force"])
    node_of = node_id(template, template["camera_thumbnail"])
    run([terrane, "eval", str(project), "--action", f"{node_of}:render", "--out", str(tmp / s)])
    return tmp / s / "render_beauty.png"


def cover(img, size):
    """`img` scaled to cover `size` and cropped to it around the centre."""
    from PIL import Image

    scale = max(size[0] / img.width, size[1] / img.height)
    w, h = round(img.width * scale), round(img.height * scale)
    img = img.resize((w, h), Image.LANCZOS)
    left, top = (w - size[0]) // 2, (h - size[1]) // 2
    return img.crop((left, top, left + size[0], top + size[1]))


def thumbs(terrane, chosen, reg, res, big):
    from PIL import Image  # only the thumbnails need Pillow

    with tempfile.TemporaryDirectory() as tmp_name:
        tmp = Path(tmp_name)
        for t in chosen:
            s = slug(t["name"])
            if "camera_thumbnail" in t:
                pic = camera_picture(terrane, t, reg, res, tmp)
            elif "flat_thumbnail" in t:
                pic = flat_picture(terrane, t, res, tmp)
            else:
                pic = render_picture(terrane, t, reg, res, tmp)
            img = Image.open(pic).convert("RGB")
            if big:
                Path(big).mkdir(parents=True, exist_ok=True)
                cover(img, RENDER_SIZE).save(Path(big) / f"{s}.png")
            cover(img, THUMB_SIZE).save(TEMPLATES / f"{s}.png", optimize=True)
            print(f"thumbnail {s}.png")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("command", choices=["make", "thumbs"])
    ap.add_argument("--terrane", default=os.environ.get(
        "TERRANE_CLI", str(ROOT / "target" / "release" / "terrane")))
    ap.add_argument("--res", type=int, default=1024)
    ap.add_argument("--only", default="")
    ap.add_argument("--big", default="")
    a = ap.parse_args()
    chosen = [t for t in TEMPLATES_LIST
              if not a.only or slug(t["name"]) in a.only.split(",")]
    reg = registry(a.terrane)
    if a.command == "make":
        make(a.terrane, chosen, reg)
    else:
        thumbs(a.terrane, chosen, reg, a.res, a.big)


if __name__ == "__main__":
    main()
