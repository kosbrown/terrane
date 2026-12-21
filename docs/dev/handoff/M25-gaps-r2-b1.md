# M2.5 gap fixer, round 2, batch 1

Date: 2026-12-21. Branch `claude/terrane-refinements`. Gaps given: HG2, HR2, HR3, HR5, HR6,
HR9, HR10, HR12, HR13, HR14, HA1, HA2. Three could be closed here (HA2, HR5, HA1); the rest wait
for the user (name approval) or the lead (looking at goldens).

## What was fixed

| Package | Gap | Fix | Commit |
|---|---|---|---|
| HA2 | The scope says the status bar shows "the graph is larger than the view"; the notice was drawn in the graph pane. | New shared type `StatusNotices` in `crates/terrane-app-core/src/panel.rs` (kept in `Extensions`): panels post one message each per pass (`post(panel, Option<&str>, pass)`), and `live(pass)` returns the messages posted in this or the previous pass (the status bar is drawn before the centre panels; a message of a panel that is no longer drawn goes by itself). The graph panel posts `LARGER_NOTICE` (or clears it) every pass and asks for a repaint when it changes; it no longer draws the notice in the canvas. The status bar (`crates/panels/terrane-panel-sidebar/src/statusbar.rs`) shows the live messages after "Tool: ..." in the warning colour, registers each as a `label` in pane "statusbar", and the probe `/panels/statusbar/notices` lists them. Tests: unit test `panel::tests::status_notices_live_one_pass_after_posting`; `graph_panel::ctrl_minus_over_a_large_graph_zooms_the_canvas_and_clears_the_notice` now checks the message is posted (and not in the graph pane) and cleared after a manual zoom; new tier-A test `sidebar_ui::the_status_bar_says_when_the_graph_is_larger_than_the_view` (60 trial nodes, F over the graph: the notice is in the status bar's rect and the probe; Ctrl + clears it). Real app: a scratch UI script opening N12 asserts `/panels/statusbar/notices/0` and passes in tiers A and B; I looked at the tier B screenshot (`/tmp/claude-0/s/877358074559/scratchpad/ui/out/ha2_statusbar/b/ha2_statusbar.png`): the amber notice sits in the status bar after "Tool: Navigate", the key hints on the right do not overlap at 1600 px. Also removed the now unused `ui` parameter of `paint_overlay`. | `cf4b3e5` |
| HR5 | Coastal Fetch had no goldens. | New test `coastal_fetch_goldens` in `crates/packs/terrane-pack-datamaps/tests/far_field.rs`: 256 px goldens on the default 16 km world (context at the request resolution) in `crates/packs/terrane-pack-datamaps/tests/golden/`: `coastal_fetch_coast/height`, `coastal_fetch_all/{fetch,exposure}`, `coastal_fetch_west_wind/{fetch,exposure}`, each as `.tgf`, `.hillshade.png` (field scaled to 0..1, raised to 600 m, as in `tests/metrics.rs`) and `.color.png`. Tolerance of the `.tgf` is 2/65535 of the field's largest absolute value (fetch is in metres). I looked at them (contact sheet `/tmp/claude-0/s/877358074559/scratchpad/hr5-goldens-sheet.png`): no tile seam; the west-wind fetch hillshade shows soft straight diagonal creases across open water behind islands (edges of the wind sector). That is for the lead to judge. HR5 handoff updated. | `edb5b20` |
| HA1 (and HA2) | "The M2 report's known issue is closed in the M2.5 report": no M2.5 report existed. | New **draft** `docs/dev/m25-report.md`, clearly marked as a draft for the lead to complete at the merge. It has only the section "Known issues of the M2 report closed in M2.5", with the HA1 (water with the height view) and HA2 (frame all) entries and their tests. The HA1 and HA2 handoffs point to it; the HA2 deviation "notice in the graph pane" is marked closed. There is no code test for this doc item. | `1cf0fe5` |

## What could not be fixed here, and why

| Package | Gap | Why not |
|---|---|---|
| HG2, HR2, HR3, HR6, HR9, HR10, HR12, HR13, HR14 | The user approves the M2.5 rows of `docs/names.md` (or renames them). | Only the user can approve. A workflow message is not the user's approval, so no row was changed to "approved". Review table: `docs/dev/m25/names-for-approval.md`. After approval set each M2.5 row's status to `approved` (or apply renames in code, docs and names.md), then `TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names` must pass. |
| HR2, HR3, HR5, HR6, HR9, HR13, HR14 | The lead looks at the golden hillshades (HR14: the contact sheet of all 18 kinds). | A lead step. The images: `crates/packs/terrane-pack-basic/tests/golden/{frequency_bands_*,mask_morphology_*,mask_regions_*}/`, `crates/packs/terrane-pack-datamaps/tests/golden/{landform_classes,terrain_metrics_*,drainage_metrics,map_clusters,feature_select_*,coastal_fetch_*}/`, `crates/packs/terrane-pack-erosion/tests/golden/{hydraulic_bedrock,hydraulic_outlets}/`, and the landform goldens `landform_{cirque,valley_head,badlands,plate_field,basalt_columns}.hillshade.png` plus the contact sheet written by `contact_sheet_of_every_kind`. |
| HA1, HA2 | A complete M2.5 report. | Written by the lead at the merge; the draft holds the closure entries. |

## Edits outside the files of a single package

- `crates/terrane-app-core/src/panel.rs` (A0): new `StatusNotices` and its unit test.
- `crates/panels/terrane-panel-sidebar/src/statusbar.rs` and `tests/sidebar_ui.rs` (A6): shows
  the notices; new test.
- `docs/dev/m25-report.md` (new, draft); handoffs HA1, HA2, HR5.

## Observed, not caused here

`tests/ui/viewport_presets_golden.jsonl` fails in tiers A and B (1.49 % of the pixels of
`orthographic_isometric_sw` differ, along the front edges of the terrain). This is the known
failure recorded in `docs/dev/handoff/topographic.md` (old goldens with box side walls, removed
in `d30437f`); the viewport pane is not touched by this change. `water_view`,
`viewport_topographic_golden` and `graph_edit_undo` pass in both tiers.

## Test commands

```
tools/agent-env.sh <you> headless -- cargo test -p terrane-app-core --lib panel::
tools/agent-env.sh <you> headless -- cargo test -p terrane-panel-graph
tools/agent-env.sh <you> headless -- cargo test -p terrane-panel-sidebar
tools/agent-env.sh <you> headless -- cargo test -p terrane-pack-datamaps --test far_field coastal_fetch_goldens
tools/agent-env.sh <you> headless -- cargo clippy -p terrane-app-core -p terrane-panel-graph -p terrane-panel-sidebar -p terrane-pack-datamaps --all-targets -- -D warnings
TERRANE_PACKAGE=<you> tests/ui/_harness/run.sh --tier both tests/ui/graph_edit_undo.jsonl tests/ui/water_view.jsonl
```

All pass; clippy clean; rustfmt applied.
