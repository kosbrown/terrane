//! `cargo xtask`: developer tasks for the Terrane workspace.
//!
//! Commands (E0a): `ci [--full] [--tsan] [--all] [--base <ref>] [--dry-run]`, `names`;
//! `package` (D1); `explainer`, `video` (D2).
//! Declared for later owners: `golden`, `bench` (D1).

mod bench;
mod ci;
mod explainer;
mod golden;
mod names;
mod package;
mod tsan;
mod video;

use std::path::PathBuf;
use std::process::ExitCode;

fn usage() -> &'static str {
    "usage: cargo xtask <command>\n\
     \n\
     commands:\n\
     \x20 ci [--full] [--tsan] [--all] [--base <git ref>] [--dry-run]\n\
     \x20     quick tier (default): fmt, name deny-list, one wgpu, no wgpu in core/light/gpu-kernels/packs,\n\
     \x20     clippy -D warnings and tests of changed crates.\n\
     \x20     --full: release profile, all crates, GPU tests on lavapipe. --tsan: ThreadSanitizer run of\n\
     \x20     the core tests and gpu unit tests on nightly (reports, never gates).\n\
     \x20 names        scan the repository for names in tools/names/deny.txt\n\
     \x20 package [--no-build] [--out <dir>] | package --third-party\n\
     \x20     release build of terrane and terrane-app, library check, tar.gz with share data,\n\
     \x20     menu entry and licences (D1); --third-party writes THIRD-PARTY.md only\n\
     \x20 explainer [--out <file>] [--video embed|link]\n\
     \x20     one self-contained HTML page: diagrams, status and size tables, screenshots, video (D2)\n\
     \x20 video [--no-build] [--out <dir>] [--keep-raw]\n\
     \x20     records the captioned demo video from the app under Xvfb; mp4, webm, stills (D2)\n\
     \x20 golden | bench   (later package D1)\n"
}

/// The workspace root (the parent of the xtask crate).
pub fn root() -> PathBuf {
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    here.parent().map(PathBuf::from).unwrap_or(here)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        eprint!("{}", usage());
        return ExitCode::from(2);
    };
    let rest = &args[1..];
    let r = match cmd.as_str() {
        "ci" => ci::Opts::parse(rest).and_then(|o| ci::run(&root(), &o)),
        "names" => run_names(),
        "golden" => golden::run(rest),
        "package" => package::run(rest),
        "bench" => bench::run(rest),
        "explainer" => explainer::run(rest),
        "video" => video::run(rest),
        "-h" | "--help" | "help" => {
            print!("{}", usage());
            Ok(())
        }
        other => Err(format!("unknown command `{other}`\n{}", usage())),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_names() -> Result<(), String> {
    let n = names::report(&root())?;
    if n == 0 {
        println!("names: ok");
        Ok(())
    } else {
        Err(format!("names: {n} deny-listed name(s) found"))
    }
}
