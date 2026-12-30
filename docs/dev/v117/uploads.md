# Terrane 1.1.7: uploads of height and colour to the GPU

Source: wt-120 at 815f8ff (committed code). Nothing was built or run. RB = crates/terrane-app/src/render_bridge.rs,
R = crates/terrane-view/src/renderer.rs, P = crates/terrane-view/src/pages.rs. MB = 1,000,000 bytes.
"Proved" = read in the code and calculated with the layout rule. "Measure" = not known from the code.

## What 1.1.5 repaired
The memory rule of the engine result cache and builds (CHANGELOG 1.1.5). Its merge (be41a1f) does not touch
crates/terrane-view or render_bridge.rs. So nothing of this topic is repaired. The crash folder has no upload numbers.

## The path of one preview rung (proved)
1. Ladder 256, 512, 1024, 2048, 4096, 8192 up to the cap (terrane-core/src/eval/preview.rs:35, :45). Start cap 1024
   (terrane-app-core/src/state/prefs.rs:263). A drag stops at 512 (preview.rs:37). Each rung is a new world pixel size.
2. RB:1770 take_rung (Arc clones only, cheap) -> show_rung_of RB:1875 -> job prepare_scene_draped RB:764.
3. Job: heights copied with exaggeration (RB:773), colour drape (RB:780), pyramid (P:377), picker (RB:814), pages (RB:643, P:319).
4. UI thread: set_terrain_layout R:1153 makes a new texture, because px and w x h changed. Then upload_some RB:2097.
5. Colour job after the last height page (RB:1971, RB:1990) -> Scene::color_pages RB:661 -> set_color_page R:1305.
6. Light maps job -> set_light_maps R:1354 (R8, exact size, so small).

Page size is always 2048 + 2 x 2 gutter (P:44, R:113, R:129). EVERY level (down to 256 px) gets a full layer, and
extract_page fills all texels outside the level with the edge pixel (P:319-350). write_layer sends all of it (R:1254-1262).
One page = 2052 x 2052 x 4 = 16,842,816 bytes, for height (R32Float) and for colour (Rgba8).

## Bytes per rung (square world, no water; proved)
| rung | layers now | height now | useful | proposed page | layers | height proposed |
|---|---|---|---|---|---|---|
| 256 | 1 | 16.84 MB | 0.26 | 256 | 1 | 0.27 |
| 512 | 2 | 33.69 | 1.31 | 512 | 2 | 2.13 |
| 1024 | 3 | 50.53 | 5.51 | 512 | 6 | 6.39 |
| 2048 | 4 | 67.37 | 22.28 | 512 | 22 | 23.43 |
| 4096 | 8 | 134.74 | 89.39 | 512 | 86 | 91.59 |
| 8192 (hardware) | 24 | 404.23 | 357.83 | 1024 | 87 | 367.76 |
Colour pages double each number. Colour comes with the Color layer when a colour belongs to the height, or with a flat output.

## Bytes per edit = all rungs of the ladder (proved, upper limit: a rung that comes while another prepares can be skipped, RB:1881)
| cap | height now | height + colour now | height + colour proposed | factor |
|---|---|---|---|---|
| 512 (= one step of a drag at any higher cap) | 50.5 MB | 101.1 MB | 4.8 MB | 21 |
| 1024 | 101.1 | 202.1 | 17.6 | 11.5 |
| 2048 | 168.4 | 336.9 | 64.4 | 5.2 |
| 4096 | 303.2 | 606.3 | 247.6 | 2.4 |
The same number is also: CPU page vectors made in jobs, staging memory (wgpu makes one new staging buffer per write_texture,
wgpu-core-30.0.2/src/device/queue.rs:998 and :1013), and texture memory allocated new. Live terrain textures at rung 2048 with
colour: 134.7 MB -> 46.9 MB; at 1024: 101.1 -> 12.8 MB. While layouts change, old textures live until the GPU has finished with them.
Frames: one 2052 page is the full budget of a frame (RB:95, :2099), so 1024 needs 3 frames of height + 3 of colour,
2048 needs 4 + 4. Proposed: 1024 = 1 + 1; 2048 = 2 + 2 (15 pages of 516 x 516 fit in one frame).

