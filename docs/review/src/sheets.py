#!/usr/bin/env python3
"""Contact sheets for the human visual review (package R1, plan decision 11).

Each sheet shows one family of results side by side so the reviewer can judge them in one look:

    landforms         every Landform kind on the same ground (Camera View renders)
    surface-styles    every Surface Style style on the same hill (render and hillshade)
    erosion-scales    Hydraulic and Thermal Erosion on worlds of 2, 16 and 64 km
    palettes-curated  the curated palettes of the library as ramps (drawn from the JSON file)
    palettes-natural  Palette Map Natural mode with 24 generated and 8 curated palettes
    biomes            the six Plant Cover biome presets on the same valley
    templates         the thumbnails of the twelve template documents
    ui-dark, ui-light screenshots of the real app (written by tests/ui/review_ui.jsonl)

    python3 docs/review/src/sheets.py [--terrane PATH] [--only NAME,...] [--ui DIR]

Every scene is a small graph spec (docs/dev/graph-spec.md) turned into a project with
`terrane spec make`, then rendered with `terrane render` or evaluated with `terrane eval`.
Global nodes simulate at `SIM_RES` (the Draft 1K size; the CLI's own default is 4096, which
needs more memory than this machine has for the erosion chains). The sheets go to
`docs/review/sheets/<name>.webp` (palettes-curated: `.png`; the full-size app screens:
`ui/<screen>_<theme>.webp`), at most `SHEET_W` pixels wide. Only node labels and option
names of docs/names.md appear on the sheets.
"""

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
REVIEW = HERE.parent
ROOT = REVIEW.parent.parent
SHEETS = REVIEW / "sheets"
FONTS = ROOT / "assets" / "fonts"

# Sheet layout, in pixels.
SHEET_W = 1600  # widest sheet the review request allows
MARGIN = 24
GAP = 12
TITLE_H = 64
CAPTION_H = 26
BG = (30, 31, 34)
FG = (232, 232, 235)
FG_DIM = (150, 152, 158)
WEBP_QUALITY = 88  # sheets stay small (about 0.2 MB) with no visible loss
SHADE_FLOOR = 90  # darkest hillshade factor of the top views, of 255 (35 %)

# Evaluation sizes: pixels across the world for renders and evals, the simulation resolution of
# Global nodes, and the Camera View picture before it is scaled down to the tile.
EVAL_RES = 1024
SIM_RES = 1024
RENDER_W, RENDER_H = 768, 480
SIXTEEN_TO_EIGHT_BIT = 257  # 65535 / 255

# Landform kinds as the Kind enum lists them, with their approved labels (docs/names.md).
LANDFORM_KINDS = [
    ("peak", "Peak"), ("range", "Range"), ("cone", "Cone"), ("tableland", "Tableland"),
    ("gorge", "Gorge"), ("basin", "Basin"), ("impact", "Impact"), ("rolling", "Rolling"),
    ("isle", "Isle"), ("scarp", "Scarp"), ("dome", "Dome"), ("spire", "Spire"),
    ("cirque", "Cirque"), ("valley_head", "Valley Head"), ("badlands", "Badlands"),
    ("plate_field", "Plate Field"), ("basalt_columns", "Basalt Columns"), ("custom", "Custom"),
]
# Kinds that cut into the ground: their ground stands higher so the cut stays above 0 m.
CUT_KINDS = {"gorge", "basin", "impact", "cirque", "valley_head"}

SURFACE_STYLES = [
    ("layered_rock", "Layered rock"), ("jointed_rock", "Jointed rock"),
    ("weathered", "Weathered"), ("sediment_soft", "Sediment-soft"), ("alpine", "Alpine"),
    ("desert_rock", "Desert rock"),
]

BIOMES = [
    ("temperate", "Temperate"), ("boreal", "Boreal"), ("tropical", "Tropical"),
    ("arid", "Arid"), ("alpine", "Alpine"), ("mediterranean", "Mediterranean"),
]

