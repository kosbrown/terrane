//! GP1c definition of done, placement: the crate builds only in `target-gpu/`, and nothing in the
//! workspace depends on it as a normal dependency (it is a dev-dependency of the kernel crate
//! only, so no pack compiles wgpu in a workspace test run).
//!
//! Owner: GP1c. Run: `tools/agent-env.sh GP1c gpu -- cargo test -p terrane-testkit-gpu --test placement`.

#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::Command;

#[test]
fn this_test_was_built_in_target_gpu() {
    let exe = std::env::current_exe().unwrap();
    let in_gpu = exe
        .ancestors()
        .any(|p| p.file_name().is_some_and(|n| n == "target-gpu"));
    assert!(
        in_gpu,
        "terrane-testkit-gpu must be built in target-gpu/ (tools/agent-env.sh <ID> gpu, or cargo \
         xtask ci), not in {}",
        exe.display()
    );
}

#[test]
fn no_workspace_crate_depends_on_it_as_a_normal_dependency() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new(env!("CARGO"))
        .current_dir(&root)
        .args([
            "tree",
            "--offline",
            "--workspace",
            "-e",
            "normal",
            "-i",
            "terrane-testkit-gpu",
            "--prefix",
            "none",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "cargo tree failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(
        lines.len(),
        1,
        "crates depend on terrane-testkit-gpu as a normal dependency:\n{text}"
    );
    assert!(lines[0].starts_with("terrane-testkit-gpu "), "{text}");
}
