# Workspace layout (proof)

This folder shows the new work layout of Terrane. The owner approved the layout and its UI words
on 2026-12-24 ("Approve layout"). The text uses ASD-STE100 Simplified Technical English.

- `before-after.png`: one sheet with before and after pairs from the real app: the main screen
  in the dark and the light theme at 1600 x 1000, the main screen at 1280 x 800, the node
  graph, the node library and the properties panel.
- `layout.mp4`: a screen video of the layout (H.264, 1600 x 1000, 21 s). It opens a terrain,
  toggles the panels with their shortcuts, maximizes the 3D view and the graph, collapses the
  library to the rail, opens the Sun and display mode menus and selects a node.
- `layout_video.jsonl`: the script of the video. Record it again with
  `tools/ui-video.sh docs/dev/layout/layout_video.jsonl layout.mp4 --fps 25`.

![Before and after](before-after.png)

## What changed

1. **Regions.** The 3D view is the main area. The node graph is in a panel below it. The node
   library is at the left. The properties panel is at the right. The status bar is at the
   bottom. The regions stay at fixed places: there is no free docking.
2. **Sizes.** At 1600 x 1000 the library is 256 pt wide, the properties panel 320 pt and the
   graph 360 pt high. You can drag the edge of the library (200 to 360 pt), the edge of the
   properties panel (280 to 440 pt) and the splitter above the graph. A double click on the
   splitter gives the graph its default height.
3. **Rail.** The library can collapse to a 48 pt rail with one button for each tab (Nodes,
   Templates, Colors, Outline). Click a rail button to open the library on that tab.
4. **Maximize.** The 3D view or the graph can fill the centre. Press the shortcut again to
   restore the sizes from before. The side panels stay.
5. **Saved layout.** Terrane saves the sizes and the state of each panel in `prefs.json` (key
   `ui.layout`). They come back when you start Terrane again. A size that does not fit the
   window is clamped.
6. **Dark work theme.** Darker, low-contrast panels let the terrain stand out. The accent is
   Terrane's blue `#3D8BFD`. The light theme keeps its colours and uses the same layout.
7. **Viewport toolbar.** One fixed bar at the top of the 3D view, with the picture below it: Viewing, the display mode menu (for
   example "Lit"), Layers, a warning when a height has no colour, Sun, then Ortho / Persp,
   Frame All and Render... A thin accent line at the bottom of the 3D view shows a running
   build of files. A running preview shows one square for each node in the graph header, beside
   the Stack tab. When the header has no space, the squares are at the bottom of the 3D view.
8. **Camera gizmo.** A round gizmo replaces the grid of compass buttons. It keeps the nine
   labels (N, NE, E, SE, S, SW, W, NW, Top). It stays dark in the light theme.
9. **Node cards.** The preview picture is at the top. Then the ports. Ports without a wire
   fold into one row ("+3 inputs, +2 outputs"); click it to show them. A footer shows the
   category and the last time. New nodes show a preview; a graph with more than 40 nodes
   does not turn previews on.
10. **Graph header.** Graph and Stack tabs, the port legend, the node count and zoom, and the
    buttons Tidy layout, Frame All, Mini map and Maximize graph. The mini map is off by
    default.
11. **Node library.** Filter pills All, Favourites and Recent. Each row shows its pack, or the
    tag "In graph". The help card ends with the link "Open in Node Guide" (F1).
12. **Properties.** The header shows the name, the state, the tags, "Last run", two sentences
    of help and the link "Open in Node Guide". Presets and "Card preview" share one row. A
    changed value says "Changed". A folded group shows its first value. In a narrow panel,
    "Last run" goes to its own line.
13. **Document name.** The menu bar shows the document name in the centre, with a dot for
    unsaved changes.

## How to use it

- Drag an edge of a panel to change its size. Drag the splitter above the graph to change the
  height of the graph.
- Use the View menu or the shortcuts below. The command palette (Ctrl+K) lists the same
  commands.
- Settings > Shortcuts can change each shortcut.

