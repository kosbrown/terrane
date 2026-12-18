# Terrane: revised build plan (plan only, nothing is built)

Terrane is an original native Linux desktop app for procedural terrain design: Rust (cargo 1.97), eframe/egui with the wgpu backend, a wgpu 3D viewport, CPU (rayon) evaluation. Every run time, memory size and frame rate in this plan is an estimate. Nothing has been measured. Packages Q1a and Q1b replace the estimates with measurements.

This revision answers the two critics. The answers are listed one by one in section 11. The largest changes are:

1. Every node pack is its own crate, and every large UI panel is its own crate. Each agent works in its own git worktree with its own build directory.
2. The node contract is frozen only after a trial package (E1b) has run one node of every kind through the real evaluator, tiled and direct.
3. The contract gained: node actions, declared input regions, pixel alignment, per-input halos, refine levels for simulations, and open mask keys.
4. Every request above 4096 px is evaluated in tiles, the preview included. The tile store moved to milestone M0.
5. Simulations keep one fixed layout across preview resolutions ("stable layout").
6. Node names that the critics flagged were changed, a deny-list test was added, and the user's name approval is a gate before any pack starts.

## 0. Design choices that were in conflict, and which one won

| # | Conflict | Choice | Why |
|---|---|---|---|
| 1 | Crate layout | `terrane-color`, `terrane-core`, `terrane-testkit`, `terrane-light`, one crate per node pack under `crates/packs/`, thin `terrane-nodes`, `terrane-view`, `terrane-ui-kit`, `terrane-app-core`, one crate per panel under `crates/panels/`, `terrane-cli`, `terrane-app`, `xtask` | A half-written file in one pack or panel cannot break another agent's build. `terrane-sim` is dropped: each pack holds its own simulation kernels |
| 2 | Shared kernels | Generic kernels exist once, in `terrane-core::ops`. Packs never depend on each other | One implementation, one set of tests |
| 3 | Node contract | One contract (section 2.3): static `NodeSpec`; localities `Pointwise`, `Halo`, `Pull`, `Global`, `Vector`; Global nodes have `prepare` and a tile-phase `eval` | Smallest contract that serves every design |
| 4 | Tile seams | Exact halo evaluation. No overlap-add blending | Blending hides errors |
| 5 | Build tile size | 2048 core pixels (1024 and 4096 selectable). 256K = 16,384 tiles | Lower padding overhead for large halos |
| 6 | Tile order and intermediates | Row-major sweep. Only nodes that need it are stored as aligned tiles (section 2.5); all other chains are computed in memory per padded tile | Keeps scratch I/O small |
| 7 | Compression | Scratch: byte-shuffle + lz4_flex. Build layers: byte-shuffle + zstd 3, or u16 + zstd | Speed for scratch, size for output |
| 8 | Vector data | Data kind `Paths`, port kind `Path`, world metres | Metres match every other parameter |
| 9 | Colour field | 4 channels, linear Rec.709 RGBA. f32 in nodes; stored as 16-bit float in the cache above 4096 | Alpha is needed; halves cache memory |
| 10 | Simulation mask bundle | Data kind `Masks` (`MaskSet`) with fixed keys plus open `user.` keys | Required feature; species masks need open keys |
| 11 | Paint storage | Analytic stroke list; raster bake only by the node action "Flatten strokes" | Sharp at any resolution |
| 12 | Stack membership | Derived from `NodeSpec.primary` | One source of truth |
| 13 | Viewport tools | Driven by param kinds (`Transform2D`, `Transform3D`, `Paths`, `Paint`, `Region`) | Node authors write no UI code |
| 14 | Node-specific commands | `NodeSpec.actions` + `Node::run_action`; the inspector shows them as buttons | No pack edits app files; no app file names a pack |
| 15 | Viewport mesh | CDLOD in `terrane-view` | Handles the software-adapter triangle budget |
| 16 | wgpu dependency | Declared once in `[workspace.dependencies]` at the version egui-wgpu 0.38 uses; checked by `cargo tree -d` in CI | One wgpu |
| 17 | Widgets | Gradient editor, curve editor, layer list, table editor in `terrane-ui-kit` | One owner per file |
| 18 | Testkit | Own crate, dev-dependency only | Keeps test code out of core |
| 19 | Release profile | `panic = "unwind"` | A panicking node becomes a node error |
| 20 | Glacier and GI renderer | v1-reduced, scheduled last, first on the cut list | Complete designs exist |
| 21 | Mesh import formats | OBJ, glTF/GLB, STL. No FBX | Small readers |
| 22 | Golden compare | UI: ImageMagick `compare -metric AE -fuzz 2%`, pass under 0.5 %. Nodes: 16-bit PNG, tolerance 2/65535. `TERRANE_BLESS=1` | One rule each |
| 23 | Coarse resolution name | **context resolution G** (`profile.context_res`, default 4096, max 8192) | One concept |
| 24 | Camera render and SVG export | Node actions that write files. They are not node outputs | A camera image is not a world-grid field, so the conformance rules do not apply to it |
| 25 | Dirty-rectangle repaint while painting | Later. v1 re-evaluates at 256-512 px during a stroke | Not on the critical path |

## 1. Goals and non-goals

**Goals for v1**
1. A native Linux x86_64 app with toolbar + sidebar + inspector, following the Apple Human Interface Guidelines in layout and behaviour, custom light and dark theme, full keyboard access.
2. Terrain from an imported heightmap or generated in the app, through one node graph that is also shown as stacks.
3. Every item in the user's feature list has a node, a tool or an honest status (section 7).
4. One evaluation path serves the preview (256 to 8192), region builds and tiled builds to 262,144 x 262,144.
5. A headless core and CLI, so AI agents can build and test without a GPU (lavapipe + Xvfb).
6. A data-driven node contract, frozen after a trial, so 20 node packs can be written in parallel.
7. Delivery: tar.gz package, README, HTML explainer with diagrams, demo video recorded from the real app.

**Non-goals for v1**
- No GPU compute. wgpu draws the viewport only.
- No names or node names of existing terrain products.
- No true 3D geometry: the heightfield is 2.5D and stores no overhangs.
- No spherical topology, multi-sheet worlds, subgraphs, shortcut editor, translation, pen pressure, FBX, path tracing.
- No satellite-derived palette data.
- No complete 256K build on the development machine.
- macOS and Windows are not targets.

## 2. Architecture

### 2.1 Workspace

```
Cargo.toml  Cargo.lock  rust-toolchain.toml  clippy.toml  .cargo/config.toml
crates/terrane-color/        leaf: Oklab maths, Gradient, Palette, Library, generator, k-means
crates/terrane-core/         headless engine (depends on terrane-color)
  src/ field region world data paths points maskset params spec node ctx registry error graph variation paint
       ops/{hash,fmath,resample,pyramid,blur,gradient,distance,sdf,curve,smooth,raster,scatter,volume}.rs
       ops/flow/{priority_flood,flats,routing,streams}.rs
       noise/{value,gradient,simplex,cellular,fbm,warp}.rs
       eval/{engine,cache,budget,request,global,levels,fuse,mask_blend,resample_adapter,preview,tiled}.rs
       io/{common,image_in,image_out,raw,mesh_in,mesh_out,points_out,tiles_out,manifest}.rs
       tile/{store,codec,pyramid}.rs
       build/{profile,plan,driver,journal,estimate,export}.rs
       project/{format,migrate,resources}.rs
crates/terrane-testkit/      conformance harness, goldens, seam metrics, CPU hillshade PNG
crates/terrane-light/        CPU lighting: max pyramid, horizon scan, sun sweep, sky, bake, camera render, picking
crates/packs/terrane-pack-<name>/   one crate per pack: nodes + its own simulation kernels + tests + benches
crates/packs/terrane-pack-trial/    trial and fixture nodes (feature `trial-nodes`)
crates/terrane-nodes/        thin: calls each pack's `register`
crates/terrane-view/         wgpu viewport renderer, no egui
crates/terrane-ui-kit/       theme tokens, fonts, icons, widgets, HitRegistry (egui only)
crates/terrane-app-core/     AppState, Action, Edit, undo, Panel trait, engine bridge, automation (egui only, no wgpu)
crates/panels/terrane-panel-<name>/  graph, stack, inspector, sidebar, viewport, colors, build, shell (egui only)
crates/terrane-cli/          headless eval, build, plan, bench, render, palette
crates/terrane-app/          binary: eframe host, kittest host, render bridge, panel registration
xtask/                       cargo xtask ci | golden | package | explainer | video | bench
assets/{fonts,icons,templates,palettes}/  docs/  tests/{ui,golden,fixtures}/  tools/  requests/
```

Dependency order: `color -> core -> {testkit, light} -> packs -> nodes -> {cli, app}`; `view` depends on core; `ui-kit` on egui and color; `app-core` on core and ui-kit; panels on app-core; `app` on everything. Packs depend only on core, color and (two packs) light. Panels never depend on wgpu: the viewport panel draws through a `ViewportBackend` trait that `terrane-app` implements.

**Rules for parallel agents**
- Each agent has its own git worktree and its own `CARGO_TARGET_DIR` (set by `tools/agent-env.sh <package>`). A headless target (core + one pack) is estimated at 1-2 GB, an egui-only panel target at 2-3 GB. The directory is deleted when the package is merged. At most 8 agent targets exist at once and at most 4 agents compile at once.
- One shared target, `target-app/`, is used for crates that link wgpu (`terrane-view`, `terrane-app`). It is taken by one agent at a time through a file lock in `tools/agent-env.sh`.
- **Integrator role (package I0, standing through all milestones).** After E0a and A1 hand over, only the integrator edits: all `Cargo.toml` files, `Cargo.lock`, `terrane-nodes/src/lib.rs`, the panel registration list in `terrane-app`, and `action.rs`, `edits.rs`, `menus.rs`, `keymap.rs` in `terrane-app-core`. Other agents ask through a small file `requests/<package>.toml` (new dependency, new Action, menu entry, key binding). The integrator applies requests one at a time, merges finished worktrees and runs the full CI tier.
- Module lists (`lib.rs`, `mod.rs`) are written in full by E0a with stub modules. Owners fill module bodies; they never edit the lists. E0a also declares every bench target and dev-dependency named in this plan, with an empty stub file per bench.
- Dev profile: `[profile.dev] opt-level = 1, debug = "line-tables-only"`; `[profile.dev.package."*"] opt-level = 2`; `terrane-core`, `terrane-light`, `terrane-color` and every pack crate at `opt-level = 3` with debug assertions on. Release: `lto = "thin"`, `codegen-units = 4`, `panic = "unwind"`.
- Maths that affects results uses `ops::fmath` (wrappers over `libm`). `clippy.toml` disallows `f32::sin/cos/exp/powf/mul_add` and the f64 forms in core, light and packs.
- CI exists from E0a: `cargo xtask ci` (quick tier: fmt, clippy `-D warnings`, tests of changed crates, `cargo tree -d` wgpu check, name deny-list) and `cargo xtask ci --full` (release profile, all crates, registry-wide conformance, full parameter sets; run by the integrator at merges and nightly).

Crates (versions seen on crates.io on 2026-12-17): eframe/egui/egui-wgpu/egui_extras/egui_kittest 0.38.1, rayon 1.12, glam 0.34, bytemuck 1.25, blake3 1.8, serde 1, serde_json 1, image 0.25, png 0.18, tiff 0.11, exr 1.74, zstd 0.14, lz4_flex 0.14, tobj 4.0, gltf 1.4, stl_io 0.11, kurbo 0.13, crossbeam-channel 0.5, thiserror 2, clap 4.6, libm, half, ab_glyph, criterion 0.8, proptest. `rfd` only behind the off-by-default feature `native-dialogs`.

### 2.2 Data model (terrane-core)

