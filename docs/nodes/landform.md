# Pack landform (N02)

The base shapes of a terrain: the **Landform** node, with 13 kinds of landform, and the
**Plane**. All nodes run on the CPU; the CPU result is the reference.

| Node | Type id | Locality | Speed (release, 1 core) | Notes |
|---|---|---|---|---|
| Landform | `landform.landform` | Pull | 160-300 ns/px inside the footprint, by kind (Peak 300) | maskable; slower than the 100 ns guideline, see below |
| Plane | `landform.plane` | Pointwise | about 0.6 ns/px | |

## Landform

Makes one landform: a peak, a range, a volcano cone, a crater and so on. Place it, shape its
outline and its side view, and blend it onto a base. It has three outputs:

- **Height**: the terrain.
- **Mask**: where the landform is (1 inside, fading to 0 over the skirt). Use it to colour or
  erode only the landform.
- **Distance**: metres from the footprint edge, negative inside. For stretched footprints it is
  an approximation.

Inputs (all optional):

- **Base**: the terrain the landform stands on. Without it the landform stands on Base level.
- **Silhouette**: a closed path, used when Footprint is Custom path.
- **Profile mask**: scales the landform's height point by point (0 flat, 1 full height).

### Kinds

| Kind | What it makes | Own profile |
|---|---|---|
| Peak | a mountain with spurs from the summit and ridged, slope-damped detail | Bell |
| Range | a long mountain ridge: a crest that rises and falls, spurs down the flanks | Cone, soft foot |
| Cone | a volcano: straight flanks, a summit crater, radial gullies | Cone |
| Tableland | a flat-topped mesa with stepped, ragged cliffs | Plateau |
| Gorge | a long, winding trench with terraced walls and a flat floor (cuts down) | Plateau |
| Basin | a wide, soft depression (cuts down) | Bowl |
| Impact | a crater: raised rim, bowl, central peak, rays on the ejecta | built-in crater |
| Rolling | low rolling hills | Bell |
| Isle | an island: a shield with a shallow shelf at the coast and a ragged coastline | Shield |
| Scarp | a one-sided cliff with layered face; the top slopes gently away from it | Bell |
| Dome | a smooth dome with very little detail | Dome |
| Spire | a narrow, steep spike with ledges | Spire |
| Custom | your own profile curve with plain detail | Custom curve |

Range and Gorge are always long: their footprint is stretched 2:1 and about 7:1 along the
placement's x axis. Gorge and Basin use Height as a depth.

### Parameters

- **Geometry**: **Kind**; **Placement** (Move is metres from the world centre, Scale stretches
  the footprint, Rotate turns it); **Size** (footprint radius in metres, before Scale);
  **Height**; **Base level** (the ground when no base is connected).
- **Silhouette**: **Footprint** (Ellipse, Rounded box, Polygon, Capsule, Custom path);
  **Sides** (Polygon); **Corner** (Rounded box: 0 square, 1 round); **Irregularity** and
  **Irregularity scale** (a ragged outline).
- **Deformation**: **Warp amount**, **Warp scale**, **Warp octaves** (a smooth noise pushes the
  whole shape around); **Asymmetry** (moves the summit along the long axis; that side gets
  steeper); **Twist** (turns the centre against the edge).
- **Profile**: **Profile** (By kind, Cone, Dome, Bell, Plateau, Shield, Spire, Bowl, Custom
  curve); **Profile curve** (Custom curve: edge on the left, centre on the right).
