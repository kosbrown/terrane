//! Installs a newer release for the current user, never with raised rights.
//!
//! What happens depends on how the running program was installed ([`Install`]):
//!
//! - **tar.gz package:** the new package is made ready in a hidden staging folder next to the
//!   present one, then gets its name with one rename. The present folder stays. When the present
//!   package was installed with `install.sh` (its link or menu entry points here), the
//!   `install.sh` of the new package runs too; if that fails, the old one puts its links back and
//!   the new folder goes away again. When the old program starts again later (from a shortcut of
//!   the user), its next update finds that folder by [`MARK`] and downloads nothing.
//! - **AppImage:** the new file is made ready in a staging folder next to the present one, then
//!   takes its place with one rename.
//! - **Anything else** (a build from source, a folder that cannot be written, a layout this code
//!   does not know, a program run by root): nothing is installed; the caller opens the release
//!   page. The same when the release has no file for this install.
//!
//! Before the rename the SHA-256 is checked against the release's `.sha256` file and the new
//! program must answer `--version`. The checksum comes from the same place as the file, so it
//! finds damaged downloads; that the files are the project's rests on HTTPS and GitHub.
//! Everything up to the rename lives in the staging folder, which is removed on every way out.

use std::fs::{self, File, Permissions};
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use semver::Version;
use sha2::{Digest, Sha256};

use super::release::{Asset, Release, parse_checksum};
use super::source::{MAX_CHECKSUM, MAX_FILE, Progress, Reason, Source, Stop};
use super::unpack::{bad_package, unpack, write_error};

/// Start of the staging folder's name; the process id follows.
const STAGING: &str = ".terrane-update-";
/// File in a package folder that an update made: the SHA-256 of its archive.
const MARK: &str = ".terrane-update";
/// File in a package folder where `install.sh` lists the prefixes it linked the package into.
const PREFIX_LIST: &str = ".install-prefixes";
/// How many folders of one version are looked at (`name`, `name-2`, ...).
const MAX_FOLDERS: u32 = 100;
/// Files and folders that make a folder a Terrane package.
const PACKAGE_FILES: [&str; 5] = [
    "bin/terrane",
    "bin/terrane-app",
    "install.sh",
    "share/applications/terrane.desktop",
    "assets/templates",
];
/// How long the new program may take to answer `--version`.
const START_TIME: Duration = Duration::from_secs(60);
/// Variables the AppImage's start sets for the program inside it; they name the old image.
pub const APP_IMAGE_VARS: [&str; 5] = ["APPIMAGE", "APPDIR", "ARGV0", "OWD", "TERRANE_ASSETS"];

/// How the running program was installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Install {
    /// The package folder, and the prefixes `install.sh` linked it into.
    Package {
        root: PathBuf,
        prefixes: Vec<PathBuf>,
    },
    /// The AppImage file.
    AppImage(PathBuf),
    /// Not one that is updated here.
    Other,
}

/// What [`Install::detect`] looks at.
#[derive(Clone, Debug, Default)]
pub struct Surroundings {
    /// The running program, links resolved.
    pub exe: Option<PathBuf>,
    pub app_image: Option<PathBuf>,
    pub app_dir: Option<PathBuf>,
    pub home: Option<PathBuf>,
    /// The folders of `PATH`.
    pub path: Vec<PathBuf>,
    /// The effective user id.
    pub user: Option<u32>,
}

impl Surroundings {
    pub fn from_process() -> Self {
        let var = |name| std::env::var_os(name).map(PathBuf::from);
        Self {
            exe: std::env::current_exe().ok(),
            app_image: var("APPIMAGE"),
            app_dir: var("APPDIR"),
            home: var("HOME"),
            path: std::env::var_os("PATH")
                .map(|p| std::env::split_paths(&p).collect())
                .unwrap_or_default(),
            user: fs::metadata("/proc/self").ok().map(|m| m.uid()),
        }
    }
}

impl Install {
    pub fn detect(s: &Surroundings) -> Install {
        let user = match s.user {
            Some(u) if u != 0 => u,
            _ => return Install::Other,
        };
        let Some(exe) = s.exe.as_ref().and_then(|e| e.canonicalize().ok()) else {
            return Install::Other;
        };
        if let Some(file) = app_image(s, &exe) {
            return Install::AppImage(file);
        }
        let Some(root) = package_root(&exe) else {
            return Install::Other;
        };
        let prefixes = linked_prefixes(&root, s);
        let is_own = |p: &PathBuf| fs::metadata(p.join("bin")).is_ok_and(|m| m.uid() == user);
        if !prefixes.iter().all(is_own) {
            // links that another user (root) made: this user cannot change them
            return Install::Other;
        }
        Install::Package { root, prefixes }
    }

