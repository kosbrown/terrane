# Pack import (N09)

One node reads a height image or a 3D mesh from a file: **Import** (`import.import`). It runs on
the CPU; the CPU result is the reference. Dropping an image or a mesh file on the window makes
this node with the file set.

| Node | Type id | Locality | Outputs | Action |
|---|---|---|---|---|
| Import | `import.import` | Pointwise, no inputs | `height`, `mask`, `color` | Make paths from SVG |

<!-- example: import.import -->
![Import example](examples/import.import.png)

*Example (`assets/examples/import.import.terrane`): Reads a 16-bit heightmap and maps it to 0 .. 1200 m.*
<!-- /example -->

<!-- guide-tips -->
Tips:

- Drop a height image on the window to add this node.
- Set Low and High to the heights of the darkest and the lightest pixels.
- Use the Refine section of the inspector to add Blur, erosion and color.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node reads a file and puts it on the world. For an image, each pixel becomes a height: a dark pixel is low, a light pixel is high. For a 3D mesh, it looks from above and reads the surface.
effect file: Selects the image or the mesh. Without a file the ground is flat.
effect channel: Only for an image. Selects the part of the image that gives the height. For a gray image, Brightness, Red, Green and Blue give the same result. Alpha gives flat ground when the image has no transparent parts.
effect levels: Only for an image. Black to white uses the full range from Low to High. Darkest to lightest makes a flat, gray image much steeper, because it uses all of the range. Values are metres reads real heights. Use it for EXR, not for a usual PNG, which becomes almost flat.
effect low: The height of black. A higher value lifts the low ground, so the mountains look lower. The highest ground stays.
effect high: The height of white. A higher value makes higher mountains and steeper slopes. A mesh uses it only when Fit is Stretch to world.
effect fit: Stretch to world fills the world and can change the shape. Fit inside world keeps the shape and leaves an empty border. Set width gives the file a width in metres. For a square image in a square world, the first two look the same.
effect width: Only when Fit is Set width. A lower value makes the imported area smaller. The ground around it is at Low.
effect transform: Moves, turns or scales the import after Fit. Empty parts of the world show what Edge gives.
effect edge: Only when the file does not fill the world. Cut gives flat ground at Low, with a steep step at the border. Clamp pulls the border out in long stripes. Mirror and Wrap repeat the image. Wrap can show a seam.
effect filter: You see it only when the image has fewer pixels than the view. Nearest shows square blocks. Bilinear and Bicubic are smooth. Bicubic is the smoothest, but it can go a little above High and below Low.
effect deband: Removes the small steps from an image with few height levels. You see it on gentle slopes: the steps become a smooth ramp. A 16-bit image almost does not change.
effect deband_radius: Only when Deband is not Off. A higher value removes wider steps. When it is much larger than the steps, small bumps can come back.
effect svg_px: Only for an SVG file. A low value gives soft, uneven edges. A high value gives sharp edges and takes more time.
effect up_axis: Only for a mesh. Turns the mesh so that Y points up. Use it when the mesh lies on its side.
effect mesh_transform: Only for a mesh. Turns the mesh before Fit. With Stretch to world, Move and Scale change nothing, because the mesh is fitted again. With the other two Fit values, a higher vertical scale makes the mesh taller.
effect surface: Only for a mesh. Top reads the highest surface. Bottom reads the lowest. Thickness gives the distance between them, so a flat plate has the same height everywhere.
port height: The heights of the file, in metres.
port mask: For an image: black at Low, white at High, and black outside. For a mesh: white where the mesh is, black where it is not.
port color: The colors of the image. A mesh gives white.
when: Use it when you have a height picture, a drawing or a mesh. A 16-bit image is better than an 8-bit image. Put a small Blur after it when you see steps.
not: Do not use it when you have no file. Noise and Landform make ground from settings. Do not use a usual photo as a height: its light parts become mountains.
similar basic.noise: Makes ground without a file.
similar paint.sketch_height: You draw the ground in the app.
similar form3d.terrain_resynthesis: Makes a new terrain from the imported one. It comes after Import.
look: The ground has the same shapes as your picture. Light parts are high.
try high: 2400
try low: 400
<!-- /guide-page -->

## Files

