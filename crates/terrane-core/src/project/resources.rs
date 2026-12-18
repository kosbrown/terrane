//! Document resources: the store, revisions, hashes and the files in `name.assets/` (plan 2.3,
//! 2.8).
//!
//! Owner: E6.
//!
//! A [`ResourceStore`] maps [`ResourceId`]s to shared [`Resource`] values. Every entry has a
//! name, a [`ResourceKind`], a revision (starts at 1, goes up by one on every change of content,
//! and is part of the evaluator's cache keys) and a blake3 hash of its canonical content.
//! [`ResourceStore::table`] gives the evaluator's [`ResourceTable`].
//!
//! Files: each resource is one file in the project's assets folder, named
//! `r<id>-<first 16 hex digits of the hash>.<ext>`, so an unchanged resource is never written
//! again and a changed one never overwrites the file an older project version refers to until
//! the save has finished. Extensions: `.tfield` (fields, below), `.tpaint` (paint layers,
//! [`crate::paint`]), `.bin` (bytes), `.txt` (text), `.json` (JSON).
//!
//! `.tfield` (version 1, little endian): magic `TRNFIELD`, u32 version, u32 header length H,
//! H bytes of JSON `{"kind", "unit", "channels", "region"}`, u64 length C, C bytes of zstd of the
//! f32 values (row-major, channels interleaved, row 0 south).
//!
//! Writes are atomic (temporary file in the same folder, fsync, rename). Saves run on the IO
//! threads of [`crate::eval::threads`] through [`ResourceStore::save_assets_on`] (the project
//! file does the same for the whole save, `project::format`).

use crate::data::{Resource, ResourceId};
use crate::eval::request::ResourceTable;
use crate::eval::threads::{IoThreads, IoTicket};
use crate::field::{Field, FieldKind, Unit};
use crate::paint::{PaintLayer, TPAINT_EXT};
use crate::region::Region;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;

/// Magic bytes of a `.tfield` file.
pub const TFIELD_MAGIC: &[u8; 8] = b"TRNFIELD";
/// Version of the `.tfield` layout.
pub const TFIELD_VERSION: u32 = 1;
/// Largest resource file read (4 GiB).
pub const MAX_RESOURCE_FILE_BYTES: u64 = 4 << 30;
/// Largest field a `.tfield` file may declare (values).
pub const MAX_TFIELD_VALUES: u64 = 1 << 30;

/// Errors of the resource store and its files.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum ResourceError {
    #[error("no resource {0:?}")]
    Unknown(ResourceId),
    #[error("resource {0:?} exists already")]
    Exists(ResourceId),
    #[error("{path}: {msg}")]
    Io { path: String, msg: String },
    #[error("resource {id:?} ({file}): {msg}")]
    Corrupt {
        id: ResourceId,
        file: String,
        msg: String,
    },
    #[error("resource {id:?} ({file}): content does not match its hash")]
    HashMismatch { id: ResourceId, file: String },
    #[error("resource encoding: {0}")]
    Encode(String),
    #[error("io thread: {0}")]
    Thread(String),
}

/// What a resource holds; decides the file extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResourceKind {
    Field,
    Paint,
    Bytes,
    Text,
    Json,
}

impl ResourceKind {
    /// The kind of a value. `Resource::Bytes` whose name ends in `.tpaint` is a paint layer.
    pub fn of(r: &Resource) -> Self {
        match r {
            Resource::Field(_) => ResourceKind::Field,
            Resource::Bytes { name, .. } if is_tpaint_name(name) => ResourceKind::Paint,
            Resource::Bytes { .. } => ResourceKind::Bytes,
            Resource::Text(_) => ResourceKind::Text,
            Resource::Json(_) => ResourceKind::Json,
        }
    }

    /// File extension (without the dot).
    pub fn extension(self) -> &'static str {
        match self {
            ResourceKind::Field => "tfield",
            ResourceKind::Paint => TPAINT_EXT,
            ResourceKind::Bytes => "bin",
            ResourceKind::Text => "txt",
            ResourceKind::Json => "json",
        }
    }
}

fn is_tpaint_name(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, e)| e.eq_ignore_ascii_case(TPAINT_EXT))
}

/// What the project file says about one resource.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceMeta {
    pub id: ResourceId,
    /// Name shown to the user (for bytes: the original file name).
    pub name: String,
    pub kind: ResourceKind,
    /// Starts at 1; +1 on every change of content.
    pub revision: u64,
    /// blake3 of the canonical content, 64 hex digits.
    pub hash: String,
    /// Size of the canonical content in bytes.
    pub bytes: u64,
    /// File name in the assets folder.
    pub file: String,
}