```rust
pub struct Region { pub origin: DVec2, pub px: f64, pub w: u32, pub h: u32 }   // world metres, f64
pub struct WorldInfo { pub rect: DRect, pub height_range: (f32,f32), pub sea_level: f32, pub seed: u64 }
pub enum FieldKind { Height, Mask, Scalar, Vector2, Color }                     // channels 1,1,1,2,4
pub struct Field { pub kind: FieldKind, pub region: Region, pub channels: u8, pub unit: Unit, data: AlignedVec<f32> }
pub enum Data { Field(Arc<Field>), Paths(Arc<PathSet>), Points(Arc<PointSet>), Masks(Arc<MaskSet>) }
pub enum PortKind { Height, Mask, Scalar, Vector2, Color, Path, Points, Masks }

pub struct PathSet { pub paths: Vec<PathCurve> }
pub struct PathCurve { pub knots: Vec<Knot>, pub closed: bool, pub kind: CurveKind }
pub struct Knot { pub pos: DVec2, pub handle_in: DVec2, pub handle_out: DVec2, pub elevation: Option<f32>,
                  pub width: f32, pub strength: f32, pub corner: bool, pub attrs: [f32;4] }
pub struct PointSet { pub pos: Vec<[f64;2]>, pub z: Vec<f32>, pub scale: Vec<f32>, pub yaw: Vec<f32>,
                      pub class: Vec<u16>, pub color: Vec<[u8;4]> }
pub struct MaskSet { pub maps: BTreeMap<Cow<'static, str>, Arc<Field>> }
// fixed keys: snow, snow_depth, water, water_depth, fresh_water, sea, sand, sand_depth, ice, ice_depth,
//             debris, debris_depth, trees, vegetation, wear, deposit, flow
// open keys: any key that starts with "user." (for example "user.species.pine", "user.layer.2")
```

- Height is f32 metres. Mask is 0..1. Scalar is any data map with a `unit` tag. Color is linear Rec.709 RGBA; gradients interpolate in Oklab; sRGB encoding happens only at export and in the viewport.
- Axes: +X east, +Y north, +Z up. Sun azimuth is degrees clockwise from north.
- Implicit port conversions: Mask to Scalar, Height to Scalar. Everything else needs a `Convert` node. The graph canvas inserts it automatically (it finds the node by the tag `convert`) and shows an adapter mark.
- World coordinates are f64. Noise splits a position into an i64 cell and an f32 fraction. At 256K over 16 km a pixel is 6.25 cm; f32 positions would band.
- Default world: 16,384 m square, heights 0 to 4,096 m, sea level 0.
- Paths are flattened with `kurbo` at tolerance `max(0.25*px, 0.05 m)` for drawing and at a fixed 0.5 m for global work.
- Standard output names: `height`, `mask`, `flow`, `flow_dir`, `wear`, `deposit`, `sediment`, `soil_flow`, `debris`, `snow_depth`, `water_depth`, `water_type` (0 none, 1 river, 2 lake, 3 sea), `points`, `masks`.

Memory: 1K height 4 MB; 4K 64 MB; 8K 256 MB; 8K colour 1 GB as f32, 512 MB as 16-bit float; one 2048 tile 16 MiB; a padded 2720 x 2720 tile 29.6 MB per layer.

### 2.3 Node contract (draft in E0b, frozen after E1b)

```rust
pub enum ParamKind {
  Float{min,max,soft_min,soft_max,default,step,unit:Unit,log:bool}, Int{min,max,default}, Bool{default},
  Enum{options:&'static [(&'static str,&'static str)], default}, Seed, Vec2, Vec3, Angle, Color,
  Gradient, Curve1D, Text, FilePath{filters:&'static [&'static str]},
  Transform2D, Transform3D, Region,
  Paths{closed:Option<bool>, per_knot:&'static [&'static str]},
  Paint{kind:FieldKind},
  PaletteRef,
  LayerList{item:&'static [ParamSpec], inputs:&'static [&'static str]}, // several parallel variadic inputs, e.g. ["layers","layer_masks"]
  Table{columns:&'static [ParamSpec], max_rows:u32},
}
pub struct ParamSpec { pub id, pub label, pub group, pub kind:ParamKind, pub ui:UiHint, pub help,
                       pub visible_when:Option<Cond>, pub mutation:Option<f32> }

pub struct NodeSpec {
  pub type_id:&'static str,          // "pack.name", never changes
  pub label:&'static str, pub category:&'static str, pub help:&'static str,
  pub tags:&'static [&'static str],  // roles the app looks up: "convert", "paint-mask", "output"
  pub impl_version:u32,
  pub inputs:&'static [InputSpec],   // {id,label,kind,required,variadic}
  pub outputs:&'static [OutputSpec], // {id,label,kind,upsample:Upsample}
  pub params:&'static [ParamSpec],
  pub actions:&'static [ActionSpec], // {id,label,help,needs:ActionNeeds}  node-specific commands
  pub locality:Locality,
  pub maskable:bool,
  pub primary:Option<(&'static str,&'static str)>,
  pub context_inputs:&'static [&'static str],
  pub cost:NodeCost,                 // {ns_per_px:f32, mem_layers:u8}; replaced by measured values in Q1b
  pub detail:bool,
}
pub enum Locality { Pointwise, Halo, Pull, Global{base_res:u32, default_res:u32, max_res:u32}, Vector }
pub enum Upsample { Smooth, DeltaOf(&'static str), Nearest }

pub trait Node: Send + Sync + 'static {
  fn spec(&self) -> &'static NodeSpec;
  /// Halo in metres for one input. The evaluator converts to pixels (ceil).
  fn halo_m(&self, _p:&Params, _px:f64, _input:&str) -> f64 { 0.0 }
  /// The input region's origin and size are multiples of this on the world pixel grid.
  fn align_px(&self, _p:&Params) -> u32 { 1 }
  /// Pure planning. Which input regions does `out` need? Default: derived from halo_m and align_px.
  fn input_regions(&self, _p:&Params, _out:Region, _w:&WorldInfo) -> InputPlan { InputPlan::FromHalo }
  /// Global nodes only. Runs once on the world rect plus a 5 % margin at the simulation resolution.
  fn prepare(&self, _ctx:&mut PrepareCtx) -> Result<GlobalState, NodeError> { Err(NodeError::Contract("no prepare".into())) }
  /// Every node. Writes outputs exactly on ctx.region(). For Global nodes this is the tile phase.
  fn eval(&self, ctx:&mut EvalCtx) -> Result<(), NodeError>;
  /// Node-specific commands listed in spec().actions.
  fn run_action(&self, _id:&str, _ctx:&mut ActionCtx) -> Result<ActionResult, NodeError> { Err(NodeError::Contract("no action".into())) }
  /// Test sizes, iteration cuts and tolerances for the conformance harness.
  fn conformance(&self) -> ConformanceCfg { ConformanceCfg::for_locality(self.spec().locality) }
}
pub enum InputPlan { FromHalo, Explicit(Vec<InputRequest>) }   // InputRequest{input:&'static str, region:Region, lod:u32}
pub enum ActionResult { ParamEdits(Vec<ParamEdit>), GraphEdits(GraphPatch), FileWritten(PathBuf),
                        Paths(PathSet), Palette(Palette), ResourceEdit(ResourceId, Resource), Image(Field) }
// ActionCtx gives: params, evaluated inputs at a chosen resolution, the viewport sun and camera, an output folder, a progress and cancel handle.

pub struct EvalCtx<'a> { backend: &'a mut dyn CtxBackend }   // E1 supplies the real backend; E0b ships MemBackend for tests
impl EvalCtx<'_> {
  fn region(&self)->Region; fn world(&self)->&WorldInfo; fn world_px(&self)->[i64;2];
  fn p(&self)->&Params; fn seed(&self)->u64;
  fn field(&self,id:&str)->Option<&Field>;     // on that input's own padded, aligned region
  fn fields(&self,id:&str)->&[Arc<Field>];     // variadic
  fn paths(&self,id:&str)->Option<&PathSet>; fn points(&self,id:&str)->Option<&PointSet>; fn masks(&self,id:&str)->Option<&MaskSet>;
  fn coarse(&self,id:&str)->Option<&Field>;    // whole-world input at the simulation resolution
  fn global<T:SimState>(&self)->Option<&T>;    // prepare() result
  fn parent(&self,output:&str)->Option<&Field>;// Global nodes: this node's output one refine level below, upsampled onto this region (at most 4x)
  fn level(&self)->LevelInfo;                  // {ratio_to_parent:u32, is_final:bool}
  fn fetch(&self,id:&str,r:Region)->Result<Arc<Field>,NodeError>;   // lookup of a region declared in input_regions
  fn resource(&self,id:ResourceId)->Option<Arc<Resource>>;
  fn wants(&self,output:&str)->bool; fn alloc(&self,kind:FieldKind)->Field; fn scratch(&self,w:u32,h:u32,c:u8)->Field;
  fn apply_coarse(&mut self,c:&CoarseOutputs)->Result<(),NodeError>;
  fn set(&mut self,id:&str,d:impl Into<Data>);
  fn stat(&mut self,key:&'static str,v:f64); fn warn(&mut self,msg:String);
  fn cancelled(&self)->Result<(),NodeError>; fn progress(&self,f:f32); fn quality(&self)->Quality;
}
```

**Locality classes**
- **Pointwise**: output pixel depends on the same world point of the inputs. Tiled equals whole, bit for bit.
- **Halo**: bounded neighbourhood declared in metres per input by `halo_m`. If a halo exceeds 512 px, the evaluator runs the node at the coarsest power-of-two resolution where it fits and upsamples by each output's `Upsample` rule, with a notice.
- **Pull**: the node declares the input regions it needs in `input_regions` (transforms, layer stacks, coarse low-pass on world-aligned LOD grids). The evaluator fetches them before `eval`; `ctx.fetch` is a lookup. A fetch outside the declared set is a Contract error.
- **Global**: `prepare` once at the simulation resolution S, then `eval` per region. See 2.5.
- **Vector**: outputs are Paths only.

**Rules for node authors**
- `ctx.fetch`, `ctx.coarse` and `ctx.parent` are called only from the thread that entered `eval`, before any parallel section (debug assertion on the thread id).
- Rotated or resampled working grids (for example a wind-aligned or sun-aligned grid) are allowed only in `prepare`. A tile phase works on the world pixel grid.
- A node that builds a local pyramid in its tile phase returns `align_px` = the coarsest factor (4, 8 ...), so its coarse levels sit on the same lattice in every tile.
- Packs do not depend on other packs.

**`Upsample` rules**
- `Smooth`: Catmull-Rom bicubic up, area average down.
- `DeltaOf(input)`: `out_hi = in_hi + up(out_lo - down(in_hi))`. `down` is a box filter, and `prepare` receives inputs that were box-filtered from a 2x supersample, so both sides see the same coarse input (no aliasing band).
- `Nearest`: id maps.

**Conformance rules** (`terrane_testkit::conformance`, sizes from `ConformanceCfg`)

Default sizes: Pointwise 1024; Halo 512; Global 256 with simulation resolution 64-128 and reduced iterations; 4 random parameter sets in the quick tier and 16 in the full tier.

1. **Output size**: output fields equal `ctx.region()`.
2. **Determinism**: same bits for 1 and 4 threads. Randomness only from `ops::hash(seed, salt, ix, iy, round)`. Parallel updates are Jacobi or merged in a fixed order.
3. **Tile invariance, two set-ups.** (a) Whole against a 3 x 3 tile layout placed at an odd, non-zero world offset. (b) For Global nodes, Halo-fallback nodes and far-field nodes: the same with `context_res` forced to request/4 and request/16 and the halo cap lowered to 32 px, so the coarse-to-fine path is really used. The reference is the direct result **with the same context resolution**. Bounds: Pointwise bit-exact; Halo, Pull, Global tile phase at most 1e-5 of the value range; far-field nodes (Occlusion, Sun Shadow, Light Bake) 4/255. The difference to a full-resolution whole-image result is a separate accuracy number that is reported, not gated.
4. **Resolution coherence.** Procedural nodes: 512 against the 1024 result box-filtered to 512, RMS at most 2 % of range. Simulations: a structural test instead. Example for erosion: the stream mask at simulation resolution 512, dilated by 2 cells, covers at least 80 % of the main streams of the 1024 result (target value, confirmed or changed in E1b). `detail: true` nodes are exempt.
5. **Cancel** honoured within 100 ms.
6. **No hidden state**: no statics, no file writes outside `ctx`, no panic on a missing optional input.
7. **Finite output** for default and random parameter sets, and at the far corner of a 256K grid.
8. **Volume** where the node declares it, including one run with a painted mask.
9. **Bypass** is a pass-through of `primary`; params round-trip through JSON.
10. **Declared regions**: `eval` reads nothing outside `input_regions`.
11. **Speed guideline**: Pointwise at most 100 ns per pixel per core; slower nodes say so in their docs page.

Each pack crate has `pub fn register(r:&mut Registry)` and a test `conformance::check_pack(register, tier)` that checks only its own nodes. The registry-wide run happens in the full CI tier at integration.

