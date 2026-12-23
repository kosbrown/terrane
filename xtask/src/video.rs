//! `cargo xtask video`: the silent, captioned demo video of Terrane (package D2; plan decision
//! 12 "silent captioned demo video").
//!
//! The video is recorded from the real app, in one take:
//!
//! 1. build the release `terrane-app` and the `terrane` command (the Build scene runs it), both
//!    through `tools/agent-env.sh` (skipped with `--no-build`);
//! 2. run `terrane-app` in a window under `xvfb-run` with the scene script
//!    `docs/media/scenes/demo.jsonl`, a fixed frame step of [`FRAME_DT_S`] (25 frames per
//!    second of app time) and `--record-frames` into a FIFO read by ffmpeg. The app itself
//!    draws the captions (`caption` steps of the script);
//! 3. fit the take to about [`TARGET_S`] seconds ([`fit_plan`]): a take that is too long is
//!    played faster, a short one holds its last frame;
//! 4. encode `terrane-demo.mp4` (H.264) and `terrane-demo.webm` (VP9), extract six stills
//!    and write `demo.json` (length, speed, sizes) for the explainer.
//!
//! ```text
//! cargo xtask video [--no-build] [--out <dir>] [--keep-raw]
//! ```
//!
//! Output folder: `docs/media` (or `--out`). Needs ffmpeg, ffprobe, xvfb-run and the lavapipe
//! Vulkan driver (`tools/lavapipe-icd.sh`); a missing tool is named in the error.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use serde_json::json;

/// Seconds of app time per recorded frame (25 frames per second).
pub const FRAME_DT_S: f64 = 0.04;
/// Frames per second of the video (1 / [`FRAME_DT_S`]).
pub const FPS: u32 = 25;
/// The length the plan asks for, seconds ("about 100 s").
pub const TARGET_S: f64 = 100.0;
/// A take within this many seconds of [`TARGET_S`] is kept at its own speed.
pub const TOLERANCE_S: f64 = 12.0;
/// The app window, pixels (the size of the UI scripts and goldens).
pub const WINDOW_SIZE: &str = "1600x1000";
/// The Xvfb screen: larger than the window, 24-bit colour.
const XVFB_SCREEN: &str = "-screen 0 1920x1200x24";
/// Stills extracted for review and for the explainer.
pub const STILLS: usize = 6;
/// Width of the stills, pixels.
const STILL_WIDTH: u32 = 960;
/// The scene script, relative to the workspace root.
pub const SCENE_SCRIPT: &str = "docs/media/scenes/demo.jsonl";
/// Base name of the encoded files.
pub const VIDEO_STEM: &str = "terrane-demo";
/// H.264 quality (constant rate factor; UI frames are mostly still, so this stays small).
const X264_CRF: &str = "26";
/// VP9 quality (constant quality mode with `-b:v 0`).
const VP9_CRF: &str = "40";
/// Package id for `tools/agent-env.sh` (its target folders and locks).
const AGENT_PACKAGE: &str = "D2";

/// Options of `cargo xtask video`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opts {
    /// Use the release binaries that exist.
    pub no_build: bool,
    /// Output folder (default `docs/media`).
    pub out: Option<PathBuf>,
    /// Keep the raw take and the script artefacts in the output folder's `raw/`.
    pub keep_raw: bool,
}

impl Opts {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut opts = Opts::default();
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--no-build" => opts.no_build = true,
                "--keep-raw" => opts.keep_raw = true,
                "--out" => {
                    let dir = it.next().ok_or("--out needs a folder")?;
                    opts.out = Some(PathBuf::from(dir));
                }
                other => return Err(format!("video: unknown argument `{other}`")),
            }
        }
        Ok(opts)
    }
}

/// How a take becomes a video of about [`TARGET_S`] seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fit {
    /// The take is close enough: keep it as it is.
    Keep,
    /// Play the take faster by this factor (above 1).
    SpeedUp(f64),
    /// Hold the last frame for this many seconds.
    Hold(f64),
}