- **Images**: PNG (8 and 16 bit), TIFF (8, 16 bit, 32-bit float), EXR, JPEG, WebP (lossless and
  lossy), SVG (drawn at **SVG resolution** pixels on its long side, at most 16,384), raw `r16`
  and `r32` (with the `.json` sidecar that Terrane writes, or square without one). Largest image:
  32,768 pixels a side.
- **Meshes**: OBJ, glTF and GLB, STL (no colour; about 20 million triangles at most).
- A missing file is a node error: "Import: the file `...` was not found. Check the path or
  choose the file again." A file of another type, a folder or a broken file is an error too.
  With no file chosen the height is Low everywhere and the node says so.
- Paths are used as written. A relative path is relative to the folder the program runs in
  (the engine has no project-relative paths yet).

## Image branch

- **Channel**: Brightness (the grey value times the alpha, so clear parts of a drawing are low),
  Red, Green, Blue or Alpha. The colour channels of a grey image read the grey.
- **Levels**: Black to white (black is **Low**, white is **High**), Darkest to lightest (the
  darkest pixel is Low, the lightest High), Values are metres (EXR, float TIFF and r32 files that
  store real heights; Low and High only scale the mask then).
- **Mask** output: `(height - Low) / (High - Low)`, cut to 0..1, and 0 outside the image with
  Cut. **Color** output: linear RGBA (sRGB files are decoded).
- **Edge**: what is outside the image. **Cut** (default) gives Low, an empty mask and a clear
  colour. **Clamp** repeats the edge pixels, **Mirror** reflects the image, **Wrap** repeats it.
  Outside the world (the margin that simulations such as Hydraulic Erosion read around the
  world), Cut reads the nearest point on the world border, so an image that fills the world
  continues into the margin instead of ending in a cliff down to Low.
- **Filter**: Bicubic (default, smooth), Bilinear, Nearest (hard pixel steps). Bicubic can go a
  little below Low and above High.
- **Coarse views**: when one output pixel covers two or more image pixels, the image is read from
  a box-averaged level (`2^n` pixels per level pixel), so a small preview of a large image does
  not flicker.

### 8-bit images and Deband

An 8-bit image has 256 height levels, so a gentle slope becomes terraces. For 8-bit image files
(JPEG, WebP, 8-bit PNG and TIFF) the node shows the notice "This image has 8 bits: 256 height
levels give terraces on gentle slopes." and **Deband** is on (Auto). SVG drawings are 8-bit too,
but their flat fills do not terrace, so Auto leaves them alone.

How Deband works: four rounds of a box blur (radius **Deband radius**, the same, half, a quarter;
default 4 image pixels), each followed by a clamp of every value to its quantisation interval
`[v - step/2, v + step/2]`. The blur turns the steps into a ramp; the clamp keeps every value one
the file could have come from. Then the result is blended back to the original by the local
relief: where the 3 x 3 neighbourhood spans one step or less (a terrace) the debanded value is
used; where it spans three steps or more (steep or rough ground, where steps do not show) the
original stays. Every value therefore stays inside its quantisation interval. Measured on the
fixture terrain quantised to 8 bits: on gentle ground (10 to 25 levels over the map) the height
error against the 16-bit original drops by a fifth to a half and the slope error by 2 to 5
times; on rough ground it is unchanged (tests `deband_helps_gentle_ground_and_spares_rough_ground`
and `deband_stays_inside_the_quantisation_interval`).
Deband also works on 16-bit files when it is set to On.

## Mesh branch

- **Up axis**: Z up (default) or Y up (glTF and many OBJ files). Y up turns `(x, y, z)` into
  `(x, -z, y)`.
- **Mesh transform**: scale, then turn about x, then y, then z (degrees), then move, in the
  mesh's own units, before the fit.
- **Surface**: **Top** is the highest surface seen from above (a max-z buffer), **Bottom** the
  lowest, **Thickness** top minus bottom. The height is `Low + (z - lowest z) * z scale`.
- **Fit** for meshes: Stretch to world maps the mesh's height range to Low..High; Fit inside world
  and Set width keep the mesh's proportions (z scaled like x and y).
- **Mask**: 1 where a triangle covers the pixel centre, else 0 (the height is Low there).
  **Color**: white where covered, clear elsewhere.
