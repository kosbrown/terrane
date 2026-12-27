//! Where the update comes from: GitHub through the system's `curl`, or a local folder in tests.
//!
//! **Why curl and not a Rust HTTPS crate.** The check is one small request and at most two
//! downloads. A Rust client brings a TLS library, its C or assembly crypto and a copy of the
//! root certificates into the app: many more crates to list in `THIRD-PARTY.md`, and
//! certificates that grow old with the binary. `curl` is on nearly every Linux desktop, uses the
//! certificates and the proxy settings of the system, gets its security fixes from the system,
//! and adds nothing to the libraries the programs link to (glibc only). Without `curl` the
//! check at start says nothing, and Help > Check for updates says that curl is not installed.
//!
//! Every request is HTTPS only (redirects too), checks the certificate, reads no `.curlrc`, and
//! has time and size limits. It sends the fixed User-Agent [`USER_AGENT`] and nothing about the
//! user, the version or the project.

#[cfg(any(test, debug_assertions))]
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

/// The newest release of the public repository; GitHub leaves out drafts and pre-releases.
pub const LATEST_URL: &str = "https://api.github.com/repos/kosbrown/terrane/releases/latest";
/// The User-Agent of every request (GitHub refuses requests without one).
pub const USER_AGENT: &str = "Terrane";
/// Names a folder that takes the place of GitHub (`latest.json` and the release files), in
/// tests and debug builds only.
#[cfg(any(test, debug_assertions))]
pub const SOURCE_ENV: &str = "TERRANE_UPDATE_SOURCE";

/// Largest answer of the check, in bytes (release texts are at most about 125 kB).
pub const MAX_ANSWER: u64 = 2 << 20;
/// Largest release file, in bytes (the 1.0.0 package has 34 MB).
pub const MAX_FILE: u64 = 1 << 30;
/// Largest `.sha256` file, in bytes.
pub const MAX_CHECKSUM: u64 = 4096;

/// Seconds for the whole check, and for the checksum file.
const SMALL_SECONDS: u32 = 30;
/// Seconds for a whole download.
const FILE_SECONDS: u32 = 3600;
/// How often a running download is looked at.
const POLL: Duration = Duration::from_millis(100);

/// Why a download ended without a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The user stopped it, or the app closes.
    Cancelled,
    /// It failed, with the reason in plain words.
    Failed(String),
}

impl From<&str> for Stop {
    fn from(reason: &str) -> Self {
        Stop::Failed(reason.to_string())
    }
}

/// What the worker and the window share during a download.
#[derive(Debug, Default)]
pub struct Progress {
    cancel: AtomicBool,
    percent: AtomicU32,
}

impl Progress {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn percent(&self) -> u32 {
        self.percent.load(Ordering::Relaxed)
    }
    /// `Err(Cancelled)` once the user stopped it.
    pub fn check(&self) -> Result<(), Stop> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(Stop::Cancelled)
        } else {
            Ok(())
        }
    }
    fn set(&self, done: u64, total: u64) {
        let percent = (done.min(total) * 100).checked_div(total).unwrap_or(0);
        self.percent.store(percent as u32, Ordering::Relaxed);
    }
}

/// Where releases come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// GitHub, with this `curl` program.
    GitHub { curl: PathBuf },
    /// A folder with `latest.json` and the release files (tests and debug builds).
    #[cfg(any(test, debug_assertions))]
    Folder(PathBuf),
}

impl Source {
    /// GitHub, or in tests and debug builds the folder named by [`SOURCE_ENV`].
    pub fn from_process() -> Self {
        #[cfg(any(test, debug_assertions))]
        if let Some(dir) = std::env::var_os(SOURCE_ENV).filter(|d| !d.is_empty()) {
            return Source::Folder(dir.into());
        }
        Source::GitHub {
            curl: "curl".into(),
        }
    }

    /// Whether this is the real thing (false: nothing outside the app may be opened).
    pub fn is_real(&self) -> bool {
        matches!(self, Source::GitHub { .. })
    }

    /// GitHub's description of the newest release (JSON).
    pub fn latest(&self) -> Result<Vec<u8>, String> {
        match self {
            Source::GitHub { curl } => curl_answer(curl, LATEST_URL),
            #[cfg(any(test, debug_assertions))]
            Source::Folder(dir) => std::fs::read(dir.join("latest.json"))
                .map_err(|_| "there is no connection to GitHub".to_string()),
        }
    }

