# Import heightmap, Refine and the guided tutorial: design (M4)

Status: design only, no product code. Written 2026-12-23 for the user request "I will also need a
guided step-by-step tutorial within the app, an import option for heightmaps and adding nodes to
it to adjust the surface of that." Every new label is in section D.1 as *proposed*; the user
approves them before the merge (rule of `docs/names.md`).

Three parts, built by two agents (file lists in section E):

- **A. Import heightmap...** One command (File menu, Welcome sheet, shortcut, script action)
  that turns a height image into a coloured 3D terrain, as a new document or into the open one.
- **B. Refine.** One-click buttons on the Import node that insert ready-wired nodes after the
  imported height (one undo step each).
- **C. Tutorials.** A non-modal step engine with three lessons, stored as data files.

## 0. Today (facts this design builds on)

| Fact | Where |
|---|---|
| `file.import` ("Import...", File menu, help "Import an image or mesh as a node.") exists, routed to panel `files`. **No panel has the id `files`**, so it answers "not available". | `action.rs:133`, `dispatch.rs:90`, `menus.rs:38` |
| The Welcome sheet already has an "Import heightmap" button. It queues `Action::Import` only when panel `files` exists, else it shows "Not available yet". | `welcome.rs:131, 192` |
| Open and Save as use the **in-app file browser** (`file_browser.rs`, egui, HitRegistry rows, keyboard), requested with `AppCtx::open_file_browser(tag, ..)`. `rfd` is an optional dependency of `terrane-app` (feature `native-dialogs`) and is **not used** in any source file. | `core.rs:679`, `panel.rs:208` |
| Scripts never drive a file dialog: they use argument actions (`file.open_path {path}`, `file.save_to {path}`). | `tests/ui/*.jsonl` |
| Drop of an image adds an **unwired** Import node to the open document (empty or not). Its extension list misses `svg`, `gltf`, `glb`, which the Import node reads. | `drop.rs:32, 160` |
| Imported Heightmap template: Import (High 800 m) -> Hydraulic Erosion (30 it.) -> Thermal Erosion (40 it.) -> Water Bodies -> height Output; Palette Map (Natural, World) -> Water Tint -> colour Output; world 8192 m, heights 0..2048 m; sample `heightmap.png` 512 x 512, 16-bit grey. | `assets/templates/src/imported-heightmap.tspec` |
| Import parameters: `file`, `channel`, `levels`, `low` ("Low"), `high` ("High"), `fit`, `width`, `transform`, `edge`, `filter`, `deband` (Auto/On/Off), `deband_radius`; 8-bit notice text `EIGHT_BIT_NOTICE`. | `terrane-pack-import/src/import.rs` |
| Document world fields (Node tab, nothing selected): Width, Depth, Origin x/y, Lowest, Highest, Sea level, Seed; edit `Edit::SetWorld`. | `inspector/src/doc_props.rs` |
| Three coach marks after the first Welcome close (Find a node, Your graph, Build), probe `/panels/welcome/coach` (0, 1, 2, null), pref `coach_marks_done`. Eight UI scripts wait for `coach == null`. | `coach.rs`, `overlays.rs`, `tests/ui/` |
| Free chords: `Ctrl+I`, `Ctrl+Shift+I`, `Ctrl+Shift+T`. `Ctrl+Alt+I` is the inspector. Viewport digits 0-9 are camera presets; `Alt+1..7` are the new layer keys. | `keymap.rs` |
| The workspace has `serde_json`, not `toml`. | root `Cargo.toml` |
| Viewport layers (other workflow): pairing in `terrane_app_core::view_pair`, layer actions `view.layer_*` with check marks in the View menu, `/panels/viewport/pair`. | `docs/dev/m4/viewport-layers-design.md` |

## A. Import heightmap...

### A.1 Command, menu, shortcut

The existing `file.import` is the only import command. It keeps its id (scripts, palette and
keymap stay stable); its label and help change:

| Id | Label | Menu | Shortcut | Help |
|---|---|---|---|---|
| `file.import` | **Import heightmap...** | File, after Revert (where "Import..." is) | **Ctrl+Shift+I** | "Make a terrain from a height image or a mesh." |
| `file.import_path` (new, args, hidden) | Import file | none | none | "Import the file at a path." Args: `path` (string), `into` = `"new"`, `"add"` or `"ask"` (default `"ask"`). |

- Shortcut: `Ctrl+Shift+I` is free. `Ctrl+I` is left free on purpose (the HIG keeps Command-I for
  "Get Info" and italic). `Ctrl+Shift+I` is Global scope (it has Ctrl). The keymap test "no chord
  has two meanings" covers it.
- `dispatch::owner_panel`: `Import` and `ImportPath` go to the new panel id **`import`** (the
  import controller, A.6). `Export` keeps `files` (not part of this work).
- The Welcome button "Import heightmap" queues `file.import` with the hint "new document"
  (`ImportFrom::Welcome`, see A.3). Its "not available" branch goes away.
- Command palette: listed automatically (it reads `ACTIONS`).

### A.2 File dialog

Reuse the in-app file browser, as Open does (no `rfd`: it is unused today, needs a portal or GTK
at run time and cannot be driven by scripts or kittest).

**Changed on 2026-12-27**: the same `FileBrowser` value now opens the file dialog of the desktop
(`terrane_app_core::native_dialog`, `rfd` through the XDG portal). The browser below is shown when
the desktop has no file dialog, and always in scripts, tests and `--offscreen`. The dialog of the
desktop cannot show the extra button "Generate heightmap" or the confirm label "Import"; the
command stays in the File menu, on the Welcome sheet and on an empty Import node.

```
+- Import heightmap ------------------------------------------------+
| [<] [Home]  / home / ana / maps                                   |
|---------------------------------------------------------------------|
|  [dir]  dem-tiles                                                  |
|  [img]  alps-16bit.png                                 8.2 MB     |
|  [img]  island.r16                                     2.0 MB     |
|  [3d]   crater.glb                                     1.1 MB     |
|---------------------------------------------------------------------|
| Show [ Height images (png, tif, exr, ...)  v ]   [Cancel] [Import] |
+---------------------------------------------------------------------+
```