- How it is computed: edge functions at pixel centres in f64 from the pixel's integer world
  index; triangles are binned per band of 32 rows; max and min do not depend on the order, so
  tiles equal the whole bit for bit for any thread count. Vertical faces (no area seen from
  above) are skipped; a pixel centre on a shared edge takes both triangles (max or min of the
  two).

## Placement (images, SVG paths and meshes)

**Fit**: Stretch to world (default), Fit inside world (keeps the shape), Set width (keeps the
shape, **Width** in metres). All are centred on the world centre. Then **Transform** scales,
turns (counter-clockwise, degrees) and moves (metres) about the world centre, like Placement
(compose) and the Move tool: a fitted point `q` lands at `p = c + t + R(a) S (q - c)`. Every
output pixel reads the source at the inverse of that, from its integer world index.
With Stretch to world, a mesh is fitted again, so Move and the vertical Scale have no effect.

## Make paths from SVG

The node action **Make paths from SVG** turns the SVG's path, line, polyline, polygon, rect,
circle and ellipse elements into paths (transforms applied, curves kept as Bezier curves,
straight shapes as polylines). They are placed exactly like the raster of the same file (same
Fit, Width and Transform), and the app puts them on a new path node. SVG text, filters,
gradients and images are not paths. The action needs an SVG file; anything else is a parameter
error. From the command line: `terrane eval <project> --action "<label>:make_paths" --out <dir>`.

## Import heightmap command

File > Import heightmap... (Ctrl+Shift+I, also the Welcome sheet's "Import heightmap" button)
opens the file dialog with the filters Height images and Meshes. The chosen file is read once
for its facts (`probe::probe_file`: kind, size in pixels, bits, the range of a float file, a
raw file's sidecar), then:

- **New document** (always from the Welcome sheet; from the menu when the open document is
  empty, or when the user picks it in the sheet): a starter document with Import, Palette Map
  (Natural, World range) and the height and colour Outputs, in the Imported Heightmap template's
  frames. The world is the image at 8 m per pixel (a sidecar's pixel size wins), each edge kept
  between 1,024 and 65,536 m with the aspect kept; Low is 0 m and High is 10 % of the longer
  edge, rounded to 50 m, between 200 and 4,000 m. Float files (EXR, float TIFF, r32) use
  "Values are metres" with Low and High at the file's lowest and highest value. The world
  height range equals Low to High.
- **Add to this document**: an Import node wired to a free height Output, else to a new one,
  as one undo step ("Import <file>"). Low and High take the document's height range.

Afterwards the Import node is selected, its **Import settings** (Pixel size, Width, Depth, Low,
High and the 8-bit notice) are outlined, and the viewport shows the height Output with the
Color layer on. In a starter document Low and High also set the world height range (one undo
step). The **Refine** chips (Blur, Surface Style, Hydraulic Erosion, Thermal Erosion, Palette
Map) insert a ready-wired node after the imported height, always in that order whatever order
they are clicked; Palette Map takes its Flow from Hydraulic Erosion. A chip of a node that is
there already shows "Added" and selects it. Scripts use `file.import_path {path, into}`
(`into`: `new`, `add` or `ask`) and read `/panels/import` and `/panels/inspector/refine`.

## Speed

1024 x 1024 pixels of 8 m, the fixture files, test build (dev profile), shared 4-core machine
(`cargo test -p terrane-pack-import --test speed -- --ignored --nocapture`):

| Case | 1 thread | 4 threads | height only, 1 thread |
|---|---|---|---|
| No file | 10 ns/px | 3 | 0.5 |
| PNG 16-bit 384 px, bicubic | 220 | 90 | 85-105 |
| PNG 16-bit 384 px, nearest | 95 | 50 | 35-55 |
| WebP 8-bit 256 px, Deband | 200 | 70 | 80-95 |
| SVG drawn at 2,048 px | 380 | 230 | 145 |
| SVG at 2,048 px, Deband on | 960 | 500 | 710 |
| OBJ volcano, 4,600 triangles | 26 | 19 | 28 |

The file is read and decoded at **every** evaluation (nodes keep no state), so the cost per
pixel grows with the file size against the request size: a small tile of a large file pays for
the whole decode. This is the documented cost of rule 11; a decoded-file cache belongs in the
engine (see the N09 handoff note).