# Generated palette ids are gen.<archetype>.<rock family>.<variation>
# (crates/terrane-color/src/generator.rs); the sheet shows each archetype on granite, variation 1.
ARCHETYPES = [
    ("alpine-meadow", "Alpine meadow"), ("temperate-forest", "Temperate forest"),
    ("boreal-taiga", "Boreal taiga"), ("tundra", "Tundra"), ("glacier-valley", "Glacier valley"),
    ("sand-sea", "Sand sea"), ("stone-desert", "Stone desert"), ("savanna", "Savanna"),
    ("steppe", "Steppe"), ("dry-scrub", "Dry scrub"), ("rainforest", "Rainforest"),
    ("lava-field", "Lava field"), ("badlands", "Badlands"), ("salt-pan", "Salt pan"),
    ("coastal-dunes", "Coastal dunes"), ("marshland", "Marshland"),
    ("upland-moor", "Upland moor"), ("red-gorge", "Red gorge"), ("karst-hills", "Karst hills"),
    ("table-mountain", "Table mountain"), ("loess-plain", "Loess plain"),
    ("polar-barren", "Polar barren"), ("mist-forest", "Mist forest"),
    ("autumn-woods", "Autumn woods"),
]
NATURAL_CURATED = [
    "cur.alpine-dawn", "cur.highland-summer", "cur.northern-pines", "cur.dune-noon",
    "cur.canyon-walls", "cur.mesa-sunset", "cur.granite-coast", "cur.late-snow",
]

# Template file slugs and their approved names (docs/names.md, "Templates").
TEMPLATES = [
    ("mountain-range", "Mountain Range"), ("canyon", "Canyon"), ("dune-field", "Dune Field"),
    ("river-valley", "River Valley"), ("island-and-coast", "Island and Coast"),
    ("glacial-valley", "Glacial Valley"), ("imported-heightmap", "Imported Heightmap"),
    ("rock-outcrop", "Rock Outcrop"), ("cliff-face", "Cliff Face"),
    ("layered-construction", "Layered Construction"), ("layered-erosion", "Layered Erosion"),
    ("planet-material-tile", "Planet / Material Tile"),
]


# ---------------------------------------------------------------------------------------------
# Scenes: graph specs, projects, renders and evaluations
# ---------------------------------------------------------------------------------------------

class Cli:
    """The release CLI, the node registry and a scratch folder for projects and pictures."""

    def __init__(self, terrane, work):
        self.terrane = str(terrane)
        self.work = Path(work)
        nodes = json.loads(self.run(["nodes"]).stdout)["nodes"]
        self.registry = {n["type_id"]: n for n in nodes}

    def run(self, args):
        """Run the CLI; stops the script with its error output when it fails."""
        r = subprocess.run([self.terrane, *args], capture_output=True, text=True)
        if r.returncode != 0:
            sys.exit(f"failed: terrane {' '.join(args)}\n{r.stderr}")
        return r

    def project(self, name, world, nodes, links):
        """Write the spec of a scene and make its project."""
        spec = self.work / f"{name}.tspec"
        spec.write_text(self.spec_text(name, world, nodes, links))
        path = self.work / f"{name}.terrane"
        self.run(["spec", "make", str(spec), "--out", str(path), "--force"])
        return Project(path, [key for key, _, _ in nodes])

    def spec_text(self, name, world, nodes, links):
        """The graph spec of a scene; Global nodes get the simulation resolution `SIM_RES`."""
        lines = [
            "terrane-spec 1",
            f"name {json.dumps(name)}",
            "world rect 0 0 {0} {0}".format(world["size"]),
            "world height {} {}".format(*world["height"]),
            f"world sea {world.get('sea', 0)}",
            "world seed 0",
            "",
        ]
        for key, type_id, params in nodes:
            params = dict(params)
            if any(p["id"] == "sim_res" for p in self.registry[type_id]["params"]):
                params.setdefault("sim_res", SIM_RES)
            lines.append(f"{key}: {type_id}")
            lines.extend(f"  {k} = {value_text(v)}" for k, v in params.items())
            lines.append("")
        lines.extend(links)
        return "\n".join(lines) + "\n"

    def render(self, project, out_name):
        """A Camera View render of `project`; returns the picture."""
        out = self.work / out_name
        self.run(["render", str(project.path), "--res", str(EVAL_RES), "--out", str(out),
                  "--width", str(RENDER_W), "--height", str(RENDER_H), "--samples", "4",
                  "--passes", "beauty"])
        return Image.open(out / "render_beauty.png").convert("RGB")

    def eval(self, project, output, out_name, res=EVAL_RES, hillshade=False):
        """Evaluate one node output (`key` or `key:port`) to PNG; returns the picture (or its
        hillshade)."""
        out = self.work / f"{out_name}.png"
        args = ["eval", str(project.path), "--node", project.node(output), "--res", str(res), "--out", str(out)]
        self.run(args if hillshade else [*args, "--no-hillshade"])
        pic = self.work / f"{out_name}.hillshade.png" if hillshade else out
        return to_rgb(Image.open(pic))


