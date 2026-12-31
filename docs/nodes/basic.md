# Pack basic (N01)

The basic building blocks: a noise source, simple arithmetic on fields, masks from height or
slope, a blur, a band equalizer (Frequency Bands), Combine Masks, mask morphology (Mask Morphology,
Mask Regions), the Convert node the graph inserts between kinds, the Output node that marks
what a build writes, and the wiring helpers Switch, Wire Point, Send and Receive. All nodes run on the CPU; the CPU result is the reference. Noise and Blur
get GPU kernels later (GP3, GP4a), which must match the CPU result.

Speeds are for one CPU core, 1024 x 1024 pixels of 16 m, measured on the 4-core development
machine (`cargo test -p terrane-pack-basic --test speed -- --ignored --nocapture`). "Release" is
an optimised build without debug assertions; "test build" is the dev profile the quick tests use.
The guideline (plan 2.3, rule 11) is 100 ns per pixel per core for point-by-point nodes.

| Node | Type id | Locality | Speed (release) | Notes |
|---|---|---|---|---|
| Noise | `basic.noise` | Pointwise | 54 ns/px defaults | can be slower, see below; kinds Damped ridged, Damped turbulence, Exponential and the cell value Exact edge: M2.5 (HR12), CPU only; kind Dendritic: M3 (HL8), CPU only, about 420 ns/px |
| Constant | `basic.constant` | Pointwise | about 2 ns/px | |
| Field Math | `basic.field_math` | Pointwise | about 3 ns/px | maskable |
| Mask Blend | `basic.mask_blend` | Pointwise | about 3 ns/px | |
| Combine Masks | `basic.combine_masks` | Pointwise | about 2 ns/px per mask | v1.1.3; takes two or more masks |
| Remap | `basic.remap` | Pointwise | about 3 ns/px | maskable |
| Clamp | `basic.clamp` | Pointwise | about 2 ns/px | maskable |
| Invert | `basic.invert` | Pointwise | about 2 ns/px | maskable |
| Band Select | `basic.band_select` | Halo (1 px by slope) | about 10 ns/px | |
| Convert | `basic.convert` | Pointwise | about 4 ns/px per output | tag `convert` |
| Blur | `basic.blur` | Halo (3 x radius) | 10 ns/px at 6 px radius, 57 ns/px at 48 px | grows with the radius |
| Output | `basic.output` | Pointwise | about 4 ns/px | tag `output` |
| Frequency Bands | `basic.frequency_bands` | Pull | about 100 ns/px, 6 changed bands; 11 ns/px one band | M2.5 (HR2); label awaiting approval |
| Mask Morphology | `basic.mask_morphology` | Halo (2 x radius + feather) | 40-130 ns/px at 200 m (test build) | M2.5 (HR3); grows with the radius; label awaiting approval |
| Mask Regions | `basic.mask_regions` | Global {256, 1024, 2048} | 2-3 ns/px tile phase; `prepare` 45-370 ms at S = 1024 (test build) | M2.5 (HR3); label awaiting approval |
| Switch | `basic.switch` | Pointwise | 0 ns/px (shares the picked field) | M3 (HL14); computes only the picked input |
| Wire Point | `basic.wire_point` | Pointwise | 0 (skipped by evaluation) | M3 (HL14) |
| Send | `basic.send` | Pointwise | 0 (skipped by evaluation) | M3 (HL14); hidden link by channel |
| Receive | `basic.receive` | Pointwise | 0 (skipped by evaluation) | M3 (HL14); hidden link by channel |

## Noise

<!-- example: basic.noise -->
![Noise example](examples/basic.noise.png)

*Example (`assets/examples/basic.noise.terrane`): Ridged noise: sharp crests, 3.5 km apart.*
<!-- /example -->

Makes a height field from noise. Use it as the start of most terrains. The pattern is fixed to
world positions, so it does not move when you change the resolution or build in tiles.

- **Kind**: fBm gives rolling hills. Ridged gives sharp crests. Billow gives round hills and
  sharp valleys. Cellular gives cells around random points. Three kinds of M2.5 (HR12) run on
  the CPU only:
  - **Damped ridged**: sharp crests with smooth valleys and clean steep flanks. Each octave is
    damped by the slope of the octaves before it, and weighted by their ridges.
  - **Damped turbulence**: round hills (billows) whose fine detail fades on steep slopes and is
    bent along them.
  - **Exponential**: many gentle slopes and a few steep ones, as in real terrain.

  Kind **Dendritic** (M3, HL8) also runs on the CPU only: branching valleys like a river
  network, or branching ridges. Main valleys about Period apart, with side valleys that join
  them along their length, smaller side valleys joining those, and so on.

  Three kinds of M3 (HL22) run on the CPU only too, for layered rock, wind streaks and dunes:
  - **Gabor**: noise made of short trains of waves, Period apart. With a high Anisotropy the
    waves line up into stripes along the Direction (streaks, grain); with Anisotropy 0 they
    turn every way. The contrast varies: strong in places, faint where waves cancel.
  - **Phasor**: even stripes, Period apart, with full contrast everywhere. They bend, end and
    fork like dune crests, wind ripples or the beds of layered rock; with Anisotropy 0 they
    form a maze or fingerprint.
  - **Wavelet**: hills like fBm, but each octave holds only its own band of sizes, so the
    octaves do not blur into each other and fine detail stays crisp.
- **Basis** (not for Cellular, Exponential, Dendritic, Gabor, Phasor and Wavelet): the noise
  inside each octave.
  Gradient is smooth, Value is blockier, Simplex has fewer grid lines, and smaller and
  steeper hills.
- **Period**: size of the largest features in metres. For Dendritic: the spacing of the main
  valleys. For Gabor and Phasor: the distance between stripes (the wavelength); for Wavelet,
  the features of the first octave are one to two Periods across.
- **Octaves**, **Lacunarity**, **Roughness** (not for Cellular): how many layers of detail, how
  much smaller each layer is, and how strong it is. Dendritic uses at most 6 octaves (levels of
  side valleys, each half as far apart as the level before) and no Lacunarity; its Roughness
  sets how deep the side valleys are against the main valleys.
- **Ridges** (Dendritic only, off by default): turns the branching valleys into branching
  ridges (the result turned upside down inside Base .. Base + Amplitude).
- **Direction**, **Anisotropy**, **Bandwidth** (Gabor and Phasor only; M3, HL22): the direction
  the stripes run along (degrees clockwise from north; default 0); how closely they keep to it
  (1: parallel, 0: every way; default 0.8, which lets them wander by up to 18 degrees); how short
  each train of waves is (0.2 to 2, default 0.5: each wave train reaches two Periods either side
  of its centre; low values give long, regular stripes, high values short, patchy waves). Every
  octave uses the same Direction.
- **Octave Fade** (M2.5, HR7; fBm, Ridged, Billow and Exponential; off by default): fades out the
  octaves that are smaller than two pixels of the current request and skips those of one pixel
  or less. Zoomed-out views and small previews get faster (16 octaves on 64 m pixels: 3 to 6
  times) and stop shimmering, and they come closer to the averaged full-size result. Requests
  with fine pixels are unchanged. Off keeps the exact result of older projects. The result now
  depends on the pixel size of the request (as intended), so a coarse preview has less fine
  detail than the final build.
- **Cell Value**, **Jitter** (Cellular only): Nearest gives pits that rise away from each point,
  Second nearest gives broad, low hills with folds, Edge gives valleys along the cell borders. **Exact edge** (M2.5,
  HR12, CPU only) is the true distance to the nearest cell border: valleys along the borders
  with straight, even flanks, like pyramids on each cell (Edge, F2 - F1, bends its flanks).
  Jitter 0 gives a grid.
- **Warp**: bends the pattern by up to this many metres. 0 is off.
- **Amplitude**, **Base**: the largest possible height of the noise (the real height difference
  is usually smaller), and the height of the lowest point. The result lies between Base and Base + Amplitude.

How it is computed (the reference for the GPU kernel): the world position of each pixel centre
in fixed point (`terrane_core::noise`), optionally warped (`noise::warp`, 4 gradient octaves at
the same period), then the fractal sum `noise::fbm` (about -1..1) mapped to `u = 0.5 n + 0.5`, or
the cellular distance `noise::cellular` (F1, 0.625 F2 or F2 - F1, each at most 1); the height is
`base + amplitude * u`. Details in the module docs of `crates/packs/terrane-pack-basic/src/noise.rs`.

The kinds of HR12 (module docs of `terrane_core::noise::damped`, `noise::exponential` and
`noise::cellular`):

