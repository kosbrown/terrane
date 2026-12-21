# Handoff HA2: graph frame all keeps node titles readable

Status: done. This fixes the M2 known issue "Graph 'frame all' can zoom to about 28-41 %, where
node titles are not drawn" (m2-report, known issues, A3). Commit: "M2.5 HA2: Graph frame all keeps
node titles readable".

## What was built

New rule: **frame all never zooms below the zoom where card titles are drawn** (`TEXT_MIN_ZOOM`,
50 %). Frame all is F with the pointer over the graph, the canvas menu "Frame All", and opening,
creating or reverting a document. If the whole graph fits at 50 % or more, nothing changes: it
is framed as before, at most at 100 %. If it does not fit, the zoom is 50 %. The view then centres
on the node the viewport shows (pinned, else viewed, else the default output, the same node as
"Viewing: ..."). Without one it centres on the selection, else on the graph centre. On each axis
the view stays inside the graph bounds plus the margin, so no empty canvas shows beside a graph
that is larger than the view. An axis that fits is centred. A notice at the bottom right of the
graph says "The graph is larger than the view · Ctrl - zooms out (titles hide below 50 %)". It
shows until the view changes. Manual zoom down to 25 % still works.

### `crates/panels/terrane-panel-graph/src/view.rs`

- `FRAME_MIN_ZOOM` (= `TEXT_MIN_ZOOM`), `FRAME_MARGIN` (32 px, as before), `ZOOM_STEP` (1.25).
- `enum Framed { Fits, Larger }`.
- `View::fit_zoom(rect, b)` (the unclamped fit zoom). `View::frame` uses it and behaves as before.
- `View::frame_readable(rect, b, focus) -> Framed`: the HA2 rule above.
- `View::contains(rect, r)`: true if a canvas rect is entirely in the view.

### `crates/panels/terrane-panel-graph/src/canvas.rs`

- `frame_all_nodes` uses `frame_readable` with focus = card of `app.preview_target()`, else the
  bounds of the selected cards. It keeps `(Framed, View)`.
- `GraphPanel::framed() -> Option<Framed>` and `GraphPanel::notice()` return a value only while
  the view equals the framed view. `pub const LARGER_NOTICE` holds the notice text.
- The notice is drawn at the bottom right of the canvas in the warning colour. It is registered in
  the `HitRegistry` as a `label` in pane "editor".
- **Title entries**: each drawn card title is registered in the `HitRegistry` as role `label`,
  label = title, `node` = id, value `"title"`. These entries are registered before the card's
  `node` entry, so label targets still resolve to the card (last match). `DrawStats.titles`
  counts the titles drawn.
- **Keyboard zoom over the graph**: with the pointer over the canvas, Ctrl + / Ctrl - / Ctrl 0
  (`view.zoom_in`, `view.zoom_out`, `view.zoom_reset`) zoom the canvas about its centre: one step
  is x1.25, and reset goes to 100 %. F already works the same way. Elsewhere these keys still
  change the interface scale.
- New probes under `/panels/graph/`: `framed` (`"fits"`, `"larger"` or null), `notice` (text or
  null), `titles` (count).

## How to use it

Press F over the graph, or use the canvas menu Frame All. On a large graph, read the notice. Then
press Ctrl - over the graph, or Ctrl + scroll, to zoom out further.

## Deviations from the plan, and why

- ~~The notice is in the graph pane, not in the status bar.~~ Closed by the M2.5 gap fixer
  (round 2, batch 1): the graph panel posts the notice as a `StatusNotices` message
  (`terrane-app-core/src/panel.rs`, kept in `Extensions`), and the status bar
  (`terrane-panel-sidebar/src/statusbar.rs`) shows it in the warning colour after "Tool: ...",
  registered as a `label` in pane "statusbar" and in the probe `/panels/statusbar/notices`. The
  graph pane no longer draws it. A message lives one pass after it was posted, so it goes when
  the graph tab is not drawn. Test: `sidebar_ui::the_status_bar_says_when_the_graph_is_larger_than_the_view`.