/// The fit for a take of `take_s` seconds.
pub fn fit_plan(take_s: f64) -> Fit {
    if take_s > TARGET_S + TOLERANCE_S {
        Fit::SpeedUp(take_s / TARGET_S)
    } else if take_s < TARGET_S - TOLERANCE_S {
        Fit::Hold(TARGET_S - take_s)
    } else {
        Fit::Keep
    }
}

/// The ffmpeg video filter of a fit (`None` for [`Fit::Keep`]).
pub fn fit_filter(fit: Fit) -> Option<String> {
    match fit {
        Fit::Keep => None,
        Fit::SpeedUp(f) => Some(format!("setpts=PTS/{f:.4},fps={FPS}")),
        Fit::Hold(s) => Some(format!("tpad=stop_mode=clone:stop_duration={s:.2}")),
    }
}

/// The times of the stills: the middle of each sixth of the video, seconds.
pub fn still_times(duration_s: f64) -> Vec<f64> {
    let part = duration_s / STILLS as f64;
    (0..STILLS).map(|i| (i as f64 + 0.5) * part).collect()
}

pub fn run(args: &[String]) -> Result<(), String> {
    let opts = Opts::parse(args)?;
    let root = crate::root();
    check_tools()?;
    if !opts.no_build {
        build_binaries(&root)?;
    }
    let bins = Binaries::find(&root)?;
    let out = opts.out.clone().unwrap_or_else(|| root.join("docs/media"));
    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let work = WorkDir::new()?;
    let take = record_take(&root, &bins, &work.0)?;
    let take_s = probe_duration(&take)?;
    let fit = fit_plan(take_s);
    let mp4 = out.join(format!("{VIDEO_STEM}.mp4"));
    let webm = out.join(format!("{VIDEO_STEM}.webm"));
    encode_mp4(&take, fit, &mp4)?;
    encode_webm(&take, fit, &webm)?;
    let duration_s = probe_duration(&mp4)?;
    let stills = write_stills(&mp4, duration_s, &out.join("stills"))?;
    write_meta(
        &out.join("demo.json"),
        &Meta {
            take_s,
            fit,
            duration_s,
            mp4: &mp4,
            webm: &webm,
            stills: &stills,
        },
    )?;
    if opts.keep_raw {
        keep_raw(&work.0, &out.join("raw"))?;
    }
    println!(
        "video: take {take_s:.1} s, video {duration_s:.1} s ({}); {} and {}",
        describe_fit(fit),
        mp4.display(),
        webm.display()
    );
    Ok(())
}

/// The tools the recording needs, each with the package that has it on Debian and Ubuntu.
const TOOLS: [(&str, &str); 3] = [
    ("ffmpeg", "ffmpeg"),
    ("ffprobe", "ffmpeg"),
    ("xvfb-run", "xvfb"),
];

fn check_tools() -> Result<(), String> {
    let missing: Vec<String> = TOOLS
        .iter()
        .filter(|(tool, _)| !on_path(tool))
        .map(|(tool, pkg)| format!("{tool} (package {pkg})"))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("video: missing tools: {}", missing.join(", ")))
    }
}

fn on_path(tool: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(tool).is_file()))
        .unwrap_or(false)
}

/// Build the release app and the `terrane` command through `tools/agent-env.sh`.
fn build_binaries(root: &Path) -> Result<(), String> {
    agent_cargo(
        root,
        "app",
        &[
            "build",
            "--release",
            "--locked",
            "-p",
            "terrane-app",
            "--bin",
            "terrane-app",
        ],
    )?;
    agent_cargo(
        root,
        "headless",
        &[
            "build",
            "--release",
            "--locked",
            "-p",
            "terrane-cli",
            "--no-default-features",
            "--bin",
            "terrane",
        ],
    )
}