def to_rgb(img):
    """An 8-bit RGB copy; 16-bit grey (heights and masks) is scaled, not clipped."""
    if img.mode in ("I", "I;16", "I;16B"):
        img = img.point(lambda v: v / SIXTEEN_TO_EIGHT_BIT).convert("L")
    return img.convert("RGB")


class Project:
    """A made project and the spec keys of its nodes (nodes are numbered in spec order)."""

    def __init__(self, path, keys):
        self.path = path
        self.keys = keys

    def node(self, output):
        """The CLI node argument of `key` or `key:port`."""
        key, _, port = output.partition(":")
        index = str(self.keys.index(key))
        return f"{index}:{port}" if port else index


def value_text(v):
    """A parameter value as the spec writes it."""
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, (int, float)):
        return repr(v)
    if isinstance(v, str):
        return v
    return json.dumps(v, separators=(",", ":"))


def camera(azimuth=210.0, elevation=32.0, distance=1.1):
    """A Camera View node keyed `cam`, sun from the default direction."""
    return ("cam", "render.camera_view",
            {"view_azimuth": azimuth, "view_elevation": elevation, "distance": distance})


def ground(period, amplitude, base, seed=5):
    """Rolling noise ground keyed `ground`."""
    return ("ground", "basic.noise",
            {"seed": seed, "period": period, "octaves": 8, "amplitude": amplitude, "base": base})


def natural_colour(value="lf.height", flow=None, palette=None):
    """A Palette Map in Natural mode over the world height range, keyed `colour`."""
    params = {"mode": "natural", "range": "world"}
    if palette:
        params["palette"] = palette
    links = [f"{value} -> colour.value"]
    if flow:
        links.append(f"{flow} -> colour.flow")
    return ("colour", "color.palette_map", params), links


# ---------------------------------------------------------------------------------------------
# Drawing
# ---------------------------------------------------------------------------------------------

def font(size, weight="Regular"):
    """Inter at `size` pixels (the app's UI font, assets/fonts)."""
    return ImageFont.truetype(str(FONTS / f"Inter-{weight}.otf"), size)


def cover(img, size):
    """`img` scaled to cover `size` and cropped to it around the centre."""
    scale = max(size[0] / img.width, size[1] / img.height)
    w, h = round(img.width * scale), round(img.height * scale)
    img = img.resize((w, h), Image.LANCZOS)
    left, top = (w - size[0]) // 2, (h - size[1]) // 2
    return img.crop((left, top, left + size[0], top + size[1]))


def centre_crop(img, share):
    """The middle `share` of `img` in each direction."""
    w, h = img.width * share, img.height * share
    left, top = (img.width - w) / 2, (img.height - h) / 2
    return img.crop((round(left), round(top), round(left + w), round(top + h)))