- **Ctrl - over the graph now zooms the graph.** The plan says the notice should name Ctrl -.
  Ctrl - was the interface-scale action (`view.zoom_out`), so the notice would have been wrong. The
  graph now intercepts the three zoom actions when the pointer is over the canvas, as it already did
  for `view.frame` (F). The menu items View > Zoom in/out still scale the interface, because the
  pointer is on the menu then. The keymap itself is unchanged.
- **Focus**: the plan says "viewed node". The panel uses `AppState::preview_target()` (pinned, else
  viewed, else the default output): after opening a file, `viewed` is None, but the viewport still
  shows a node ("Viewing: Fine Lakes"). That node is the one the user expects to see.
- **Test graphs**: the 5/20/60-node graphs of the definition of done are built in code in
  `tests/graph_panel.rs` (test nodes in a grid), not as fixture files. The real fixtures N12 and
  chain-alpine are checked in the UI script.

### Edits outside the owned files

- `crates/panels/terrane-panel-graph/tests/perf.rs` (A3's perf gate): the first run used frame
  all to reach 25 % and draw all 301 cards. Frame all now stops at 50 %, so that run sets
  the view to 25 % directly ("all at 25 %"). The measurement is otherwise unchanged.

## Papers used

None (an app fix).

## Measured

- Before: N12 framed at 28 % (titles hidden) and chain-alpine at 51 %
  (`/tmp/claude-0/s/877358074559/scratchpad/m25-HA2-before-*.png`).
- After: N12 at 50 %, titles drawn, the viewed node Fine Lakes is in view, and the notice is shown.
  chain-alpine is unchanged at 51 % (it fits). Screenshots: `m25-HA2-after-N12.png`,
  `m25-HA2-after-chain-alpine.png`, `m25-HA2-tierA-N12.png`, `m25-HA2-tierB-N12.png`,
  `m25-HA2-tierB-chain-alpine.png` in the same folder. I looked at them all.
- Graph pane of the 1600 x 1000 window: 1060 x 381 px. At 50 % it shows about 1990 x 630 canvas
  px. Many real graphs with tall cards (Water Bodies has 17 ports) are therefore "larger".
- Canvas UI time with the title entries (perf test, 301 nodes, median per frame, budget 3 ms):
  release: 25 %: 0.90 ms, 50 %: 0.68 ms, 100 %: 0.52 ms. Debug: 25 %: 1.88 ms, 50 %: 1.35 ms,
  100 %: 0.78 ms.

## Known issues

- The M2 report's known issue is closed in the draft M2.5 report `docs/dev/m25-report.md`
  (started by the gap fixer r2-b1; the lead completes it at the merge). Entry to use: "Graph frame all can zoom to 28-41 %": fixed by
  HA2 (never below 50 %).
- Titles at 50 % use 6 px type and are hard to read on a 1x display. The rule follows the
  plan's threshold (`TEXT_MIN_ZOOM`). A higher frame floor (for example 65 %) would be one constant
  (`FRAME_MIN_ZOOM`) if the user wants it.
- Some cards in the N12 and chain-alpine fixtures overlap (Water Bodies over Fine Lakes; Water Tint
  over River Channel). This comes from the fixture layout and is not changed here.

## Test command

```
tools/agent-env.sh HA2 headless -- cargo test -p terrane-panel-graph
tools/agent-env.sh HA2 headless -- cargo clippy -p terrane-panel-graph --all-targets -- -D warnings
TERRANE_PACKAGE=HA2 tests/ui/_harness/run.sh --tier both tests/ui/graph_edit_undo.jsonl
```

Results: lib 37 passed, graph_panel 11 passed (new:
`frame_all_keeps_titles_readable_on_5_20_and_60_nodes`,
`ctrl_minus_over_a_large_graph_zooms_the_canvas_and_clears_the_notice`), perf 1, screenshot 1.
Clippy clean. UI harness: tier A ok, tier B ok.
