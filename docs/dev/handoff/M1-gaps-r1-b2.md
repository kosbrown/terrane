# Handoff M1 gaps, round 1, batch 2

Status: done. Commits: "M1 gaps: tooltips after 600 ms", "M1 gaps: start-up splash before the
Welcome sheet", "M1 gaps: inspector View tab, --template/--fixtures/--config-dir/--preview-res/
--log-json, splash at start".

## Gaps closed

### 1. Inspector > View tab (A7, A5 hook)

- `terrane_panel_viewport::view_tab::shared_view_tab_ui(ui, &mut Extensions) -> bool`: draws
  `view_tab_ui` on the viewport's shared `ViewState` and writes a change back; the viewport takes
  it on its next frame (it already compared the shared value with what it last wrote). Before the
  viewport has drawn once it says "The viewport is not open." and changes nothing (a default
  `ViewState` would have moved the camera).
- `terrane-app/src/panels.rs`: `install_tabs(ext)` sets `InspectorTabs::view`; both hosts call it
  through `record::prepare_core`. The Build tab is untouched (still the build package's).
- Tests: `view_tab::tests::the_shared_view_tab_edits_the_viewport_state` (click Shadows, the
  shared state flips, the camera stays); `panels::tests::the_inspector_view_tab_edits_the_viewport`
  (real `AppCore` with every app panel: the View tab's controls are inside the inspector pane, the
  empty state is gone, clicking Shadows in the inspector changes the viewport's probe
  `/panels/viewport/view/shadows`).

### 2. Automation flags `--template --fixtures --config-dir --preview-res --log-json`

New `terrane-app/src/startup.rs` (checked in `main` before a window opens; errors exit 2) and
`terrane-app/src/log.rs`:

- `--template NAME`: the approved name or a document in `assets/templates/` (`TERRANE_ASSETS` or
  found upwards), matched without case or by slug, opened as an untitled document through the
  sidebar's `Opener` (same path as the Templates tab). The Welcome sheet is skipped. Unknown or
  not installed (no `assets/templates/<slug>.terrane`; true for every name but Blank today) is an
  error, as is FILE together with `--template`.
- `--fixtures`: the fixtures folder (`TERRANE_FIXTURES`, else `tests/fixtures` above the working
  folder or the executable; error if none). A relative FILE that does not exist is looked up
  there; the fixture documents go first in the recent files (Welcome sheet). A build without
  `trial-nodes` gets a warning that the documents will show missing nodes.
- `--config-dir DIR`: `record::app_state` now calls A1's `AppState::with_config_dir`. Note: before
  this the app never read or wrote `prefs.json` at all (only tests did); now it uses
  `--config-dir`, else `$XDG_CONFIG_HOME/terrane`, as A1 intended (A1 handoff "the host should
  read Prefs::load(config_dir()) at start").
- `--preview-res PX`: power of two 256..=8192 (clap refuses others); sets
  `prefs.preview.res_cap` for the run and the engine bridge.
- `--log-json`: every line the app writes to stderr is
  `{"ts", "level": info|warn|error, "target": "terrane-app", "msg"}`; without it the lines are the
  old `terrane-app: <msg>`. All `eprintln!("terrane-app: ...")` in non-test code now go through
  `crate::log` (main, eframe_host, kittest_host, record, and two lines of render_bridge.rs).
- `Args::not_available()` now only reports `--fixed-dt without --script`.
- Tests: `cli` (parse, bad `--preview-res`), `log::tests`, `startup::tests` (template lookup,
  fixtures, conflicts, splash time, apply), `record::tests::config_dir_and_preview_res_reach_the_state`,
  and `tests/app_startup.rs` on the real binary (offscreen, lavapipe): `--fixtures
  trial-landscape.terrane --config-dir --preview-res 512 --log-json --dump-ui -` (title, JSON
  stderr, `prefs.json` in the config dir with `res_cap` 512 and the fixtures as recents, nothing
  in XDG); `--template canyon` with a temp `TERRANE_ASSETS` (title "Canyon", no Welcome sheet);
  `--template Volcano` / `"Mountain Range"` exit 2 with a JSON error line.

### 3. Tooltips after 600 ms (K1)

`terrane_ui_kit::tokens::metrics::TOOLTIP_DELAY = 0.6`, used by `Theme::style`; the theme test
checks both themes.

### 4. Start-up splash (plan 4 "Theme")

- `terrane_panel_sidebar::splash::Splash` (new file): product name, four real load steps
  (Settings: config folder; Nodes: registered node types; Graphics: the host's renderer, or "No
  graphics device" after one frame without one; File threads: started now), and a 2 px accent
  progress line = share of steps done, never ahead of the minimum time. `DEFAULT_MIN_S` 0.8 s in
  the window; 0 (never drawn) under automation (`--script`, `--screenshot`, `--dump-ui`,
  `--record-frames`, `--measure-frame-time`) and with `--offscreen`, so scripts, goldens and dumps
  are unchanged. It covers the window and takes the pointer while shown.
- `overlays.rs` (A6): draws the splash first and holds the Welcome sheet and coach marks back
  until it closes; the `welcome` probe has a new key `splash`. `welcome.rs` (A6): new
  `Welcome::skip_start()` (used when the splash says `welcome: false`, i.e. `--template`).
- Only the app inserts a `Splash`; panel tests and other hosts see no change.
- Tests: `splash::tests` (progress, steps, closes after the minimum time on the virtual clock,
  never drawn at 0) and `sidebar_ui::the_splash_comes_before_the_welcome_sheet` (real core:
  splash on and Welcome closed at 0.1 s; at 1.1 s splash gone and Welcome open, or not with
  `without_welcome`). Checked by eye under Xvfb (window host, lavapipe): splash, then Welcome.

## Files of other packages touched

- `crates/panels/terrane-panel-sidebar/src/{overlays,welcome,lib}.rs` (A6): splash hook,
  `skip_start`, `pub mod splash`.
- `crates/panels/terrane-panel-viewport/src/view_tab.rs` (A7): `shared_view_tab_ui` + test.
- `crates/terrane-app/src/{cli,main,record,eframe_host,kittest_host,panels,render_bridge}.rs`
  (A0/A2/I0/A7): flag behaviour, log calls, `install_tabs`. render_bridge.rs: two log lines only.
- `crates/terrane-ui-kit/src/{tokens,theme}.rs` (K1): tooltip delay.

No contract changes.

## Known issues / limits

- `--preview-res`, like the existing `--compute`, writes into the in-memory prefs, so it is saved
  to `prefs.json` if the prefs are saved during the run (any file open saves the recents). The
  same holds for the fixture documents added to the recents by `--fixtures`. Use `--config-dir`
  with a temporary folder in tests (the UI harness already isolates XDG).
- No template documents are installed yet (D3), so `--template` works for `Blank` and for any
  document put in `assets/templates/` (or `$TERRANE_ASSETS/templates`).
- The splash's steps are all quick on this machine; it is mostly the 0.8 s minimum that keeps it
  visible. Keyboard shortcuts are not blocked while it shows (pointer input is).
- The inspector's Build tab is still the empty state (not in this batch).

## Test commands

```sh
source tools/agent-env.sh <you> headless
cargo test -p terrane-ui-kit -p terrane-panel-viewport -p terrane-panel-sidebar
source tools/agent-env.sh <you> app
flock target-app.lock xvfb-run -a cargo test -p terrane-app --features trial-nodes
```
