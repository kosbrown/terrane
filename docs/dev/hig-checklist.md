# HIG checklist

Owned by K1, verified in A11. Terrane follows the Apple Human Interface Guidelines for macOS
desktop apps, adapted to Linux and Windows (Ctrl is the primary modifier wherever the HIG says
Command). Each item says what the rule is, what the UI kit (`terrane-ui-kit`) provides, who
applies it in the app, and how A11 checks it. A11 ticks the last column in its own handoff.

| # | Rule | Kit support | Applied by | A11 check |
|---|------|-------------|------------|-----------|
| 1 | Title bar and unsaved mark | none (window title is app shell) | A0 | Title reads `<document name> - Terrane`; a dot comes before the name while there are unsaved edits; it goes away after save and after undo back to the saved state. |
| 2 | Minimum target 24 x 24 | `metrics::MIN_TARGET`; every interactive kit widget is at least 24 x 24 and registers its rect; `HitRegistry::undersized_targets()` | every panel | Kittest over every panel and dialog: `undersized_targets()` is empty (ports register a 24 x 24 hit area, not the 10 px dot). |
| 3 | One meaning per key | `controls::key_cap`, `Button::shortcut`, `tooltip(.., shortcut)` show keys; the keymap itself is K2 | K2, A0 | Keymap test: no key combination is bound twice in the same focus scope; single-letter tool keys only act in the focused pane and are listed in the status bar. |
| 4 | Context menus | `context_menu(ui, &response, ..)`, `MenuUi` (item, toggle, disabled, destructive, separator); opens on right click, Menu key and Shift+F10; arrows, Enter, Escape | panels | Every selectable object (node, wire, row, layer, output, viewport selection) has a context menu reachable by mouse and keyboard; every entry also exists in the menu bar or the inspector. |
| 5 | Tooltips with shortcuts | `tooltip(response, text, Some(shortcut))`, shown on hover and on keyboard focus; `IconButton` requires a tooltip text | panels | Every icon-only button has a tooltip; every command with a shortcut names it in the tooltip. |
| 6 | File drop | none (drop handling is app shell) | A0, A5 | Dropping a project opens it (new window if the current one has a document); dropping an image or mesh creates the import node at the drop point; unsupported files show a banner, never a silent no-op. |
| 7 | One document per window | none | A0 | File > New Window starts a second process; opening a second project never replaces an unsaved document without the save sheet. |
| 8 | Toolbar labels and overflow | `toolbar(ui, salt, &items, width)` with `ToolItem` (icon, label, key cap); items that do not fit go into a "More tools" menu in order; labels stay visible at the default width | A0 | At 1100 px window width every toolbar command is reachable (directly or through "More tools"); at 1600 px all items show icon and label. |
| 9 | Destructive buttons are never the default | `Sheet` gives the Enter key only to a `SheetButtonRole::Default` button and starts keyboard focus on Cancel; `ButtonKind::Destructive` is never drawn as primary; `Banner` actions take a kind | every dialog | Kittest: in every sheet with a destructive button, Enter does not trigger it and Escape cancels. |
| 10 | Empty states with one primary button | `EmptyState::new(icon, title, message).action(label)` (at most one action, drawn primary) | panels | Every list or canvas that can be empty (graph, library search, layers, outputs, build queue) shows an empty state with a title, one sentence and at most one primary button. |
| 11 | Sheets only for decisions that block | `Sheet` (modal, attached to the window); non-blocking feedback uses `Banner`, `Toast` or `Popover` | every dialog | Review: sheets appear only for save/discard, destructive confirmation and errors that stop the requested action; progress and success use the status bar, banners or toasts. |

## Also covered by the kit

- **Light and dark.** `Theme::dark()` (default) and `Theme::light()`, plus Match System with a
  stated fallback: the window's reported theme, then `gsettings get org.gnome.desktop.interface
  color-scheme` (once, with a 1 s limit), then Dark. `ThemeSettings` carries accent, UI scale
  (0.8 to 2.0), reduce motion and increase contrast.
- **Contrast.** Text pairs reach 4.5:1 and graphics pairs 3:1 in both themes, every accent
  preset and increased contrast (`tokens` unit test `contrast_of_every_text_pair`).
- **Focus rings and keyboard.** Every kit widget is reachable with Tab and draws a 2 px focus ring
  in the focus colour; arrows, Enter, Space, Escape, Home, End and Page keys work as listed in
  `docs/dev/handoff/K1.md`.
- **Labels.** Every widget has a visible or accessible label (AccessKit) and registers in the
  `HitRegistry` with that label, so tests and automation address controls by name.
- **Motion.** Animations use `Theme::motion()`; with reduce motion they are off and the
  indeterminate progress bar stands still.