Tiled 8192 rung, hardware, tile 2048 (terrane-core/src/eval/tiled.rs:66):
seed 24 pages (404 MB, RB:1718) + tiles 100 page uploads (1,684 MB, RB:878) + final rung again 24 pages (404 MB, RB:1920)
= up to 2.49 GB of height. 64 % of the tile part is for neighbours that only need a 2-texel gutter:
4 tiles inside touch 9 pages each, 8 at edges 6, 4 at corners 4, but only 16 pages are new.
Software cap 4096: 8 + 36 + 8 pages = 876 MB. (Upper limit: a queued copy is replaced, RB:1390.)

## Items

### U1. Page size that fits the rung. Size M. FIRST.
Problem/proof: above.
Effect: 5 to 21 times fewer bytes per edit up to 2048; less video memory (and less RAM on an integrated GPU); sharp picture in fewer frames.
Repair: new P constructor `TerrainLayout::fitted(region, max_page_px, max_texture_px)`:
 page = next power of two of the long side of the finest GPU level, clamped to 256..512, never above max_page_px;
 then double while page_count > 256 (portable limit of texture array layers) and page < max_page_px.
 Use it at the 4 places that must agree: R:1154, R:1295, RB:791, RB:1687. Keep `new` for tests. The shader reads the page size
 from globals.terrain.w (R:1853, shaders/terrain.wgsl:80, :109, :319), so NO shader change. 512 / BLOCK_PX 64 = 8, so NodeRanges works.
 upload_some RB:2097: remove the 4-pages limit (UPLOADS_PER_FRAME RB:91), keep the texel budget; else 22 small pages need 6 frames.
 Cheap first part if risk must be lower (S): page = next power of two up to 2048, no 512 cap. It gives 256/512/1024 (cap 1024 edit:
 height 101.1 -> 15.1 MB) but 2048 stays at 67.4 MB.
 Not proposed: write only the used rectangle of a 2052 layer. Upload would be 22.4 MB at 2048, but memory stays 67.4 MB and wgpu
 clears a whole layer before the first partial write (queue.rs:943-963).
Risk: no terrain value changes (view only). Pixels can differ by 1/255 at page edges; test
 render_across_page_boundaries_equals_single_page_render (crates/terrane-view/tests/render.rs:136) already demands <= 1.
 More, smaller write calls: 22 in place of 4 at 2048, 86 in place of 8 at 4096; driver time per call must be measured.
 512 gives a limit in layers: 4096 square = 86; 8192 square goes to 1024 = 87; long strips are covered by the doubling loop.
Tests: table test of fitted() for 16x16, 256..16384, 2048x128, 262144x16: layers <= 256, bytes <= today, power of two;
 bytes per rung through U2 equal the table; image page 2048 against fitted at 1024 with colour (max 1/255);
 change gpu_large_pages_upload_over_several_frames (RB:3835), which counts 1028 px pages; run the viewport goldens.
Measure: U2 counters; ms of upload_some on lavapipe at 1024, 2048, 4096 before and after; peak RSS of app-start + 20 edits.
New word: none.

### U2. Count uploads. Size S. WITH U1, before it for the "before" numbers.
Problem: no counter of bytes, writes or live texture memory exists; BackendStatus has only pages (panel-viewport/src/backend.rs:57).
Repair: UploadStats {height, colour, light, overlay bytes; writes; textures made; bytes made; live terrain bytes} in ViewRenderer. Count in
 write_layer R:632 and texture R:610 (free functions: give them the counter) and modes::texture_2d (terrane-view/src/modes.rs:399);
 expose in BackendStatus and the debug report (terrane-app-core/src/debug/report.rs:120).
Risk: none. Tests: exact bytes for rungs 512 and 1024. New words (Debug mode only): "3D view: sent to the GPU 17.6 MB, textures 12.8 MB".

### U3. Do not send unchanged pictures again. Size M. SECOND.
Problem: each preview request sends all its rungs again, also when results came from the cache as the same data: an edit to a node that
 is not before the viewed one, view the same node again, undo to a cached result.
Proof: affects_preview is by edit type only, not by place in the graph (terrane-app-core/src/edits.rs:214, state/mod.rs:614-625);
 request_preview has no "same request" test (engine_bridge.rs:792-857); the new generation makes a new RungKey, so show_rung_of
 prepares and uploads (RB:1876-1881). The picture also goes back to 256 px first and then becomes sharp again.
