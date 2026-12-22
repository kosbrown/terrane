//! The build journal: append-only JSON lines, resume after a crash or cancel (plan 2.5
//! "Journal and resume", 2.10).
//!
//! Owner: B2. `journal.jsonl` sits in the scratch folder of a build. Every record is one line
//! with a tag `t`:
//!
//! | `t` | written | fields |
//! |---|---|---|
//! | `start` | when a build or resume starts | build key, backend of every node, device, policy |
//! | `tile` | after a tile is in the store | layer, tile indices, blake3 of the values |
//! | `invalidate` | before layers are computed again (GPU fallback, backend change) | layers |
//! | `fallback` | a GPU kernel failed for good | node, old and new backend, tiles, action |
//! | `driver_change` | a resume on another adapter or driver was accepted | old and new device |
//! | `stopped`, `cancelled`, `complete` | at the end | reason |
//!
//! A line is written with one `write` call and flushed, so a killed process leaves at most one
//! torn last line, which the reader skips. The hash covers the tile's f32 values, so a resume
//! verifies a stored tile by reading it back ([`tile_hash`]).

use crate::build::plan::DeviceInfo;
use crate::field::Field;
use crate::graph::NodeId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

/// File name of the journal in the scratch folder.
pub const JOURNAL_NAME: &str = "journal.jsonl";
/// Format version of the `start` record.
pub const JOURNAL_VERSION: u32 = 1;

/// One record of the journal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Record {
    Start {
        version: u32,
        key: String,
        /// Backend tag of every node by node id (`cpu` or `gpu/<kv>/<device>`). Keys are
        /// strings: internally tagged records cannot read integer map keys.
        backends: BTreeMap<String, String>,
        device: Option<DeviceInfo>,
        policy: String,
        tiles: u64,
        resumed: bool,
    },
    Tile {
        layer: String,
        tx: u32,
        ty: u32,
        blake3: String,
    },
    Invalidate {
        layers: Vec<String>,
        reason: String,
    },
    Fallback {
        node: NodeId,
        from: String,
        to: String,
        /// Finished tiles that depend on the node.
        tiles: u64,
        /// `recompute` or `stop`.
        action: String,
    },
    DriverChange {
        old: Option<DeviceInfo>,
        new: Option<DeviceInfo>,
    },
    Stopped {
        reason: String,
    },
    Cancelled,
    Complete,
}

/// The backends of a `start` record from node ids.
pub fn backends_record(b: &BTreeMap<NodeId, String>) -> BTreeMap<String, String> {
    b.iter()
        .map(|(id, t)| (id.0.to_string(), t.clone()))
        .collect()
}

/// blake3 of a tile's shape and f32 values (little endian), hex.
pub fn tile_hash(f: &Field) -> String {
    let mut h = blake3::Hasher::new();
    h.update(&f.w().to_le_bytes());
    h.update(&f.h().to_le_bytes());
    h.update(&[f.channels]);
    for v in f.data() {
        h.update(&v.to_le_bytes());
    }
    h.finalize().to_hex().to_string()
}

/// What a journal says after replaying every record.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JournalState {
    /// The build key of the first `start` record.
    pub key: Option<String>,
    /// Backends of the last `start` record, updated by `fallback` records.
    pub backends: BTreeMap<NodeId, String>,
    /// Devices in order of `start` and `driver_change` records (repeats removed).
    pub devices: Vec<DeviceInfo>,
    pub policy: Option<String>,
    /// Finished tiles: `(layer, tx, ty) -> blake3`, without invalidated layers.
    pub tiles: BTreeMap<(String, u32, u32), String>,
    pub fallbacks: Vec<Record>,
    pub starts: u32,
    pub complete: bool,
    pub stopped: Option<String>,
    /// Lines that could not be read (a torn last line).
    pub skipped_lines: u32,
}

impl JournalState {
    fn apply(&mut self, r: Record) {
        match r {
            Record::Start {
                key,
                backends,
                device,
                policy,
                ..
            } => {
                self.key.get_or_insert(key);
                self.backends = backends
                    .into_iter()
                    .filter_map(|(id, b)| Some((NodeId(id.parse().ok()?), b)))
                    .collect();
                self.push_device(device);
                self.policy = Some(policy);
                self.starts += 1;
                self.complete = false;
                self.stopped = None;
            }
            Record::Tile {
                layer,
                tx,
                ty,
                blake3,
            } => {
                self.tiles.insert((layer, tx, ty), blake3);
            }
            Record::Invalidate { layers, .. } => {
                let gone: BTreeSet<String> = layers.into_iter().collect();
                self.tiles.retain(|(l, _, _), _| !gone.contains(l));
            }
            Record::Fallback { node, ref to, .. } => {
                self.backends.insert(node, to.clone());
                self.fallbacks.push(r);
            }
            Record::DriverChange { new, .. } => self.push_device(new),
            Record::Stopped { reason } => self.stopped = Some(reason),
            Record::Cancelled => {}
            Record::Complete => self.complete = true,
        }
    }

    fn push_device(&mut self, d: Option<DeviceInfo>) {
        if let Some(d) = d
            && self.devices.last() != Some(&d)
        {
            self.devices.push(d);
        }
    }

    /// The device of the last start or accepted driver change.
    pub fn device(&self) -> Option<&DeviceInfo> {
        self.devices.last()
    }

    /// The finished tiles of one layer.
    pub fn tiles_of<'a>(&'a self, layer: &'a str) -> impl Iterator<Item = ([u32; 2], &'a str)> {
        self.tiles
            .iter()
            .filter(move |((l, _, _), _)| l == layer)
            .map(|((_, x, y), h)| ([*x, *y], h.as_str()))
    }
}