- **Blend**: **Mode** (Add puts the landform on top of the base; Max and Min keep the higher or
  lower surface; Smooth max is Max with a soft seam; Replace puts the landform's surface in);
  **Skirt** (soft fade outside the edge, metres); **Inner feather** (soft fade inside the edge,
  metres); **Conform** (how much the landform's foot follows the large shapes of the base; used
  by Max, Smooth max, Replace and Min).
- **Character**: **Roughness** (strength of ridges, gullies and ledges); **Ridge sharpness**
  (thin crests, sharp ledges); **Detail scale** (size of the largest detail, metres); **Seed**.

### How it is computed

Per pixel, from the world position of the pixel centre (all geometry in f64):

1. Footprint frame: the position relative to the placement centre, turned by `-Rotate`.
2. Warp: two gradient fBm sums (Warp octaves, period Warp scale) move it by up to Warp amount.
3. Twist: turned by `twist * (1 - r / R)^2`. Range and Gorge also bend their cross axis with a
   noise of the long axis (the meander; Range's crest height follows the same noise).
4. Signed distance to the footprint, normalised to -1 at the centre and 0 on the edge. Rounded
   box and Polygon use smooth norms (a superellipse, an 8-norm of the side planes), so they have
   no creases along their diagonals. Custom path uses the distance to the closed path
   (`ops::sdf`), divided by the deepest inside distance of that path (at most Size).
   Irregularity adds a 4-octave noise to it.
5. `u = clamp(-d, 0, 1)` (0 on the edge, 1 at the centre), the profile `f(u)`, then the kind's
   character from the detail noise (ridged, billow or plain by kind, octaves from Detail scale
   down to two pixels), the radial noise (Peak, Cone, Impact, Spire) and, for Peak and Range, a
   fine derivative-damped layer. The landform height is `s = ±Height * character * profile_mask`.
6. Blend weight `m`: 1 at Inner feather inside the edge, 0 at Skirt outside it, smoothstep
   between.
7. `b_ref = Base level + Conform * (lowpass(base) - Base level)`, the surface `L = b_ref + s`,
   and the output `out = B + m * (target - B)` with `B` the base (or Base level) and the target
   `B + s` (Add), `max(B, L)`, `smax(B, L, 0.15 Height)`, `L` (Replace) or `min(B, L)`.

All noise is the shared `terrane_core::noise` fBm (gradient basis) on fixed-point positions of
the footprint frame, so the detail moves and turns with the landform. Octaves finer than two
pixels are left out, so coarse previews stay cheap and smooth; the result at different
resolutions differs only in that fine detail.

**Locality.** Pull. With Conform 0 (or no base) the node reads the base only on the output
region, point by point. With Conform above 0 it also declares a low-resolution region of the
base: the world grid with pixels of `px * 2^n` (the largest power of two not above half the
smaller footprint radius), covering the output plus 3 coarse pixels. `lowpass(base)` is a cubic
B-spline through those samples. The coarse samples sit on the same world lattice in every tile,
so tiles equal the whole result, and a resolution step of two gives the same coarse grid.

### Cost

Measured with `cargo bench -p terrane-pack-landform --bench landform -- --quick` (criterion,
release, 512 x 512 pixels, 4-core development machine shared with another build, 2026-12-19).
"Inside" is a region of 12 m pixels around the centre of the default footprint (radius
3,000 m), almost all of it inside the landform. ns per pixel:

| Kind | 1 thread | 4 threads |
|---|---:|---:|
| Peak | 303 | 84 |
| Range | 214 | 82 |
| Cone | 236 | 69 |
| Tableland | 241 | 72 |
| Gorge | 159 | 59 |
| Basin | 211 | 69 |
| Impact | 237 | 78 |
| Rolling | 212 | 63 |
| Isle | 210 | 60 |
| Scarp | 249 | 76 |
| Dome | 208 | 64 |
| Spire | 277 | 86 |
| Custom | 222 | 67 |
| Peak, whole world at 32 m pixels (mostly outside the footprint) | 110 | 41 |
| Plane, whole world | 0.55 | 0.64 |

**The Landform is slower than the 100 ns per pixel guideline of plan 2.3 rule 11** (the plan
estimated 300-500 ns for Peak). Most of the time is the noise: the detail sum (up to 8 octaves),
the warp (2 sums), the outline noise and, by kind, the radial and fine layers. Outside the
footprint and its skirt only the warp, the outline noise and the distance run (about 110 ns per
pixel at the defaults). Ways to make it cheaper: Warp amount 0 and Irregularity 0 switch those
noises off; a larger pixel size or a smaller Detail scale needs fewer octaves. A full 1024 x
1024 evaluation through `terrane eval` (dev build, 4 threads) takes about 0.15 s.

## Plane

A flat or tilted plane: `height = Level + tan(Tilt) * (distance from the world centre along
Direction)`. **Level** is the height at the world centre, **Tilt** the slope in degrees (0 is
flat), **Direction** the way the plane rises, in degrees clockwise from north. Pointwise and
bit-exact in tiles.

## Tests

- `cargo test -p terrane-pack-landform`: unit tests, the conformance harness for both nodes
  (`check_pack`), the harness for every kind with the kind fixed and again on the conform path
  (`tests/kinds.rs`), and goldens plus hillshade PNGs per kind (`tests/golden.rs`,
  `tests/golden/`; bless with `TERRANE_BLESS=1`).
- Fixture project: `tests/fixtures/m2/N02.terrane` (one node per kind, the Plane, a peak
  conformed onto rolling hills, a tableland replacing a tilted plane, a hexagon dome, a twisted
  peak). `terrane eval tests/fixtures/m2/N02.terrane --node Peak --res 1024 --out peak.png`
  writes the height and a hillshade.
