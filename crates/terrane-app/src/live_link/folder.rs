//! Step 1 of the live link: export to a watched folder.
//!
//! Every frame writes two data files and then the manifest, each through a temporary file in
//! the same folder and a rename (`terrane_core::io::common::write_file_atomic`), so a reader
//! never sees a half-written file:
//!
//! - `terrane-live-<generation>.height.f32`: heights in metres, f32 little endian, north first;
//! - `terrane-live-<generation>.color.png`: 8-bit sRGB RGBA PNG (only when there is a colour);
//! - `terrane-live.json`: the frame header plus `height_file` and `color_file`, written last.
//!
//! The data files carry the generation in their names, so the manifest never points at a file
//! of another frame. The files of the frame before the current one stay (a reader may be loading
//! them now); older ones are removed.

use std::path::{Path, PathBuf};

use serde::Serialize;
use terrane_core::io::common::write_file_atomic;
use terrane_core::io::image_out::write_png_rgba8;

use super::frame::{Frame, FrameHeader};

/// File name of the manifest the add-on watches.
pub const MANIFEST_NAME: &str = "terrane-live.json";

/// Start of every data file name.
const DATA_PREFIX: &str = "terrane-live-";

/// End of a height file name.
const HEIGHT_SUFFIX: &str = ".height.f32";

/// End of a colour file name.
const COLOR_SUFFIX: &str = ".color.png";

/// The manifest: the frame header and the names of its files (relative to the folder).
#[derive(Debug, Serialize)]
struct Manifest<'a> {
    #[serde(flatten)]
    header: &'a FrameHeader,
    height_file: String,
    color_file: Option<String>,
}

/// Write `frame` into `folder` (created when missing). Returns the manifest's path.
pub fn export(folder: &Path, frame: &Frame) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder)
        .map_err(|e| format!("cannot create the folder {}: {e}", folder.display()))?;
    let generation = frame.header.generation;
    let height_file = data_name(generation, HEIGHT_SUFFIX);
    write(folder, &height_file, &frame.height_bytes())?;
    let color_file = match &frame.color {
        Some(rgba) => {
            let name = data_name(generation, COLOR_SUFFIX);
            let mut png = Vec::new();
            write_png_rgba8(&mut png, frame.header.width, frame.header.height, rgba)
                .map_err(|e| e.to_string())?;
            write(folder, &name, &png)?;
            Some(name)
        }
        None => None,
    };
    let manifest = Manifest {
        header: &frame.header,
        height_file,
        color_file,
    };
    let json = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    write(folder, MANIFEST_NAME, &json)?;
    remove_old_frames(folder, generation);
    Ok(folder.join(MANIFEST_NAME))
}

fn data_name(generation: u64, suffix: &str) -> String {
    format!("{DATA_PREFIX}{generation}{suffix}")
}

fn write(folder: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    write_file_atomic(&folder.join(name), bytes).map_err(|e| e.to_string())
}

/// The generation of a data file name, `None` for other files.
fn generation_of(name: &str) -> Option<u64> {
    let rest = name.strip_prefix(DATA_PREFIX)?;
    let number = rest
        .strip_suffix(HEIGHT_SUFFIX)
        .or_else(|| rest.strip_suffix(COLOR_SUFFIX))?;
    number.parse().ok()
}

/// Remove the data files of every frame before the one that came before `current`. Errors are
/// ignored: an old file that stays does no harm.
fn remove_old_frames(folder: &Path, current: u64) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut generations: Vec<u64> = Vec::new();
    let mut files: Vec<(u64, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        if let Some(g) = name.to_str().and_then(generation_of) {
            generations.push(g);
            files.push((g, entry.path()));
        }
    }
    let previous = generations.into_iter().filter(|g| *g < current).max();
    for (g, path) in files {
        if g < current && Some(g) != previous {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_link::frame::tests::snapshot;

    fn frame(generation: u64, with_color: bool) -> Frame {
        let mut s = snapshot(with_color);
        s.generation = generation;
        Frame::from_snapshot(&s).expect("frame")
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .expect("dir")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn the_manifest_names_complete_files_of_its_own_frame() {
        let dir = tempfile::tempdir().expect("tempdir");
        let manifest = export(dir.path(), &frame(4, true)).expect("export");
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&manifest).expect("read")).expect("json");
        assert_eq!(json["generation"], 4);
        assert_eq!(json["height_file"], "terrane-live-4.height.f32");
        assert_eq!(json["color_file"], "terrane-live-4.color.png");
        let heights = std::fs::read(dir.path().join("terrane-live-4.height.f32")).expect("read");
        assert_eq!(
            heights.len() as u64,
            json["height_bytes"].as_u64().expect("bytes")
        );
        let png = image::open(dir.path().join("terrane-live-4.color.png")).expect("png");
        assert_eq!((png.width(), png.height()), (3, 2));
        // no temporary file is left behind
        assert_eq!(
            names(dir.path()),
            [
                "terrane-live-4.color.png",
                "terrane-live-4.height.f32",
                "terrane-live.json"
            ]
        );
    }

    #[test]
    fn the_previous_frame_stays_and_older_frames_go() {
        let dir = tempfile::tempdir().expect("tempdir");
        for g in [1, 2, 3] {
            export(dir.path(), &frame(g, false)).expect("export");
        }
        assert_eq!(
            names(dir.path()),
            [
                "terrane-live-2.height.f32",
                "terrane-live-3.height.f32",
                "terrane-live.json"
            ]
        );
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join(MANIFEST_NAME)).expect("read"))
                .expect("json");
        assert_eq!(json["color_file"], serde_json::Value::Null);
    }

    #[test]
    fn other_files_in_the_folder_are_never_touched() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("terrane-live-notes.txt"), b"mine").expect("write");
        std::fs::write(dir.path().join("terrane-live-x.height.f32"), b"mine").expect("write");
        for g in [5, 6, 7] {
            export(dir.path(), &frame(g, false)).expect("export");
        }
        let n = names(dir.path());
        assert!(n.contains(&"terrane-live-notes.txt".to_string()));
        assert!(n.contains(&"terrane-live-x.height.f32".to_string()));
    }

    #[test]
    fn a_reader_during_many_exports_never_sees_a_partial_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        export(dir.path(), &frame(1, true)).expect("export");
        let path = dir.path().to_path_buf();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reader_stop = stop.clone();
        let reader = std::thread::spawn(move || {
            let mut checked = 0;
            while !reader_stop.load(std::sync::atomic::Ordering::Relaxed) {
                let bytes = std::fs::read(path.join(MANIFEST_NAME)).expect("the manifest exists");
                let json: serde_json::Value =
                    serde_json::from_slice(&bytes).expect("a complete manifest");
                let file = path.join(json["height_file"].as_str().expect("name"));
                if let Ok(h) = std::fs::read(file) {
                    assert_eq!(
                        h.len() as u64,
                        json["height_bytes"].as_u64().expect("bytes")
                    );
                    checked += 1;
                }
            }
            checked
        });
        for g in 2..200 {
            export(dir.path(), &frame(g, true)).expect("export");
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let checked = reader.join().expect("reader");
        assert!(checked > 0, "the reader read complete frames");
    }
}