- **Damped ridged** and **Damped turbulence** (`noise::damped`; de Carpentier and Bidarra 2009,
  "Interactive GPU-based procedural heightfield brushes", and de Carpentier's article on its
  procedural extensions; the ridge weight of Musgrave's ridged multifractal, 1994). Each position
  keeps the slope `D` of the octaves so far (the sum of `amplitude x 2 r dn`, `r = 1 - |n|`, for
  the ridge, `amplitude x 2 dn` for the billow; per lattice unit of each octave, without the sign
  of `n`, so that `D` has no jumps). An octave's term is divided by `1 + 0.25 D . D`. Damped
  ridged adds `r^2` times a weight that follows the ridges so far (`w = min(1, 2 r^2 w)`), and
  maps the sum to -1..1. Damped turbulence adds the billow `2 |n| - 1` and evaluates each octave
  at the position moved by `0.03 D` periods. Same octave keys, offsets and amplitudes as the fBm.
- **Exponential** (`noise::exponential`; after Parberry 2015, "Modeling real-world terrain with
  exponentially distributed noise", JCGT 4(2)): gradient noise in which each lattice corner's
  gradient has its direction from the hash, as in Gradient, and a size from a hashed table of
  the 256 quantiles of the exponential distribution with mean 1. Summed as fBm, then
  `x / sqrt(1 + x^2)` keeps the result inside -1..1 without flat tops. One octave's slopes have a
  coefficient of variation of 0.69 (plain gradient noise: 0.40; a pure exponential: 1), with the
  histogram falling from its first bins and a long tail.
- **Exact edge** (`noise::cellular::edge_distance2`; the idea of Inigo Quilez's article on
  Voronoi edge distances): after the nearest point `m` is found, the least distance to the
  bisectors of `m` and every other point, `(|r|^2 - |m|^2) / (2 |r - m|)`. The 5 x 5 cells around
  the pixel are enough unless a farther point could still be nearer (then more rings are
  searched), so the result is exact: 0 on a border, changing by at most one lattice unit per
  lattice unit. `u = min(1.5 d, 1)`.

**Dendritic** (HL8; module docs of `crates/packs/terrane-pack-basic/src/dendritic.rs`). After
Gaillard, Benes, Guerin, Galin, Rohmer and Cani 2019, "Dendry: a procedural model for dendritic
patterns" (ACM I3D): a local, multi-resolution construction, so no global solve and every pixel
is computed on its own. Our design on the paper's idea:

- Levels `k = 0 .. min(octaves, 6) - 1` with cells of `period / 2^k`, exactly nested. Each cell
  holds one hashed point (jitter 0.9).
- The height of a point is the "terrain so far": `0.35 c + 0.65 (1 - sum_{j<k} w_j p(d_j))`,
  with `c` a smooth control function (gradient fBm of 16 periods, 2 octaves, in 0..1), `d_j`
  the distance to the nearest link of level `j` (in cells of that level), `p(t) = (1 - min(t /
  0.5, 1))^2` a V-shaped valley half a cell wide, and level weights `w_j` falling by
  `roughness^1.5` per level (normalised).
- Links: a point of level 1 or finer within one cell of a coarser link links straight to its
  nearest point (the paper's attachment: tributaries join the stem along its length); any
  other point links to its lowest lower neighbour of 8 (steepest descent). Points near a
  coarser valley lie low, so their chains run into it. Each link is a cubic Hermite curve that
  leaves along its chord and arrives along the outflow of its end point (rivers bend smoothly
  through the points, tributaries join along the stem), at most 0.25 cells from its chord,
  drawn as 3 segments.
- Output: `u` = the terrain so far of all levels at the pixel (valleys), or `1 - u` (Ridges).

Only links that start in the 5 x 5 cells around a pixel's cell can come within half a cell of
it (a link reaches at most 1.25 cells from its start), so the clamped distance is exact: the
result is continuous across cell borders, and tiles equal the whole bit for bit. Caches of
heights, links and per-cell link lists are kept per band of rows; they change no bits.
The finer levels form tributaries: in the test
`dendritic::tests::finer_chains_end_on_the_coarser_network` all 1600 chains of links that start
at level-2 points end on a coarser link. Where the control function has a pit, the level-0
links of its basin meet in a star (visible in the renders of `tests/fixtures/m3/HL8.terrane`
with a period of 1500 m).

**Gabor**, **Phasor** and **Wavelet** (HL22; module docs of `terrane_core::noise::gabor`,
`noise::phasor`, `noise::wavelet`). All three use the octave keys, offsets, frequencies and
amplitudes of the fBm plan (Octaves, Lacunarity, Roughness) and are normalised by the sum of
the amplitudes; the Basis is not used, Octave Fade is not offered.

- **Gabor** (Lagae, Lefebvre, Drettakis and Dutré 2009, "Procedural noise using sparse Gabor
  convolution", SIGGRAPH): each octave sums kernels `w bell(d) cos(2 pi F d . k)` at hashed
  impulses: 3 impulses per lattice cell with weights in -1..1, cells as wide as the bell
  radius `R = Period / Bandwidth`, the 3 x 3 cells around the pixel. The bell is
  `(1 - (d / R)^2)^3` (close to the paper's Gaussian, but it reaches 0 smoothly at `R`, so no
  step from cutting the kernel). Each impulse picks its wave direction from a table of 256,
  spread over `180 (1 - Anisotropy)` degrees around the normal of the Direction. An octave has
  a deviation of about 1 (gain `sqrt(42 / (3 pi))` from the kernel's variance); the normalised
  sum `s` gives `n = x / sqrt(1 + x^2)` with `x = 0.4 s`, inside -1..1 without flat tops.
- **Phasor** (Tricard, Efremov, Zanni, Neyret, Martínez and Lefebvre 2019, "Procedural phasor
  noise", SIGGRAPH): the same kernels as complex waves, summed to `G`; the octave's value is
  `sin(arg G) = Im G / |G|`, a sine of the phase with full contrast. At the rare points where
  `G` is 0 the phase is undefined (the paper's singular points, where stripes end or fork).
- **Wavelet** (Cook and DeRose 2005, "Wavelet noise", SIGGRAPH): a 128 x 128 tile of hashed
  coefficients `R`, minus its coarse part (down-sampled with the paper's 32 B-spline analysis
  coefficients and up-sampled with `1/4, 3/4, 3/4, 1/4`, along x then y), plus itself shifted by
  65 cells (evens out the variance), scaled to unit RMS; the octave value is its quadratic
  B-spline, on cells of half the octave's period. The tile is built once per settings (about
  1 ms) and repeats every 64 octave periods. Normalised and limited like Gabor.

Band limits (tests in `terrane_core::noise`): one anisotropic Gabor octave has more than 90% of
its power within `0.75 F` of `+-F` across the crests; one isotropic octave more than 90% in the
ring `|f| = F +- 0.75 F`, evenly over directions; one Phasor octave more than 75% within
`0.5 F` of `+-F`; one Wavelet octave has 0.1% of its power below 1/8 cycle per cell (value
noise on the same cells: 3.5%).

These options have no GPU kernel: with Auto or GPU preferred the node runs them on the CPU (the
inspector shows "the GPU kernel does not support these settings"), with the same result.

**Octave Fade** (HR7; `terrane_core::noise::fbm`, `FbmPlan::faded`). The clamping method of
Norton, Rockwood and Skolmoski 1982 ("Clamping: a method of antialiased textured surfaces by
bandwidth limiting in object space", SIGGRAPH), as described for fractal sums in the
antialiasing section of Lagae et al. 2010 (procedural noise survey) and by Musgrave in Ebert et
al. 2003: a term whose frequency is too high for the pixels is replaced by its average value,
with a smooth transition. For each octave the period in pixels `P` of the request is computed
in integers (`2^80 / (frequency x pixel size)` in Q16.16), and the octave gets the weight
`w = smoothstep(1, 2, P)`: 1 from 2 pixels (the Nyquist period), falling to 0 at 1 pixel. The
octave's amplitude is multiplied by `w` and the rest `(1 - w)` of its term is replaced by the
term's mean (0 for fBm and Exponential; measured constants for the folded Ridged and Billow
terms: -0.106, 0.189, -0.286 for value, gradient, simplex ridges, -0.242, -0.502, -0.068 for
billows); an octave with `w = 0` is not evaluated. The normalisation stays that of the full sum.
The weights depend only on the pixel size of the request, so all tiles of a request agree bit
for bit. Not offered for Cellular (one octave) and the damped kinds: their terms are weighted
by the octaves before them, so a faded octave has no fixed mean to fade toward, and fading them
toward 0 made coarse results worse (below). The GPU kernel receives the faded amplitudes and
the mean as f32 bits from the host and gives the CPU result within its tolerance.

Measured effect (`noise::tests::octave_fade_brings_coarse_results_closer_to_the_filtered_fine_result`,
16 octaves, period 2000 m, roughness 0.5): RMS difference between a 128 px request of 32 m
pixels and the 4 x 4 box-filtered 512 px request of 8 m pixels, in units of the amplitude:

| Kind | Fade off | Fade on |
|---|---:|---:|
| fBm | 0.00110 | 0.00086 |
| Ridged | 0.00339 | 0.00288 |
| Billow | 0.00214 | 0.00174 |
| Exponential | 0.00148 | 0.00116 |
| Damped ridged (fade toward 0, not offered) | 0.00199 | 0.00386 |
| Damped turbulence (fade toward 0, not offered) | 0.00121 | 0.00226 |

With rougher sums the gain is larger (roughness 0.85: fBm 0.0159 to 0.0066, Ridged 0.0288 to
0.0136). Limits: the fade edges are fixed (1 and 2 pixels; wider edges, 2 and 4 pixels, removed
visible detail and made fBm of roughness 0.5 worse than no fade); the warp noise is not faded
(4 octaves at the base period, rarely below 2 pixels); octaves between 1 and 2 pixels still
alias a little.

**Cost.** The defaults (fBm, gradient, 8 octaves) take about 54 ns per pixel in release builds.
The cost grows with the octave count and with Warp, and depends on the basis:

| Setting | Release | Test build |
|---|---:|---:|
| defaults (gradient, 8 octaves) | 54 | 179 |
| 6 octaves | 38 | 127 |
| 16 octaves | **188** | 430 |
| value basis, 8 octaves | 40 | 42 |
| simplex basis, 8 octaves | 87 | 310 |
| ridged or billow, 8 octaves | 54 | 179 |
| cellular, period 4000 m | 45 | 41 |
| cellular, period 200 m | 86 | 82 |
| fBm with Warp | **124** | 366 |
| cellular with Warp | 100 | 223 |

The kinds of HR12, 8 octaves, period 4000 m, no warp (release and test build; release measured on
a quiet machine, `cargo test --release -p terrane-pack-basic --lib noise::tests::new_kinds_speed
-- --ignored --nocapture`; under load from other builds the figures rose by up to 1.6x):

| Setting | Release | Test build |
|---|---:|---:|
| Damped ridged, gradient | 59 | 68 |
| Damped ridged, value | 50 | 51 |
| Damped ridged, simplex | 90 | 116 |
| Damped turbulence, gradient | 98 | 101 |
| Damped turbulence, value | 73 | 78 |
| Damped turbulence, simplex | **215** | 206 |
| Exponential | 48 | 44 |
| Cellular, Exact edge, period 4000 m | 94 | 96 |

Kind Dendritic (HL8), defaults (6 levels, period 4000 m, 16 m pixels), release, one thread, under
load from other builds: **416** ns per pixel (about 250 for the distances at each pixel, the
rest for building the network near each band of rows). The cost grows with the number of
levels and when the finest cells shrink toward the pixel size (small Period at coarse pixels).
The node's conformance bound for this kind is 10 times the guideline (1000 ns release, 2500 ns
test build).

Kinds Gabor, Phasor and Wavelet (HL22), defaults (8 octaves, period 4000 m, 16 m pixels), release,
one thread, under load from other builds (`noise::tests::new_kinds_speed`): Gabor **495**,
Phasor **482**, Wavelet 74 ns per pixel. Gabor and Phasor evaluate 27 kernel slots per octave
and pixel (the 3 x 3 cells of 3 impulses, in a branch-free loop that the compiler vectorises),
so their cost grows with the octave count (about 60 ns per octave) and the conformance bound of
these two kinds is 10 times the guideline (1000 ns release, 2500 ns test build). Fewer octaves
are cheaper: stripes rarely need more than 2 or 3.

Octave Fade, fBm gradient, period 4000 m, 256 x 256 px, release, one thread, ns per pixel
(`cargo test --release -p terrane-pack-basic --lib noise::tests::octave_fade_speed -- --ignored
--nocapture`; measured while another agent was building, so the figures vary by about 1.4x; the
check `octave_fade_makes_coarse_requests_at_least_twice_as_fast` asserts at least 2x for 16
octaves on 64 m pixels and measured 182 against 30 ns):

| Setting | Fade off | Fade on |
|---|---:|---:|
| 8 octaves, 4 m pixels (no octave below 2 px) | 67 | 67 |
| 8 octaves, 16 m pixels | 45 | 44 |
| 8 octaves, 64 m pixels | 61 | 43 |
| 8 octaves, 256 m pixels | 99 | 32 |
| 16 octaves, 4 m pixels | 169 | 68 |
| 16 octaves, 16 m pixels | 160 | 44 |
| 16 octaves, 64 m pixels | 190 | 61 |
| 16 octaves, 256 m pixels | 193 | 41 |

Kinds Dendritic, Gabor and Phasor are always above the guideline (see above). So more than about 12 gradient octaves (without Octave Fade, or at fine pixels), simplex sums at
small pixel sizes, any Warp, and Damped
turbulence with the simplex basis go above the 100 ns guideline; Damped turbulence with the
gradient basis is at the guideline. The test build is about 3x slower for the gradient and simplex bases,
because terrane-core keeps overflow checks there; the node's conformance bound is 250 ns in test
builds and 100 ns in release builds.

<!-- guide-tips -->
Tips:

- Use Noise to start a terrain, or add it to a Landform for hills.
- Change Seed to get a different pattern with the same settings.
- Period sets the size of the largest hills.
- Amplitude sets the largest possible height of the hills.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node adds many layers of soft random waves. The first layer makes the large hills. Each next layer is smaller and weaker, and adds detail. The pattern is fixed to places in the world, so it does not move when you change the resolution.
effect seed: Gives another version of the same kind of shape. A higher value is not better.
effect kind: Changes the kind of ground. Ridged gives sharp crests, fBm gives rolling hills, and Billow gives round hills with sharp valleys. Cellular gives cells, Dendritic gives branching valleys, and Gabor and Phasor give stripes.
effect basis: Only when Kind is fBm, Ridged, Billow, Damped ridged or Damped turbulence. Value gives more square shapes. Simplex gives smaller and steeper hills than Gradient with the same Period.
effect period: A higher value makes wider hills, fewer of them, and gentler slopes. A lower value makes many small, steep hills.
effect octaves: Only when Kind is not Cellular. A low value gives smooth ground. More layers add smaller detail and take more time. Above 8 you see almost no change. Dendritic uses at most 6.
effect lacunarity: Only when Kind is not Cellular or Dendritic. A higher value makes each layer much smaller than the one before, so the ground becomes rougher. A low value gives softer ground.
effect roughness: Only when Kind is not Cellular. A low value gives smooth hills. A high value gives many small, steep bumps. With 0 only the largest shapes stay.
effect ridges: Only when Kind is Dendritic. Turns the shape upside down: the branching valleys become branching ridges.
effect direction: Only when Kind is Gabor or Phasor. Turns the stripes. With 0 they run north to south, with 90 they run east to west.
effect anisotropy: Only when Kind is Gabor or Phasor. With 1 the stripes are almost parallel. With 0 they turn every way.
effect bandwidth: Only when Kind is Gabor or Phasor. A low value gives long, regular stripes. A high value gives short, broken pieces.
effect octave_fade: Only when Kind is fBm, Ridged, Billow or Exponential. On removes the smallest bumps from small previews and far views. The full-size result stays almost the same.
effect cell_value: Only when Kind is Cellular. Nearest makes a low point in each cell. Second nearest makes broad, low hills with folds. Edge and Exact edge make high cells with valleys along their borders. The sides are straighter with Exact edge.
effect jitter: Only when Kind is Cellular. With 0 the cells are equal squares. A higher value makes the cells less regular.
effect warp: Bends the pattern. A higher value makes curved, twisted crests. The heights stay about the same. Warp takes more time.
effect amplitude: A higher value makes higher hills and steeper slopes. The real hills use only a part of it: 900 m gave hills with a height difference of about 680 m.
effect base: Moves all of the ground up or down. The shapes do not change.
port height: The hills, in metres. This is the ground for the next nodes.
when: Use it as the first node of most terrains. Use it for hills, foothills or a sea floor. Use it as the Base of a Landform, or as a source of small detail.
not: Do not use it for one mountain at a place that you choose. Landform does that. Do not use it when you have a height picture. Import reads the picture.
similar landform.landform: Makes one large shape at one place.
similar form3d.sphere_noise: Makes noise for a planet map. Its left and right edges join.
similar basic.constant: Gives flat ground without hills.
look: Hills of many sizes cover all of the map.
try kind: billow
try period: 2000
try roughness: 0.7
<!-- /guide-page -->

## Constant

<!-- example: basic.constant -->
![Constant example](examples/basic.constant.png)

*Example (`assets/examples/basic.constant.terrane`): A flat 450 m level; Field Math (Max) lifts every lower place to it.*
<!-- /example -->

Gives the same value everywhere: a flat height (metres) and a flat mask (0 to 1). Use it as a
base or as a value for Field Math.

<!-- guide-tips -->
Tips:

- Use Height as a flat base for Layer Stack or Mask Blend.
- Connect Mask to a mask input to apply a node with the same strength everywhere.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node gives the same height and the same mask value at each point. It has no shapes.
effect height: A higher value moves the flat ground up. In a Field Math node with Max, it fills the valleys up to this height.
effect mask: Changes only the Mask output. 1 is white everywhere, 0 is black everywhere, and 0.3 is dark gray.
port height: Flat ground at one height, in metres.
port mask: A mask with one value everywhere.
when: Use it as a sea level or a floor in Field Math. Use its mask to give a node the same strength everywhere.
not: Do not use it for a slope. Plane does that. Do not use it to make only one area flat. Flatten Area does that.
similar landform.plane: Interchangeable for flat ground. It can also tilt the ground.
similar basic.clamp: Limits the height in one node, without Field Math.
look: Flat ground without shapes. In the next node you see where it fills the valleys.
try height: 700
<!-- /guide-page -->

## Field Math

<!-- example: basic.field_math -->
![Field Math example](examples/basic.field_math.png)

*Example (`assets/examples/basic.field_math.terrane`): Smooth Max of two noises: the higher one wins, with a rounded seam.*
<!-- /example -->

Combines two fields point by point: Add, Subtract, Multiply, Max, Min, Smooth Max, Smooth Min,
Average or Difference (the size of A minus B). B accepts a height, a mask or a scalar; without B
the node uses B Value. Smooth Max and Smooth Min round the seam where A and B meet; Smoothness is
the width of that seam in metres (`ops::smooth`). The result can be painted in with the mask.

<!-- guide-tips -->
Tips:

- Use Field Math to combine exactly two inputs, and Layer Stack to combine more.
- Connect the main shape to A and the detail to B.
- Use Add to put hills on a landform, or Max to keep the higher height.
- When B has no wire, the node uses B Value.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node takes the height of A and the value of B at each point. The operation makes one new height from the two values.
effect operation: Add puts B on top of A, and Subtract cuts B out of A. Max keeps the higher one, and Min keeps the lower one. The Smooth types make a round seam. Average gives the middle of the two. Difference gives the distance between them. Multiply is for small values of B, such as a mask.
effect b_value: The value for B when B has no wire. With Add, 500 lifts all of the ground by 500 m. With Multiply, 0.5 makes the ground half as high. With a wire on B it changes nothing.
effect smoothness: Only when Operation is Smooth Max or Smooth Min. A higher value makes the seam wider and rounder. With Smooth Max it also lifts the ground near the seam. 0 gives a sharp seam.
port a: The main ground.
port b: The second height, a mask or numbers. A mask adds 1 m at most with Add, so use it with Multiply.
port fx.mask: The operation works only where the mask is white. Black areas show A.
port height: The combined ground.
when: Use it to put hills on a landform with Add. Use it to put a mountain on a plain with Smooth Max.
not: Do not use Multiply with two heights. The result is then thousands of times too high. Do not use it for more than two heights.
similar compose.layer_stack: Combines many heights in one node.
similar basic.mask_blend: A mask decides which height shows.
similar basic.clamp: Keeps the ground between two fixed levels.
look: The low ground becomes flat at 20 m. The seam to the hills is round.
try operation: min
try smoothness: 400
<!-- /guide-page -->

## Mask Blend

<!-- example: basic.mask_blend -->
![Mask Blend example](examples/basic.mask_blend.png)

*Example (`assets/examples/basic.mask_blend.terrane`): Ridges where the mask is white, rolling hills where it is black.*
<!-- /example -->

Mixes two heights with a mask: A where the mask is 0, B where it is 1, a smooth mix in between.
Strength scales the mask; Invert Mask swaps the parts.

<!-- guide-tips -->
Tips:

- Connect two heights to A and B, and a mask to Mask.
- Use the Mask output of Landform or a Paint Mask as the mask.
- Black areas of the mask show A, and white areas show B.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node shows A where the mask is black and B where the mask is white. Gray areas show a mix of the two heights.
effect strength: A lower value shows less of B. At 0 you see only A. At 0.3 B shows only weakly.
effect invert: On swaps the two areas. B then shows where the mask is black.
port a: The ground in the black areas of the mask.
port b: The ground in the white areas of the mask.
port mask: Decides where B shows. A soft edge makes a soft change from A to B.
port height: The mixed ground.
when: Use it to put another kind of ground in one area. Use it with a soft mask and with two heights that are almost equally high.
not: Do not use it with a hard mask when A and B have different heights. You then see a wall at the edge.
similar compose.gradient_blend: Joins the two heights without a wall at the edge.
similar compose.layer_stack: Combines more than two heights, each with its own mask.
similar basic.field_math: Combines two heights without a mask.
look: You see the soft ground in the black areas and the valleys in the white areas.
try strength: 0.3
try invert: true
<!-- /guide-page -->

## Combine Masks

<!-- example: basic.combine_masks -->
![Combine Masks example](examples/basic.combine_masks.png)

*Example (`assets/examples/basic.combine_masks.terrane`): Joins the steep ground and the high ground into one mask.*
<!-- /example -->

Joins two or more masks into one. Each wire on Masks is one mask, and there is always room for one
more. Operation says how: Union keeps all areas (the larger value), Overlap keeps only the areas
that all masks have (the smaller value), Subtract removes the other masks from the first one
(`min(a, 1 - b)`, so soft edges stay soft), and Average takes the mean value. An empty slot does
not count. The app adds this node when you drop a second wire on an input that takes one mask.

<!-- guide-tips -->
Tips:

- Drop a second mask on a mask input: Terrane adds this node and connects both masks.
- Use Overlap to limit a mask, for example steep ground only above the snow line.
- Use Subtract to keep an area free: the first wire is the mask, and each other wire is cut out.
- With Subtract the order of the wires is important, and with the other operations it is not.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node compares the masks at each point and makes one mask. Operation sets which value stays.
effect operation: Union keeps all areas. Overlap keeps only the ground that is white in every mask. Subtract takes the other masks away from the first one. Average gives the mean value, so ground that is white in one of two masks becomes gray.
port masks: The masks. Connect two or more. With Subtract, the first mask is the one that stays.
port mask: The one mask that the node makes.
when: Use it to select ground by two rules, for example steep ground that is also high. Use it to put two selections into one Mask input.
not: Do not use it to combine heights. Use Layer Stack for that.
similar basic.mask_morphology: Makes one mask wider or narrower.
similar life.mask_collector: Puts many masks in one wire and keeps each one separate.
look: Only the steep ground at middle height is white.
try operation: union
<!-- /guide-page -->

## Remap

<!-- example: basic.remap -->
![Remap example](examples/basic.remap.png)

*Example (`assets/examples/basic.remap.terrane`): Bends the heights with a curve: low ground flattens, peaks stay sharp.*
<!-- /example -->

Moves the heights from Input Low..Input High to Output Low..Output High, through a curve. With
Clamp on, the result stays between Output Low and Output High; with Clamp off, heights outside
the input range continue along the straight line through the curve's ends.

<!-- guide-tips -->
Tips:

- Use it to set the lowest and the highest height of a terrain.
- Set Input Low and Input High to the range that you have.
- Set Output Low and Output High to the range that you want.
- Use Curve to change how the heights between the two ends move.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node reads where a height lies between Input Low and Input High. It puts the height at the same place between Output Low and Output High. The curve can change this place.
effect in_min: This height becomes Output Low. A higher value makes the ground lower. With Clamp on, all ground below this height becomes flat.
effect in_max: This height becomes Output High. A lower value makes the ground higher and steeper. With Clamp on, all ground above this height becomes flat.
effect out_min: The new height of the low end. A higher value lifts the low ground most and makes the slopes gentler. A value above Output High turns the ground upside down.
effect out_max: The new height of the high end. A higher value makes the tops higher and the slopes steeper.
effect curve: Shapes the heights between the two ends. A curve below the straight line makes the middle ground lower. A curve above it makes the middle ground higher.
effect clamp: On cuts the result at Output Low and Output High. Off lets heights outside the input range go past these limits. It changes nothing when all heights are in the input range.
port height: The ground with the heights to change.
port fx.mask: The heights change only where the mask is white. Black areas keep their heights.
port height: The ground with the new heights.
when: Use it to set the lowest and the highest height of a terrain. Use it to make low ground flatter with Curve.
not: Do not use it only to cut off tops. Clamp is easier. Do not use it to make only one area higher without a mask.
similar basic.clamp: Cuts the heights outside a range and keeps the other ground.
similar compose.placement: Multiplies and lifts the heights with Z scale and Z offset.
look: The valleys become lower and their sides become gentler, but the pattern stays the same.
try out_max: 1200
try in_max: 800
try out_min: 400
<!-- /guide-page -->

## Clamp

<!-- example: basic.clamp -->
![Clamp example](examples/basic.clamp.png)

*Example (`assets/examples/basic.clamp.terrane`): Cuts the hills off at 700 m and fills the lows up to 300 m, with soft edges.*
<!-- /example -->

Keeps heights between Low and High. Smoothness rounds the edges of the cut (0 is sharp). Use it
to cut flat tops or to fill deep holes.

<!-- guide-tips -->
Tips:

- Decrease High to cut the peaks into flat tops.
- Increase Low to fill deep holes.
- Increase Smoothness to make the edges of the cut round.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node lifts all ground below Low to Low. It cuts all ground above High down to High. The ground between the two stays the same.
effect low: A higher value fills more of the low ground and makes it flat. A value below the lowest ground changes nothing.
effect high: A lower value cuts more of the tops and makes them flat. A value above the highest ground changes nothing. When High is lower than Low, the node swaps the two.
effect smoothness: A higher value makes the edges of the cut round. The ground near Low rises and the ground near High becomes lower. 0 gives a sharp edge.
port height: The ground to cut.
port fx.mask: The node cuts and fills only where the mask is white.
port height: The ground between Low and High.
when: Use it to make flat tops, such as a table mountain. Use it to fill deep holes.
not: Do not use it to fit all heights into a range. Remap keeps the shapes. Do not use it for steps on a slope.
similar basic.remap: Moves all heights into a new range and keeps the shapes.
similar surface.step_terraces: Cuts the slopes into many flat steps.
look: The highest tops are flat at 900 m.
try high: 400
try low: 200
try smoothness: 300
<!-- /guide-page -->

## Invert

<!-- example: basic.invert -->
![Invert example](examples/basic.invert.png)

*Example (`assets/examples/basic.invert.terrane`): Turns ridges into valleys around the middle of the world range.*
<!-- /example -->

Turns heights upside down. Around World height range swaps the lowest and highest height of the
world; Around Pivot height mirrors the heights at the pivot.

<!-- guide-tips -->
Tips:

- Use it to make a valley from a ridge, or a basin from a peak.
- Around sets the height that does not change.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node mirrors each height at one level. Ground above the level goes below it, and ground below goes above it. The slopes stay equally steep.
effect around: World height range uses the middle of the world heights as the mirror level. Pivot height uses the level that you set in Pivot.
effect pivot: Only when Around is Pivot height. A higher value moves the whole result up. 100 m more lifts all of the ground by 200 m. The shape stays the same.
port height: The ground to turn upside down.
port fx.mask: Only the white areas turn upside down. Black areas keep their heights. A hard mask edge makes a step.
port height: The ground upside down.
when: Use it to make valleys from the ridges of Noise. Use it to make a basin from a mountain.
not: Do not use it to swap the black and white areas of a mask. Use the Invert setting of the mask node.
similar basic.remap: Also turns the ground upside down when Output Low is higher than Output High. It can also change the height range.
similar compose.placement: A negative Z scale also turns the ground upside down.
look: The sharp ridges are now sharp valleys.
try pivot: 1000
<!-- /guide-page -->

## Band Select

<!-- example: basic.band_select -->
![Band Select example](examples/basic.band_select.png)

*Example (`assets/examples/basic.band_select.terrane`): Selects the heights between 750 m and 900 m.*
<!-- /example -->

Makes a mask of the places whose height (metres) or slope (degrees) lies between Low and High:
1 inside the band, 0 outside, with a soft edge Falloff wide. Invert selects everything outside.
By slope it reads one pixel around each pixel (Horn gradient).

<!-- guide-tips -->
Tips:

- Use it to select ground by height, for example the beaches or the peaks.
- Set Select By to Slope to select steep or flat ground.
- Connect the mask to Mask Blend, or to the Area input of an erosion node.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node reads the height or the slope of each point. A point between the low and high limit becomes white. Other points become black, with a soft edge between them.
effect by: Height selects the ground by metres. Slope selects it by steepness and uses the slope settings.
effect low: Only when Select By is Height. A higher value removes the low ground from the selection.
effect high: Only when Select By is Height. A higher value adds higher ground to the selection. When it is lower than Low, the node swaps the two.
effect falloff: Only when Select By is Height. A higher value makes a wider soft edge outside the band. 0 gives a hard edge.
effect low_slope: Only when Select By is Slope. A higher value removes the gentle ground from the selection.
effect high_slope: Only when Select By is Slope. A lower value removes the steep ground from the selection. When it is above the steepest slope, it changes nothing.
effect slope_falloff: Only when Select By is Slope. A higher value adds more gray ground around the band. 0 gives a hard edge.
effect invert: On makes the band black and all other ground white.
port height: The ground that the node measures.
port mask: White where the ground is in the band.
when: Use it to select a beach, a tree line or the peaks. Use Slope to select the flat ground for fields and towns.
not: Do not use it for an area that you want to draw. Paint Mask does that. Do not use it for a slow change from black to white over the full height. Convert does that.
similar datamaps.slope: Makes a soft mask that becomes brighter on steeper ground.
similar basic.convert: Makes a gray mask from all heights.
similar datamaps.feature_select: Selects valleys, bumps and other shapes.
look: The ground between 300 m and 900 m is white.
try by: slope
try low: 100
try falloff: 300
<!-- /guide-page -->

## Convert

<!-- example: basic.convert -->
![Convert example](examples/basic.convert.png)

*Example (`assets/examples/basic.convert.terrane`): Turns height into a mask: 0 at the bottom of the world range, 1 at the top.*
<!-- /example -->

Turns one kind of field into another: height, mask, scalar or colour. The graph adds it for you
when you connect two kinds that do not fit. A mask becomes a height across the world height range
(or a custom range); a height becomes a mask the same way; a colour becomes its brightness; a
height or mask becomes a grey colour. When several inputs are connected the first of height,
mask, scalar, colour is used. Without an input every output is zero and the node says so.

<!-- guide-tips -->
Tips:

- Usually you do not add this node.
- The graph adds it when you connect two kinds of data that do not fit.
- Low and High set which heights become 0 and 1 in a mask.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node reads the first input that has a wire. The order is Height, Mask, Scalar, Color. It gives this data as each of the four output kinds.
effect range: World height range uses the lowest and highest height of the world as black and white. Custom uses Low and High. A smaller range gives a mask with more contrast.
effect low: Only when Height Range is Custom. This height becomes black. A higher value makes the mask darker, and all ground below it is black.
effect high: Only when Height Range is Custom. This height becomes white. A lower value makes the mask brighter, and all ground above it is white.
port height: A height to change into a mask, a number or a gray color.
port mask: A mask to change into a height, a number or a gray color. The node uses it only when Height has no wire.
port scalar: Numbers to change. 1 becomes 1 m in the Height output. In the Mask output, all values of 1 or more are white.
port color: A color to change. The node uses only its brightness. It needs that the other three inputs have no wire.
port height: The data as a height. White of a mask becomes the high end of the range. A height input stays the same.
port mask: The data as a mask. Low ground is dark and high ground is bright.
port scalar: The data as numbers. A height gives its metres, and a mask gives 0 to 1.
port color: The data as a gray color.
when: The graph adds it when you connect two kinds that do not fit. Add it yourself to make a soft mask from a height.
not: Do not connect two inputs, because it uses only the first one. Do not use it to select a band of heights. Band Select does that.
similar basic.band_select: Makes a mask of the heights between two limits.
similar datamaps.slope: Makes a mask of the steep ground.
look: The high ground is bright and the low ground is dark in the Mask output.
try high: 600
try low: 400
<!-- /guide-page -->

## Blur

<!-- example: basic.blur -->
![Blur example](examples/basic.blur.png)

*Example (`assets/examples/basic.blur.terrane`): Softens sharp ridges with a 120 m radius.*
<!-- /example -->

Smooths the heights with a Gaussian blur. Radius is the standard deviation in metres; the blur
reaches about three times as far. Small radii remove noise; large radii keep only the broad
shapes. The cost grows with the radius (about 10 ns per pixel at a radius of 6 pixels, 57 ns at
48 pixels). When the reach is more than 512 pixels the program blurs a coarser copy and scales it
up, and says so. The result can be painted in with the mask.

<!-- guide-tips -->
Tips:

- Use a small radius to remove noise and small steps, for example after Import.
- Use a large radius to keep only the large shapes.
- A large radius makes the node slower.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node gives each point the average height of the ground around it. Near ground counts more than ground that is far away.
effect radius: A larger radius removes larger shapes. The tops become lower and the slopes become gentler. A radius of 0 changes nothing. A large radius also takes more time.
port height: The ground that you want to make smooth.
port fx.mask: The ground becomes smooth only where the mask is white. Black areas keep their shape.
port height: The smooth ground.
when: Use it after Import, to remove noise and small steps. Use it to make a soft copy of the ground for a mix.
not: Do not use it to remove only small bumps on flat ground. Deposit Smooth keeps the steep rock. Do not use it to change one size of detail only. Frequency Bands does that. Do not use it last on a finished mountain. It makes all tops lower.
similar surface.deposit_smooth: Makes only the gentle ground smooth.
similar basic.frequency_bands: Changes each size of detail alone.
look: The ridges become round and the highest top becomes lower.
try radius: 1000
<!-- /guide-page -->

## Frequency Bands

<!-- example: basic.frequency_bands -->
![Frequency Bands example](examples/basic.frequency_bands.png)

*Example (`assets/examples/basic.frequency_bands.terrane`): Turns the broad shapes down and the fine detail up.*
<!-- /example -->

A band equalizer for heights. The node splits the height into up to 8 bands of detail, from fine
to coarse, and gives each band its own weight: boost the big shapes, soften the middle detail or
sharpen the fine detail in one node. The label and type id are proposed in `docs/names.md`
(2026-12-20) and wait for the user's approval.

**Method.** A Laplacian pyramid (Burt and Adelson 1983, "The Laplacian Pyramid as a Compact Image
Code") that is not decimated and whose scales are fixed in world metres, so a band looks the same
in every tile and at every preview resolution. With the Gaussian low-pass `LP_k` of standard
deviation `sigma_k = Finest Scale x 2^k` metres and `LP_-1` = the input:

```text
band_k = LP_(k-1) - LP_k              band 1 (k = 0) holds the detail finer than Finest Scale
rest   = LP_(n-1)                     the broad shape coarser than the last band; never changed
out    = in + mask x sum((w_k - 1) x band_k)
```

With every weight at 1 the output has exactly the input's bits. A low-pass is only computed when
a band next to it has a weight other than 1, so unchanged bands cost nothing.

| Parameter | Id | Range | Meaning |
|---|---|---|---|
| Finest Scale | `base_scale` | 1 to 5,000 m (default 50) | the scale between band 1 and band 2; each further band is twice as coarse |
| Bands | `bands` | 1 to 8 (default 6) | how many bands; what is coarser than the last band stays as it is |
| Band 1 ... Band 8 | `band_1` ... `band_8` | 0 to 3 (default 1) | weight of the band: 0 removes it, 1 keeps it, above 1 boosts it |

Inputs: **Height**, **Mask** (optional; fades the change in, 1 where there is no mask).
Outputs: **Height**, **Removed** (a Scalar in metres: input minus result; negative where the
node added height).

Examples (the goldens, Finest Scale 128 m on the default world): big shapes `1, 1, 1, 1.3, 1.8,
2.2`; soft middle `1, 1, 0.3, 0.2, 0.4, 1`; sharp detail `2.6, 2.0, 1.4, 1, 1, 1`.

**Tiles and resolution (Pull).** A low-pass of up to 48 pixels at the request's pixel size is the
exact Gaussian (it reads 3 sigma around the request). A coarser one reads a world-aligned coarse
level of the input, blurs it there by 24 to 48 coarse pixels and scales it up with Catmull-Rom, as
the volume rule of the surface nodes does (plan 3.6). Tiles equal the whole: at 4,096 px in
2,048 px tiles the result was bit-equal in the test.

**Cost.** CPU only (no GPU kernel in M2.5). The cost grows with the number of changed bands and
with the size of the exact low-passes: one thread on 1024 x 1024 pixels of 16 m (test build, packs at opt-level 3) took 11 ns per pixel with only band 1 changed, 92 ns with six bands from 16 m changed (all exact), 100 ns with six bands from 50 m (two from coarse levels) and 112 ns with eight bands. The worst case is a band whose low-pass is just under 48 pixels (about 57 ns for that band alone, as for Blur). Memory: one field per computed low-pass plus the
input grown by the largest exact halo (up to 144 px on each side).

**Limits.** The bands of a Gaussian pyramid overlap with their neighbours: a weight on one band
also changes the next finer and the next coarser band a little (in the spectral test a weight of 2
on one band changes the power two bands away by less than 20 %). Weights far above 1 on the
finest band make pixel noise sharper too. A Finest Scale below about one pixel leaves band 1
nearly empty at that preview resolution.

<!-- guide-tips -->
Tips:

- Increase a coarse band to make the large shapes stronger.
- Decrease the middle bands to make the terrain smoother.
- Connect a mask to apply the change in one area only.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node sorts the shapes of the ground by size, from small bumps to large hills. Each band holds one group of sizes. The node makes each band weaker or stronger, and then adds all bands together again.
effect base_scale: Moves all bands to other sizes. A low value changes only small bumps. A high value changes larger hills. You see no change when all weights are 1.
effect bands: Sets how many groups you can change. Shapes larger than the last band stay as they are. A higher value only gives you more weights: the new weights start at 1.
effect band_1: The smallest bumps. 0 removes them, and the ground looks smooth. 3 makes the ground rough and the slopes much steeper.
effect band_2: Only when Bands is 2 or more. Small bumps. 0 makes them weaker, 3 makes them strong and steep.
effect band_3: Only when Bands is 3 or more. Small hills. 0 makes them weaker, 3 makes them higher and steeper.
effect band_4: Only when Bands is 4 or more. Hills of middle size. 0 makes the ground more even, 3 makes higher hills and deeper valleys.
effect band_5: Only when Bands is 5 or more. Larger hills. 0 makes the ground flatter, 3 makes much higher hills and deeper valleys.
effect band_6: Only when Bands is 6 or more. The large hills. 0 takes them away but the small bumps stay. 3 makes the difference between high and low ground much larger.
effect band_7: Only when Bands is 7 or more. Very large shapes. It moves wide areas up or down. The slopes almost do not change.
effect band_8: Only when Bands is 8. The largest shapes. On a small map you see almost no change.
port height: The ground that you want to change.
port mask: Shows the change only where the mask is white. In the black areas the ground stays as it is.
port height: The ground with the changed bands.
port removed: The difference in metres: the input minus the result. Values are negative where the node made the ground higher.
when: Use it to make small bumps weaker and keep the hills. Use it to make large hills higher and keep the detail.
not: Do not use it only to make all of the ground smooth. Blur is simpler. Do not use it to add detail to smooth ground: a weight cannot make a shape that is not there.
similar basic.blur: Makes all small shapes weaker with one setting.
similar surface.fine_detail: Adds new small detail.
similar compose.detail_transfer: Takes the small detail from another terrain.
look: The small bumps change, but the large hills stay at the same place.
try band_1: 3
try band_5: 3
<!-- /guide-page -->

## Mask Morphology

<!-- example: basic.mask_morphology -->
![Mask Morphology example](examples/basic.mask_morphology.png)

*Example (`assets/examples/basic.mask_morphology.terrane`): Opens the mask of the high ground: small specks go, the big areas stay.*
<!-- /example -->

Grows, shrinks, opens or closes a mask by a disc of a radius in metres. Use it to widen a river
mask into a bank, to remove small specks and thin spurs from a mask (Open), to fill small holes
and narrow gaps (Close), or to find only those thin parts or narrow gaps (the top-hats). The label,
type id and operation names are proposed in `docs/names.md` (2026-12-20) and wait for the user's
approval.

**Method.** Binary mathematical morphology with a disc (Serra 1982, "Image Analysis and
Mathematical Morphology"). The mask is cut at Threshold into a set `A`. Distances come from the
exact Euclidean distance transform `ops::distance` (Felzenszwalb and Huttenlocher 2012); a
distance `e` is measured to the edge half-way between the outermost pixel centres of a set and
the next ones, so a straight edge moves by the radius at every resolution.

| Operation | Result |
|---|---|
| Grow | every place within Radius of `A` (dilation) |
| Shrink | the places of `A` more than Radius from its edge (erosion) |
| Open | Shrink, then Grow: parts narrower than the disc (islands, spurs, necks) are removed; the rest keeps its shape |
| Close | Grow, then Shrink: gaps and holes narrower than the disc are filled; the rest keeps its shape |
| Top-hat (bright) | `A` minus Open: only the thin parts Open removes |
| Top-hat (dark) | Close minus `A`: only the narrow gaps Close fills (computed as the bright top-hat of the outside, which is the same set) |

Feather gives the last step a soft edge: the hard result stays 1 and fades to 0 over Feather
metres beyond its edge (`1 - smoothstep(r, r + f, e)` for a grow, `smoothstep(r - f, r, e)` for a
shrink). A shrunk or opened mask never fades past the input's edge, and a closed mask keeps all
of the input. With Feather 0 the result is exactly 0 or 1.

| Parameter | Id | Range | Meaning |
|---|---|---|---|
| Operation | `operation` | Grow, Shrink, Open, Close, Top-hat (bright), Top-hat (dark) (ids `grow shrink open close tophat_bright tophat_dark`) | see above |
| Radius | `radius` | 0 to 16,384 m (default 200) | radius of the disc; parts and gaps narrower than twice the radius are removed or filled |
| Threshold | `threshold` | 0 to 1 (default 0.5) | mask values at or above it count as inside |
| Feather | `feather` | 0 to 16,384 m (default 100) | width of the soft edge |

Input: **Mask**. Output: **Mask**. Bypass passes the input mask through.

**Tiles and resolution (Halo).** The halo is the sum of the distance reaches of the steps:
`radius + feather` plus one pixel for Grow, `radius` plus one pixel for Shrink, and both for the
two-step operations (about `2 x radius + feather`). Tiles equal the whole bit for bit. A halo above
512 pixels makes the evaluator run the node on a coarser grid and scale it up (plan 2.3, Halo).
The edge of a mask cut at a threshold moves by up to half a pixel between resolutions, so rule 4
(resolution coherence) runs in the harness with a bound of 5 % RMS of the range instead of 2 %
(measured 3.7 % on the harness pattern with the defaults). A structural test also checks every
operation: at 256 and 512 px the masks cover each other within one coarse pixel for at least 95 %
of their pixels (top-hats: two pixels); the RMS difference is 5-9 % of the range on an fBm
highland mask whose own RMS difference is 4 %.

**Cost.** One distance transform per step, each over the request grown by its reach. One thread
on 1024 x 1024 pixels of 16 m (test build, packs at opt-level 3; two runs while another build
shared the machine, so the spread is wide): Grow 200 m with Feather 100 m 40-61 ns per pixel,
Shrink 200 m 45-64 ns, Open 200 m with Feather 100 m 100-128 ns, Close 800 m 76-85 ns, Top-hat
(bright) 200 m 64-108 ns. The two-step operations can pass the 100 ns guideline. The cost grows
with the radius through the halo. Memory: about
four fields of the request grown by the halo.

**Limits.** The disc is digital: a large disc opened by a smaller one can lose a few rim pixels
(8 of 709 in the test), so the top-hats also pick up one-pixel steps of a jagged edge; a Feather
of a pixel or two hides them. A radius below half a pixel changes nothing at that resolution.
CPU only.

<!-- guide-tips -->
Tips:

- Use Grow to make a mask larger, and Shrink to make it smaller.
- Use Open to remove small spots, and Close to fill small holes.
- Increase Feather to make the edge soft.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node first makes the mask only black and white. Then it moves the edge of the white areas out or in. Open and Close do both, one after the other.
effect operation: Grow makes the white areas larger, and Shrink makes them smaller. Open removes small white parts. Close fills small holes and gaps. Top-hat (bright) shows only the parts that Open removes. Top-hat (dark) shows only the gaps that Close fills.
effect radius: A higher value moves the edge more. Open then removes larger parts, and Close fills larger holes. At 0 the edge does not move.
effect threshold: A higher value counts less of the gray edge as white, so the areas are smaller. At 0 the full map counts as white.
effect feather: A higher value makes the edge softer. With Grow the soft edge is outside the white area. With Shrink it stays inside the first mask. 0 gives a hard edge.
port mask: The mask to change.
port mask: The changed mask.
when: Use Grow to make a wide bank from a river mask. Use Open to remove small spots, and Close to fill holes.
not: Do not use it on a mask with useful gray values, because it makes them black or white. Do not use it to remove areas by their size in km². Mask Regions does that.
similar basic.mask_regions: Removes full areas by their size and does not move the edges.
look: The thin white parts are gone. The large white areas stay.
try operation: close
try radius: 600
<!-- /guide-page -->

## Mask Regions

<!-- example: basic.mask_regions -->
![Mask Regions example](examples/basic.mask_regions.png)

*Example (`assets/examples/basic.mask_regions.terrane`): Keeps only the largest area of high ground.*
<!-- /example -->

Works on the connected areas of a mask: removes the areas below a size, keeps only the largest
areas, draws the skeleton (centre line) of every area, or gives the distance from the edge to the
centre line. Use it to clean specks out of a lake or snow mask, to keep only the main island, or
to make a ridge line or a valley floor from a mask. The label, type id and mode names are
proposed in `docs/names.md` (2026-12-20) and wait for the user's approval.

**Method.** These operations are not local, so the node is Global: `prepare` runs once on the
whole world (plus 5 %) at the simulation resolution S, with one pixel of outside around it so
every area has an edge.

- **Remove small areas**, **Keep largest areas**: the inside pixels are labelled into
  8-connected areas in a fixed scan order (two-pass union-find, Rosenfeld and Pfaltz 1966). An
  area is kept when it covers at least Minimum Area, or when it is one of the N largest (equal
  sizes: the area found first, scanning rows from the south). The result keeps the input's own
  mask values inside kept areas (soft edges stay soft) and is 0 elsewhere.
- **Skeleton**: thinning with the two-subiteration parallel method of Zhang and Suen 1984 ("A
  fast parallel algorithm for thinning digital patterns", CACM 27(3)); every subiteration decides
  all pixels from the same image, so the result is the same for every thread count. Then the
  corner pixels of the two-pixel staircases the method leaves on diagonals are removed (four
  directional passes that keep 8-connectivity), and side branches shorter than twice the depth of
  the area at their fork are removed (a pixel step or a small bump of the edge makes a branch
  about as long as that depth; a lobe makes a much longer one). The result is a line about one S
  pixel wide inside the mask.
- **Centre distance**: `d_edge / (d_edge + d_skeleton)` inside the mask, from two exact distance
  transforms (`ops::distance`): 0 at the edge, 1 on the skeleton, rising in between.

The tile phase (every refine level and tile) samples the state at the world position of each
pixel (nearest for the keep map, bilinear for distances) and intersects it with the
full-resolution mask, so edges stay sharp at any resolution. An outside pixel at S takes the keep
decision of the nearest area pixel within 2 S pixels, so a soft fringe at full resolution follows
its area.

| Parameter | Id | Range | Meaning |
|---|---|---|---|
| Mode | `mode` | Remove small areas, Keep largest areas, Skeleton, Centre distance (ids `remove_small keep_largest skeleton centre_distance`) | see above |
| Threshold | `threshold` | 0 to 1 (default 0.5) | mask values at or above it are inside an area |
| Minimum Area (km²) | `min_area` | 0 to 1,000,000 km² (default 1); Remove small areas | areas smaller than this are removed |
| Areas to Keep | `keep_count` | 1 to 10,000 (default 1); Keep largest areas | how many of the largest areas stay |
| Simulation resolution | `sim_res` | 0 to 2048 (0 = the build setting) | S, the grid on which the areas are found |

Input: **Mask**. Output: **Mask**. Bypass passes the input mask through.

**Tiles and resolution (Global).** The areas, the skeleton and the distances are decided at S
(at most 2048 across the world); refine levels and tiles only sample them, so tiles equal the
whole bit for bit (checked at 1024 px in 512 px tiles). Rule 4 passes with the plain RMS bound
(0.8 % of the range). A different S can change the result (the coarse-path accuracy is reported:
RMS 17 % of the range at S = request / 4 on the test pattern, as areas merge or split at a
coarser S).

**Cost.** The tile phase is 2-3 ns per pixel (one thread). `prepare` at S = 1024 (one thread,
test build, a blob mask): 45-50 ms for the areas, 370 ms for the skeleton, 310-320 ms for the
centre distance. The distance transforms work on the grid grown by their band, which can reach half the
grid for one area that covers the world; hence S at most 2048. CPU only.

**Limits.** Areas smaller than one S pixel are decided at S: they take the decision of an area
within 2 S pixels, else they are removed. Two areas that touch at full resolution but not at S (or
the other way round) are counted as S sees them. The skeleton of a jagged edge still has some
side branches, and holes in an area give small loops (thinning keeps the topology); blur the mask
first for a cleaner centre line. A 2 x 2 block thins away completely (a property of the method).

<!-- guide-tips -->
Tips:

- Use Remove small areas to clean a mask before you use it.
- Use Keep largest areas to keep only the main islands or lakes.
- The node finds the areas on the whole world, so a change can take more time.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node finds each white area that has no contact with the other areas. It measures the size of each area. Then it keeps, removes or draws the areas.
effect mode: Remove small areas makes the small areas black. Keep largest areas keeps only the largest ones. Skeleton draws a thin line in the middle of each area. Centre distance makes a soft slope from a dark edge to a white middle line.
effect threshold: A higher value counts less of the gray edge as part of an area. The kept areas become slightly smaller.
effect min_area: Only when Mode is Remove small areas. A higher value removes larger areas. 0 removes nothing.
effect keep_count: Only when Mode is Keep largest areas. A higher value keeps more areas. When the number is higher than the number of areas, all areas stay.
effect sim_res: The size of the grid that finds the areas. With Skeleton, a higher value gives a thinner line with more small branches. A low value gives a thick, simple line. The other modes change only a little. 0 uses the setting of the build.
port mask: The mask with the areas.
port mask: The areas that stay, or the lines that the node draws.
when: Use it to keep only the main island. Use it to remove small spots from a lake mask. Use Skeleton to find the middle line of a valley mask.
not: Do not use it to make the edges round or wider. Mask Morphology does that.
similar basic.mask_morphology: Moves the edges and removes thin parts.
similar datamaps.drainage_metrics: Finds where water collects. Use it for streams.
look: Only one white area is left.
try mode: centre_distance
try keep_count: 3
<!-- /guide-page -->

## Switch

<!-- example: basic.switch -->
![Switch example](examples/basic.switch.png)

*Example (`assets/examples/basic.switch.terrane`): Index 2 picks B, the ridged noise.*
<!-- /example -->

Picks one of several heights and passes it on unchanged. Index 1 picks A, 2 picks B, and 3 and
up pick the wires of More in their order. An empty slot of More keeps its number: its index picks
the next wire and gives a notice. Only the picked input is computed, so switching between
two versions of a graph costs nothing for the version that is not shown. An index whose input has
no wire is an error that names the input. Bypass passes A on.

<!-- guide-tips -->
Tips:

- Connect two or more versions of a chain to A, B and More.
- Change Index to select the version that goes on.
- Only the selected input runs, so the other versions take no time.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node lets one input through and stops the others. It does not change the height. Only the selected input is calculated, so the others take no time.
effect index: 1 shows A and 2 shows B. 3 shows the first wire of More, 4 the second, and so on. Above the last wire, you see the last wire and a notice. An index for A or B without a wire stops the node with an error.
port a: The first ground. This input needs a wire.
port b: The second ground.
port more: More grounds, in the order of their wires. This input takes many wires.
port height: The selected ground.
when: Use it to compare two or more versions of a terrain with one click. Put it before the color nodes, so that the colors also change.
not: Do not use it to mix two grounds. Mask Blend and Layer Stack do that. It takes only heights, not colors or masks.
similar basic.mask_blend: Shows two grounds at the same time, each in its own area.
similar compose.layer_stack: Puts all grounds together.
look: You see one of the grounds, with no change.
try index: 2
try index: 13
<!-- /guide-page -->

## Wire Point

<!-- example: basic.wire_point -->
![Wire Point example](examples/basic.wire_point.png)

*Example (`assets/examples/basic.wire_point.terrane`): A dot on the wire: it passes the height on unchanged.*
<!-- /example -->

A dot on a wire with one input and one output. It passes the height on unchanged; use it to
route long wires around other nodes. Evaluation skips it: it takes neither time nor memory and
does not change the cached results of the nodes after it.

<!-- guide-tips -->
Tips:

- Use it to move a long wire around other nodes.
- It does not change the data and it takes no time.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node passes the height on without a change. It is only a dot that holds a wire at one place. It has no settings.
port height: The wire that you want to lead around other nodes.
port height: The same height.
when: Use it to lead a long wire around other nodes. Use it as one clear point from which many wires start.
not: Do not use it when a wire must go across all of the graph. Send and Receive do that without a wire. It does not change the terrain.
similar basic.send: Sends the height to another place in the graph without a wire.
look: The picture is the same before and after this node.
<!-- /guide-page -->

## Send and Receive

<!-- example: basic.send -->
![Send example](examples/basic.send.png)

*Example (`assets/examples/basic.send.terrane`): Sends the height on the channel "ground"; a Receive gives it out again.*
<!-- /example -->

<!-- example: basic.receive -->
![Receive example](examples/basic.receive.png)

*Example (`assets/examples/basic.receive.terrane`): Receives the height sent on the channel "ground" and blurs it.*
<!-- /example -->

A link without a drawn wire. A Send node takes a height; every Receive node with the same
Channel gives it out again, anywhere in the graph. The link counts as a real wire: a link that
would make a loop is refused (when you connect a wire, when you change a channel, and when you
delete a Send whose channel another Send would take over), and a graph with Send and Receive
gives the same results and cache entries as the graph with a direct wire. Channels are compared
without surrounding spaces; an empty channel links nothing. When two Send nodes use one channel,
the first one added is used and the graph check reports the other. A Receive whose channel has no
Send reports that. The graph shows the channel on both cards, and a dashed line from the Send to
its Receive nodes while one of them is selected. The Receive card has no input port; a wire into
it from a script or an older file is reported, and used only while no Send has the channel. These nodes carry heights; connect a mask through
the Convert node the graph adds.

<!-- guide-tips -->
Tips:

- Use Send and Receive in place of a long wire across the graph.
- Give the Send node and its Receive nodes the same Channel.
- A link that makes a loop is refused.
<!-- /guide-tips -->

<!-- guide-page: basic.send -->
how: The node gives its height a name. Each Receive node with the same name gives out this height. No wire crosses the graph.
effect channel: The name of the link. When you change it here, change it in each Receive node also. If not, Receive has no height and the nodes after it stop. Capital letters count: Ground is not the same as ground.
port height: The ground that you want to send.
port height: The same height, for a node that is near.
when: Use it when one ground feeds many parts of a large graph. Use one clear name for each ground.
not: Do not use it for a near node. A wire is easier to follow. Do not use one name for two Send nodes: Receive uses only the first one that you added.
similar basic.receive: The other end of the link. Send needs it.
similar basic.wire_point: Keeps a visible wire, but moves it around other nodes.
look: The picture is the same before and after this node. The Receive node shows it also.
<!-- /guide-page -->

<!-- guide-page: basic.receive -->
how: The node looks for the Send node with the same name. Then it gives out the height of that node, as if a wire joined them.
effect channel: The name of the Send node to read. With another name you get the ground of another Send node. When no Send node has this name, there is no height and the nodes after it stop. Capital letters count.
port height: Hidden, because the ground comes from the Send node with the same Channel.
port height: The height of that Send node.
when: Use it at the start of a part of a large graph. You can use many Receive nodes for one Send node.
not: Do not use it without a Send node. Do not use it to go back to an earlier node: the app does not let you make a loop.
similar basic.send: The other end of the link. Receive needs it.
similar basic.wire_point: Keeps a visible wire.
look: You see the same ground as at the Send node.
<!-- /guide-page -->

## Output

<!-- example: basic.output -->
![Output example](examples/basic.output.png)

*Example (`assets/examples/basic.output.terrane`): Marks the height a build writes (here height.png); it passes the height on.*
<!-- /example -->

Marks a result for the build and sets how it is written. In the graph it passes its inputs
through unchanged. Its settings (`terrane_pack_basic::output::ExportSettings`):

| Setting | Id | Values |
|---|---|---|
| Write | `port` | Height, Mask, Color, Points |
| Name | `name` | base file name; empty means `terrain` |
| Format | `format` | PNG, WebP, TIFF, OpenEXR, RAW, OBJ mesh, PLY mesh, CSV points, PLY points, GLB mesh |
| Depth | `depth` | 8-bit, 16-bit, 16-bit float, 32-bit float |
| Layout | `layout` | Single file, Tiles, Splat RGBA, Normal map, Adaptive mesh, USD scene, Tempestarium |
| Tile Size | `tile_size` | 16 to 16384 pixels (2^n + 1 sizes work with Shared Edge) |
| Shared Edge | `shared_edge` | tiles repeat their border row and column |
| Rows Go North | `y_up` | tile rows counted from the south |
| Naming | `naming` | tokens `{name} {channel} {x} {y} {row} {col} {lod}`; empty means `{name}` or `{name}_{x}_{y}` for tiles |
| Height Scale | `normalization` | World height range, Measured range |
| Skirt | `skirt` | walls around a mesh down to its lowest point; no effect when Mask has a wire (the node gives a notice) |
| Preset | `splat_preset` | Unity, Unreal, Godot (Splat RGBA only) |
| Convention | `normal_convention` | OpenGL (Y up), DirectX (Y down) (Normal map only) |
| Strength | `normal_strength` | 0 to 100 (slider 0 to 10), default 1 (Normal map only) |
| Max Error | `mesh_error` | 0 to 10000 m (slider 0 to 50), default 1 m (Adaptive mesh and USD scene) |
| Max Triangles | `mesh_triangles` | 2 to 50 000 000, default 1 000 000 (Adaptive mesh and USD scene) |
| Up Axis | `usd_up_axis` | Z up, Y up (USD scene only) |

Inputs: Height, Mask, Color, Points, **Layers** (any number of masks, in slot order; only
the Splat RGBA layout reads them; the slot is the number of the material, also when a slot before
it is empty, and a file with only empty slots is not written) and **Curves** (any number of paths, one per slot; only the USD
scene layout reads them).

Combinations that cannot be written are shown as notices. The build refuses the ones that it
cannot write. It still writes a height as WebP and a name with a space. The combinations: WebP and
CSV/PLY points for heights, meshes for anything but heights, points only as CSV or PLY points,
colours only as PNG, WebP, TIFF (8-bit) or OpenEXR, depths a format cannot hold (PNG 8/16-bit,
TIFF 8/16/32-bit float, OpenEXR 16/32-bit float, RAW 16-bit or 32-bit float), tiles of meshes or
points, tile names without `{x}` and `{y}` (or `{row}` and `{col}`), folders or unknown tokens in
the naming pattern, and names with other characters than letters, digits, `-`, `_` and `.`.
The build checks this before it calculates the terrain.
An Output that you add with a wire to Color, Mask or Points writes that input.
GLB mesh is written only with the Adaptive mesh layout, and Adaptive mesh only as GLB mesh or OBJ
mesh of Height. USD scene writes Height (Format is hidden and not used: the file is `.usda`).
Tempestarium writes Height (Name, Format, Depth, Naming and Height Scale are hidden and not used).

### Tempestarium (X1)

Writes the files that the "Your own world" panel of the weather sandbox Tempestarium reads (plan
5.1) into the build folder: `tempestarium-height.png` (1000 x 1000, 8-bit grey, the whole world
fitted into the square with an area filter, a non-square world centred on open sea),
`tempestarium-settings.txt` and `tempestarium-settings.json` (the four values to type: Sea level
in %, Highest peak in m, World width in km, centre latitude; each with its exact value and
whether it was clamped to Tempestarium's range). The file names are fixed, so a build writes at
most one Tempestarium output.

The height is evaluated once more after the build on the whole world at 2000 pixels along its
longer side with the CPU kernels only, so the files are the same on every machine and for every
build size, region and thread count, and the same as `terrane export tempestarium` writes for
that node. The sea level comes from a Water Bodies node of the graph (upstream first; Sea None is
skipped), else from the world sea level of the project; the latitude from the first node with a
Latitude (Sun Shadow, Sun Exposure, render nodes), else 45 degrees. The warnings (world under
200 km wide, sea level outside 1-90 %, peak outside 200-9000 m, terrain range under 2 %, and the
clamping of a wider world or a latitude beyond 70 degrees) are Build notices and are listed in
the settings files.

### Splat RGBA (HL1)

Writes the masks wired into **Layers** as material weights for a game engine. In every pixel
the weights are clamped to 0 or more and divided by their sum, so they add up to full weight; a
pixel where every mask is 0 goes wholly to the first layer. 8-bit and 16-bit PNG values are
rounded with a fixed largest-remainder rule (each layer gets the whole part of its share, the
units still missing go to the largest remainders, ties to the lower layer), so the values of a
pixel over all files add up to exactly 255 or 65535. 32-bit float OpenEXR values add up to 1
within 1e-6. Formats: PNG (8 or 16-bit) or OpenEXR (32-bit float). The files are linear data
(no sRGB, gAMA or colour profile chunk), rows north first. Naming, tiles and Height Scale do not
apply. File sets (`<name>` is Name, `terrain` when empty):

| Preset | Files | Packing |
|---|---|---|
| Unity | `<name>_alphamap0.png`, `<name>_alphamap1.png`, ... | 4 layers per RGBA image: layers 0-3 in R, G, B, A of image 0, layers 4-7 in image 1, ...; unused channels are 0 |
| Godot | `<name>_splat0.png`, `<name>_splat1.png`, ... | as Unity |
| Unreal | `<name>_layer0.png`, `<name>_layer1.png`, ... | one greyscale weightmap per layer |

Every set also gets `<name>_splat.json`: preset, format, depth, the pixel sum (255, 65535 or 1),
size, and for every layer its file, channel and source node.

### Normal map (HL1)

Writes `<name>_normal.png` (RGB, 8 or 16-bit, linear, rows north first). With **Write** = Height
the normal is computed from the height by central differences (one-sided at the build border):
`n = normalize(-s dh/dx, -s dh/dy, 1)` with the Strength `s`, encoded as `0.5 + 0.5 n`. OpenGL
(Y up) puts north in +green; DirectX (Y down) flips green. With **Write** = Color the colour
wired into Color is taken as an encoded normal map in the OpenGL convention (for example Light
Bake's Normal output) and is only re-encoded (green flipped for DirectX; Strength unused). A
tiled build writes the same bytes as a direct build.

### Adaptive mesh (HL10)

Writes the height as a triangle mesh with few triangles on flat ground and many where the
ground changes: GLB mesh (binary glTF 2.0) or OBJ mesh. Method: greedy insertion (Garland and
Heckbert 1995, CMU-CS-95-181): start from the corners, then add the grid point that is farthest
from the mesh, keep the triangles Delaunay, and repeat until every grid point is within **Max
Error** of the mesh (vertically) or the next point would pass **Max Triangles**. Equal errors
break by the lower grid index, so the same height always gives the same mesh, and the file bytes
do not depend on the thread count.

- **Tiles.** The mesh is made per build tile (one GLB primitive or OBJ group `tile_<x>_<y>` per
  tile). Neighbouring tiles share their edge line of grid points and choose its vertices from
  those samples alone, so they share every border vertex exactly (no cracks, no T-junctions). A
  flat tile has 2 triangles.
- **Budget.** Max Triangles counts the whole mesh. It is shared in two passes: each tile is
  meshed on its own and the points with the largest errors over all tiles are kept, so rough
  tiles get more triangles than flat ones (a tile takes at most four times its even share). The
  tile borders use at most half of an even share. When the budget stops the mesh before Max Error
  is met, the build manifest reports the error reached (`measured_error`).
- **Vertices.** Positions in metres from the world's south-west corner (glTF: x east, y up,
  -z north; OBJ: x east, y north, z up). Normals from the height by central differences, so a
  vertex shared by two tiles has the same normal. Texture coordinates over the build.
- **Texture.** A colour wired into **Color** becomes the base colour texture: embedded as PNG in
  the GLB, or written as `<name>_color.png` with `<name>.mtl` next to the OBJ. At most 8192 px a
  side (larger builds are averaged down).
- **Manifest.** `vertices`, `triangles`, `tiles`, `max_error`, `measured_error`, `max_triangles`.

Triangle counts (4 cores, no GPU; full grid = 2 (n-1)^2 triangles):

| Terrain | Build | Max Error | Triangles | Share of the grid | File |
|---|---|---|---|---|---|
| Rough test hills (120 m hills, 20 m ripples) | 1024 px, tiles 512 | 8 m | 3,277 | 0.16 % | 0.1 MB |
| same | 1024 px | 2 m | 66,985 | 3.2 % | 1.9 MB |
| same | 1024 px | 0.5 m | 661,080 | 31.6 % | 18.6 MB |
| same | 2048 px, tiles 1024 | 2 m | 80,258 | 0.96 % | 2.3 MB |
| same | 2048 px | 0.5 m | 889,658 | 10.6 % | 25.0 MB |
| same | 4096 px, tiles 1024 | 2 m | 86,472 | 0.26 % | 2.5 MB |
| same | 4096 px | 0.5 m | 1,034,373 | 3.1 % | 29.1 MB |
| Canyon chain (`tests/fixtures/m2/chain-canyon.terrane`, 16 m px) | 1024 px, tiles 512 | 4 m | 68,840 | 3.3 % | 2.2 MB |
| same | 1024 px | 1 m | 173,776 | 8.3 % | 5.1 MB |
| same | 1024 px | 0.25 m | 325,489 | 15.5 % | 9.4 MB |
| same (4 m px) | 4096 px, tiles 1024, budget 1,000,000 | 1 m | 740,428 | 2.2 % | 24.3 MB |

### USD scene (HL25)

Writes one `.usda` file (USD text, written from the OpenUSD specification; no USD library) that
3D programs open as a scene:

- `/World` (Xform): translated to the world's south-west corner, so the scene keeps its world
  placement while the positions in the file stay small. Metres (`metersPerUnit = 1`).
- `/World/Terrain`: the adaptive mesh of Height (as the Adaptive mesh layout, same Max Error and
  Max Triangles), one `Mesh` per build tile `tile_<x>_<y>`, with vertex normals and `st`
  texture coordinates.
- `/World/Looks/TerrainMaterial`: a UsdPreviewSurface material (rough, not metallic). A colour
  wired into **Color** is written as `<name>_color.png` next to the file and referenced as its
  base colour texture; without one the terrain is mid grey.
- `/World/Points/<label>`: the points wired into **Points** (plants, fragments) as a `Points`
  prim named after the source node: `ids` (index in the point set), `widths` and
  `primvars:terrane:scale` (the scale), `primvars:terrane:yaw`, `primvars:terrane:class`, and
  `primvars:displayColor`. Extra number columns of a point set (`people` of a village, for
  example) are not in this file; CSV and PLY points have them after the known columns.
- `/World/Curves/<label>`: each path wired into **Curves** (roads, rivers; one slot each) as a
  linear `BasisCurves` prim named after the source node, flattened at 0.5 m and laid on the
  terrain (a curve whose knots all carry an elevation keeps it); one width per curve (the mean
  knot width).
- **Up Axis.** Z up writes Terrane's frame as it is; Y up writes `(x, z, -y)` and
  `upAxis = "Y"` (the same rotation as GLB mesh).
- **Manifest.** `vertices`, `triangles`, `meshes`, `tiles`, `max_error`, `measured_error`,
  `max_triangles`, `points`, `curves`, `up_axis`.

File size: about 100 bytes a triangle (text). A 1 M triangle terrain is about 100 MB; lower Max
Triangles for large scenes.

Manual import check (not run on the build machine, which has no USD tools and no 3D program):

1. Build a graph whose Output has Layout = USD scene (wire a colour into Color, a scatter into
   Points, a road or river path into Curves).
2. `usdcat --loadOnly <out>/<name>.usda` (OpenUSD tools) reads it without an error;
   `usdview <out>/<name>.usda` shows the terrain textured, the points and the curves.
3. Blender (3.0 or later): File > Import > Universal Scene Description, pick the file. The
   terrain appears at its world position, Z up, in metres; the material shows the colour
   texture. Points import as a point cloud, curves as curves.
4. With Up Axis = Y up, Maya or Unity's USD importer shows the terrain upright.

<!-- guide-tips -->
Tips:

- Add one Output for each file that the build must write.
- Connect the last node of a chain.
- Set Write to the kind of data, for example Height or Color.
- Double-click an Output to see what the build writes.
<!-- /guide-tips -->

<!-- guide-page -->
how: Output marks a result for the build. It does not change the graph. Build writes a file, or a set of files, for each Output. The size of the picture comes from the build.
effect port: Selects the input that goes into the file. One Output writes one kind of data, so use two Outputs for a height and a color. Give each Output its own Name. Without a wire on that input, the file is empty.
effect name: Gives the file its name. With no name, the file is called terrain. Each Output needs its own name, or the build stops.
effect format: Changes the type of the file. PNG is good for pictures. OpenEXR keeps exact values and needs a float Depth. OBJ, PLY mesh and GLB make a 3D surface. GLB also needs Layout Adaptive mesh. WebP is only for masks and colors. CSV and PLY points are only for points.
effect depth: How many gray steps the file can hold. A height in 8-bit has visible steps. 16-bit is smooth. A 32-bit TIFF or OpenEXR holds the real metres. Use 8-bit for colors.
effect layout: Single file writes one file. Tiles cuts the picture into squares. Splat RGBA writes the Layers masks. Normal map writes the direction of the slopes. Adaptive mesh and USD scene write a 3D surface. Tempestarium writes a height file and settings for that program.
effect tile_size: Only when Layout is Tiles. A smaller value gives more files. A tile as large as the picture gives one file.
effect shared_edge: Only when Layout is Tiles. On repeats the edge of each tile in the next tile, so a game engine shows no gaps. Use it with a size such as 129 or 1025.
effect y_up: Only when Layout is Tiles. On starts the row numbers in the south. The pictures stay the same, and only their names change.
effect naming: Changes the pattern of the file name. Write {name} for the name. Tiles need {x} and {y}, or {row} and {col}. Without them the build stops when there is more than one tile.
effect normalization: Only when Write is Height. World height range gives the same gray for the same height in all builds. Measured range uses all grays from black to white, so small heights show better.
effect skirt: Only when Format is OBJ mesh or PLY mesh. On adds walls at the edge, so that the mesh looks solid. It does nothing when Mask has a wire.
effect splat_preset: Only when Layout is Splat RGBA. Unity and Godot put four masks into one picture, and only the file name differs. Unreal writes one gray picture for each mask.
effect normal_convention: Only when Layout is Normal map. DirectX turns the green part around. With the wrong choice, bumps look like holes. Use DirectX for Unreal and OpenGL for Blender, Unity and Godot.
effect normal_strength: Only when Layout is Normal map. A higher value makes the slopes look steeper. With 0 the map is flat.
effect mesh_error: Only when Layout is Adaptive mesh or USD scene. A higher value gives far fewer triangles and a smaller file, but small shapes go away.
effect mesh_triangles: Only when Layout is Adaptive mesh or USD scene. The mesh stops at this number of triangles. A low value makes the ground coarse.
effect usd_up_axis: Only when Layout is USD scene. Selects the axis that points up. With the wrong choice, the terrain lies on its side in the other program.
port height: The height to write. The mesh and Normal map layouts also use it.
port mask: The mask to write. With OBJ or PLY mesh, only the ground in the white area goes into the file.
port color: The color to write. With Adaptive mesh and USD scene, it is the picture on the surface.
port points: Plants or rocks to write. Set Format to CSV points or PLY points.
port layers: The masks for a splat map, one for each material. Only Splat RGBA uses them. This input takes many wires.
port curves: Roads and rivers as lines. Only USD scene uses them. This input takes many wires.
port height: The same height as the input.
port mask: The same mask as the input.
port color: The same color as the input.
port points: The same points as the input.
when: Use one for each file that you want. Put it at the end of the graph.
not: Do not use it to look at a result. The view shows every node without it. Do not use it for the picture of Camera View, because its button Render writes that.
similar render.camera_view: Writes a picture from the side with its button Render.
look: The height does not change here. After a build, you find the file in the build folder.
try format: tiff
try depth: u8
try layout: tiles
with layout: tile_size 64
<!-- /guide-page -->

