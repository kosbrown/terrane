//! M1 gaps r1 b2: the start-up flags of plan 4 "Automation" on the real binary (offscreen host,
//! lavapipe): `--fixtures` with a FILE from the fixtures folder, `--config-dir` (the prefs are
//! written there), `--preview-res` (saved with them), `--log-json` (every line of ours is JSON),
//! `--template` (a template document opens, the About window does not), and the errors of a
//! bad `--template` (exit 2).

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

fn app(args: &[&str], cfg: &Path, assets: Option<&Path>) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_terrane-app"));
    c.current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(args)
        .env_remove("TERRANE_FIXTURES")
        .env("XDG_STATE_HOME", cfg.join("state"))
        .env("XDG_CONFIG_HOME", cfg.join("xdg-config"));
    match assets {
        Some(a) => c.env("TERRANE_ASSETS", a),
        None => c.env_remove("TERRANE_ASSETS"),
    };
    c.output().expect("run terrane-app")
}

/// The JSON lines of ours on stderr (driver lines are not ours and not JSON).
fn json_lines(stderr: &[u8]) -> Vec<Value> {
    String::from_utf8_lossy(stderr)
        .lines()
        .filter(|l| l.starts_with('{'))
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["target"] == "terrane-app")
        .collect()
}

fn labels(dump: &Value) -> Vec<String> {
    dump["hit"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| e["label"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn fixtures_config_dir_preview_res_and_json_logs() {
    let d = tempfile::tempdir().unwrap();
    let cfg = d.path().join("cfg");
    let cfg_s = cfg.to_string_lossy().into_owned();
    let out = app(
        &[
            "trial-landscape.terrane",
            "--fixtures",
            "--offscreen",
            "--log-json",
            "--config-dir",
            &cfg_s,
            "--preview-res",
            "512",
            "--dump-ui",
            "-",
            "--frames",
            "60",
            "--window-size",
            "1100x700",
        ],
        d.path(),
        None,
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert!(!err.contains("not available yet"), "{err}");
    assert!(
        !err.lines().any(|l| l.starts_with("terrane-app:")),
        "plain lines with --log-json: {err}"
    );
    let lines = json_lines(&out.stderr);
    assert!(
        lines.iter().any(|l| l["level"] == "info"
            && l["msg"].as_str().is_some_and(|m| m.starts_with("threads "))),
        "{err}"
    );
    let dump: Value = serde_json::from_slice(&out.stdout).expect("UI dump on stdout");
    let title = dump["title"].as_str().unwrap_or_default();
    assert!(
        title.contains("Trial landscape"),
        "FILE from the fixtures folder: {title}"
    );
    // the prefs went to --config-dir (opening a file saves the recent list), not to XDG
    let mut prefs = None;
    for _ in 0..50 {
        if let Ok(t) = std::fs::read_to_string(cfg.join("prefs.json")) {
            prefs = serde_json::from_str::<Value>(&t).ok();
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let prefs = prefs.expect("prefs.json in --config-dir");
    assert!(!d.path().join("xdg-config/terrane/prefs.json").exists());
    assert_eq!(prefs["preview"]["res_cap"], 512, "{prefs}");
    let recents: Vec<&str> = prefs["recents"]
        .as_array()
        .expect("recents")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for f in [
        "trial-empty.terrane",
        "trial-landscape.terrane",
        "trial-params.terrane",
    ] {
        assert!(recents.iter().any(|r| r.ends_with(f)), "{f} in {recents:?}");
    }
}

#[test]
fn a_template_opens_without_the_about_window() {
    let d = tempfile::tempdir().unwrap();
    let assets = d.path().join("assets");
    std::fs::create_dir_all(assets.join("templates")).unwrap();
    let doc =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/trial-empty.terrane");
    std::fs::copy(&doc, assets.join("templates/canyon.terrane")).unwrap();
    let cfg_s = d.path().join("cfg").to_string_lossy().into_owned();
    let common = [
        "--offscreen",
        "--config-dir",
        &cfg_s,
        "--dump-ui",
        "-",
        "--frames",
        "60",
        "--window-size",
        "1100x700",
    ];
    let mut a = vec!["--template", "canyon"];
    a.extend(common);
    let out = app(&a, d.path(), Some(&assets));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let dump: Value = serde_json::from_slice(&out.stdout).expect("UI dump");
    let title = dump["title"].as_str().unwrap_or_default();
    assert!(title.contains("Canyon"), "{title}");
    assert!(
        !labels(&dump).iter().any(|l| l == "Check for updates"),
        "no About window: {:?}",
        labels(&dump)
    );
    // without a template the About window shows over the empty document
    let out = app(&common, d.path(), Some(&assets));
    let dump: Value = serde_json::from_slice(&out.stdout).expect("UI dump");
    assert!(
        labels(&dump).iter().any(|l| l == "Check for updates"),
        "About window: {:?}",
        labels(&dump)
    );
    // a missing or not installed template is an error before any window opens
    for (name, want) in [
        ("Volcano", "no such template"),
        ("Mountain Range", "not installed"),
    ] {
        let out = app(
            &["--template", name, "--offscreen", "--log-json"],
            d.path(),
            Some(&assets),
        );
        assert_eq!(out.status.code(), Some(2), "{name}");
        let lines = json_lines(&out.stderr);
        assert!(
            lines
                .iter()
                .any(|l| l["level"] == "error"
                    && l["msg"].as_str().is_some_and(|m| m.contains(want))),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// A crash leaves a record without debug mode, and changes nothing else.
#[test]
fn a_crash_writes_a_clean_crash_file() {
    let d = tempfile::tempdir().unwrap();
    let out = app(
        &["/home/anna/Big Lake.terrane", "--simulate-crash"],
        d.path(),
        None,
    );
    assert_eq!(out.status.code(), Some(101), "as without the record");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("panicked at"), "{stderr}");
    assert!(stderr.contains("Simulated crash"), "{stderr}");
    let logs = d.path().join("state/terrane/logs");
    let text = std::fs::read_to_string(logs.join("crash.log")).unwrap();
    assert!(text.starts_with(&format!("Terrane {}\n", env!("CARGO_PKG_VERSION"))));
    assert!(text.contains("Panic: Simulated crash"), "{text}");
    assert!(
        text.contains("Place: crates/terrane-app/src/main.rs:"),
        "{text}"
    );
    assert!(text.contains("Thread: main"), "{text}");
    for private in ["anna", "Lake", "/home/"] {
        assert!(!text.contains(private), "{private} in {text}");
    }
    assert!(!logs.join("terrane.log").exists(), "debug mode is off");
}

/// The app catches some panics and goes on: a run without a crash leaves no file.
#[test]
fn a_normal_run_leaves_no_log_folder() {
    let d = tempfile::tempdir().unwrap();
    let out = app(&["--offscreen", "--frames", "2"], d.path(), None);
    assert!(out.status.success());
    assert!(!d.path().join("state/terrane/logs").exists());
}

/// `--debug` and `TERRANE_DEBUG=1` are for one run: they write the log and not the pref.
#[test]
fn debug_mode_for_one_run_writes_a_log_and_no_pref() {
    for by_flag in [true, false] {
        let d = tempfile::tempdir().unwrap();
        let cfg = d.path().join("cfg");
        let cfg_s = cfg.to_string_lossy().into_owned();
        // --template saves the prefs; the loss of the device goes to the log
        let mut args = vec!["--template", "Blank", "--offscreen", "--config-dir", &cfg_s];
        args.extend(["--frames", "12", "--simulate-device-loss", "4"]);
        args.extend(by_flag.then_some("--debug"));
        let mut c = Command::new(env!("CARGO_BIN_EXE_terrane-app"));
        c.args(&args)
            .env("XDG_STATE_HOME", d.path().join("state"))
            .env("XDG_CONFIG_HOME", d.path().join("xdg-config"));
        if !by_flag {
            c.env("TERRANE_DEBUG", "1");
        }
        let out = c.output().expect("run terrane-app");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let log = d.path().join("state/terrane/logs/terrane.log");
        let log = std::fs::read_to_string(log).unwrap();
        for part in ["Display adapter: ", "display device lost"] {
            assert!(log.contains(part), "{part} in {log}");
        }
        // the run after the restart is in debug mode too
        assert_eq!(log.matches("Display adapter: ").count(), 2, "{log}");
        let prefs = std::fs::read_to_string(cfg.join("prefs.json")).unwrap_or_default();
        assert!(!prefs.contains("\"debug_mode\": true"), "{prefs}");
        assert!(!prefs.contains("\"debug_mode\":true"), "{prefs}");
    }
}
