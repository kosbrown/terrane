# Pack landform (N02)

The base shapes of a terrain: the **Landform** node, with 18 kinds of landform, the
**Plane** and the **Volcano**. **Lava Flow** lets lava run down from a crater. All nodes run on
the CPU; the CPU result is the reference.

| Node | Type id | Locality | Speed (release, 1 core) | Notes |
|---|---|---|---|---|
| Landform | `landform.landform` | Pull | 160-630 ns/px inside the footprint, by kind (Peak 300, Plate Field 630) | maskable; slower than the 100 ns guideline, see below |
| Plane | `landform.plane` | Pointwise | about 0.6 ns/px | |
| Volcano | `landform.volcano` | Pointwise | about 500 ns/px inside the footprint | maskable; slower than the 100 ns guideline, see below |
| Lava Flow | `landform.lava_flow` | Global | 2 to 4 s at the defaults and a simulation resolution of 1024 | many long or narrow flows take longer, see below |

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

Stump, rift and inselberg are not separate kinds: make them with Tableland, Gorge and Dome. For a
caldera, use the node Volcano (below).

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
similar landform.volcano: Makes a volcano with a crater, gullies that join and small side cones.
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

## Volcano

<!-- example: landform.volcano -->
![Volcano example](examples/landform.volcano.png)

*Example (`assets/examples/landform.volcano.terrane`): A steep volcano with a crater, gullies and three small cones.*
<!-- /example -->

Makes one volcano with a crater and adds it to the base. Four shapes follow the measures of real
volcanoes.

| Shape | What it makes | Slopes |
|---|---|---|
| Steep cone | a high cone that gets steeper to the top | about 5 degrees at the foot, 29 to 35 degrees near the top |
| Shield | a wide, flat volcano with a pit crater | 2 to 10 degrees |
| Cinder cone | a small, straight cone with a big crater | about 31 degrees on all sides |
| Caldera | a wide, sunken crater with a flat floor and a small cone in it | 5 to 25 degrees outside, steeper than 32 degrees inside |

Input:

- **Base** (optional): the ground below the volcano. The volcano is added to it. Without a wire
  the volcano stands on a flat plane at 0 m.

Outputs:

- **Height**: the ground with the volcano.
- **Volcano**: a mask of the footprint, with a soft edge.
- **Crater**: a mask of the inside of the crater. The small craters of the side cones are not in
  it. Connect it to Vents of Lava Flow.

Settings:

- **Geometry**: **Shape**; **Placement** (move, turn, scale); **Size** (radius of the footprint in
  metres; real cinder cones have only 200 to 1000 m); **Natural height** (the height follows from
  Size and Crater width, with the slopes of the table); **Height** (the height of the rim above
  the foot, only when Natural height is off).
- **Crater**: **Crater width** and **Crater depth** (1 is the usual value of the shape; the crater
  never gets wider than 0.8 of the volcano, which a caldera reaches at 1.6 and a cinder cone at 2);
  **Breach** (a gap in the rim; at 1 it reaches the crater floor) and **Breach direction** (degrees
  clockwise from north).
- **Surface**: **Gullies** (valleys that join on the way down); **Side cones** (0 to 12);
  **Detail** (uneven outline, rim and surface); **Seed**.

### How it is computed

Per pixel, from the world position of the pixel centre, in units of the footprint radius:

1. The position goes through Placement and is bent by a smooth noise (Detail).
2. The flank is a profile between the foot and the rim. Its slopes come from published measures:
   Karatson et al. 2010 for the steep cone, Grosse et al. 2009 for the shield, and Wood 1980 for
   the cinder cone (height about 0.18 and crater about 0.40 of the base width).
3. Each gully splits into two and then four branches on the way up, so branches join downhill. A
   wide crater leaves a short flank, which then gets more and smaller gullies.
4. The crater has a floor and a wall. The lower of flank and wall is the ground, so the rim is
   where the two meet. A breach is a valley from the floor through the rim. Side
   cones that would stand in it move to its side.