impl ResourceMeta {
    /// The file name for an id, kind and hash: `r<id>-<16 hex>.<ext>`.
    pub fn file_name(id: ResourceId, kind: ResourceKind, hash: &str) -> String {
        let short = hash.get(..16).unwrap_or(hash);
        format!("r{}-{}.{}", id.0, short, kind.extension())
    }
}

/// The name a paint layer resource carries after it is read from its file
/// ([`PaintLayer::to_resource`] uses the same name).
pub const PAINT_RESOURCE_NAME: &str = "paint.tpaint";

/// blake3 of the canonical content of a resource, and the content's length in bytes (without
/// the framing). The canonical form is a kind tag, then: for fields the JSON header of `.tfield`
/// and the f32 values (little endian), for paint and bytes the bytes (the name is not content),
/// for text the UTF-8, for JSON the compact JSON text. Every part is length-prefixed.
pub fn hash_resource(r: &Resource) -> Result<(blake3::Hash, u64), ResourceError> {
    let mut h = blake3::Hasher::new();
    let mut n = 0u64;
    let mut put = |b: &[u8], content: bool| {
        h.update(&(b.len() as u64).to_le_bytes());
        h.update(b);
        if content {
            n += b.len() as u64;
        }
    };
    match r {
        Resource::Field(f) => {
            put(b"field", false);
            put(&field_header_json(f)?, false);
            let mut le = Vec::with_capacity(f.data().len() * 4);
            for v in f.data() {
                le.extend_from_slice(&v.to_le_bytes());
            }
            put(&le, true);
        }
        Resource::Bytes { bytes, .. } => {
            put(b"bytes", false);
            put(bytes, true);
        }
        Resource::Text(t) => {
            put(b"text", false);
            put(t.as_bytes(), true);
        }
        Resource::Json(v) => {
            put(b"json", false);
            let j = serde_json::to_vec(v).map_err(|e| ResourceError::Encode(e.to_string()))?;
            put(&j, true);
        }
    }
    Ok((h.finalize(), n))
}

#[derive(Serialize, Deserialize)]
struct FieldHeader {
    kind: FieldKind,
    unit: Unit,
    channels: u8,
    region: Region,
}

fn field_header_json(f: &Field) -> Result<Vec<u8>, ResourceError> {
    serde_json::to_vec(&FieldHeader {
        kind: f.kind,
        unit: f.unit,
        channels: f.channels,
        region: f.region,
    })
    .map_err(|e| ResourceError::Encode(e.to_string()))
}