**Freeze procedure.** E0b writes the contract as a draft with an in-memory backend. E1, E1c and E7 implement evaluator and harness. E1b writes one trial node per case: Pointwise noise, Halo blur, Pull placement (rotated), Global thermal with `prepare` + tile phase at ratio 4 and a refine level, Vector path, a Points producer, a Masks pass-through, a layer-stack-shaped node (two parallel variadic inputs), a table-shaped node with open mask keys, a node with an action of every `ActionResult` kind, and one fixture node per `ParamKind`. All run tiled and direct through the harness. Contract changes found here are made by E0b's owner. Only then is the contract frozen. Later changes must be additive.

### 2.4 Evaluator

```rust
fn evaluate(&self, g:&GraphSnapshot, target:PortRef, region:Region, o:&EvalOpts, c:&CancelToken) -> Result<Data, EvalError>
```

Pull-based, depth-first, memoised. Per node: (1) cache key = blake3 over type_id, impl_version, canonical params, bypass, override, upstream keys, region, quality, resource revisions, seed; (2) hit: return; (3) input regions from `input_regions` (default from `halo_m`, expanded to `align_px`); (4) evaluate upstream, run `eval` inside `catch_unwind`; (5) validate outputs; (6) mask blend for `maskable` nodes: `out = lerp(primary_in, out, mask*strength)`; (7) store.

- **Bypass**: identity from primary input to primary output; other outputs zero.
- **Per-node resolution override** (256 ... 8192, none): the node is evaluated on the whole world at that resolution as a cached world field and consumers sample it by the `Upsample` rule.
- **Resample adapter**: an input on another grid is resampled automatically.
- **Errors**: a failing node gets `Error(msg)`, dependants `Blocked(by)`; the viewport keeps the last good result.
- **Chain fusion** (`eval/fuse.rs`): a run of Pointwise nodes with single consumers is computed in one pass per region and its intermediates are never stored.
- **Two request modes.** *Direct*: the region as asked, used up to 4096. *Tiled* (`eval/tiled.rs`): every request above 4096, **the preview included**, is answered in 2048 tiles. Finished tiles of the viewed output go straight to the viewport pages, so the 8K rung appears tile by tile. Both modes call the same `Node::eval`; rule 3 keeps them equal.
- **Colour in the cache** above 4096 is stored as 16-bit float RGBA; nodes still see f32.

**Preview session** (`eval/preview.rs`)
- Latest wins; debounce 30 ms. Ladder 256, 512, 1024, 2048, 4096, 8192 up to the user's cap. Rungs above 4096 run tiled, so the ladder does not stop for memory; it stops only if a single node's working set for one tile does not fit the budget, and the status bar says which node.
- "Lock preview to node" is a pinned target.
- During a drag the session evaluates at 256-512 and refines on release.

**Threads and memory**
- The UI thread never evaluates. One coordinator thread per session. Global rayon pool with `cores` threads, `cores-1` on a software adapter.
- `Budget{limit, used}`, default 50 % of RAM (7.5 GB here). `alloc` evicts LRU cache entries first, then returns `OutOfBudget`. Viewport textures are charged to the same budget.
- When the app starts a build child process it first shrinks its own preview cache to 1 GB. The child receives `budget - 1 GB - viewport textures`. The two never add up to more than the budget.

### 2.5 Simulations, tiling and the 256K scheme

**Global nodes = base solve + refine levels + final tile phase.**

1. **Simulation resolution S.** Build: `S = min(profile.context_res, node max_res, node sim_res param)`. Preview: `S = min(S_build, preview_sim_res)`; `preview_sim_res` is a framework parameter on every Global node (512, 1024 (default), 2048, "Same as build").
2. **Stable layout.** A Global node never runs below S. All preview rungs at or below S use the one cached result at S (lower rungs downsample it). So rivers, lakes and dunes do not move while the preview refines. The price: the first result of an erosion node takes the full time of the S run (estimated 3-4 s at 1024) even on the 256 rung; the previous terrain stays visible with a "computing" badge until then.
3. **Stable structure between S values.** Flow routing is solved first at a fixed base level (`base_res`, 512). Each finer level inherits the receivers of its parent and refines them only locally. All hashes are keyed on world cells of the base level. So the main drainage at S = 1024 (preview) and S = 4096 (build) is the same network; small tributaries and small lakes can differ. Choosing "Same as build" removes the difference and costs time.
4. **`prepare`** runs once at S on the world plus a 5 % margin. Its inputs are box-filtered from a 2x supersample when the request is finer than S. For S = 8192 this means one extra 16K tiled pass of the upstream (stated in the build estimate).
5. **Refine levels** (`eval/levels.rs`). For a request resolution R above S the evaluator builds levels S x 4, S x 16 ... below R. Each level is a normal tiled sweep of the node's tile-phase `eval`, written as a cached layer. `eval` at a level reads its inputs at that level and `ctx.parent(output)` (the level below, upsampled at most 4x), applies the delta, then its local pass. No single upsample is larger than 4x. Estimated extra cost: about 1/16 + 1/256 of the final pass, plus the upstream at those levels. At 256K with G = 4096 the levels are 16K and 64K.
6. **Honest limit**, shown in the inspector and docs: new large features (rivers, lakes, dune fields, glaciers) come only from the solve at S (at most 8192). Refine levels sharpen channels and re-run the local erosion at each scale; they do not create new drainage. If the refine levels are cut for time, the erosion rows in section 7 change to "erosion structure is 4K-8K; above 32K only procedural detail is added".

**Build driver** (`build/`), used for builds above 4096 and for region builds:
1. **Plan**: classify nodes, compute halos and declared input regions, list tiles, decide which nodes are materialised, estimate bytes and seconds, choose `workers = min(threads, budget / peak_worker_bytes)`.
2. **Materialisation rule.** A node's output is stored as aligned tiles only if it has a Halo, Pull or Global consumer, or more than one consumer, or is a refine level or a build output. Everything else is fused and computed in memory on the padded tile. Upstream Pointwise nodes are evaluated directly on the padded region; they are not assembled from 9 neighbour tiles.
3. **Pull footprints.** The planner uses `input_regions` for reference counts. If one tile's declared footprint on an input spans more than 4 tile rows (for example Placement rotated by 90 degrees), that input's upstream is evaluated once as a world field at `min(8192, request)` and sampled from there, with a notice. Stated limit: a rotated or strongly scaled Placement above 8K reads its source at 8K.
4. **Preflight**: refuse when free disk is under 1.1 x (output bytes + live scratch + refine-level layers), unless forced. Live scratch = sum over materialised nodes of `live_rows x tiles_per_row x tile_bytes x channels`.
5. **Context pass**: `prepare` for every Global node, overridden nodes, refine levels, in topological order.
6. **Tile sweep**: row-major over 2048 tiles; RAM LRU 2 GiB over a disk directory (lz4); reference counts from the plan.
7. **Write, pyramid, export.** `build/export.rs` runs every Output node for direct and tiled builds: images, raw, terrain mesh, water-surface mesh, point clouds.
- **Journal and resume**: append-only JSON lines, one per finished tile with blake3 and graph key.
- **Cancel**: workers stop within 250 ms; finished tiles stay valid; manifest says `"complete": false`.
- **Region build**: the same driver on a sub-rectangle with its own pixel size. Global nodes still solve the whole world.

**Tile store** (`tile/`, package B1 in M0): `manifest.json` plus `L<lod>/<layer>/y####/x####.ttl`; 32-byte header + payload; codecs `F32Zstd`, `U16Zstd`, `U8Zstd`, `F16Lz4`, `F32Lz4`. API: `create/open`, `write_tile`, `read_tile`, `read_region`, `tiles_done`.

**Size arithmetic**

| Size | Pixels | f32 layer | u16 layer | RGBA8 | 2048 tiles |
|---|---|---|---|---|---|
| 8K | 67,108,864 | 256 MiB | 128 MiB | 256 MiB | 16 |
| 16K | 268,435,456 | 1 GiB | 512 MiB | 1 GiB | 64 |
| 32K | 1,073,741,824 | 4 GiB | 2 GiB | 4 GiB | 256 |
| 64K | 4,294,967,296 | 16 GiB | 8 GiB | 16 GiB | 1,024 |
| 256K | 68,719,476,736 | 256 GiB | 128 GiB | 256 GiB | 16,384 |

256K is 2^36 = 68.7 billion pixels (the feature list rounds to 65 billion).

**Build time.** `terrane plan` prints: `seconds = sum over nodes(ns_per_px x pixels x padding_factor) / cores + scratch_bytes / disk_rate`. The hours for a 256K build are **unknown until Q1b measures ns per pixel**. The earlier figure of 1.6 h for a light graph was too low; a rough range from the critics' numbers is 5-10 h for a light graph and days for a graph with full-resolution simulations. The recommended recipe for 256K: simulations at G = 8192 with refine levels, procedural detail at full resolution.

**What will and will not be proved on the dev machine (60 GB disk, 4 cores)**
- Proved: full 8K (direct at 4K against tiled at 8K, compared on shared pixels; tiled against direct at 4096); full 16K and 32K tiled; optional overnight 64K of a light graph to u16 tiles; bounded memory (peak RSS); resume and cancel; the 256K plan arithmetic; sparse 256K builds (2 x 2 tile blocks at the origin, centre and far corner with seam and precision checks, including refine levels); one full 256K tile row of a light graph; file offsets above 4 GiB with sparse files.
- Not proved: a complete 256K build, real GPU behaviour and frame rates, timings on more cores.

### 2.6 Lighting kernels and renderer (terrane-light, CPU)

- **Max pyramid** (maximum mipmaps).
- **Horizon scan** (ambient occlusion, sky visibility): per pixel and azimuth (8 draft, 16 final, 32 high) march with growing steps over the pyramid up to radius R; interleaved 4 x 4 direction rotation and a depth-aware blur. `ao = mean(cos^2 e)`; also bent normal and horizon angles. **By default AO and bounce are computed at half resolution with depth-aware upsampling; full resolution only at `Quality::Final`. Beyond 64 px the scan uses 8 directions.** In tiles the full-resolution march is limited to a 256 px halo and continues in the coarse world field.
- **Sun sweep** (shadows): running-maximum sweep along the sun azimuth with two limb heights for soft shadows. **The coarse sweep runs in `prepare` on a height field resampled into a sun-aligned grid, so sweep lines are rows.** In tiles the start height on the up-sun halo border comes from that coarse sweep. The conformance reference is the direct result with the same context resolution (rule 3b); the difference to a full-resolution whole-image sweep is reported.
- **Sun position** from latitude, day and time. **Sky**: 64 x 32 single-scattering table; closed-form aerial perspective.
- **Texture-space bake** and **camera ray-march renderer**: section 3.20.
- **Picking**: CPU ray against the max pyramid.
- Both kernels are listed in Q1a with a ns-per-pixel target. Estimate from the critics' count: horizon scan at 8K full resolution is 1-3 minutes on 4 cores; half resolution is about a quarter of that.

### 2.7 Viewport renderer (terrane-view, wgpu, no egui)

