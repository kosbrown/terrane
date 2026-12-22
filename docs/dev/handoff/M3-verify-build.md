# Handoff M3 verify build (adversarial verifier, lens "build")

Real builds through the release CLI (`terrane build / plan / bench / convert / cache / spec`,
`--variants`, headless, no GPU) on fixtures made with `terrane spec make` from the canyon chain
(`tests/fixtures/m2/chain-canyon.terrane`: Noise > Landform gorge > Rock Layers > Step Terraces >
Gully Carve > Palette Map, plus two Band Select masks) with one Output node per format: PNG 8/16,
RAW r16/r32, TIFF f32, EXR f16/f32, WebP, OBJ, PLY mesh with a water mask, GLB adaptive mesh with
texture, Splat RGBA, Normal map, and (after the fix below) tile sets of PNG16 (1025 shared edge),
r32 (`{name}_x{x}_y{y}`, rows north up) and RGBA TIFF. Every file was read back with independent
readers (numpy, Pillow, tifffile, OpenEXR, pygltflib in a scratch venv), not with Terrane code.

## Checked and correct

- 1024 direct: PNG16 / r16 (measured range) / TIFF f32 / EXR f32 against the f32 RAW: errors within
  half a quantisation step, TIFF and EXR bit-equal. WebP mask = PNG mask. Slope mask agrees with
  a numpy slope classification (99.9 %). Normal map (OpenGL) against numpy normals: max 0.004.
  Splat weights sum to 255. GLB: every vertex on the pixel-centre grid with the exact height, no
  degenerate or downward triangle, projected area = the grid's, sampled vertical error <= the
  Max Error (2.0 m), no cracks between mesh tiles (no open edge inside the mesh at 4096).
- 4096 (tiles 2048, budget 5 GiB): every PNG16 / r32 / RGBA TIFF tile equals the window of the
  single file; no seam in a hillshade of the reassembled tile set or at the tile corner.
