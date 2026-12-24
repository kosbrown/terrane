# M4 guide: Import heightmap command and Refine chips

Design: `docs/dev/m4/guide-and-import-design.md`, parts A (Import heightmap command) and B
(Refine chips). Part C (the tutorial) is a separate package.

## 1. Status

Done. Commit "M4 guide: Import heightmap command and Refine chips" on `claude/m4-build`.

## 2. What was built

- `terrane-pack-import::probe` (new): `IMAGE_EXTENSIONS`, `MESH_EXTENSIONS`, `FileFacts`
  (`kind`, `size_px`, `bits`, `float_range_m`, `sidecar`), `probe_file(&Path) ->
  Result<FileFacts, String>`, `describe(&Path)`, `is_importable(&Path)`. Run it on an IO thread.
- `terrane-app-core::import` (new): `ImportInto { New, Add, Ask }`, `defaults(&FileFacts)`
  (the design's table: 8 m per pixel or the sidecar's, edges 1,024..65,536 m with the aspect
  kept, High = 10 % of the longer edge rounded to 50 m in 200..4,000 m, float files in metres),
  `starter(path, facts, reg) -> (Project, StarterIds)` (Import, height Output, Palette Map,
  colour Output, frames Import / Colour / Outputs; no colour branch when Palette Map is not
  registered), `add_plan(graph, world, path, facts) -> AddPlan` (one undo step "Import
  <file>"), `set_heights` (Low and High, plus the world height range when the document setting
  `import.world_follows` names the node), `set_pixel_size`, `pixel_size_of`, `FactsCache`
  (facts per path, read on the IO pool), `ImportHighlight` (the outline of Import settings).
- `terrane-app-core::refine` (new): `RefineKind` (Blur, Surface Style, Hydraulic Erosion,
  Thermal Erosion, Palette Map), `plan(graph, reg, import, kind, ctx, frames) -> RefinePlan`
  (`Insert { tx, node }` as one transaction "Add <label>", or `Existing(node)`), `chain`,
  `existing`. Chain order is fixed: Import, Blur, Surface Style, Hydraulic Erosion, Thermal
  Erosion; Palette Map is a side branch (Height from the chain end, Flow from Hydraulic
  Erosion's Flow output).
- Actions: `file.import` is now "Import heightmap..." (Ctrl+Shift+I); new hidden
  `file.import_path {path, into}` (`Action::ImportPath`). Both go to the panel `import`.
- `terrane-panel-sidebar::import_flow::ImportFlowPanel` (status-bar slot, draws nothing; all in
  `tick`): the file browser (title "Import heightmap", confirm "Import", filters Height images
  and Meshes, start folder = last import folder, prefs key `import_dir`), the read on the IO
  pool, the ask sheet (New document / Add to this document / Cancel), "Discard changes?", the
  result (select, Node tab, view the height Output, Shape and Color layers on, Frame, outline).
  The Welcome "Import heightmap" button and file drops use it.
- `terrane-panel-inspector::import_settings`: the "Import settings" section (file line, Pixel
  size, Width, Depth, Low, High, 8-bit notice) and the "Refine" chips, above the parameters of
  every `import.import` node. `FileBrowser::with_confirm(label)` (app-core) names the confirm
  button.

## 3. How to use it

Scripts: `{"action": "file.import_path", "args": {"path": "<file>", "into": "ask"}}`, then
`/panels/import/last/outcome` (`new`, `added`, `cancelled`, `failed`),
`/panels/inspector/import_settings/...` and `/panels/inspector/refine/<i>/added`. Chips are
clicked by label (role button, pane inspector). See `tests/ui/import_heightmap.jsonl`.

## 4. Deviations from the design

- A.4: the starter has 4 nodes and 3 wires (Import, Palette Map, two Outputs). The "Refine"
  frame is made by the first chip, not left empty in the starter.
- A.3: `probe_file` decodes the whole file (the existing readers), not only the header. It runs
  on the IO pool, so the UI does not wait; a 8k file takes about a second (estimate).
- B: no `inspector.refine` action; scripts click the chips (they are real buttons with labels).
- Drops: the old drop path (an Import node without wires) is gone; a dropped image or mesh goes
  through `file.import_path` (new document when it is the only file and the document is empty,
  else add). `.ply` is no longer offered (the Import node never read it).

## 5. Contract change requests

None. Node contract unchanged.

## 6. Edits outside the owned files

`terrane-app-core`: `action.rs`, `dispatch.rs`, `keymap.rs` (Ctrl+Shift+I), `menus.rs`
(`checked` public), `file_browser.rs` (`with_confirm`), `lib.rs`, `Cargo.toml` (depends on
`terrane-pack-import` for the probe and on `glam`). Sidebar `welcome.rs`, `drop.rs`, `lib.rs`.
Inspector `node_tab.rs` (calls the sections, follows the outline), `doc_props.rs` (`number`
is `pub(crate)`), `lib.rs`.

## 7. Known issues

- The file facts are read again for each new path; `FactsCache` keeps them per session only.
- Changing Pixel size changes the world of the whole document (the world is shared).

## 8. Test commands

```sh
tools/agent-env.sh M4-import headless -- cargo test -p terrane-pack-import --lib probe -- --test-threads=2
tools/agent-env.sh M4-import headless -- cargo test -p terrane-app-core --lib -- --test-threads=2
tools/agent-env.sh M4-import headless -- cargo test -p terrane-panel-sidebar --lib -- --test-threads=2
tools/agent-env.sh M4-import headless -- cargo test -p terrane-panel-inspector --test import_settings -- --test-threads=2
TERRANE_PACKAGE=M4-import tests/ui/_harness/run.sh --tier both tests/ui/import_heightmap.jsonl
```

All pass.