5. Side cones, ribs along the slope and fine noise come last. Noise finer than two pixels is left
   out, so a coarse preview stays smooth.

Every pixel depends only on its own position, so tiles equal the whole result.

**The Volcano is slower than the 100 ns per pixel guideline of plan 2.3 rule 11.** It needs about
500 ns for each pixel in the footprint, because of the gullies and up to six noises. Gullies 0 and
Detail 0 switch most of this off. Pixels outside the footprint are nearly free.

<!-- guide-tips -->
Tips:

- Use it as the first node, or connect a sea floor to Base for an island.
- Connect Crater to Vents of Lava Flow to let lava run out of the crater.
- For a real cinder cone, use a Size below 1,000 m and also much smaller values in Lava Flow.
- Turn Natural height off to set the height yourself.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node draws a side view from the foot to the rim, with the slopes of real volcanoes. It turns this side view around the center. Then it cuts the crater and the gullies, and adds the small cones. Last, it adds the volcano to the Base.
effect shape: Changes the kind of volcano. Steep cone is high and gets steeper to the top. Shield is wide and flat. Cinder cone has straight sides and a big crater. Caldera has a wide, sunken floor with a small cone in it.
effect placement: Move puts the volcano at another place. Scale makes the footprint wider or narrower. Rotate turns it, which you see at the gullies and the side cones.
effect size: A higher value makes a wider volcano. With Natural height on, it also becomes higher.
effect natural_height: On, the height follows from Size and Crater width, so the slopes look real. Off, you set Height yourself.
effect height: Only when Natural height is off. A higher value makes all slopes steeper and the crater deeper.
effect crater_width: A higher value makes a wider crater. With Natural height on, the volcano then becomes lower. The crater stops at 0.8 of the volcano, so a caldera does not change above 1.6.
effect crater_depth: A higher value makes a deeper crater. With 0 the top is flat.
effect breach: A higher value makes a deeper gap in the rim. With 1 the gap goes down to the crater floor. The first flow of Lava Flow runs out there.
effect breach_direction: Only when Breach is above 0. Turns the gap to another side. 0 is north and 90 is east.
effect gullies: A higher value cuts deeper valleys into the flanks. With 0 there are no valleys, but Detail still makes small grooves.
effect side_cones: The number of small cones on the flanks. Each has its own crater.
effect detail: A higher value makes the outline, the rim and the slopes more uneven. With 0 the volcano is smooth and round.
effect seed: Gives other gullies and puts the side cones at other places. A higher value is not better.
port base: The ground below the volcano. Without a wire the volcano stands on a flat plane at 0 m.
port fx.mask: Shows the volcano only where the mask is white. In the black areas you get the Base. It works only when Base has a wire.
port height: The ground with the volcano on it.
port volcano: White where the volcano is, with a soft edge.
port crater: White inside the crater, but not in those of the side cones. Connect it to Vents of Lava Flow.
when: Use it for a volcano with a real crater, as an island or in a landscape. Use it before Lava Flow.
not: Do not use it for a mountain without a crater. Landform does that. Do not use it for a hole from an impact. Landform has the kind Impact for that.
similar landform.landform: Its kind Cone makes a simple volcano. It has no gullies that join, no side cones and no Crater output.
similar landform.lava_flow: Puts lava on a volcano that is there.
look: A high cone stands on the ground, with a round crater at the top. Valleys run down its sides.
try shape: caldera
try crater_width: 2
try gullies: 1
<!-- /guide-page -->

## Lava Flow

<!-- example: landform.lava_flow -->
![Lava Flow example](examples/landform.lava_flow.png)

*Example (`assets/examples/landform.lava_flow.terrane`): The Heat output: lava runs from the crater of a volcano down its sides. White is hot.*
<!-- /example -->

Lets lava run down from the vents of a volcano. The flows spread, split and join, get raised edges
and stop when they are cold.

Inputs:

- **Height**: the ground.
- **Vents** (optional): a mask of the craters. Connect Crater of Volcano. The first flow starts at
  the lowest gap of the rim, where a full crater runs over. Without a wire the lava starts at the
  highest point of the ground. On a volcano with a crater that point is on the rim, so a part of
  the lava can run into the crater.