- 16384 tiled (`b16`: Noise > Landform, outputs PNG16 16384, r16, PNG16 tile set 1025 shared):
  complete in 114 s (estimate 47 s), peak RSS 3.7 GB with `--mem-budget 2G`, peak scratch
  1.07 GiB (estimate 3.0 GiB), 256 tiles equal to the single PNG, r16 = PNG, no step at the
  2048/4096/8192 tile and block borders (mean |dx| across the border = neighbours').
- Variants (`--variants 3`): different seeds, deterministic from run to run, and each variant's
  saved project rebuilds bit-equal. `spec from` > `make` > `from` is stable. `convert` r32 > TIFF
  f32 bit-equal, r32 > PNG16 = the build's PNG16, r16 tile sets with shared edges.
- Uninterrupted builds are deterministic (manifest blake3 equal run to run).

## Fixed (commits "M3 verify build: ...")

1. **The Tiles layout was refused by every build** (`PlannedOutput::unavailable`: "the tile-set
   writer ... is not part of this build yet") although B3's writer exists and the node offers the
   layout. Wired in `build/export.rs` (`write_tile_set`, `tile_format`): `StoreSource` on the
   scratch store, `export_tile_set` in the build's pool and IO threads (`ExportSource::threads`,
   set in `driver.rs::export_all`), each tile listed in the manifest with `col,row,x,y,w,h`, the
   node and the range. Tests: `tile_sets_reassemble_to_the_single_file` (core),
   `tile_layout_builds_a_shared_edge_tile_set_equal_to_the_single_file` (CLI).
2. **Colour TIFF was refused** though the node offers it (`Tiff` + `Color` + `u8`): written as
   RGBA8 (single file and tiles).
3. **Path traversal**: an Output `name` (or `naming`) such as `../escaped` wrote the files
   outside the output folder, then failed at the manifest. `OutputSettings::from_params` now
   refuses `/`, `\`, NUL and `..`; `planned_output` refuses every unwritable output at plan time
   (before the sweep, not after hours of evaluation). Tests in export.rs and
   `an_output_name_with_folders_is_refused_before_the_build` (exit 1, nothing written).
4. **Disk preflight never refused for a relative output folder** (the default when the project
   path is relative): `free_disk_bytes` walked up to the empty path and returned `None` ("free
   unknown"). Now measured in the working directory; test in estimate.rs.
5. **OBJ disk estimate** counted binary-PLY bytes (46 per vertex); OBJ text measured 133. New
   `OBJ_VERTEX_BYTES` / `OBJ_TRIANGLE_BYTES` upper bounds (plan.rs), test
   `obj_meshes_are_estimated_as_text`.
6. `terrane spec make` printed each problem of a refused spec twice (`spec.rs`, HL16's file:
   one line moved). Test `spec_make_reports_each_problem_once`.
7. Test added: `a_resume_after_a_kill_inside_a_block_equals_an_uninterrupted_build` (journal
   cut inside a block: verified tiles skipped, the rest written). A change that made a resume
   request the whole block was committed and then reverted: it did not change the result below.

Edits outside B2/B3/B4 files: `crates/terrane-cli/src/cmd/spec.rs` (HL16), one line.

## Not fixed (for the owners)

- **Resume is not bit-equal on the canyon chain** (B2 saw the same at 2048). Uninterrupted
  builds are deterministic, but after a SIGINT/SIGKILL and `--resume`, layers downstream of a
  Halo node (Palette Map colour, Band Select masks, meshes using them, the GLB texture) differ in
  the world-border tiles (colour up to 15/255, slope mask up to 255 at a few hundred pixels).
  Height layers are equal. A layer recomputed *in full* in the resumed process (GLB texture,
  node 19) differs from the same node's layer in the same build (colour.png, node 13), so the
  result depends on what the process evaluated before (engine cache history), not on the
  request. The node at the origin is Step Terraces (surface pack, Pull, volume rule): tiled
  (256) against direct it differs by up to 3.0 m (0.47 % of the range; rule 3 allows 1e-5),
  smoothly, near the world border (`ops::volume::preserve` edge-clamps `d` where the input does
  not cover the halo). The conformance tile set-up (3 x 3 tiles at an odd offset) does not touch
  the world border. The noise+landform chain at 16K and the height chain resume bit-equal.
- **Time estimate far too low**: 1024 canyon (17 layers) 1.3 s estimated / 22 s measured; 4096
  25x (16 s / 397 s); 16K noise+landform 2.4x (47 s / 114 s). Causes: declared `ns_per_px` far
  below measured (bench: Noise 322 against 50, Rock Layers about 4200 against 150, Step Terraces
  1070 against 80, Landform 1190 against 240), most chain nodes run on about one core (1024:
  user 4.4 s, wall 6.6 s with 4 threads), and every Halo consumer evaluates its Pull upstream
  again on the padded region (exact-region cache): one slope mask doubles the build (8.6 s to
  16.7 s).
- **Memory above the budget**: 4096 canyon with `--mem-budget 5G` peaked at 7.4 GB (plan:
  5.4 GiB); 16K with 3G at 4.7 GB, with 2G at 3.7 GB (the store's RAM cache and node-internal
  memory are not charged). Without `--mem-budget` the default budget is half the RAM, so on this
  shared machine the 16K build was OOM-killed twice (cgroup shared with other agents' evals);
  the plan printed "peak 2093 MiB". The first 4096 run (old binary, no budget) was killed at
  9.4 GB during export.
- The build manifest does not carry B3's `info["tile_set/<name>"]` grid summary (each tile has
  its placement in `meta`).
- `bench` and the plan's per-node costs disagree by up to 28x (see above).

## Images (scratchpad, not committed)

`/tmp/claude-0/s/877358074559/scratchpad/m3/m3-build-*.png`: 4096 tile-set hillshade, tile
corner, colour, normal map; 16K height and block-corner hillshade; seed variants; Step Terraces
tiled-minus-direct difference; the slope-mask difference of a resumed build.

## Test commands

```sh
tools/agent-env.sh VB headless -- cargo test -j 2 -p terrane-core --lib -- build::
tools/agent-env.sh VB headless -- cargo test -j 2 -p terrane-cli --no-default-features \
  --test build_cli -- tile_layout an_output_name spec_make
```