```rust
impl ViewRenderer {
  pub fn new(device:&wgpu::Device, queue:&wgpu::Queue, fmt:wgpu::TextureFormat, caps:Caps)->Self;
  pub fn set_terrain_page(&mut self, page:PageId, height:&Field);  pub fn set_color_page(&mut self, page:PageId, rgba8:&[u8]);
  pub fn set_light_maps(&mut self, ao:Option<&Field>, lit:Option<&Field>);
  pub fn set_water(&mut self, depth:Option<&Field>);   pub fn set_overlay_mask(&mut self, m:Option<(&Field,[f32;4])>);
  pub fn set_points(&mut self, layers:&[PointLayer]);  pub fn set_reference(&mut self, r:Option<ReferenceImage>);
  pub fn set_mesh_proxy(&mut self, m:Option<MeshProxy>);
  pub fn draw_lines(&mut self, lines:&[LineVertex]);
  pub fn render(&mut self, cam:&Camera, s:&ViewSettings, target:&wgpu::TextureView, size:[u32;2]);
}
```
- Renders to an offscreen colour + depth texture that egui shows as an image. The same path works in a window, under Xvfb and in the kittest host.
- **Camera**: orbit camera with a pivot on the terrain. Two projections: **orthographic** and **perspective** (field of view 20-90 degrees), switched with one key. The **default view is Isometric**: orthographic, azimuth 45 degrees, elevation 35.264 degrees, terrain framed. The user can move the camera to any angle: azimuth 0-360 degrees, elevation from 0 degrees (horizon) to 90 degrees (straight top-down), pan, zoom, and a new pivot with a double-click. Presets with number keys and a view compass in the viewport corner: Isometric (4 corners), Top, North, East, South, West, Perspective. Preset changes are animated (off with reduced motion). The camera and projection are saved in the project; the default projection is a preference. In orthographic projection CDLOD selects levels by projected pixel size, not by distance, and picking uses parallel rays. Owner: A7 (camera control, presets, compass), V1 (orthographic LOD metric and picking).
- **Geometry: CDLOD**: quadtree, one shared 65 x 65 grid drawn instanced, morphing, skirts. Triangle budget 600k on hardware; the software budget is set from a frame-time measurement in A0 (starting value 150k).
- **One portable texture path, no optional wgpu features.** Height is `R32Float`, read with `textureLoad` and bilinear interpolation written in the shader (R32Float is not filterable by default). Pages are layers of one 2D array texture: 2048 px + a 2-texel gutter on each side, 16 layers at 8K. Height mips are built on the CPU from the world pyramid so all pages agree. Colour is an `Rgba8UnormSrgb` array with the same gutters. `R16Unorm` is used only if the adapter reports the feature. A V1 test renders across a page boundary and compares with a single-page render.
- **Software mode** (adapter type Cpu or `TERRANE_SOFTWARE=1`): viewport textures capped at 4096, render scale 0.5, no MSAA, baked light maps only, repaint on change, 30 fps cap. So on this machine the 8K preview is computed and can be exported, but the viewport shades from 4K textures.
- **Lighting**: sun + hemisphere; `lit` and `ao` light maps computed asynchronously on the CPU, capped at 2K. Analytic aerial perspective and height fog.
- **Water**: second CDLOD pass, Beer-Lambert tint, Schlick Fresnel, procedural ripples. **Points**: instanced discs with stable decimation; 2M on hardware, 200k on software. **Display modes**: Lit, Albedo, Height ramp, Slope, AO, Shadow, Normal, Mask overlay, Contour overlay, LOD wireframe, Flat 2D with tiling preview.
- Golden images: `LP_NUM_THREADS` is pinned and the Mesa version is written into the golden manifest; viewport goldens are skipped (not failed) when the version differs.

### 2.8 App structure

- `AppCore::ui(&mut self, ctx:&egui::Context, gpu:&GpuHandles)` has no eframe types. Two thin hosts in `terrane-app`: the eframe host (window) and the kittest host, which creates its own wgpu device on lavapipe and its own egui-wgpu renderer. Both show the same offscreen viewport texture.
- Panels implement one trait, `Panel { fn id(); fn ui(&mut self, ui:&mut egui::Ui, cx:&mut AppCtx) }`, and are listed in one registration list.
- One `Action` enum for menus, toolbar, shortcuts, command palette and scripts. A1 writes the full enum and the full `Edit` enum from section 4 at the start; variants not yet implemented answer "not available". `Action::Panel(PanelId, Box<dyn PanelAction>)` and `Edit::Custom(Box<dyn CustomEdit>)` let panels add behaviour without touching the enums.
- Document changes are `Edit`s in `Transaction`s; `apply` returns the inverse. 200 undo steps; one drag is one step.
- Node actions: the inspector shows `NodeSpec.actions` as buttons, calls `run_action` on a worker and applies the `ActionResult` as one transaction (param edits, graph patch, new paths, new palette, resource edit) or shows the written file.
- `engine_bridge.rs` is the only file that talks to the evaluator. `terrane-app/src/render_bridge.rs` is the only file that talks to `terrane-view`.
- Builds run as a `terrane-cli build` child process with JSON-lines progress. Cancel = SIGTERM, SIGKILL after 5 s.
- Script targets are resolved through the ui-kit `HitRegistry`, which every widget and canvas item fills each frame, in both test tiers. `ctx.enable_accesskit()` is called when `--dump-ui` or a script is active, because eframe builds the AccessKit tree only on request.
- Files: project `name.terrane` (JSON) plus `name.assets/`; prefs under `$XDG_CONFIG_HOME/terrane/`; user palettes under `$XDG_DATA_HOME/terrane/palettes/`; autosave every 60 s under `$XDG_STATE_HOME/terrane/autosave/`. Unknown param ids and node types are kept on load and save.

## 3. Node catalog by pack

All names were chosen to be generic and original. The names the critics flagged were changed (old working names are not used anywhere in the product). `tools/names/deny.txt` lists names that must not appear; a test in `cargo xtask ci` fails if a `NodeSpec` label, `type_id`, template name or docs heading matches it. The user approves the list in gate G1 before any pack starts. `type_id` = `<pack>.<name>`.

### 3.1 basic (N01)
- **Noise**: fBm, ridged, billow, cellular; world-space lattice hashed from (cell, seed). Pointwise.
- **Constant**, **Field Math** (two inputs: add, subtract, multiply, max, min, smooth max/min with radius k, average, difference), **Mask Blend** (lerp by mask), **Remap** (range + Curve1D), **Clamp**, **Invert**, **Band Select** (height or slope band to mask), **Convert** (tag `convert`), **Blur** (Gaussian, Halo 3 sigma), **Output** (tag `output`: port, format, depth, layout, naming, normalisation; accepts Height, Mask, Color, Points; a height or water-surface input can be written as a mesh).

### 3.2 landform (N02)
- **Landform** (the parametric base shape). In: `base` opt, `silhouette` Path opt, `profile_mask` opt. Out: `height`, `mask`, `distance`. Groups: Geometry (`placement` Transform2D, `height`, `base_level`); Silhouette (`footprint` ellipse | rounded box | polygon | capsule | custom path; `irregularity`, `irregularity_scale`); Deformation (`warp_amount`, `warp_scale`, `warp_octaves`, `asymmetry`, `twist`); Profile (preset cone, dome, bell, plateau, shield, spire, bowl, custom Curve1D); Blend (`mode` add | max | smooth max | replace | min; `skirt`; `inner_feather`; `conform`); Character (`roughness`, `ridge_sharpness`, `detail_scale`, `seed`).
  Per pixel: rotate and scale into the footprint frame; asymmetry shift; domain warp; signed distance to the footprint; irregularity; `u = clamp(-d,0,1)`; `s = H*profile(u)`; kind character; blend weight `m`; `b = lerp(base_level, lowpass(base), conform)`; combine by mode.
  Kinds: Peak (ridged multifractal, derivative-damped), Range, Cone (crater and gullies), Tableland, Gorge, Basin, Impact, Rolling, Isle, Scarp, Dome, Spire, Custom.
  Pointwise when `conform = 0`, else Pull with a declared LOD region. Estimated 15-60 ms at 1K; Peak is about 300-500 ns per pixel per the critics' estimate.
- **Plane**: level + tilt.

### 3.3 path (N03)
- **Path** (source, edited by the Path tool), **Path Resample**, **Path Offset**. Vector.
- **Region Mask** (closed Path to Mask), **Distance Field** (Path to metres). Pointwise.
- **Profile Sweep** (envelope tool): `h(p) = z(s) + H(s)*c(d/w(s))` with a cross-section Curve1D, per-knot width and strength, end caps, blend modes.
- **Contour Surface**: curves with elevations as constraints, Laplace equation by multigrid in `prepare` (Hnaidi et al. 2010), curves re-imposed exactly per tile. Global.
- **Flatten Area**: closed path to a level (absolute, boundary mean from `ctx.coarse`, per-knot) with feather and bank slope.
- Distance kernel `ops::sdf`: segments in a uniform grid, 3 x 3 cell test, returns distance, arc length, side, attributes.

### 3.4 route (N04)
- **Route Grade** (road). In `height`, `route` Path. Out `height`, `surface`, `shoulder`, `cut`, `fill`, `route_out`. Params `width`, `shoulder`, `cut_slope`, `fill_slope`, `max_grade`, `smooth_length`, `follow`, `crossfall`, ditch, `corner_round`, `max_influence`, per-segment "no earthwork".
  `prepare`: resample the route, sample the coarse terrain, Whittaker smoother by banded Cholesky, grade limiter forward and backward, 5 alternations, pins kept (warning if they break the limit); stores the profile and cut/fill balance.
  `eval`: nearest point gives arc length and lateral distance; `upper = z_r + e*cut_slope`, `lower = z_r - e*fill_slope`; `h = smin(smax(h_in, lower), upper)`; ditch in cut. Output equals input outside `max_influence`.
- **Action "Assist route"** on Route Grade (`ActionResult::Paths`): least-cost path between two selected knots on the 1024 coarse grid, A* over 16 neighbours with grade, water and turn costs (Galin et al. 2010), simplified into editable knots.

### 3.5 paint (N05)
Stroke model in `core::paint`: polyline strokes with radius, hardness, value, opacity and op (Paint, Erase, Add, Subtract, MaxWith, MinWith, FlattenTo). Coverage is analytic: `c = 1 - smoothstep(hardness, 1, dist/radius)`.
- **Paint Mask** (tag `paint-mask`): out `mask`; `feather`, `invert`. Action "Flatten strokes" (`ResourceEdit`) bakes to a sparse raster.
- **Sketch Height**: strokes carry height and cross profile; tools Raise, Ridge, Carve, Flatten; `naturalize` adds ridged fBm scaled by sketched height.

### 3.6 surface (N06) - volume-preserving
**Volume rule** (`ops::volume`, owned by E2). Surface nodes are **not** framework-maskable. They take their own `mask` input and `strength`, `slope_range`, `altitude_range`. With candidate `F(h)`: `delta = F(h) - h`; `d = mask * strength * range_weight * delta`; `out = h + d - LP_sigma(d)`. The masked change is high-passed after masking, so the volume is kept with a painted mask too. sigma = `keep_scale`. `sigma/px <= 48`: exact Gaussian (Halo 3 sigma). Larger: a declared LOD region with `sigma/px_k` in 24..48 (Pull). Accuracy: exact path `|mean(out) - mean(in)| < 1e-4 * mean|d|`; coarse path `< 0.01 * mean|d|`. Both are tested with and without a mask.
- **Rock Layers** (strata): tilted, folded beds with hard and soft layers and shaped risers. Out `height`, `layer_id`, `riser`, `hardness`.
- **Rock Joints** (fractures): two or three joint sets from stretched cellular noise, per-block offset and tilt. Out `height`, `cracks`, `block_id`.
- **Fine Detail**: band-limited noise, slope-scaled. `detail: true`.
- **Deposit Smooth**: flux-form slope-limited diffusion; conserves volume by construction. `align_px` 4 for its coarse level.
- **Step Terraces**.
- **Surface Style** (one node replaces a chain): styles Layered rock, Jointed rock, Weathered, Sediment-soft, Alpine, Desert rock; `scale`, `strength`, `age`, `seed`. Action "Expand" returns a `GraphPatch` that replaces the node by the equivalent chain.

### 3.7 rock (N07)
- **Rock Masses** (large outcrops): jittered grid of faceted convex bodies joined by smooth max; anchors from a declared coarse region. Adds volume by design. Pull.
- **Gully Carve**: noise stretched along the low-passed gradient, two phase-shifted samples; uses `ops::volume`.
- **Rock presets**: parameter sets for Rock Layers and Rock Joints (by `type_id` string, no crate dependency): sandstone-like, limestone-like, layered rock.

### 3.8 compose (N08)
- **Layer Stack** (construction). Variadic `layers` and `layer_masks`, one `LayerList` over both. Per layer: name, visible, solo, blend mode, opacity, k, transform, z scale/offset, edge mode. `input_regions` returns each layer's inverse-transformed bounding box. Out `height`, `coverage_0..7`. Pull.
- **Placement**: transform any field (Transform2D, z scale/offset, edge mode, filter). Pull. Limit from 2.5: above 8K a rotated or scaled source is read at 8K.
- **Detail Transfer** (transposition). `D_s = S - LP(S)`; modulation `M = a * (1 + slope_adapt*(slope - mean slope))`; **`D' = M*D_s - LP_sigma(M*D_s)`** (high-passed again after modulation, so the integral is zero); Add `out = T + gain*D'`; Replace `out = LP(T) + gain*D'`. Add keeps the target volume for every setting.