Outputs:

- **Height**: the ground with the lava on it.
- **Lava**: a mask of the lava, crater lakes included.
- **Heat**: a mask. It is 1 at the vent and in the middle of a flow, and falls with the distance
  and to the edges. A lava lake has a heat of 0.7, because it has a thin crust. Connect Lava and
  Heat to Lava Tint.
- **Lava thickness**: the thickness of the lava in metres, with the part under the sea.
- **Steam**: a mask. It is white where hot lava meets the sea or a lake. Connect it to Steam of Lava Tint.

Settings:

- **Flow**: **Flows** (1 to 24); **Length** (how far the longest flow runs, measured along its
  way; most flows end earlier); **Width** (near the vent); **Thickness** (the usual thickness on a
  slope of about 11 degrees);
  **Runny** (0 gives thick, short flows, 1 gives thin, long flows; 0.5 keeps the set length and
  thickness); **Stop at water** (on at the start; off lets the lava run on, also under the water);
  **Seed**.
- **Surface**: **Crater lake** (how high lava fills the craters; 1 is the lowest gap of the rim, so
  the lake meets the first flow there; it needs a wire on Vents);
  **Roughness** (ropes on runny lava, blocks on stiff lava).
- **Simulation**: **Simulation resolution** (0 uses the setting of the build).

With a Crater lake below 1, Water Bodies after this node can fill the rest of the crater with
water. Use 1 when you want no water there. At the start value of 0.3 you see the crater wall, and
the small cone in a caldera; 1 hides both.

**Open craters.** If the gap in the rim goes down to the crater floor (a Breach near 1), the crater
cannot hold a lava lake. The first flow then closes the gap. With any Crater lake above 0 the lava
also covers the low ground behind the flow, up to the height where it runs out, so no empty hollow
stays there. This lava is never higher than the place where it runs out. Other hollows of the
crater floor, away from the lava, stay as they are. A Vents mask in a valley is not a crater, so the
floor of the valley gets no such lava. With Crater lake 0 there is no lava on the crater floor, and
Water Bodies can make a lake behind the flow.

**Length and Width.** Lava leaves a part of its volume in its edges, and it winds around bumps. So
a narrow flow ends earlier. With a Length of 5,000 m on a steep cone, the farthest lava is about
3,300 m from the rim (in a straight line) with a Width of 300 m, and about 2,800 m with a Width of
50 m. With a Thickness of 10 m, the narrow flow gets to 3,100 m. A flow is at least 2.5 cells of
the simulation wide. A cell is a pixel of the simulation, and at least about 1/500 of Length. With
a smaller Width the node makes the flows wider, which also makes more lava, and says so.

**Small volcanoes.** The start values are for a volcano of 5,000 m. On a cinder cone with a Size of
500 m, use a Length of 800 m, a Width of 60 m and a Thickness of 5 m, or the lava buries the cone.

**Thickness.** On even ground, half of the lava is near the set thickness or below it. In hollows
and at the end of a flow it can be three to four times as thick. Lava that gets more than five
times as thick at the rim runs over into the crater.

A mask on Vents without white gives no lava, and the node says so.

**The sea.** Lava that runs into the sea turns to rock at the shore. In shallow water the rock piles
up until it stands a little above the sea, and later lava runs over it. This makes a small new piece
of land with an uneven edge and a steep front under the water. It ends where the water is deeper than
about 7 times the Thickness or a third of the Width, and at about 1.2 times the Width from the old
shore. Lava that gets past this edge is lost in the sea. The Lava and Heat masks end at the water, and
the last part of the lava before the water is cold and dark. Steam is a thin line along the water:
most of it lies on the rock, and a little on the water. Lava thickness and Height keep the rock
under the water.

The sea is the ground below the sea level of the world that is joined to the edge of the map, as in
Water Bodies. A hollow below the sea level that the sea does not reach is dry ground, and lava runs
into it. Lava Flow does not know another sea level that you set in Water Bodies. A vent
on the sea bed gives only a small heap of lava. You see it in the masks only when it comes out of the
water.