Repair: in RB keep for the shown ladder, per res, Weak pointers of height and drape + port + exaggeration bits. If a new rung of res r has the
 same pointers as the shown ladder had at r, only update shown_key and keep the sharp picture. A rung with other data is shown as today.
 A pointer match is safe (results are immutable Arcs). Water and overlay data (`also`) go on as today, but their key must be
 checked in the same way. Do NOT use node_signature to skip the request itself: it has no world size and no resources (engine_bridge.rs:359).
 Status generation/res must stay those of the picture on screen for scripts that wait.
Risk: no terrain change. Danger: shown_key against `fill` (RB:1884) and a failure after a kept rung; the last rung settles both.
Tests: same Arc twice at 256, 512, 1024 with new generations -> 0 bytes, no texture; other drape Arc -> upload; changed exaggeration -> upload.
Measure: must be measured: how often the cache returns the same Arc after its limit; count U2 bytes for an edit to an unrelated node
 (now 101 MB at cap 1024, expected 0). New word: none.

### U4. Tiled 8192 rung: only new texels. Size M.
Problem/proof: up to 2.49 GB for 358 MB useful (above). add_tile sends each whole page that touches the tile, gutters included (RB:878-892);
 the finished rung sends every page again (RB:1294 `self.uploads = pages`).
Repair: a) the tile sends only the pixels that changed: tile grown by 2 gutter texels, cut by page: write_texture with an origin and size
 (new R method set_terrain_page_rect beside R:1226; update NodeRanges for the blocks touched, P:526; all layers are written by the seed first,
 so no clear). b) at the end send only pages whose texels differ from what was sent (64-bit hash per page, made in the job; exact pages of the
 finest level come from the same tiles, so they are expected equal; must be measured, a retried tile can differ).
 Then: seed 404 (368 with U1) + tiles about 268 + coarser levels about 90 MB in place of 2,493 MB.
 With U1 alone the tile part is about 829 MB (196 page uploads of 1028).
 The queue replace at RB:1390 must hold rectangles and not whole pages.
Risk: seams at page edges if a gutter is forgotten. No terrain value changes. Tests: tiled fill image = direct image, bits of pages; tile bytes from U2.
Measure: small caps test as gpu_tiled_rung_fills_page_by_page (RB:3636), counters only. New word: none.

### U5. Take work off the UI thread. Size S.
Problem/proof: want_light clones the light field, up to 2048 x 2048 (16.8 MB), on the UI thread (RB:2047). set_light_maps on the UI thread
 clones each map once more (terrane-view/src/lighting.rs:148) and converts f32 to u8 (R:1354-1364; call in RB apply_light RB:1349).
 AO and shadows are on at start (panel-viewport/src/view_tab.rs:206), so this is each rung that stays: up to 50.3 MB of copies at 2048,
 12.6 MB at 1024.
Repair: move Arc<Scene> into the light job and borrow the field there; make LightMap::from_field in the job; Done::Light carries
 Option<LightMap>; add ViewRenderer::set_prepared_light_maps. from_field: borrow (Cow) in place of f.clone(). MaskImage::from_field clones twice
 (terrane-view/src/overlay.rs:34 + lighting.rs:148), same Cow.
Risk: none, same bytes. Tests: LightMap bytes equal; the existing light map GPU test. Measure: ms of pump() for the frame that takes the light maps.

### U6. Fewer copies in the prepare and colour jobs. Size M.
Proof for a 2048 rung with colour (N^2 = 4.19 M; height 16.8 MB; colour has 4 channels = 67.1 MB, terrane-core/src/field.rs:34):
 | copy | place | MB | needed |
 |---|---|---|---|
 | colour clone on the same region | RB:780 -> terrane-core/src/eval/resample_adapter.rs:56 | 67.1 | no, borrow the Arc |
 | the same colour cloned again | RB:800 | 67.1 | no, Cow |
 | height clone at start of the pyramid | P:384 | 16.8 | no, take it by value |
 | clone of each level | P:399 | 22.4 | no, move it and read the last one |
 | picker height clone | terrane-light/src/pick.rs:77 | 16.8, stays in memory | no, Arc<Field> shared with the level |
 | RGBA clone | RB:671 | 16.8 | no, borrow |
 | RGBA to a 4-channel f32 field, new for EACH coarser level | RB:674 | 3 x 67.1 = 201.3 | once = 67.1 |
 Avoidable: about 341 MB of copies at 2048 (about 85 MB at 1024, less one level). At 4096: four times that, and more for the extra level.
 extract_page copies texel by texel with a clamp for each (P:336-347); use one row copy for the inner part and fill the edges.
 height_page of a 1-channel field already has no second copy (P:356).
 exact page clone: Scene::height_pages makes all pages before the first upload; with U1 this is small, so leave it.
