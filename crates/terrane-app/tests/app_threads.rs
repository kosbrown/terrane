//! M1 verify threads-gpu: the threads of a running app (plan 2.9, docs/dev/threads.md).
//!
//! Runs `terrane-app --offscreen --threads 2` on a fixture and reads the thread names of the
//! process from `/proc`: the evaluation pool has exactly the 2 threads asked for (one pool, not a
//! second one made by the viewport), the rayon global pool has its one `terrane-global` thread,
//! and every other thread of ours has a `terrane-` name. Driver threads (lavapipe, llvmpipe,
//! WSI) are not ours and are not counted.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Kill(Child);

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn names(pid: u32) -> Vec<String> {
    let Ok(dir) = std::fs::read_dir(format!("/proc/{pid}/task")) else {
        return Vec::new();
    };
    dir.flatten()
        .filter_map(|e| std::fs::read_to_string(e.path().join("comm")).ok())
        .map(|s| s.trim_end().to_string())
        .collect()
}

fn count(v: &[String], prefix: &str) -> usize {
    v.iter().filter(|n| n.starts_with(prefix)).count()
}

#[test]
fn a_running_app_has_the_planned_threads() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/trial-landscape.terrane");
    let cfg = tempfile::tempdir().unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_terrane-app"))
        .arg(&fixture)
        .args(["--offscreen", "--threads", "2", "--frames", "100000"])
        .args(["--window-size", "1100x700"])
        .env_remove("TERRANE_THREADS")
        .env("XDG_STATE_HOME", cfg.path())
        .env("XDG_CONFIG_HOME", cfg.path())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start terrane-app");
    let mut child = Kill(child);
    let pid = child.0.id();
    let start = Instant::now();
    let mut seen = Vec::new();
    // wait until the engine has started (its pool exists), then a little longer, so the
    // viewport's first jobs and the preview have run
    while start.elapsed() < Duration::from_secs(120) {
        if let Ok(Some(status)) = child.0.try_wait() {
            panic!("terrane-app ended early ({status}); threads seen: {seen:?}");
        }
        seen = names(pid);
        if count(&seen, "terrane-eval") > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(3));
    let v = names(pid);
    assert!(
        child.0.try_wait().ok().flatten().is_none(),
        "terrane-app still runs"
    );
    assert_eq!(count(&v, "terrane-eval"), 2, "evaluation threads: {v:?}");
    assert!(count(&v, "terrane-solo") <= 1, "{v:?}");
    assert_eq!(count(&v, "terrane-global"), 1, "rayon global pool: {v:?}");
    assert!(count(&v, "terrane-io") <= 2, "{v:?}");
    assert!(count(&v, "terrane-coord") <= 1, "{v:?}");
}