def multiply(colour, shade):
    """Colour map times a hillshade lifted to 35 ... 100 %, so the shape reads in a top view."""
    shade = shade.convert("L").resize(colour.size, Image.LANCZOS)
    shade = shade.point(lambda v: round(SHADE_FLOOR + v * (255 - SHADE_FLOOR) / 255))
    return ImageChops.multiply(colour, Image.merge("RGB", (shade, shade, shade)))


def sheet(name, title, subtitle, tiles, columns, tile_size):
    """Lay `tiles` (caption, image) out in a grid under a title and save the sheet."""
    tw, th = tile_size
    rows = (len(tiles) + columns - 1) // columns
    width = MARGIN * 2 + columns * tw + (columns - 1) * GAP
    height = TITLE_H + MARGIN + rows * (th + CAPTION_H + GAP)
    img = Image.new("RGB", (width, height), BG)
    draw = ImageDraw.Draw(img)
    draw.text((MARGIN, 14), title, font=font(24, "SemiBold"), fill=FG)
    draw.text((MARGIN, 44), subtitle, font=font(14), fill=FG_DIM)
    for i, (caption, tile) in enumerate(tiles):
        x = MARGIN + (i % columns) * (tw + GAP)
        y = TITLE_H + (i // columns) * (th + CAPTION_H + GAP)
        img.paste(cover(tile, tile_size), (x, y))
        draw.text((x, y + th + 4), f"{i + 1}. {caption}", font=font(15, "Medium"), fill=FG)
    if width > SHEET_W:
        img = img.resize((SHEET_W, round(height * SHEET_W / width)), Image.LANCZOS)
    save(img, f"{name}.webp")


def save(img, file_name):
    """Write a sheet: WebP for pictures (lossy, `WEBP_QUALITY`), PNG for flat colour."""
    path = SHEETS / file_name
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.suffix == ".webp":
        img.save(path, quality=WEBP_QUALITY, method=6)
    else:
        img.save(path, optimize=True)
    print(f"sheet {file_name} ({img.width} x {img.height})")


def stack(*images):
    """Images of equal width, one above the other."""
    w = images[0].width
    out = Image.new("RGB", (w, sum(i.height for i in images)), BG)
    y = 0
    for i in images:
        out.paste(i, (0, y))
        y += i.height
    return out


# ---------------------------------------------------------------------------------------------
# The sheets
# ---------------------------------------------------------------------------------------------

def landforms(cli, _ui):
    """Every Landform kind on the same rolling ground, 8 km world."""
    world = {"size": 8192, "height": (0, 2048)}
    tiles = []
    for kind, label in LANDFORM_KINDS:
        cut = kind in CUT_KINDS
        colour, colour_links = natural_colour()
        nodes = [
            ground(3000.0, 80.0, 1300.0 if cut else 300.0),
            ("lf", "landform.landform",
             {"kind": kind, "size": 2600.0, "height": 900.0 if cut else 1100.0, "seed": 3}),
            colour, camera(distance=0.95),
        ]
        links = ["ground.height -> lf.base", *colour_links,
                 "lf.height -> cam.height", "colour.color -> cam.color"]
        project = cli.project(f"landform-{kind}", world, nodes, links)
        tiles.append((label, cli.render(project, f"landform-{kind}")))
    sheet("landforms", "Landform kinds",
          "Landform with default settings, Size 2.6 km, Height 1.1 km (cuts 0.9 km), on Noise "
          "ground; 8 km world; Palette Map Natural mode; Camera View, 4 samples.",
          tiles, 4, (376, 235))


def surface_styles(cli, _ui):
    """Every Surface Style style on the same hill, 2 km world: render above, hillshade below."""
    world = {"size": 2048, "height": (0, 1024)}
    tiles = []
    for style, label in [(None, "Input (no style)"), *SURFACE_STYLES]:
        colour, colour_links = natural_colour("top.height")
        nodes = [
            ground(600.0, 40.0, 100.0),
            ("lf", "landform.landform", {"kind": "peak", "size": 800.0, "height": 500.0}),
            colour, camera(azimuth=220.0, elevation=28.0, distance=0.75),
        ]
        links = ["ground.height -> lf.base", *colour_links,
                 "top.height -> cam.height", "colour.color -> cam.color"]
        # the input tile passes the hill through a Clamp (world range), so every tile has `top`
        top = ("top", "surface.surface_style", {"style": style}) if style else \
            ("top", "basic.clamp", {})
        nodes.append(top)
        links.append("lf.height -> top.height")
        project = cli.project(f"surface-{style}", world, nodes, links)
        render = cover(cli.render(project, f"surface-{style}"), (376, 235))
        shade = cli.eval(project, "top", f"surface-{style}", hillshade=True)
        tiles.append((label, stack(render, cover(centre_crop(shade, 0.4), (376, 235)))))
    sheet("surface-styles", "Surface Style styles",
          "Surface Style with default settings (Scale 40 m, Age 0.3) on a Landform Peak, "
          "2 km world. Top: Camera View. Bottom: hillshade of the middle 800 m, 1024 px world.",
          tiles, 4, (376, 470))


# World sizes of the erosion sheet: world edge (m), height range (m), relief of the range (m).
EROSION_SCALES = [(2048, (0, 512), 380.0), (16384, (0, 4096), 2400.0),
                  (65536, (0, 4096), 3600.0)]


def erosion_scales(cli, _ui):
    """The same relative shape on three world sizes: input, Hydraulic, Hydraulic + Thermal."""
    tiles = []
    for size, height, relief in EROSION_SCALES:
        world = {"size": size, "height": height}
        km = size // 1024
        for step, label in [("in", "input"), ("water", "Hydraulic Erosion"),
                            ("slopes", "+ Thermal Erosion")]:
            nodes = [
                ground(size * 0.35, relief * 0.12, relief * 0.05),
                ("lf", "landform.landform",
                 {"kind": "range", "size": size * 0.4, "height": relief, "seed": 3,
                  "placement": {"rotate_deg": 30.0, "scale": [1.0, 1.0],
                                "translate": [0.0, 0.0]}}),
                ("in", "basic.clamp", {}),
                ("water", "erosion.hydraulic_erosion", {"iterations": 40, "seed": 1}),
                ("slopes", "erosion.thermal_erosion", {"iterations": 60}),
                camera(distance=1.05),
            ]
            flow = "water.flow" if step != "in" else None
            colour, colour_links = natural_colour(f"{step}.height", flow)
            nodes.append(colour)
            links = ["ground.height -> lf.base", "lf.height -> in.height",
                     "in.height -> water.height", "water.height -> slopes.height",
                     *colour_links, f"{step}.height -> cam.height",
                     "colour.color -> cam.color"]
            name = f"erosion-{km}km-{step}"
            project = cli.project(name, world, nodes, links)
            tiles.append((f"{km} km: {label}", cli.render(project, name)))
    sheet("erosion-scales", "Erosion at three scales",
          "Noise + Landform Range scaled with the world (2, 16, 64 km). Hydraulic Erosion 40 "
          "iterations, Thermal Erosion 60. Simulation resolution 1024 at every scale.",
          tiles, 3, (509, 318))


def palettes_curated(_cli, _ui):
    """The curated palettes as ramps with their names (read from the palette file)."""
    palettes = json.loads((ROOT / "assets/palettes/curated.json").read_text())["palettes"]
    columns, row_h, ramp_w, name_w = 3, 24, 300, 200
    col_w = ramp_w + name_w + GAP
    rows = (len(palettes) + columns - 1) // columns
    img = Image.new("RGB", (MARGIN * 2 + columns * col_w, TITLE_H + rows * row_h + MARGIN), BG)
    draw = ImageDraw.Draw(img)
    draw.text((MARGIN, 14), f"Curated palettes ({len(palettes)})", font=font(24, "SemiBold"),
              fill=FG)
    draw.text((MARGIN, 44), "The gradient of every curated palette of the library, in file "
              "order (assets/palettes/curated.json). The 2,400 generated ones are on the "
              "Natural mode sheet.", font=font(14), fill=FG_DIM)
    for i, p in enumerate(palettes):
        x = MARGIN + (i // rows) * col_w
        y = TITLE_H + (i % rows) * row_h
        img.paste(ramp(p["gradient"]["stops"], (ramp_w, row_h - 6)), (x, y + 3))
        draw.text((x + ramp_w + 8, y + 4), p["name"], font=font(13), fill=FG)
    save(img, "palettes-curated.png")


def ramp(stops, size):
    """A horizontal ramp through `stops` (pos, "#rrggbb"), interpolated in sRGB for display."""
    w, h = size
    cols = [(s["pos"], tuple(int(s["color"][k:k + 2], 16) for k in (1, 3, 5))) for s in stops]
    img = Image.new("RGB", (w, 1))
    for x in range(w):
        t = x / (w - 1)
        img.putpixel((x, 0), interpolate(cols, t))
    return img.resize((w, h))


def interpolate(cols, t):
    """Colour at `t` of sorted (pos, rgb) stops."""
    if t <= cols[0][0]:
        return cols[0][1]
    for (p0, c0), (p1, c1) in zip(cols, cols[1:]):
        if t <= p1:
            f = (t - p0) / (p1 - p0) if p1 > p0 else 0.0
            return tuple(round(a + (b - a) * f) for a, b in zip(c0, c1))
    return cols[-1][1]


# Resolution of the Natural mode tiles (pixels across the 8 km world).
NATURAL_RES = 512


def palettes_natural(cli, _ui):
    """Palette Map Natural mode with generated and curated palettes on one eroded range."""
    world = {"size": 8192, "height": (0, 2048)}
    choices = [(f"gen.{a}.granite.01", label) for a, label in ARCHETYPES]
    choices += [(pid, pid.removeprefix("cur.").replace("-", " ").capitalize())
                for pid in NATURAL_CURATED]
    tiles, shade = [], None
    for pid, label in choices:
        colour, colour_links = natural_colour("water.height", "water.flow", palette=pid)
        nodes = [
            ground(3000.0, 120.0, 150.0),
            ("lf", "landform.landform", {"kind": "range", "size": 3000.0, "height": 1500.0,
                                         "seed": 3}),
            ("water", "erosion.hydraulic_erosion", {"iterations": 40, "seed": 1}),
            colour,
        ]
        links = ["ground.height -> lf.base", "lf.height -> water.height", *colour_links]
        name = "natural-" + pid.replace(".", "-")
        project = cli.project(name, world, nodes, links)
        if shade is None:
            shade = cli.eval(project, "water", "natural-shade", NATURAL_RES, hillshade=True)
        tiles.append((label, multiply(cli.eval(project, "colour", name, NATURAL_RES), shade)))
    sheet("palettes-natural", "Palette Map Natural mode",
          "Tiles 1-24: the generated archetypes (rock family granite, variation 1). Tiles "
          "25-32: curated palettes. Same eroded Landform Range, 8 km world, top view, hillshade.",
          tiles, 8, (186, 186))


def biomes(cli, _ui):
    """The six Plant Cover biome presets on one valley: colour render and density from above."""
    world = {"size": 4096, "height": (0, 2048)}
    tiles = []
    for biome, label in BIOMES:
        nodes = [
            ground(1500.0, 150.0, 200.0),
            ("lf", "landform.landform", {"kind": "range", "size": 1300.0, "height": 1300.0,
                                         "seed": 3, "placement": {"rotate_deg": 30.0,
                                                                  "scale": [1.0, 1.0],
                                                                  "translate": [0.0, 0.0]}}),
            ("water", "erosion.hydraulic_erosion", {"iterations": 40, "seed": 1}),
            ("plants", "life.plant_cover", {"biome": biome}),
            camera(azimuth=300.0, elevation=35.0, distance=1.0),
        ]
        links = ["ground.height -> lf.base", "lf.height -> water.height",
                 "water.height -> plants.height", "water.flow -> plants.wetness",
                 "water.height -> cam.height", "plants.color -> cam.color"]
        name = f"biome-{biome}"
        project = cli.project(name, world, nodes, links)
        render = cover(cli.render(project, name), (376, 235))
        density = cli.eval(project, "plants:density", name + "-density", NATURAL_RES)
        tiles.append((label, stack(render, cover(density, (376, 235)))))
    sheet("biomes", "Plant Cover biome presets",
          "Plant Cover with default settings on an eroded Landform Range (Hydraulic Erosion flow "
          "as wetness), 4 km world. Top: Camera View of the colour. Bottom: density from above.",
          tiles, 3, (376, 470))


def templates(_cli, _ui):
    """The committed thumbnails of the twelve template documents."""
    tiles = [(name, Image.open(ROOT / "assets/templates" / f"{slug}.png").convert("RGB"))
             for slug, name in TEMPLATES]
    sheet("templates", "Templates",
          "The thumbnails the app shows for the twelve template documents (Blank has none), "
          "rendered by assets/templates/src/templates.py at 1024 px.",
          tiles, 4, (376, 235))


# Screens of tests/ui/review_ui.jsonl: screenshot stem (without the theme) and caption.
UI_SCREENS = [
    ("01_welcome", "Welcome sheet (Help > Welcome) with the templates"),
    ("02_editor", "Mountain Range: graph, 3D preview, inspector"),
    ("03_colors", "Colour library"),
    ("04_build", "Build tab"),
    ("05_settings", "Settings, Appearance"),
]


def ui_sheet(theme):
    """The app screens of one theme, from the screenshots of tests/ui/review_ui.jsonl."""

    def make(_cli, ui):
        if ui is None:
            sys.exit("the UI sheets need --ui DIR (the screenshots of tests/ui/review_ui.jsonl)")
        tiles = [(caption, Image.open(Path(ui) / f"{stem}_{theme}.png").convert("RGB"))
                 for stem, caption in UI_SCREENS]
        for (stem, _), (_, img) in zip(UI_SCREENS, tiles):
            save(img, f"ui/{stem}_{theme}.webp")
        sheet(f"ui-{theme}", f"The app, {theme} theme",
              "terrane-app at 1600 x 1000 under Xvfb (llvmpipe), fresh settings, "
              "tests/ui/review_ui.jsonl.", tiles, 2, (770, 481))

    return make


SHEET_MAKERS = {
    "landforms": landforms,
    "surface-styles": surface_styles,
    "erosion-scales": erosion_scales,
    "palettes-curated": palettes_curated,
    "palettes-natural": palettes_natural,
    "biomes": biomes,
    "templates": templates,
    "ui-dark": ui_sheet("dark"),
    "ui-light": ui_sheet("light"),
}


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--terrane", default=str(ROOT / "target/release/terrane"),
                    help="the release CLI (default: target/release/terrane)")
    ap.add_argument("--only", help="comma-separated sheet names (default: all)")
    ap.add_argument("--ui", help="folder with the screenshots of tests/ui/review_ui.jsonl")
    args = ap.parse_args()
    chosen = args.only.split(",") if args.only else list(SHEET_MAKERS)
    unknown = [n for n in chosen if n not in SHEET_MAKERS]
    if unknown:
        sys.exit(f"unknown sheet(s): {', '.join(unknown)}; known: {', '.join(SHEET_MAKERS)}")
    with tempfile.TemporaryDirectory(prefix="terrane-review-") as work:
        cli = Cli(args.terrane, work)
        for name in chosen:
            SHEET_MAKERS[name](cli, args.ui)


if __name__ == "__main__":
    main()