fn agent_cargo(root: &Path, kind: &str, args: &[&str]) -> Result<(), String> {
    let status = Command::new(root.join("tools/agent-env.sh"))
        .args([AGENT_PACKAGE, kind, "--", "cargo"])
        .args(args)
        .current_dir(root)
        .status()
        .map_err(|e| format!("video: tools/agent-env.sh: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("video: cargo {} failed ({status})", args.join(" ")))
    }
}

/// The two release binaries (in the folders `tools/agent-env.sh` uses).
struct Binaries {
    app: PathBuf,
    cli: PathBuf,
}

impl Binaries {
    fn find(root: &Path) -> Result<Self, String> {
        let app = root.join("target-app/release/terrane-app");
        let cli = root.join("target/release/terrane");
        for b in [&app, &cli] {
            if !b.is_file() {
                return Err(format!(
                    "video: {} not found (run without --no-build)",
                    b.display()
                ));
            }
        }
        Ok(Self { app, cli })
    }
}

/// A temporary folder, removed when dropped.
struct WorkDir(PathBuf);

impl WorkDir {
    fn new() -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("terrane-video-{}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Run the scene script in the app and encode the frames as a near-lossless take.
fn record_take(root: &Path, bins: &Binaries, work: &Path) -> Result<PathBuf, String> {
    let pipe = work.join("frames.pipe");
    run_checked(Command::new("mkfifo").arg(&pipe), "mkfifo")?;
    let take = work.join("take.mp4");
    let mut encoder = spawn_take_encoder(&pipe, &take)?;
    let app = run_app(root, bins, work, &pipe);
    let encoded = encoder.wait().map_err(|e| format!("video: ffmpeg: {e}"))?;
    app?;
    if !encoded.success() {
        return Err(format!(
            "video: ffmpeg could not encode the take ({encoded})"
        ));
    }
    Ok(take)
}

fn spawn_take_encoder(pipe: &Path, take: &Path) -> Result<Child, String> {
    Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args([
            "-f",
            "image2pipe",
            "-c:v",
            "png",
            "-framerate",
            &FPS.to_string(),
            "-i",
        ])
        .arg(pipe)
        .args([
            "-c:v", "libx264", "-crf", "12", "-preset", "veryfast", "-pix_fmt", "yuv420p",
        ])
        .arg(take)
        .spawn()
        .map_err(|e| format!("video: ffmpeg: {e}"))
}

/// The app under xvfb-run with fresh settings in `work`; the log goes to `work/app.log`.
fn run_app(root: &Path, bins: &Binaries, work: &Path, pipe: &Path) -> Result<(), String> {
    let log = fs::File::create(work.join("app.log")).map_err(|e| format!("video: log: {e}"))?;
    let log_err = log.try_clone().map_err(|e| format!("video: log: {e}"))?;
    let status = Command::new("xvfb-run")
        .args(["-a", "-s", XVFB_SCREEN])
        .arg(&bins.app)
        .args(["--window-size", WINDOW_SIZE, "--script"])
        .arg(root.join(SCENE_SCRIPT))
        .args(["--exit-after-script", "--fixed-dt", &FRAME_DT_S.to_string()])
        .arg("--record-frames")
        .arg(pipe)
        .envs(app_env(root, bins, work)?)
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err))
        .status()
        .map_err(|e| format!("video: xvfb-run: {e}"))?;
    if status.success() {
        return Ok(());
    }
    let log_text = fs::read_to_string(work.join("app.log")).unwrap_or_default();
    let tail: Vec<&str> = log_text.lines().rev().take(8).collect();
    Err(format!(
        "video: the scene script failed ({status}):\n{}",
        tail.into_iter().rev().collect::<Vec<_>>().join("\n")
    ))
}

/// The environment of the recording: lavapipe, fixed software frame time (as the UI harness),
/// fresh XDG folders, the `terrane` command for the Build scene.
fn app_env(root: &Path, bins: &Binaries, work: &Path) -> Result<Vec<(String, String)>, String> {
    /// The software frame time of the UI harness (A0's reference machine), milliseconds.
    const SOFTWARE_FRAME_MS: &str = "35";
    /// Threads of lavapipe, as in the harness.
    const LP_THREADS: &str = "2";
    let w = work.display();
    Ok(vec![
        ("VK_ICD_FILENAMES".into(), lavapipe_icd(root)?),
        ("LP_NUM_THREADS".into(), LP_THREADS.into()),
        ("TERRANE_SOFTWARE_FRAME_MS".into(), SOFTWARE_FRAME_MS.into()),
        ("XDG_STATE_HOME".into(), format!("{w}/xdg-state")),
        ("XDG_CONFIG_HOME".into(), format!("{w}/xdg-config")),
        ("XDG_DATA_HOME".into(), format!("{w}/xdg-data")),
        ("TERRANE_SCRIPT_OUT".into(), format!("{w}/script")),
        ("TERRANE_CLI".into(), bins.cli.display().to_string()),
    ])
}

/// The lavapipe ICD file (an existing `VK_ICD_FILENAMES` wins), from `tools/lavapipe-icd.sh`.
fn lavapipe_icd(root: &Path) -> Result<String, String> {
    if let Ok(v) = std::env::var("VK_ICD_FILENAMES")
        && !v.is_empty()
    {
        return Ok(v);
    }
    let out = Command::new("bash")
        .arg("-c")
        .arg(". \"$1\" && lavapipe_icd_or_default")
        .arg("bash")
        .arg(root.join("tools/lavapipe-icd.sh"))
        .output()
        .map_err(|e| format!("video: bash: {e}"))?;
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if path.is_empty() {
        Err("video: no lavapipe ICD file".into())
    } else {
        Ok(path)
    }
}

fn run_checked(cmd: &mut Command, what: &str) -> Result<(), String> {
    let status = cmd.status().map_err(|e| format!("video: {what}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("video: {what} failed ({status})"))
    }
}

/// Length of a media file, seconds (ffprobe).
fn probe_duration(file: &Path) -> Result<f64, String> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(file)
        .output()
        .map_err(|e| format!("video: ffprobe: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.trim()
        .parse::<f64>()
        .map_err(|_| format!("video: ffprobe gave no duration for {}", file.display()))
}

/// An ffmpeg command that reads `input` and applies the fit's filter.
fn ffmpeg_from(input: &Path, fit: Fit) -> Command {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(input);
    if let Some(f) = fit_filter(fit) {
        cmd.args(["-vf", &f]);
    }
    cmd.arg("-an");
    cmd
}

fn encode_mp4(take: &Path, fit: Fit, out: &Path) -> Result<(), String> {
    let mut cmd = ffmpeg_from(take, fit);
    cmd.args(["-c:v", "libx264", "-crf", X264_CRF, "-preset", "slow"])
        .args(["-pix_fmt", "yuv420p", "-movflags", "+faststart"])
        .arg(out);
    run_checked(&mut cmd, "ffmpeg (mp4)")
}

fn encode_webm(take: &Path, fit: Fit, out: &Path) -> Result<(), String> {
    let mut cmd = ffmpeg_from(take, fit);
    cmd.args(["-c:v", "libvpx-vp9", "-crf", VP9_CRF, "-b:v", "0"])
        .args(["-row-mt", "1", "-deadline", "good", "-cpu-used", "4"])
        .args(["-pix_fmt", "yuv420p"])
        .arg(out);
    run_checked(&mut cmd, "ffmpeg (webm)")
}

/// Six JPEG stills at [`still_times`]; returns their file names.
fn write_stills(video: &Path, duration_s: f64, dir: &Path) -> Result<Vec<String>, String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut names = Vec::with_capacity(STILLS);
    for (i, t) in still_times(duration_s).into_iter().enumerate() {
        let name = format!("still-{}.jpg", i + 1);
        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-ss",
            &format!("{t:.2}"),
            "-i",
        ])
        .arg(video)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &format!("scale={STILL_WIDTH}:-2"),
            "-q:v",
            "4",
        ])
        .arg(dir.join(&name));
        run_checked(&mut cmd, "ffmpeg (still)")?;
        names.push(name);
    }
    Ok(names)
}