Repair: as in the table. Keep the box filter from the finest level for all colour levels (a chain of rounded bytes would change pixels).
 output_colors (RB:563) is one thread and has 3 powf per pixel: use terrane_core::ops::par rows, same formula.
Risk: none if bits stay the same. Tests: old against new bytes of height_pages and color_pages for 300 x 200, 2048 x 16, 1024 square; NaN heights.
Measure: allocation count and bytes with a counting allocator in a test, time of the job.

### U7. Keep the reference picture on the GPU when only opacity or place changes. Size S.
Problem/proof: `applied` has the rectangle and the opacity in its key (RB:1621-1632); set_reference makes a new texture and sends the picture
 (terrane-view/src/reference.rs:176-196). Up to 2048 x 2048 x 4 = 16.8 MB for each step of the slider or each move
 (REFERENCE_CAP RB:219; slider: panel-viewport/src/tools/reference.rs:446).
Repair: ReferenceLayer keeps the Arc of its pixels; when Arc::ptr_eq, only set rect and opacity (they are in the uniform). Do not invalidate the
 bind group then (R:1455-1465).
Risk: none. Tests: two sets with one Arc = one texture made; image with the new opacity equals a fresh one. Measure: U2 overlay bytes for 20 steps:
 336 MB -> 16.8 MB.

### U8. Reuse textures between rungs. Size M. ONLY after a measurement on real GPU hardware.
Problem/proof: layouts differ at each rung, so R:1171 makes new height, colour (R:1321) and page-table textures: 3 rungs x up to 2 big textures per
 edit, and in a drag 256 and 512 change places all the time. clear_color_pages drops the colour texture (R:1343) for each new scene.
Repair: a pool keyed by (format, texels, layers), at most one spare for each and 64 MB in all; take on set_terrain_layout, put back the old one.
 Old contents are never shown: the page table is -1 until a page is sent (R:1184). `colors.is_some()` is also a flag for the shader
 (flags.z), so split it into a texture and a bool.
Risk: spare memory; with U1 the need may be gone (all rungs to 1024 are 8.8 MB). Measure: textures made per edit (U2), and on the user's PC
 the GPU memory over 100 drag steps. This machine cannot show driver effects.

### U9. Exaggeration in the shader. Size L. Not for 1.1.7.
Each slider step prepares and sends the whole top rung again: set_view clears shown_key (RB:1933) and heights are multiplied on the CPU (RB:775).
It touches picking, light maps, water and node ranges, so the risk is high. U1 makes each step 3 to 8 times smaller already.

## Not a problem
- take_rung each frame: Arc and small Vec clones. - Card pictures: 128 px, inspector pictures: 64 px, sent only when they change.
- Light maps and water use exact sizes (R:1354; terrane-view/src/water.rs:536). Water is R32Float: 16.8 MB at 2048, new per rung.
- write of the page table: a few hundred bytes.
- extra reference copy in the panel: not used while the renderer draws it (tools/reference.rs:268).

## Must be measured (not proved)
- That uploads were a cause of the user's crash. The code proves the bytes, not the driver result.
- Time per write_texture on NVIDIA; behaviour with the AMD integrated GPU, where textures use the 31 GiB of RAM.
- How many rungs of a ladder reach the screen in a fast drag.
- GPU clears of layers that are not sent yet: wgpu must zero a layer before a shader can read it, so today likely 2 of 3 layers at 1024
  are also cleared once (from wgpu's init rule; not followed to the end).

## Order
U2 (before numbers) -> U1 -> U5, U7 -> U3 -> U6 -> U4. U8 only after a hardware measurement.
Measure script: test in render_bridge.rs without the app: with Caps::hardware() on lavapipe, show_rung for each rung of the ladder with a
drape, pump() until false, read UploadStats. Expect the two tables above exactly. Test memory: 2048 needs about 1 GB today; run alone.
