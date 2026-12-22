# Handoff HL2: Per-node presets

Status: done. Review idea L2 (own design; no paper applies, no reference code read).

## What was built

### Preset files and library (`crates/terrane-app-core/src/presets.rs`, new)

- **File** `<name>.tpreset.json`: `format` ("terrane.preset"), `version` (1), `type_id`,
  `impl_version` (the node type's when saved), `name`, `params` (ids and values in the
  project file's `{"t": .., "v": ..}` form, keys in order). Written in one canonical form
  (serde pretty print, two-space indent, trailing newline), so read + write gives the same
  bytes (`the_file_round_trips_byte_for_byte`, and every bundled file is checked to be in that
  form). Files over 1 MiB, other formats and newer versions are refused with a sentence.
- `Preset::from_node(name, spec, stored)`: every parameter of the type except Paint ones (a
  Paint value names a resource of one document), stored value or default.
- `PresetLibrary`: built-in presets (bundled with `include_str!` from `assets/presets/<type id>/`,
  read-only) and user presets in `$XDG_DATA_HOME/terrane/presets/<type id>/` (else
  `$HOME/.local/share/terrane/presets/<type id>/`). `list(type_id)` (built-in first, then user
  presets by name; unreadable files and files of another type are skipped with a warning; at
  most 500 files per type), `save` (a name with the same file stem replaces that preset),
  `delete` (user presets only), `type_dir`. Names: trimmed, 1-64 characters, at least one
  letter or digit; file stem = lower-case letters and digits joined by `-`.
- `plan_apply(spec, node, stored, preset)` -> `ApplyPlan { tx, skipped, older }`: one
  `Transaction` labelled **"Apply preset"** with a `SetParam` for each value that differs (after
  the spec's `check`, so values are clamped like any edit). Ids the type no longer has, values
  the spec refuses and Paint values are skipped; ids the preset does not hold keep their value.
  `notice()` names the skipped ids, and says when the preset came from an older `impl_version`:
  "“Old hills” was saved by an older version of Noise: 1 parameter it no longer has was skipped
  (gain)." A preset of another type is refused.

### Menu (`crates/panels/terrane-panel-inspector/src/presets_menu.rs`, new)

- A **Presets** button (star icon) under the node header of the Node tab, for every node type
  with a spec. Its menu: heading *Built-in* with the type's bundled presets, heading *Saved*
  with the user's presets ("No presets yet" when there are none), then **Save as preset...**,
  **Delete preset...** (destructive colour; disabled without saved presets), **Show folder**.
- Picking a preset applies it (one undo step; `history.seal()` first so it never merges with a
  drag). Skipped parameters give a warning toast with the notice; "The parameters already
  match ..." when nothing changes.
- *Save as preset* opens a sheet (title, one sentence, "Name" field, Cancel / Save). The field
  takes focus; Enter saves; a name whose file exists shows "Replaces the saved preset ...";
  a refused name keeps the sheet open with the reason in the error colour. Success toast.
- *Delete preset* opens a sheet with a pop-up of the saved presets and Cancel / **Delete**
  (destructive, never the Enter default; focus starts on Cancel). Success toast.
- *Show folder* makes the type's folder and opens it with `xdg-open` on an IO thread (like the
  build panel's Open folder).
- Probe `/panels/inspector/presets`: `built_in`, `user`, `warnings`, `notice`, `sheet`
  (`"save"`, `"delete"` or null), `folder`. `InspectorPanel::with_preset_root(Some(dir))`
  points the user folder elsewhere (tests).

### Bundled presets (`assets/presets/`)

`basic.noise`: Rolling hills (fBm, 6 km, 900 m), Sharp ridges (Ridged, 5 km, 2200 m, 400 m
warp), Branching valleys (Dendritic, 8 km, 1600 m). They hold no seed, so applying one keeps the
node's pattern seed.

## How to use

Select a node, Node tab, **Presets**. Share a preset by copying its file into another user's
`.../terrane/presets/<type id>/` folder (Show folder opens it).

## Edits outside the owned files (smallest change, recorded)

- `crates/terrane-app-core/src/lib.rs`: `pub mod presets;`.
- `crates/panels/terrane-panel-inspector/src/lib.rs`: `pub mod presets_menu;`, doc lines.
- `crates/panels/terrane-panel-inspector/src/panel.rs` (A5): the `presets` field and one call
  `self.preset_sheets(..)` per frame.
- `crates/panels/terrane-panel-inspector/src/node_tab.rs` (A5): one call `self.presets_ui(..)`
  after the header; module doc line.
- `crates/panels/terrane-panel-inspector/tests/presets.rs` (new test file).
- **Bug fix** `crates/packs/terrane-pack-basic/src/output.rs` (HL1/HL10): the Output node's
  *Layout* parameter had the Segmented hint with five options (Single file, Tiles, Splat RGBA,
  Normal map, Adaptive mesh); the segments ran 2 px past the inspector's content edge, and as
  soon as the inspector needed a scroll bar the whole pane grew past the window
  (`real_packs::every_real_node_inspector_fits_in_the_window` failed once the Presets row
  added 32 px of height). The hint is now Dropdown. UI hint only: results, impl_version and
  goldens are unchanged.
- `docs/names.md`: one row **proposed** (below).

## Names (please approve before the M3 merge)

"Save as preset" and "Apply preset" are approved (Node actions row). New row with status
*proposed*: **Presets** (button), **Delete preset**, **Show folder** (menu items), headings
**Built-in** and **Saved**, and the bundled preset names **Rolling hills**, **Sharp ridges**,
**Branching valleys**. Other new UI text (not names): sheet titles "Save as preset" and "Delete
preset", hit labels "Preset name" and "Preset to delete", the messages quoted above.
`cargo xtask names` is green.

## Deviations from the plan, and why

- Delete asks which saved preset in a sheet (pop-up + destructive button) instead of a delete
  item per preset: deleting a file cannot be undone, so it is confirmed (HIG row 9), and the
  menu stays one level deep.
- Built-in presets exist for Noise only (three). The format, the bundle list and the tests take
  more; choosing good values for other nodes is content work for a later package.
- Paint parameters are never saved or applied (a resource id of one document).
- Reading and writing preset files happens on the UI thread on user action only (a save, a
  delete, opening the menu, or showing another node type); files are a few KiB and capped at
  1 MiB. Show folder runs `xdg-open` on an IO thread.
- The plan's "old impl_version with a removed parameter" case cannot be set up from a UI script
  (scripts cannot write files and the harness starts with an empty data folder). It is covered
  by a unit test, a headless test that clicks through the real menu, and a manual tier-B run of
  the app with a seeded data folder (screenshot `m3-HL2-tierb-old-preset-notice.png`).

## Speed and memory

Listing a type reads its folder once per type change, menu open, save or delete: microseconds
for a few files. Applying is one transaction of at most one edit per parameter.

## Tests

- `terrane-app-core` lib `presets::tests` (17): slug and names, from_node without Paint, byte
  round trip, bundled files canonical, refusals (format, newer version), save/list/delete in a
  temp folder, same name replaces, broken and other-type files skipped with warnings, built-in
  presets read-only, apply = one step with only changed values, missing ids keep values and
  values are clamped, older preset with a removed parameter applies with the notice, wrong
  kinds and Paint skipped, other type refused, XDG folder rules, plain type ids.
- `terrane-panel-inspector` lib `presets_menu::tests` (2) and `tests/presets.rs` (4, real
  `AppCore`, clicks through the hit registry): save -> apply -> one undo -> delete; older
  preset with a removed parameter applies with the notice; a bad name keeps the sheet open;
  HIG: no undersized target in the menu and the delete sheet, Enter never deletes (focus on
  Cancel), Escape cancels.
- UI script `tests/ui/node_presets.jsonl`: apply a built-in preset (one step, seed kept, undo),
  Save as preset "Tall hills", apply it after two edits and undo it, menu in light theme, Show
  folder, delete sheet in light and dark, delete. Passes in **tier A and tier B**.

HIG checklist rows for the menu: 2 (targets >= 24 px: green, tested), 4 (the menu opens from
a labelled kit button and its rows are focusable kit menu rows; keyboard opening relies on the
kit button's Enter/Space and was not script-tested), 5 (no icon-only button: the button has a label: green), 9 (destructive Delete never
the default, Escape cancels: green, tested), 10 (empty state "No presets yet": green), 11
(sheets only for the name and the destructive confirmation; results are toasts: green). Light
and dark theme: looked at, both readable.

Screenshots (looked at): `m3-HL2-tier{a,b}-menu_{dark,light}.png`, `m3-HL2-tier{a,b}-save_dark.png`,
`m3-HL2-tier{a,b}-delete_{dark,light}.png`, `m3-HL2-tierb-old-preset-notice.png` in the M3
scratch folder; run artefacts in `/tmp/terrane-scripts/node_presets/`.

Test command:

```sh
tools/agent-env.sh HL2 headless -- cargo test -j 2 -p terrane-app-core --lib presets
tools/agent-env.sh HL2 headless -- cargo test -j 2 -p terrane-panel-inspector
TERRANE_PACKAGE=HL2 tests/ui/_harness/run.sh tests/ui/node_presets.jsonl
```

## Known issues

- Presets are per type id; a preset is not offered for another type even when ids match.
- Two names with the same file stem ("Wide hills", "wide-hills") name one file; the save sheet
  says so before replacing.
- Show folder relies on `xdg-open`; where it is missing nothing opens (the folder is still made
  and its path is in the probe).
- The inspector pane still grows when a row is wider than the content and a scroll bar appears
  (the Output Layout case is fixed; the general cause is in A5's layout).
