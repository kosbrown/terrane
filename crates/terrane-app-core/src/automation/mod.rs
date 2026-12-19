//! JSON Lines script runner (A2 owns automation/**, including this module list).
//!
//! Plan 4 "Automation": `terrane-app --script <file.jsonl>` runs one step per line (`action`,
//! `click`, `drag`, `key`, `type`, `scroll`, `wait`, `screenshot`, `dump_ui`, `caption`,
//! `assert`). Targets resolve through the ui-kit `HitRegistry` (`label`, `node`/`port`,
//! `pane` + `uv`, `pos`), so the same script runs in the kittest host (tier A) and in the window
//! (tier B). Time is virtual: every frame advances the app clock by `--fixed-dt`. A failed step
//! makes the host write `failure.png` and the UI dump (`failure.json`) and exit 1.
//!
//! - [`script`]: the format, parsing, `${var}` expansion.
//! - [`target`]: target resolution.
//! - [`clock`]: the virtual clock.
//! - [`runner`]: the per-frame state machine that hosts drive, and the state snapshot.
//! - [`probes`]: values panels publish for `state` conditions.
//! - [`golden`]: golden image comparison (`golden` conditions).
//!
//! Frame recording (`--record-frames`) is host work and lives in `terrane-app/src/record.rs`.

pub mod clock;
pub mod golden;
pub mod probes;
pub mod runner;
pub mod script;
pub mod target;

pub use clock::VirtualClock;
pub use probes::ScriptProbes;
pub use runner::{Failure, HostCommand, RunnerOptions, ScriptRunner, is_idle, state_json};
pub use script::{Condition, ScriptError, Step, StepKind, Target, Vars, load_script, parse_script};