- `FileBrowser::open_file(start).with_title("Import heightmap").with_confirm("Import")` with
  three filters: **Height images** (png, tif, tiff, exr, jpg, jpeg, webp, r16, r32, raw, svg),
  **Meshes** (obj, gltf, glb, stl), **All files**. If the browser has no title or confirm-label
  setter yet, add them (small, additive).
- One extension list for the app: `terrane_pack_import::IMAGE_EXTENSIONS` and
  `MESH_EXTENSIONS` (pub consts, additive). `drop.rs` uses them too, so drop and dialog accept the
  same files (fixes the missing svg, gltf, glb).
- Start folder: `prefs.extra["import_dir"]` if it is a folder, else the document's folder, else
  home. A finished import writes `import_dir`.
- Tag `"import"`; the controller takes the choice with `take_file_path("import")` and queues
  `file.import_path {path, into}`.
- **Headless and scripts**: `file.import_path` does everything after the dialog. A UI script can
  also open the real dialog (`file.import` or the menu), check it (`{"label": "Import heightmap",
  "role": "sheet"}`) and press Escape; the browser's rows and keys are already covered by its own
  kittests.

### A.3 Flow

```
 File > Import heightmap...  /  Ctrl+Shift+I  /  Welcome "Import heightmap"
        |
        v
  file browser (tag "import") --cancel--> nothing changes
        | path
        v
  file.import_path {path, into}
        | into = "ask" and the document is not empty?
        |----yes----> sheet "Import heightmap" --Cancel--> nothing changes
        |               [Add to this document] [New document]
        v                     |                      |
  read file facts (IO thread) <-----------------------
        | error -> toast "Cannot read <name>: <reason>." nothing changes
        v
  New document                          Add to this document
  (unsaved changes: the usual           one transaction "Import <name>":
   "Discard changes?" sheet first)        Import node + wire to a free height
  starter document (A.4)                  Output, else a new height Output
        \______________________________________/
                         v
  select the Import node, Node tab, "Import settings" highlighted (A.5),
  viewport: Color layer on, view the height Output, Frame
```

`into` rules: Welcome -> `"new"`. Menu, shortcut, palette -> `"ask"`, which becomes `"new"`
without the sheet when the document is empty (no nodes, not dirty, no path). Drop of one image
file -> `"new"` on an empty document, else `"add"` (no sheet; a drop on an open document means
"add it here"). A drop of several files keeps today's behaviour per file but uses the same wiring.

The sheet (a decision that blocks, so a sheet is right by the HIG checklist):

```
+- Import heightmap ---------------------------------------------+
|  alps-16bit.png                                                |
|  Make a new document from this file, or add it to the open     |
|  document as an Import node.                                   |
|                                                                |
|              [Cancel]  [Add to this document]  [New document]  |
+----------------------------------------------------------------+
```

"New document" is the default button (Enter); Cancel is Escape. Nothing destructive is default:
"New document" still asks "Discard changes?" when the document has unsaved changes (the existing
`may_discard` path).

**File facts.** `terrane_pack_import::probe_file(path) -> Result<FileFacts, String>` (new pub
fn, additive; reads the header only, plus a full decode for float files):

```rust
pub struct FileFacts {
    pub kind: FileKind,            // Image | Svg | Mesh
    pub size_px: [u32; 2],         // mesh: [0, 0]
    pub bits: Option<u8>,          // 8, 16, 32 (float)
    pub float_range_m: Option<[f64; 2]>, // EXR, float TIFF, r32: min and max value
    pub sidecar: Option<SidecarWorld>,   // r16/r32 .json that Terrane writes: world rect, heights
}
```

### A.4 The starter document ("New document")

