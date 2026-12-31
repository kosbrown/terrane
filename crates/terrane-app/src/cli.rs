//! App command-line flags (plan 4, Automation). Owner: A0.
//!
//! Every flag of the plan is parsed here so later packages only fill in behaviour. A0 implements
//! `--screenshot`, `--window-size`, `--ui-scale`, `--theme`, `--no-animations`, `--threads`,
//! `--compute`, `--gpu-adapter`, `--gpu-allow-software`, `--dump-ui` and `--offscreen`, plus the
//! hidden test flags `--frames`, `--simulate-device-loss` and `--measure-frame-time`. A2 added
//! FILE, `--script`, `--exit-after-script`, `--fixed-dt` and `--record-frames`. M1 gaps r1 b2
//! added `--template`, `--fixtures`, `--preview-res` (`crate::startup`), `--config-dir`
//! (`record::app_state`) and `--log-json` (`crate::log`).

use std::path::PathBuf;

use clap::Parser;
use terrane_core::eval::threads::ThreadSetting;
use terrane_core::gpu::types::ComputePolicy;
use terrane_ui_kit::theme::ThemeMode;

/// Default window size (plan 4).
pub const DEFAULT_WINDOW: [u32; 2] = [1600, 1000];
/// Minimum window size (plan 4).
pub const MIN_WINDOW: [u32; 2] = [1100, 700];

/// `terrane-app` command line.
#[derive(Clone, Debug, Default, Parser)]
#[command(
    name = "terrane-app",
    version,
    about = "Terrane: procedural terrain design"
)]
pub struct Args {
    /// Project to open.
    pub file: Option<PathBuf>,
    /// Start from a template.
    #[arg(long, value_name = "NAME")]
    pub template: Option<String>,
    /// Load the fixture documents (tests).
    #[arg(long)]
    pub fixtures: bool,
    /// Run a JSON Lines script.
    #[arg(long, value_name = "FILE")]
    pub script: Option<PathBuf>,
    /// Quit when the script ends.
    #[arg(long)]
    pub exit_after_script: bool,
    /// Write a PNG of the window after the first frames, then quit (unless a script runs).
    #[arg(long, value_name = "FILE.png")]
    pub screenshot: Option<PathBuf>,
    /// Window size, e.g. 1600x1000 (at least 1100x700).
    #[arg(long, value_name = "WxH", value_parser = parse_size)]
    pub window_size: Option<[u32; 2]>,
    /// UI scale 0.8 to 2.0.
    #[arg(long, value_name = "S", value_parser = parse_scale)]
    pub ui_scale: Option<f32>,
    /// Theme: dark, light or system.
    #[arg(long, value_name = "dark|light|system", value_parser = parse_theme)]
    pub theme: Option<ThemeMode>,
    /// Turn animations off.
    #[arg(long)]
    pub no_animations: bool,
    /// Fixed frame time in seconds for scripts.
    #[arg(long, value_name = "S")]
    pub fixed_dt: Option<f32>,
    /// Settings folder instead of $XDG_CONFIG_HOME/terrane.
    #[arg(long, value_name = "DIR")]
    pub config_dir: Option<PathBuf>,
    /// Preview resolution cap: a power of two from 256 to 8192.
    #[arg(long, value_name = "PX", value_parser = parse_preview_res)]
    pub preview_res: Option<u32>,
    /// Evaluation threads: a number or auto.
    #[arg(long, value_name = "N|auto", value_parser = parse_threads)]
    pub threads: Option<ThreadSetting>,
    /// Compute policy: auto, cpu or gpu.
    #[arg(long, value_name = "auto|cpu|gpu", value_parser = parse_compute)]
    pub compute: Option<ComputePolicy>,
    /// GPU adapter for compute: a name (substring) or an index.
    #[arg(long, value_name = "NAME|INDEX")]
    pub gpu_adapter: Option<String>,
    /// GPU memory budget, for example `512M` or `2G` (256 MiB ... 16 GiB). Default: auto.
    #[arg(long, value_name = "SIZE", value_parser = parse_bytes)]
    pub gpu_mem: Option<u64>,
    /// Let compute use a software adapter (lavapipe).
    #[arg(long)]
    pub gpu_allow_software: bool,
    /// Write the UI dump (HitRegistry and AccessKit labels) as JSON to FILE, or "-" for stdout,
    /// then quit (unless a script runs).
    #[arg(long, value_name = "FILE|-")]
    pub dump_ui: Option<String>,
    /// Record frames to a folder or a pipe.
    #[arg(long, value_name = "DIR|PIPE")]
    pub record_frames: Option<PathBuf>,
    /// Log as JSON lines on stderr.
    #[arg(long)]
    pub log_json: bool,
    /// Turn debug mode on for this run.
    #[arg(long)]
    pub debug: bool,
    /// Run without a window (kittest host with its own device).
    #[arg(long)]
    pub offscreen: bool,
    /// Frames to draw before --screenshot / --dump-ui act (default 5).
    #[arg(long, hide = true, value_name = "N")]
    pub frames: Option<u32>,
    /// Destroy the viewport device after N frames (test): before the frame's first use of it, or
    /// at another place of the frame ([`LossPlace`]). A list: one loss for each start after a
    /// graphics reset.
    #[arg(long, hide = true, value_name = "N[:panels|:paint],...", value_delimiter = ',',
        value_parser = SimulatedLoss::parse)]
    pub simulate_device_loss: Vec<SimulatedLoss>,
    /// Panic on the thread of the window (test): at the start, or after N frames.
    #[arg(long, hide = true, value_name = "N", num_args = 0..=1, require_equals = true,
        default_missing_value = "0")]
    pub simulate_crash: Option<u32>,
    /// Measure the viewport frame time of the 150k-triangle test scene at 800 x 500, print it as
    /// JSON and quit.
    #[arg(long, hide = true)]
    pub measure_frame_time: bool,
    /// Offer unsaved work also in a run that a program drives (test).
    #[arg(long, hide = true)]
    pub offer_work: bool,
    #[command(flatten)]
    pub after: AfterReset,
}

