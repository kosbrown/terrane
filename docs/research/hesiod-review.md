# Review: Hesiod, and what Terrane can learn from it

Date: 2026-12-19. Status: for the user's decision. Nothing here is adopted yet.

Sources read: Hesiod 0.6 source (GPL-3.0) and its HighMap library (LGPL-2.1), read-only, in a scratch folder. The AppImage was not run. Line numbers refer to that checkout. Paths starting with `Hesiod/` or `HighMap/` are inside it; other paths are in this repository.

## 1. Summary

1. Hesiod is a free, open-source, node-based terrain generator for Linux and Windows (C++/Qt, OpenCL). It has 266 node types; 22 are work in progress.
2. Licence result: Terrane must not copy, translate or closely paraphrase any Hesiod or HighMap code, docs text, presets or example graphs. Ideas, feature lists and the original papers are free to use.
3. Hesiod is wider (more nodes, noise kinds and export formats). Terrane is stronger in determinism, tiling to 256K, GPU correctness and erosion quality.
4. Top 5 ideas: River Channel seam fix; Frequency Bands (band equalizer); Mask Morphology; nonlinear hillslope creep; splat map and normal map export.
5. 14 ideas fit M2 now (small effort). 31 ideas are for M3 to M5. 6 node labels are the same as in Hesiod; all are generic words, so the proposal is to keep them.

## 2. Licence

This is not legal advice. It is the working rule for this project.

- **Hesiod is GPL-3.0** (`Hesiod/LICENSE`). Code copied or translated from it makes a derivative work. A derivative work must be released under GPL-3.0 with full source. That is not possible for a proprietary app.
- **HighMap is LGPL-2.1** (`HighMap/LICENSE`). Linking it as a separate shared library would be allowed with notices and relinking rights. Translating its C++ into Rust is a derivative work of the library: that code would be LGPL. Terrane will not link it and will not translate it.
- **Running Hesiod is fine.** Terrains a user makes with Hesiod are the user's data, not GPL code. Importing such a heightmap into Terrane is fine.
- **Clean-room rule.** We read Hesiod only to learn WHAT a feature does and WHICH published method it uses. We write Terrane code only from the original papers, articles and permissive code. No Hesiod docs text, preset JSON, example .hsd graphs or labels go into Terrane.
- **Distinctive labels.** Do not use Hesiod's own coined labels (for example Circus, Tibesti, Saleve, Gavoronoise, Broadcast).

### Sources Terrane may use directly (keep the licence notice)

| Source | Licence | Use |
|---|---|---|
| Original papers and articles (all cited below) | Copyright of text only | Implement from the method |
| Inigo Quilez shadertoys clGyWm, Xd23Dh | MIT | Gabor wave, voronoise |
| Steinrucken shadertoy wsBfzK | MIT | Reference |
| Clay John shadertoy MtGcWh | MIT text, empty label (confirm on the page) | Eroded noise |
| oargudo/terrain-descriptors | MIT | TPI, curvature, relief |
| erosiv/geotransport | MIT (confirm upstream) | Stochastic flow |
| Arches-Team/Desertscapes-Simulation | MIT | Aeolian reference |
| fogleman/hmm | MIT (check LICENSE) | Adaptive mesh |
| FastNoiseLite | MIT | Noise reference |
| gltf / gltf-json crates | MIT or Apache-2.0 | GLB writer (gltf already a dependency) |

### Sources Terrane must NOT copy

| Source | Licence | Why |
|---|---|---|
| Hesiod code, docs, presets, examples | GPL-3.0 | Copyleft on the whole app |
| HighMap code and OpenCL kernels | LGPL-2.1 | Translation is a derivative |
| shadertoy llsGWl | CC BY-NC-SA 3.0 | Non-commercial only (mixed into HighMap gavoronoise.cl) |
| soillib | LGPL-3.0 | Use McDonald's blog articles instead |
| Phacelle, shadertoy w3ycRw | MPL-2.0 | File-level copyleft; implement from Johansen's article |
| shadertoys llG3zy, XtKSWh, XX2XWD | No licence stated | All rights reserved by default |
| MISE by Leonhard | Unknown | Do not read |

