# Globe view: design

Status: design only, no product code. Written 2026-12-24 for the user request "add to the 3d
viewport a globe option, to wrap the 3d mesh into a outer surface of a globe". Branch
`claude/globe-view` from `main` 995faad.

The Globe view is a viewport option. It wraps the terrain mesh onto the outside of a sphere. It
works best with an equirectangular planet map: the whole world rectangle is the planet, west edge
longitude -180, east edge +180, south edge latitude -90, north edge +90. This is the convention of
`form3d.sphere_noise` (`crates/packs/terrane-pack-form3d/src/sphere.rs`) and of the coming
Equirectangular generator kind (another job; it uses `form3d.sphere_noise`). Any other terrain
also wraps; the view then shows the hint "Best with a 2:1 planet map".

Rules that hold for every step below:

- **The node contract is untouched.** No node, port, parameter, spec or evaluation changes. The
  Globe view is a way to look at the shown height, like Flat 2D.
- **The flat view stays bit-equal.** Every flat render (all V1 and V2 goldens, Flat 2D) gives the
  same bytes as on 995faad. Section 2.6 says how this is kept and checked.
- Clean code (`docs/dev/agents.md` 3.1), Apple HIG (`docs/dev/hig-checklist.md`), user text in
  ASD-STE100, new labels as *proposed* rows in `docs/names.md`, original product, clean room.
  The maths here is the standard equirectangular map and the CDLOD method the viewport already
  uses; no other tool's code or design was read for it.

## 0. Today

Facts this design builds on (read from the code at 995faad):

- **Renderer** (`crates/terrane-view/src/renderer.rs`): one scene module `SCENE_WGSL`
  (`modes.rs`: terrain + overlay + topographic + water + points + lines). Bind group 0 is the
  terrain (uniform `Globals`, 416 bytes, height pages `R32Float` array, page table, colour pages,
  sampler, `ao`/`lit` light maps, sky table); bind group 1 is V2's `Features`. Positions are
  relative to the terrain origin: x east, y north, z = height in metres. `render(&Camera, ...)`
  does sky, CDLOD selection, uniforms, feature prepare and one render pass (sky, terrain or Flat
  2D, water, mesh proxy, points, lines).
- **CDLOD** (`cdlod.rs`): one 65 x 65 grid drawn instanced per node `[level, x, y, flags]`.
  Vertex `k` of level `l` sits at `(k * 2^l + 0.5) * px`, clamped to the last pixel centre: the
  mesh covers the pixel centres `[0.5 px, (w - 0.5) px]`. LOD value `D = log2(pixel_size(p)) +
  offset` at `p = (x, y, z_ref)`; a node is drawn when `D >= l` on its footprint (minimum at a
  corner, because view depth is linear on a flat footprint). A restricted quadtree, morph edge
  flags (bits 0..3 coarser neighbour W/E/S/N, 4..7 finer), no skirts, budget loop on the bias.
- **Shader** (`terrain.wgsl`): `cdlod_surface(v, node)` gives the morphed `(x, y, h)`;
  `vs_main` multiplies it by `g.view_proj`. `fs_main` computes a per-pixel normal from four
  `height_from` reads, the light (`g.sun_dir`, sky and ground irradiance, `ao`/`lit` maps),
  aerial perspective and height fog in the world frame (z up), then `v2_finish` (display modes
  and overlays, all looked up by `pos.xy`).
- **Water** (`water.rs`, `water.wgsl`): a second CDLOD pass over the nodes with water,
  surface = terrain height + depth map, premultiplied blend. The sea-fix job changes this file
  and its shader now (a flat water surface at sea level).
- **Camera** (`camera.rs`): orbit camera around a pivot, azimuth any, elevation clamped to
  0 ... 90 (looking down), right vector always horizontal. `ViewParams` holds eye, basis,
  near/far and gives the matrices, the LOD metric, rays and frustum culling of an `Aabb`.
- **Panel** (`crates/panels/terrane-panel-viewport`): `CameraState` (saved as
  `viewport.camera`), `ViewOptions` (saved as `viewport.view`), header chips (mode, Layers,
  projection), Navigate gestures (drag orbit, pan, scroll zoom, double-click pivot), presets
  0-9, the `ViewportBackend` trait. `terrane-app/src/render_bridge.rs` is the only file that
  talks to terrane-view; it applies the View exaggeration to the pages
  (`shown_exaggeration`) and maps `ViewOptions` to `ViewSettings`.

## 1. The mapping

### 1.1 Map to sphere

Let `W = w * px` and `H = h * px` be the size of the shown terrain in metres (the terrain
layout, local coordinates `x in [0, W]`, `y in [0, H]` from its origin). Then

```text
t   = x / W            wrapped: t = fract(t) (so x = W gives t = 0 exactly)
s   = clamp(y / H, 0, 1)
lon = 2 pi t - pi                      (-180 ... +180 degrees)
lat = pi s - pi / 2                    (-90 ... +90 degrees)
u(lon, lat) = (cos lat cos lon, cos lat sin lon, sin lat)
            = (0, 0, -1) exactly when s = 0, (0, 0, +1) exactly when s = 1
R   = W / (2 pi)                       sphere radius: the equator is as long as the map
P   = (R + h * k) * u                  k = globe relief (section 1.3)
```

