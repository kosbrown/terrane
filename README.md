<div align="center">

# Terrane

**Build worlds from nodes, on Linux.**

[![Latest release](https://img.shields.io/github/v/release/kosbrown/terrane?label=release&color=2f6fe4)](https://github.com/kosbrown/terrane/releases/latest)
![System: Linux x86-64](https://img.shields.io/badge/system-Linux%20x86--64-171b20)
![Written in Rust](https://img.shields.io/badge/written%20in-Rust-c9834a)
![111 nodes](https://img.shields.io/badge/nodes-111-7cc66a)

[**Download**](https://github.com/kosbrown/terrane/releases/latest) · [**Open the live website**](https://kosbrown.github.io/terrane/) · [Quick start](#quick-start) · [Changes](CHANGELOG.md)

<a href="https://kosbrown.github.io/terrane/"><img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/hero.webp" width="100%" alt="Moving picture: a volcano with lava at the sea, then a city in a valley, moving plates, a storm, a cave with a river, and a whole planet cut open"></a>

<sub>Concept drawing of the plan. Click it to open the live version, where you can move the time and the weather yourself.</sub>

</div>

## The app

<img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/app.webp" width="100%" alt="The Terrane window: node list on the left, a volcano in the 3D view, the node graph below, and the settings on the right">

Terrane is a desktop app for people who make terrain: for games, maps, films and books.
Connect nodes, and see the land change in 3D. Then build it to files, from 1K up to 256K.

| Shape | Color | Build |
|:--|:--|:--|
| Erosion, rivers, lakes, sand, snow, ice, volcanoes, roads and paint | Palettes, photo gradients, rock layers, water and three map styles | Heightmaps, meshes, masks, color images, USD scenes and a live link to Blender |

### One land, three maps

| Natural | Old map | Inverse grey |
|:-:|:-:|:-:|
| <img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/natural.webp" width="280" alt="Green land in a dark blue sea"> | <img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/oldmap.webp" width="280" alt="The same land in brown ink on paper"> | <img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/inverse.webp" width="280" alt="The same land in dark grey with light rivers"> |

## New in 1.2.9: 8K on small computers

- **8K builds need much less memory.** A large test project at 8192 px needs about 4 GB. A build that
  stops keeps its finished tiles, and **Force resume** continues it.
- **A report for each build:** the time, the memory and the slowest nodes. After a stop it names the
  likely cause and what to do.
- **Lava stops at the water.** It turns to dark rock at the sea and at lakes, and white steam rises.
- **Place settlements with the right mouse button,** and pull a ring to change or turn them.
- **The window gives memory back** when you do not work in it.

## New in 1.2.8: less memory, more help

- **Auto connect** (**Ctrl+Shift+L**) connects open inputs and repairs wrong wires. It tells you what it
  changed and why. One undo takes it back.
- **Masks go from node to node by themselves.** Put a node in the middle, and it hands the masks on.
- **Less memory.** Old results go when the preview is complete. A build that does not fit into the memory does
  not start, and Terrane offers a size that fits.
- **Faster, with the same results.** Thermal Erosion and Light Bake gain the most.
- **Neon** is a second look for the graph: **Settings > Appearance > Graph colors**.

## New in 1.2.7: First Settlers

**Villages that grow where people can live.** Four new nodes: Mineral Deposits, Natural Ways, Resource
Map and Settlements. People need water, food, firewood, building material and good land. Trade joins
the villages, and Road Network makes the roads.

<img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/village-years.webp" width="100%" alt="The same coast four times: two villages at the start, then more villages, fields and roads after 200, 400 and 800 years">

<sub>The template **First Village** at the start, and after 200, 400 and 800 years.</sub>

**Learn it in the app.** Two of the 13 lessons use this template: **Find a place for a village** and **From
ore to trade routes**. You find them in **Help > Tutorials...**.

## New in 1.1.6: Ember Tide

**Volcanoes and lava.** Three new nodes make the cone, let the lava flow downhill, and color it.

<img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/volcano3d.webp" width="100%" alt="A volcano in 3D, with lava streams on its sides">

| Steep cone | Wide crater with a lava lake | Small cone |
|:-:|:-:|:-:|
| <img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/volcano.webp" width="280" alt="Volcano island from above, with many lava streams"> | <img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/caldera.webp" width="280" alt="Volcano island from above, with a wide crater full of lava"> | <img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/cone.webp" width="280" alt="Volcano island from above, with a small crater"> |

**Color images with depth.** The same land, before and after:

| Mountains stand out | The sea starts to move |
|:-:|:-:|
| <img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/relief.webp" width="430" alt="A flat green island before; clear mountains with snow after"> | <img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/waves.webp" width="430" alt="A plain dark sea before; light shores, foam and waves after"> |
| **Lakes keep their true shape** | **Lava keeps the crater dry** |
| <img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/lakes.webp" width="430" alt="Two lakes with walls of sand before; clean lakes after"> | <img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/crater.webp" width="430" alt="Test view of the data: blue water in the crater before; orange lava after"> |

All changes of all versions are in the [CHANGELOG](CHANGELOG.md).

## Roadmap

One world, and it grows with each update. There are no dates, because the plan can still change.
The pictures are concept drawings.

<table>
<tr><td colspan="2"><img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/r-ember.webp" width="100%" alt="A volcano at the sea, with the rock layers and the magma below"><br><b>1.1.6 Ember Tide</b> · out now<br>Volcanoes, lava, waves, and color images with relief.</td></tr>
<tr><td width="50%" valign="top"><img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/r-swift.webp" width="100%" alt="The same land, calculated square by square"><br><b>1.1.7 Swift Current</b> · out now<br>Less waiting and less memory. A safe new start when the graphics card has a problem.</td>
<td width="50%" valign="top"><img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/r-settlers.webp" width="100%" alt="A city with fields in a green valley"><br><b>1.2.7 First Settlers</b> · out now<br>Resources follow the rules of nature. Villages, towns and cities grow in the good places. Trade routes join them.</td></tr>
<tr><td valign="top"><img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/r-restless.webp" width="100%" alt="An ocean plate goes down below the land"><br><b>1.3.x Restless Ground</b> · planned<br>Tectonic plates. Mountains, volcanoes and ore get a reason.</td>
<td valign="top"><img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/r-storm.webp" width="100%" alt="Rain and dark clouds over snow mountains"><br><b>1.4.x Storm Glass</b> · planned<br>Weather that moves over your own land: clouds, rain, storms and tides.</td></tr>
<tr><td valign="top"><img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/r-rivers.webp" width="100%" alt="A cave with a river in the rock below a valley"><br><b>1.5.x Hidden Rivers</b> · planned<br>Water goes into the ground and makes caves.</td>
<td valign="top"><img src="https://raw.githubusercontent.com/kosbrown/terrane/gh-pages/readme/r-worlds.webp" width="100%" alt="A planet in space, cut open to its glowing core"><br><b>1.6.x Drifting Worlds</b> · planned<br>A whole planet with moving continents and its own weather.</td></tr>
</table>

---

## About Terrane

**Terrane is a native Linux desktop app for procedural terrain design.**
You build a terrain from nodes. You import a heightmap, or you generate one in the app.
Then you shape it with erosion, rivers, sand, snow, ice, roads and paint.
You colour it, light it and export it at sizes from 1K up to 256K.

Terrane is an original product. It is written in Rust. The UI uses eframe/egui on wgpu, and the 3D
viewport uses wgpu.

> **Status: M0 to M5 are done.** Milestones **M0** to **M4** are built
> and merged: the app opens a project, edits it with undo, shows it in the 3D viewport and builds it
> to files, with 96 nodes in 20 packs. M4 "Proof and delivery" added measured speeds, scale tests,
> 12 templates, this package and README, the Tempestarium and USD exports, a guided tutorial,
> Import heightmap and Generate heightmap. The end phase **M5** is built and merged (PR #22,
> 2026-12-25): a climate pack from the Tempestarium
> model, six more GPU kernels, four more nodes and a live link to Blender (101 nodes in 21 packs).
> After M5, **map styles** add one-click map looks (Natural, Old map, Inverse grey), Export color
> image and two nodes, Relief Shade and Value Lines (103 nodes in 21 packs); see
> [`docs/dev/map-styles/README.md`](docs/dev/map-styles/README.md). Version 1.1.3 adds the node
> Combine Masks, and 1.1.6 adds Volcano, Lava Flow and Lava Tint. Version 1.2.7
> adds Mineral Deposits, Natural Ways, Resource Map and Settlements (111 nodes in 22 packs).
> See [Built in M5](#built-in-m5) and [Status](#status).

Contents: [Install](#install) · [Quick start](#quick-start) · [Command-line examples](#command-line-examples)
· [Sizes and speed](#sizes-and-speed) · [Threads and GPU](#threads-and-gpu)
· [Proved and not proved](#what-is-proved-and-what-is-not) · [Feature status](#feature-status)
· [Troubleshooting](#troubleshooting) · [Status](#status) · [Build from source](#build-from-source)
· [Licence](#licence)

## What Terrane does

- **Node graph and layer stack.** Edit the same project as a graph of nodes or as a stack of layers.
- **Start from any source.** Generate terrain from noise and landforms, or import a heightmap
  (PNG, TIFF, EXR, RAW, JPEG, WebP, SVG) or a mesh (OBJ, glTF, STL).
- **Simulations.** Hydraulic and thermal erosion, river channels and water bodies, wind-blown sand,
  snow cover. Ice flow and glacial carving come in a reduced form in v1.
- **Paths and paint.** Draw paths for rivers and roads (Route Grade), paint masks and sketch heights
  directly on the terrain.
- **Surfacing and colour.** Rock layers and joints, data maps (slope, curvature, occlusion, sun exposure),
  palette and photo-gradient colouring, light bakes and camera renders.
- **Live 3D viewport.** An **isometric** view by default (orthographic, 45° around, 35° up).
  You can orbit the camera to any angle, look straight down, and switch to perspective.
- **Large builds.** Previews up to 8K, tiled builds up to 256K × 256K, with exact tile seams.
- **Multithreaded.** Nodes, graph branches and tiles run on all CPU cores.
  On the CPU path, the result is the same for any thread count.
- **Optional GPU compute.** Four nodes have GPU (wgpu compute) kernels. The CPU result is the
  reference, and Terrane falls back to the CPU when the GPU fails.
- **Export.** Heightmaps (PNG 8/16, TIFF 16/32f, BigTIFF, EXR, RAW r16/r32), colour and masks
  (also lossless WebP), meshes (OBJ, PLY, GLB), point clouds, SVG paths, splat and normal maps,
  USD scenes.
- **Weather simulation export.** An export for the Tempestarium weather simulator
  (heightmap PNG plus a settings file).
- **Command-line tool.** `terrane` evaluates and builds projects without a window.

## Install

### Requirements

| | |
|---|---|
| System | Linux on x86-64 with **glibc 2.39 or newer** (Ubuntu 24.04, Debian 13, Fedora 40 or newer). The programs link only to glibc; `ldd` lists `libc`, `libm`, `libgcc_s` and the loader. |
| Window | X11 or Wayland (the app loads `libX11`/`libxcb`/`libxkbcommon`/`libxkbcommon-x11` or `libwayland-client` at start). The command-line tool needs no window system. |
| File dialogs | The app uses the file dialogs of your desktop, through the desktop portal (`xdg-desktop-portal` with the back end of your desktop). Without them it uses its own file browser. `TERRANE_FILE_DIALOGS=builtin` always uses the browser of the app. |
| Graphics | **No GPU is needed.** The app draws its window with Vulkan: the driver of your graphics card (Mesa for AMD and Intel, the NVIDIA driver) or the software driver **lavapipe** (`mesa-vulkan-drivers`). With no Vulkan driver at all, the window falls back to OpenGL ES through EGL (Mesa's llvmpipe works); everything is then computed on the CPU. The command-line tool needs neither; without Vulkan it computes on the CPU. |
| Memory | Depends on the graph and the size. Measured peaks on the 15 GB dev machine: 0.79 GiB (light graph, 4K), 8.82 GiB (Mountain Range template, 4K), 10.71 GiB (light graph, 16K, default budget); the Mountain Range template does not build at 8K in 15 GB. See [Sizes and speed](#sizes-and-speed). |
| Disk | The package: 32.5 MiB to download, 97.7 MiB unpacked (version 1.0.0, as `cargo xtask package` prints it). Builds need much more: a 256K build needs 415 GB or more. |

### From the tar.gz (the guaranteed package)

```bash
tar -xzf terrane-1.2.9-linux-x86_64.tar.gz
cd terrane-1.2.9-linux-x86_64
./bin/terrane-app                 # run in place, or:
./install.sh                      # links terrane and terrane-app into ~/.local/bin, adds the menu entry
./install.sh --uninstall          # removes the links, the menu entry and the icon again
```

The package holds `bin/terrane` (command line), `bin/terrane-app` (the app), `assets/templates`,
`assets/examples` and `assets/tour` (share data the app reads next to `bin/`), the menu entry and icon under
`share/`, the Blender add-on `share/terrane/blender/terrane_live_link-1.2.9.zip` (install it in
Blender with Install from Disk; see [`tools/blender-addon`](tools/blender-addon/README.md)),
`install.sh`, this README, `LICENSE`, `THIRD-PARTY.md` and the licence texts of every bundled
component under `licenses/`. `install.sh` copies nothing out of the folder: keep the folder
where it is. Check the download with `sha256sum -c terrane-1.2.9-linux-x86_64.tar.gz.sha256`.

### AppImage (best effort)

`packaging/appimage.sh <package .tar.gz> [out dir]` makes an AppDir from the tar.gz and, when
`appimagetool` is installed, `Terrane-1.2.9-x86_64.AppImage`. The AppImage starts the app; give
`terrane` as the first argument to run the command-line tool
(`./Terrane-1.2.9-x86_64.AppImage terrane info my.terrane`). The tar.gz is the tested package; the
AppImage is not part of the definition of done.

### Updates

When the app starts, it asks GitHub for the newest version, at most once a day. If there is one, it
offers it; nothing is downloaded or changed before you press **Update**. With the keyboard,
Shift+Tab goes to the buttons of the offer.

- **What is sent:** one HTTPS request to `api.github.com` with the User-Agent `Terrane`. It has no
  version number, no identifier and nothing about you or your projects. As with every web request,
  GitHub sees your IP address. The app uses the `curl` command for it.
- **How to turn it off:** Settings > Appearance > **Check for updates at start**. Help > **Check for
  updates**, or the same button in Help > About Terrane, still asks when you want it.
- **What Update does:** it downloads the new version and checks its SHA-256. A tar.gz package goes
  into a new folder next to the present one, which stays; if you used `install.sh`, the links and
  the menu entry change to the new version. A shortcut of your own to the old folder still starts
  the old version; change it to the new folder. An AppImage is replaced. After an error, your version
  does not change.
- **When Update only opens the release page:** for a build from source, for a folder that you
  cannot write to, when the release has no file for your install, and when the app runs as root.
  Terrane never asks for administrator rights.

### Making the package

```bash
cargo xtask package               # release build, library check, tar.gz + .sha256 in <target dir>/package/
cargo xtask package --no-build    # package the binaries already in <target dir>/release
cargo xtask package --third-party # regenerate THIRD-PARTY.md only
packaging/test-clean.sh <tar.gz>  # test it in a clean environment (env -i, lavapipe, no Vulkan, chroot)
```

### Making a release

Push a version tag. GitHub Actions (`.github/workflows/release.yml`) then builds the tar.gz, the
AppImage and the Blender add-on zip, tests the packages, and makes the GitHub release with these
files and their `.sha256` files.

```bash
git tag -a v1.1.0 -m "Terrane 1.1.0"
git push origin v1.1.0
```

- The tag sets the version of the build. `Cargo.toml` can still have the old number.
- The release text is the `## 1.1.0` section of `CHANGELOG.md`. Without that section, GitHub makes
  the text from the merged pull requests.
- A tag with a suffix, such as `v1.1.0-rc.1`, makes a pre-release.
- A tag made on the GitHub release page works too: the files are added to that release.

## Quick start

1. Start the app: `terrane-app` (or Terrane in the application menu after `./install.sh`).
2. Close **About Terrane**. The **Templates** tab at the left shows the templates (**Help > Welcome**
   shows them too). Double-click one, for example **Dune Field**.
   Four map templates have a lesson of their own: **Help > Tutorials...**, group **Maps**.
   **Volcano Island** has the lesson **Make a volcano**, and **First Village** has two lessons.
3. The graph is in the middle, the 3D view on the right. Click a node to see its parameters in the
   inspector; drag a slider and the view updates.
4. Open the **Build** tab in the inspector and choose a profile (Draft 1K, Preview 4K, Final 8K,
   ...). It also sets the width of the image.
5. If you want another size, set the **Image size** below the profile, for example 800 x 600 px.
   Landform and Noise show the same size, and all nodes use it.
6. Press Build. The files go to the profile's output folder next to the project.

The command line does the same without a window:

```bash
terrane build assets/templates/dune-field.terrane --res 1024 --out dunes-1k
```

## Command-line examples

```bash
terrane info my.terrane                                  # world, nodes and problems of a project
terrane eval my.terrane --node Erosion --res 2048 --out erosion.png    # one node (id, label or type id) to PNG + hillshade
terrane plan my.terrane --profile "Final 8K"             # time, memory and disk estimate of a build
terrane build my.terrane --profile "Final 8K" --out build-8k            # tiled build to files
terrane build my.terrane --res 4096 --tile 2048 --mem-budget 6G --threads 4 --out build-4k
terrane build my.terrane --profile "Final 8K" --out build-8k --resume   # continue after a stop
terrane build my.terrane --variants 4 --out variants     # four seed variants in one build
terrane render my.terrane --out views                    # the pictures of the project's Camera View node
terrane export tempestarium my.terrane --node 7 --out tempest           # Tempestarium height PNG + settings (node 7: the height Output)
terrane gpu info                                         # which Vulkan adapter Terrane would use
terrane cache info                                       # build scratch and GPU cache folders
terrane --help                                           # every command; terrane <command> --help for its flags
```

`my.terrane` stands for your project. `--node` takes a node id (`terrane info` lists the ids), a
label you gave the node, or a type id that only one node of the graph has; the nodes of the
templates have no labels and more than one Output node, so name those by id.
`--threads N|auto`, `--compute auto|cpu|gpu` and `--gpu-adapter NAME|INDEX` work on every command
that evaluates. Exit codes: 0 done, 1 error, 2 cancelled, 3 refused by a preflight check (for
example not enough disk or memory).

## Sizes and speed

Every time and memory figure here comes from [`docs/perf/final`](docs/perf/final/README.md): a
**measurement** on the dev machine (Intel Xeon @ 2.10 GHz, 4 cores, 15 GB RAM, no GPU), or an
**estimate** where it says so. The machine was shared with other builds while it measured (load
3-15), so times at 4 threads are 1.5-3x slower than a quiet machine would give. File sizes are
computed (pixels × bytes per pixel).

| Size | Pixels | 16-bit height file (computed) | 32-bit float (computed) | Light graph: build time, 4 threads | Peak memory |
|---|---:|---:|---:|---:|---:|
| 4K (4096²) | 16.8 million | 32 MiB | 64 MiB | 6.3 s (measured) | 0.79 GiB |
| 8K (8192²) | 67 million | 128 MiB | 256 MiB | 23.8 s (measured) | 2.89 GiB |
| 16K (16384²) | 268 million | 512 MiB | 1 GiB | 84.1 s (measured) | 10.71 GiB |
| 64K (65536²) | 4.3 billion | 8 GiB | 16 GiB | 0.8 h (**estimate**) | not reliable |
| 256K (262144²) | 68.7 billion | 128 GiB | 256 GiB | 6.1 h (**estimate**) | not reliable |

The *light graph* is noise, masks and blur (`tests/fixtures/m2/N01.terrane`), the light graph of the
plan. Heavier graphs, measured at 4 threads:

| Graph | Size | Time | Peak memory |
|---|---:|---:|---:|
| Dune chain | 4096 | 18.9 s | 1.40 GiB |
| Canyon chain | 4096 | 54.7 s | 3.40 GiB |
| Alpine chain | 2048 | 163.9 s | 8.72 GiB |
| Mountain Range template | 4096 (context 2048) | 356.5 s | 8.82 GiB |
| Mountain Range template | 8192 (context 4096, budget 7152 MiB) | **killed** for lack of memory after 308 s | 11.66 GiB at the kill |

Projected times for 64K and 256K (**estimates** from `terrane plan` and the measured error of the
estimate): light 0.8 h and 6.1 h, dunes 1.7 h and 26 h, canyon 2.2 h and 35 h, Mountain Range
4.9 h and 79 h, alpine 7.7 h and 123 h. A 256K build needs 415 GB (light) to 1889 GB (Mountain
Range) of disk for its output and scratch. `terrane plan` prints the estimate for your own graph;
after the measured cost update, 7 of 12 measured builds were within 2x of it (0.34-3.0x).

**Memory is not a hard limit yet.** The build's memory budget (`--mem-budget`, the profile's
Memory budget) bounds the engine's tiles, but not the memory of the nodes' whole-world
simulation step: real chains use more than the budget (see [Troubleshooting](#troubleshooting)).

## Threads and GPU

### Threads

Terrane uses all processor cores. One evaluation pool per process runs node jobs, the loops inside
nodes and tile jobs; nothing else starts threads. **On the CPU path the result is the same bits for
any thread count** (fixed work chunks, ordered sums, randomness keyed by world position; tested at
1, 2, 4 and 7 threads).

| Setting | Where | Values | Default |
|---|---|---|---|
| Threads | Settings > Performance; `--threads`; `TERRANE_THREADS` | Auto, 1 ... cores | Auto: cores - 1 in the app, all cores in `terrane` |
| Threads for a build | Build profile | Inherit, Auto, 1 ... cores | Inherit |
| Low-priority builds | Settings > Performance; profile; `--low-priority` | on, off | on for builds from the app, off in the CLI |

`RAYON_NUM_THREADS` is ignored. A tiled build of the light graph at 4096 took 7.1 s at 1 thread,
6.1 s at 2 and 6.3 s at 4, measured while other builds used 2-3 of the 4 cores; on a quiet machine
the expected 4-thread speed-up of this graph is 3-3.5x (**estimate** from the quiet kernel table
[`docs/perf/m0/baseline.md`](docs/perf/m0/baseline.md)). More than 4 cores were not measured.

### GPU

**Requirement: none.** Terrane runs without a GPU. GPU compute is optional and needs a Vulkan
driver for a graphics card: four nodes have GPU
kernels (Noise, Blur, Thermal Erosion tile phase, Occlusion). Everything else, and every whole-world
simulation step (drainage, lakes, dune fields), always runs on the CPU. With no Vulkan adapter
everything runs on the CPU; a software adapter (lavapipe) is never used for compute unless you ask
for it (`--gpu-allow-software`, for tests).

| Setting | Where | Values | Default |
|---|---|---|---|
| Compute | Settings > Performance; `--compute`; `TERRANE_COMPUTE` | Auto, CPU only, GPU preferred | Auto |
| Compute of a build | Build profile | Inherit, Auto after benchmark, Auto, CPU only, GPU preferred | Auto after benchmark: CPU until `terrane gpu bench` has run for this card and driver |
| GPU adapter | Settings > Performance; `--gpu-adapter`; `TERRANE_GPU_ADAPTER` | name or index (Settings: name) | The card that draws the window; without a window discrete, then integrated |
| GPU memory budget | Settings > Performance; `--gpu-mem` | 256 MiB ... 16 GiB | Auto |

At first use on a card and driver, every kernel runs a short **self-test** against the CPU result;
a kernel that fails stays off on that card. A GPU attempt that fails (driver error, non-finite
output, watchdog) is thrown away and the node runs again on the CPU.

What is promised (plan section 2.10):

| Case | Promise |
|---|---|
| CPU path | Same bits on every machine and for every thread count |
| Structure from the whole-world step (drainage, lakes, dunes) | Same bits on every machine and for every compute setting (always computed on the CPU) |
| GPU path, same card and driver | Same bits from run to run (target; tested on lavapipe) |
| GPU against CPU, per node | Within the kernel's tolerance (2e-5 of the scale for noise and blur; thermal 1e-3 max, 1e-4 RMS; occlusion 2/255) |
| **After a GPU node** | Smooth nodes stay close. **Discrete outputs (points, contour lines, ids, thresholded masks) can differ in a few places**, because a tiny difference can flip a threshold |
| GPU on different vendors | Each within tolerance of the CPU result; not bit-equal to each other |
| One build or one preview | One backend per node; results of CPU and GPU never mix in one cache |
| Seams between GPU tiles | Bit-equal for noise; within the tiling bounds for the others |
| Final builds | **CPU only gives the bit-exact result** on every machine |

**Measure your card** (5-15 minutes, an **estimate**: the user run on real cards recorded no duration; details in [`docs/perf/gpu/README.md`](docs/perf/gpu/README.md),
in the package `docs/gpu-benchmark.md`):

```bash
terrane gpu info                      # which card Terrane uses ("chosen")
terrane gpu selftest                  # every kernel on the card against the CPU
terrane gpu bench --out ~/terrane-gpu # timings; writes terrane-gpu-report.json and .md
```

The benchmark stores a calibration, so the build setting "Auto after benchmark" may use the card
from then on. After a driver update, run it again.

**Not tested on real hardware by the project:** the dev machine has no GPU, so every GPU test of
the build pipeline ran on lavapipe (software Vulkan). The only GPU speed figures come from
one user run (also in `docs/perf/final`): two real cards (an NVIDIA and an AMD integrated GPU) passed the
self-test and the full benchmark ([`docs/dev/m4/gpu-real/report.md`](docs/dev/m4/gpu-real/report.md));
it was a development build, so these are not release speed figures. Measured speed-up of the GPU against
the CPU (15 threads of a Ryzen 7 7800X3D) at 4096 px, transfer included:

| Kernel | NVIDIA GTX 1060 | AMD Radeon iGPU |
|---|---:|---:|
| Occlusion | 5.31x | 2.32x |
| Noise | 2.17x | 0.80x (slower) |
| Thermal Erosion | 1.68x | 1.56x |
| Blur | 0.73x (slower) | 0.33x (slower) |

One card per vendor; other cards and CPUs will differ. Not tested at all: a GPU build
started from the app's Build tab, GPU memory pressure and device loss on real drivers, and more
than one card model per vendor.

## What is proved and what is not

Full report: [`docs/verification.md`](docs/verification.md) (scale tests, Q2) and
[`docs/perf/final`](docs/perf/final/README.md) (speed and memory, Q1b).

**Proved on the dev machine:**

- Full tiled builds of the whole world at 16K, 32K and 64K (light graph; 16K and 32K also with
  Hydraulic Erosion and refine levels) finish; tiles are **bit-equal** to direct evaluations of
  the same windows; no seams.
- A build stopped with Ctrl-C and resumed gives the same bits as an uninterrupted build.
- Sparse 256K blocks at the origin, the centre and the far corner of the 262144 px grid, and one
  full 256K tile row: complete, seam-free, bit-equal to direct builds; the far corner keeps its
  precision.
- The CPU result does not change with the thread count.
- GPU kernels match the CPU within their tolerance on lavapipe, and on two real cards in one user
  run.
- The tar.gz runs in a clean environment (`env -i`, empty folder): the command line builds a
  template and the app opens it and takes screenshots, both with lavapipe and with no Vulkan driver
  and no Vulkan loader at all (the app then draws with OpenGL on llvmpipe); the command line also
  builds in a chroot that holds only the package and glibc (`packaging/test-clean.sh`).

**Not proved:**

- **No complete 256K build** was run (the disk alone would be 415 GB for the light graph).
- **Heavy chains do not build at large sizes on a 15 GB machine:** the alpine chain fails at
  4096 and above, the Mountain Range template is killed at 8K. What is proved above holds for the
  light graph and a single erosion node, not for every node at every size.
- **The memory budget is not a hard limit:** the Mountain Range template at 4K peaked at 8.82 GiB
  with a 7152 MiB budget, the light graph at 16K at 10.71 GiB with the default budget (half the RAM).
- The time estimate is within 2x for 7 of 12 measured builds, not for all.
- GPU speed on real hardware as a release figure, frame rates, and timings on more than 4 cores.
- The package was tested on one distribution (Ubuntu 24.04, the dev machine) with Xvfb; not on a
  real desktop session, not under Wayland. The AppImage ran only with
  `APPIMAGE_EXTRACT_AND_RUN=1` (no FUSE on the dev machine).

## Feature status

From [`docs/features.toml`](docs/features.toml) (one row per feature of the plan's coverage
matrix, with the tests that prove it). 112 rows: **107 proved** (65 in full, 34 in a reduced v1
form, 8 rows of plan status later that M5 built), **3 v1 rows not proved yet**, 2 planned for later.

| v1 feature not proved yet | Why |
|---|---|
| Large terrain builds up to 256K (two rows) | No complete 256K build was run; sparse blocks and one tile row are proved (above). |
| GPU benchmark on the user's machine | The commands exist and are tested on lavapipe; one user report so far. |

Reduced in v1 (proved in the reduced form): hydraulic erosion, rivers, dunes, roads, surfacing,
8K previews, ice and glaciers, debris, vegetation, the renderer and others; the `note` of each row
says what is reduced. Later (not in v1): world space, more snow tools. Eight more rows had the plan
status later and are built in M5 (next section), merged by PR #22 (2026-12-25), and proved: the
Tempestarium weather simulation inside Terrane, the second set of GPU kernels, droplets with
discharge, resynthesis, strata per block, road networks, shallow-water flow, a live link to Blender.

### Added in M4

The project owner asked for these features during M4. They are not rows of the plan's coverage
matrix. Each one is built, has tests and is merged.

| Feature | Where | State |
|---|---|---|
| Viewport layers | The 3D view drapes the colour Output on the height Output. Layer switches Shape, Color, Light, Water, Points and curves, Mask overlay, Contour overlay: View menu, Layers chip, Alt+1 ... Alt+7. A template opens in colour. | Built |
| Neutral grey base | With the Color layer off, the terrain is a neutral grey. | Built |
| No skirt walls | The terrain mesh in the 3D view has no vertical walls at its edges. | Built |
| Contour casing | The contour overlay draws a light casing on both sides of each dark line, so the line reads on dark colours of the drape. The casing shows only when you zoom in. | Built |
| Guided tutorial | Help > Tutorials... and the Welcome card "Take the tutorial": 13 short lessons with coach marks, nine about the basics and four about maps. | Built |
| Tour of all nodes | Help > Tutorials...: one graph with an example of each node type, in 14 chapters. A card explains each node, and shows the ground before and after it. | Built |
| Import heightmap | File > Import heightmap... (Ctrl+Shift+I), a Welcome button or a file drop. On an empty document Terrane makes a starter graph. | Built |
| Refine | Chips in the inspector of the Import node add Blur, Surface Style, Hydraulic Erosion, Thermal Erosion or Palette Map, one undo step each. | Built |
| Generate heightmap | File > Generate heightmap... (also on the Welcome sheet and in an empty Import node) makes a terrain from a seed and a size, with no image. Eleven kinds: Hills, Mountains, Ridged range, Dunes, Island, Uniform, Continent, Archipelago, Atoll, World map, Equirectangular (a planet map that wraps east-west). | Built |

### Built in M5

These features were built on the branch `claude/m5-build`, with tests, and merged into `main` by
PR #22 (2026-12-25). The owner approved their names on 2026-12-25. Details:
[M5 report](docs/dev/m5-report.md).

| Feature | Where | State |
|---|---|---|
| Climate from the Tempestarium model | Nodes **Climate** (one model year: seasonal rain, snow, temperature, wind, humidity, cloud, rain and snowfall masks, a colour map) and **Weather State** (one moment); template **Island with climate**. A port of the Tempestarium weather model; it agrees with the JavaScript model within 2.8e-4. Make the world at least 200 km wide. | Built |
| Ocean and tides | Tides, tidal mixing, currents, surge and lakes in the climate kernel. The Climate node does not use them yet. | Built in the kernel only |
| GPU kernels, second set | The tile phase of Hydraulic Erosion, Cut Deepen, Snow Cover and Wind Sand; Sun Shadow and Light Bake. They pass the GPU parity rule on software Vulkan; "Auto after benchmark" keeps a kernel on the processor when it is slower on your card. | Built; speed on a real GPU not measured |
| River droplets | Hydraulic Erosion, group Detail: **Droplet flow** Discharge and momentum, **River rounds**. | Built |
| Terrain Resynthesis | Node (form3d): expands or reshuffles a terrain from its own patches. | Built |
| Strata per block | Rock Layers option **Per block**. | Built |
| Road Network | Node (route): roads between towns, with roads reused. | Built |
| Water Flow | Node (water): shallow water with virtual pipes (rain, sea, open edges). | Built |
| Live link to Blender | File > **Live link to Blender...**: a watched folder or a local socket (127.0.0.1 or a Unix socket, with a token); add-on in `tools/blender-addon`. | Built |

### Workspace layout

The owner approved a new work layout on 2026-12-24. Details, a before and after sheet and a
video: [`docs/dev/layout`](docs/dev/layout/README.md).

| Feature | Where | State |
|---|---|---|
| Work layout | The 3D view on top, the node graph below, the node library at the left, the properties at the right. Drag the panel edges and the splitter; Ctrl+Alt+S collapses the library to a rail; Ctrl+Alt+I, Ctrl+Alt+G hide the properties and the graph; Ctrl+Alt+V, Ctrl+Alt+E maximize the 3D view or the graph; Ctrl+Alt+0 resets the layout. Terrane saves the layout. | Built |
| Dark work theme, viewport toolbar, camera gizmo | Darker panels; one fixed toolbar above the 3D picture (display mode, Layers, Sun, Ortho / Persp, Frame All, Render...); a round camera gizmo. | Built |
| New nodes connect their inputs | A node that you add after another node (Tab with a node selected, a wire dropped on an empty place, Add next, the node library, the stack) gets a wire for every input with one clear source. Inputs that change the terrain (Hardness, Rain, Area and similar) stay open. A message names the inputs. Click an empty place first to add a node without wires. | Built |
| Suggestions under the selected node | Buttons under the card connect it to another card, add the next node or a missing source with its wire, or open the Build tab for an Output. Dotted lines show the suggested wires. The card menu has the same entries. Help > Graph hints turns them off. | Built |
| Add missing nodes | A selected node that needs other nodes says what is missing under its card, with a button that adds and connects them with good start values, in one undo step. It uses the nodes of the graph first, and asks you to choose when two are equally good. Settings > Appearance > Graph: Ask, Always (together with each new node) or Never. Also in the Graph menu, the card menu and the command palette. | Built |
| Second wire on an input | A wire that you drop on an input with a wire keeps both sources: Terrane adds the node that combines them (Layer Stack for ground and depths, Color Layers for colors, Mask Combine for masks), and a third wire becomes one more layer. The pointer says what the drop does. Under the card you can take Replace instead; Shift while you drop does the same. From the keyboard: card menu > Combine input. | Built |
| Where a wire fits | While you drag a wire, a ring marks each port that takes it, also an input whose two sources come together. A ring on a folded row stands for the folded ports. Ports and cards that do not take the wire are weak. | Built |
| Node cards, library and properties | Cards with the preview at the top and folded ports; graph header with Tidy layout, Frame All, Mini map, Maximize graph; library filter pills and "In graph" tags; properties header with tags, help and "Open in Node Guide". | Built |
| Groups and filters of the node list | Eight function groups. The Filter button filters by graph type, function, use, inputs, outputs and needs, by what fits after or before the selected node, and by what is ready in the graph. Search words (`map:3d`, `out:mask`) work in the library, quick-add and the Node guide. | Built |
| Why a node failed | The card of a failed node gives the reason in a few words; click it for all answers. The properties say the same and how to fix it. Open "Why it failed" for what, where, when, why and how to fix; Copy details copies the text for a problem report, without names, folders and file names. A node that waits for a failed node names the first node that failed, with a button that selects it. The Issues list in the status bar names the node and gives the same reason, one row for one cause. | Built |
| Debug mode | Help > Debug mode, `--debug` or `TERRANE_DEBUG=1` (the last two for one run). The Debug window shows the frame time, the slowest nodes, the cache, the memory, the GPU and the last errors. Copy report and Save report... make a text for a problem report. Terrane removes names, folders and file names from the log and the report, and sends nothing. | Built |
| Build report | The Build tab has the part "Build report" for the running or last build: the time, the memory, the steps and the slowest nodes, and the likely cause when the build stopped. Each build also writes a text file with more facts, with debug mode on or off. Save report... or the folder `~/.local/state/terrane/builds` gives the one file for a problem report. Names, folders and file names are removed, and nothing is sent. | Built |

## Troubleshooting

| Problem | What to do |
|---|---|
| The app does not start and names the graphics adapter | The window needs Vulkan or, as a fallback, OpenGL ES through EGL. Install your card's driver or the Mesa drivers (`sudo apt install mesa-vulkan-drivers libegl1` on Debian/Ubuntu, `sudo dnf install mesa-vulkan-drivers mesa-libEGL` on Fedora). `vulkaninfo --summary` (package `vulkan-tools`) lists the Vulkan drivers. The app's log line `window: ...` names the adapter and backend it chose. The command line needs neither. |
| `version 'GLIBC_2.39' not found` | Your system's glibc is older than 2.39. Use a newer distribution or build from source. |
| The app is slow on a machine without GPU | It draws with lavapipe on the processor. Lower the preview resolution in the toolbar; the app leaves one core for the window. |
| A build is killed or the system swaps | The build used more memory than you have (the budget is not a hard limit for heavy chains). Lower the resolution or the context (simulation) resolution (`--context-res`), lower `--mem-budget`, close the app's preview, or build a region. Check first with `terrane plan`. |
| "refused by the disk preflight" (exit code 3) | Not enough free disk for the build's output and scratch. Free disk, choose another `--out`, or use `--force`. |
| "not enough memory" (exit code 3) | The build needs more memory than is free. The message names an image width and a context resolution that fit. Close other programs, use one of them, or use `--force`. |
| `terrane gpu info` says "No usable GPU" | No Vulkan driver for a card was found; everything runs on the CPU. A line `(software: ...)` is lavapipe/llvmpipe, which is not used for compute. |
| GPU results differ a little from CPU results | Expected within the tolerances above. For bit-exact files use Compute **CPU only** (`--compute cpu`). |
| The templates are missing in the Templates tab | The app reads them from `assets/templates` next to its `bin/` folder. Keep the package folder together, or set `TERRANE_ASSETS` to the `assets` folder. |
| A build was stopped | Run the same command again with `--resume`; finished tiles are kept. |
| Where are the logs, caches and settings? | Logs go to stderr (`--log-json` for JSON); with debug mode on also to `~/.local/state/terrane/logs/terrane.log`. A crash writes `crash.log` there, but not when the system stops the program at once (for example, when the memory is full). Each build writes a report to `~/.local/state/terrane/builds`, also when the system stops it; the newest 20 stay. Settings: `~/.config/terrane`. GPU calibration: `~/.cache/terrane/gpu`. Build scratch: `terrane cache info`, `terrane cache clear`. |

## Status

| Milestone | Content | State |
|---|---|---|
| **M0** | Foundation: engine core, node contract, threads, GPU runtime core, IO, tile store, test kit, CLI skeleton | **Built and merged** ([report](docs/dev/m0-report.md)) |
| **M1** | App shell: UI kit, panels (graph, stack, inspector, sidebar, viewport), viewport renderer, light kernels | **Built and merged** ([report](docs/dev/m1-report.md)) |
| **M2** | Node packs: landforms, erosion, water, sand, snow, ice, surface, colour and more | **Built and merged** ([report](docs/dev/m2-report.md)) |
| **M2.5** | Refinements from the approved ideas of the [Hesiod review](docs/research/hesiod-review.md) | **Built and merged** ([report](docs/dev/m25-report.md)) |
| **M3** | Build, render, polish: tiled builds, export, render pack, app polish, GPU benchmark | **Built and merged** ([report](docs/dev/m3-report.md)) |
| **M4** | Proof and delivery: measured speeds ([`docs/perf/final`](docs/perf/final/README.md)), scale tests ([`docs/verification.md`](docs/verification.md)), templates, Linux package and this README, Tempestarium export, USD export, UI test suite; also the features in [Added in M4](#added-in-m4) | **Built and merged** (PRs #9 to #18, closing PR #18; [report](docs/dev/m4-report.md)) |
| **M5** | End phase: climate pack (Climate and Weather State nodes, ocean and tides in the kernel), six more GPU kernels, Terrain Resynthesis, Road Network, Water Flow, river droplets, strata per block, live link to Blender | **Built and merged** (PR #22, 2026-12-25; [report](docs/dev/m5-report.md)) |

Known issues of M3 are in section 10 of the [M3 report](docs/dev/m3-report.md); known issues of
M4 are in section 13 of the [M4 report](docs/dev/m4-report.md). The last check of M4
(2026-12-24): 3523 tests passed, 0 failed, 46 ignored; every UI script passes, the three 8K
scripts included. Open items and known issues of M5 are in section 13 of the
[M5 report](docs/dev/m5-report.md). The Blender add-on is under GPL-3.0-or-later (decided
2026-12-25), and the GPU test `stream_mask_gpu`, open at the M5 merge, passes again. The plan with the state of every work
package: [`docs/PLAN.md`](docs/PLAN.md), [`docs/plan.html`](docs/plan.html). All node names are
approved ([`docs/names.md`](docs/names.md)). All ideas from other tools are written from published
papers only (clean room).

## Architecture

```mermaid
flowchart TB
  app["terrane-app<br/>(window, M1)"] --> panels["panels: graph, stack, inspector,<br/>sidebar, viewport (M1), colors (M2), build (M3)"]
  app --> view["terrane-view<br/>viewport renderer (M1)"]
  app --> nodes["terrane-nodes<br/>registers every pack"]
  panels --> appcore["terrane-app-core<br/>state, undo, engine bridge (M1)"]
  panels --> uikit["terrane-ui-kit (M1)"]
  appcore --> uikit
  cli["terrane-cli<br/>command line"] --> nodes
  cli --> kernels["terrane-gpu-kernels"]
  kernels --> light
  nodes --> packs["node packs<br/>crates/packs/* (M2)"]
  packs --> core
  packs --> light["terrane-light<br/>light kernels (M1)"]
  packs --> color["terrane-color<br/>Oklab, gradients, palettes"]
  appcore --> core
  cli --> gpu["terrane-gpu<br/>wgpu compute runtime"]
  gpu --> core["terrane-core<br/>data model, node contract, evaluator,<br/>threads, ops, noise, flow, IO, tile store"]
  light --> core
  light --> color
  core --> color
  testkit["terrane-testkit<br/>conformance rules"] -.-> core
```

The diagram shows the main dependencies only.

- **One node contract** ([`docs/node-contract.md`](docs/node-contract.md), frozen) for every node:
  spec, ports, parameters, locality (pointwise, halo, pull, global), halos and refine levels.
- **One evaluator** with a content-hash cache, cancel, preview levels and tiled mode above 4096 px.
- **Determinism.** The CPU path is bit-exact. Results do not change with the thread count or the tiling.
- **GPU contract** ([`docs/gpu-contract.md`](docs/gpu-contract.md)). A GPU kernel is attached to a node
  by its type. It must match the CPU result within a stated tolerance.

## Build from source

You need Linux and Rust 1.97.0. The repository pins this version in `rust-toolchain.toml`.
A release build of both programs is `cargo build --release -p terrane-cli -p terrane-app`;
`cargo xtask package` does that and makes the tar.gz.
GPU tests need Vulkan. Without a GPU, the software Vulkan driver **lavapipe** works.

```bash
cargo xtask ci --all
```

This runs format, name and dependency checks, clippy with `-D warnings`, and the tests of every crate
(quick tier, debug build). `cargo xtask ci --full` runs the full tier in release mode.

```bash
cargo build -p terrane-cli --features trial-nodes
```

This builds the command-line tool with the real node packs and the test nodes.
In a plain shell, the binary goes to `target/debug/terrane`. With the developer set-up
(`source tools/agent-env.sh me gpu`, then `tcargo build ...`), it goes to `target-gpu/debug/terrane`.

```bash
target/debug/terrane eval tests/fixtures/trial-landscape.terrane --node Thermal --res 1024 --out thermal.png
```

This evaluates the node labelled Thermal in a test project. It writes `thermal.png` (heights)
and `thermal.hillshade.png`. It also prints a JSON summary.

Read [`docs/dev/m0-report.md`](docs/dev/m0-report.md) section 8 for all test and run commands.

## Repository layout

| Path | Content |
|---|---|
| `crates/terrane-core` | Data model, node contract, evaluator, scheduler, threads, ops, noise, flow, IO, project files, tile store |
| `crates/terrane-color` | Colour maths, gradients, palette library |
| `crates/terrane-gpu`, `crates/terrane-gpu-kernels` | GPU runtime (wgpu, Vulkan) and the GPU kernels |
| `crates/terrane-testkit`, `crates/terrane-testkit-gpu` | Conformance rules for nodes and GPU kernels |
| `crates/packs/*` | One crate for each node pack (`terrane-pack-trial` holds the contract test nodes) |
| `crates/terrane-light` | Light kernels: hillshade, sky, sun, bakes |
| `crates/terrane-nodes` | Registers every node pack |
| `crates/panels/*`, `crates/terrane-app`, `crates/terrane-app-core`, `crates/terrane-ui-kit`, `crates/terrane-view` | App and UI (M1) |
| `crates/terrane-cli` | The `terrane` command-line tool |
| `xtask` | Developer tasks: `cargo xtask ci`, `cargo xtask names`, `cargo xtask package` |
| `packaging` | Menu entry, icon, `install.sh`, the AppImage script and the clean-environment test of the package |
| `docs/PLAN.md`, `docs/plan.html` | The full build plan, with diagrams |
| `docs/mockup` | The approved look (flat dark theme) |
| `docs/dev` | Developer notes, milestone reports, handoff notes |
| `devlog.md` | What was built and when (updated when something happens) |

## Licence

**Terrane is free to use, for private and for commercial work.** What you make with it is yours: you may
use, share and sell it. You may read the source code and build it for your own use, but Terrane is not
open source: you may not sell or distribute the app, or use its code in another product. The full text
is in [`LICENSE`](LICENSE). It is not published to crates.io. It includes open-source components under their own licences, listed in
[`THIRD-PARTY.md`](THIRD-PARTY.md); the package carries their licence texts in `licenses/`.

The Blender add-on in [`tools/blender-addon`](tools/blender-addon) is the one exception: it is
free software under `GPL-3.0-or-later` ([`tools/blender-addon/LICENSE`](tools/blender-addon/LICENSE)).
The package carries it as `share/terrane/blender/terrane_live_link-<version>.zip`, with its
licence text in `licenses/`.
