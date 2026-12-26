# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 the Terrane authors

"""Turning a live-link frame into a Blender mesh and material (HL31).

The terrain is one object, "Terrane Terrain", with a grid mesh: one vertex per height
pixel (or per n-th pixel when the picture is larger than the add-on's limit), centred
on the origin, Z up, south at -Y. Its material "Terrane Terrain" shows the colour
image "Terrane Color" through UVs. When only the heights change and the grid size
stays, the add-on moves the vertices instead of building a new mesh.
"""

import bpy
import numpy as np

OBJECT_NAME = "Terrane Terrain"
MATERIAL_NAME = "Terrane Terrain"
IMAGE_NAME = "Terrane Color"


def apply_frame(frame, scale=0.001, max_side=1024):
    """Show ``frame`` (a protocol.Frame) in the scene; returns the object."""
    w, h = frame.size
    heights = np.frombuffer(frame.heights, dtype="<f4").reshape(h, w)
    # rows north first in the frame; the grid runs south to north
    heights = np.flipud(heights)
    step = max(1, -(-max(w, h) // max_side))
    grid = np.ascontiguousarray(heights[::step, ::step], dtype=np.float32)
    pixel = frame.header["pixel_m"] * step * scale
    obj = _terrain_object()
    _update_mesh(obj.data, grid, pixel, scale)
    image = _update_image(frame)
    if image is not None:
        _ensure_material(obj, image)
    obj["terrane_generation"] = frame.generation
    obj["terrane_source"] = frame.header.get("source", "")
    return obj


def _terrain_object():
    obj = bpy.data.objects.get(OBJECT_NAME)
    if obj is not None and obj.type == "MESH":
        return obj
    mesh = bpy.data.meshes.new(OBJECT_NAME)
    obj = bpy.data.objects.new(OBJECT_NAME, mesh)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def _grid_xy(rows, cols, pixel):
    xs = (np.arange(cols, dtype=np.float32) - (cols - 1) / 2.0) * pixel
    ys = (np.arange(rows, dtype=np.float32) - (rows - 1) / 2.0) * pixel
    return np.meshgrid(xs, ys)


def _update_mesh(mesh, grid, pixel, scale):
    rows, cols = grid.shape
    gx, gy = _grid_xy(rows, cols, pixel)
    co = np.stack([gx, gy, grid * scale], axis=-1).astype(np.float32).ravel()
    same_grid = (len(mesh.vertices) == rows * cols
                 and mesh.get("terrane_grid") == [rows, cols])
    if same_grid:
        mesh.vertices.foreach_set("co", co)
        mesh.update()
        return
    mesh.clear_geometry()
    mesh.vertices.add(rows * cols)
    mesh.vertices.foreach_set("co", co)
    if rows > 1 and cols > 1:
        _add_faces(mesh, rows, cols)
    mesh["terrane_grid"] = [rows, cols]
    mesh.update()


def _add_faces(mesh, rows, cols):
    y, x = np.mgrid[0:rows - 1, 0:cols - 1]
    a = (y * cols + x).ravel()
    quads = np.stack([a, a + 1, a + 1 + cols, a + cols], axis=-1)
    faces = len(a)
    mesh.loops.add(faces * 4)
    mesh.loops.foreach_set("vertex_index", quads.astype(np.int32).ravel())
    mesh.polygons.add(faces)
    mesh.polygons.foreach_set("loop_start", np.arange(0, faces * 4, 4, dtype=np.int32))
    mesh.polygons.foreach_set("use_smooth", np.ones(faces, dtype=bool))
    uv = mesh.uv_layers.new(name="UVMap")
    corner_u = np.stack([x, x + 1, x + 1, x], axis=-1).ravel() / (cols - 1)
    corner_v = np.stack([y, y, y + 1, y + 1], axis=-1).ravel() / (rows - 1)
    uv.data.foreach_set("uv", np.stack([corner_u, corner_v], axis=-1).astype(np.float32).ravel())


def _update_image(frame):
    """Copy the frame's colour into the image "Terrane Color"; None without colour."""
    w, h = frame.size
    if frame.color_path:
        loaded = bpy.data.images.load(frame.color_path, check_existing=False)
        try:
            pixels = np.empty(w * h * 4, dtype=np.float32)
            loaded.pixels.foreach_get(pixels)
        finally:
            bpy.data.images.remove(loaded)
    elif frame.color_rgba8:
        rgba = np.frombuffer(frame.color_rgba8, dtype=np.uint8).reshape(h, w, 4)
        # north first in the frame; Blender's image rows start at the bottom
        pixels = (np.flipud(rgba).astype(np.float32) / 255.0).ravel()
    else:
        return None
    image = bpy.data.images.get(IMAGE_NAME)
    if image is None or image.size[0] != w or image.size[1] != h:
        if image is not None:
            bpy.data.images.remove(image)
        image = bpy.data.images.new(IMAGE_NAME, w, h, alpha=True)
    image.pixels.foreach_set(pixels)
    image.update()
    image.pack()
    return image


def _ensure_material(obj, image):
    mat = bpy.data.materials.get(MATERIAL_NAME)
    if mat is None:
        mat = bpy.data.materials.new(MATERIAL_NAME)
        mat.use_nodes = True
    nodes = mat.node_tree.nodes
    tex = nodes.get(IMAGE_NAME)
    if tex is None:
        tex = nodes.new("ShaderNodeTexImage")
        tex.name = IMAGE_NAME
        tex.location = (-400, 300)
        bsdf = next((n for n in nodes if n.type == "BSDF_PRINCIPLED"), None)
        if bsdf is not None:
            mat.node_tree.links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
    tex.image = image
    if obj.data.materials.get(MATERIAL_NAME) is None:
        obj.data.materials.append(mat)