Built by a pure function `terrane_app_core::import::starter(name, path, &FileFacts, &Registry)
-> Project`, unit-tested. It is **built like the Imported Heightmap template** (same frame
titles, Output names `height` and `colour`, colour Output depth u8, Palette Map in Natural mode
with range World, same Import values) but **without** the erosion and water stages: those are
what the user adds with Refine (B). This keeps the first view honest (the user's own file) and
lets lesson 2 add each stage itself.

```
 Frame "Import"        Frame "Refine" (empty)     Frame "Colour"          Frame "Outputs"
 +--------+                                                               +-------------+
 | Import |--height---------------------------------------------------->  | Output      |
 +--------+      \                                 +-------------+        | height      |
                  \------------------value-------->| Palette Map |--color>| Output      |
                                                   | Natural     |        | colour (u8) |
                                                   +-------------+        +-------------+
```

Defaults from the file (named constants with a one-line reason each):

| Setting | Rule |
|---|---|
| Name | file stem ("alps-16bit"); untitled (no path) |
| Pixel size | `DEFAULT_PIXEL_M = 8.0` m (the size the docs and benches use), unless a sidecar gives the world |
| World rect | `size_px * pixel size`, aspect of the image kept, each edge clamped to 1,024 .. 65,536 m; mesh: 8,192 m square |
| Import Low / High (16-bit, 8-bit, SVG, mesh) | Low 0 m; High = 10 % of the longer world edge, rounded to 50 m, clamped 200 .. 4,000 m (the template's 800 m on 8 km) |
| Float files (EXR, float TIFF, r32) | Levels = "Values are metres"; Low/High = file min/max |
| World height range | exactly [Low, High], so Palette Map's World range uses the whole ramp |
| Deband | Auto (the node turns it on for 8-bit files and shows the notice) |
| Fit, Edge, Filter | spec defaults (Stretch to world, Cut, Bicubic) |
| Viewed target | the height Output (pairs with the colour Output by the layers rules) |

### A.5 "Import settings" in the inspector

A section at the top of the Node tab for every `import.import` node (above the generated
parameter groups). Right after an import it has a 2 px accent outline and the line "Check the size
and height of the terrain." until the user changes a field or selects another node.

```
+- Inspector -------------------------------------------------+
| Import  (Import)                                    [Presets]|
|                                                             |
| IMPORT SETTINGS                                             |
| +---------------------------------------------------------+ |
| | Check the size and height of the terrain.               | |
| | alps-16bit.png  -  2048 x 2048 px, 16-bit PNG           | |
| | Pixel size     [    8.0 ] m                             | |
| | Width          [ 16384  ] m    Depth   [ 16384 ] m      | |
| | Low            [      0 ] m    High    [  1600 ] m      | |
| | The world height range follows Low and High.            | |
| | (i) This image has 8 bits: 256 height levels give       | |  only for 8-bit files
| |     terraces on gentle slopes. Deband is on.            | |
| +---------------------------------------------------------+ |
|                                                             |
| REFINE                                                      |
| [ Blur ] [ Surface Style ] [ Hydraulic Erosion ]            |
| [ Thermal Erosion ] [ (check) Palette Map ]                 |
|                                                             |
| FILE / HEIGHT / PLACEMENT / IMAGE ... (generated groups)    |
+-------------------------------------------------------------+
```

- Width, Depth, Pixel size edit the **document world** (`Edit::SetWorld`); Pixel size sets Width
  and Depth to `size_px * value`. Low and High edit the Import parameters; in a starter document
  the same transaction also sets the world height range to [Low, High] (one undo step, the
  caption says so). In a document the import was added to, the world is shared with other nodes:
  the caption reads "The world is shared with the other nodes." and Low/High do not touch it.
- The file line comes from `FileFacts`, read once per path on the IO thread and cached in the
  inspector (no read on the UI thread).
- The 8-bit line repeats the node's own warning (`EIGHT_BIT_NOTICE`) with an info icon (icon +
  text, never colour alone) and states the Deband value.
- Every field is a labelled widget (AccessKit name "World width", "Import low height", ...),
  24 x 24 or larger, in the Tab order; both themes use tokens only.

### A.6 After the import: the view

The controller queues public actions only (no viewport internals):

1. `graph.view_node` on the height Output (the layers pairing adds its colour).
2. `view.layer_color` and `view.layer_shape` only when the View menu check state (`menus::checked`, made `pub`; additive) says they are
   off (they are on by default).
3. `view.frame` addressed to the viewport (the existing Frame action, isometric camera kept).

If the layers feature is not merged, step 2 is skipped (`ViewLayer::from_action_id` returns
none) and the view shows the height with the neutral albedo; nothing else changes.

### A.7 Probe `/panels/import`

`{"dialog": bool, "asking": bool, "last": {"path", "into", "outcome": "new"|"added"|"cancelled"|"failed", "node": id, "message"}, "facts": {"size_px", "bits", "kind"}, "highlight": bool}`

## B. Refine (adjust the surface)

### B.1 The set

Chips on the Import node's inspector (section "Refine", A.5) and buttons in lesson 2. Each chip
uses the **approved node label**; its hover text says why. No new node names.

| Rank | Chip (node) | Type id | Defaults set by the chip | Hover text |
|---|---|---|---|---|
| 1 | Blur | `basic.blur` | radius = 1.5 x pixel size (min 10 m) | "Smooths noise and small steps in the file." |
| 2 | Surface Style | `surface.surface_style` | style Weathered, scale 40 m, age 0.3 | "Adds rock detail: layers, joints and wear." |
| 3 | Hydraulic Erosion | `erosion.hydraulic_erosion` | iterations 30, seed 6 (the template's) | "Cuts valleys and leaves fans where water runs." |
| 4 | Thermal Erosion | `erosion.thermal_erosion` | iterations 40 (the template's) | "Lets loose rock slide until slopes are stable." |
| colour | Palette Map | `color.palette_map` | mode Natural, range World | "Colours the terrain from height, slope and water flow." |

Chips show only the nodes that are installed (`Registry::spec`); a missing pack hides its chip.

### B.2 Default chain order and why

```
 Import -> Blur -> Surface Style -> Hydraulic Erosion -> Thermal Erosion -> [height Output]
                                          | flow                     |
                                          v                          v value
                                     Palette Map  <------------------+ -> [colour Output]
```

1. **Blur first**: it removes file noise and quantisation steps before anything amplifies them
   (erosion follows every small step and turns noise into fake gullies).
2. **Surface Style before erosion**: rock layers and joints give the water lines to follow;
   erosion then cuts through them and softens them, which looks weathered. Detail added after
   erosion would sit on top of the river beds.
3. **Hydraulic before Thermal**: the template order. Water cuts steep banks; thermal settling
   then brings them to a stable slope.
4. **Palette Map is a branch, not a link**: its Value comes from the last height of the chain,
   its Flow from Hydraulic Erosion's `flow` when there is one (sediment colours), its Color goes
   to the colour Output.

### B.3 Insert rules (pure planner)

`terrane_app_core::refine::plan(graph, registry, import: NodeId, kind: RefineKind, ctx:
RefineCtx) -> Result<Transaction, String>` (`RefineCtx { pixel_m: Option<f64> }`), unit-tested
without a frame.

- **Height chain**: start at the Import node's `height`; follow the single wire into a node's
  primary input whose primary output is a height, while that node is not tagged `output`. The
  chain ends before a fork (two or more such consumers) or an Output.
- **Rank of a chain node**: its kind's rank (B.1); a node that is not a Refine kind takes the rank
  of the node before it, so user nodes keep their place.
- **Insert after** the last chain node with rank <= the new kind's rank. Every wire that left
  that node's `height` towards the next chain node, a height Output or a colour node's `value`
  input now leaves the new node instead; other wires stay. Inserting several kinds in any order
  therefore always gives the order of B.2, before the Output.
- **Hydraulic Erosion** also wires `flow` -> Palette Map `flow` when a Palette Map fed by this
  chain has a free Flow input. **Palette Map** takes Value from the chain's last node and Flow
  from a Hydraulic Erosion in the chain; its Color goes to the first colour Output with a free
  `color` input, else to a new Output (port color, name `colour`, depth u8).
- **No height Output** behind the chain: the transaction adds one (name `height`).
- **Already there** (a node of that kind in this chain or, for Palette Map, fed by it): the chip
  shows a check icon and the value "Added"; clicking it selects that node (no edit). Add a second
  one through the library as usual.
- **Layout**: the new node goes at the position of the node it follows + 304 x (the template
  spacing); every node to the right of it in the chain and its Outputs move right by 304
  (`Edit::MoveNodes` in the same transaction). If the Import node is in a frame titled "Import",
  the node joins a frame "Refine" (created when absent). The template frames come from
  `graph.frames` (the same setting the template uses).
- **One undo step**, label "Add <node label>" (the quick-add wording). The Import node stays
  selected so several chips can be clicked in a row; the new card flashes in the graph (no flash
  with Reduce motion).

### B.4 Probe

The inspector probe gets `"refine": [{"kind": "blur", "label": "Blur", "added": bool,
"node": id|null}, ...]` while an Import node is shown.

## C. Guided tutorial

### C.1 Decisions

| Question | Decision |
|---|---|
| Modal or not | **Non-modal card**. The user does every action in the real UI; the card never takes input from the rest of the window. |
| Coach marks | They **become part of lesson 1** (steps "Find a node", "Your graph", "Build" keep their idea, with new ASD-STE100 text). The three-card overlay is replaced by **one first-run offer card**. The probe key `/panels/welcome/coach` stays (0 while the offer shows, null after), so the eight scripts that wait for null keep working; `open_fixture.jsonl` and `keyboard_only.jsonl`, which step through marks 1 and 2, are updated. `coach_marks_done == true` counts as "offer seen". |
| Lesson format | **JSON** (`assets/tutorials/*.json`): `serde_json` is already a dependency; `toml` would be a new crate and a THIRD-PARTY entry. |
| Targets | The **UI-script target syntax** (`label`, `role`, `pane`, `node`, `port`) plus `node_type` (the first node of that type). One syntax for scripts and lessons. |
| Conditions | A closed set of kinds (C.4), checked each frame from a cheap facts snapshot. |
| Esc | Closes the card **when the card has keyboard focus**. Elsewhere Esc keeps its meaning (Deselect, close a pop-up), so a lesson never ends by accident. |
| Auto-advance | When a step's condition becomes true the card shows "Done" with a check icon and moves on after 1 s. If the card has keyboard focus, it waits for Enter (Next) instead, so a keyboard or screen-reader user is never moved under the focus. |

### C.2 Where it lives

```
 assets/tutorials/first-terrain.json, import-and-refine.json, color-and-render.json
          | load + validate (C.6) at start, once
          v
 terrane_app_core::tutorial        pure: Lesson, Step, Condition, Target, Engine, Progress
          ^  facts snapshot (C.4)          (no egui; unit-tested)
          |
 terrane-panel-sidebar             UI: tutorial_card.rs (card + spotlight + arrow),
   overlays.rs hosts it            tutorials_window.rs (Help > Tutorials), offer card,
   TutorialInbox (panel "tutorial") Welcome "Take the tutorial" card
```

The sidebar crate already hosts the Welcome sheet and coach marks over every layout, so the card
is drawn there too. `help.tutorials` and `help.start_lesson` route to panel id `tutorial` (an
inbox panel like `WelcomeInbox`).

### C.3 Engine

```rust
pub struct Lesson { pub id: String, pub version: u32, pub title: String, pub minutes: u32,
                    pub summary: Vec<String>, pub steps: Vec<Step> }
pub struct Step { pub id: String, pub title: String, pub body: Vec<String>,   // one sentence each
                  pub target: Option<Target>, pub done_when: Condition,       // Manual = Next button
                  pub skip_if: Option<Condition>, pub checkpoint: bool,
                  pub button: Option<StepButton> }                            // e.g. "Use the sample image"
pub enum Event { Next, Back, Skip, Close, Facts(Facts) }
pub struct Engine { lesson: usize, step: usize, baseline: Baseline, met_at: Option<f64> }
impl Engine { pub fn on(&mut self, e: Event, now: f64) -> Vec<Effect>; }       // Effect: SaveProgress, Announce(text), Finish
```

- **Entering a step** records a `Baseline` from the facts (node counts by type, watched parameter
  values, camera azimuth/elevation/distance, layer states, world, build count, action-log
  position). Conditions compare against it, so "change a parameter" needs a change made in
  this step, not before.
- `skip_if` true on entry: the step is passed at once (lesson 3 does not reopen a template when
  the document already has a Palette Map).
- **Back** goes to the previous step and takes a new baseline (the user can redo it). **Skip
  step** passes the step without its condition. **Close** keeps the progress.
- **Progress** in `prefs.extra["tutorial"]`:
  `{"lessons": {"first-terrain": {"version": 1, "step": "orbit", "done": false}}, "offer_seen": true}`.
  Steps are stored by `id`, so a text change does not lose the place; a removed id restarts the
  lesson.
- **Resume**: the engine walks back from the saved step to the nearest step with
  `checkpoint: true` whose later steps' needs hold (for example "a document with a Mountain
  Range graph is open": the checkpoint's `done_when` is true now). If none holds, the lesson
  starts at its first step. One lesson runs at a time; starting another asks nothing and keeps
  the first one's progress.

### C.4 Facts and condition kinds

`Facts` is built each frame by the card from `AppState` (doc, selection, history, preview target,
world), the `ScriptProbes` values (`viewport`, `build`, `import`, `inspector`, `welcome`), the
viewport's `ViewState` and the HitRegistry of the last frame. It costs a few hash-map lookups; the
node scan runs only when `doc.revision()` changed.

One small additive change in app-core: `AppState::action_log`, a ring of the last 64 dispatched
actions `(frame, id, OutcomeKind)`, written in `run_queue`. Conditions on actions read it.

| Kind (JSON `"kind"`) | Fields | True when |
|---|---|---|
| `manual` | | the user presses Next |
| `document_opened` | `template?` | a different document became the open one since the baseline (and the Welcome probe `opened` names the template, when given) |
| `node_added` | `type` | more nodes of `type` than at the baseline |
| `node_exists` | `type` | a node of `type` exists |
| `document_saved` | | the document is in a file and has no unsaved changes (lesson 2's save step: Save with a path logs `file.save`, the browser logs `file.save_to`) |
| `node_missing` | `type` | no node of `type` exists (a `skip_if` for steps of one path only: lesson 2 skips Import settings for a generated terrain) |
| `node_selected` | `type?` | the primary selection is a node (of `type`) |
| `param_changed` | `type`, `param` | a node of `type` has a value of `param` other than at the baseline |
| `world_changed` | | the world rect or height range differs from the baseline |
| `node_viewed` | `type?` | the preview target's node differs from the baseline (and is of `type`) |
| `camera_moved` | `how`: `orbit` or `zoom` | orbit: azimuth or elevation moved >= 10 degrees; zoom: distance or ortho height changed by >= 20 % (`ORBIT_MIN_DEG`, `ZOOM_MIN_RATIO`) |
| `layer_is` | `layer`, `on` | `menus::checked(state, "view.layer_<layer>") == Some(on)` |
| `layer_toggled` | `layer` | that check value differs from the baseline |
| `display_mode_is` | `mode` | `/panels/viewport/mode` equals the label |
| `tab_is` | `pane`, `tab` | `state_json` tab of that pane equals `tab` |
| `action_ran` | `id`, `ok?` | `action_log` has `id` after the baseline (with outcome Done or Started when `ok`) |
| `build_finished` | | `/panels/build/build/state` is `finished` with no error, for a build started after the baseline |
| `ui_shown` | `target` | the target resolves in the HitRegistry (a sheet or window opened) |
| `all` / `any` | `of: [..]` | all / any of the inner conditions |

Unknown kinds or fields fail validation at load (C.6); the app never meets an unknown kind at run
time.

### C.5 The card, spotlight and arrow

```
 +- Viewport --------------------------------------------------------------------+
 | [Viewing: Output] [Lit] [Layers] [Orthographic]                               |
 |                           ^^^^^^^^  <- 2 px accent outline (+ 2 slow pulses)  |
 |                              \                                                |
 |                               \  arrow (2 px, accent, head 8 px)              |
 |                                \                                              |
 |                       +- Tutorial - First terrain ----------------- [x] -+    |
 |                       | Step 4 of 11                    ======-------    |    |
 |                       | Turn the color off and on                        |    |
 |                       | Click Layers in the view header.                 |    |
 |                       | Click Color to turn the color off.               |    |
 |                       | Click Color again to turn it on.                 |    |
 |                       | Look for: Layers, in the view header.            |    |
 |                       | (o) Waiting for you                               |    |
 |                       | [Back]                        [Skip step]        |    |
 |                       +--------------------------------------------------+    |
 +-------------------------------------------------------------------------------+
```

- **Placement**: a floating card (320 x auto, max 260 tall; radius 6; the floating-panel shadow
  of the theme) docked in the bottom-right corner of the viewport pane; when the target is under
  it, it moves to the bottom-left corner, then to the top-right. It never covers its own target.
  It never covers a sheet: while a sheet is open (template "Discard changes?", Import ask sheet)
  the card hides its arrow and stays below the sheet layer.
- **Spotlight**: a 2 px accent outline 3 px outside the target rect, plus the arrow from the
  card's nearest edge to the outline. No dimming of the window (nothing is blocked, the HIG
  "no glass, no blur" rule holds). The body always names the target in words ("Look for: ..."),
  so colour is never the only signal. Pulse: two 600 ms fades at step entry; with Reduce motion
  the outline is static and the card does not slide.
- **Target not found** (for example the inspector is hidden): no outline and no arrow; the line
  "Look for:" adds where it is ("in the inspector; show it with Ctrl+Alt+I"); the probe says
  `target_found: false`.
- **States** of the footer: waiting (`(o) Waiting for you` + Skip step), done (check icon +
  "Done", then auto-advance, C.1), manual step (Next as the default button), last step (Finish).
  Back is disabled on step 1. Step buttons from the lesson (`"button"`) sit above the footer.
- **Keyboard**: the card is a pane in the F6 / Shift+F6 cycle (`pane: "tutorial"`). In the card,
  Tab moves between its buttons, Enter presses the focused one, Esc closes the card. Every
  button is at least 24 x 24 with a visible focus ring.
- **Screen readers**: the card is an AccessKit group named "Tutorial: <lesson>, step n of m";
  a step change sets a polite live region with "<step title>. <body>". Focus is never moved by
  the engine. The progress bar has a text twin ("Step 4 of 11").
- **Themes**: tokens only (`card`, `accent`, `text`, `text_secondary`, `border`); checked in both
  themes by the scripts.

### C.6 Entry points

**Help > Tutorials...** (`help.tutorials`, Help menu after Keyboard shortcuts) opens a floating
window (shell `DialogWindow` style, non-blocking):

```
+- Tutorials ---------------------------------------------------------+
|  First terrain                          About 7 min   (check) Done  |
|  Open a template, look around, change it, build it.  [Start again]  |
|  -----------------------------------------------------------------  |
|  Import a heightmap and refine it       About 9 min   Step 3 of 12  |
|  Make a terrain from your own height image.             [Resume]    |
|  -----------------------------------------------------------------  |
|  Color and render                       About 7 min   Not started   |
|  Change the colors and make a picture.                  [Start]     |
+---------------------------------------------------------------------+
```

Status is text plus icon (check for Done), never colour only. Rows are keyboard-navigable
(Up/Down, Enter = the row's button).

**Welcome sheet**: a card under "Recent files" in the left column:

```
| RECENT FILES              | TEMPLATES                       |
| ...                       | [grid]                          |
| +-----------------------+ |                                 |
| | Take the tutorial     | |                                 |
| | Three short lessons,  | |                                 |
| | about 25 min.         | |                                 |
| |              [Start]  | |                                 |
| +-----------------------+ |                                 |
```

"Start" closes the Welcome sheet and starts the first lesson that is not done (resume if
started). The sheet's default button stays "New terrain".

**First run**: when the Welcome sheet closes by the user for the first time (where the coach marks
started), one offer card appears in the bottom-right corner:

```
+- New to Terrane? ------------------------------------+
| A short tutorial shows the main steps.               |
| It takes about 7 minutes.                            |
|                          [Not now]  [Start tutorial] |
+------------------------------------------------------+
```

Not now, Esc or any choice sets `offer_seen`. Help > Tutorials stays available.

### C.7 Lessons (v1)

Body text is ASD-STE100 style: imperative, one instruction per sentence, at most 20 words a
sentence, approved-style plain words, no idioms. Lesson ids are file names. "T:" is the target,
"W:" the completion condition. Template names, node labels and control labels are the approved
ones.

**Lesson 1 "First terrain"** (`first-terrain.json`, about 7 min, 11 steps)

| # | id | Title | Body | T: | W: |
|---|---|---|---|---|---|
| 1 | open-template | Open a template | Click Templates in the sidebar. Double-click Mountain Range. | Templates (tab) | `document_opened {template: "Mountain Range"}`, checkpoint |
| 2 | orbit | Turn the view | Put the pointer on the 3D view. Drag to turn the terrain. You can also press a number key from 1 to 9 on the view. | pane viewport | `camera_moved orbit` |
| 3 | zoom | Move nearer | Turn the mouse wheel on the view. Press F to see all of the terrain again. | pane viewport | `camera_moved zoom` |
| 4 | layers | Turn the color off and on | Click Layers in the view header. Click Color to turn the color off. Click Color again to turn it on. | Layers (button) | `all [layer_toggled color, layer_is {color, on: true}]` |
| 5 | graph | Your graph | The graph shows the nodes and their wires. Each node changes the terrain. Click the Landform node. | node_type `landform.landform` | `node_selected {type: landform.landform}` |
| 6 | parameter | Change a value | The inspector shows the values of the selected node. Drag the Height slider. Look at the 3D view. | label Height, pane inspector | `param_changed {landform.landform, height}` |
| 7 | view-node | View one node | Double-click the Landform node. The 3D view shows this node only. Double-click the Output node to see all of the terrain again. | node_type `landform.landform` | `all [node_viewed {landform.landform}, node_viewed {basic.output}]` (in order, engine sub-state) |
| 8 | find-node | Find a node | Click Nodes in the sidebar. Type "blur" in the search field. Press Enter to add the node after the selected node. | Nodes (tab) | `node_added basic.blur` |
| 9 | undo | Undo a change | Press Ctrl+Z to remove the node again. | none | `action_ran edit.undo` |
| 10 | build | Build the terrain | The preview is fast and coarse. Build writes the full files. Click Build in the toolbar. | Build (button, toolbar) | `build_finished` |
| 11 | files | Find your files | Open Build in the menu bar. Click Open output folder. Click Finish to end the lesson. | none | `manual` (button Finish) |

Steps 5, 8 and 10 carry the three coach-mark ideas. (Step 11 is manual so a headless run with no
file manager can finish; `build.open_folder` is not required.)

**Lesson 2 "Import a heightmap and refine it"** (`import-and-refine.json`, about 9 min, 12 steps)

| # | id | Title | Body | T: | W: |
|---|---|---|---|---|---|
| 1 | import | Import a height image | Open File in the menu bar. Click Import heightmap. Select your height image and click Import. If you have no image, click Use the sample image. | none; step button **Use the sample image** -> `file.import_path {path: <assets>/templates/imported-heightmap.files/heightmap.png, into: "new"}` | `node_added import.import`, checkpoint |
| 2 | look | Look at your terrain | The 3D view shows the image as a terrain with color. Drag on the view to turn it. | pane viewport | `camera_moved orbit` |
| 3 | size | Set the size | The Import settings show the size of the terrain. Type a new value in Pixel size. Press Enter. Width and Depth change together, so the terrain keeps its shape. | label Pixel size (Import settings) | `world_changed` |
| 4 | height | Set the height | Type a new value in High. Press Enter. The 3D view becomes higher or lower. | label High (Import settings) | `param_changed {import.import, high}` |
| 5 | blur | Smooth the surface | Click Blur in the Refine section. Blur removes noise and small steps from the image. | Blur (button, Refine) | `node_added basic.blur` |
| 6 | water | Add water erosion | Click Hydraulic Erosion in the Refine section. The 3D view shows valleys where water runs. | Hydraulic Erosion (button) | `node_added erosion.hydraulic_erosion` |
| 7 | rock | Add rock detail | Click Surface Style in the Refine section. Terrane puts it before the erosion, so the water cuts through the rock. | Surface Style (button) | `node_added surface.surface_style` |
| 8 | style | Choose a rock style | Click the Surface Style node in the graph. Select a different Style in the inspector. | node_type `surface.surface_style` | `param_changed {surface.surface_style, style}` |
| 9 | colour | Change the colors | Select the Import node again. Click Palette Map in the Refine section. Change the Snow Line value. | Palette Map (button) | `param_changed {color.palette_map, snow_line}` |
| 10 | view-3d | Look at the colored terrain | Click Layers in the view header. Make sure that Shape, Color and Light are on. Turn the view. | Layers (button) | `all [layer_is {shape,on}, layer_is {color,on}, layer_is {light,on}, camera_moved orbit]` |
| 11 | build | Build the terrain | Click Build in the toolbar. Wait until the build is complete. | Build (button) | `build_finished` |
| 12 | save | Save your work | Press Ctrl+S. If the Save window opens, type a name for the file. Press Enter to save. | none | `document_saved` |

Review fixes: steps 5 to 7 have `skip_if node_exists` of their node, so a user who clicks the chips ahead of the card is not stuck; the lesson is `version` 2.

Note on the request's order ("add Smooth, Hydraulic Erosion, Surface Style, Palette Map"):
Smooth is the approved node **Blur**; the starter document already has its Palette Map (the user
asked for colour at once), so step 9 shows that its chip says "Added" and selects it.

**Lesson 3 "Color and render"** (`color-and-render.json`, about 7 min, 10 steps)

| # | id | Title | Body | T: | W: |
|---|---|---|---|---|---|
| 1 | open | Open a terrain with color | Click Templates in the sidebar. Double-click Mountain Range. | Templates (tab) | `node_exists color.palette_map`; `skip_if` the same; checkpoint |
| 2 | select | Select the color node | Click the Palette Map node in the graph. | node_type `color.palette_map` | `node_selected color.palette_map` |
| 3 | palette | Choose a palette | Click the Palette field in the inspector. Select a palette from the list. | label Palette, pane inspector | `param_changed {color.palette_map, palette}` |
| 4 | mode | Look at the heights | Click the View tab in the inspector. Set Display mode to Topographic. | Display mode | `display_mode_is Topographic` |
| 5 | lit | Go back to color | Set Display mode to Lit. | Display mode | `display_mode_is Lit` |
| 6 | light | Turn the light off | Click Layers in the view header. Click Light. The terrain shows its flat colors. Click Light again. | Layers (button) | `all [layer_toggled light, layer_is {light, on: true}]` |
| 7 | camera-add | Add a camera | Open Terrain in the menu bar. Click Render. Click Add Camera View. | Render... (menu item) | `node_added render.camera_view` |
| 8 | camera-view | Aim the camera | Turn the 3D view to a good angle. In the inspector, set Camera From to 3D View. | label Camera From | `param_changed {render.camera_view, camera_from}` |
| 9 | render | Make a picture | Open Terrain in the menu bar. Click Render. Click Render in the sheet. | Render (button, pane render) | `action_ran {graph.run_action, ok}` |
| 10 | finish | Well done | You can find more lessons in Help, Tutorials. Click Finish. | none | `manual` |

Lesson 3 step 7 needs one small helper: the Render sheet's empty state gets the button **Add
Camera View**, which inserts a Camera View wired to the viewed height and its paired colour
(`view_pair::pair_for` when present, else the height Output's source and the first colour
Output's source), Camera From = 3D View, one undo step "Add Camera View". Without it a beginner
must wire two inputs by hand.

### C.8 Validation at load

`tutorial::validate(&Lesson, &Registry, &Catalog) -> Vec<String>` runs when the lessons load (a
lesson with errors is listed as "Not available" with a log line, never half-run) and in a unit
test over every file in `assets/tutorials/`:

- unique lesson id = file stem; `version >= 1`; 6..=12 steps; `minutes` 5..=10; unique step ids;
  at least one checkpoint, and step 1 is one;
- title <= 6 words, sentence case; every body sentence ends with a period and has <= 20 words;
  1..=4 sentences;
- every condition kind and field known (serde `deny_unknown_fields` on a tagged enum);
- every `type` is in the registry; every `param` is a parameter id of that type's spec; every
  `action_ran.id` is in `ACTIONS`; every `template` is an approved template name; every `layer`
  is a `ViewLayer`; every `mode` is a `DisplayMode` label;
- every target parses as a script target or `node_type`; `label` targets are checked against
  the label constants the panels export where one exists (`LAYERS_CHIP`, `welcome::TITLE`, ...).
  That a target really resolves in the running app is proved by the kittest and the UI scripts
  (`target_found` asserted at every step, D.3).

## D. Names, probes, tests

### D.1 Names to add to `docs/names.md` as *proposed* (one row each, package G1/G2, M4)

| Where | Names |
|---|---|
| File menu item (relabel of `file.import`) | Import heightmap... (shortcut Ctrl+Shift+I) |
| Import file browser | Import heightmap (title), Import (button); filters Height images, Meshes |
| Import sheet | Import heightmap (title); New document, Add to this document (buttons) |
| Inspector, Import node | Import settings (section), Pixel size (field); captions "Check the size and height of the terrain.", "The world height range follows Low and High.", "The world is shared with the other nodes." |
| Inspector, Import node | Refine (section); chip value Added |
| Render sheet | Add Camera View (button) |
| Help menu item | Tutorials... (`help.tutorials`) |
| Tutorials window | Tutorials (title); Start, Resume, Start again (buttons); Not started, Step n of m, Done (status); About n min |
| Tutorial card | Tutorial (group), Back, Next, Skip step, Finish, Close tutorial (icon button); Waiting for you; Look for:; Use the sample image (lesson 2 button) |
| Lesson titles | First terrain; Import a heightmap and refine it; Color and render |
| Welcome sheet | Take the tutorial (card), Start (its button) |
| First-run offer | New to Terrane? (title); Start tutorial, Not now (buttons) |
| Action ids | `file.import_path`, `help.tutorials`, `help.start_lesson`, `tutorial.next`, `tutorial.back`, `tutorial.skip`, `tutorial.close`, `inspector.refine` |
| Files and prefs | `assets/tutorials/<lesson id>.json`; prefs keys `tutorial`, `import_dir` |

Step titles and body text are not names (they are lesson data); they are reviewed with the
lesson files.

### D.2 Probes for UI scripts

- `/panels/import` (A.7) and `/panels/inspector/refine` (B.4).
- `/panels/tutorial`: `{"open": bool, "window": bool, "offer": bool, "lesson": id|null,
  "step": n (1-based)|null, "step_id", "of": m, "title", "waiting": bool, "met": bool,
  "target_found": bool|null, "card_focus": bool, "progress": {lesson id: {"step", "done"}},
  "available": [lesson ids], "errors": [strings]}`.
- `/panels/welcome/coach`: 0 while the first-run offer shows, null after (kept for old scripts).
- `/history/undo_label` already shows "Add Blur", "Import <name>".

### D.3 Tests

Unit tests (headless):

| Crate / module | Tests |
|---|---|
| `terrane-pack-import` `probe_file` | facts of 8-bit and 16-bit PNG, float TIFF range, r16 with sidecar, mesh, broken file = error |
| app-core `import` | starter graph shape (5 nodes, 4 wires, frames), defaults table of A.4 (pixel size, clamp, High rule, float files, world height = [Low, High]); add-mode wiring: free height Output reused, else a new Output; one transaction; undo restores the graph bit-equal |
| app-core `refine` | each kind on a starter doc; all 24 insert orders of the four height kinds give the B.2 chain; user node in the chain keeps its place; fork stops the chain; Palette Map flow wiring both ways; "already there" returns no edit; layout shift; label "Add <label>" |
| app-core `tutorial` | every lesson file validates; bad files fail with a clear message (unknown kind, unknown param, sentence of 21 words, duplicate id); engine transitions (Next, Back with new baseline, Skip, Close keeps progress, finish marks done, `skip_if`, resume to the checkpoint, unknown saved step restarts); each condition kind against hand-made facts, including "a change before the step does not count" |
| app-core `keymap` | `Ctrl+Shift+I` -> `file.import`, no chord twice (existing test) |
| sidebar `drop` | svg, gltf, glb classified; drop on an empty document = starter document |

Kittests (`target-app`):

- `inspector`: Import settings and Refine chips render in both themes, labels in the AccessKit
  tree, chips >= 24 x 24, Tab reaches every chip, chip click = one undo step.
- `sidebar` tutorial card: for each lesson, put the facts of each step's start state (a fixture
  document and selection) and check that the step's target resolves (`target_found`), the card
  does not cover it, Esc closes only with card focus, F6 reaches the card, Reduce motion gives a
  static outline, both themes.
- Welcome sheet: "Take the tutorial" and "Import heightmap" registered and reachable by Tab.

UI scripts (`tests/ui/`, real app, dark and light, every edit undone or the document discarded):

| Script | What it drives |
|---|---|
| `import_heightmap.jsonl` | Ctrl+Shift+I opens the browser (assert sheet "Import heightmap"), Escape cancels (no change); `file.import_path {sample, into: "ask"}` on an empty doc -> starter doc, no sheet; assert 5 nodes, Import selected, `/panels/import/last/outcome == "new"`, Color layer on, viewport pair has colour; screenshot coloured 3D; edit Pixel size (one undo step); click Blur, Hydraulic Erosion, Surface Style, Thermal Erosion chips (assert chain order through `/doc` types and edges, undo labels); Ctrl+Z four times = starter graph again; open Mountain Range, `file.import_path {sample, into: "ask"}` -> sheet, click "Add to this document" -> Import node + new height Output, viewed; Ctrl+Z restores; Welcome "Import heightmap" button opens the browser |
| `tutorial_lesson1.jsonl` | from fresh prefs: Welcome -> offer card -> Start tutorial; at every step assert `/panels/tutorial/step`, `target_found` true, then do the action through the real UI (click thumbnail, drag on viewport, scroll, click Layers / Color, click node card, drag Height slider, double-click cards, Nodes tab + type + Enter, Ctrl+Z, Build, Finish); assert lesson 1 `done` in the progress; screenshots of steps 1, 4, 10 in both themes |
| `tutorial_lesson2.jsonl` | Help > Tutorials window, Start lesson 2; Use the sample image; drag; type Width and High; click the four chips (Blur, Hydraulic Erosion, Surface Style) and the Palette Map chip; change Style and Snow Line; Layers check; Build; Ctrl+S + file browser name + Save into `${out}`; done |
| `tutorial_lesson3.jsonl` | start lesson 3 with Mountain Range open (step 1 skipped by `skip_if`); select Palette Map; palette browser pick; View tab display modes; Light toggle; Render sheet -> Add Camera View; Camera From 3D View; Render; assert the toast names a file in `${out}`; Finish; also resume: close the card at step 4, reopen from Help > Tutorials -> Resume lands on step 4 |

Updated scripts: `open_fixture.jsonl`, `keyboard_only.jsonl` (one offer card instead of three
coach marks), `_harness/fresh_prefs.jsonl` (comment), and the Welcome assertion in
`open_fixture.jsonl` (Take the tutorial). `xtask/src/package/stage.rs` adds `assets/tutorials` to
`ASSET_DIRS`.

## E. Work split

The two agents can run in parallel. Shared files are marked; whoever edits one first runs
`git status --porcelain -- <file>` and keeps the change small. At the time of writing, these
shared files have **uncommitted changes of the viewport layers workflow**: `action.rs`,
`dispatch.rs`, `keymap.rs`, `menus.rs`, `docs/names.md`. Wait for its commit before editing them.

**Import agent** (A and B):

- new: `crates/terrane-app-core/src/import.rs` (starter, add-mode plan), `crates/terrane-app-core/src/refine.rs`
  (planner); `lib.rs` module lines for both (lead approval: module list)
- `crates/packs/terrane-pack-import/src/lib.rs`, `import.rs` (pub `probe_file`, `FileFacts`,
  `IMAGE_EXTENSIONS`, `MESH_EXTENSIONS`; additive)
- shared: `crates/terrane-app-core/src/action.rs` (label/help of `file.import`, new `ImportPath`),
  `dispatch.rs` (owner panel `import`), `keymap.rs` (`Ctrl+Shift+I`), `file_browser.rs`
  (title and confirm label setters, if missing)
- new: `crates/panels/terrane-panel-sidebar/src/import_flow.rs` (panel `import`: dialog, ask
  sheet, facts job, document swap, view actions, probe); `sidebar/src/lib.rs` module line;
  `sidebar/src/drop.rs` (shared extensions, starter on empty document, wiring); `welcome.rs`
  (button branch)
- `crates/panels/terrane-panel-inspector/src/import_settings.rs` (new: Import settings + Refine
  chips), `node_tab.rs` (call it for `import.import`), `inspector/src/lib.rs` module line, probe
- `crates/terrane-app/src/panels.rs` (register the `import` panel)
- tests: unit tests in the files above; `tests/ui/import_heightmap.jsonl`; kittest in
  `crates/panels/terrane-panel-inspector/tests/`
- docs: `docs/names.md` rows (D.1, Import part), `docs/nodes/import.md` (section "Import
  heightmap command"), handoff note

**Tutorial agent** (C):

- new: `crates/terrane-app-core/src/tutorial/{mod,lesson,condition,engine,progress}.rs`;
  `lib.rs` module line (lead approval)
- shared: `crates/terrane-app-core/src/state/mod.rs` (`action_log`), `dispatch.rs`
  (`run_queue` writes it; owner panel `tutorial` for `help.tutorials`, `help.start_lesson`,
  `tutorial.*`), `action.rs` (new ids), `menus.rs` (Help > Tutorials...)
- new: `crates/panels/terrane-panel-sidebar/src/tutorial_card.rs`, `tutorials_window.rs`;
  changed: `overlays.rs` (host card, window, offer; probe), `welcome.rs` (Take the tutorial
  card), `statusbar.rs` (`TutorialInbox` next to `WelcomeInbox`), `coach.rs` (replaced by the offer
  card; delete what is unused), `sidebar/src/lib.rs`
- `crates/panels/terrane-panel-shell/src/render_sheet.rs` (Add Camera View in the empty state)
- `crates/terrane-app/src/panels.rs` (register `TutorialInbox`)
- data: `assets/tutorials/first-terrain.json`, `import-and-refine.json`, `color-and-render.json`
- `xtask/src/package/stage.rs` (`assets/tutorials` in `ASSET_DIRS`)
- tests: unit tests in `tutorial/`; kittests in `crates/panels/terrane-panel-sidebar/tests/`;
  `tests/ui/tutorial_lesson1.jsonl`, `tutorial_lesson2.jsonl`, `tutorial_lesson3.jsonl`; updates
  to `open_fixture.jsonl`, `keyboard_only.jsonl`, `_harness/fresh_prefs.jsonl`
- docs: `docs/names.md` rows (D.1, tutorial part), handoff note

Dependency: lesson 2 needs the Import agent's `file.import_path`, Import settings labels and
Refine chips. The Tutorial agent writes lessons 1 and 3 first and runs `tutorial_lesson2.jsonl`
after the Import agent has committed.

## F. Open points for the user

1. Approve the names of D.1 (they stay *proposed* until then).
2. "New document" makes a lean starter (Import, Palette Map, two Outputs) instead of the full
   Imported Heightmap template, so the user's own refine steps are visible. The template stays
   in the Welcome grid for the full ready-made chain.
3. The three coach marks are replaced by one tutorial offer card; their ideas move into lesson 1.
