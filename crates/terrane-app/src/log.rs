//! Log lines of the app on stderr (plan 4 "Automation": `--log-json`). Owner: M1 gaps r1 b2.
//!
//! Plain lines are `terrane-app: <message>` as before. With `--log-json` every line is one JSON
//! object: `{"ts": <unix seconds>, "level": "info"|"warn"|"error", "target": "terrane-app",
//! "msg": "<message>"}`, so a log reader can parse stderr line by line. The mode is process-wide
//! and set once by `main` before anything is logged.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static JSON: AtomicBool = AtomicBool::new(false);

/// The target name in every line.
pub const TARGET: &str = "terrane-app";

/// Severity of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    /// The JSON name.
    pub const fn name(self) -> &'static str {
        match self {
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }
}

/// Turn JSON lines on or off (`--log-json`).
pub fn set_json(on: bool) {
    JSON.store(on, Ordering::Relaxed);
}

/// JSON lines are on.
pub fn json() -> bool {
    JSON.load(Ordering::Relaxed)
}

/// One line in the given format (`ts` in Unix seconds; only JSON lines carry it).
pub fn format_line(json: bool, level: Level, msg: &str, ts: f64) -> String {
    if json {
        serde_json::json!({
            "ts": ts,
            "level": level.name(),
            "target": TARGET,
            "msg": msg,
        })
        .to_string()
    } else {
        format!("{TARGET}: {msg}")
    }
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Write one line to stderr.
pub fn line(level: Level, msg: &str) {
    eprintln!("{}", format_line(json(), level, msg, now()));
}

/// An info line.
pub fn info(msg: &str) {
    line(Level::Info, msg);
}

/// A warning line.
pub fn warn(msg: &str) {
    line(Level::Warn, msg);
}

/// An error line.
pub fn error(msg: &str) {
    line(Level::Error, msg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_json_lines() {
        assert_eq!(
            format_line(false, Level::Info, "threads 3", 1.5),
            "terrane-app: threads 3"
        );
        let l = format_line(true, Level::Warn, "a \"quoted\"\nline", 1.5);
        assert!(!l.contains('\n'), "one line: {l}");
        let v: serde_json::Value = serde_json::from_str(&l).expect("JSON");
        assert_eq!(v["level"], "warn");
        assert_eq!(v["target"], "terrane-app");
        assert_eq!(v["msg"], "a \"quoted\"\nline");
        assert_eq!(v["ts"], 1.5);
        assert_eq!(Level::Error.name(), "error");
        assert_eq!(Level::Info.name(), "info");
        // the switch is process-wide; restore it
        let was = json();
        set_json(true);
        assert!(json());
        set_json(was);
        assert!(now() > 0.0);
    }
}