The globe centre is the world origin of the globe frame: `P` is already relative to the centre,
so the globe frame needs no translation (the flat frame keeps its terrain-origin translation).

`R = W / 2 pi` is the radius of `form3d.sphere_noise` (`SphereOp::new`, `radius: width / TAU`)
and the lon/lat formula is its `SphereOp::lon_lat`: a map made by that node lands back on the
sphere where it was sampled, and the feature size it reports in metres "at the equator" is the
feature size on the globe.

A non-2:1 terrain still uses the formula: longitude spans W, latitude spans H, so the map is
stretched in latitude by `2 H / W`. The view shows the hint chip "Best with a 2:1 planet map"
when `|W / H - 2| > 0.01 * 2` (section 6.2).

### 1.2 Local frame

At `(lon, lat)` the outward frame is

```text
E = (-sin lon, cos lon, 0)                       east
N = (-sin lat cos lon, -sin lat sin lon, cos lat) north
U = u(lon, lat)                                  up (outward)
```

`E x N = U`, so the CDLOD grid, counter-clockwise seen from above in map space, is
counter-clockwise seen from outside the sphere: front faces point out. At the poles `E` is
taken from the longitude as written (it stays a unit vector), so the frame never degenerates.

### 1.3 Relief

Heights are small compared with `R` for a real planet (Earth: 8.8 km on 6,371 km, 0.14 %) and
very large for a small test world (the Planet template, 8,192 m wide: `R` = 1,304 m, heights up
to 2,048 m). So the globe has its own relief factor `k`, on top of the View exaggeration that the
bridge already applies to the pages:

- **Auto** (default): `k = 0.03 R / max(span, 1 m)`, where `span` is the shown height range
  (`NodeRanges::total`). The relief then takes 3 % of the radius whatever the planet size.
- **Manual**: the "Relief" slider, `x0.01` to `x1000`, logarithmic. With Auto on, the slider
  shows the Auto value and is disabled ("Relief: set by Auto.").
- `k` is clamped so that `R + h_min * k >= 0.5 R` (a deep trench never turns the sphere inside
  out).

Sea level `sea` (world sea level times the View exaggeration, `DisplaySettings::sea_level_m`)
gives the sea radius `R + sea * k`.

### 1.4 Normals

The fragment shader keeps its map-space normal (same four height reads) and corrects it for the
sphere: one map metre east is `cos(lat)` metres on the surface, one map metre north is one metre.
With heights shown at `k` times:

```text
n_local = normalize(-k * dh/dx / max(cos lat, COS_LAT_MIN), -k * dh/dy, 1)
n_world = E * n_local.x + N * n_local.y + U * n_local.z
```

`COS_LAT_MIN = 0.01` (about 0.6 degrees from the pole): the map of a planet is smooth on the
sphere, so `dh/dx` goes to 0 as fast as `cos lat` near the pole, and the clamp only stops a
division by zero. The factor `(R + h k) / R` of the true surface metric is left out (below 1 %
error for a relief of 3 % of `R`).

Shading is done **in the local frame**: the sun and the view vector are turned into
`(E, N, U)` components once per fragment, and the existing shading code (which assumes z up)
runs unchanged on `n_local`. Section 2.3 shows how.

### 1.5 Seam and poles

- **Seam (date line).** In globe mode the mesh covers the full rectangle `[0, W] x [0, H]`
  (vertices on pixel edges, section 2.2), so the vertex column `x = W` is the column `x = 0`:
  `t` is wrapped by `fract`, so both get bit-equal `lon`, `u` and LOD value. Heights within half
  a level pixel of either edge come from the **wrapped height** (2.2): a bilinear blend between
  the last and the first pixel column, the same value at `x = 0` and `x = W`. The quadtree also
  wraps its neighbours in x (3.3), so morph flags agree across the seam. Result: the seam is
  closed and has no step.
- **Poles.** All vertices of the rows `y = 0` and `y = H` map to the pole point exactly
  (`u = (0, 0, -1)` or `(0, 0, 1)` written out, not computed by trig). Their height is the
  **pole height**: the mean of the first (or last) pixel row of the coarsest page level, sent as
  a uniform (`globe_map.zw`); within half a level pixel of the pole, the height blends from the
  row value to the pole height. So all pole vertices are one point: the pole rows form a closed
  fan, with no hole and no spike.

## 2. Shader changes

### 2.1 Uniform

`Globals` gets two `vec4` at the end (416 to 448 bytes; the size test in `renderer.rs` changes
with it):

```wgsl
// x = sphere radius R (m), y = relief k, z = sea radius offset (sea * k, m),
// w = 1 in the Globe view, 0 in the flat view (the one flag)
globe: vec4<f32>,
// x = terrain width W (m), y = terrain height H (m), z = south pole height, w = north pole height
globe_map: vec4<f32>,
```

The flat path writes zeros. Rust side: `Globals { .., globe: [f32; 4], globe_map: [f32; 4] }`,
filled from `GlobeParams` (3.1) or `[0.0; 4]`.

