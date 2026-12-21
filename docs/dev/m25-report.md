# Terrane M2.5 report: refinements

> **DRAFT.** Started by the M2.5 gap fixer (round 2, batch 1) on 2026-12-21 so that the known
> issues of the M2 report that M2.5 fixes are closed in writing (definition of done of HA1 and
> HA2). The lead completes this report at the M2.5 merge (result, test results, screenshots,
> frozen parts, cut list, the new known issues, commands, what is next) and removes this note.
> M2.5 is **not** complete yet: the user has not approved the M2.5 names (HG2), and the lead has
> not looked at the golden hillshades.

Branch `claude/terrane-refinements`.

## Known issues of the M2 report closed in M2.5

From [`m2-report.md`](m2-report.md), section 9 "Known issues and their owners":

| M2 known issue | Closed by | Evidence |
|---|---|---|
| Water is drawn only when the `water_depth` output itself is viewed. Viewing the height of Water Bodies or River Channel shows no water. | **HA1** (View > Water). With View > Water on, the preview requests the node's `water_depth` (or the `water_depth` key of its `masks` output) together with the height, in one request at the same rung (one evaluation, two wanted outputs); the View tab names the source ("Water from <node>"). With Water off there is no extra request; a node without water shows no water and no error. | `crates/terrane-app/tests/water_view.rs` (kittest: water pixels with Water on, none with Water off); `crates/terrane-app-core` engine-bridge tests `water_comes_with_the_height_from_one_evaluation_per_rung` and `water_outputs_follow_the_viewed_port`; UI script `tests/ui/water_view.jsonl` in tiers A and B. Handoff: `docs/dev/handoff/HA1.md`. |
| Graph "frame all" can zoom to about 28-41 %, where node titles are not drawn. | **HA2** (frame all keeps titles readable). Frame all never zooms below the title zoom (50 %). A graph that does not fit at 50 % is shown around the viewed node (else the selection, else its centre), and the status bar says "The graph is larger than the view · Ctrl - zooms out (titles hide below 50 %)" until the view changes. Manual zoom down to 25 % stays possible. | `crates/panels/terrane-panel-graph/tests/graph_panel.rs` (`frame_all_keeps_titles_readable_on_5_20_and_60_nodes`, `ctrl_minus_over_a_large_graph_zooms_the_canvas_and_clears_the_notice`); `crates/panels/terrane-panel-sidebar/tests/sidebar_ui.rs` (`the_status_bar_says_when_the_graph_is_larger_than_the_view`); UI script `tests/ui/graph_edit_undo.jsonl` in tiers A and B. N12 now frames at 50 % with titles drawn (it was 28 %). Handoffs: `docs/dev/handoff/HA2.md`, `docs/dev/handoff/M25-gaps-r2-b1.md`. |

The other M2 known issues stay open unless the lead records otherwise at the merge.