    /// The release file this install needs, and its checksum file.
    fn assets<'a>(&self, release: &'a Release) -> Option<(&'a Asset, &'a Asset)> {
        let file = release.asset(&self.asset_name(release)?)?;
        Some((file, release.asset(&format!("{}.sha256", file.name))?))
    }

    fn asset_name(&self, release: &Release) -> Option<String> {
        match self {
            Install::Package { .. } => Some(format!("{}.tar.gz", release.package_name())),
            Install::AppImage(_) => Some(release.app_image_name()),
            Install::Other => None,
        }
    }

    /// Whether `release` has every file for an update of this install. A release that is still
    /// being made has none.
    pub fn is_ready(&self, release: &Release) -> bool {
        *self == Install::Other || self.assets(release).is_some()
    }
}

/// The AppImage that `exe` runs from. `APPIMAGE` alone is not enough: a terminal that is an
/// AppImage itself passes its own on to every program it starts.
fn app_image(s: &Surroundings, exe: &Path) -> Option<PathBuf> {
    let dir = s.app_dir.as_ref()?.canonicalize().ok()?;
    if exe != dir.join("usr/bin/terrane-app") {
        return None;
    }
    let file = s.app_image.as_ref()?.canonicalize().ok()?;
    file.is_file().then_some(file)
}

/// The package folder of `exe` (`<root>/bin/terrane-app`).
fn package_root(exe: &Path) -> Option<PathBuf> {
    let root = exe.parent()?.parent()?;
    (exe == root.join("bin/terrane-app") && is_package(root)).then(|| root.to_path_buf())
}

fn is_package(root: &Path) -> bool {
    PACKAGE_FILES.iter().all(|f| root.join(f).exists())
}

/// The prefixes whose link or menu entry, made by `install.sh`, points to the package `root`.
/// Looked at are those in the package's [`PREFIX_LIST`], `~/.local`, and those with their `bin`
/// folder on `PATH` (the list can be missing).
fn linked_prefixes(root: &Path, s: &Surroundings) -> Vec<PathBuf> {
    let program = root.join("bin/terrane-app");
    let is_ours = |p: PathBuf| p.canonicalize().is_ok_and(|p| p == program);
    let home = s.home.as_ref().map(|h| h.join(".local"));
    let on_path = s
        .path
        .iter()
        .filter(|p| p.ends_with("bin"))
        .filter_map(|p| p.parent().map(Path::to_path_buf));
    let list = fs::read_to_string(root.join(PREFIX_LIST)).unwrap_or_default();
    let listed = list.lines().map(PathBuf::from).filter(|p| p.is_absolute());
    let is_linked = |prefix: &PathBuf| {
        let link = prefix.join("bin/terrane-app");
        let entry = prefix.join("share/applications/terrane.desktop");
        (link.is_symlink() && is_ours(link))
            || fs::read_to_string(entry)
                .ok()
                .and_then(|t| menu_entry_program(&t))
                .is_some_and(is_ours)
    };
    let mut found = Vec::new();
    for prefix in listed.chain(home).chain(on_path).filter(is_linked) {
        let prefix = prefix.canonicalize().unwrap_or(prefix);
        if !found.contains(&prefix) {
            found.push(prefix);
        }
    }
    found
}

/// The program of a menu entry that `install.sh` wrote: the quoted path of its `Exec` line, with
/// the escapes of the Exec key taken back in the opposite order.
fn menu_entry_program(entry: &str) -> Option<PathBuf> {
    let exec = entry.lines().find_map(|l| l.strip_prefix("Exec=\""))?;
    let text = exec.replace("%%", "%").replace("\\\\", "\\");
    let mut path = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(path.into()),
            '\\' => path.push(chars.next()?),
            c => path.push(c),
        }
    }
    None
}

/// What an update did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    /// The new version is in place; start this.
    Installed(Restart),
    /// Nothing was changed; the user installs from the release page.
    OpenPage,
}

/// The program to start after the app has closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Restart {
    pub program: PathBuf,
    pub app_image: bool,
}

impl Restart {
    /// The command, without the variables of the old AppImage.
    pub fn command(&self) -> Command {
        let mut c = Command::new(&self.program);
        if self.app_image {
            for v in APP_IMAGE_VARS {
                c.env_remove(v);
            }
        }
        c
    }
}