### 2.2 Vertex stage

New file `crates/terrane-view/shaders/globe.wgsl`, composed into `SCENE_WGSL` after
`water.wgsl` (WGSL module-scope declarations do not depend on order). It holds the globe
functions only:

- `globe_on() -> bool` (`g.globe.w > 0.5`),
- `globe_unit(xy) -> vec3`, `globe_frame(xy) -> mat3x3` (columns E, N, U), `globe_point(xy, h)`,
- `globe_mesh_pos(k, l)`: `vec2(k << l) * px`, clamped to `[0, W] x [0, H]` (pixel edges, so
  the mesh reaches the date line and the poles),
- `globe_height_from(l, xy)`: `height_from` with the seam blend (for `x` past the last pixel
  centre of level `l` or before the first: mix of the last and the first column by the fraction
  across the gap) and the pole blend (towards `globe_map.z` / `.w`),
  an `x` outside `[0, W]` (the normal reads one level pixel to each side) wraps round first,
- `globe_albedo_at(l, xy)`: `albedo_at` with the same seam blend (the colour pages clamp at
  the map edge), read through `surface_albedo` in `fs_main`,
- `globe_lod_value(xy)`: `log2(pixel_size(globe_point(xy, g.lod.w))) + g.lod.z`.

`terrain.wgsl` changes only at four leaf points, each an `if (globe_on()) { ... } else
{ <today's code, unchanged> }`:

1. `mesh_pos` -> `globe_mesh_pos` in globe mode,
2. `lod_value` -> `globe_lod_value`,
3. `height_lod` reads `globe_height_from` instead of `height_from`,
4. `vs_main`: `out.clip = g.view_proj * vec4(globe_point(s.xy, s.z), 1)` in globe mode.

`VsOut.pos` stays the map position `(x, y, h)`, so every map look-up in the fragment stage
(colour pages, light maps, mask, reference image, contours, topographic tints, water depth) works
in the Globe view without change: **colour layers and textures keep their UV**.

### 2.3 Fragment stage

In `fs_main`, globe mode:

- the four normal reads use `globe_height_from`; the normal is corrected (1.4) to `n_local`;
- the world position `P = globe_point(pos.xy, pos.z)` replaces `pos` for the view vector,
  distance and aerial perspective; the view vector is turned into the local frame;
- the sun is turned into the local frame: `sun_local = transpose(frame) * g.sun_dir.xyz`.

The shared functions read the sun through one private variable:

```wgsl
var<private> shade_sun: vec3<f32>;   // set first thing by each fragment entry point
```

`fs_main`, `fs_flat`, `fs_water`, `fs_mesh` set `shade_sun = g.sun_dir.xyz` (flat) or
`sun_local` (globe); `v2_finish`, `aerial`, `v2_topographic` and the water shading read
`shade_sun` instead of `g.sun_dir.xyz`. In the flat path the value is the same number, so the
arithmetic is the same. (Edits to `water.wgsl` are one line each; see 9 for the merge with the
sea-fix job.)

Night side: in the local frame `sun_local.z` is the sun's elevation at that point. The direct
light already goes to 0 there (`dot(n, sun) <= 0`); the ambient term is scaled by
`mix(NIGHT_AMBIENT, 1, smoothstep(-0.1, 0.2, sun_local.z))`, `NIGHT_AMBIENT = 0.06` (a dark
side that still shows its shape; a named constant with that reason). Flat mode: factor 1, not
computed.

Height fog is off in the Globe view (the fog model is one flat layer over the terrain; a planet
seen from space has no such layer). Aerial perspective stays on with the camera altitude
`|eye| - (R + sea k)`; from orbit it falls to almost 0, near the ground it behaves as today.

The sun shadow light map (`lit`) is not used in the Globe view (`flags.y = 0`): it is baked for
one sun direction on the flat map and is wrong away from that direction. The AO map (sky
visibility, no direction) stays. The View tab says so under Shadows: "Not in the Globe view."

### 2.4 Points, lines, mesh proxy