/// What Terrane tells the program that it starts after a graphics reset (`crate::recover`).
#[derive(clap::Args, Clone, Debug, Default, PartialEq, Eq)]
pub struct AfterReset {
    /// The number of resets in a row; 0 at a normal start.
    #[arg(
        long = "after-resets",
        hide = true,
        value_name = "N",
        default_value_t = 0
    )]
    pub resets: u32,
    /// The time of the last one, in Unix seconds.
    #[arg(long = "reset-at", hide = true, value_name = "S", default_value_t = 0)]
    pub at: u64,
    /// The saved work.
    #[arg(long = "reset-work", hide = true, value_name = "FILE")]
    pub work: Option<PathBuf>,
    /// The project file of that work.
    #[arg(long = "reset-project", hide = true, value_name = "FILE")]
    pub project: Option<PathBuf>,
    /// The work has changes that are not in the project file.
    #[arg(long = "reset-unsaved", hide = true)]
    pub unsaved: bool,
}

/// Where in the frame a simulated loss happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LossPlace {
    /// Before the frame uses the device.
    Start,
    /// Before the panels draw.
    Panels,
    /// After the last look at the lost signal: the paint of the frame meets the lost device.
    Paint,
}

/// One loss of `--simulate-device-loss`: in the frame after `frames` frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimulatedLoss {
    pub frames: u32,
    pub place: LossPlace,
}

impl SimulatedLoss {
    fn parse(s: &str) -> Result<Self, String> {
        let (n, place) = s.trim().split_once(':').unwrap_or((s.trim(), ""));
        let place = match place {
            "" => LossPlace::Start,
            "panels" => LossPlace::Panels,
            "paint" => LossPlace::Paint,
            _ => return Err(format!("{s:?}: use N, N:panels or N:paint")),
        };
        let frames = n.parse().map_err(|_| format!("{s:?}: bad frame number"))?;
        Ok(Self { frames, place })
    }

    /// Whether the loss happens now, in frame `frame` (1-based) at `place`.
    pub fn is_now(self, frame: u32, place: LossPlace) -> bool {
        self.place == place && frame == self.frames.saturating_add(1)
    }
}

impl Args {
    /// The window size (default 1600 x 1000, at least the minimum).
    pub fn window(&self) -> [u32; 2] {
        let [w, h] = self.window_size.unwrap_or(DEFAULT_WINDOW);
        [w.max(MIN_WINDOW[0]), h.max(MIN_WINDOW[1])]
    }

    /// Frames before one-shot outputs.
    pub fn settle_frames(&self) -> u32 {
        self.frames.unwrap_or(5).max(2)
    }

    /// The app quits after the one-shot outputs (`--screenshot`, `--dump-ui`) when no script
    /// runs.
    pub fn one_shot(&self) -> bool {
        self.script.is_none() && (self.screenshot.is_some() || self.dump_ui.is_some())
    }