**Lakes.** Lava stops at a lake in the same way: a dark shore, a little new land and a line of steam.
Water Bodies comes after this node, so Lava Flow finds the lakes by itself, with the start values of
Water Bodies: each hollow that is at least 0.5 m deep and 0.02 km2 large, filled up to its lowest pass.

- In a wide lake the new land reaches at most 0.6 of the way to the middle, and the place where the
  water runs out stays open.
- A lake whose middle is less than half a Width from its shore can fill up. The lava then runs over
  it. A small rest of a lake (at most a quarter of it, and at most one Width times one Width) with
  lava on a third of its shore becomes level, dark rock, so no ring of water stays. A pond of at
  most one Width times one Width with lava on four fifths of its shore becomes rock, too. A bay that
  the lava only cuts off stays water. A new pond beside lava with an area close to 0.02 km2 (0.015
  to 0.03 km2) also becomes rock, because it could be a lake in one picture and dry in the next.
- When lava closes the way out of a lake or dams a valley, the water rises to the new pass. The lava
  below the new level is lake bed: it is in Height and Lava thickness, but not in the masks.
- A hollow that the lava makes stays dry when it is clearly full of lava: three quarters of it, or
  all of its lowest ground. Else it is a lake, and the lava ends at the water.
- A crater full of lava stays as it is. A crater does not stop the lava that comes out in it. When
  Water Bodies fills it with water, for example with Crater lake 0, the lava below the water is lake
  bed. A hollow counts as a crater when a tenth of it, or its deepest point, is white in Vents, or
  when a flow starts in it. Without a wire on Vents, hollows up to one Width from the start of a
  flow count, too. Connect Crater to Vents for a crater with a lava lake. Without this wire, Water
  Bodies can fill the crater with water.

Connect Water Bodies directly after Lava Flow. Then both find the same water. Lava Flow cannot see the
settings of the nodes after it:

| After Lava Flow | What you see |
|---|---|
| Water Bodies at its start values | The lava ends at the water. |
| No Water Bodies | The lava still stops in each hollow that can hold a lake, at a level line. For lava that fills dry hollows, turn Stop at water off. |
| Larger smallest area or depth, or Flood set to From point | Hollows that stay dry have a step of rock and a line of steam where their water would be. |
| A dam, drawn lakes, Flood set to Below level or Smooth over mask, or an own sea level | Lava Flow does not know this water. Water above the level that it found stands beside lava with a step, and steam can lie away from the water. |
| Erosion between the two nodes | The level of a lake can change, and the shore no longer fits. |
| Another Simulation resolution, or a picture finer than the simulation | The level can differ by some metres when the lake runs out over lava. A few pixels of lava can lie lower than the water of a small pond. |

With Stop at water off, the lava runs on under the sea and into lakes, and the masks show it there.
Under the sea it gets cold faster, so flows end soon after the coast.

### How it is computed

Lava is a Bingham fluid: it moves only where it is thicker than `yield strength / (density g sin
slope)` (Hulme 1974). On a grid, each cell passes lava to its lower neighbours by the difference of
the lava surfaces (Miyamoto and Sasaki 1997; Vicari et al. 2007). Cooling raises the yield strength
with the distance from the vent and with the time that the lava stands still. So the edges freeze
first, the middle drains when the vent dries up, and the edges stay as levees. No lava is lost or
made on the way.

A priority flood on the grid of the simulation, with the sea as outlet, finds the lakes before the lava
runs. In shallow water near the shore a cell freezes up to a little above the water. In deeper water the lava
is lost. A second flood, on the ground with the finished lava, gives the final level of each lake. The masks end
there, and each pixel of the simulation knows its lake, so lava on the low outer side of a dam keeps its color.
Where a lake runs out over lava there are no ropes and blocks, so they do not change its level. Level lava
around a small lake could make Water Bodies dry it; there the Lava mask is 0.45 in a thin line at the shore.
When level lava closes the lake in, a line of one pixel goes on to the open ground, the short way around hot lava.