### 3.9 import (N09)
- **Import** (one node for image or mesh). Image: PNG 8/16, TIFF 8/16/32f, EXR, JPEG, WebP (lossless and lossy, 8-bit), SVG (rasterised with `resvg` at a chosen size up to 16384 px; fill and stroke luminance becomes height or mask), raw r16/r32; `channel`, height range, placement, edge, filter, `deband`. Out `height`, `mask`, `color`. Limit 32768 px. Mesh: OBJ, glTF/GLB, STL; Transform3D, up axis, fit, surface top | bottom | thickness; edge-function rasterisation with max-z. About 20 million triangles. Dropping an image or mesh file on the window creates this node. WebP and JPEG are 8-bit: the inspector shows a notice that 256 height levels give terraces, and `deband` is on by default for them. **SVG as paths**: the Import node action "Make paths from SVG" converts SVG path, line, polyline, polygon, rect, circle and ellipse elements (transforms applied, curves kept as Beziers) into a Paths value on a new path node, so a drawing from a vector program becomes roads, rivers or envelopes. SVG text, filters, gradients and embedded images are ignored for paths and are drawn only by the raster branch.

### 3.10 form3d (N10)
- **Volume Displace** (2.7D): lift vertices to 3D, displace along smoothed normals by 3D noise or a triplanar pattern, rasterise the displaced triangles top-down with a max-z buffer; `overhang` mask. Only the top envelope is stored.
- **Pattern** (tileable material textures): masonry, wood rings/planks, cells/cracks, hex tiles, stripes, studs, weave.
- **Sphere Noise** (planet maps, equirectangular, seamless at the wrap).
- **Variant**: warp layout and reseed detail of a fixed input. Pull.
- `core::variation::propose(graph, selection, strength, rng)` (in core, package E0b): new seeds plus jitter of params that declare `mutation`.

### 3.11 erosion (N11; kernels inside the pack crate)
- **Hydraulic Erosion**. In `height`, opt `hardness`, `rain`, `area`, `loose`, `masks`. Out `height`, `flow`, `flow_dir`, `wear`, `deposit`, `sediment`, `soil_flow`, `masks`.
  `prepare`: stream-power law with deposition solved implicitly in O(n) (Braun and Willett 2013; Cordonnier et al. 2016; Yuan et al. 2019) on a pyramid from the base level 512 to S. Each finer level inherits receivers from its parent (stable structure). Filled surface and flats: plain labelled priority-flood plus an integer flat-resolution pass, no epsilon. Thermal iterations after each level.
  `eval` at each refine level and at the final level: (a) add the parent delta; **the re-added input detail is damped where material was deposited or water flows: `detail *= 1 - saturate(deposit + channel)`**, so river beds and deposit flats stay smooth; (b) guided incision, 8 Jacobi iterations with the frozen discharge; (c) droplet detail (Beyer 2015) as batched Jacobi rounds, hashed by world cell; (d) 8 thermal iterations. Halo 336 px, `align_px` 4. With `preserve_volume` the deposit is rescaled so deposit equals wear; `volume_delta` is always reported. Estimated 3-4 s at 1K, 2-3 min at 8K.
- **Thermal Erosion** (thermal and gravitational). Two layers (bedrock, debris), Jacobi over 8 neighbours; `talus`, `iterations`, `talus_detail`, `mode` Talus | Collapse, `anisotropy`, `direction`, `area` and `removal` masks, `erode_bedrock = false` (the no-erosion option). Out `height`, `debris`, `wear`, `soil_flow` (accumulated loose-material flux), `masks`. Mass exact outside removal areas. Tile-phase pyramid at 1/4, 1/2, full with `align_px` 4.
- **Talus Apron** (thermal limited to slopes above a cliff angle; debris only), **Debris Settle** (droplets that move only the loose layer; out `soil_flow`), **Cut Deepen** (incision with no deposition, alternated with Collapse), **Rill Lines** (droplets with deposition off; path density mask and `flow_dir`).

### 3.12 water (N12)
- **River Channel**. In `height`, opt `guide` Path, `reference` Height (any resolution), `hardness`. Out `height`, `water_depth`, `water`, `direction`, `floodplain`, `oxbows`, `wear`, `deposit`, `path`, `masks`.
  `prepare` (vector): centreline from the guide or by least-cost routing; meander migration (Howard and Knutson 1984; Ikeda, Parker and Sawai 1981) with neck cutoffs kept as oxbows; long profile. **Bank level and floodplain level are sampled from the coarse terrain per centreline sample and stored.**
  `eval`: distance and arc length to the centreline; parabolic bed shifted to the outer bank; bank and floodplain blended toward the stored levels interpolated along arc length. Nothing is read from neighbouring terrain, so halo 0 is true. Reduced: one channel per guide, no braiding.
- **Water Bodies**. In `height`, opt `dam`, `rain`, `lake_shapes` (closed Paths: a forced lake with a given level inside each shape). Out `height`, `water_surface`, `water_depth`, `water`, `lakes`, `sea`, `streams`, `fresh_water`, `water_type`, `flow`, `shore_distance`, `lake_id`, `masks`.
  `prepare`: labelled priority-flood (Barnes et al. 2014) gives the lake table; sea; dam overflow traced as a stream; MFD accumulation to stream polylines.
  `eval`: **a constrained local priority-flood inside each lake's dilated mask, seeded only from cells connected to the coarse lake interior; the lake level is clamped to the lowest fine height along the coarse outlet cell.** So a lake ends at its real fine shore and does not fill separate hollows behind thin ridges. Halo = dilation width + 256 px; lakes larger than a tile are consistent because connectivity is taken through the halo and the coarse interior. Reduced: static fill, no time-stepped flow.

### 3.13 aeolian (N13)
- **Wind Sand** (dunes). Slab model (Werner 1995; Paris et al. 2019) in `prepare` on a wind-aligned grid at 1024 (max 2048): shadow recursion, hop, deposit by `collect` and `block` masks, avalanche to 33 degrees. Tile phase on the world grid: upsample `sand_depth`, 16 avalanche iterations, procedural ripples. Out `height`, `sand_depth`, `bedrock`, `shadow`, `slip_face`, `masks`.
- **Snow Cover**. Deposit by altitude, slope and multi-scale concavity (Fearing 2000); layered relaxation at `slope_limit`; degree-day melt with an aspect term; volume-preserving softness. Out `height`, `snow_depth`, `snow`, `melt_water`, `avalanche_deposit`, `masks`.

### 3.14 ice (N14) - scheduled last in M2, first on the cut list
- **Ice Flow** (glacier). Shallow ice approximation (Hutter 1983; Mahaffy 1976), n = 3, with sliding, on a 256-512 grid. Tile phase: upsample the ice surface; crevasses from strain rate. Test: Halfar 1981 solution within 5 %.
- **Ice Carve** (glaciation). Erosion rate `K*|u_sliding|/hardness`; epochs of flow and erosion; `downcutting`, `coverage`, `rock_hardness`, `flow_depth`, `widen`, `moraine`. Out `height`, `wear`, `flow_depth`, `coverage`, `deposit`.
- **Pack Ice** (ice floes). Hashed Voronoi plates on water, denser near shore. Procedural.

### 3.15 life (N15)
- **Fragment Scatter** (debris). Hash-grid priority Poisson scatter; fragments roll downhill to the friction angle; stamped as rotated superellipsoids with `max` (order independent). Types, distributions, colour gradient, `embed`. Out `height`, `debris`, `debris_depth`, `color`, `points`, `masks`. 5 million points are about 200 MB. **Rock Scatter** is a preset of it for talus and channels.
- **Plant Cover** (vegetation). Temperature from altitude, moisture from wetness index and distance to fresh water, biome table, per-species response curves, scatter with canopy shading and self-thinning. Six biome presets. Out `density`, `biome`, `canopy_height`, `color`, `points`, `masks` (species masks under `user.species.<name>`), plus fixed outputs `species_0..7`.
- **Habitat Layers** (ecosystem). Same engine with a `Table`: up to 4 layers x 4 species, explicit weights for `dead_zone`, `water`, `sand`, `snow`. Fixed outputs `layer_0..3` (area masks), `points`, `density`, `masks`.
- **Mask Collector** (variadic Masks; max for masks, sum for depths), **Mask Split** (one Field per fixed key plus `depth` and `fresh_water`). Every simulation node passes its `masks` input through and merges its own channels.
- Scatter rule (from E3): after 3 passes every still-undecided point is dropped; the scatter halo is 4 x r, so every tile decides the same way.

### 3.16 datamaps (N16)
- **Slope**, **Curvature**, **Occlusion** (horizon scan), **Sun Shadow** (sun sweep; time of day; action "Use viewport sun" returns `ParamEdits`), **Sun Exposure**, **Soil Cover** (static estimate from slope, concavity and flow; a wired `sediment` or `soil_flow` replaces the estimate), **Direction Hue** (Vector2 to colour).
- Geological maps are the standard outputs of the simulation nodes (`sediment`, `soil_flow`, `wear`, `snow_depth`, `flow_dir`); this pack supplies a default display gradient for each.

### 3.17 color (N17)
- **Palette Map** (colorize). Value to colour through a 1024-entry Oklab LUT; auto range from `ctx.coarse`. **Natural mode**: soft class weights (rock, scree, soil, low and dense vegetation, sediment, sand, snow) from slope, altitude, flow; each class takes a ramp from the palette's swatch roles. Action "Make palette" returns `Palette`.
- **Lookup Map** (two scalar maps sample a 256 x 256 lookup).
- **Color Layers** (layered texturing). Variadic `layers` and `layer_masks` with one `LayerList`: mask, opacity, blend mode, visible, solo. Up to 16 layers. In tiled mode only one tile of each layer is in memory.
- **Photo Gradient** (photo or bitmap to gradient and lookup): k-means++ in Oklab or lightness quantiles.
- **Water Tint** (all water bodies in one pass): Beer-Lambert by depth with presets per water type; turbidity; shore band.

### 3.18 weather (N18)
- **Pigment Transport** (colour moved by sediment transport; works on any colour field or imported bitmap). `prepare` at S: mass-weighted colour routing downstream with MFD weights, pick-up by wear, deposit by sediment. `eval`: joint bilateral upsampling guided by full-resolution height (Kopf et al. 2007), through refine levels. Steady state, not time-stepped.
- **Mineral Staining** (weathering): stains routed down steepest descent with decay; presets iron, manganese, copper, carbonate. Salt: basin depth, shoreline rings, crust on flats. Out `color`, `stain`, `salt`.

### 3.19 carto (N19)
- **Map Sheet** (cartography in one node). Hypsometric tint or wired colour; multi-direction hillshade; raster contours (tile-safe); water features; elevation labels on index contours; styles Topographic, Hypsometric, Ink, Nautical, Blueprint; grid, scale bar, north arrow. Out `color`. Action "Export SVG" (`FileWritten`): marching squares, stitched, simplified, up to 8192 x 8192; also `terrane eval --action carto.map_sheet:export_svg`.

### 3.20 render (N20, with terrane-light L2)
- **Light Bake** (texture space). Out `combined`, `direct`, `sky`, `bounce`, `shadow`, `ao`, `normal`. Direct sun with the soft-shadow map, sky table over the visible horizon slices, one diffuse bounce gathered in a second horizon scan (optional second). AO and bounce at half resolution unless `Quality::Final`. Not path tracing.
- **Camera View**. A node that holds camera, sun, fog and pass settings; its `eval` passes `height` and `color` through, so all conformance rules apply. Action "Render" (`FileWritten` / `Image`) runs the CPU ray-marcher in terrane-light up to 8192 x 8192: max-pyramid ray walk, shading from Light Bake textures, water, aerial perspective, height fog plus optional 32-step fog with light shafts, 4 or 16 samples; passes beauty, albedo, direct, sky, bounce, shadow, ao, fog, depth, normal, water, points to PNG16 or EXR. Also `terrane render`.

### 3.21 Palette library (terrane-color, E8)
- `Gradient`, `Palette`, `Library` with text and tag search and similarity (8 Oklab samples). File `*.tpal.json`.
- **Honest substitute for the real-landscape palette set**: 2,400 procedural palettes generated deterministically (24 biome archetypes x 10 rock families x 10 variations, with chroma and lightness constraints, in gamut) plus about 120 hand-written palettes. None is derived from real-landscape data. Users can derive palettes from their own images (Photo Gradient, `terrane palette extract`).

## 4. App UX summary

**Window** (minimum 1100 x 700, default 1600 x 1000). Title bar: `<document name> - Terrane`, with a dot before the name when there are unsaved changes. One document per window; File > New Window opens another process. In-window menu bar (File, Edit, View, Graph, Terrain, Build, Window, Help), toolbar (44), sidebar left (240, 200-360), inspector right (300, 260-420), centre split into 3D viewport and Graph/Stack editor, status bar (state, preview time, cache use, issues, build, and the single-letter keys of the focused pane). Both side panels collapse. Ctrl is the primary modifier wherever the HIG says Command.

