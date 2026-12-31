# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 the Terrane authors

"""Terrane Live Link: shows the terrain of Terrane's 3D view in Blender (HL31).

Terrane (File > Live link to Blender...) writes each update to a watched folder or
streams it over a local socket. This add-on loads it into one object, "Terrane
Terrain", with its colour as a material. It reads files and connects only to this
computer (a Unix socket or a loopback address); it never opens a network port.

Panel: View3D > Sidebar (N) > Terrane.
"""

import bpy

from . import protocol

bl_info = {
    "name": "Terrane Live Link",
    "author": "Terrane",
    "version": (1, 2, 7),
    "blender": (4, 2, 0),
    "location": "View3D > Sidebar > Terrane",
    "description": "Load the terrain of Terrane's 3D view on each update (watched folder or local socket)",
    "category": "Import-Export",
}

# Seconds between two looks at the folder or the socket.
POLL_INTERVAL_S = 0.25


class _Link:
    """State of the running link (not saved in the .blend file)."""

    running = False
    client = None
    last_generation = None


def _settings(context):
    return context.scene.terrane_live_link


def _set_status(settings, text):
    if settings.status != text:
        settings.status = text


def poll_once(scene):
    """Look for a new frame once and show it; returns True when one was shown."""
    s = scene.terrane_live_link
    try:
        frame = _next_frame(s)
    except protocol.LinkError as e:
        _set_status(s, str(e))
        if _Link.client is not None:
            _Link.client.close()
            _Link.client = None
        return False
    if frame is None:
        return False
    from . import terrain
    terrain.apply_frame(frame, scale=s.scale, max_side=s.max_side)
    _Link.last_generation = frame.generation
    w, h = frame.size
    _set_status(s, "Update %d: %d x %d pixels from %s"
                % (frame.generation, w, h, frame.header.get("source") or "Terrane"))
    return True


def _next_frame(s):
    if s.mode == "FOLDER":
        if not s.folder:
            raise protocol.LinkError("Choose the folder Terrane exports to")
        folder = bpy.path.abspath(s.folder)
        return protocol.read_folder(folder, _Link.last_generation)
    if _Link.client is None:
        path = bpy.path.abspath(s.connection_file) or protocol.default_connection_file()
        _Link.client = protocol.StreamClient(protocol.read_connection_file(path))
    return _Link.client.poll()


def _timer():
    if not _Link.running:
        return None
    scene = bpy.context.scene
    if scene is not None:
        poll_once(scene)
    return POLL_INTERVAL_S


def start():
    _Link.running = True
    _Link.last_generation = None
    if not bpy.app.timers.is_registered(_timer):
        bpy.app.timers.register(_timer, first_interval=0.0, persistent=True)


def stop():
    _Link.running = False
    if _Link.client is not None:
        _Link.client.close()
        _Link.client = None
    if bpy.app.timers.is_registered(_timer):
        bpy.app.timers.unregister(_timer)


class TERRANE_PG_live_link(bpy.types.PropertyGroup):
    mode: bpy.props.EnumProperty(
        name="Source",
        items=[
            ("FOLDER", "Watched folder", "Load terrane-live.json from a folder when it changes"),
            ("SOCKET", "Local socket", "Receive each update over Terrane's local socket"),
        ],
        default="FOLDER",
    )
    folder: bpy.props.StringProperty(
        name="Folder",
        description="The folder Terrane exports to (Terrane shows it in the live-link window)",
        subtype="DIR_PATH",
        default="",
    )
    connection_file: bpy.props.StringProperty(
        name="Connection file",
        description="live-link.json in Terrane's config folder; empty = the default place",
        subtype="FILE_PATH",
        default="",
    )
    scale: bpy.props.FloatProperty(
        name="Scale",
        description="Blender units per metre (0.001: one unit is one kilometre)",
        default=0.001,
        min=1e-6,
        soft_max=1.0,
        precision=4,
    )
    max_side: bpy.props.IntProperty(
        name="Max vertices per side",
        description="A larger picture uses every n-th pixel",
        default=1024,
        min=2,
        max=16384,
    )
    status: bpy.props.StringProperty(name="Status", default="Not connected")


class TERRANE_OT_live_link_start(bpy.types.Operator):
    bl_idname = "terrane.live_link_start"
    bl_label = "Connect"
    bl_description = "Load each update from Terrane"

    def execute(self, context):
        start()
        _set_status(_settings(context), "Waiting for Terrane")
        return {"FINISHED"}


class TERRANE_OT_live_link_stop(bpy.types.Operator):
    bl_idname = "terrane.live_link_stop"
    bl_label = "Disconnect"
    bl_description = "Stop loading updates from Terrane"

    def execute(self, context):
        stop()
        _set_status(_settings(context), "Not connected")
        return {"FINISHED"}


class TERRANE_PT_live_link(bpy.types.Panel):
    bl_label = "Terrane Live Link"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "Terrane"

    def draw(self, context):
        s = _settings(context)
        layout = self.layout
        layout.prop(s, "mode", expand=True)
        if s.mode == "FOLDER":
            layout.prop(s, "folder")
        else:
            layout.prop(s, "connection_file")
        layout.prop(s, "scale")
        layout.prop(s, "max_side")
        if _Link.running:
            layout.operator(TERRANE_OT_live_link_stop.bl_idname, icon="PAUSE")
        else:
            layout.operator(TERRANE_OT_live_link_start.bl_idname, icon="PLAY")
        layout.label(text=s.status)


CLASSES = (
    TERRANE_PG_live_link,
    TERRANE_OT_live_link_start,
    TERRANE_OT_live_link_stop,
    TERRANE_PT_live_link,
)


def register():
    for cls in CLASSES:
        bpy.utils.register_class(cls)
    bpy.types.Scene.terrane_live_link = bpy.props.PointerProperty(type=TERRANE_PG_live_link)


def unregister():
    stop()
    del bpy.types.Scene.terrane_live_link
    for cls in reversed(CLASSES):
        bpy.utils.unregister_class(cls)