/// Read a journal. A missing file is an empty state; unreadable lines are counted and skipped.
pub fn read(path: &Path) -> std::io::Result<JournalState> {
    let mut st = JournalState::default();
    let f = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(st),
        Err(e) => return Err(e),
    };
    for line in BufReader::new(f).lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Record>(&line) {
            Ok(r) => st.apply(r),
            Err(_) => st.skipped_lines += 1,
        }
    }
    Ok(st)
}

/// An open journal for appending.
pub struct Journal {
    path: PathBuf,
    file: File,
}

impl Journal {
    /// Open (or create) the journal in `dir` for appending. A torn last line is ended first so
    /// the next record starts on its own line.
    pub fn open(dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(JOURNAL_NAME);
        let torn = std::fs::read(&path)
            .map(|b| b.last().is_some_and(|&c| c != b'\n'))
            .unwrap_or(false);
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        if torn {
            file.write_all(b"\n")?;
        }
        Ok(Self { path, file })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Append one record (one `write` call, then flush).
    pub fn append(&mut self, r: &Record) -> std::io::Result<()> {
        let mut line = serde_json::to_vec(r).map_err(std::io::Error::other)?;
        line.push(b'\n');
        self.file.write_all(&line)?;
        self.file.flush()
    }

    /// Append and force the record to disk (start and end records).
    pub fn append_synced(&mut self, r: &Record) -> std::io::Result<()> {
        self.append(r)?;
        self.file.sync_data()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::field::FieldKind;
    use crate::region::Region;

    fn start(key: &str, device: Option<DeviceInfo>) -> Record {
        Record::Start {
            version: JOURNAL_VERSION,
            key: key.into(),
            backends: [("1".to_string(), "cpu".to_string())].into(),
            device,
            policy: "CpuOnly".into(),
            tiles: 4,
            resumed: false,
        }
    }

    fn tile(layer: &str, tx: u32, h: &str) -> Record {
        Record::Tile {
            layer: layer.into(),
            tx,
            ty: 0,
            blake3: h.into(),
        }
    }

    #[test]
    fn replay_applies_every_record() {
        let tmp = tempfile::tempdir().unwrap();
        let dev = |h: &str| DeviceInfo {
            adapter: "a".into(),
            driver: "d".into(),
            hash: h.into(),
        };
        let mut j = Journal::open(tmp.path()).unwrap();
        j.append_synced(&start("k", Some(dev("1")))).unwrap();
        j.append(&tile("a", 0, "h0")).unwrap();
        j.append(&tile("b", 0, "h1")).unwrap();
        j.append(&tile("a", 1, "h2")).unwrap();
        j.append(&Record::Invalidate {
            layers: vec!["a".into()],
            reason: "gpu".into(),
        })
        .unwrap();
        j.append(&Record::Fallback {
            node: NodeId(1),
            from: "gpu/1/00".into(),
            to: "cpu".into(),
            tiles: 2,
            action: "recompute".into(),
        })
        .unwrap();
        j.append(&Record::DriverChange {
            old: Some(dev("1")),
            new: Some(dev("2")),
        })
        .unwrap();
        j.append_synced(&Record::Complete).unwrap();
        let st = read(j.path()).unwrap();
        assert_eq!(st.key.as_deref(), Some("k"));
        assert_eq!(st.tiles.len(), 1);
        assert_eq!(st.tiles_of("b").collect::<Vec<_>>(), vec![([0, 0], "h1")]);
        assert_eq!(st.backends[&NodeId(1)], "cpu");
        assert_eq!(st.devices.len(), 2);
        assert_eq!(st.device().unwrap().hash, "2");
        assert!(st.complete && st.stopped.is_none());
        assert_eq!(st.fallbacks.len(), 1);
    }

    #[test]
    fn a_torn_last_line_is_skipped_and_ended() {
        let tmp = tempfile::tempdir().unwrap();
        let mut j = Journal::open(tmp.path()).unwrap();
        j.append(&start("k", None)).unwrap();
        j.append(&tile("a", 0, "h0")).unwrap();
        drop(j);
        let p = tmp.path().join(JOURNAL_NAME);
        let mut f = OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(br#"{"t":"tile","layer":"a","tx":1,"#).unwrap();
        drop(f);
        let st = read(&p).unwrap();
        assert_eq!((st.tiles.len(), st.skipped_lines), (1, 1));
        let mut j = Journal::open(tmp.path()).unwrap();
        j.append(&tile("a", 2, "h2")).unwrap();
        let st = read(&p).unwrap();
        assert_eq!((st.tiles.len(), st.skipped_lines), (2, 1));
        assert_eq!(
            read(&tmp.path().join("none")).unwrap(),
            JournalState::default()
        );
    }

    #[test]
    fn tile_hash_covers_values_and_shape() {
        let r = Region::on_grid(1.0, 0, 0, 4, 2);
        let a = Field::from_fn(FieldKind::Height, r, |x, _, _| x as f32);
        let mut b = a.clone();
        assert_eq!(tile_hash(&a), tile_hash(&b));
        b.data_mut()[3] = f32::from_bits(b.data()[3].to_bits() + 1);
        assert_ne!(tile_hash(&a), tile_hash(&b));
        let c = Field::from_fn(
            FieldKind::Height,
            Region::on_grid(1.0, 0, 0, 2, 4),
            |_, _, _| 0.0,
        );
        let d = Field::from_fn(
            FieldKind::Height,
            Region::on_grid(1.0, 0, 0, 4, 2),
            |_, _, _| 0.0,
        );
        assert_ne!(tile_hash(&c), tile_hash(&d));
    }
}