- **Points** (`vs_point`) and **lines** (`vs_line`): the world position `w` goes through
  `scene_point(xy, z)` = `globe_point` in globe mode, else `vec3(xy, z)` (today's value). The
  "a radius closer to the camera" depth offset works unchanged (it uses `g.forward` and
  `pixel_size(w)` on the world position). Draped points and lines **follow the globe**.
- Non-draped line vertices are tool gizmos in flat world metres. In globe mode `vs_line` puts
  them outside the clip volume (`clip = (0, 0, 2, 1)`), so they are not drawn. The tools that
  draw them are not available in the Globe view anyway (6.4).
- Draped lines: the bridge splits paths and grid lines into segments of at most 1 degree of
  longitude in globe mode (`W / 360`), so a chord does not cut under the curved surface (the sag
  of a 1 degree chord is `R (1 - cos 0.5 deg)` = 0.004 % of `R`).
- **Mesh proxy**: hidden in the Globe view, reason "Mesh: not in the Globe view." (an imported
  mesh is placed in flat world metres; there is no sound way to bend it onto the sphere). The
  bridge skips `mesh` in `ViewSettings::display` when the globe is on.

### 2.5 Sky and background

The sky pass is skipped in the Globe view: the background is `ViewSettings::clear` (the
viewport's own background colour). A thin atmosphere rim is a possible later step (10), not
part of this work.

### 2.6 Keeping the flat path bit-equal

1. Every globe change is behind the one flag `g.globe.w`; the flat branch is today's code,
   textually unchanged. The only flat-path code that moves is the read of `g.sun_dir` through
   `shade_sun` (same value).
2. A new test records the flat renders by hash: `flat_renders_are_bit_equal` renders every V1 and
   V2 golden scene and compares the SHA-256 of the RGBA readback with
   `crates/terrane-view/tests/golden/flat-hashes.txt`, written once on 995faad (before any change) by the same test
   with `TERRANE_BLESS=1`. The goldens allow a difference of 2 per channel; this test allows
   none. Like the goldens, it is skipped (printed) on another driver.
3. A second test renders the flat scenes with non-zero `globe_map` values and the flag off: the
   bytes must equal the flag-off render with zeros (the flag gates everything).
4. **Plan B**, only if lavapipe changes flat bytes because of the uniform branches (a compiler
   can contract `a * b + c` differently once a function grows): move the globe code into its own
   entry points `vs_globe` and `fs_globe` (and `vs_point_globe`, `vs_line_globe`) with their own
   pipelines; the flat entry points then contain no globe code at all. The shared helpers stay
   shared. The decision is taken at step G2 (8) with the hash test.

## 3. LOD and culling on the sphere

### 3.1 `globe.rs` (new module of terrane-view)

CPU twin of the shader functions, unit-tested (section 7.1):

```rust
pub struct GlobeMap { pub width_m: f64, pub height_m: f64, pub relief: f64, pub sea_m: f64 }
impl GlobeMap {
    pub fn radius(&self) -> f64;                       // W / 2 pi
    pub fn lon_lat(&self, xy: DVec2) -> (f64, f64);    // 1.1, t wrapped
    pub fn unit(&self, xy: DVec2) -> DVec3;            // exact at the poles
    pub fn frame(&self, xy: DVec2) -> [DVec3; 3];      // E, N, U
    pub fn point(&self, xy: DVec2, h: f64) -> DVec3;   // (R + h k) u
    pub fn map_of(&self, p: DVec3) -> DVec2;           // inverse of unit (picking)
    pub fn is_planet_map(&self) -> bool;               // 2:1 within 1 %
}
pub fn auto_relief(radius: f64, span: f64) -> f64;     // 0.03 R / span, clamped
pub struct GlobeParams { pub map: GlobeMap, pub pole_heights: [f32; 2] }  // -> Globals
```

### 3.2 Node bounds

A node of the flat tree has a box `[footprint] x [height range]`. On the sphere a node is a patch
`[lon0, lon1] x [lat0, lat1]` with radii `[R + lo k, R + hi k]` (`lo`, `hi` from
`Quadtree::node_box`'s range, so the coarser-level rule of today is kept). Its bound:

- patches wider than 90 degrees in longitude or latitude: the whole sphere box
  `[-r_hi, r_hi]^3` (few nodes, the root levels);
- else the box of the 3 x 3 lon/lat grid points at both radii, grown by the bulge
  `r_hi (1 - cos(a / 2))` along each axis, where `a` is the patch's larger angular size (the arc
  between grid points cannot bulge out more than that).

The node keeps an `Aabb` (for `ViewParams::culls`, frustum culling as today) and a bounding
sphere (centre = `point` of the patch centre at the middle radius, radius = largest distance to
the 18 points plus the bulge), for the horizon test and the LOD.

### 3.3 Selection

`Quadtree` gets a domain:

```rust
pub enum MeshDomain { Flat, Globe(GlobeMap) }
pub fn with_domain(layout, ranges, domain: MeshDomain) -> Quadtree
```

`Quadtree::new` keeps `MeshDomain::Flat` and today's behaviour byte for byte. With `Globe`:

- **Footprint**: the full rectangle `[0, W] x [0, H]` (pixel edges), not the pixel-centre mesh
  rectangle. For a power-of-two terrain the node counts per level are the same as today (the span
  `w` instead of `w - 1` crosses no multiple of `64 * 2^l`); for other sizes the last node per
  row is clamped as today.
- **LOD value**: `D_min` of a node = `log2(pixel_size at the nearest depth of its bounding
  sphere) + offset` (depth is not linear on a curved patch, so the corner rule of the flat tree
  does not hold; the nearest depth of the bounding sphere is a safe lower bound, so `D >= l`
  holds on the whole patch and the shader's morph stays in range). `D_max` (for the coarser
  page levels of the culling range) from the farthest depth.
- **Horizon culling**: the occluder is the sphere of radius `r_occ = max(R + min_h k, 0.5 R)`
  (the lowest surface). A node is dropped when its bounding sphere is wholly in the occluder's
  shadow cone seen from the eye (standard sphere-behind-sphere test: the node sphere is behind
  the tangent plane of the horizon and inside the cone). Perspective: cone from the eye;
  orthographic: a cylinder along `forward`. This drops the far side of the globe before the
  frustum test.
- **Backface culling** is done by the horizon test at node level. The pipeline keeps
  `cull_mode: None` (one pipeline for flat and globe; the underside branch of `fs_main` is never
  reached on the globe, because the horizon test removes the patches that face away).
- **Wrapped neighbours**: in `balance` and `flags`, the west neighbour of `x = 0` is the last
  node of the row and the east neighbour of the last node is `x = 0` (only when the level's node
  count is exact, `W` a multiple of `64 * 2^l * px`; else the seam is a plain border, which can
  show a hairline step at that level: one more reason for the 2:1 power-of-two hint). Nothing
  wraps in y: the pole rows are borders, and all their vertices collapse to the pole point.
- The budget loop is unchanged.

`ViewRenderer::select` picks the domain from the settings, so the CDLOD tests of today run on
`Flat` unchanged, and new tests cover `Globe` (7.1).

### 3.4 Water nodes

`WaterPass::prepare` gets the terrain nodes and their footprints as today; no change. The globe
sea pass (section 5) takes the node instances of the terrain whose height range reaches below the
sea radius.

## 4. Camera orbit

### 4.1 `GlobeCamera` (terrane-view `camera.rs`, additive)

```rust
pub struct GlobeCamera {
    pub lon_deg: f64,        // longitude of the point under the view centre, wrapped
    pub lat_deg: f64,        // latitude of that point, clamped to -90 ... 90
    pub distance_r: f64,     // eye distance from the centre in radii, clamped to [1 + MIN_ALT, MAX_DIST]
    pub projection: Projection,
    pub fov_y_deg: f64,
    pub ortho_height_r: f64, // visible height in radii (orthographic)
}
impl GlobeCamera {
    pub fn view_params(&self, size: [u32; 2], map: &GlobeMap, r_max: f64) -> ViewParams;
    pub fn framed(map: &GlobeMap, r_max: f64, aspect: f64) -> GlobeCamera;  // Frame
}
```

The eye looks at the centre from `distance_r * R * u(lon, lat)`; `forward = -u`, screen up = the
local north `N` (north up; at the poles, `N` of the given longitude, so the view never flips).
Distances in radii keep a saved camera valid when the planet size changes. `ViewParams` gets an
additive constructor `ViewParams::from_basis(camera, size, eye, right, up, forward, bounds)`;
`ViewParams::new` is unchanged. The `camera` field carries projection, field of view and
`ortho_height` for the matrices and the LOD metric (pivot, azimuth and elevation unused).
Near/far come from the globe's bounding sphere `r_max`, with the same slack rules.

Limits: `MIN_ALT = 2e-4` radii (about 1.3 km above an Earth-size sea, 0.3 m above the Planet
template; f32 positions lose about `R * 6e-8` = 0.4 m on Earth, so closer views would wobble),
`MAX_DIST = 50` radii.

### 4.2 Gestures (panel, `camera_ctrl.rs`: `GlobeCameraState`, no wgpu)

| Gesture | Globe view |
|---|---|
| Primary drag (orbit) | turn the globe: `lon -= dx * rate`, `lat += dy * rate`, `rate = ORBIT_DEG_PER_PT * min(1, distance_r - 1)`, so the surface follows the pointer when the eye is close |
| Pan gesture (middle drag, Shift+drag) | the same as orbit (the globe has no pan; the centre is the pivot) |
| Scroll | zoom on the altitude: `distance_r = 1 + (distance_r - 1) * exp(-delta * ZOOM_PER_PT)` (ortho: `ortho_height_r` scaled the same way) |
| Double-click | focus: animate `lon/lat` to the picked point and halve the altitude (200 ms, 0 with reduced motion) |
| Frame (F, View > Frame) | keep `lon/lat`, set the distance (ortho height) so the whole globe fits with a 5 % margin |
| O / View > Perspective | switch the projection, keeping the scale at the globe centre |

Presets (number keys, compass, context menu; the labels stay the same):

| Key | Preset label | Globe view |
|---|---|---|
| 1-4 | Isometric corners | lat 35.26, lon 45, 135, -135, -45 |
| 5 | Top | north pole (lat 90) |
| 6 | North | lat 0, lon 0 (map centre) |
| 7 | East | lat 0, lon 90 |
| 8 | South | south pole (lat -90) |
| 9 | West | lat 0, lon -90 |
| 0 | Perspective | perspective at the current lon/lat |

The four "sides" (6, 7, lon 180 by orbit, 9) and the poles (5, 8) are the views of the render
tests (7.2).

### 4.3 Picking

`RenderBridge::pick` in globe mode: ray from `ViewParams::ray`; intersect the sphere of radius
`R + h_mid k`; turn the hit into map `xy` (`GlobeMap::map_of`); three fixed-point steps: read the
height `h(xy)` from the scene's `Picker` field (bilinear, the same surface), intersect the sphere
`R + h k`, map again. Returns the map point `(x, y, h)`, which the double-click focus turns into
`lon/lat`. A ray that misses the sphere returns `None` (no focus).

## 5. Water: the sea shell

In the Globe view, with the Water layer on, the sea is a sphere shell at `R + sea * k`:

- New `GlobeSeaPass` in `globe.rs` (its own small struct, **not** in `water.rs`) and
  `vs_globe_sea` / `fs_globe_sea` in `globe.wgsl`. It draws the terrain's node instances whose
  height range reaches below the sea (or that hold depth-map water), with the shared grid.
- Vertex: `r = R + k * max(sea, h + depth(xy))` (a viewed water depth, HA1 lakes, still raises
  its own surface; the open sea is the shell). So one pass draws sea and lakes.
- Fragment: water depth `d = max(sea, h + depth) - h` at the pixel; `discard` when
  `d < min_depth` (the coastline is per pixel, from the height pages). Shading: the water model
  of `fs_water` (Beer-Lambert column, Schlick Fresnel, ripples, glint) in the local frame, with
  `shade_sun`. To avoid a second copy, the shading body of `fs_water` becomes one function
  `water_shade(pos, depth, view, dist) -> vec4` that both passes call (9: done after the
  sea-fix merge, in one small commit).
- Blend: premultiplied alpha over the terrain, depth test `Less`, no depth write (as the water
  pass). The sea floor under shallow water shows through.
- View path (look 2): the water metres along the view ray down to the floor sphere under the
  pixel (`depth / cos` where the view is steep, exact where it grazes), not a clamped
  `1 / cos`. Where the view ray passes above the lowest ground of the map (`Globals.screen.z`,
  Globe view only), it can leave the shell with nothing behind it: the sea is opaque there and
  is not discarded when shallow, else the background shows along the outline of the ground.
- The flat water pass is skipped in globe mode (`FeaturePasses::feature_flags`: water only when
  not globe), and the globe sea pass is skipped in the flat view.

This matches the sea-fix idea of a flat water surface: "flat" at sea level is a sphere at
`R + sea * k` on the globe.

## 6. UI and state

### 6.1 Options and saved state

- `ViewOptions` (panel, saved in `viewport.view`): `globe: bool` (default false) and
  `globe_relief: Option<f64>` (None = Auto; clamped to `0.01 ... 1000`). Both `#[serde(default)]`,
  so old files load with the globe off. The View menu reads `viewport.view.globe` for its check
  mark, as it does for the layers.
- `GlobeCameraState` (panel, saved in `viewport.globe_camera`, the same "settled, no undo step,
  no dirty mark" rule as `viewport.camera`). The flat camera is kept while the globe is on, so
  switching back returns to the same flat view.
- `FrameRequest` gets `globe: Option<GlobeCameraState>` (Some when the globe is on);
  `ViewportBackend::pick` gets the request's camera kind the same way.
- `ViewSettings` (terrane-view) gets `globe: Option<GlobeSettings { relief: Option<f64>,
  sun: GlobeSun }>`; `None` is the flat view, the default, so every flat caller and test is
  unchanged.

### 6.2 Controls

| Where | Control | Text |
|---|---|---|
| View menu | check item after "Perspective", shortcut Alt+G | Globe |
| Command palette | action `view.globe` | Globe, "Wrap the terrain onto a globe." |
| Viewport header (toolbar) | toggle chip after the projection chip, accent when on | Globe |
| Viewport header, globe on, terrain not 2:1 | hint chip (not a warning colour) | Best with a 2:1 planet map |
| Inspector View tab | new section "Globe": the Globe switch, the Relief slider (`x`, log), Auto | Globe, Relief, Auto |
| Flat 2D display mode | the chip and menu item are disabled; Alt+G shows the reason as a toast | Globe: not in the Flat 2D display mode. |
| Tools other than Navigate, globe on | disabled with the reason; their keys show it as a toast | <Tool>: not in the Globe view. |
| View tab, Shadows, globe on | caption | Not in the Globe view. |
| Mesh proxy, globe on | caption in the status of the viewed mesh | Mesh: not in the Globe view. |

HIG points: the toggle has a visible on state (accent chip, menu check mark) and the same
shortcut everywhere; a disabled control says why on hover; no control moves when the globe is
switched; the switch is not an undo step (a view change, like the projection); preset changes
animate for 200 ms, not with reduced motion; every new control has an AccessKit label and role
(`Globe` toggle, `Relief` slider).

The shortcut Alt+G is free in the keymap (G alone is the Region tool; Alt+1 ... Alt+7 are the
layers).

### 6.3 Sun

`GlobeSun::FollowView { azimuth_deg, elevation_deg }` (the only kind in this work): the View
tab's sun angles are read in the camera frame, so the lit side faces the viewer:

```text
sun = cos(el) (sin(az) right + cos(az) up) + sin(el) (-forward)
```

The default sun (azimuth 315, elevation 35) lights the globe from the upper left, and the
terminator shows on the lower right limb. The sky table and irradiances (`SkyLighting`) are
built from the same elevation, as today. A fixed sun at a sub-solar point is a later option (10).

### 6.4 Tools

Only Navigate works in the Globe view in this work (Move, Path, Paint and Region edit in flat
world metres and need flat picking). They are disabled with the reason, not hidden.

### 6.5 Probes

`/panels/viewport/globe`: `{ "on", "relief", "relief_auto", "radius_m", "planet_map",
"camera": { "lon", "lat", "distance_r", "projection" }, "hint" }`, and
`/panels/viewport/backend/globe_nodes` (nodes drawn). Scripts wait on these.

## 7. Test plan

### 7.1 Unit tests (headless; terrane-view `globe.rs`, `cdlod.rs`, `camera.rs`; panel)

- `map_corners_are_the_poles_and_the_date_line`: `lon_lat` of the four corners and the centre.
- `the_east_edge_is_the_west_edge_bit_for_bit`: `unit(W, y) == unit(0, y)` for 100 `y`.
- `pole_rows_collapse_to_one_point`: `point(x, 0, h_pole)` equal for 100 `x`; same at `H`.
- `wrapped_heights_meet_at_the_seam`: CPU twin of `globe_height_from` gives equal heights at
  `x = 0` and `x = W` on every level; continuous across the gap (no jump above the bilinear step).
- `pole_heights_blend_to_the_pole_mean`.
- `flat_ground_has_radial_normals`; `an_east_slope_tilts_the_normal_east`;
  `the_cos_lat_correction_keeps_a_sphere_noise_slope` (normals of a `sphere_noise` map at lat 60
  vs lat 0 for the same 3D slope).
- `frame_is_orthonormal_and_right_handed` (E x N = U, also at the poles).
- `auto_relief_takes_three_percent_of_the_radius`; `relief_never_turns_the_sphere_inside_out`.
- `map_of_inverts_unit`.
- cdlod: `globe_selection_covers_the_visible_half_once`, `the_far_side_is_culled_by_the_horizon`,
  `seam_neighbours_are_flagged_from_both_sides`, `globe_nodes_are_balanced_across_the_seam`,
  `flat_domain_selection_is_unchanged` (today's tests run on `Flat` untouched).
- camera: `globe_camera_looks_at_the_centre_north_up`, `poles_do_not_flip_the_view`,
  `framed_globe_fits_with_a_margin`, `zoom_stays_above_the_minimum_altitude`,
  `globe_camera_json_round_trip_and_bad_input`, presets table.
- panel `ViewOptions`: old JSON without `globe` loads with the globe off; `globe_relief` clamps.

### 7.2 GPU render tests (lavapipe; `crates/terrane-view/tests/globe.rs`, goldens in `tests/golden/globe/`)

Test terrain: `form3d.sphere_noise` evaluated directly in the test (512 x 256, seed fixed, sea
level 0, about 40 % sea), with colour pages from a hypsometric ramp so that the seam and the
poles are easy to see.

- `flat_renders_are_bit_equal` and `the_globe_flag_gates_every_flat_change` (2.6).
- The existing `render.rs` and `features.rs` goldens: unchanged files, must still pass.
- `globe_from_four_sides_and_a_pole`: lon 0, 90, 180 (the date line in the middle), -90 at
  lat 0, and the north pole; perspective and orthographic. For each image: a golden; more than
  100 distinct colours; **no background pixel inside 0.97 of the projected sphere radius**
  (catches a seam crack and a pole hole); the background corners are the clear colour.
- `the_sea_shell_shows_below_sea_level`: Water on vs off, the difference is where the map is
  below 0; Water on, no land pixel (by the CPU map) is blue.
- `colour_pages_keep_their_uv_on_the_globe`: a checker colour page; the checker cell under the
  centre pixel is the cell of the camera's lon/lat.
- `picking_hits_the_rendered_globe`: pick the centre pixel, the map point projects back to the
  centre within 1 px; a pixel outside the disc picks `None`.
- `draped_lines_follow_the_globe`: a meridian line at lon 0, its pixels lie on the projected
  meridian.
- `globe_frame_time_in_software_mode`: 800 x 500, 2K planet map, at most the software budget of
  triangles; the frame time is printed and must be under 1.5 x the flat frame time of the same
  map (7.4).

### 7.3 Kittest (panel unit tests with the mock backend; `terrane-panel-viewport` lib tests)

- `alt_g_switches_the_globe_and_the_view_menu_checks_it`.
- `the_globe_chip_toggles_and_shows_its_state` (role toggle, selected).
- `the_hint_shows_for_a_terrain_that_is_not_two_to_one` (mock bounds 1:1 -> chip; 2:1 -> none).
- `flat_2d_disables_the_globe_and_says_why`.
- `the_globe_camera_is_saved_and_the_flat_camera_is_kept`.
- `tools_other_than_navigate_are_disabled_in_the_globe_view`.
- `drag_scroll_and_double_click_move_the_globe_camera`.

### 7.4 UI script `tests/ui/globe_view.jsonl` (tier A, `run.sh` against the side target)

1. Open the Planet template (`assets/templates/planet-material-tile.terrane`), wait for the
   preview.
2. `key Alt+G`; wait `/panels/viewport/globe/on == true`; assert the `Globe` toggle is
   selected; assert no "Best with a 2:1 planet map" label (the template is 8,192 x 4,096);
   screenshot `globe_planet.png`.
3. `drag` in the viewport (orbit), `scroll` (zoom), `key 5` (north pole), screenshot
   `globe_north_pole.png`; `key 8` (south pole) screenshot.
4. View tab: Water on; wait `/panels/viewport/backend/globe_nodes > 0`; screenshot with the sea.
5. Switch the display mode to Flat 2D: the toggle is disabled, the hover says
   "Globe: not in the Flat 2D display mode."; back to Lit.
6. Save, reopen: the globe is still on and the globe camera is the same (probe).
7. Open a square fixture: the hint label shows.
8. `key Alt+G`: back to the flat view; the flat camera is the one from step 1.

A test in `crates/terrane-app/tests/globe_view.rs` (like `water_view.rs`) runs the script and
checks that the globe screenshot is a disc on the background (centre pixel not background,
corner pixels background).

### 7.5 Names

`cargo xtask names --strict` and the names tests pass with the new *proposed* rows (8, step G6).

## 8. Steps and commits

| Step | Commit | Checks |
|---|---|---|
| G0 | record `flat-hashes.txt` on 995faad (test + hashes only) | the new test passes |
| G1 | `globe.rs`: `GlobeMap`, frame, relief, pole heights, `GlobeCamera`, `ViewParams::from_basis` + unit tests | headless tests |
| G2 | uniform + `globe.wgsl` + the four leaf branches + `shade_sun`; flag always 0 | flat hashes bit-equal (decide plan B here) |
| G3 | `MeshDomain::Globe`: bounds, horizon, wrapped neighbours, selection + unit tests | cdlod tests, flat selection tests unchanged |
| G4 | `ViewRenderer::render_globe` (shared steps with `render`), normals, sun, night side, AO only; points and lines; GPU tests and globe goldens | render tests, flat hashes |
| G5 | `GlobeSeaPass` (after the sea-fix merge: `water_shade` extracted in its own commit) | sea test, water goldens unchanged |
| G6 | panel: options, `GlobeCameraState`, gestures, presets, chip, hint, View tab, menu, Alt+G, probes, tools disabled; names rows *proposed*; kittests | panel tests, names |
| G7 | bridge: camera, settings, relief Auto, picking, segment length, mesh hidden | app tests |
| G8 | `tests/ui/globe_view.jsonl` + `globe_view.rs`; screenshots to the report | UI harness tier A |

## 9. Merge with the parallel jobs

- **Sea fix** (edits `water.rs` and `water.wgsl`): the globe does not edit `water.rs`. In
  `water.wgsl` it changes only the reads of `g.sun_dir` to `shade_sun` (one line each). The
  `water_shade` extraction (G5) is done after the sea fix is on `main`, on top of its shader.
- **Equirectangular generator kind** (genkinds): no shared file. Its output is the best input of
  the Globe view; the UI script can use it once it is merged (until then: the Planet template).
- **Map styles, guide**: no shared file. `docs/names.md` rows are added at the end of the file
  (merge by appending).

## 10. Performance budget

- **Triangles**: the same budget as the flat view (600k hardware, the measured software budget,
  150k start). The horizon test removes the far half before the budget loop, so a full-globe view
  needs about the nodes of a flat view of the same size on screen.
- **CPU selection**: patch bounds cost 18 `point` evaluations per visited node (trig in f64);
  with about 2,000 visited nodes, under 1 ms. Target: selection under 2 ms at 800 x 500.
- **Vertex shader**: two `sin`/`cos` pairs and one branch per vertex, plus the seam and pole
  blends only near the edges (two extra `height_from` there).
- **Fragment shader**: one `sin`/`cos` pair (frame) and a 3 x 3 transform per pixel; the seam
  blend doubles the normal reads only in the one-pixel band at the date line.
- **Target**: software mode (lavapipe, 800 x 500, 2K planet map) at most 1.5 x the flat frame time
  of the same map, inside the 30 fps cap with the measured budget; checked by the frame-time test
  (7.2) and printed in the report.
- **Precision**: f32 positions relative to the globe centre: error about `R * 6e-8` (0.4 m on an
  Earth-size map); the minimum altitude (4.1) keeps that below a pixel.

## 11. Not in this work

- A fixed sun at a sub-solar point (lon, lat) and a day/night animation.
- An atmosphere rim and a star background.
- Editing tools (Move, Path, Paint, Region) on the globe.
- A tilted camera (looking at the horizon from close to the ground); this work keeps the view
  pointed at the centre.
- Exports of the globe (GLB of a sphere mesh): the exporters are nodes, the node contract is
  not touched here.

## 12. Proposed names (to add to `docs/names.md`, status *proposed*)

| Where | Names |
|---|---|
| Globe view (new) | Globe (View menu item, viewport header toggle, View tab section and switch); action id `view.globe`, shortcut Alt+G, palette text "Wrap the terrain onto a globe."; Relief (View tab slider; Auto is reused); hint "Best with a 2:1 planet map"; disabled texts "Globe: not in the Flat 2D display mode.", "<Tool>: not in the Globe view.", "Mesh: not in the Globe view.", "Relief: set by Auto."; caption "Not in the Globe view." (Shadows); project settings `viewport.view.globe`, `viewport.view.globe_relief`, `viewport.globe_camera`; probe `/panels/viewport/globe` |