    /// Flags that are accepted but have no behaviour yet (named for a warning).
    pub fn not_available(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        let mut add = |on: bool, name: &'static str| {
            if on {
                v.push(name);
            }
        };
        // Every flag works; --fixed-dt only steers a script's virtual clock.
        add(
            self.fixed_dt.is_some() && self.script.is_none(),
            "--fixed-dt without --script",
        );
        v
    }
}

/// `WxH`.
pub fn parse_size(s: &str) -> Result<[u32; 2], String> {
    let (w, h) = s
        .trim()
        .split_once(['x', 'X'])
        .ok_or_else(|| format!("{s:?}: write the size as WIDTHxHEIGHT, e.g. 1600x1000"))?;
    let w: u32 = w.trim().parse().map_err(|_| format!("{s:?}: bad width"))?;
    let h: u32 = h.trim().parse().map_err(|_| format!("{s:?}: bad height"))?;
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return Err(format!("{s:?}: the size must be 1 to 16384 per side"));
    }
    Ok([w, h])
}

/// Preview resolution cap: a power of two in 256 ..= 8192 (the toolbar's ladder and the prefs'
/// range).
pub fn parse_preview_res(s: &str) -> Result<u32, String> {
    let v: u32 = s
        .trim()
        .parse()
        .map_err(|_| format!("{s:?}: not a whole number"))?;
    if !(256..=8192).contains(&v) || !v.is_power_of_two() {
        return Err(format!(
            "{s:?}: the preview resolution must be 256, 512, 1024, 2048, 4096 or 8192"
        ));
    }
    Ok(v)
}

/// UI scale in 0.8 ..= 2.0.
pub fn parse_scale(s: &str) -> Result<f32, String> {
    let v: f32 = s
        .trim()
        .parse()
        .map_err(|_| format!("{s:?}: not a number"))?;
    if !(0.8..=2.0).contains(&v) {
        return Err(format!("{s:?}: the UI scale must be 0.8 to 2.0"));
    }
    Ok(v)
}

/// `dark`, `light` or `system`.
pub fn parse_theme(s: &str) -> Result<ThemeMode, String> {
    ThemeMode::parse(s).ok_or_else(|| format!("{s:?}: use dark, light or system"))
}

/// `auto`, `cpu` or `gpu`.
pub fn parse_compute(s: &str) -> Result<ComputePolicy, String> {
    ComputePolicy::parse(s).ok_or_else(|| format!("{s:?}: use auto, cpu or gpu"))
}

/// A byte size as in the CLI: a whole number with an optional suffix K, M, G, T (powers of 1024,
/// an optional trailing `B` or `iB`, any case).
pub fn parse_bytes(s: &str) -> Result<u64, String> {
    let upper = s.trim().to_ascii_uppercase();
    let core = upper
        .strip_suffix("IB")
        .or_else(|| upper.strip_suffix('B'))
        .unwrap_or(&upper);
    let (digits, shift) = [('K', 10), ('M', 20), ('G', 30), ('T', 40)]
        .iter()
        .find_map(|(c, shift)| Some((core.strip_suffix(*c)?, *shift)))
        .unwrap_or((core, 0));
    let n: u64 = digits
        .trim()
        .parse()
        .map_err(|_| format!("bad size `{s}`: use a number with K, M, G or T"))?;
    n.checked_mul(1u64 << shift)
        .ok_or_else(|| format!("size `{s}` is too large"))
}

