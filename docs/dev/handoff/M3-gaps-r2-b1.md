# Handoff M3 gaps, round 2, batch 1

## Gap A11: Render sheet (Terrain > Render...)

Before: `terrain.render` was routed to the viewport, which had no arm for it and showed the toast
"Render...: Not available yet." Now the action opens the **Render sheet** of the shell panel
(A11 scope "render sheet"; plan 4 "Viewport tools": Render sheet; docs/names.md "Sheets and
overlays": Render, approved).

What it does (`crates/panels/terrane-panel-shell/src/render_sheet.rs`):

- Lists the document's **Camera View** nodes (`render.camera_view`, N20) in a **Camera** pop-up:
  the node's own label, else "Camera View"; equal labels get " (node N)". It starts on the
  selected node when that is a camera, else on the first camera.
- Shows the picture size of the camera (read-only; "change the size in the inspector") and
  edits its **Samples**, **Passes** and **Format** params with the node's own option labels; each
  change is an ordinary `SetParam` (one undo step).
- **Folder**: the saved project's folder by default (shown before anything is written), or the
  one picked with **Choose folder...** (the app's folder browser).
- **Render** (enabled once there is a folder) queues `Action::RunNodeAction { action: "render",
  out_dir }`: the Camera View's own action runs on a worker, the sheet closes, and the existing
  node-action path toasts "Render: wrote <first file>" and sets `last_written` (shown as
  "Last file: ..." the next time the sheet opens).
- Without a camera: an empty state "No camera" that says to add a Camera View node.
- A floating `DialogWindow` like Settings (non-blocking, Escape/Close), pane `render`, script
  probe `/panels/render/{open, cameras, camera, choices, folder, last_file}`.

Wiring (outside the package's own files, smallest edits):

- `crates/terrane-app-core/src/dispatch.rs` `owner_panel`: `Render => "render"` (was
  `"viewport"`). The viewport's fallback toast stays for other unknown actions.
- `crates/panels/terrane-panel-shell/Cargo.toml`: dev-dependencies `terrane-nodes`, `tempfile`.

New user-visible texts: button "Choose folder...", row labels "Camera" and "Folder", empty
state "No camera". They are generic UI words, not node, option or tool names; no names.md row was
added. Tell the lead if the user should see them in the approval table.

Tests:

- Unit (`render_sheet.rs`): camera listing and equal-label disambiguation, camera choice order,
  default folder, the render request, size text and choices from the real Camera View spec.
- Integration (`crates/panels/terrane-panel-shell/tests/render_sheet.rs`): the action opens the
  sheet (and `owner_panel` routes it to the sheet), the empty state without a camera; with a
  noise -> Camera View graph saved to a temp folder, every control in the sheet has a label and
  the 24 px minimum target, and clicking Render writes `render_beauty.png` into the project folder.
- UI script `tests/ui/render_sheet.jsonl`: N20 fixture saved into `${out}`, Terrain > Render...,
  three cameras, labels, Samples set to 1 in the sheet, Render writes `render_beauty.png`;
  screenshots `render_sheet.png`, `render_done_toast.png`.

Test command: `tools/agent-env.sh <you> headless -- cargo test -j 2 -p terrane-panel-shell`
(passes; the render test takes about 90 s in the debug build); UI:
`tests/ui/_harness/run.sh tests/ui/render_sheet.jsonl` (run `run.sh` directly: it takes the
target-app lock itself, so wrapping it in `agent-env.sh ... app --` deadlocks). Tier A passed on
2026-12-23 (`render_sheet.png` shows the sheet; `render_beauty.png` and `.exr` written into the
run folder). Tier B was not run in this round; the full CI runs both tiers.

Clippy (`-D warnings`) is clean for terrane-panel-shell and terrane-app-core; terrane-app-core
lib tests pass.

## Gap HL10: "GLB mesh" needs the user's approval

Not fixable by an agent: only the user can approve a name. The row `Output formats (new) | GLB
mesh` stays `proposed` in docs/names.md and is listed (with what it means) in
`docs/dev/m3/names-for-approval.md`, which the lead presents to the user before the M3 merge.
After the user's "approved", set the row's status to `approved` in place.
