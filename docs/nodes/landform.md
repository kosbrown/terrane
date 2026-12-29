# Pack landform (N02)

The base shapes of a terrain: the **Landform** node, with 18 kinds of landform, and the
**Plane**. All nodes run on the CPU; the CPU result is the reference.

| Node | Type id | Locality | Speed (release, 1 core) | Notes |
|---|---|---|---|---|
| Landform | `landform.landform` | Pull | 160-630 ns/px inside the footprint, by kind (Peak 300, Plate Field 630) | maskable; slower than the 100 ns guideline, see below |
| Plane | `landform.plane` | Pointwise | about 0.6 ns/px | |

## Landform

<!-- example: landform.landform -->
![Landform example](examples/landform.landform.png)

*Example (`assets/examples/landform.landform.terrane`): A mountain range across the middle of the world.*
<!-- /example -->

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
| Cirque | a basin with a high, curved back wall and an open lip (opens towards +x) | Bell (outer flank of the wall) |
| Valley Head | high ground cut by a valley with a closed, rounded head that opens downhill (towards +x) | Plateau |
| Badlands | a mound of soft ground cut by dense small rills running down the slope | Dome |
| Plate Field | flat-topped plates at random levels with steep steps between them | Plateau |
| Basalt Columns | hexagonal column tops, each at its own level, with bevelled rims | Plateau |
| Custom | your own profile curve with plain detail | Custom curve |

Range and Gorge are always long: their footprint is stretched 2:1 and about 7:1 along the
placement's x axis. Gorge and Basin use Height as a depth. Cirque and Valley Head open towards
the footprint's +x side: turn them with Placement Rotate. Plate Field makes plates half the
Detail scale across; Basalt Columns makes columns a tenth of the Detail scale across (150 m at
the default 1,500 m).

Caldera, stump, rift and inselberg are not separate kinds: make them with Cone (a large summit
crater through Profile), Tableland, Gorge and Dome.

### Parameters

- **Geometry**: **Kind**; **Placement** (Move is metres from the world centre, Scale stretches
  the footprint, Rotate turns it); **Size** (footprint radius in metres, before Scale);
  **Height** (the highest point can be lower than this); **Base level** (the ground when no base is
  connected; with a base, it has no effect in Add mode).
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
  **Skirt** (soft fade outside the edge, metres; it has no effect on the height in Add, Max and
  Smooth max, but it always changes the Mask); **Inner feather** (soft fade inside the edge,
  metres); **Conform** (how much the landform's foot follows the large shapes of the base; used
  by Max, Smooth max, Replace and Min; it needs a wire on Base).
