//! The user's palettes on disk (plan 4: `$XDG_DATA_HOME/terrane/palettes/`), kept in step with
//! the document's palettes.
//!
//! The document holds the palettes made in this session (`Edit::PutPalette` /
//! `Edit::RemovePalette`, so they undo). [`UserStore`] holds every user palette: the file's and
//! the document's. Each frame [`UserStore::sync`] copies new or changed document palettes into
//! the store and removes the ones an edit removed; the file is then written on the IO threads,
//! one write at a time. A document that is replaced (opened, new) removes nothing.

use std::path::{Path, PathBuf};

use terrane_color::palette::{read_tpal, write_tpal};
use terrane_color::{Library, Palette};

/// The file name of the user palette library.
pub const FILE_NAME: &str = "library.tpal.json";

/// `$XDG_DATA_HOME/terrane/palettes`, else `$HOME/.local/share/terrane/palettes`.
pub fn default_dir() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".local/share"))
        })?;
    Some(data.join("terrane").join("palettes"))
}

/// Read the library file of `dir`; a missing file is an empty library.
pub fn load(dir: &Path) -> Result<Vec<Palette>, String> {
    let path = dir.join(FILE_NAME);
    if !path.exists() {
        return Ok(Vec::new());
    }
    read_tpal(&path).map_err(|e| e.to_string())
}

/// Write `palettes` to the library file of `dir` (the folder is made when missing).
pub fn save(dir: &Path, palettes: &[Palette]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    write_tpal(&dir.join(FILE_NAME), palettes).map_err(|e| e.to_string())
}

/// Every user palette, in the order they were added.
#[derive(Clone, Debug, Default)]
pub struct UserStore {
    lib: Library,
    /// The document palettes seen at the last sync (ids and values).
    seen: Vec<Palette>,
    seen_revision: Option<u64>,
    /// Changed since the last write.
    pub dirty: bool,
    /// Bumped on every change.
    pub generation: u64,
}

impl UserStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// The palettes.
    pub fn palettes(&self) -> &[Palette] {
        self.lib.palettes()
    }

    /// Palette by id.
    pub fn get(&self, id: &str) -> Option<&Palette> {
        self.lib.get(id)
    }

    /// Add the palettes read from the file; the ones already known (made in this session
    /// before the file was read) win. Does not mark the store dirty.
    pub fn merge_loaded(&mut self, loaded: Vec<Palette>) {
        let mut changed = false;
        for p in loaded {
            if self.lib.get(&p.id).is_none() && self.lib.add(p).is_ok() {
                changed = true;
            }
        }
        if changed {
            self.generation += 1;
        }
    }

    /// Note that the document holds `p` now (put there without an edit), so a later edit that
    /// removes it removes it from the store too.
    pub fn mark_seen(&mut self, p: &Palette) {
        if !self.seen.iter().any(|q| q.id == p.id) {
            self.seen.push(p.clone());
        }
    }

    /// Bring the store in step with the document's palettes at `revision` (the document's edit
    /// counter). Returns true when the store changed.
    pub fn sync(&mut self, doc: &Library, revision: u64) -> bool {
        if self.seen_revision == Some(revision) {
            return false;
        }
        let replaced = self.seen_revision.is_some_and(|r| revision < r);
        let mut changed = false;
        for p in doc.palettes() {
            if self.lib.get(&p.id) != Some(p) && self.lib.upsert(p.clone()).is_ok() {
                changed = true;
            }
        }
        if !replaced {
            for old in &self.seen {
                if doc.get(&old.id).is_none() && self.lib.remove(&old.id).is_some() {
                    changed = true;
                }
            }
        }
        self.seen = doc.palettes().to_vec();
        self.seen_revision = Some(revision);
        if changed {
            self.dirty = true;
            self.generation += 1;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_color::{Gradient, Rgba};

    fn pal(id: &str, c: u32) -> Palette {
        Palette::new(id, id, Gradient::two(Rgba::from_u32_rgb(c), Rgba::WHITE))
    }

    fn lib(ps: &[Palette]) -> Library {
        let mut l = Library::new();
        l.add_all(ps.iter().cloned()).unwrap();
        l
    }

    #[test]
    fn sync_adds_changes_and_removes_document_palettes() {
        let mut s = UserStore::new();
        assert!(!s.sync(&Library::new(), 0));
        assert!(s.sync(&lib(&[pal("user.a", 1)]), 1));
        assert!(s.dirty);
        assert_eq!(s.palettes().len(), 1);
        // the same revision is not looked at again
        assert!(!s.sync(&lib(&[pal("user.a", 1)]), 1));
        // changed colour
        assert!(s.sync(&lib(&[pal("user.a", 2)]), 2));
        assert_eq!(s.get("user.a"), Some(&pal("user.a", 2)));
        // removed by an edit
        assert!(s.sync(&Library::new(), 3));
        assert!(s.palettes().is_empty());
        // a palette from the file, put in the document without an edit, then removed by one
        s.merge_loaded(vec![pal("user.f", 4)]);
        s.mark_seen(&pal("user.f", 4));
        s.mark_seen(&pal("user.f", 4));
        assert!(s.sync(&Library::new(), 4));
        assert!(s.get("user.f").is_none());
    }

    #[test]
    fn a_replaced_document_removes_nothing_and_loaded_palettes_merge() {
        let mut s = UserStore::new();
        s.sync(&lib(&[pal("user.a", 1)]), 5);
        // a new document starts at revision 0 with no palettes
        assert!(!s.sync(&Library::new(), 0));
        assert_eq!(s.palettes().len(), 1);
        let g = s.generation;
        s.dirty = false;
        s.merge_loaded(vec![pal("user.a", 9), pal("user.b", 3)]);
        assert_eq!(s.get("user.a"), Some(&pal("user.a", 1)), "session wins");
        assert!(s.get("user.b").is_some());
        assert!(!s.dirty);
        assert_eq!(s.generation, g + 1);
    }

    #[test]
    fn the_file_round_trips() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("terrane/palettes");
        assert_eq!(load(&dir).unwrap(), Vec::<Palette>::new());
        let ps = vec![pal("user.a", 1), pal("user.b", 0x336699)];
        save(&dir, &ps).unwrap();
        assert_eq!(load(&dir).unwrap(), ps);
        std::fs::write(dir.join(FILE_NAME), "not json").unwrap();
        assert!(load(&dir).is_err());
    }

    #[test]
    fn the_default_folder_follows_xdg() {
        // only read the variables; the test does not change the environment
        if let Some(d) = default_dir() {
            assert!(d.ends_with("terrane/palettes"));
        }
    }
}
