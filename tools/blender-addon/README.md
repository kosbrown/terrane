# Terrane Live Link for Blender

The add-on loads the terrain that Terrane's 3D view shows into Blender, on each update
(package HL31). It makes one object, **Terrane Terrain**: a grid mesh of the height, with
the colour as an image texture in the material **Terrane Terrain**.

The add-on reads files and connects only to this computer: to a Unix socket or to a
loopback address (127.0.0.1 or ::1). It refuses any other address and never listens on a
port.

## Files

| File | What it does |
|---|---|
| `terrane_live_link/__init__.py` | The add-on: settings, the panel, Connect and Disconnect, the timer (every 0.25 s). |
| `terrane_live_link/protocol.py` | Reads the watched folder, the connection file and the socket stream. No `bpy`. |
| `terrane_live_link/terrain.py` | Makes and updates the mesh, the image and the material. |
| `tests/test_protocol.py` | Unit tests of `protocol.py` (`python3 -m unittest discover -s tools/blender-addon/tests`). |
| `tests/live_client.py` | Connects to a running Terrane with the add-on's client and prints the first frame header. |
| `tests/blender_check.py` | Loads a frame into Blender with the add-on and checks the mesh and the colour. |

## Install

1. Use the zip in the Terrane package, `share/terrane/blender/terrane_live_link-<version>.zip`.
   Or make a zip of the folder `terrane_live_link` (the zip must hold the folder):
   `cd tools/blender-addon && zip -r terrane_live_link.zip terrane_live_link -x '*__pycache__*'`
2. In Blender 4.2 or later: Edit > Preferences > Add-ons > the menu at the top right >
   Install from Disk..., choose the zip, then switch on **Terrane Live Link**.
3. In the 3D view, press N and open the **Terrane** tab.

## Use

In Terrane, open **File > Live link to Blender...**.

- **Watched folder.** Switch on **Export to a folder**. Each update writes
  `terrane-live-<n>.height.f32`, `terrane-live-<n>.color.png` (when the 3D view shows a
  colour) and then `terrane-live.json`. Each file goes to a temporary name first and is
  then renamed, so a file you can see is complete. The default folder is
  `~/.local/share/terrane/live-link` (`$XDG_DATA_HOME/terrane/live-link`); **Choose
  folder...** changes it. In Blender set **Source** to **Watched folder**, set **Folder** to
  the same folder and click **Connect**.
- **Local socket.** Switch on **Serve a local socket** (Unix socket or 127.0.0.1). Terrane
  writes the address and a new token to `live-link.json` in its config folder
  (`~/.config/terrane/live-link.json`, mode 0600). In Blender set **Source** to **Local
  socket**; leave **Connection file** empty for the default place and click **Connect**.
  A client without the right token gets "ERR wrong token" and is disconnected.

**Scale** is Blender units per metre (default 0.001: one unit is one kilometre). **Max
vertices per side** (default 1024) limits the mesh: a larger picture uses every n-th
pixel. The mesh is centred on the origin, Z up, north at +Y.

## Formats

Heights are f32 little endian in metres, colour is 8-bit sRGB RGBA, rows north first
(the order of image files). The header (in `terrane-live.json` and in front of every
socket frame) has `protocol` (1), `generation`, `width`, `height`, `pixel_m`, `origin_m`,
`height_range_m`, `rows`, `source`, `height_bytes` and `color_bytes`. The manifest adds
`height_file` and `color_file`. A socket frame is `TLF1`, the header length (u32 little
endian), the header JSON, the heights and the colour.

## Manual check

Do this check once on a computer with Blender and a display; the steps were run on the
build machine with the `bpy` module (Blender 5.3.1 as a Python module), see
`docs/dev/handoff/HL31.md`.

1. Start Terrane and open a template, for example Mountain Range (File > New). Wait until
   the 3D view shows the terrain with its colour.
2. Open File > Live link to Blender... and switch on **Export to a folder**. The status
   line says "Update n sent: W x H pixels with colour".
3. Look in the folder: `terrane-live.json`, `terrane-live-<n>.height.f32` and
   `terrane-live-<n>.color.png` are there, and no file ends in `.tmp`.
4. Start Blender, install the add-on (above), set **Source** to **Watched folder**, set
   **Folder**, click **Connect**. Expected: the object **Terrane Terrain** appears with the
   terrain's shape; in Material Preview the colour matches Terrane's 3D view, north at +Y.
5. In Terrane change a parameter (for example the Noise seed). Expected: within about one
   second Blender shows the new shape; the status says the new update number.
6. Switch on **Serve a local socket** in Terrane. In Blender click **Disconnect**, set
   **Source** to **Local socket**, click **Connect**. Expected: the same terrain; a change in
   Terrane shows in Blender without new files.
7. Refusals: run `python3 tools/blender-addon/tests/live_client.py
   ~/.config/terrane/live-link.json --token wrong`. Expected: "Terrane refused the
   connection: ERR wrong token" and exit code 3. Run `ss -ltnp | grep terrane` with the
   127.0.0.1 socket on: the only listening address is `127.0.0.1:<port>`.

Without a display the same check runs as
`blender -b --factory-startup --python tools/blender-addon/tests/blender_check.py -- FOLDER`
(or `python tests/blender_check.py FOLDER` where the `bpy` module is installed).

## Licence

The add-on (this folder, `tools/blender-addon`) is free software under the GNU General
Public License, version 3 or (at your option) any later version (`GPL-3.0-or-later`). The
full text is in [`LICENSE`](LICENSE); each Python file starts with the SPDX line
`GPL-3.0-or-later`. Blender's Python interface is under the GPL, so the add-on is too.

The Terrane app and the rest of this repository are proprietary (the root
[`LICENSE`](../../LICENSE)). The app and the add-on are separate programs: they exchange
data only through the live-link files and the local socket described above.