Evidence: `HighMap/THIRD_PARTY_LICENSES.md` lines 3-95 (MIT shaders, llsGWl), 96-122 (MtGcWh), 123-156 (terrain-descriptors), 157-170 (soillib), 336-370 (geotransport), 372-386 (Phacelle).

## 3. Comparison

| Area | Hesiod | Terrane | Stronger |
|---|---|---|---|
| Node count | 266 node types, 22 marked WIP (node_factory.cpp:142-408). | 78 node labels in 21 packs, many with modes and kinds (names.md). | Hesiod (breadth) |
| Erosion | Many models: particle, stream, Schott, MISE, thermal variants, coastal. Several are WIP or deprecated. | Implicit stream power with deposition, Beyer droplets, thermal with bedrock layer, aeolian (Paris 2019). Tile-safe. | Terrane (quality, scale); Hesiod (variety) |
| Noise | Many families: Gabor, phasor, Swiss, Jordan, Parberry, wavelet, Dendry. | fBm, ridged, billow, damped, cellular F1/F2/edge, warp. Fast fixed-point CPU code. | Hesiod (variety) |
| GPU | OpenCL kernels for noise and erosion. Results not deterministic (atomics). | wgpu compute with a bit-exact CPU reference and conformance tests (rule 12). | Terrane (correctness) |
| Large maps and tiling | Bake with tiles and disk cache; some nodes still need the full array in memory. | 256K tiled scheme, prepare at S, tile invariance tested bit-exact. | Terrane |
| Determinism | Not a stated goal; GPU paths use unordered atomics. | Core rule: same output for any tiling, thread count and backend. | Terrane |
| Viewer | QTerrainRenderer preview (Qt/OpenGL). | wgpu viewport, light bake, camera render. | Terrane (planned) |
| Export | PNG, RAW, tiled, normal map, GLB/FBX/OBJ via Assimp with adaptive mesh, USD scene, RGBA splat. | PNG/WebP/TIFF/EXR/RAW, OBJ/PLY grid, CSV/PLY points, SVG paths. | Hesiod (mesh, splat, USD) |
| UX | Presets, node-card previews, toggle/thru nodes, histogram sliders, per-node timing, example graph per node. | Stack and graph views, quick-add, paint tools, undo, HIG checklist. | Hesiod (small helpers) |
| Licence | GPL-3.0 app, LGPL-2.1 library. | Proprietary, all rights reserved. | - |

## 4. Ideas, ranked by benefit per effort

Benefit: H high, M medium, L low. Effort: S small, M medium, L large. Milestone is a proposal.

### 4a. Fits M2 now (small effort)