| Shortcut | Command | What it does |
|---|---|---|
| Ctrl+Alt+S | Sidebar | Shows the library, or collapses it to the rail |
| Ctrl+Alt+I | Inspector | Shows or hides the properties panel |
| Ctrl+Alt+G | Show graph panel | Shows or hides the graph panel |
| Ctrl+Alt+V | Maximize viewport | Lets the 3D view fill the centre, or restores the sizes |
| Ctrl+Alt+E | Maximize graph | Lets the graph fill the centre, or restores the sizes |
| Ctrl+Alt+M | Mini map | Shows or hides the mini map of the graph |
| Ctrl+Alt+0 | Reset layout | Default sizes, with every panel shown |
| Ctrl+1 / Ctrl+2 | Graph / Stack | Shows the graph or the stack in the graph panel |
| F6 / Shift+F6 | | Moves the keyboard focus to the next or previous pane |
| F1 | Node help | Opens the Node guide on the selected node, or on the highlighted library row |

## Known limits

- On some keyboard layouts AltGr sends Ctrl+Alt. Then AltGr+S, AltGr+I and the other letters
  above can start a layout command. A focused text field keeps the key, so typing still works.
  Change the shortcut in Settings > Shortcuts if this is a problem.
- At about 1100 pt of window width or less, the status bar notice can overlap the key hints.
  This was so before the new layout.
- egui has no backdrop blur. The camera gizmo uses an 88 % opaque fill. The viewport
  toolbar is a fixed bar with the solid colour of the panels, and the 3D picture starts below it.
- In the 3D view pane, Tab reaches the 3D view first, then the viewport toolbar from left to
  right, then the camera gizmo. The spec puts the 3D view last. egui gives the Tab order and
  the pointer order from the same widget order, and the 3D view must be under the toolbar for
  the pointer. F6 makes the 3D view the active pane, so its keys work at once, and the toolbar
  is one Tab away.
- The Preview resolution, Profile and overflow (») menus of the toolbar take a click on their
  drawn frame only. The buttons of the toolbar take a click on the full 44 pt height of the bar.
- The sky of the 3D view has no theme tokens of its own (the spec asks for
  `viewport_sky_top` and `viewport_sky_horizon`). The sky stays a renderer constant, so the
  look does not change.
- The owner accepted these deviations from the spec on 2026-12-26 with the layout approval.
- Terrane writes the prefs on a background thread. If you close Terrane in the same moment as
  you change the layout, the last change can be lost.
- The UI script `layers.jsonl` fails at line 14 on this branch and on `main`: node 20 of
  `trial-params.terrane` has two wires into its layer list, so the inspector shows two layers
  and not "No layers". The layout does not cause this.

## Test results (2026-12-26)

- **UI scripts** (`tests/ui/_harness/run.sh --tier both`, every script, software Vulkan):
  tier A 58 ok, 1 FAIL; tier B 58 ok, 1 FAIL. The failure is `layers.jsonl` (see above).
  This includes `open_fixture.jsonl` at 1280 x 800 and `layout_panels.jsonl` with its restart.
  After the fix of "Last run" in a narrow panel, `inspector_params`, `open_fixture` (both
  sizes), `layout_panels`, `node_presets` and `hig_context_menus` ran again: all ok in tiers A
  and B.
- **Goldens:** the script goldens and the kittest snapshots pass without a change, so this
  step blessed no golden.
- **`layout_panels.jsonl`** toggles each panel with its shortcut, maximizes and restores the 3D
  view and the graph, drags the library edge and the splitter, resets the layout, and then
  starts the app again: the library width, the graph height and the hidden properties panel
  come back.
- **`cargo xtask ci`** (quick tier against the branch point): fmt, names, clippy `-D warnings`
  and tests of every changed crate (app core, nodes, seven panel crates, UI kit, app), and the
  examples smoke step: all ok. 1043 tests passed, 0 failed.
- **Names:** `cargo test -p terrane-nodes --test names` with `TERRANE_NAMES_STRICT=1` and
  `cargo xtask names`: ok.
- **Canvas speed** (release, `terrane-panel-graph` tests `perf` and `card_preview_perf`):
  301 nodes at 25 %: median 0.90 ms (before: 0.99 ms); zoom 100 %: 0.38 ms (before: 0.37 ms);
  60 cards with previews: median 0.41 ms, slowest frame 2.1 ms (budget 3 ms).
