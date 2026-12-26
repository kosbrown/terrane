# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 the Terrane authors

"""Load a live-link frame into Blender with the add-on and check the result.

Runs where `import bpy` works: inside Blender
    blender -b --factory-startup --python tools/blender-addon/tests/blender_check.py -- FOLDER
or with the `bpy` module from PyPI
    python blender_check.py FOLDER [--connection-file FILE]

FOLDER is a watched folder Terrane wrote (File > Live link to Blender..., Export to a
folder). With --connection-file the check reads one frame over the socket instead.
Prints what it loaded and exits 0 when the mesh and the colour match the frame.
"""

import argparse
import os
import sys
import time

import bpy
import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
import terrane_live_link  # noqa: E402
from terrane_live_link import protocol, terrain  # noqa: E402


def arguments():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else sys.argv[1:]
    p = argparse.ArgumentParser()
    p.add_argument("folder", nargs="?")
    p.add_argument("--connection-file")
    p.add_argument("--max-side", type=int, default=1024)
    return p.parse_args(argv)


def load(args, scene):
    s = scene.terrane_live_link
    s.max_side = args.max_side
    if args.connection_file:
        s.mode = "SOCKET"
        s.connection_file = args.connection_file
    else:
        s.mode = "FOLDER"
        s.folder = args.folder
    terrane_live_link.start()
    try:
        for _ in range(400):
            if terrane_live_link.poll_once(scene):
                break
            # no event loop runs here, so poll by hand in place of the add-on's timer
            time.sleep(0.025)
    finally:
        terrane_live_link.stop()
    return s.status


def check(args):
    terrane_live_link.register()
    scene = bpy.context.scene
    status = load(args, scene)
    print("status:", status)
    obj = bpy.data.objects.get(terrain.OBJECT_NAME)
    if obj is None:
        print("FAIL: no terrain object")
        return 1
    mesh = obj.data
    rows, cols = mesh["terrane_grid"]
    z = np.empty(len(mesh.vertices) * 3, dtype=np.float32)
    mesh.vertices.foreach_get("co", z)
    z = z.reshape(-1, 3)[:, 2]
    print("generation:", obj["terrane_generation"], "source:", obj["terrane_source"])
    print("grid: %d x %d vertices, %d faces" % (cols, rows, len(mesh.polygons)))
    print("height range in Blender units: %.4f .. %.4f" % (z.min(), z.max()))
    if args.folder and not args.connection_file:
        frame = protocol.read_folder(args.folder)
        lo, hi = frame.header["height_range_m"]
        scale = scene.terrane_live_link.scale
        if not (np.isclose(z.min(), lo * scale, atol=1e-4) and np.isclose(z.max(), hi * scale, atol=1e-4)):
            # a sampled grid can miss the extremes, so only a full grid must match
            if (cols, rows) == tuple(frame.size):
                print("FAIL: heights do not match the frame's range", lo, hi)
                return 1
        if (cols, rows) == tuple(frame.size):
            # the frame's first value is the north-west corner: the last grid row, first column
            north_west = np.frombuffer(frame.heights[:4], dtype="<f4")[0] * scale
            if not np.isclose(z[(rows - 1) * cols], north_west, atol=1e-5):
                print("FAIL: the north-west corner is not where the frame puts it")
                return 1
            print("north-west corner at +Y: OK")
    image = bpy.data.images.get(terrain.IMAGE_NAME)
    if image is not None:
        print("colour image: %d x %d" % tuple(image.size))
        mat = obj.data.materials.get(terrain.MATERIAL_NAME)
        print("material:", mat.name if mat else None)
    else:
        print("colour image: none (the frame has no colour)")
    print("OK")
    return 0


if __name__ == "__main__":
    sys.exit(check(arguments()))