| # | Idea | What | Source to implement from | Target | Milestone | Benefit | Effort |
|---|---|---|---|---|---|---|---|
| R1 | River Channel seam fix (verify first) | River Channel probably makes hard creases beside the channel. It reads floodplain and floor from one nearest axis segment, and the bed from one nearest line. The floor offsets are snapped per vertex and spread by a box max, so the floodplain edge steps. Fix: solve the floodplain level as a raster (Laplace fill), combine bed profiles with a smooth min over all segments in reach, and smooth offsets with a Gaussian. Check first with the `floodplain` output and a slope map. This is a hypothesis; nobody has reproduced it yet. | Hnaidi et al. 2010 (diffusion terrain, already in Contour Surface); Inigo Quilez, 'smooth minimum' article; Leopold and Maddock 1953 (USGS PP 252, public domain). | water (N12) | M2 | H | S |
| R2 | Frequency Bands (band equalizer) | Split height into log-spaced frequency bands and give each band a weight. Boost big shapes, damp mid detail, or sharpen fine detail in one node. Optional mask. | Burt and Adelson 1983, 'The Laplacian Pyramid as a Compact Image Code' (IEEE Trans. Comm.). Terrane already has ops::pyramid and ops::blur. | basic (N01) or compose (N08) | M2 | H | S |
| R3 | Mask Morphology node | Grow, shrink, open, close, top-hat, remove areas below a size, skeleton, and relative distance to the skeleton (0 at the edge, 1 on the centre line). Area removal and skeleton are not local: declare them Global (prepare at S) or cap the reach and halo. Use the two-subiteration parallel thinning for determinism. | Serra 1982 (mathematical morphology); Zhang and Suen 1984 (CACM, thinning). Reuse ops::distance (Felzenszwalb-Huttenlocher EDT). | basic (N01) | M2 | H | S |
| R4 | Nonlinear hillslope creep | A new slope law: flux q = K*S / (1 - (S/Sc)^2), capped near Sc. It gives convex hilltops and straight slopes that steepen toward a critical angle. Add it to the stream-power solve between channels. It is not a tweak of Deposit Smooth: that node's flux falls on steep ground, the opposite law. | Roering, Kirchner, Dietrich 1999 (Water Resources Research 35(3)); Roering et al. 2001 (Geology 29(2)). | erosion (N11) | M2 | H | S |
| R5 | Coastal Fetch data map | For each water cell, cast N rays and average the distance to land. High values mark open, wave-exposed coast; low values mark sheltered bays. Drives beach width, cliff erosion, sand and colour. | US Army Corps of Engineers, Shore Protection Manual 1984 (effective fetch). Reuse the horizon-scan code of datamaps Occlusion. | datamaps (N16) | M2 | M | S |
| R6 | Landform classes and terrain metrics | Geomorphons: classify each pixel into 10 classes (flat, peak, ridge, shoulder, spur, slope, hollow, footslope, valley, pit). Also TPI, TRI, rugosity, wetness index (TWI), valley width, and k-means classes from 2-3 maps. k-means must run in prepare at S (Global). Geomorphons have halo = search radius. | Jasiewicz and Stepinski 2013 (Geomorphology 182); Weiss 2001 (TPI); Riley et al. 1999 (TRI); Jenness 2004 (rugosity); Beven and Kirkby 1979 (TWI). Reference code oargudo/terrain-descriptors is MIT. | datamaps (N16) | M2 | M | S |
| R7 | Noise octave fade by pixel size | Fade out octaves whose period is below about 2-4 pixels, and skip them below that. Coarse previews get faster and stop shimmering. The fade depends only on the request pixel size, so tile invariance holds. The GPU noise kernel (GP3) needs the same fade. Make it opt-in or bump impl_version, because old projects would change. | Norton, Rockwood, Skolmoski 1982, 'Clamping' (SIGGRAPH); Lagae et al. 2010, procedural noise survey (antialiasing section); Musgrave in Ebert et al. 2003. | basic (N01) noise + GP3 kernel | M2 | M | S |
| R8 | Adaptive MFD exponent | Set the MFD exponent per cell from the local steepest slope. Steep cells concentrate flow; flat cells spread it. Sharper channels on slopes, wider spread on plains. Golden tests of flow outputs will change. | Qin, Zhu, Pei, Li, Zhou, Yang 2007 (Int. J. Geographical Information Science 21(4)). | terrane-core ops::flow | M2 | M | S |
| R9 | Bedrock floor and painted outlet mask | Hydraulic Erosion gets an optional bedrock height input (never cut below it), an auto bedrock from elevation and slope (keeps cliffs), and a painted outlet mask. Map-edge and sea-level outlets and the loose layer already exist. | Own design: a clamp z >= bedrock in Terrane's own kernels. | erosion (N11) | M2 | M | S |
| R10 | Flood tools: from a point, to a level, from a mask | Extra Water Bodies modes: click a point and fill its basin; flood below one level; flood from map edges; smooth water surface over a painted mask (Laplace solve). | Barnes et al. 2014 priority-flood (already used); textbook seed fill; Laplace multigrid already in Contour Surface. | water (N12) | M2 | M | S |
| R11 | Path Roughen (fractal and meander) | Make a drawn path look natural: midpoint displacement of the polyline and a meander mode. Hash the displacement on world position or arc length so edits stay stable. | Fournier, Fussell, Carpenter 1982 (CACM, midpoint displacement). | path (N03) | M2 | M | S |
| R12 | More noise kinds (first set) | Swiss and Jordan turbulence (derivative-damped ridges), Parberry exponential noise (realistic slope statistics), exact Voronoi edge distance as a new cellular mode (Terrane already has F2-F1 'edge'). | de Carpentier and Bidarra 2009 (FDG) and de Carpentier's 'Scape: procedural extensions' article; Parberry 2015 (JCGT 4(2), open access); Inigo Quilez 'voronoi edges' article (idea only). | basic (N01) Noise kinds | M2 | M | S |
| R13 | Extra selectors and multi-scale curvature | Mask generators: valley mask, blob mask (Laplacian of Gaussian), inward/outward slope, seam between two blended inputs, and soil-versus-rock from curvature over several radii. Add a 'scales' param to Curvature. | Lindeberg 1998 (scale-space blob detection); Koenderink and van Doorn 1992 (curvature scales). | datamaps (N16) | M2 | M | S |
| R14 | New Landform kinds (real gaps only) | Cirque (basin with high back wall), valley head, badlands, plate field, basalt column field (hex tiles plus height jitter). Caldera, stump, rift and inselberg are already variants of Cone, Tableland, Gorge and Dome. New labels need approval in names.md. | Evans and Cox 1974 (cirque morphometry, Area 6(2)); hex lattice from Terrane's own Pattern. | landform (N02) | M2 | M | S |