The cells are about an eighth of Width, so the shape of the flows depends little on the simulation
resolution from 512 up. Very low resolutions give other flows. The tile phase then samples the
result with uneven edges, a steep front, ropes and blocks. The result has the same bits for each
number of threads.

### Cost

A development build on a busy 4-core machine, at a simulation resolution of 1024: 2 to 4 s at the
defaults, about 16 s for 12 flows of 9 km, and 10 to 20 s for a Width of 50 to 150 m. Fewer,
shorter or wider flows are faster. The search for lakes of Stop at water takes about 0.7 s of this, and
about 2 to 3 s at a simulation resolution of 2048 and about 9 to 15 s at 4096.

<!-- guide-tips -->
Tips:

- Connect Height and Crater of Volcano to Height and Vents.
- Put erosion before this node, because fresh lava has no valleys yet.
- Connect Lava, Heat and Steam to Lava Tint for the color, and Lava to Water Bodies for a dry crater.
- Use fewer flows or a larger Width when it is slow.
<!-- /guide-tips -->

<!-- guide-page -->
how: Lava comes out of the vents and runs to the lower ground. It gets colder and stiffer on its way. The edges stop first and stay as low walls. When a flow is too cold to move, it stops. In the sea and in lakes it turns to rock and makes a little new land.
effect flows: A higher value starts more flows at the rim. Flows that are near each other join. More flows take more time.
effect length: A higher value lets the lava run farther before it is cold. On gentle ground, and with a small Width, it stops earlier. Long flows take more time.
effect width: A higher value makes wide flows. A low value gives thin tongues of lava with less lava in them, so they end earlier. Make Thickness lower too. It takes more time.
effect thickness: A higher value makes the lava stand higher above the ground. Thick lava also fills small valleys.
effect runny: A low value gives thick, short flows with blocks on them. A high value gives thin, long flows with ropes on them.
effect crater_lake: Only with a wire on Vents. A higher value fills the crater higher with lava. With 0 the crater has no lava lake. With 1 the lake is full and meets the lava that runs out. A high value hides the small cone of a caldera. If the gap in the rim goes down to the floor, any value above 0 covers the low ground behind the first flow with lava.
effect stop_at_sea: When it is on, lava turns to rock at the shore of the sea and of lakes and makes a little new land. Small lakes can fill up with rock. A crater full of lava stays as it is. Lava also stops in hollows where Water Bodies would make a lake, also when you do not use Water Bodies. When it is off, the lava runs on under the water and there is no steam.
effect roughness: A higher value makes the lava more uneven. You see it only from near. With 0 the lava is smooth.
effect seed: Starts the flows at other places on the rim. They also split at other places. A higher value is not better.
effect sim_res: The size of the grid for the flow. A higher value helps only for flows narrower than 2.5 pixels and takes more time. 0 uses the setting of the build.
port height: The ground that the lava runs on. Use the ground after the erosion.
port vents: The craters that the lava comes out of. Connect Crater of Volcano. Without a wire the lava starts at the highest point.
port height: The ground with the lava on it.
port lava: White where lava is. Connect it to Lava of Lava Tint and to Lava of Water Bodies.
port heat: White where the lava is hot, near the vent and in the middle of a flow. Connect it to Heat of Lava Tint.
port lava_thickness: The thickness of the lava, in metres.
port steam: White where hot lava meets the sea or a lake. Connect it to Steam of Lava Tint.
when: Use it after a volcano, when you want fresh lava on its sides. Use it before Water Bodies and before the color.
not: Do not use it for water. Water Flow and River Channel do that. Do not put strong erosion after it, because water then cuts the lava away.
similar water.water_flow: Lets water run over the ground, but leaves no new rock.
similar landform.volcano: Makes the volcano and its crater, without lava.
look: Tongues of lava lie on the sides of the volcano. They have raised edges and round ends.
try flows: 3
try length: 9000
try runny: 1
<!-- /guide-page -->

## Tests

- `cargo test -p terrane-pack-landform`: unit tests, the conformance harness for all nodes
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