- **Character**: **Roughness** (strength of ridges, gullies and ledges; Plate Field and Basalt
  Columns: how far the levels of the plates or columns spread); **Ridge sharpness** (thin crests,
  sharp ledges; Plate Field and Basalt Columns: steeper steps and narrower bevels); **Detail
  scale** (size of the largest detail, metres; Badlands' rills start at 0.3 of it, Plate Field's
  plates are 0.5 of it, Basalt Columns' columns 0.1 of it); **Seed**.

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

**The new kinds (HR14).**

- **Cirque** follows the cirque measures of Evans and Cox 1974 (Area 6(2)): a length to height
  ratio of 2 to 3.5 and a headwall steeper than 30 degrees above a gentle floor. The back wall
  has its crest at `u = 0.4` (0.6 radii from the centre on the default ellipse) and is full
  height behind the centre, half height on the side arms and gone over the lip (within about 40
  degrees of +x). Outside the crest it falls with the profile; inside, the headwall drops
  concavely (`(1 - t)^(1.25 + 0.5 sharpness)`) over `0.38` in `u` to a floor at 6 % of Height.
  At the defaults (Size 3 km, Height 1.5 km) the length lip to crest is 4.8 km, a ratio of 3.2;
  measured on the output (`tests/kinds.rs`, 10 m pixels, warp and detail on): median back-wall
  slope 55 degrees, 95 % of the floor within 400 m of the centre below 2 degrees. Ridged detail
  cuts gullies into the wall and roughens the crest line.
- **Valley Head**: the profile gives the high ground; a valley of half width 0.32 radii runs from
  a round, closed head at `x = -0.35` (footprint units) out through the +x edge. Its floor starts
  at 45 % of Height at the head and falls smoothly to 0 at the open end; the walls are a smooth
  step (narrower with Ridge sharpness), slightly terraced and ragged with the detail noise.
- **Badlands**: the profile mound times ridged rills (first octave at 0.3 Detail scale, a high
  drainage density), blended with radial streaks of 4 octaves that turn them down the slope,
  plus a fine derivative-damped layer.
- **Plate Field**: a jittered square grid of sites (one per cell of 0.5 Detail scale, kept in
  the middle 70 % of the cell) gives irregular plates; each plate has a hashed level. **Basalt
  Columns** uses a hex lattice (centres `(c (i + (j mod 2)/2), c sqrt(3)/2 j)`, `c` = 0.1 Detail
  scale; Terrane's own code, the method of the form3d Pattern's hex tiles) with a hashed level
  per column and a bevel (a groove of 4 % of Height) at each rim. Levels blend with the
  neighbours by the difference of squared distances (weight `(1 - t)^2`, `t = (d_i^2 - d_min^2)
  / (2 c w)`, `w` the step width, at least one pixel), which is continuous also where three cells
  meet: the steps are one steep ramp, with no crack or seam. Cells narrower than 3 pixels lose
  their relief (fully back at 6 pixels), so coarse previews show the plain envelope instead of
  aliasing: the 128 px golden of Basalt Columns is a plain plateau.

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
| Cirque (HR14) | 225 | 91 |
| Valley Head (HR14) | 206 | 80 |
| Badlands (HR14) | 310 | 127 |
| Plate Field (HR14) | 631 | 174 |
| Basalt Columns (HR14) | 424 | 94 |
| Peak, whole world at 32 m pixels (mostly outside the footprint) | 110 | 41 |
| Plane, whole world | 0.55 | 0.64 |

The HR14 rows were measured the same way on 2026-12-20 (Peak measured 252 / 118 in that run,
so the machine was a little slower than on 2026-12-19). Plate Field is the slowest kind: each
pixel inside the footprint looks at 25 jittered sites (two hashes each) to find its plate and
the neighbours it blends with; Basalt Columns looks at 9 hex centres. Badlands adds four radial
octaves and the fine layer.

**The Landform is slower than the 100 ns per pixel guideline of plan 2.3 rule 11** (the plan
estimated 300-500 ns for Peak). Most of the time is the noise: the detail sum (up to 8 octaves),
the warp (2 sums), the outline noise and, by kind, the radial and fine layers. Outside the
footprint and its skirt only the warp, the outline noise and the distance run (about 110 ns per
pixel at the defaults). Ways to make it cheaper: Warp amount 0 and Irregularity 0 switch those
noises off; a larger pixel size or a smaller Detail scale needs fewer octaves. A full 1024 x
1024 evaluation through `terrane eval` (dev build, 4 threads) takes about 0.15 s.

<!-- guide-tips -->
Tips:

- Use it as the first node, because it makes one clear shape.
- Set Kind to Peak, Range, Isle or another shape.
- Connect Noise to Base to put the landform on hills.
- Use the Mask output to limit other nodes to the landform.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node draws an outline on the map. Then it builds a side view from the edge to the centre and adds ridges and gullies. Last, it puts the shape on the ground from Base.
effect kind: Changes the shape. Peak, Range, Cone, Tableland, Isle, Dome and Spire go up. Gorge and Basin cut down. Impact makes a crater. Plate Field and Basalt Columns make many flat steps.
effect placement: Move puts the landform at another place. Rotate turns it, which is important for long shapes such as Range and Gorge. Scale makes the outline wider or narrower, but the height stays about the same.
effect size: A higher value makes a wider shape. With the same Height, the slopes become gentler.
effect height: A higher value makes a taller shape with steeper slopes. Gorge and Basin become deeper. A Range usually stays lower than this value: 1,200 m gave a crest of about 910 m.
effect base_level: Moves the landform up or down when Base has no wire. With a Base wire, it changes nothing in Add mode. In Replace mode it still sets the foot of the landform.
effect footprint: Changes the outline seen from above. Capsule and Rounded box fill a little more ground than Ellipse. Custom path needs a wire on Silhouette. Without the wire you get the ellipse.
effect sides: Only when Footprint is Polygon. 3 gives a triangle. A high value is almost an ellipse.
effect corner: Only when Footprint is Rounded box. 0 gives square corners. 1 gives a round outline.
effect irregularity: A higher value makes the outline more ragged and the slopes rougher. 0 gives a clean outline.
effect irregularity_scale: A low value gives many small bumps. A high value gives a few wide bends. You see it best with a high Irregularity.
effect warp_amount: A higher value pushes the shape around, so it looks less regular. With 0 the shape stays straight.
effect warp_scale: A low value gives many small bends. A high value gives a few wide bends. You see it best with a high Warp amount.
effect warp_octaves: More layers give smaller bends inside the large ones. The change is small when Warp amount is low.
effect asymmetry: Moves the top along the long side of the shape. The side that the top moves to becomes steeper. A positive value moves it east when Rotate is 0. A negative value moves it west.
effect twist: Turns the centre more than the edge. A Range becomes an S shape. Negative values turn the other way.
effect profile: Changes the side view. Plateau and Dome give a wide top and steep edges. Spire gives a thin top and a wide, low foot. By kind uses the usual side view of the kind.
effect profile_curve: Only when Profile is Custom curve. The left end is the edge and the right end is the centre. A curve that rises early gives steep edges and a broad top.
effect mode: Add puts the landform on top of the base. Max keeps the higher surface, so only the top comes through high ground. Smooth max does the same with a soft seam. Replace shows the landform and can cut a trench around it. Min keeps the lower surface.
effect skirt: In Replace and Min mode, a higher value makes a wider and softer edge to the base. In Add and Max mode the height does not change, or almost not. The Mask output always gets a wider soft edge.
effect inner_feather: A higher value makes the edge fade inside the outline. A steep cliff, such as on Tableland, becomes a gentle slope. The Mask output becomes smaller.
effect conform: Only with a Base wire, and not in Add mode. A higher value lifts the landform so that it follows the base. With 1, Replace gives almost the same height as Add.
effect roughness: A low value gives smooth slopes. A high value gives deep gullies and more ridges. For Plate Field and Basalt Columns, a high value spreads the levels of the plates more.
effect ridge_sharpness: A higher value gives thinner crests and deeper gullies. For Plate Field and Basalt Columns, the steps become steeper.
effect detail_scale: A low value gives many small ridges. A high value gives a few wide ones. For Plate Field, a low value gives smaller plates.
effect seed: Gives another version of the same landform. A higher value is not better.
port base: The ground that the landform stands on. Without a wire it stands on a flat plane at Base level.
port silhouette: A closed path for the outline. It works only when Footprint is Custom path.
port profile_mask: Makes the landform lower at some places. Black gives a flat foot, white gives the full height.
port fx.mask: Shows the landform only where the mask is white. In the black areas you get the Base. It works only when Base has a wire.
port height: The ground with the landform on it.
port mask: White where the landform is, with a soft edge as wide as Skirt.
port distance: Metres from the edge of the outline. The values are negative inside.
when: Use it for one mountain, island, crater or gorge at a place that you choose. Use more than one, each on the Base of the next, for a group of mountains.
not: Do not use it for hills that cover all of the map. Noise does that. Do not use it for a shape that you want to draw by hand. Sketch Height does that.
similar basic.noise: Makes hills on all of the map, not one shape.
similar paint.sketch_height: You draw the ridges and valleys yourself.
similar path.profile_sweep: Makes a shape along a path that you draw.
look: One large shape stands on the ground. Its slopes have ridges and gullies.
try kind: cone
try height: 2400
try roughness: 0.9
<!-- /guide-page -->

## Plane

<!-- example: landform.plane -->
![Plane example](examples/landform.plane.png)

*Example (`assets/examples/landform.plane.terrane`): A plane at 500 m, tilted by 6 degrees towards the east.*
<!-- /example -->

A flat or tilted plane: `height = Level + tan(Tilt) * (distance from the world centre along
Direction)`. **Level** is the height at the world centre, **Tilt** the slope in degrees (0 is
flat), **Direction** the way the plane rises, in degrees clockwise from north. Pointwise and
bit-exact in tiles.

<!-- guide-tips -->
Tips:

- Use it as a flat base for Field Math, Layer Stack or Mask Blend.
- Set Tilt and Direction to make a slope.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node makes one flat surface. Tilt lifts one side and lowers the opposite side by the same amount. The height at the centre of the world does not change.
effect level: Moves all of the plane up or down. The slope does not change.
effect tilt: A higher value makes a steeper slope. In a world of 8 km, 6 degrees gives about 850 m from side to side. With 0 the plane is flat.
effect direction: Only when Tilt is more than 0. Sets the high side. 0 is north, 90 is east, 180 is south and 270 is west.
port height: The flat or tilted ground, in metres.
when: Use it to make a coast or a valley floor that goes down to one side. Add it to other ground with Layer Stack or Field Math. Use it as a flat base.
not: Do not use it for hills or mountains. Noise and Landform make those. Do not use it to make existing ground flat. Flatten Area does that.
similar basic.constant: Interchangeable when Tilt is 0. It can also give a mask.
similar basic.noise: Gives ground with hills.
look: The ground is smooth and goes up to one side.
try tilt: 12
try level: 1000
try direction: 180
<!-- /guide-page -->

## Tests

- `cargo test -p terrane-pack-landform`: unit tests, the conformance harness for both nodes
  (`check_pack`), the harness for every kind with the kind fixed and again on the conform path
  (`tests/kinds.rs`), and goldens plus hillshade PNGs per kind (`tests/golden.rs`,
  `tests/golden/`; bless with `TERRANE_BLESS=1`).
- HR14: the Cirque wall and floor slopes, the Basalt Columns count per area against the hex
  lattice (flat column tops found in the output, within 1 of the lattice count), tiles equal
  to the whole with plates and columns resolved (`tests/kinds.rs`); the lattice lookups, the
  continuity of the plate and column steps and the shapes of Cirque and Valley Head (unit
  tests in `src/shape.rs`); a contact sheet of all 18 kinds written to
  `$CARGO_TARGET_TMPDIR/landform-contact-sheet.png`
  (`cargo test -p terrane-pack-landform --test golden contact -- --nocapture`).
- Fixture project for the new kinds: `tests/fixtures/m25/HR14.terrane` (one node per new kind,
  labels = kind labels, plus "Basalt Columns Fine" with Detail scale 700 m and "Cirque Turned"
  rotated by 140 degrees).
- Fixture project: `tests/fixtures/m2/N02.terrane` (one node per kind, the Plane, a peak
  conformed onto rolling hills, a tableland replacing a tilted plane, a hexagon dome, a twisted
  peak). `terrane eval tests/fixtures/m2/N02.terrane --node Peak --res 1024 --out peak.png`
  writes the height and a hillshade.