### 4b. Later (M3 to M5)

| # | Idea | What | Source to implement from | Target | Milestone | Benefit | Effort |
|---|---|---|---|---|---|---|---|
| L1 | Splat map and normal map export | Pack up to 4 masks per RGBA image, weights normalised to sum 1, with engine presets (Unity alphamaps, Unreal per-layer weightmaps, Godot). Write as linear data, no sRGB encode. Normal map export with OpenGL or DirectX green channel and strength, from the planned Light Bake `normal` output. | Own design. Engine docs (Unity TerrainData.SetAlphamaps; Unreal weightmap import). Normals by central differences. | basic.output + build/export (B2) | M3 | H | S |
| L2 | Per-node presets | A preset menu for every node type. Save current params by name, apply as one undo step, delete. Bundled, user and shareable JSON files. | Own design (idea only). Params already round-trip through JSON. | terrane-app-core + inspector (A11) | M3 | H | S |
| L3 | Coastline Shaper | Carve a beach or cliff profile at the shore from land-side and water-side distances. Params: shore slope, scarp height and width, shelf slope, smoothing band. Output height and a shoreline mask. Second mode: smooth ground only near the waterline. | Dean 1977 equilibrium beach profile (h = A*y^(2/3)); Bruun 1954. Reuse ops::distance and Water Bodies shore_distance. | water (N12) | M3 | H | M |
| L4 | Uplift-driven mountain growth | Add an uplift map input and an uplift rate to the stream-power solve. Users paint where land rises; ridges and valleys come out of the solver. | Cordonnier et al. 2016 (Eurographics, already cited); Braun and Willett 2013 (the implicit equation includes U); Schott et al. 2023 (ACM TOG 42(5)). | erosion (N11) | M3 | H | M |
| L5 | Random receivers per iteration | Pick one downslope receiver per cell per iteration at random, weighted by slope^p. On average this is multiple-flow routing, so channels lose grid-aligned straight runs. Key the hash on (base-level world cell, level, iteration). Keep receiver inheritance at the last iteration of a level. Prepare stays on the CPU (PLAN.md:317). | Schott, Paris, Fournier, Guerin, Galin 2023 (ACM TOG 42(5)). Implement from the paper. | erosion (N11) stream.rs | M3 | H | M |
| L6 | Stochastic flow accumulation | Particles follow the gradient and deposit flux; an analytic normalisation gives steady state. No D8/Rho8 streaks. Use it for flow outputs and frozen discharge. Global (prepare at S), with hashed seeds and fixed summation order. | McDonald and Cordonnier, 'Stochastic Geomorphological Transport for Terrain Erosion Simulation' (venue to check). Reference code erosiv/geotransport is MIT (confirm upstream). | terrane-core ops::flow | M3 | H | M |
| L7 | Procedural erosion filter | A pointwise filter: per octave, gullies are stretched along the gradient accumulated so far. Branching follows big shapes at every scale. No simulation, no halo, fast previews. | Clay John, shadertoy MtGcWh (MIT, 2020; confirm header on the page); Rune Skovbo Johansen 2025 articles (method from text only, the shader is MPL-2.0); Tricard et al. 2019 phasor noise. | rock (N07) next to Gully Carve | M3 | H | M |
| L8 | Dendry dendritic pattern | A local, multi-scale function that returns distance to a branching tree. River-network valleys or ridges with no global solve. Fits halo-0 tiles. | Gaillard, Benes, Guerin, Galin, Rohmer, Cani 2019, 'Dendry' (ACM I3D). The paper has pseudocode. | basic (N01) Noise kind or landform | M3 | H | M |
| L9 | Point stamping (crater, island, volcano fields) | Stamp a shape or any height input at scattered points or along a path, size and depth from point values. Blend max (order independent) or add (fixed order). | Own design; Bridson 2007 Poisson disk; Terrane hash-grid scatter and Landform shapes. | landform (N02) or compose (N08) | M3 | H | M |
| L10 | Adaptive mesh and GLB export | Simplified triangle mesh with a max-error setting (few triangles on flat ground), UVs, optional textures. Write binary glTF. Ties in greedy insertion must break deterministically. | Garland and Heckbert 1995 (CMU-CS-95-181); fogleman/hmm (MIT); glTF 2.0 spec; gltf crate already a dependency. | build/export (B2) + Output | M3-M4 | H | M |
| L11 | Per-node time in the UI | Show last eval time, run count and errors per node on the card, in the inspector, and sorted in the Outline. Core data exists already. | Own design. | app-core engine_bridge + panels | M3 | M | S |
| L12 | Histogram behind range sliders | Draw the input value histogram behind Remap, Clamp and Band Select ranges. | Own design; standard levels dialog. | terrane-ui-kit + inspector | M3 | M | S |
| L13 | Replace node, copy/paste all params, node notes | 'Replace with...' keeps compatible links as one undo step. Copy and paste all params between nodes of one type. A short note per node (new serde-default field in NodeDoc). | Own design. | graph panel + app-core (Edit::Custom) | M3 | M | S |
| L14 | Switch, Reroute, Send/Receive | Switch picks input A or B (or by index). Reroute is a wire dot. Send/Receive is an in-graph hidden link; it must still pass cycle checks. Labels need approval. | Own design (generic node-editor patterns). | basic (N01) + graph panel | M3 | M | S |
| L15 | Seed variants in one build | `terrane build --variants N`: one folder per variant with outputs and a project copy with that seed. | Own design. | terrane-cli + Build tab (B4, A9) | M3 | M | S |
| L16 | Compact graph spec for scripts | `terrane nodes` already prints JSON. New part: a compact spec (nodes, links 'node.port', outputs) plus validate, turned into a .terrane project. | Own design. | terrane-cli | M3 | M | S |
| L17 | Talus-limited fill (eikonal) op | Grow heights out from seeds with a max slope: h(p) = min over seeds of h(q) + talus * dist. For banks, scree aprons, valley fill. Use fast marching with fixed tie-breaks or a parallel sweep; cap reach or run in prepare. | Sethian 1996 (PNAS 93(4)); Zhao 2005; Detrixhe, Gibou, Min 2013 (JCP). | terrane-core ops | M3 | M | S |
| L18 | Output-adjust block (pointwise only) | Optional collapsed group on height nodes: invert, gain, gamma, remap, clamp, lerp with the primary input. No smoothing (it needs a halo). Not on volume-rule Surface nodes. Additive to the frozen contract. | Own design; textbook maths. | terrane-core evaluator + inspector | M3 | M | M |
| L19 | Previews on node cards | Toggle a small preview per node: grey, colour ramp, hillshade, histogram, slope-versus-elevation density. Cached textures, hidden at low zoom. | Own design; Strahler 1952 hypsometry. | graph panel | M3 | M | M |
| L20 | Make Seamless | Make any field tile in x and y: cross-fade borders, or a minimum-error cut and stitch. Global node. | Efros and Freeman 2001, 'Image Quilting' (SIGGRAPH). | compose (N08) or form3d | M3 | M | M |
| L21 | Poisson blend and cliff amplification | Merge two terrains with matching slopes across the seam. Amplify gradients above a threshold and re-integrate to make real cliffs. Global solve in prepare. | Perez, Gangnet, Blake 2003, 'Poisson Image Editing' (SIGGRAPH). Multigrid exists in contour.rs:240. | compose (N08) | M3 | M | M |
| L22 | More noise kinds (second set) | Anisotropic Gabor noise, phasor stripes, wavelet noise. For layered rock, wind streaks, dunes. | Lagae et al. 2009 (SIGGRAPH); Tricard et al. 2019 (SIGGRAPH); Cook and DeRose 2005 (SIGGRAPH); iq clGyWm (MIT). | basic (N01) Noise kinds | M3 | M | M |
| L23 | Droplets with discharge and momentum maps | Keep discharge and momentum maps across rounds. Particles couple to mean flow, so rivers form, widen and meander. Halo grows with rounds. | Nicholas McDonald, blog posts 2020 and 2023 (nickmcd.me). Do not read soillib (LGPL-3.0). | erosion (N11) droplets | M5 | M | M |
| L24 | Example graph per node, rendered into docs | One tiny example project per node type. A CLI command renders it into the node reference; CI runs them as smoke tests. | Own design. | terrane-cli + packs (D3) | M4 | M | M |
| L25 | USD scene export | A .usda text stage: terrain mesh, plant and fragment points, road and river curves. No USD library needed. | OpenUSD spec (openusd.org). | build/export | M4 | M | M |
| L26 | Quilting resynthesis | Expand or reshuffle a real DEM from its own patches. Hashed patch choice, fixed order. | Efros and Freeman 2001; Guerin, Digne, Galin, Peytavie 2016 (CGF 35(2)). | form3d (N10) or import | M5 | M | L |
| L27 | Strata per block | Rock Layers cell mode: each Voronoi block gets its own strata offset and tilt. Must keep the volume rule. | Own design. | surface (N06) | M5 | L | S |
| L28 | Drag-to-create registry sweep test | A test over every output kind and node type: quick-add offers only compatible nodes; auto-connect is deterministic. | Own design. | graph panel tests | M3 | L | S |
| L29 | Road network between several points | Grow a network that links towns by size and reuses roads when the detour is small. | Molinero and Hernando 2020 (arXiv:2001.08180); Galin et al. 2011 (CGF 30(7)). | route (N04) | M5 | L | L |
| L30 | Shallow-water flow (virtual pipes) | Time-stepped water depth, velocity and wet masks. CPU reference first, GPU after (rule 12). | Mei, Decaudin, Hu 2007 (Pacific Graphics); Stava et al. 2008 (SCA); O'Brien and Hodgins 1995. | water (N12) | M5 | L | L |
| L31 | Live link to Blender | Stream the viewed height and colour to a Blender add-on on each update. Bind to 127.0.0.1 or a Unix socket only. First step: auto-export to a watched folder. | Own design. | Output node + add-on | M5 | L | M |

