//! The crash file: `crash.log` in the log folder ([`super::log::default_dir`]).
//!
//! A crash cannot be repeated on request, so this works also with debug mode off. The file is
//! only on this computer, and it has no personal data.
//!
//! The panic hook only remembers the panic: the app catches some panics (a node, the start of a
//! GPU driver) and goes on, and they are no crash. The file is written when a panic leaves
//! [`guard`], the outermost call of `main`; then the panic goes on as before. An abort (a panic
//! during a panic, a stack overflow, a signal, no memory) ends the process at once and leaves no
//! file; for those there is [`super::last_run`].

use std::backtrace::Backtrace;
use std::io::Write;
use std::panic::{AssertUnwindSafe, PanicHookInfo, catch_unwind, resume_unwind};
use std::path::Path;
use std::sync::Mutex;
use std::thread::ThreadId;

use super::log::{self, Level};
use super::private::{self, REMOVED, SharedPrivate};

/// The crash file in the log folder.
pub const CRASH_FILE: &str = "crash.log";
/// Start of the line with the number of the process.
pub(super) const PROCESS: &str = "Process: ";
/// Largest crash file; a deep recursion has a very long backtrace.
const MAX_CHARS: usize = 60_000;

/// The last panic of a thread that is not caught yet, as far as the hook knows.
static LAST: Mutex<Option<(ThreadId, String)>> = Mutex::new(None);

/// Remember each panic for [`guard`], and write one line to the log while debug mode is on. The
/// hook that was there runs last, so stderr has the same text as before.
pub fn install_hook(private: SharedPrivate) {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        remember(info, &private);
        before(info);
    }));
}

fn remember(info: &PanicHookInfo<'_>, private: &SharedPrivate) {
    // Only try: a hook that waits for a lock can hang the app.
    let Ok(known) = private.try_read() else {
        return;
    };
    let payload = info.payload();
    let text = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown panic");
    let text = private::clean(&code_only(text), &known);
    let place = info.location().map_or_else(String::new, |l| {
        format!("{}:{}:{}", source(l.file()), l.line(), l.column())
    });
    let thread = std::thread::current();
    let name = private::clean(thread.name().unwrap_or("no name"), &known);
    drop(known);
    log::line(Level::Error, "panic", || format!("{text} (thread {name})"));
    if name != "main" {
        // no crash: the app goes on, and a backtrace costs time
        return;
    }
    let trace = backtrace(&Backtrace::force_capture().to_string());
    if let Ok(mut last) = LAST.try_lock() {
        let report = format!(
            "Terrane {}\nTime: {}\n{PROCESS}{}\nPanic: {text}\nPlace: {place}\nThread: {name}\n\n{trace}",
            env!("CARGO_PKG_VERSION"),
            crate::failure::utc(std::time::SystemTime::now()),
            std::process::id(),
        );
        *last = Some((thread.id(), report));
    }
}

/// Run the app. A panic that leaves it is written to `crash.log` in `dir`, and goes on.
pub fn guard<R>(dir: Option<&Path>, run: impl FnOnce() -> R) -> R {
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(r) => r,
        Err(payload) => {
            let mine = std::thread::current().id();
            if let Some(dir) = dir
                && let Ok(mut last) = LAST.try_lock()
                && let Some((_, text)) = last.take_if(|(id, _)| *id == mine)
            {
                // it is too late to tell the user
                let _ = write(dir, &text);
            }
            resume_unwind(payload)
        }
    }
}

fn write(dir: &Path, text: &str) -> std::io::Result<()> {
    log::make_dir(dir)?;
    let mut options = log::private_file();
    let mut file = options
        .write(true)
        .truncate(true)
        .open(dir.join(CRASH_FILE))?;
    let end = text
        .char_indices()
        .nth(MAX_CHARS)
        .map_or(text.len(), |(i, _)| i);
    writeln!(file, "{}", text[..end].trim_end())
}

/// The text of a panic without the values in it: Rust puts a text value in double quotes, and the
/// text that was cut at a wrong place in backticks. Code in backticks stays.
fn code_only(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(['"', '`']) {
        let quote = &rest[start..=start];
        let from = start + 1;
        out += &rest[..from];
        let end = closing(&rest[from..], quote);
        let inner = &rest[from..from + end];
        let code = |c: char| c.is_ascii_alphanumeric() || "_:()<>&".contains(c);
        let names = ["Err", "None", "Ok", "Some"];
        let keep = quote == "`"
            && inner.chars().all(code)
            && (inner.contains("::") || names.contains(&inner));
        out += if keep { inner } else { REMOVED };
        rest = &rest[from + end..];
        if !rest.is_empty() {
            out += quote;
            rest = &rest[1..];
        }
    }
    out + rest
}

/// Where the quote closes; the whole rest when it does not. A quote after a backslash is a part
/// of the value.
fn closing(text: &str, quote: &str) -> usize {
    let mut escaped = false;
    for (i, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quote == "\"" => escaped = true,
            _ if quote.starts_with(c) => return i,
            _ => {}
        }
    }
    text.len()
}

/// A source file without the folder that the program was built in.
fn source(file: &str) -> &str {
    for start in ["crates/", "library/"] {
        if let Some(i) = file.rfind(start) {
            return &file[i..];
        }
    }
    // a package: "<name>-<version>/src/lib.rs"
    match file.rfind("/src/") {
        Some(i) => &file[file[..i].rfind('/').map_or(0, |k| k + 1)..],
        None => file.rsplit('/').next().unwrap_or(file),
    }
}

/// The frames of a backtrace with short source files.
fn backtrace(text: &str) -> String {
    let short = |line: &str| match line.split_once(" at ") {
        Some((space, file)) if space.trim().is_empty() => format!("{space} at {}", source(file)),
        _ => line.to_string(),
    };
    text.lines().map(short).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_text_keeps_the_code_and_loses_the_values() {
        for (text, want) in [
            ("called `Option::unwrap()` on a `None` value", None),
            ("index out of bounds: the len is 3 but the index is 7", None),
            (
                "called `Result::unwrap()` on an `Err` value: Bad { name: \"Emma \\\"x\\\" y\" }",
                Some("called `Result::unwrap()` on an `Err` value: Bad { name: \"<removed>\" }"),
            ),
            (
                "end byte index 1 is not a char boundary; it is inside 'ä' of `ä Emmas Reich`",
                Some("end byte index 1 is not a char boundary; it is inside 'ä' of `<removed>`"),
            ),
            ("open \"Emma", Some("open \"<removed>")),
        ] {
            assert_eq!(code_only(text), want.unwrap_or(text));
        }
    }

    #[test]
    fn source_files_have_no_build_folder() {
        for (file, want) in [
            ("/home/anna/terrane/crates/a/src/b.rs", "crates/a/src/b.rs"),
            ("crates/a/src/b.rs", "crates/a/src/b.rs"),
            ("/rustc/0a1b/library/core/src/x.rs", "library/core/src/x.rs"),
            (
                "/home/anna/.cargo/registry/src/i-1/egui-0.3/src/ui.rs",
                "egui-0.3/src/ui.rs",
            ),
            ("/home/anna/x.rs", "x.rs"),
        ] {
            assert_eq!(source(file), want);
        }
        let trace = "  0: a::b\n      at /home/anna/terrane/crates/a/src/b.rs:1:2\n  1: main";
        assert_eq!(
            backtrace(trace),
            "  0: a::b\n      at crates/a/src/b.rs:1:2\n  1: main"
        );
    }
}