    /// Write the file at `url` to the new file `to` (at most `limit` bytes). `size` is the size
    /// the release names; with it, `progress` counts the percent.
    pub fn fetch(
        &self,
        url: &str,
        to: &Path,
        limit: u64,
        size: Option<u64>,
        progress: &Progress,
    ) -> Result<(), Stop> {
        match self {
            Source::GitHub { curl } => curl_file(curl, url, to, limit, size, progress),
            #[cfg(any(test, debug_assertions))]
            Source::Folder(dir) => {
                let name = url.rsplit('/').next().unwrap_or_default();
                copy_file(&dir.join(name), to, limit, size, progress)
            }
        }
    }
}

/// `curl` with the options of every request. `-q` comes first: it keeps the user's `.curlrc`
/// (which could add headers or turn checks off) out.
fn command(curl: &Path, url: &str, limit: u64, seconds: u32) -> Command {
    let mut c = Command::new(curl);
    c.args(["-q", "--silent", "--show-error", "--fail", "--location"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args(["--tlsv1.2", "--max-redirs", "5", "--connect-timeout", "15"])
        .args(["--speed-limit", "500", "--speed-time", "30"])
        .arg("--max-time")
        .arg(seconds.to_string())
        .arg("--max-filesize")
        .arg(limit.to_string())
        .args(["--user-agent", USER_AGENT])
        .args(["--url", url])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    c
}

fn start(mut c: Command) -> Result<Child, String> {
    c.spawn().map_err(|e| match e.kind() {
        ErrorKind::NotFound => "curl is not installed".to_string(),
        _ => "curl does not start".to_string(),
    })
}

/// The plain words for an exit code of curl (`man curl`, "EXIT CODES").
fn reason(code: Option<i32>) -> &'static str {
    match code {
        Some(5..=7) => "there is no connection to GitHub",
        Some(28) => "GitHub did not answer in time",
        Some(22) => "GitHub answered with an error",
        Some(35 | 51 | 53 | 54 | 58..=60 | 66 | 77 | 80 | 82 | 83 | 90 | 91) => {
            "the secure connection failed"
        }
        Some(63) => "the file is too large",
        Some(23) => "the files cannot be written",
        _ => "the download stopped before its end",
    }
}

fn curl_answer(curl: &Path, url: &str) -> Result<Vec<u8>, String> {
    let mut c = command(curl, url, MAX_ANSWER, SMALL_SECONDS);
    c.args(["--header", "Accept: application/vnd.github+json"])
        .stdout(Stdio::piped());
    let mut child = start(c)?;
    let mut answer = Vec::new();
    let read = match child.stdout.take() {
        Some(out) => out.take(MAX_ANSWER + 1).read_to_end(&mut answer),
        None => Ok(0),
    };
    if read.is_err() || answer.len() as u64 > MAX_ANSWER {
        stop(&mut child);
        return Err(reason(Some(63)).into());
    }
    match child.wait() {
        Ok(s) if s.success() => Ok(answer),
        Ok(s) => Err(reason(s.code()).into()),
        Err(_) => Err(reason(None).into()),
    }
}

fn curl_file(
    curl: &Path,
    url: &str,
    to: &Path,
    limit: u64,
    size: Option<u64>,
    progress: &Progress,
) -> Result<(), Stop> {
    let seconds = if limit <= MAX_CHECKSUM {
        SMALL_SECONDS
    } else {
        FILE_SECONDS
    };
    let mut c = command(curl, url, limit, seconds);
    c.arg("--output").arg(to).stdout(Stdio::null());
    let mut child = start(c).map_err(Stop::Failed)?;
    loop {
        let status = match child.try_wait() {
            Ok(s) => s,
            Err(_) => {
                stop(&mut child);
                return Err(reason(None).into());
            }
        };
        let done = std::fs::metadata(to).map_or(0, |m| m.len());
        // older versions of curl only honour --max-filesize when the server names the size
        if done > limit {
            stop(&mut child);
            return Err(reason(Some(63)).into());
        }
        if let Some(size) = size {
            progress.set(done, size);
        }
        match status {
            Some(s) if s.success() => return Ok(()),
            Some(s) => return Err(reason(s.code()).into()),
            None => {}
        }
        if let Err(e) = progress.check() {
            stop(&mut child);
            return Err(e);
        }
        std::thread::sleep(POLL);
    }
}

/// End a child process of ours and collect it.
fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// The folder source's download: a copy in pieces, with progress and cancel as for curl.
#[cfg(any(test, debug_assertions))]
fn copy_file(
    from: &Path,
    to: &Path,
    limit: u64,
    size: Option<u64>,
    progress: &Progress,
) -> Result<(), Stop> {
    use std::io::Write;
    let mut from = File::open(from).map_err(|_| Stop::from(reason(Some(22))))?;
    let mut to = File::create_new(to).map_err(|_| Stop::from(reason(Some(23))))?;
    let mut buffer = vec![0u8; 64 << 10];
    let mut done = 0u64;
    loop {
        progress.check()?;
        let n = from
            .read(&mut buffer)
            .map_err(|_| Stop::from(reason(None)))?;
        if n == 0 {
            return Ok(());
        }
        done += n as u64;
        if done > limit {
            return Err(reason(Some(63)).into());
        }
        to.write_all(&buffer[..n])
            .map_err(|_| Stop::from(reason(Some(23))))?;
        if let Some(size) = size {
            progress.set(done, size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::testing::program;

    fn args(c: &Command) -> Vec<String> {
        c.get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn every_request_is_https_only_limited_and_says_nothing_about_the_user() {
        let c = command(Path::new("curl"), LATEST_URL, 10, 30);
        let a = args(&c);
        assert_eq!(a[0], "-q", "no .curlrc: must be the first argument");
        for pair in [
            ["--proto", "=https"],
            ["--proto-redir", "=https"],
            ["--max-filesize", "10"],
            ["--max-time", "30"],
            ["--connect-timeout", "15"],
            ["--user-agent", "Terrane"],
            ["--url", LATEST_URL],
        ] {
            assert!(a.windows(2).any(|w| w == pair), "{pair:?} in {a:?}");
        }
        let text = a.join(" ");
        assert!(!text.contains("--insecure") && !a.contains(&"-k".to_string()));
        assert!(!text.contains(env!("CARGO_PKG_VERSION")), "{text}");
    }

    #[test]
    fn a_missing_curl_is_named() {
        let s = Source::GitHub {
            curl: "/nonexistent/curl".into(),
        };
        assert_eq!(s.latest().unwrap_err(), "curl is not installed");
        let d = tempfile::tempdir().unwrap();
        let r = s.fetch(
            "https://github.com/x",
            &d.path().join("f"),
            10,
            None,
            &Progress::default(),
        );
        assert_eq!(r, Err("curl is not installed".into()));
    }

    /// A stand-in for curl that writes `text` to its `--output` file (or stdout), then runs
    /// `then`.
    fn fake_curl(dir: &Path, text: &str, then: &str) -> Source {
        let curl = program(
            dir,
            "curl",
            &format!(
                "out=/dev/stdout\nwhile [ $# -gt 0 ]; do\n  \
                 [ \"$1\" = --output ] && out=$2\n  shift\ndone\n\
                 printf '%s' '{text}' > \"$out\"\n{then}\n"
            ),
        );
        Source::GitHub { curl }
    }

    #[test]
    fn answers_and_errors_of_curl_come_back() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(fake_curl(d.path(), "{}", "").latest().unwrap(), b"{}");
        for (code, want) in [
            (6, "there is no connection to GitHub"),
            (22, "GitHub answered with an error"),
            (28, "GitHub did not answer in time"),
            (60, "the secure connection failed"),
            (18, "the download stopped before its end"),
        ] {
            let s = fake_curl(d.path(), "", &format!("exit {code}"));
            assert_eq!(s.latest().unwrap_err(), want);
        }
    }

    #[test]
    fn an_interrupted_an_endless_and_a_cancelled_download_stop() {
        let d = tempfile::tempdir().unwrap();
        let (url, to) = ("https://github.com/x", d.path().join("f"));
        let p = Progress::default();
        let cut = fake_curl(d.path(), "half", "exit 18");
        assert_eq!(
            cut.fetch(url, &to, 100, Some(8), &p),
            Err("the download stopped before its end".into())
        );
        assert_eq!(p.percent(), 50);
        let endless = fake_curl(d.path(), "0123456789", "exec sleep 60");
        assert_eq!(
            endless.fetch(url, &to, 5, None, &p),
            Err("the file is too large".into())
        );
        p.cancel();
        assert_eq!(
            endless.fetch(url, &to, 100, None, &p),
            Err(Stop::Cancelled),
            "without waiting for curl"
        );
    }
}