### Evidence per idea

- **R1 River Channel seam fix (verify first)**: terrane-pack-water/src/river.rs:619-633, :478, :487-493; terrane-core/src/ops/sdf.rs:230-236. Plan text of 3.12 ('interpolated along arc length') must change too.
- **R2 Frequency Bands (band equalizer)**: Hesiod node_factory.cpp:369; HighMap filters.hpp:2958. No match in Terrane.
- **R3 Mask Morphology node**: Hesiod node_factory.cpp:145, 206, 292, 332, 360; HighMap morphology.hpp:173, :489.
- **R4 Nonlinear hillslope creep**: HighMap erosion/deprecated.hpp:128-150 cites Roering2001. Terrane: no 'creep' in packs; deposit_smooth.rs:6-9.
- **R5 Coastal Fetch data map**: HighMap hydrology/hydrology.hpp:1198; Hesiod node_factory.cpp:183 (WIP).
- **R6 Landform classes and terrain metrics**: HighMap features/terrain_features.hpp:~44; local_metrics.hpp:159-172, :337, :555-560; Hesiod node_factory.cpp:274-275, 279, 345, 394.
- **R7 Noise octave fade by pixel size**: Terrane fbm.rs:55-62 (cost per octave), noise.rs:43-46 (fixed octaves). Hesiod override_export_nodes_settings.cpp:64-74 uses a crude resolution/128 rule.
- **R8 Adaptive MFD exponent**: Terrane routing.rs:344 (fixed p). HighMap hydrology.hpp:372-376, :476-483.
- **R9 Bedrock floor and painted outlet mask**: Hesiod docs HydraulicParticle.md (bedrock rows); Terrane hydraulic.rs:176-181, stream.rs:207-208.
- **R10 Flood tools: from a point, to a level, from a mask**: Hesiod node_factory.cpp:228-231, 396-399; docs WaterDepthFromMask.md.
- **R11 Path Roughen (fractal and meander)**: Hesiod docs PathFractalize.md, PathMeanderize.md. Terrane meander only inside River Channel (water/src/meander.rs).
- **R12 More noise kinds (first set)**: HighMap coherent_noise.hpp:360, :412, :556, :1220. Terrane noise.rs:13-19.
- **R13 Extra selectors and multi-scale curvature**: Hesiod docs Select*.md; HighMap selector.hpp:579. Terrane curvature.rs:3, :148 (one scale).
- **R14 New Landform kinds (real gaps only)**: Hesiod node_factory.cpp:146, 148, 161, 316, 393; HighMap primitives/geo.hpp:90, :347, :402, :993. Terrane shape.rs:12-67.
- **L1 Splat map and normal map export**: Hesiod HeightmapToRGBA.md, node_factory.cpp:252; HighMap export/image.hpp:260-288. Terrane PLAN.md:28 (linear colour), :772.
- **L2 Per-node presets**: Hesiod docs user_manual/node_settings/presets.md. Terrane presets only in terrane-pack-rock/src/presets.rs.
- **L3 Coastline Shaper**: Hesiod node_factory.cpp:181-182; HighMap erosion/coastal_erosion.hpp:12, :57. Terrane bodies.rs:168.
- **L4 Uplift-driven mountain growth**: HighMap hydraulic_erosion.hpp:96-145. Terrane hydraulic.rs:176-181 has no uplift.
- **L5 Random receivers per iteration**: Terrane stream.rs:209, :231-248. HighMap kernels/erosion/hydraulic_schott.cl:14-20, :57-60.
- **L6 Stochastic flow accumulation**: HighMap hydrology.hpp:326-330; THIRD_PARTY_LICENSES.md:336-347.
- **L7 Procedural erosion filter**: HighMap hydraulic_erosion.hpp:473-490. Terrane gully.rs:1-20.
- **L8 Dendry dendritic pattern**: HighMap coherent_noise.hpp:43-80; Hesiod node_factory.cpp:200 (WIP).
- **L9 Point stamping (crater, island, volcano fields)**: Hesiod node_factory.cpp:197, 249, 267, 268, 370; HighMap authoring.hpp:634.
- **L10 Adaptive mesh and GLB export**: Hesiod export_asset.cpp:73-88. Terrane PLAN.md:830 (OBJ/PLY grid only).
- **L11 Per-node time in the UI**: Terrane eval/request.rs:255-279 (StepTiming), preview.rs:62-77. Hesiod node_runtime_info.hpp:19-33.
- **L12 Histogram behind range sliders**: Hesiod setup_histogram_for_range_slider.cpp:28-38.
- **L13 Replace node, copy/paste all params, node notes**: Hesiod graph_editor.cpp:279-311; node_context_menu.cpp:60-68. Terrane graph.rs:24-38, edits.rs:55-62.
- **L14 Switch, Reroute, Send/Receive**: Hesiod docs Toggle.md, Thru.md, core_concepts/broadcast-receive.md.
- **L15 Seed variants in one build**: Hesiod docs bake_and_export.md:14, :48-54. Terrane PLAN.md:817.
- **L16 Compact graph spec for scripts**: Hesiod docs guides/batch-headless.md; batch_mode.cpp:330.
- **L17 Talus-limited fill (eikonal) op**: HighMap filters.hpp:364-372. Terrane ops/distance.rs (unweighted only).
- **L18 Output-adjust block (pointwise only)**: Hesiod post_process.cpp:243-272; pre_process_mask.cpp:166-181.
- **L19 Previews on node cards**: Hesiod data_preview.cpp:104, :240-262.
- **L20 Make Seamless**: Hesiod node_factory.cpp:283-284; HighMap boundary.hpp:200.
- **L21 Poisson blend and cliff amplification**: Hesiod node_factory.cpp:152, 328; HighMap blending.hpp:253, filters.hpp:2735.
- **L22 More noise kinds (second set)**: HighMap coherent_noise.hpp:178-194, :634, :879; Hesiod node_factory.cpp:238, 314, 401.
- **L23 Droplets with discharge and momentum maps**: HighMap hydraulic_erosion.hpp:379-398. Terrane droplets.rs:1-25.
- **L24 Example graph per node, rendered into docs**: Hesiod data/examples/*.hsd (258 files); batch_mode.cpp:341.
- **L25 USD scene export**: HighMap export/scene.hpp:25-60; Hesiod export_scene.cpp:70-86.
- **L26 Quilting resynthesis**: Hesiod node_factory.cpp:324-326; HighMap synthesis.hpp:234.
- **L27 Strata per block**: HighMap strata_erosion.hpp:169, :228, :312.
- **L28 Drag-to-create registry sweep test**: Hesiod check_port_links.cpp:85.
- **L29 Road network between several points**: HighMap roads.hpp:18-30.
- **L30 Shallow-water flow (virtual pipes)**: HighMap hydrology.hpp:1269-1277.
- **L31 Live link to Blender**: Hesiod bridges/blender/blender_streamer.cpp:15-48 (listens on all interfaces, line 45; do not copy that).

### Corrections made during checking

- Dendry authors are Gaillard, Benes, Guerin, Galin, Rohmer, Cani (I3D 2019), per `HighMap/docs/bib/references.bib:252-256`.
- Hesiod does have a splat map node (HeightmapToRGBA). Terrane can still lead with weight normalisation and engine presets.
- Per-node timing data already exists in Terrane core (`StepTiming`); only the UI is missing.
- `terrane nodes` already prints the registry as JSON; only the compact graph spec is new.
- Moving the stream-power prepare step to the GPU conflicts with PLAN.md:317. It is not proposed.
- Fast sweeping is not parallel by rows. Use fast marching or Detrixhe et al. 2013.
- Several ideas need Global locality: k-means, area removal, Make Seamless, Poisson blend, stochastic flow.

## 5. Name overlaps

Six approved Terrane labels are exactly the same as Hesiod node names. All six are generic words that many tools use.

| Terrane label | Type id | Hesiod name (node_factory.cpp) |
|---|---|---|
| Clamp | `basic.clamp` | Clamp (node_factory.cpp:159) |
| Constant | `basic.constant` | Constant (:193) |
| Remap | `basic.remap` | Remap (:333) |
| Path | `path.path` | Path (:302) |
| Path Resample | `path.path_resample` | PathResample (:307) |
| Slope | `datamaps.slope` | Slope (:361) |

Proposed action: keep all six. They are plain descriptive words, not brand names. Do not add 'Hesiod' to `tools/names/deny.txt` now: the scan covers docs, so this review would fail CI. If you want it on the list, move this review out of the repository first. New labels from this review (for example Frequency Bands, Mask Morphology, Coastal Fetch, Coastline Shaper) need your approval in names.md. Do not use Hesiod's own label 'Spectral Equalizer' (node_factory.cpp:369); this review proposes 'Frequency Bands' instead.

## 6. What Terrane does better (keep it)

- Determinism: the same result for any tile size, thread count and backend. Hesiod's GPU flow uses unordered atomics.
- Scale: the 256K tiled scheme with prepare at S. Some Hesiod nodes still need the full array in memory (`Hesiod/docs/user_manual/bake_and_export/bake_and_export.md:26`).
- GPU correctness: every wgpu kernel has a bit-exact CPU reference and a conformance test (rule 12).
- Erosion core: implicit stream power with deposition, labelled priority-flood, Rho8/MFD, Beyer droplets, Paris 2019 aeolian. These match or beat HighMap's older models.
- Volume-preserving surface nodes (ops::volume). Hesiod has no such rule.
- Colour: linear Rec.709 pipeline, palette library, Photo Gradient with k-means++.
- Approved names and a deny-list test, so no label clashes with other products.
- Security: Terrane should keep local links bound to 127.0.0.1. Hesiod's Blender bridge listens on all interfaces.