/// Download `release`, check it and put it in place. After an error nothing has changed.
pub fn install(
    install: &Install,
    release: &Release,
    source: &Source,
    progress: &Progress,
) -> Result<Done, Stop> {
    let parent = match install {
        Install::Package { root: at, .. } | Install::AppImage(at) => at.parent(),
        Install::Other => None,
    };
    let (Some(parent), Some((asset, sum))) = (parent, install.assets(release)) else {
        return Ok(Done::OpenPage);
    };
    let staging = match Staging::new(parent) {
        Ok(s) => s,
        Err(e) if e.kind() == ErrorKind::StorageFull => return Err(write_error(e)),
        // a folder this user cannot write to
        Err(_) => return Ok(Done::OpenPage),
    };
    let want = checksum(asset, sum, source, &staging, progress)?;
    if let Install::Package { root, prefixes } = install
        && let Some(there) = installed_before(parent, release, &want, &staging, progress)?
    {
        return link_package(&there, root, prefixes);
    }
    let file = download(asset, &want, source, &staging, progress)?;
    match install {
        Install::Package { root, prefixes } => {
            let new = place_package(&file, release, &want, parent, &staging, progress)?;
            let done = link_package(&new, root, prefixes);
            if done.is_err() {
                let _ = fs::remove_dir_all(&new);
            }
            done
        }
        Install::AppImage(old) => place_app_image(&file, release, old, progress),
        Install::Other => Ok(Done::OpenPage),
    }
}

/// The checksum of `asset`, from the release file `sum`.
fn checksum(
    asset: &Asset,
    sum: &Asset,
    source: &Source,
    staging: &Staging,
    progress: &Progress,
) -> Result<[u8; 32], Stop> {
    let sum_file = staging.0.join("checksum");
    source.fetch(&sum.url, &sum_file, MAX_CHECKSUM, None, progress)?;
    let sum = fs::read_to_string(&sum_file)
        .ok()
        .and_then(|t| parse_checksum(&t, &asset.name))
        .ok_or_else(|| Reason::Damaged.because("the checksum of the release cannot be read"))?;
    Ok(sum)
}

/// Fetch `asset` into the staging folder and compare its checksum with `want`.
fn download(
    asset: &Asset,
    want: &[u8; 32],
    source: &Source,
    staging: &Staging,
    progress: &Progress,
) -> Result<PathBuf, Stop> {
    let file = staging.0.join("download");
    source.fetch(&asset.url, &file, MAX_FILE, Some(asset.size), progress)?;
    let have = sha256(&file, progress)?;
    if have != *want {
        return Err(Reason::Damaged
            .because("the checksum of the download is wrong")
            .into());
    }
    Ok(file)
}

fn sha256(file: &Path, progress: &Progress) -> Result<[u8; 32], Stop> {
    let unreadable = |e: io::Error| Reason::Damaged.because(format!("cannot be read: {e}"));
    let mut f = File::open(file).map_err(unreadable)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        progress.check()?;
        let n = f.read(&mut buffer).map_err(unreadable)?;
        if n == 0 {
            return Ok(hash.finalize().into());
        }
        hash.update(&buffer[..n]);
    }
}

/// The name of the package folder number `n` of one version: `name`, `name-2`, `name-3` ...
fn folder_name(name: &str, n: u32) -> String {
    match n {
        1 => name.to_string(),
        n => format!("{name}-{n}"),
    }
}

/// The folder in `parent` where an earlier update put exactly this release (the archive with the
/// checksum `want`), when its program still starts. Only a folder of this user counts: in a
/// shared place like /tmp another user could make one.
fn installed_before(
    parent: &Path,
    release: &Release,
    want: &[u8; 32],
    staging: &Staging,
    progress: &Progress,
) -> Result<Option<PathBuf>, Stop> {
    let user = fs::metadata(&staging.0).map_err(write_error)?.uid();
    let name = release.package_name();
    for n in 1..=MAX_FOLDERS {
        let dir = parent.join(folder_name(&name, n));
        let is_same = fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir() && m.uid() == user)
            && is_package(&dir)
            && fs::read_to_string(dir.join(MARK)).is_ok_and(|t| t.trim() == hex(want));
        if !is_same {
            continue;
        }
        let program = dir.join("bin/terrane");
        match must_start(
            Command::new(program).arg("--version"),
            &release.version,
            progress,
        ) {
            Ok(()) => return Ok(Some(dir)),
            Err(Stop::Cancelled) => return Err(Stop::Cancelled),
            Err(Stop::Failed(_)) => {} // damaged since then: download again
        }
    }
    Ok(None)
}

fn hex(sum: &[u8; 32]) -> String {
    sum.iter().map(|b| format!("{b:02x}")).collect()
}

/// Unpack and check the package, then give it its name in `parent`.
fn place_package(
    archive: &Path,
    release: &Release,
    sum: &[u8; 32],
    parent: &Path,
    staging: &Staging,
    progress: &Progress,
) -> Result<PathBuf, Stop> {
    let name = release.package_name();
    unpack(archive, &staging.0, &name, progress)?;
    let ready = staging.0.join(&name);
    if !is_package(&ready) {
        return Err(bad_package().into());
    }
    must_start(
        Command::new(ready.join("bin/terrane")).arg("--version"),
        &release.version,
        progress,
    )?;
    fs::write(ready.join(MARK), hex(sum) + "\n").map_err(write_error)?;
    progress.check()?;
    let new = rename_to_free_name(&ready, parent, &name).map_err(write_error)?;
    sync_folder(parent);
    Ok(new)
}