**Toolbar**: sidebar toggle; `+ Node`; tool control Navigate, Move, Path, Paint, Region (disabled with an explaining tooltip when the selected node has no matching param); preview resolution and pin; Build with profile pull-down (becomes a progress capsule with Cancel); inspector toggle. Items show icon and text label when width allows; below 1300 px labels hide; below 1150 px the least used items move into a `>>` overflow menu.

**Sidebar tabs**: Nodes (search, categories, favourites, recents, help card, drag or Enter to insert), Templates, Colors (swatches, gradients, palettes; search, tags, Find Similar, Palette Editor, New from Image), Outline (keyboard-navigable node list with status).

**Inspector tabs**: Node (name, kind, status; Resolution pop-up; Preview simulation resolution for Global nodes; error banner with a fix button; parameter groups generated from `ParamSpec`; **action buttons from `NodeSpec.actions`**; outputs with thumbnails and an eye button; "Paint..." on every mask input, which creates the node tagged `paint-mask`, wires it and enters the Paint tool), Build (section 5), View (display mode, sun, softness, AO, fog, exaggeration, water, grid, reference overlay).

**Widget per ParamKind**: Float slider + field; Int stepper; Seed field + dice; Bool checkbox; Enum segmented or pop-up; Angle dial; Vec fields; Curve1D curve editor; Gradient editor; Color well + popover; FilePath field + in-app browser; Paths summary + Edit in Viewport + knot table; Paint thumbnail + Edit in Viewport; Transform and Region fields + Edit in Viewport; LayerList layer list (drag reorder, eye, solo, blend, opacity, mask, transform, "Show source"); Table editor; PaletteRef strip + browser. Right-click a label: Reset, Copy Value, Paste Value.

**Graph**: node cards with typed ports marked by colour and shape, Bezier wires, header states (idle, stale, computing, cached, error, bypassed, pinned, viewed, resolution chip). Gestures: pan, zoom 25-200 %, box select, drag with snap, wire from a port, drop a wire on empty canvas (filtered quick-add), drop a node on a wire, Tab quick-add, double-click to view, Delete with auto-bridge, duplicate/copy/paste, tidy layout, frames. Automatic Convert insertion with an adapter mark. A cycle is refused with "This would create a loop". Performance target: 300 nodes under 3 ms UI time per frame **in a release build**, with off-screen cards culled, fewer wire segments at low zoom and text hidden below 50 % zoom; in debug builds the number is reported, not gated.

**Stack view**: a stack is a maximal chain joined primary-output to primary-input with single consumers. Column cards, tail on top; add, reorder, delete and bypass are the same `Edit`s as in the graph.

**Viewport tools**: Navigate; Move (translate, rotate, scale handles with snapping); Path (add, insert, move, delete knots, Bezier handles, closed toggle, per-knot width/elevation/strength; road segments over the grade limit are drawn in a warning colour with a pattern); Paint (Paint, Erase, Raise, Ridge, Carve, Flatten; strokes are ray-cast onto the displayed terrain and stored in world coordinates, so painting on the pinned downstream result edits the upstream node); Region; Reference overlay (image, opacity, placement, lock; never affects builds); Variations sheet (8 thumbnails, strength; one undo step); Render sheet.

**Keyboard**: Ctrl+N/O/S/Shift+S, Ctrl+Z / Ctrl+Shift+Z, Ctrl+X/C/V/D, Ctrl+A, Esc, Delete, Tab quick-add, Ctrl+K command palette, Ctrl+F library search, Ctrl+, settings, F frame, Ctrl+1/2 Graph/Stack, Ctrl+L tidy, Ctrl+Alt+S / Ctrl+Alt+I panels, Ctrl+B build, Ctrl+. cancel build, Ctrl+= / - / 0 UI scale, F6 / Shift+F6 pane cycle, Ctrl+Shift+D theme, F1 node help. Tool keys work the same in every pane: V Navigate, W Move (E rotate, R scale), P Path, B Paint, G Region. Graph commands use other keys so no letter has two meanings: Ctrl+E bypass, Ctrl+P pin preview. Single letters never act in a text field.

**Context menus** (right-click or Shift+F10 or Menu key): node (View, Pin, Bypass, Duplicate, Copy, Delete, Reset, Help), wire (Insert Node, Delete), canvas (Add Node, Paste, Tidy, Frame All), stack row, layer row, palette (Apply, Find Similar, Copy, Edit, Delete), viewport (Frame, Top View, display mode). **Tooltips** on every toolbar item and icon button after 600 ms, with the shortcut. **File drop**: an image or mesh creates an Import node; a `.terrane` file opens; a `.tpal.json` is added to the library.