/// What `demo.json` records.
struct Meta<'a> {
    take_s: f64,
    fit: Fit,
    duration_s: f64,
    mp4: &'a Path,
    webm: &'a Path,
    stills: &'a [String],
}

fn write_meta(path: &Path, m: &Meta) -> Result<(), String> {
    let size = |p: &Path| fs::metadata(p).map(|md| md.len()).unwrap_or(0);
    let file_name = |p: &Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let speed = match m.fit {
        Fit::SpeedUp(f) => f,
        _ => 1.0,
    };
    let value = json!({
        "script": SCENE_SCRIPT,
        "scenes": 6,
        "window": WINDOW_SIZE,
        "fps": FPS,
        "take_s": round2(m.take_s),
        "duration_s": round2(m.duration_s),
        "speed": round2(speed),
        "fit": describe_fit(m.fit),
        "mp4": {"file": file_name(m.mp4), "bytes": size(m.mp4)},
        "webm": {"file": file_name(m.webm), "bytes": size(m.webm)},
        "stills": m.stills.iter().map(|s| format!("stills/{s}")).collect::<Vec<_>>(),
        "recorded_with": "terrane-app release build, Xvfb, llvmpipe (software rendering)",
    });
    let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
    fs::write(path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// A short text for the summary and `demo.json`.
pub fn describe_fit(fit: Fit) -> String {
    match fit {
        Fit::Keep => "real speed".into(),
        Fit::SpeedUp(f) => format!("played {f:.2}x faster"),
        Fit::Hold(s) => format!("real speed, last frame held {s:.1} s"),
    }
}

/// Copy the take and the app log out of the temporary folder.
fn keep_raw(work: &Path, dest: &Path) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    for name in ["take.mp4", "app.log"] {
        let from = work.join(name);
        if from.is_file() {
            fs::copy(&from, dest.join(name)).map_err(|e| format!("{}: {e}", from.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn options_parse() {
        let o = Opts::parse(&args(&["--no-build", "--out", "/tmp/x", "--keep-raw"])).unwrap();
        assert!(o.no_build && o.keep_raw);
        assert_eq!(o.out, Some(PathBuf::from("/tmp/x")));
        assert!(Opts::parse(&args(&["--out"])).is_err());
        assert!(Opts::parse(&args(&["--fast"])).is_err());
    }

    #[test]
    fn a_take_near_the_target_is_kept() {
        assert_eq!(fit_plan(TARGET_S), Fit::Keep);
        assert_eq!(fit_plan(TARGET_S + TOLERANCE_S - 0.1), Fit::Keep);
        assert_eq!(fit_filter(Fit::Keep), None);
    }

    #[test]
    fn a_long_take_is_played_faster_to_the_target() {
        let Fit::SpeedUp(f) = fit_plan(150.0) else {
            panic!("expected a speed-up")
        };
        assert!((150.0 / f - TARGET_S).abs() < 1e-9);
        assert_eq!(
            fit_filter(Fit::SpeedUp(1.5)).as_deref(),
            Some("setpts=PTS/1.5000,fps=25")
        );
    }

    #[test]
    fn a_short_take_holds_its_last_frame() {
        assert_eq!(fit_plan(60.0), Fit::Hold(40.0));
        assert_eq!(
            fit_filter(Fit::Hold(40.0)).as_deref(),
            Some("tpad=stop_mode=clone:stop_duration=40.00")
        );
    }

    #[test]
    fn stills_sit_in_the_middle_of_each_sixth() {
        let t = still_times(60.0);
        assert_eq!(t, vec![5.0, 15.0, 25.0, 35.0, 45.0, 55.0]);
    }

    #[test]
    fn the_scene_script_has_six_numbered_scenes() {
        let text = fs::read_to_string(crate::root().join(SCENE_SCRIPT)).unwrap();
        for n in 1..=6 {
            assert!(
                text.contains(&format!("\"{n} of 6. ")),
                "scene {n} has no caption"
            );
        }
        assert!(
            text.contains("\"dump_ui\""),
            "the script ends with a UI dump"
        );
    }

    #[test]
    fn fps_matches_the_frame_step() {
        assert!((f64::from(FPS) * FRAME_DT_S - 1.0).abs() < 1e-12);
    }
}
