# M1 gaps, round 2, batch 2

## Fixed

**A1 prefs: the appearance prefs apply at start-up and all four apply at all** (plan 4
Accessibility and Theme; A1 scope "prefs").

- `UiPrefs` (crates/terrane-app-core/src/state/prefs.rs) gained `theme_mode()`,
  `set_theme_mode(ThemeMode)` and `apply_to(ThemeSettings) -> ThemeSettings` (mode, clamped UI
  scale, Reduce motion, Increase contrast; the accent stays that of the base).
- `AppCore` (crates/terrane-app-core/src/core.rs): `begin_frame_a1` now copies `prefs.ui` into
  the theme whenever it differs from the last copy, *including the first frame* (before, the
  first frame recorded the prefs without applying them, and only theme and scale were ever
  synced). `with_state` resets the copy, so the prefs of a new state apply at the next frame over
  earlier `set_theme` settings; `set_theme` marks the current prefs as copied, so a theme set
  after the state stays until the prefs change. The editor-tab sync is unchanged (now its own
  field `synced_tab`).
- The command line (`crates/terrane-app/src/record.rs`, `app_state`): `--theme` and `--ui-scale`
  are written into the in-memory prefs of the run, the same way `--compute` and `--preview-res`
  already were. So the core shows them, and Ctrl+= / Ctrl+Shift+D step from what is shown.
  `--no-animations` still forces Reduce motion through `HostInfo::no_animations`.

Effects: a saved `light` theme opens Light; a saved scale 1.1 opens at 1.1 and Ctrl+= goes to
1.2; with `--theme light` the first Ctrl+Shift+D switches to Dark; saved Reduce motion sets the
animation time to 0 and saved Increase contrast gives the high-contrast tokens.

## Deviations / known issues

- As with `--compute`, a `--theme` / `--ui-scale` flag is written to prefs.json if something
  saves the prefs later in that run (Ctrl+=, a recent file, a Settings change). Keeping the
  command-line values out of the saved file needs a per-field "session override" in `AppState`;
  not done.
- No Settings UI edits Reduce motion / Increase contrast yet. Any `SetPrefs` action that changes
  them now applies at the next frame (tested by editing `prefs.ui`).
- `engine_bridge::tests::generations_keep_growing_across_sessions` failed while this batch was
  tested; `engine_bridge.rs` had uncommitted edits from the other agent at the time. Not touched
  here.

## Files touched

crates/terrane-app-core/src/core.rs, crates/terrane-app-core/src/state/prefs.rs (A1),
crates/terrane-app/src/record.rs (A0/A2; `app_state` only).

## Tests

```
source tools/agent-env.sh <you> headless
tcargo test -p terrane-app-core --lib -- saved_appearance_prefs_apply_at_start_up ui_prefs_map_to_theme_settings
source tools/agent-env.sh <you> app
tcargo test -p terrane-app --bin terrane-app -- appearance_prefs_and_flags_reach_the_core
```