/// The `.tfield` bytes of a field. The values are written in little-endian order.
pub fn encode_field(f: &Field) -> Result<Vec<u8>, ResourceError> {
    let header = field_header_json(f)?;
    let hlen = u32::try_from(header.len()).map_err(|_| ResourceError::Encode("header".into()))?;
    let mut raw = Vec::with_capacity(f.data().len() * 4);
    for v in f.data() {
        raw.extend_from_slice(&v.to_le_bytes());
    }
    let packed = zstd::bulk::compress(&raw, 3).map_err(|e| ResourceError::Encode(e.to_string()))?;
    let mut out = Vec::with_capacity(24 + header.len() + packed.len());
    out.extend_from_slice(TFIELD_MAGIC);
    out.extend_from_slice(&TFIELD_VERSION.to_le_bytes());
    out.extend_from_slice(&hlen.to_le_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(&(packed.len() as u64).to_le_bytes());
    out.extend_from_slice(&packed);
    Ok(out)
}

/// Reads `.tfield` bytes; every length is checked.
pub fn decode_field(bytes: &[u8]) -> Result<Field, String> {
    let get = |at: usize, n: usize| -> Result<&[u8], String> {
        at.checked_add(n)
            .and_then(|end| bytes.get(at..end))
            .ok_or_else(|| "file is cut off".to_string())
    };
    if get(0, 8)? != TFIELD_MAGIC {
        return Err("not a tfield file (bad magic)".into());
    }
    let u32_at = |at: usize| -> Result<u32, String> {
        let s = get(at, 4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    };
    let version = u32_at(8)?;
    if version == 0 || version > TFIELD_VERSION {
        return Err(format!("tfield version {version} is not supported"));
    }
    let hlen = u32_at(12)? as usize;
    let header: FieldHeader =
        serde_json::from_slice(get(16, hlen)?).map_err(|e| format!("header: {e}"))?;
    let at = 16 + hlen;
    let mut c = [0u8; 8];
    c.copy_from_slice(get(at, 8)?);
    let clen = usize::try_from(u64::from_le_bytes(c)).map_err(|_| "length too large")?;
    let packed = get(at + 8, clen)?;
    if at + 8 + clen != bytes.len() {
        return Err("trailing bytes".into());
    }
    let r = header.region;
    if r.is_empty() || header.channels == 0 {
        return Err("empty region or no channels".into());
    }
    let values = r.pixel_count().saturating_mul(header.channels as u64);
    if values > MAX_TFIELD_VALUES {
        return Err("field too large".into());
    }
    // The frame states its decoded size: check it before `decompress` allocates the full
    // output, so a few corrupt bytes cannot make the reader allocate gigabytes.
    match zstd::zstd_safe::get_frame_content_size(packed) {
        Ok(Some(n)) if n == values * 4 => {}
        Ok(Some(n)) => {
            return Err(format!(
                "values: {n} bytes, the header needs {}",
                values * 4
            ));
        }
        _ => return Err("values: not a zstd frame with a known size".into()),
    }
    let raw =
        zstd::bulk::decompress(packed, values as usize * 4).map_err(|e| format!("values: {e}"))?;
    if raw.len() as u64 != values * 4 {
        return Err("values have the wrong length".into());
    }
    let data: Vec<f32> = raw
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    let f = Field::from_vec(header.kind, r, header.channels, &data).map_err(|e| e.to_string())?;
    Ok(f.with_unit(header.unit))
}

/// The file bytes of a resource.
pub fn encode_resource(r: &Resource) -> Result<Vec<u8>, ResourceError> {
    Ok(match r {
        Resource::Field(f) => encode_field(f)?,
        Resource::Bytes { bytes, .. } => bytes.to_vec(),
        Resource::Text(t) => t.as_bytes().to_vec(),
        Resource::Json(v) => {
            serde_json::to_vec_pretty(v).map_err(|e| ResourceError::Encode(e.to_string()))?
        }
    })
}

/// A resource from its file bytes, its kind and its name. Bytes get `name`; paint layers get
/// [`PAINT_RESOURCE_NAME`].
pub fn decode_resource(kind: ResourceKind, name: &str, bytes: Vec<u8>) -> Result<Resource, String> {
    Ok(match kind {
        ResourceKind::Field => Resource::Field(Arc::new(decode_field(&bytes)?)),
        ResourceKind::Paint => {
            // Checked here so a damaged layer is reported at load, not at evaluation.
            PaintLayer::from_tpaint(&bytes).map_err(|e| e.to_string())?;
            Resource::Bytes {
                name: PAINT_RESOURCE_NAME.to_string(),
                bytes: bytes.into(),
            }
        }
        ResourceKind::Bytes => Resource::Bytes {
            name: name.to_string(),
            bytes: bytes.into(),
        },
        ResourceKind::Text => {
            Resource::Text(String::from_utf8(bytes).map_err(|_| "text is not UTF-8")?)
        }
        ResourceKind::Json => {
            Resource::Json(serde_json::from_slice(&bytes).map_err(|e| format!("json: {e}"))?)
        }
    })
}

fn io_err(p: &Path, e: io::Error) -> ResourceError {
    ResourceError::Io {
        path: p.display().to_string(),
        msg: e.to_string(),
    }
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to `path` atomically: a temporary file in the same folder, fsync, rename, then
/// fsync of the folder (best effort).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let tmp = dir.join(format!(
        ".{}.tmp-{}-{}",
        name.to_string_lossy(),
        std::process::id(),
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let res = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return res;
    }
    if let Ok(d) = std::fs::File::open(&dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Reads a whole file, refusing files larger than `cap` bytes.
pub fn read_capped(path: &Path, cap: u64) -> io::Result<Vec<u8>> {
    let f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    if len > cap {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file has {len} bytes, more than {cap}"),
        ));
    }
    let mut out = Vec::with_capacity(len as usize);
    f.take(cap + 1).read_to_end(&mut out)?;
    if out.len() as u64 > cap {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file grew while read",
        ));
    }
    Ok(out)
}

/// True for names of the form `r<digits>-<16 hex>.<ext>` (files this store wrote).
pub fn is_store_file_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('r') else {
        return false;
    };
    let Some((id, rest)) = rest.split_once('-') else {
        return false;
    };
    let Some((hex, ext)) = rest.split_once('.') else {
        return false;
    };
    !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_digit())
        && hex.len() == 16
        && hex.bytes().all(|b| b.is_ascii_hexdigit())
        && matches!(ext, "tfield" | "tpaint" | "bin" | "txt" | "json")
}

#[derive(Clone, Debug)]
struct Entry {
    meta: ResourceMeta,
    value: Arc<Resource>,
}

/// What [`ResourceStore::save_assets`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssetSaveReport {
    /// Files written.
    pub written: Vec<String>,
    /// Files that were there already with the same name (unchanged content).
    pub kept: Vec<String>,
    /// Old files of this store that no resource refers to any more, removed.
    pub removed: Vec<String>,
    /// Name of the thread that wrote (an IO thread when saved through `save_assets_on`).
    pub thread: Option<String>,
}

/// A problem found while loading the assets; the resource is then listed as missing.
#[derive(Clone, Debug, PartialEq)]
pub struct ResourceProblem {
    pub id: ResourceId,
    pub error: ResourceError,
}

