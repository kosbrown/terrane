//! Match System detection (K1; plan section 4 "Modes").
//!
//! Order: the theme the window system reports through egui (`Context::system_theme`); if that
//! gives nothing, `gsettings get org.gnome.desktop.interface color-scheme` once per process
//! (with a 1 s time limit); if that fails, Dark. Best effort on Linux.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// A resolved light or dark appearance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SystemTheme {
    /// Dark.
    Dark,
    /// Light.
    Light,
}

impl SystemTheme {
    /// `true` for dark.
    pub const fn is_dark(self) -> bool {
        matches!(self, SystemTheme::Dark)
    }
}

impl From<egui::Theme> for SystemTheme {
    fn from(t: egui::Theme) -> Self {
        match t {
            egui::Theme::Dark => SystemTheme::Dark,
            egui::Theme::Light => SystemTheme::Light,
        }
    }
}

/// Where the answer came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// The window system, through egui.
    Window,
    /// `gsettings` (GNOME colour scheme).
    Gsettings,
    /// Nothing answered: Dark.
    Fallback,
}

/// Parse the output of `gsettings get org.gnome.desktop.interface color-scheme`
/// (`'prefer-dark'`, `'prefer-light'` or `'default'`; `default` means light in GNOME).
pub fn parse_color_scheme(output: &str) -> Option<SystemTheme> {
    let v = output.trim().trim_matches(|c| c == '\'' || c == '"');
    match v {
        "prefer-dark" => Some(SystemTheme::Dark),
        "prefer-light" | "default" => Some(SystemTheme::Light),
        _ => None,
    }
}

/// Run `gsettings` (time limit 1 s) and parse its answer. `None` if it is missing, fails,
/// hangs or prints something unknown.
pub fn query_gsettings() -> Option<SystemTheme> {
    let mut child = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                let mut out = String::new();
                child.stdout.take()?.read_to_string(&mut out).ok()?;
                return parse_color_scheme(&out);
            }
            Ok(None) if start.elapsed() < Duration::from_secs(1) => {
                std::thread::sleep(Duration::from_millis(5));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// The resolution rule with the `gsettings` step injected (for tests).
pub fn resolve_with(
    window: Option<egui::Theme>,
    gsettings: impl FnOnce() -> Option<SystemTheme>,
) -> (SystemTheme, Source) {
    if let Some(t) = window {
        return (t.into(), Source::Window);
    }
    match gsettings() {
        Some(t) => (t, Source::Gsettings),
        None => (SystemTheme::Dark, Source::Fallback),
    }
}

/// Match System: the window system's theme, else `gsettings` (run at most once per process),
/// else Dark.
pub fn detect(window: Option<egui::Theme>) -> (SystemTheme, Source) {
    static GSETTINGS: OnceLock<Option<SystemTheme>> = OnceLock::new();
    resolve_with(window, || *GSETTINGS.get_or_init(query_gsettings))
}

/// [`detect`] with the window theme of `ctx`.
pub fn detect_for(ctx: &egui::Context) -> (SystemTheme, Source) {
    detect(ctx.system_theme())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gsettings_output() {
        assert_eq!(
            parse_color_scheme("'prefer-dark'\n"),
            Some(SystemTheme::Dark)
        );
        assert_eq!(
            parse_color_scheme("'prefer-light'"),
            Some(SystemTheme::Light)
        );
        assert_eq!(parse_color_scheme("'default'"), Some(SystemTheme::Light));
        assert_eq!(parse_color_scheme(""), None);
        assert_eq!(parse_color_scheme("No such schema"), None);
    }

    #[test]
    fn resolution_order() {
        let never = || -> Option<SystemTheme> { panic!("gsettings must not run") };
        assert_eq!(
            resolve_with(Some(egui::Theme::Light), never),
            (SystemTheme::Light, Source::Window)
        );
        assert_eq!(
            resolve_with(None, || Some(SystemTheme::Light)),
            (SystemTheme::Light, Source::Gsettings)
        );
        assert_eq!(
            resolve_with(None, || None),
            (SystemTheme::Dark, Source::Fallback)
        );
        assert!(SystemTheme::Dark.is_dark() && !SystemTheme::Light.is_dark());
        assert_eq!(SystemTheme::from(egui::Theme::Dark), SystemTheme::Dark);
    }

    #[test]
    fn detect_never_fails() {
        // On this machine gsettings may be missing: then the answer is the fallback.
        let (t, src) = detect(None);
        assert!(src != Source::Window);
        if src == Source::Fallback {
            assert_eq!(t, SystemTheme::Dark);
        }
        assert_eq!(detect(Some(egui::Theme::Dark)).1, Source::Window);
        let ctx = egui::Context::default();
        let _ = detect_for(&ctx);
        let _ = query_gsettings();
    }
}