/// `auto` or a whole number.
pub fn parse_threads(s: &str) -> Result<ThreadSetting, String> {
    match s.parse::<ThreadSetting>() {
        Ok(ThreadSetting::Inherit) => Err(format!("{s:?}: use auto or a number")),
        Ok(t) => Ok(t),
        Err(_) => Err(format!("{s:?}: use auto or a number")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(a: &[&str]) -> Result<Args, clap::Error> {
        Args::try_parse_from(std::iter::once("terrane-app").chain(a.iter().copied()))
    }

    #[test]
    fn every_plan_flag_parses() {
        let a = parse(&[
            "p.terrane",
            "--debug",
            "--template",
            "Blank",
            "--fixtures",
            "--script",
            "s.jsonl",
            "--exit-after-script",
            "--screenshot",
            "o.png",
            "--window-size",
            "1280x800",
            "--ui-scale",
            "1.25",
            "--theme",
            "light",
            "--no-animations",
            "--fixed-dt",
            "0.016",
            "--config-dir",
            "/tmp/c",
            "--preview-res",
            "1024",
            "--threads",
            "2",
            "--compute",
            "cpu",
            "--gpu-adapter",
            "llvmpipe",
            "--gpu-mem",
            "512M",
            "--gpu-allow-software",
            "--dump-ui",
            "-",
            "--record-frames",
            "/tmp/f",
            "--log-json",
            "--offscreen",
        ])
        .unwrap();
        assert_eq!(a.window_size, Some([1280, 800]));
        assert_eq!(a.window(), [1280, 800]);
        assert_eq!(a.ui_scale, Some(1.25));
        assert_eq!(a.theme, Some(ThemeMode::Light));
        assert_eq!(a.threads, Some(ThreadSetting::Count(2)));
        assert_eq!(a.compute, Some(ComputePolicy::CpuOnly));
        assert_eq!(a.gpu_adapter.as_deref(), Some("llvmpipe"));
        assert_eq!(a.gpu_mem, Some(512 << 20));
        assert!(a.gpu_allow_software && a.offscreen && a.no_animations);
        assert_eq!(a.dump_ui.as_deref(), Some("-"));
        assert!(!a.one_shot(), "a script runs");
        assert_eq!(a.preview_res, Some(1024));
        assert!(a.fixtures && a.log_json);
        assert_eq!(a.template.as_deref(), Some("Blank"));
        assert_eq!(
            a.config_dir.as_deref(),
            Some(std::path::Path::new("/tmp/c"))
        );
        assert!(a.not_available().is_empty(), "{:?}", a.not_available());
        let a = parse(&["--fixed-dt", "0.1"]).unwrap();
        assert_eq!(a.not_available(), ["--fixed-dt without --script"]);
    }

    #[test]
    fn defaults_and_one_shot() {
        let a = parse(&[]).unwrap();
        assert_eq!(a.window(), DEFAULT_WINDOW);
        assert_eq!(a.settle_frames(), 5);
        assert!(!a.one_shot());
        assert!(a.not_available().is_empty());
        let a = parse(&[
            "--screenshot",
            "x.png",
            "--frames",
            "1",
            "--window-size",
            "800x600",
        ])
        .unwrap();
        assert!(a.one_shot());
        assert_eq!(a.settle_frames(), 2);
        assert_eq!(a.window(), MIN_WINDOW, "clamped to the minimum");
    }

    #[test]
    fn bad_values_are_refused() {
        assert!(parse(&["--window-size", "big"]).is_err());
        assert!(parse(&["--window-size", "0x10"]).is_err());
        assert!(parse(&["--window-size", "10xq"]).is_err());
        assert!(parse(&["--ui-scale", "3"]).is_err());
        assert!(parse(&["--ui-scale", "x"]).is_err());
        assert!(parse(&["--theme", "blue"]).is_err());
        assert!(parse(&["--compute", "tpu"]).is_err());
        assert!(parse(&["--threads", "many"]).is_err());
        assert!(parse(&["--threads", "inherit"]).is_err());
        assert!(parse(&["--preview-res", "1000"]).is_err());
        assert!(parse(&["--preview-res", "128"]).is_err());
        assert!(parse(&["--preview-res", "16384"]).is_err());
        assert!(parse(&["--preview-res", "x"]).is_err());
        assert_eq!(parse_preview_res(" 8192 "), Ok(8192));
        assert_eq!(parse_preview_res("256"), Ok(256));
        assert_eq!(parse_threads("auto"), Ok(ThreadSetting::Auto));
        assert_eq!(parse_size(" 10X20 "), Ok([10, 20]));
        assert_eq!(parse_theme("system"), Ok(ThemeMode::MatchSystem));
        assert_eq!(parse_compute("gpu"), Ok(ComputePolicy::GpuPreferred));
        assert_eq!(parse_scale("0.8"), Ok(0.8));
        assert!(parse(&["--gpu-mem", "much"]).is_err());
        for bad in ["x", "3:late", ":paint"] {
            assert!(parse(&["--simulate-device-loss", bad]).is_err(), "{bad}");
        }
        let a = parse(&["--simulate-device-loss", "3,4:paint"]).unwrap();
        let [first, second] = a.simulate_device_loss[..] else {
            panic!("{a:?}");
        };
        assert!(first.is_now(4, LossPlace::Start) && !first.is_now(5, LossPlace::Start));
        assert!(second.is_now(5, LossPlace::Paint) && !second.is_now(5, LossPlace::Start));
        for (text, bytes) in [
            ("1024", 1024),
            ("1k", 1024),
            (" 512M ", 512 << 20),
            ("2GiB", 2 << 30),
            ("3gb", 3 << 30),
            ("1T", 1 << 40),
        ] {
            assert_eq!(parse_bytes(text), Ok(bytes), "{text}");
        }
        for bad in ["", "M", "-1G", "99999999999T"] {
            assert!(parse_bytes(bad).is_err(), "{bad}");
        }
    }
}