**Theme**: modern flat dark interface, as shown in the approved mockup (`docs/mockup/screens-1.png`, `docs/mockup/screens-2.png`; token and class reference `docs/mockup/theme.css`; canvas https://claude.ai/artifact/PvcwMqBd66qq4L6vDGVX11). Tokens in `terrane-ui-kit`. Fonts bundled with licences: Inter (all interface text, sentence case), JetBrains Mono (numeric values and key caps only), Lucide icons (16 px line icons, stroke 1.5). Type scale 11/12/13/15. 4 px spacing grid. Radii: 4 controls, 6 cards and panels, 8 dialogs. **Control heights 26 and 28; the smallest interactive target is 24 x 24** (20 px is used only for non-interactive rows). Borders 1 px. No glass, no blur, no gradients on surfaces or controls; a shadow (0 12 32, 50 % black) only under dialogs and floating panels. Focus ring 2 px accent. Motion 120/200 ms, 0 with Reduce motion. **Dark is the designed theme and the default.** Dark colours: window #17181B; panel (sidebar, inspector, toolbar) #1F2024; card and node body #26282D; row hover #2B2D33; field #141518; viewport and graph canvas #121316 (graph has a 16 px dot grid); separator #2E3036; control border #3D4048; text primary #E7E8EB; text secondary #9A9EA7; accent #3D8BFD (selection, slider fill, focus); accent fill for the primary button #2F6FD0 with white text (4.5:1); selection tint accent at 15 %; success #58C27D; warning #E5A73B; error #F0685F. One solid accent button per window. Selected state is an accent border or accent tint, never an inverted block. Data-kind colours (ports are 10 px circles, wires 1.5 px in the colour of the port they leave): height #C9CCD3, mask #58C27D, water #4AA8E8, color #E58A5A, path #C78BF0, points #E5A73B. Node category colours (3 px bar on top of a node card, 8 px square in the library): landform #8FB86A, erosion #D9895B, water #4AA8E8, snow and sand #B9C4D6, rock #A58F7A, route and path #C78BF0, color #E5708F, life #58C27D, mask #58C27D, output #9A9EA7. Colour is never the only signal: each port also has a label and each status has a word. A Light theme is a second token set with the same accent and the same structure (window #ECECEC, panel #E3E3E5, content #F6F6F7, canvas #DCDCDF, control #FFFFFF, separator #C9C9CD, text #1D1D1F / #5C5C61, accent #0A6CDE); it is built after the dark theme and is first on the cut list for K1. Six accent presets. A unit test checks 4.5:1 contrast for every text/background pair. Modes: Dark (default), Light, Match System. Match System reads the theme from the window system through egui; if that gives nothing it runs `gsettings get org.gnome.desktop.interface color-scheme` once; if that fails it uses Dark. It is best effort on Linux. The app opens with a plain splash screen (name, load steps, progress line), then the Welcome sheet.

**Accessibility**: labels on every widget and canvas item; full keyboard access; visible focus; UI scale 80-200 %; Reduce motion; Increase contrast; colour is never the only signal. Limits: painting needs a pointer; screen-reader quality depends on AT-SPI and egui.

**HIG checklist** (owned by K1, verified in A11): title bar and unsaved mark; minimum target 24; one meaning per key; context menus; tooltips with shortcuts; file drop; one document per window; toolbar labels and overflow; destructive buttons never default; empty states with one primary button; sheets only for decisions that block.

**Empty states and errors**: inline field validation; node badge + inspector banner + Issues popover; toasts for background events; modal sheets only for unsaved changes, overwrite, revert, recover, out of disk.

**Onboarding**: Welcome sheet (recents, templates, New Blank, Open). Templates (D3): Blank, Mountain Range, Canyon, Dune Field, River Valley, Island and Coast, Glacial Valley, Imported Heightmap, Rock Outcrop, Cliff Face (Scarp landform + Rock Layers + Rock Joints + Volume Displace with horizontal direction), Layered Construction, Layered Erosion (its ice step is optional and is left out if N14 is cut), Planet / Material Tile. Three coach marks. Help > Node Reference is generated from `NodeSpec`.

**Automation**: `terrane-app [FILE] --template --fixtures --script <file.jsonl> --exit-after-script --screenshot --window-size --ui-scale --theme --no-animations --fixed-dt --config-dir --preview-res --threads --dump-ui --record-frames <dir|pipe> --log-json --offscreen`. Script steps: `action`, `click`, `drag`, `key`, `type`, `scroll`, `wait`, `screenshot`, `dump_ui`, `caption`, `assert`. Targets: HitRegistry `label`, `node`/`port`, `pane` + `uv`, `pos`. A failed step writes `failure.png` and the UI dump and exits 1. M1 scripts run on fixture documents (`tests/fixtures/*.terrane`, built from the trial pack, one fixture node per ParamKind). Scripts that need real packs and templates are in Q3.

## 5. Build and export

**Build tab**: profile pop-up; Area (whole terrain or region); Resolution 1024 ... 262144 with metres per pixel; tiling and halo readout; context resolution; memory budget with estimated peak; seed; bypass cache; output folder template; outputs; estimate of time and disk (output + scratch + refine levels) from the plan formula; Build. During a build: tile grid coloured by state, percent, elapsed, remaining, Cancel, Show Log, Open Folder. Above 4096 tiling is always used. Notices list overrides, Pull inputs read at 8K, and Global nodes whose structure stops at S.

**Profiles**: `{name, res, tile, context_res, region, seed, vary_seed, bypass_cache, mem_budget, threads, out_dir, outputs[]}`. Built in: Draft 1K, Preview 4K, Final 8K, Large 16K, Huge 64K, World 256K (tiles only), Region x4.

**CLI**: `terrane eval <project> --node --res --out [--action node:id]`, `info`, `nodes`, `plan`, `build <project> --profile|--profile-json --resume --force --progress json`, `bench`, `convert`, `cache`, `palette extract`, `render`. Exit codes: 0 done, 1 error, 2 cancelled, 3 preflight refused.

**Formats**

| Format | Use | Single-file cap | Notes |
|---|---|---|---|
| PNG 16-bit grey, 8-bit RGBA | height, masks, colour | 16384 | streamed by rows; ordered dither for 8-bit |
| WebP lossless 8-bit RGBA | colour maps, masks, previews | 16383 (format limit) | `image-webp` crate; not offered for height (8-bit only) |
| TIFF u16 / f32, BigTIFF above 4 GiB | height | 65536 | strips; smoke-tested in E0a, fallback EXR and tiles |
| OpenEXR f32 / f16 | height + masks, render passes | 16384 | |
| RAW r16 / r32 + JSON sidecar | any | none | written at offsets in any tile order |
| OBJ, binary PLY mesh | terrain and water surface | 4096 x 4096 vertices | regular grid, UVs, optional skirt; water masked to depth > 0 |
| Point cloud CSV, binary PLY | fragments, plants, habitats | streamed | x, y, z, scale, yaw, class, r, g, b |
| SVG | contours from Map Sheet; paths of any path node (roads, rivers, envelopes) | 8192 input | node action; paths are written in world units with a viewBox |

Tile sets: naming tokens `{name} {channel} {x} {y} {row} {col} {lod}`; any tile size including 2^n+1; `shared_edge`; `y_up`. Height normalisation: fixed world range (default) or measured range. Every build writes `manifest.json` with hashes and `complete`.

### 5.1 Tempestarium: weather export (v1) and climate pack (end phase)

Tempestarium is the user's own weather and climate sandbox (repository kosbrown/Tempestarium, one HTML file). Its "Your own world" panel reads a heightmap and four typed values. The facts below come from its source (`readHeightFile`, `makeWorld`):

- Image: SVG, PNG, WebP or JPG; light = high, dark = low; luminance times alpha; 8 bits. The image is fitted into a 1000 x 1000 square; space outside the image is open sea. Heights are normalised from the darkest to the lightest pixel. An image with less than 2 % range is refused.
- Typed values: Sea level 1-90 % of the normalised range; Highest peak 200-9000 m (land runs from the coast at 0 m to this value); World width 200-5000 km (west to east, the map is square); latitude as a centre value (-70 to 70) or as north and south edges.
- The model grid is 200 x 200 cells. Water joined to the map edge, or a large water body, is sea; small closed water is a lake. Sea is deeper where the image is darker.

**v1, package X1 "Tempestarium export" (M4).** An Output preset and a CLI command `terrane export tempestarium <project> --node <id> --out <dir>`. It writes:
1. `tempestarium-height.png`: 1000 x 1000, 8-bit grey, the whole square terrain, resampled with an area filter. The sea level comes from the Sea Level node when the graph has one, else from a field in the preset. Heights below the sea keep their relative depth, so Tempestarium gets a sea floor. Ordered dither is off (it would add noise to a 200-cell model).
2. `tempestarium-settings.txt` (and the same as JSON): the exact values to type: Sea level in % = round(100 x (sea - min) / (max - min)), Highest peak in m = max height above the sea, World width in km, centre latitude (from the project's latitude setting, which the sun position already uses). Each value is checked against the Tempestarium range and the file says so when a value was clamped.
3. Warnings, in the Build notices and in the settings file: world width under 200 km (Tempestarium's minimum; the default Terrane world is 16.4 km, so a weather export needs a larger world or the user accepts the 200 km reading); sea level outside 1-90 %; peak outside 200-9000 m; terrain range under 2 %.
The export does not change Tempestarium. Test: the exporter's own reader repeats the Tempestarium normalisation and sea test in Rust and checks that land fraction and peak agree with the Terrane terrain within one grey level.

**End phase, milestone M5 "Climate" (after delivery M4; not part of v1).** A native port of the Tempestarium model, so the weather runs inside Terrane and its results drive other nodes. The pack is named `climate` (the name `weather` is taken by the mineral-staining pack N18).
- **N21a Climate kernel** (crate `terrane-climate`, headless): port of the model to Rust: 200 x 200 grid (the grid size becomes a parameter, 100-400), 30-minute steps, sun, heat, wind with a set direction, water vapour, clouds, rain and snow, soil and snow cover; one full year gives four seasonal means. The ERA5 climate tables by latitude are taken from the Tempestarium file with the attribution that the ERA5 licence needs. Ocean currents and tides are a second step (N21c) and are cut first. Test: for the built-in comparison cases, seasonal means agree with the JavaScript model within a stated tolerance (the two run the same steps; exact bit equality is not promised).
- **N21b Climate nodes** (pack `climate`): node **Climate** (inputs height, water; params latitude, wind, season, grid size; locality Global with a fixed small grid, so it is cheap in tiled builds; outputs per season: rainfall, snowfall, temperature, wind speed, wind direction, humidity, cloud cover) and node **Weather State** (one moment: season, day, time). Uses: rainfall drives Hydraulic Erosion rain masks and river discharge; temperature and snowfall drive Snow Cover and Ice Flow; rainfall and temperature drive Habitat (vegetation) in place of the simple climate guess; wind drives Wind Sand. Viewport: the climate outputs show as map layers with the standard gradients.
- **N21c Ocean and tides** (optional): surface currents, sea temperature, tides as extra outputs.
- Limits, stated in the node help: this is a worldbuilding model on a coarse grid, not a forecast and not a full climate model; a terrain under 200 km wide has almost one climate, so the node warns there.

## 6. Milestones and work packages

**The `workPackages` list in the JSON part of this plan is the only source for ownership, dependencies and definitions of done.** The table below is a summary of it.

Order: P0 (plan page). M0: E0a, then E0b, then E1-E8 and B1 in parallel, E1c, E7, then E1b (contract trial and freeze). G1 (name approval) runs during M0. M1 (app shell) starts after E0a/A0; M2 packs start only after E1b **and** G1. M3 after its dependencies. M4 last. I0 (integrator) runs through all of them. Every package: no warnings under `clippy -D warnings`, edits only files it owns, documents public items, ships tests, quick-tier tests finish in 60 s per test with the sizes of section 2.3, uses no name on the deny-list.

| ID | Title | Milestone | Depends on |
|---|---|---|---|
| P0 | Plan page (HTML with three diagrams) | Plan | - |
| E0a | Workspace, module lists, spikes, CI, deny-list | M0 | - |
| E0b | Types and contract draft, in-memory backend | M0 | E0a |
| I0 | Integrator (standing) | M0-M4 | E0a |
| G1 | Name approval gate | M0 | E0b |
| E1 | Evaluator (direct mode, levels, fusion, preview) | M0 | E0b |
| B1 | Tile store | M0 | E0b |
| E1c | Tiled request mode | M0 | E1, B1 |
| E2 | Ops: filters, geometry, volume rule | M0 | E0b |
| E3 | Noise and scatter | M0 | E0b |
| E4 | Flow kernels | M0 | E0b |
| E5 | IO | M0 | E0b |
| E6 | Project, resources, paint model | M0 | E0b, E8 |
| E7 | Testkit | M0 | E1, E1c |
| E8 | Colour library | M0 | E0a |
| E1b | Contract trial, fixtures, freeze | M0 | E1, E1c, E7, E2, E3, E6 |
| E9 | CLI skeleton | M0 | E1b, E5 |
| Q1a | Kernel benchmarks, first baseline | M0 | E2, E3, E4, B1, L1 |
| K1 | UI kit base | M1 | E0a |
| K2 | UI kit editors | M1 | K1, E8 |
| A0 | App hosts and panel trait | M1 | K1, E0b |
| A1 | State, actions, undo, engine bridge | M1 | A0, E1, E6 |
| A2 | Automation | M1 | A0, A1 |
| A3 | Graph panel | M1 | K1, A1, A2, E1b |
| A4 | Stack panel | M1 | K1, A1, A2, E1b |
| A5 | Inspector panel | M1 | K1, K2, A1, A2, E1b |
| A6 | Sidebar, toolbar, status bar, welcome | M1 | K1, A1, A2, E1b |
| L1 | Light kernels | M1 | E0b |
| V1 | Viewport renderer core | M1 | E0b |
| A7 | Viewport panel and render bridge | M1 | A1, A2, V1, L1, E1c, E1b |
| N01-N19 | Node packs (one crate each) | M2 | E1b, G1, plus kernels (see JSON) |
| V2 | Viewport renderer features | M2 | V1 |
| A8 | Viewport tools | M2 | A5, A7, V2, E6, E1b |
| A10 | Colour library panel | M2 | K2, E8, A1, A2, A6 |
| B2 | Build planner, driver, export of Output nodes | M3 | E1c, B1, E5 |
| B3 | Tiled export | M3 | E5, B1 |
| B4 | CLI build commands | M3 | E9, B2, B3 |
| A9 | Build panel | M3 | A1, A2, A8, B4 |
| L2 | Bake and camera render kernels | M3 | L1 |
| N20 | Pack render, CLI render and palette | M3 | L2, E9, E1b, G1, N16, N17 |
| A11 | Shell polish, HIG checklist, accessibility | M3 | A3-A10, N08, N09, N17, N20 |
| Q1b | Measured estimates | M4 | Q1a, B4, packs |
| Q2 | Scale verification | M4 | B4, N01, N02, N11 |
| D3 | Templates and feature status file | M4 | N01-N19, E9, A11 |
| Q3 | End-to-end UI suite | M4 | A11, D3 |
| R1 | Human visual review gate | M4 | D3, Q3 |
| D1 | Packaging, README | M4 | Q1b, Q2, A11, Q3 |
| D2 | Explainer and demo video | M4 | D1, Q3, D3, R1 |

## 7. Coverage matrix (every feature in the user's list)

Status: **v1** = as described; **v1-reduced** = in v1 with the stated limit; **later** = not in v1. The JSON `coverage` list carries the full notes.

| Group | Feature | Status | Package | Parts and limit |
|---|---|---|---|---|
| Headline | Terrain generation from editable shapes | v1 | N02, N05, N03, N08, A8 | Landform (13 kinds), Sketch Height, Profile Sweep, Layer Stack, Move tool |
| Headline | Hydraulic erosion | v1-reduced | N11 | Drainage is solved at S (max 8192); refine levels sharpen, they add no new rivers. CPU minutes at 8K |
| Headline | River simulation | v1-reduced | N12, A8 | River Channel. One channel per guide, no braiding |
| Headline | Dune simulation | v1-reduced | N13 | Wind Sand at 1K-2K; ripples are procedural |
| Headline | Road and spline design | v1-reduced | N04, A8 | Route Grade, Assist action, Path tool. No bridges, tunnels, junctions |
| Headline | Terrain surfacing | v1-reduced | N17, N16, N18 | Palette Map natural mode, data maps, Color Layers, Mineral Staining. Colour only |
| Headline | Graph and stacks | v1 | A3, A4 | Subgraphs later |
| Headline | Live 8K previews | v1-reduced | E1, E1c, V1, A7 | See the three limits in the JSON note |
| Headline | Large terrain builds up to 256K | v1-reduced | B1, E1c, B2, B3, Q2 | Tested in parts; no complete 256K run here; hours unknown until measured |
| Terrains | Geological primitives | v1 | N02 | Landform kinds |
| Terrains | Parametric terrain design | v1 | N02 | Geometry, Silhouette, Deformation, Profile, Blend |
| Terrains | Simplified creation | v1 | N02, N06, A5 | Landform + Surface Style, Expand action |
| Terrains | Vector tools | v1-reduced | N03, N12, A8 | Path nodes, envelopes, lake shapes. No shape booleans |
| Terrains | Road design | v1-reduced | N04, A8 | As the headline item |
| Terrains | Terrain drawing | v1-reduced | N05, E6, A8, V2 | No pressure or smudge; 256-512 px during a stroke |
| Terrains | Volume-preserving surface nodes | v1 | N06, E2 | Holds with masks too; about 1 % of the change above 48 px keep-scale |
| Terrains | Construction (layers editor) | v1 | N08, K2, A5, A8 | Layer Stack; rotated layers above 8K read at 8K |
| Terrains | Rock formation tools | v1-reduced | N06, N07 | No overhangs; rock types are presets |
| Terrains | Terrain transposition | v1 | N08 | Detail Transfer, volume kept in Add mode for all settings |
| Terrains | 3D model import | v1-reduced | N09, E5, V2, A8 | OBJ, glTF, STL; top-down; no mesh colour |
| Terrains | Effect painting | v1 | E1, N05, A5, A8 | mask + strength, Paint button |
| Terrains | Terrain transforms | v1-reduced | N08, A8 | Placement, Move tool; above 8K a rotated source is read at 8K |
| Terrains | World space | later | - | Groundwork only |
| Terrains | Terrain mutations | v1-reduced | E0b, N10, A8 | Variations sheet, Variant node |
| Terrains | 2.7D terrain and displacement | v1-reduced | N10 | Top envelope + overhang mask |
| Terrains | Open-ended creation | v1-reduced | N10, V2, D3 | Pattern, Sphere Noise, Cliff Face template; cliffs are steep heightfields |
| Simulations | Erosion (hydraulic, thermal, gravitational) | v1-reduced | N11 | Same limit as the headline row; thermal mass exact |
| Simulations | River simulation with reference heightmap | v1-reduced | N12, E1 | One channel per guide |
| Simulations | Water simulation | v1-reduced | N12, B2, E5 | Static fill; water heightfield and grid mesh export |
| Simulations | Sand simulation | v1-reduced | N13 | One wind direction per node |
| Simulations | Advanced erosion workflows | v1-reduced | N11, N15, N14, D3 | Limited by S; ice step optional |
| Simulations | Thermal erosion | v1 | N11 | All listed options |
| Simulations | Snow simulation | v1 | N13 | No wind transport |
| Simulations | Glacier and ice floe simulation | v1-reduced | N14 | 256-512 grid; first on the cut list |
| Simulations | Glaciation | v1-reduced | N14 | Simple moraine; on the cut list |
| Simulations | Debris simulation | v1-reduced | N15, B2, E5, V2 | Viewport shows a subsample |
| Simulations | Vegetation simulation | v1-reduced | N15 | Static; dots in the viewport |
| Simulations | Ecosystem tools | v1-reduced | N15, K2 | 4 layers x 4 species |
| Simulations | Global simulation masks | v1 | E0b, N15 | Masks kind, Mask Collector, Mask Split |
| Simulations | More snow tools | later | - | Roadmap |
| Color | Color erosion | v1-reduced | N18 | Pigment Transport, steady state at S |
| Color | Layered texturing | v1 | N17, K2 | Color Layers |
| Color | Color library | v1 | E8, A10, K2 | All listed functions |
| Color | Colorize | v1 | N17 | Palette Map; rule-based natural mode |
| Color | Large palette library from real landscapes | v1-reduced | E8 | 2,400 procedural + about 120 curated; not from real data |
| Color | Synth | v1-reduced | N17, A10 | Photo Gradient + Lookup Map; statistical |
| Color | Data maps | v1 | N16, L1, N01 | Slope, Curvature, Soil Cover, Occlusion, Sun Shadow, Sun Exposure |
| Color | Geological maps | v1 | N11, N12, N13, N16 | sediment, soil_flow, wear, snow_depth, flow_dir |
| Color | Water color | v1 | N17 | Water Tint |
| Color | Weathering | v1-reduced | N18 | Mineral Staining at S |
| Color | Rendering as light and shadow baker | v1-reduced | L2, N20 | Horizon and sweep methods, CPU |
| Color | Renderer with GI, volume fog, atmosphere | v1-reduced | L2, N20, A11 | One or two bounces; on the cut list |
| Color | Cartography | v1-reduced | N19 | Map Sheet; labels are contour elevations |
| Build | 256K builds | v1-reduced | B2, Q2 | Not run end to end here |
| Build | Hybrid builds | v1 | E1, E1c, B2 | Budget, tiles, base solve + refine levels |
| Build | High-resolution region builds | v1 | B2, A9, A8 | Linked to the full graph |
| Build | Build area and profiles | v1 | B2, B4, A9 | Profile, seed, bypass cache, output, cancel, resume |
| Build | Per-node resolution override | v1 | E1, A5 | 256 to 8192 or Inherit |
| App | HIG layout and behaviour, theme, light/dark, keyboard | v1 | K1, K2, A0-A7, A11 | Screen reader support and Match System are best effort |

## 8. Risks and mitigations

See the JSON `risks` list (24 items). The five largest: the contract freeze; unmeasured performance; the limit of simulated structure at S; no complete 256K run; and the amount of work (about 65 packages). Cut order if time runs short: refine levels above 32K are not cut (they are required for honest 256K erosion); cut instead, in this order: Ice pack, Camera View render, Habitat Layers table, Map Sheet labels and SVG, Assist route, Contour Surface.

## 9. Test strategy

- **Node conformance**: the 11 rules of 2.3, per pack (`check_pack`) in the quick tier, registry-wide in the full tier. Sizes per locality; coarse-path set-up (rule 3b) for every Global, Halo-fallback and far-field node.
- **Contract trial** (E1b): one node per locality and data kind, tiled and direct, before the freeze.
- **Golden images**: `tests/golden/<node>/<case>.png`, 256 x 256, 16-bit, tolerance 2/65535, plus hillshade PNG. Cap 200 files.
- **Analytic tests** per pack (talus cone, Halfar, sinuosity, wall shadow length, pyramid rasterisation, contour counts, volume with and without mask, 4096-cell flat at 4000 m for flow routing, dense scatter at several tile splits).
- **IO**: proptest round trips; stitch test; sparse large-offset tests; ImageMagick `identify`.
- **Build**: tiled against direct at 4096; resume after kill; cancel; memory cap with app + child; plan arithmetic; scratch preflight; Q2 scale runs.
- **UI tier A** (`cargo test`, no X server): kittest host with its own lavapipe device; panel crates test without wgpu through HitRegistry queries. **UI tier B**: `xvfb-run` with scripts.
- **UI goldens**: ImageMagick compare, under 0.5 % differing pixels, light and dark; Mesa version pinned in the manifest.
- **Smoke scripts** on fixtures (M1-M3): `open_fixture`, `graph_edit_undo`, `inspector_params`, `stack_reorder`, `spline_edit`, `paint_mask`, `transform_gizmo`, `region_build`, `color_library`, `keyboard_only`. On real packs and templates (A11, Q3): `new_template`, `layers`, `theme_light_dark`, `error_missing_file`, and the e2e scripts.
- **Performance**: criterion benches per crate; Q1a baseline after M0; Q1b full tables; 25 % regression gate; a Q1b check that the Mountain Range template reaches the 8K rung within the 7.5 GB budget.
- **CI**: quick tier under 15 minutes for changed crates; full tier in release, nightly and at merges.

## 10. Decisions only the user can make

1. Accept partial proof of 256K (full 16K and 32K, sparse 256K blocks, one 256K tile row)? Recommended: yes.
2. Accept the palette substitute (2,400 procedural + about 120 curated, not from real landscapes)? Recommended: yes.
3. Approve the node names (gate G1) before any pack is written. Recommended: review `docs/names.md` once; add any name you know from another product to the deny-list.
4. Cut order: Ice pack, Camera View render, Habitat Layers table, Map Sheet labels and SVG, Assist route, Contour Surface. Recommended: accept.
5. Default context resolution: 4096, with 8192 in the Final and World profiles. Recommended: yes.
6. Default preview simulation resolution: 1024 (fast, main structure matches the build) or "Same as build" (exact, slower). Recommended: 1024.
7. Default world: 16,384 m square, heights 0 to 4,096 m. Recommended: yes.
8. Linux conventions: in-window menu bar, Ctrl as the primary modifier, in-app file browser. Recommended: yes.
9. Default build output precision: 16-bit exports, float store up to 64K, 16-bit store at 256K. Recommended: yes.
10. Product licence (the LICENSE file in D1). Recommended: decide before D1; proprietary "all rights reserved" by default if no choice is made, because an open licence cannot be taken back.
11. Visual review (gate R1): who looks at the contact sheets of landform kinds, surface styles, palettes and templates, and when. Recommended: the user, once, after Q3; allow one round of tuning.
12. Delivery details: silent captioned demo video, English-only UI, tar.gz as the guaranteed package. Recommended: yes.

## 11. Critic findings and answers

Blockers and majors are all resolved in the plan text above. One line each:

1. **(blocker) All packs in one crate, one target directory.** Accepted. One crate per pack, simulation kernels inside the pack, thin `terrane-nodes`, own worktree and target per agent, `check_pack` per pack, registry-wide run only at integration (2.1). Extended to the app: one crate per panel, no wgpu in panels.
2. **(blocker) Contract frozen before any Global/Pull/Vector node exists; E0 too large.** Accepted. E0 split into E0a and E0b; `EvalCtx` wraps `&dyn CtxBackend`; new package E1b runs a trial node per locality and data kind through E1, E1c and E7; freeze only after E1b (2.3).
3. **(major) No hook for node-specific commands.** Accepted. `NodeSpec.actions`, `run_action`, `ActionResult`; inspector renders them; `propose` moved to core.
4. **(major) Pull nodes break planning and the 3-row bound.** Accepted. `input_regions`; fetch outside it is an error; footprints over 4 tile rows fall back to a world field at 8K with a notice; limit stated for Placement (2.5).
5. **(major) 64x upsample cannot sharpen; detail re-added on river beds; aliasing in `down`.** Accepted. Refine levels at x4 steps, supersampled context inputs, detail damping by deposit and channel masks (2.5, 3.11). If the levels are cut, the coverage note changes as written in 2.5.
6. **(major) Conformance never exercises the coarse path.** Accepted. Rule 3b: forced context resolution /4 and /16, halo cap 32, odd offsets, 3 x 3 tiles; reference is direct mode at the same context resolution; full-resolution accuracy is reported.
7. **(major) Direct mode at 8K does not fit the budget.** Accepted. Tiled mode above 4096 including the preview, tiles streamed to viewport pages, chain fusion, 16-bit float colour cache, app cache shrinks to 1 GB during a build, B1 and tiled mode moved to M0 (2.4).
8. **(major) Scratch I/O and the 1.6 h estimate.** Accepted. Materialisation rule, direct evaluation of Pointwise upstream on padded tiles, scratch in the preflight, time as a formula, 256K hours marked unknown until Q1b.
9. **(major) Dev profile too slow for tests.** Accepted. opt-level 3 for core, light and packs; dependencies at 2; conformance sizes per class; quick and full CI tiers.
10. **(major) Simulation layout changes between preview rungs.** Accepted. Stable layout (never below S), hierarchical routing from base level 512, `preview_sim_res`, structural coherence test (2.5, rule 4).
11. **(major) Texture formats and pages.** Accepted. R32Float with `textureLoad`, array-texture pages with gutters, CPU mips, no optional features, page-boundary test (2.7).
12. **(major) Tier A harness and AccessKit under Xvfb.** Accepted. `AppCore::ui` without eframe types, kittest host with its own device, HitRegistry targets, explicit `enable_accesskit` (2.8, A0).
13. **(major) Wrong or missing dependencies.** Accepted. Table and JSON corrected; fixtures replace templates in M1; module lists belong to E0a only; Q1 owns only docs/perf and tools/bench.
14. **(major) Manifests and hot files.** Accepted. E0a declares benches and dev-dependencies; integrator role I0 with request files; full enums at the start plus `Action::Panel` and `Edit::Custom`; one Panel trait.
15. **(major) Pixel alignment and per-input halos.** Accepted. `align_px`, `halo_m(.., input)`, rotated grids only in `prepare`.
16. **(major) Water and River tile phases.** Accepted. Constrained local flood with outlet clamp and declared halo; river bank levels stored in `prepare`.
17. **(minor) Epsilon fill in f32.** Accepted. No epsilon; labelled flood plus integer flat resolution; test with a 4096-cell flat at 4000 m.
18. **(minor) Fetch from rayon threads.** Accepted. Fetch is a lookup of pre-fetched regions, entry thread only.
19. **(minor) Scatter passes.** Accepted. Undecided points dropped; halo 4 x r.
20. **(minor) Graph frame target and lavapipe goldens.** Accepted. Release-only gate, culling; A0 measures software frame time; Mesa version pinned, goldens skipped on mismatch.
21. **(minor) Horizon scan and sun sweep cost.** Accepted. Half-resolution AO and bounce by default, 8 far directions, sun-aligned coarse grid, both in Q1a.
22. **(blocker) Node names.** Accepted. All flagged names changed, plus neighbouring ones as a precaution (3). Deny-list file and CI test in E0a. Gate G1 before N01-N20. I cannot verify every remaining name against every product; that is what G1 is for.
23. **(major) Volume rule broken by the framework mask.** Accepted. Surface nodes are not framework-maskable; mask applied before the high-pass; volume test with a painted mask.
24. **(major) Detail Transfer volume.** Accepted. High-pass again after modulation; test with `match_amplitude = 1`, `slope_adapt = 1`.
25. **(major) Species masks, per-layer outputs, per-layer masks.** Accepted. Open `user.` mask keys, fixed `species_0..7` and `layer_0..3` outputs, `LayerList.inputs` with several variadic inputs; both shapes are in the E1b trial.
26. **(major) Scene Render and SVG as outputs.** Accepted. Both are node actions; Camera View's `eval` is a pass-through. No new locality.
27. **(major) "Preview predicts the build" and "interactive at 256-1K".** Accepted. Limits stated in the coverage row; stable layout; tiled rungs instead of stopping the ladder; Q1b budget check.
28. **(major) Inconsistent erosion statuses.** Accepted. Both rows are v1-reduced; the ice step in the Layered Erosion template is optional.
29. **(major) M1 packages need templates and packs.** Accepted. Fixture documents from the trial pack; real-pack scripts moved to A11 and Q3.
30. **(major) No CI before D1; Q1 too late.** Accepted. `xtask ci` in E0a; Q1a after M0, Q1b in M4.
31. **(major) Conformance cannot fit the time budget.** Accepted. Same answer as 9: sizes in `ConformanceCfg`, two tiers, written into the contract document.
32. **(major) Features without an owner.** Accepted. Assist route, Expand, Use viewport sun, Make palette, Flatten strokes, Export SVG are node actions (owner: the pack; buttons: A5). Convert insertion: A3. Output-node export for direct and tiled builds including meshes and points: B2 (`build/export.rs`). Match System: K1 with the stated fallback.
33. **(minor) Soil flow map; lakes from a path.** Accepted. Standard output `soil_flow`; `lake_shapes` input on Water Bodies.
34. **(minor) Cliff workflow undefined.** Accepted. Template "Cliff Face" in D3; the row says cliffs are steep heightfields.
35. **(minor) HIG gaps.** Accepted. HIG checklist in section 4, owned by K1 and verified in A11.
36. **(minor) Table and JSON disagree.** Accepted. The JSON is the only source; the table is a summary; D1 depends on A11 and Q3.
37. **(minor) Missing decisions and the plan page.** Accepted. Decisions 10 and 11; package P0 renders this plan as one HTML page with three diagrams before the build phase.