/// The resources of one document.
#[derive(Clone, Debug, Default)]
pub struct ResourceStore {
    entries: BTreeMap<ResourceId, Entry>,
    /// Resources the project lists whose file is missing or damaged: kept so a save writes
    /// their entry back unchanged.
    missing: BTreeMap<ResourceId, ResourceMeta>,
    next_id: u64,
}

impl ResourceStore {
    /// An empty store.
    pub fn new() -> Self {
        Self {
            next_id: 1,
            ..Self::default()
        }
    }

    fn make_meta(
        id: ResourceId,
        name: &str,
        revision: u64,
        r: &Resource,
    ) -> Result<ResourceMeta, ResourceError> {
        let kind = ResourceKind::of(r);
        let (hash, bytes) = hash_resource(r)?;
        let hash = hash.to_hex().to_string();
        Ok(ResourceMeta {
            id,
            name: name.to_string(),
            kind,
            revision,
            file: ResourceMeta::file_name(id, kind, &hash),
            hash,
            bytes,
        })
    }

    fn bump_next(&mut self, id: ResourceId) {
        self.next_id = self.next_id.max(id.0.saturating_add(1)).max(1);
    }

    /// Adds a resource under a new id (revision 1).
    pub fn insert(&mut self, name: &str, r: Resource) -> Result<ResourceId, ResourceError> {
        let mut id = ResourceId(self.next_id.max(1));
        while self.contains(id) {
            id = ResourceId(id.0 + 1);
        }
        self.insert_with_id(id, name, r)?;
        Ok(id)
    }

    /// Adds a resource under a given id (revision 1); errors if the id is taken.
    pub fn insert_with_id(
        &mut self,
        id: ResourceId,
        name: &str,
        r: Resource,
    ) -> Result<(), ResourceError> {
        if self.contains(id) {
            return Err(ResourceError::Exists(id));
        }
        let meta = Self::make_meta(id, name, 1, &r)?;
        self.entries.insert(
            id,
            Entry {
                meta,
                value: Arc::new(r),
            },
        );
        self.bump_next(id);
        Ok(())
    }

    /// Replaces the content of a resource. The revision goes up only if the content changed;
    /// returns whether it did.
    pub fn set(&mut self, id: ResourceId, r: Resource) -> Result<bool, ResourceError> {
        let e = self
            .entries
            .get_mut(&id)
            .ok_or(ResourceError::Unknown(id))?;
        let meta = Self::make_meta(id, &e.meta.name, e.meta.revision, &r)?;
        if meta.hash == e.meta.hash {
            return Ok(false);
        }
        e.meta = ResourceMeta {
            revision: e.meta.revision + 1,
            ..meta
        };
        e.value = Arc::new(r);
        Ok(true)
    }

    /// Applies an `ActionResult::ResourceEdit`: sets the resource if it exists, else adds it
    /// under that id. Returns the previous value (for undo; `None` if it was new).
    pub fn apply_edit(
        &mut self,
        id: ResourceId,
        r: Resource,
    ) -> Result<Option<Arc<Resource>>, ResourceError> {
        match self.get(id) {
            Some(prev) => {
                self.set(id, r)?;
                Ok(Some(prev))
            }
            None => {
                self.missing.remove(&id);
                let name = match &r {
                    Resource::Bytes { name, .. } => name.clone(),
                    _ => format!("resource {}", id.0),
                };
                self.insert_with_id(id, &name, r)?;
                Ok(None)
            }
        }
    }

    /// Renames a resource (no new revision: the name is not content).
    pub fn rename(&mut self, id: ResourceId, name: &str) -> Result<(), ResourceError> {
        let e = self
            .entries
            .get_mut(&id)
            .ok_or(ResourceError::Unknown(id))?;
        e.meta.name = name.to_string();
        Ok(())
    }

    /// Removes a resource; returns its metadata and value.
    pub fn remove(&mut self, id: ResourceId) -> Option<(ResourceMeta, Arc<Resource>)> {
        self.missing.remove(&id);
        self.entries.remove(&id).map(|e| (e.meta, e.value))
    }

    pub fn get(&self, id: ResourceId) -> Option<Arc<Resource>> {
        self.entries.get(&id).map(|e| e.value.clone())
    }

    pub fn meta(&self, id: ResourceId) -> Option<&ResourceMeta> {
        self.entries.get(&id).map(|e| &e.meta)
    }

    /// Revision of a resource (`None` if absent).
    pub fn revision(&self, id: ResourceId) -> Option<u64> {
        self.meta(id).map(|m| m.revision)
    }

    pub fn contains(&self, id: ResourceId) -> bool {
        self.entries.contains_key(&id) || self.missing.contains_key(&id)
    }

    /// Number of loaded resources (not counting missing ones).
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Ids of the loaded resources, ascending.
    pub fn ids(&self) -> Vec<ResourceId> {
        self.entries.keys().copied().collect()
    }