/// Point the links and menu entries of the package `old` in `prefixes` to the package `new`. After
/// an error all of them point to `old` again.
fn link_package(new: &Path, old: &Path, prefixes: &[PathBuf]) -> Result<Done, Stop> {
    for (i, prefix) in prefixes.iter().enumerate() {
        if !run_install_sh(new, prefix) {
            for p in &prefixes[..=i] {
                run_install_sh(old, p);
            }
            return Err(Reason::CannotWrite
                .because("the links and the menu entry cannot be changed")
                .into());
        }
    }
    Ok(Done::Installed(Restart {
        program: new.join("bin/terrane-app"),
        app_image: false,
    }))
}

/// Move the folder `from` into `parent` as `name`, or `name-2`, `name-3` ... when a folder with
/// that name is there (one the user unpacked, or the running one). Never replaces a folder with
/// files in it: rename(2) refuses that.
fn rename_to_free_name(from: &Path, parent: &Path, name: &str) -> io::Result<PathBuf> {
    let mut n = 1;
    loop {
        let to = parent.join(folder_name(name, n));
        match fs::rename(from, &to) {
            Ok(()) => return Ok(to),
            Err(e) if n < MAX_FOLDERS && to.symlink_metadata().is_ok() => {
                let _ = e; // the name is taken
                n += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

fn run_install_sh(package: &Path, prefix: &Path) -> bool {
    Command::new("/bin/sh")
        .arg(package.join("install.sh"))
        .env("PREFIX", prefix)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn place_app_image(
    file: &Path,
    release: &Release,
    old: &Path,
    progress: &Progress,
) -> Result<Done, Stop> {
    // the rights of the present file, and always executable for its owner
    let mode = fs::metadata(old).map_or(0o755, |m| m.permissions().mode() & 0o777);
    fs::set_permissions(file, Permissions::from_mode(mode | 0o700)).map_err(write_error)?;
    File::open(file)
        .and_then(|f| f.sync_all())
        .map_err(write_error)?;
    let restart = Restart {
        program: old.to_path_buf(),
        app_image: true,
    };
    let new = Restart {
        program: file.to_path_buf(),
        app_image: true,
    };
    must_start(
        new.command().args(["terrane", "--version"]),
        &release.version,
        progress,
    )?;
    progress.check()?;
    fs::rename(file, old).map_err(write_error)?;
    if let Some(dir) = old.parent() {
        sync_folder(dir);
    }
    Ok(Done::Installed(restart))
}

/// Run the new program with `--version`: it must start here (glibc, processor) and be `version`.
fn must_start(c: &mut Command, version: &Version, progress: &Progress) -> Result<(), Stop> {
    let bad = || Stop::from(Reason::DoesNotStart.because("--version gives no good answer"));
    c.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut tries = 0;
    let mut child = loop {
        match c.spawn() {
            Ok(child) => break child,
            // another thread's child still holds the file that was just written
            Err(e) if e.kind() == ErrorKind::ExecutableFileBusy && tries < 50 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => return Err(bad()),
        }
    };
    let end = Instant::now() + START_TIME;
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < end && progress.check().is_ok() => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                progress.check()?;
                return Err(bad());
            }
        }
    };
    let mut text = String::new();
    if let Some(out) = child.stdout.take() {
        let _ = out.take(4096).read_to_string(&mut text);
    }
    let version = version.to_string();
    if ok && text.split_whitespace().any(|w| w == version) {
        Ok(())
    } else {
        Err(bad())
    }
}

/// Make a rename in `dir` last through a power cut (best effort).
fn sync_folder(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

/// The hidden folder where a new version is made ready; removed when dropped.
#[derive(Debug)]
struct Staging(PathBuf);

impl Staging {
    fn new(parent: &Path) -> io::Result<Self> {
        remove_old_staging(parent);
        let dir = parent.join(format!("{STAGING}{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Remove staging folders whose process no longer runs (a crash or power cut during an update).
fn remove_old_staging(parent: &Path) {
    let own = std::process::id();
    for e in fs::read_dir(parent).into_iter().flatten().flatten() {
        let name = e.file_name();
        let pid = name
            .to_str()
            .and_then(|n| n.strip_prefix(STAGING))
            .and_then(|n| n.parse::<u32>().ok());
        if let Some(pid) = pid
            && (pid == own || !Path::new("/proc").join(pid.to_string()).exists())
        {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::testing::{Entry, answer, package, program, tar_gz};

    /// A user id that is not root (the tests may run as root); the file checks compare with the
    /// owner of the files, see [`Bench::surroundings`].
    const USER: u32 = 1000;

    /// An installed version 1.0.0 in `apps/`, a source folder with a release 1.1.0, a home.
    struct Bench {
        dir: tempfile::TempDir,
        root: PathBuf,
        new_root: PathBuf,
    }

    fn arch_name(v: &str) -> String {
        format!("terrane-{v}-linux-{}", std::env::consts::ARCH)
    }

    fn image_name(v: &str) -> String {
        format!("Terrane-{v}-{}.AppImage", std::env::consts::ARCH)
    }

    impl Bench {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            for d in ["apps", "home", "source"] {
                fs::create_dir(dir.path().join(d)).unwrap();
            }
            let base = dir.path().canonicalize().unwrap();
            let apps = base.join("apps");
            let archive = base.join("old.tar.gz");
            fs::write(
                &archive,
                tar_gz(&package(&arch_name("1.0.0"), "1.0.0").entries()),
            )
            .unwrap();
            unpack(&archive, &apps, &arch_name("1.0.0"), &Progress::default()).unwrap();
            let b = Self {
                root: apps.join(arch_name("1.0.0")),
                new_root: apps.join(arch_name("1.1.0")),
                dir,
            };
            b.publish(
                &format!("{}.tar.gz", arch_name("1.1.0")),
                &tar_gz(&package(&arch_name("1.1.0"), "1.1.0").entries()),
            );
            b
        }

        fn path(&self, p: &str) -> PathBuf {
            self.dir.path().canonicalize().unwrap().join(p)
        }

        fn source_file(&self, name: &str) -> PathBuf {
            self.path("source").join(name)
        }

        /// Put a release file and its checksum into the source folder.
        fn publish(&self, name: &str, bytes: &[u8]) {
            fs::write(self.path("source").join(name), bytes).unwrap();
            let hex: String = Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            let sum = format!("{hex}  {name}\n");
            fs::write(self.path("source").join(format!("{name}.sha256")), sum).unwrap();
        }

        /// The release 1.1.0 with the files of the source folder.
        fn release(&self) -> Release {
            let files: Vec<(String, u64)> = fs::read_dir(self.path("source"))
                .unwrap()
                .map(|e| {
                    let e = e.unwrap();
                    let name = e.file_name().into_string().unwrap();
                    (name, e.metadata().unwrap().len())
                })
                .collect();
            let files: Vec<(&str, u64)> = files.iter().map(|(n, s)| (n.as_str(), *s)).collect();
            Release::parse(&answer("1.1.0", &files)).unwrap()
        }

        fn surroundings(&self) -> Surroundings {
            Surroundings {
                exe: Some(self.root.join("bin/terrane-app")),
                home: Some(self.path("home")),
                user: Some(USER),
                ..Default::default()
            }
        }

        fn package(&self, prefixes: &[&Path]) -> Install {
            Install::Package {
                root: self.root.clone(),
                prefixes: prefixes.iter().map(|p| p.to_path_buf()).collect(),
            }
        }

        fn run(&self, i: &Install) -> Result<Done, Stop> {
            self.run_with(i, &Progress::default())
        }

        fn run_with(&self, i: &Install, progress: &Progress) -> Result<Done, Stop> {
            let source = Source::Folder(self.path("source"));
            install(i, &self.release(), &source, progress)
        }

        /// The names in `apps/`, sorted.
        fn apps(&self) -> Vec<String> {
            let mut v: Vec<String> = fs::read_dir(self.path("apps"))
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            v.sort();
            v
        }

        /// After a failure: only the old version, and it still starts.
        fn assert_unchanged(&self) {
            assert_eq!(self.apps(), [arch_name("1.0.0")]);
            must_start(
                Command::new(self.root.join("bin/terrane")).arg("--version"),
                &Version::new(1, 0, 0),
                &Progress::default(),
            )
            .unwrap();
        }
    }

    #[test]
    fn a_package_update_puts_a_new_folder_next_to_the_old_one() {
        let b = Bench::new();
        let i = b.package(&[]);
        assert!(i.is_ready(&b.release()));
        let p = Progress::default();
        let done = b.run_with(&i, &p).unwrap();
        assert_eq!(
            done,
            Done::Installed(Restart {
                program: b.new_root.join("bin/terrane-app"),
                app_image: false
            })
        );
        assert_eq!(p.percent(), 100);
        assert_eq!(b.apps(), [arch_name("1.0.0"), arch_name("1.1.0")]);
        assert!(is_package(&b.root) && is_package(&b.new_root));
        assert_eq!(
            fs::read_dir(b.path("home")).unwrap().count(),
            0,
            "install.sh did not run"
        );
    }

    /// The old program starts again, from a shortcut of the user, and updates again.
    #[test]
    fn a_second_update_of_the_old_program_uses_the_folder_that_is_there() {
        let b = Bench::new();
        let i = b.package(&[]);
        let tar = format!("{}.tar.gz", arch_name("1.1.0"));
        let first = b.run(&i).unwrap();
        // without its file, a download would fail
        let bytes = fs::read(b.path("source").join(&tar)).unwrap();
        fs::write(b.path("source").join(&tar), "").unwrap();
        assert_eq!(b.run(&i), Ok(first));
        assert_eq!(b.apps(), [arch_name("1.0.0"), arch_name("1.1.0")]);
        // a linked package gets its links too
        let prefix = b.path("home/.local");
        assert!(run_install_sh(&b.root, &prefix));
        b.run(&b.package(&[&prefix])).unwrap();
        assert_eq!(
            fs::read_link(prefix.join("bin/terrane-app")).unwrap(),
            b.new_root.join("bin/terrane-app")
        );
        // a folder that no longer starts is not used, and not replaced
        fs::write(b.source_file(&tar), bytes).unwrap();
        fs::write(b.new_root.join("bin/terrane"), "").unwrap();
        let second = b.path("apps").join(format!("{}-2", arch_name("1.1.0")));
        let done = b.run(&i).unwrap();
        assert!(matches!(done, Done::Installed(r) if r.program.starts_with(&second)));
    }

    #[test]
    fn a_folder_that_no_update_made_is_left_alone() {
        let b = Bench::new();
        // the user unpacked something there; it can be incomplete
        fs::create_dir_all(b.new_root.join("bin")).unwrap();
        let second = b.path("apps").join(format!("{}-2", arch_name("1.1.0")));
        for _ in 0..2 {
            let done = b.run(&b.package(&[])).unwrap();
            assert!(matches!(done, Done::Installed(r) if r.program.starts_with(&second)));
        }
        assert_eq!(b.apps().len(), 3, "{:?}", b.apps());
        assert_eq!(fs::read_dir(b.new_root.join("bin")).unwrap().count(), 0);
    }

    #[test]
    fn a_prefix_that_is_not_on_path_is_found_and_linked_again() {
        let b = Bench::new();
        let (one, two) = (b.path("home/my apps"), b.path("home/.local"));
        // relative, as a user can type it
        let ok = Command::new("/bin/sh")
            .arg(b.root.join("install.sh"))
            .env("PREFIX", "my apps")
            .current_dir(b.path("home"))
            .stdout(Stdio::null())
            .status();
        assert!(ok.unwrap().success());
        assert!(run_install_sh(&b.root, &two));
        assert!(run_install_sh(&b.root, &two));
        let list = fs::read_to_string(b.root.join(PREFIX_LIST)).unwrap();
        assert_eq!(list.lines().count(), 2, "{list}");
        let prefixes = linked_prefixes(&b.root, &b.surroundings());
        assert_eq!(prefixes, [one.clone(), two.clone()]);
        b.run(&b.package(&[&one, &two])).unwrap();
        for prefix in [one, two] {
            assert_eq!(
                fs::read_link(prefix.join("bin/terrane-app")).unwrap(),
                b.new_root.join("bin/terrane-app")
            );
        }
        assert!(linked_prefixes(&b.root, &b.surroundings()).is_empty());
    }

    #[test]
    fn a_package_that_install_sh_linked_is_linked_again() {
        let b = Bench::new();
        let prefix = b.path("home/.local");
        assert!(run_install_sh(&b.root, &prefix));
        let link = prefix.join("bin/terrane-app");
        assert_eq!(
            fs::read_link(&link).unwrap(),
            b.root.join("bin/terrane-app")
        );
        assert_eq!(
            linked_prefixes(&b.root, &b.surroundings()),
            std::slice::from_ref(&prefix)
        );
        b.run(&b.package(&[&prefix])).unwrap();
        assert_eq!(
            fs::read_link(&link).unwrap(),
            b.new_root.join("bin/terrane-app")
        );
        let entry = fs::read_to_string(prefix.join("share/applications/terrane.desktop")).unwrap();
        assert_eq!(
            menu_entry_program(&entry),
            Some(b.new_root.join("bin/terrane-app"))
        );
        assert!(linked_prefixes(&b.root, &b.surroundings()).is_empty());
    }

    #[test]
    fn a_failing_install_sh_leaves_the_old_links() {
        let b = Bench::new();
        let prefix = b.path("home/.local");
        assert!(run_install_sh(&b.root, &prefix));
        let mut p = package(&arch_name("1.1.0"), "1.1.0");
        // fails half way, after the first link
        p.install_sh =
            "mkdir -p \"$PREFIX/bin\"\nln -sf /nowhere \"$PREFIX/bin/terrane-app\"\nexit 1\n"
                .into();
        b.publish(
            &format!("{}.tar.gz", arch_name("1.1.0")),
            &tar_gz(&p.entries()),
        );
        assert_eq!(
            b.run(&b.package(&[&prefix])),
            Err(Reason::CannotWrite
                .because("the links and the menu entry cannot be changed")
                .into())
        );
        b.assert_unchanged();
        assert_eq!(
            fs::read_link(prefix.join("bin/terrane-app")).unwrap(),
            b.root.join("bin/terrane-app")
        );
    }

    #[test]
    fn a_failed_update_changes_nothing() {
        let tar = format!("{}.tar.gz", arch_name("1.1.0"));
        let sum = format!("{tar}.sha256");
        type Damage<'a> = &'a dyn Fn(&Bench);
        let no_start = "--version gives no good answer";
        let cases: [(Reason, &str, Damage<'_>); 5] = [
            (
                Reason::Damaged,
                "the checksum of the download is wrong",
                &|b| {
                    let f = b.path("source").join(&tar);
                    let mut bytes = fs::read(&f).unwrap();
                    *bytes.last_mut().unwrap() ^= 1;
                    fs::write(&f, bytes).unwrap();
                },
            ),
            (
                Reason::Damaged,
                "the checksum of the download is wrong",
                &|b| {
                    // the download ended early
                    let f = b.path("source").join(&tar);
                    let bytes = fs::read(&f).unwrap();
                    fs::write(&f, &bytes[..bytes.len() / 2]).unwrap();
                },
            ),
            (
                Reason::Damaged,
                "the checksum of the release cannot be read",
                &|b| {
                    fs::write(b.path("source").join(&sum), "none").unwrap();
                },
            ),
            (Reason::Damaged, "the package is not valid", &|b| {
                b.publish(&tar, &tar_gz(&[Entry::File("../evil", b"", 0o755)]));
            }),
            (Reason::DoesNotStart, no_start, &|b| {
                // the right name, another program
                let p = package(&arch_name("1.1.0"), "1.0.9");
                b.publish(&tar, &tar_gz(&p.entries()));
            }),
        ];
        for (reason, detail, damage) in cases {
            let b = Bench::new();
            damage(&b);
            assert_eq!(b.run(&b.package(&[])), Err(reason.because(detail).into()));
            b.assert_unchanged();
        }
        // a release without the file or its checksum: the page
        for missing in [&tar, &sum] {
            let b = Bench::new();
            fs::remove_file(b.path("source").join(missing)).unwrap();
            assert_eq!(b.run(&b.package(&[])), Ok(Done::OpenPage), "{missing}");
            b.assert_unchanged();
        }
        let b = Bench::new();
        let p = Progress::default();
        p.cancel();
        assert_eq!(b.run_with(&b.package(&[]), &p), Err(Stop::Cancelled));
        b.assert_unchanged();
    }

    #[test]
    fn a_release_without_its_files_is_not_ready() {
        let b = Bench::new();
        let empty = Release::parse(&answer("1.1.0", &[])).unwrap();
        assert!(!b.package(&[]).is_ready(&empty));
        assert!(!Install::AppImage("/x".into()).is_ready(&b.release()));
        assert!(Install::Other.is_ready(&empty), "it needs no file");
    }

    #[test]
    fn an_app_image_is_replaced_in_place() {
        let b = Bench::new();
        let version = |v: &str| format!("#!/bin/sh\n[ \"$1\" = terrane ] && echo terrane {v}\n");
        let old = b.path("apps").join("My Terrane.AppImage");
        fs::write(&old, version("1.0.0")).unwrap();
        fs::set_permissions(&old, Permissions::from_mode(0o700)).unwrap();
        let i = Install::AppImage(old.clone());
        b.publish(&image_name("1.1.0"), version("1.0.0").as_bytes());
        assert_eq!(
            b.run(&i),
            Err(Reason::DoesNotStart
                .because("--version gives no good answer")
                .into())
        );
        assert_eq!(fs::read_to_string(&old).unwrap(), version("1.0.0"));
        b.publish(&image_name("1.1.0"), version("1.1.0").as_bytes());
        assert_eq!(
            b.run(&i),
            Ok(Done::Installed(Restart {
                program: old.clone(),
                app_image: true
            }))
        );
        assert_eq!(fs::read_to_string(&old).unwrap(), version("1.1.0"));
        assert_eq!(fs::metadata(&old).unwrap().mode() & 0o777, 0o700);
        assert_eq!(b.apps(), ["My Terrane.AppImage", &arch_name("1.0.0")]);
    }

    #[test]
    fn a_folder_that_cannot_be_written_opens_the_page() {
        let b = Bench::new();
        // /proc refuses new folders for every user, root too
        let i = Install::Package {
            root: "/proc/terrane".into(),
            prefixes: Vec::new(),
        };
        assert_eq!(b.run(&i), Ok(Done::OpenPage));
        assert_eq!(b.run(&Install::Other), Ok(Done::OpenPage));
    }

    #[test]
    fn each_kind_of_install_is_known() {
        let b = Bench::new();
        let s = b.surroundings();
        assert_eq!(Install::detect(&s), b.package(&[]));
        // through a link, as install.sh makes it
        let link = b.path("home/link");
        std::os::unix::fs::symlink(b.root.join("bin/terrane-app"), &link).unwrap();
        let linked = Surroundings {
            exe: Some(link),
            ..s.clone()
        };
        assert_eq!(Install::detect(&linked), b.package(&[]));
        // root, or nobody knows who
        for user in [Some(0), None] {
            let s = Surroundings { user, ..s.clone() };
            assert_eq!(Install::detect(&s), Install::Other);
        }
        // a build from source, and a package with a part missing
        let build = program(b.dir.path(), "terrane-app", "");
        let built = Surroundings {
            exe: Some(build),
            ..s.clone()
        };
        assert_eq!(Install::detect(&built), Install::Other);
        fs::remove_file(b.root.join("install.sh")).unwrap();
        assert_eq!(Install::detect(&s), Install::Other);
        assert_eq!(Install::detect(&Surroundings::default()), Install::Other);
    }

    #[test]
    fn links_of_another_user_are_left_alone() {
        let b = Bench::new();
        let prefix = b.path("opt");
        assert!(run_install_sh(&b.root, &prefix));
        let owner = fs::metadata(prefix.join("bin")).unwrap().uid();
        let s = Surroundings {
            path: vec!["/usr/bin".into(), prefix.join("bin")],
            user: Some(owner + 1),
            ..b.surroundings()
        };
        assert_eq!(linked_prefixes(&b.root, &s), std::slice::from_ref(&prefix));
        assert_eq!(Install::detect(&s), Install::Other);
        // only the menu entry is left
        fs::remove_file(prefix.join("bin/terrane-app")).unwrap();
        assert_eq!(linked_prefixes(&b.root, &s), [prefix]);
    }

    #[test]
    fn an_app_image_is_known_by_its_own_folder_only() {
        let b = Bench::new();
        let dir = b.path("home/mount");
        fs::create_dir_all(dir.join("usr/bin")).unwrap();
        let exe = program(&dir.join("usr/bin"), "terrane-app", "");
        let file = b.path("apps").join(image_name("1.0.0"));
        fs::write(&file, "").unwrap();
        let s = Surroundings {
            exe: Some(exe),
            app_image: Some(file.clone()),
            app_dir: Some(dir),
            ..b.surroundings()
        };
        assert_eq!(Install::detect(&s), Install::AppImage(file));
        // the package, started from a terminal that is an AppImage
        let inside = Surroundings {
            exe: b.surroundings().exe,
            ..s.clone()
        };
        assert_eq!(Install::detect(&inside), b.package(&[]));
        let gone = Surroundings {
            app_image: Some("/nonexistent".into()),
            ..s
        };
        assert_eq!(Install::detect(&gone), Install::Other);
    }

    #[test]
    fn menu_entries_with_odd_paths_are_read() {
        // the escapes of install.sh for the path /a b/100%/$x/"q"/back\slash
        let entry =
            "[Desktop Entry]\nExec=\"/a b/100%%/\\\\$x/\\\\\"q\\\\\"/back\\\\\\\\slash\" %f\n";
        assert_eq!(
            menu_entry_program(entry),
            Some("/a b/100%/$x/\"q\"/back\\slash".into())
        );
        assert_eq!(menu_entry_program("Exec=terrane-app %f"), None);
        assert_eq!(menu_entry_program("Exec=\"/a"), None);
    }

    #[test]
    fn staging_folders_of_dead_processes_go_away() {
        let d = tempfile::tempdir().unwrap();
        let dead = d.path().join(format!("{STAGING}4294967295"));
        let alive = d.path().join(format!("{STAGING}1"));
        let other = d.path().join(format!("{STAGING}notes"));
        for p in [&dead, &alive, &other] {
            fs::create_dir(p).unwrap();
        }
        let s = Staging::new(d.path()).unwrap();
        assert!(s.0.is_dir());
        drop(s);
        assert!(!dead.exists());
        assert!(alive.exists() && other.exists());
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_restart_forgets_the_old_app_image() {
        let removed = |app_image| {
            let r = Restart {
                program: "/x".into(),
                app_image,
            };
            r.command().get_envs().filter(|(_, v)| v.is_none()).count()
        };
        assert_eq!(removed(true), APP_IMAGE_VARS.len());
        assert_eq!(removed(false), 0);
    }
}
