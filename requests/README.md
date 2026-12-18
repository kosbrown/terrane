# Requests to the integrator (I0)

After E0a (and A1 for the app-core enum files) hand over, only the integrator I0 edits:
every `Cargo.toml`, `Cargo.lock`, the module lists (`lib.rs`, `mod.rs`), `terrane-nodes/src/lib.rs`,
the panel registration list in `terrane-app`, and `action.rs`, `edits.rs`, `menus.rs`, `keymap.rs`
in `terrane-app-core` (plan 2.1). Everyone else asks through one small file here.

## How to ask

Create `requests/<package>.toml` (for example `requests/E3.toml`). One file per package; add
entries to your file instead of creating a second one. I0 applies requests one at a time, in the
order the files were committed, and deletes a file when every entry in it is done (the commit
message names the request). A milestone ends with no open request file.

```toml
package = "E3"                 # your package id from docs/plan.json
contact = "handoff note docs/dev/handoff/E3.md"

[[request]]
kind = "dependency"            # dependency | dev-dependency | feature | module | re-export | bench
crate = "terrane-core"         # the crate whose manifest or module list changes
what = "add `foo = \"1.2\"` to [workspace.dependencies] and to terrane-core"
why = "needed by ops/scatter.rs for ..."

[[request]]
kind = "action"                # action | edit | menu | keymap  (app-core enum files)
what = "Action::ToggleContours, menu View > Contours, key C"
why = "..."
```

Kinds:

| kind | Changes | Notes |
|---|---|---|
| `dependency`, `dev-dependency`, `feature` | a crate manifest, `[workspace.dependencies]` | prefer workspace entries; say which version and features |
| `module`, `re-export` | a `lib.rs` / `mod.rs` list | module bodies stay yours |
| `bench` | `[[bench]]` entry and stub file | |
| `action`, `edit`, `menu`, `keymap` | app-core enum and table files | after A1 hands them over |
| `helper` | `ops::par` helpers (owner MT1a) | additive, allowed after the freeze (plan 2.9) |
| `kernel` | a GPU kernel file after its package merged (stale kernel) | plan 2.10 |

Rules:
- Keep a request small and additive. Do not edit the file you ask about.
- A request never removes or renames something another package uses without that owner's note.
- If a request blocks you, say so in your handoff note and work on the parts it does not touch.