    /// Metadata of the loaded resources, by id.
    pub fn metas(&self) -> impl Iterator<Item = &ResourceMeta> {
        self.entries.values().map(|e| &e.meta)
    }

    /// Resources listed in the project whose file could not be loaded.
    pub fn missing(&self) -> impl Iterator<Item = &ResourceMeta> {
        self.missing.values()
    }

    /// Every entry to write into the project file: loaded and missing, by id.
    pub fn all_metas(&self) -> Vec<ResourceMeta> {
        let mut v: Vec<ResourceMeta> = self.metas().cloned().collect();
        v.extend(self.missing.values().cloned());
        v.sort_by_key(|m| m.id);
        v
    }

    /// The table the evaluator reads (id to revision and value).
    pub fn table(&self) -> ResourceTable {
        let mut t = ResourceTable::new();
        for (id, e) in &self.entries {
            t.insert(*id, e.meta.revision, (*e.value).clone());
        }
        t
    }

    /// A paint layer stored in this store.
    pub fn paint(&self, id: ResourceId) -> Result<PaintLayer, ResourceError> {
        let r = self.get(id).ok_or(ResourceError::Unknown(id))?;
        PaintLayer::from_resource(&r).map_err(|e| ResourceError::Corrupt {
            id,
            file: String::new(),
            msg: e.to_string(),
        })
    }

    /// Writes every loaded resource into `dir` (created if needed) and then removes the files of
    /// this store's naming scheme that no entry refers to ([`ResourceStore::write_assets`], then
    /// [`ResourceStore::prune_assets`]). Other files in the folder are never touched.
    pub fn save_assets(&self, dir: &Path) -> Result<AssetSaveReport, ResourceError> {
        let mut rep = self.write_assets(dir)?;
        rep.removed = self.prune_assets(dir)?;
        Ok(rep)
    }

    /// Writes the files of the loaded resources that are not in `dir` yet. A file whose name
    /// exists is kept: the name holds the content hash.
    pub fn write_assets(&self, dir: &Path) -> Result<AssetSaveReport, ResourceError> {
        let mut rep = AssetSaveReport {
            thread: std::thread::current().name().map(str::to_string),
            ..Default::default()
        };
        if self.entries.is_empty() && !dir.exists() {
            return Ok(rep);
        }
        std::fs::create_dir_all(dir).map_err(|e| io_err(dir, e))?;
        for e in self.entries.values() {
            let p = dir.join(&e.meta.file);
            if std::fs::metadata(&p).is_ok_and(|m| m.is_file()) {
                rep.kept.push(e.meta.file.clone());
                continue;
            }
            let bytes = encode_resource(&e.value)?;
            write_atomic(&p, &bytes).map_err(|er| io_err(&p, er))?;
            rep.written.push(e.meta.file.clone());
        }
        Ok(rep)
    }

    /// Removes files of this store's naming scheme (`r<id>-<hash>.<ext>`) that no entry, loaded
    /// or missing, refers to. Call it only after the project file that refers to the current
    /// files has been written, so a crash never leaves a project pointing at removed files.
    pub fn prune_assets(&self, dir: &Path) -> Result<Vec<String>, ResourceError> {
        let mut removed = Vec::new();
        if !dir.exists() {
            return Ok(removed);
        }
        let wanted: BTreeSet<&str> = self
            .entries
            .values()
            .map(|e| e.meta.file.as_str())
            .chain(self.missing.values().map(|m| m.file.as_str()))
            .collect();
        let rd = std::fs::read_dir(dir).map_err(|e| io_err(dir, e))?;
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if is_store_file_name(&name)
                && !wanted.contains(name.as_str())
                && std::fs::remove_file(ent.path()).is_ok()
            {
                removed.push(name);
            }
        }
        removed.sort();
        Ok(removed)
    }

    /// [`ResourceStore::save_assets`] on an IO thread. The store is cloned (values are shared,
    /// not copied), so the caller may change it at once.
    pub fn save_assets_on(
        &self,
        io: &IoThreads,
        dir: PathBuf,
    ) -> IoTicket<Result<AssetSaveReport, ResourceError>> {
        let snap = self.clone();
        io.submit(move || snap.save_assets(&dir))
    }

    /// Loads the resources listed in `metas` from `dir`. A file that is missing, damaged or
    /// does not match its hash is reported and its entry kept as missing (so it is written back
    /// on save and the nodes using it report an error); loading never fails as a whole.
    pub fn load_assets(dir: &Path, metas: &[ResourceMeta]) -> (Self, Vec<ResourceProblem>) {
        let mut store = Self::new();
        let mut problems = Vec::new();
        for m in metas {
            store.bump_next(m.id);
            match Self::load_one(dir, m) {
                Ok(r) => {
                    store.entries.insert(
                        m.id,
                        Entry {
                            meta: m.clone(),
                            value: Arc::new(r),
                        },
                    );
                }
                Err(error) => {
                    problems.push(ResourceProblem { id: m.id, error });
                    store.missing.insert(m.id, m.clone());
                }
            }
        }
        (store, problems)
    }

    /// A store where every listed resource is missing (a project read without its folder).
    pub fn unloaded(metas: &[ResourceMeta]) -> Self {
        let mut store = Self::new();
        for m in metas {
            store.bump_next(m.id);
            store.missing.insert(m.id, m.clone());
        }
        store
    }

    fn load_one(dir: &Path, m: &ResourceMeta) -> Result<Resource, ResourceError> {
        let corrupt = |msg: String| ResourceError::Corrupt {
            id: m.id,
            file: m.file.clone(),
            msg,
        };
        if m.file.contains('/') || m.file.contains('\\') || m.file.starts_with('.') {
            return Err(corrupt("file name leaves the assets folder".into()));
        }
        let p = dir.join(&m.file);
        let bytes = read_capped(&p, MAX_RESOURCE_FILE_BYTES).map_err(|e| ResourceError::Io {
            path: p.display().to_string(),
            msg: e.to_string(),
        })?;
        let r = decode_resource(m.kind, &m.name, bytes).map_err(corrupt)?;
        let (hash, _) = hash_resource(&r)?;
        if hash.to_hex().as_str() != m.hash {
            return Err(ResourceError::HashMismatch {
                id: m.id,
                file: m.file.clone(),
            });
        }
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::{PaintOp, Stroke};

    fn field() -> Field {
        let r = Region::on_grid(2.0, -3, 5, 7, 4);
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            x as f32 * 1.5 - y as f32 + 0.1
        })
    }

    fn paint() -> Resource {
        let mut l = PaintLayer::new();
        l.push(Stroke::dab(PaintOp::Paint, [3.0, 4.0], 2.0))
            .unwrap();
        l.to_resource().unwrap()
    }

    fn all_kinds() -> Vec<(&'static str, Resource)> {
        vec![
            ("height", Resource::Field(Arc::new(field()))),
            ("strokes", paint()),
            (
                "mesh.obj",
                Resource::Bytes {
                    name: "mesh.obj".into(),
                    bytes: vec![1u8, 2, 3].into(),
                },
            ),
            ("notes", Resource::Text("héllo".into())),
            ("table", Resource::Json(serde_json::json!({"a": [1, 2.5]}))),
        ]
    }

    #[test]
    fn kinds_and_extensions() {
        let kinds: Vec<ResourceKind> = all_kinds()
            .iter()
            .map(|(_, r)| ResourceKind::of(r))
            .collect();
        assert_eq!(
            kinds,
            vec![
                ResourceKind::Field,
                ResourceKind::Paint,
                ResourceKind::Bytes,
                ResourceKind::Text,
                ResourceKind::Json
            ]
        );
        assert_eq!(ResourceKind::Paint.extension(), "tpaint");
        assert_eq!(ResourceKind::Field.extension(), "tfield");
        assert!(is_tpaint_name("x.TPAINT"));
        assert!(!is_tpaint_name("tpaint"));
        let f = ResourceMeta::file_name(ResourceId(12), ResourceKind::Json, "0123456789abcdef0123");
        assert_eq!(f, "r12-0123456789abcdef.json");
        assert!(is_store_file_name(&f));
        for bad in [
            "x12-0123456789abcdef.json",
            "r-0123456789abcdef.json",
            "r1-0123.json",
            "r1-0123456789abcdeg.json",
            "r1-0123456789abcdef.exe",
            "r1x-0123456789abcdef.bin",
        ] {
            assert!(!is_store_file_name(bad), "{bad}");
        }
    }

    #[test]
    fn revisions_and_hashes() {
        let mut s = ResourceStore::new();
        let id = s.insert("notes", Resource::Text("a".into())).unwrap();
        assert_eq!(id, ResourceId(1));
        assert_eq!(s.revision(id), Some(1));
        let h1 = s.meta(id).unwrap().hash.clone();
        assert_eq!(h1.len(), 64);
        // Same content: no new revision.
        assert!(!s.set(id, Resource::Text("a".into())).unwrap());
        assert_eq!(s.revision(id), Some(1));
        assert!(s.set(id, Resource::Text("b".into())).unwrap());
        assert_eq!(s.revision(id), Some(2));
        assert_ne!(s.meta(id).unwrap().hash, h1);
        assert_eq!(s.meta(id).unwrap().bytes, 1);
        // The hash depends on content and kind only.
        let (a, _) = hash_resource(&Resource::Text("b".into())).unwrap();
        assert_eq!(a.to_hex().as_str(), s.meta(id).unwrap().hash);
        let (j, _) = hash_resource(&Resource::Json(serde_json::json!("b"))).unwrap();
        assert_ne!(a, j);
        // A changed field value changes the hash; a changed region too.
        let f = field();
        let (h0, n) = hash_resource(&Resource::Field(Arc::new(f.clone()))).unwrap();
        assert_eq!(n, 7 * 4 * 4);
        let mut g = f.clone();
        g.data_mut()[3] += 1.0;
        assert_ne!(h0, hash_resource(&Resource::Field(Arc::new(g))).unwrap().0);
        let mut g = f.clone();
        g.region.origin.x += 2.0;
        assert_ne!(h0, hash_resource(&Resource::Field(Arc::new(g))).unwrap().0);
        // Rename keeps the revision.
        s.rename(id, "Notes").unwrap();
        assert_eq!(s.meta(id).unwrap().name, "Notes");
        assert_eq!(s.revision(id), Some(2));
        assert!(s.set(ResourceId(99), Resource::Text("x".into())).is_err());
        assert!(s.rename(ResourceId(99), "x").is_err());
    }

    #[test]
    fn ids_edits_and_table() {
        let mut s = ResourceStore::new();
        assert!(s.is_empty());
        for (n, r) in all_kinds() {
            s.insert(n, r).unwrap();
        }
        assert_eq!(s.len(), 5);
        assert_eq!(s.ids(), (1..=5).map(ResourceId).collect::<Vec<_>>());
        assert_eq!(
            s.insert_with_id(ResourceId(3), "x", Resource::Text("x".into())),
            Err(ResourceError::Exists(ResourceId(3)))
        );
        s.insert_with_id(ResourceId(10), "x", Resource::Text("x".into()))
            .unwrap();
        assert_eq!(
            s.insert("y", Resource::Text("y".into())).unwrap(),
            ResourceId(11)
        );
        // apply_edit: existing -> previous value returned, revision up.
        let prev = s
            .apply_edit(ResourceId(4), Resource::Text("new".into()))
            .unwrap();
        assert_eq!(prev.as_deref(), Some(&Resource::Text("héllo".into())));
        assert_eq!(s.revision(ResourceId(4)), Some(2));
        // New id -> added, None returned.
        assert_eq!(s.apply_edit(ResourceId(20), paint()).unwrap(), None);
        assert_eq!(s.meta(ResourceId(20)).unwrap().kind, ResourceKind::Paint);
        assert!(s.paint(ResourceId(20)).is_ok());
        assert!(s.paint(ResourceId(4)).is_err());
        assert!(s.paint(ResourceId(77)).is_err());
        let t = s.table();
        assert_eq!(t.len(), s.len());
        assert_eq!(t.revision(ResourceId(4)), Some(2));
        assert_eq!(
            t.get(ResourceId(4)).as_deref(),
            Some(&Resource::Text("new".into()))
        );
        let (m, v) = s.remove(ResourceId(4)).unwrap();
        assert_eq!(m.id, ResourceId(4));
        assert_eq!(*v, Resource::Text("new".into()));
        assert!(!s.contains(ResourceId(4)));
        assert!(s.remove(ResourceId(4)).is_none());
        assert_eq!(s.all_metas().len(), s.len());
    }

    #[test]
    fn field_file_round_trip_and_rejects() {
        let f = field().with_unit(Unit::Kilometres);
        let b = encode_field(&f).unwrap();
        let back = decode_field(&b).unwrap();
        assert!(back.bits_eq(&f));
        assert_eq!(back.unit, Unit::Kilometres);
        assert_eq!(back.region, f.region);
        for n in [0, 7, 12, 20, b.len() - 1] {
            assert!(decode_field(&b[..n]).is_err(), "cut at {n}");
        }
        let mut t = b.clone();
        t.push(1);
        assert!(decode_field(&t).is_err());
        let mut m = b.clone();
        m[8] = 9;
        assert!(decode_field(&m).is_err());
        let mut m = b.clone();
        m[0] = b'x';
        assert!(decode_field(&m).is_err());
    }

    #[test]
    fn encode_decode_every_kind() {
        for (n, r) in all_kinds() {
            let k = ResourceKind::of(&r);
            let bytes = encode_resource(&r).unwrap();
            let back = decode_resource(k, n, bytes).unwrap();
            match (&r, &back) {
                (Resource::Field(a), Resource::Field(b)) => assert!(a.bits_eq(b)),
                _ => assert_eq!(back, r),
            }
        }
        assert!(decode_resource(ResourceKind::Text, "t", vec![0xff, 0xfe]).is_err());
        assert!(decode_resource(ResourceKind::Json, "j", b"{".to_vec()).is_err());
        assert!(decode_resource(ResourceKind::Paint, "p.tpaint", b"nope".to_vec()).is_err());
    }

    #[test]
    fn assets_save_load_keep_and_clean() {
        let dir = tempfile::tempdir().unwrap();
        let assets = dir.path().join("demo.assets");
        let mut s = ResourceStore::new();
        for (n, r) in all_kinds() {
            s.insert(n, r).unwrap();
        }
        // An unrelated file is never touched.
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(assets.join("readme.txt"), "mine").unwrap();
        let rep = s.save_assets(&assets).unwrap();
        assert_eq!(rep.written.len(), 5);
        assert!(rep.kept.is_empty());
        let metas = s.all_metas();
        let (back, problems) = ResourceStore::load_assets(&assets, &metas);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(back.len(), 5);
        for id in s.ids() {
            assert_eq!(back.meta(id), s.meta(id));
            match (&*s.get(id).unwrap(), &*back.get(id).unwrap()) {
                (Resource::Field(a), Resource::Field(b)) => assert!(a.bits_eq(b)),
                (a, b) => assert_eq!(a, b),
            }
        }
        // Saving again writes nothing; a change writes one file and removes the old one.
        let rep = s.save_assets(&assets).unwrap();
        assert!(rep.written.is_empty());
        assert_eq!(rep.kept.len(), 5);
        let old = s.meta(ResourceId(4)).unwrap().file.clone();
        s.set(ResourceId(4), Resource::Text("changed".into()))
            .unwrap();
        let rep = s.save_assets(&assets).unwrap();
        assert_eq!(
            rep.written,
            vec![s.meta(ResourceId(4)).unwrap().file.clone()]
        );
        assert_eq!(rep.removed, vec![old]);
        assert!(assets.join("readme.txt").exists());
        // next_id continues after the loaded ids.
        let (mut back, _) = ResourceStore::load_assets(&assets, &s.all_metas());
        assert_eq!(
            back.insert("n", Resource::Text("n".into())).unwrap(),
            ResourceId(6)
        );
    }

    #[test]
    fn damaged_assets_are_reported_and_kept_as_missing() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = ResourceStore::new();
        for (n, r) in all_kinds() {
            s.insert(n, r).unwrap();
        }
        s.save_assets(dir.path()).unwrap();
        let metas = s.all_metas();
        // Missing file, changed content (hash mismatch), garbage field, escaping name.
        std::fs::remove_file(dir.path().join(&metas[1].file)).unwrap();
        std::fs::write(dir.path().join(&metas[3].file), "other text").unwrap();
        std::fs::write(dir.path().join(&metas[0].file), "garbage").unwrap();
        let mut ms = metas.clone();
        ms[2].file = "../escape.bin".into();
        let (back, problems) = ResourceStore::load_assets(dir.path(), &ms);
        assert_eq!(back.len(), 1);
        assert_eq!(problems.len(), 4);
        assert!(matches!(problems[0].error, ResourceError::Corrupt { .. }));
        assert!(matches!(problems[1].error, ResourceError::Io { .. }));
        assert!(matches!(
            problems[3].error,
            ResourceError::HashMismatch { .. }
        ));
        assert_eq!(back.missing().count(), 4);
        // Missing entries round trip unchanged and are not deleted on save.
        assert_eq!(back.all_metas(), ms);
        assert!(back.contains(metas[1].id));
        assert!(back.get(metas[1].id).is_none());
        back.save_assets(dir.path()).unwrap();
        assert!(dir.path().join(&metas[3].file).exists());
        let u = ResourceStore::unloaded(&metas);
        assert_eq!(u.len(), 0);
        assert_eq!(u.all_metas(), metas);
    }

    #[test]
    fn saves_on_an_io_thread() {
        let io = IoThreads::start().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut s = ResourceStore::new();
        s.insert("notes", Resource::Text("x".into())).unwrap();
        let t = s.save_assets_on(&io, dir.path().join("a.assets"));
        // The store can change while the write runs.
        s.set(ResourceId(1), Resource::Text("y".into())).unwrap();
        let rep = t.wait().unwrap().unwrap();
        assert_eq!(rep.written.len(), 1);
        assert!(
            rep.thread
                .as_deref()
                .is_some_and(|n| n.starts_with("terrane-io-"))
        );
        // Empty store, no folder: nothing is created.
        let e = ResourceStore::new()
            .save_assets(&dir.path().join("none"))
            .unwrap();
        assert!(e.written.is_empty());
        assert!(!dir.path().join("none").exists());
    }

    #[test]
    fn atomic_write_and_capped_read() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f.bin");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two!").unwrap();
        assert_eq!(read_capped(&p, 10).unwrap(), b"two!");
        assert!(read_capped(&p, 3).is_err());
        assert!(read_capped(&dir.path().join("nope"), 3).is_err());
        assert!(write_atomic(&dir.path().join("no/such/dir/f"), b"x").is_err());
        // No temporary files are left behind.
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["f.bin".to_string()]);
    }
}
