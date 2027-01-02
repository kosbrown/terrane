//! The results that the tiles of a request keep for later tiles.
//!
//! [`Bank`] holds the outputs of each finished tile until its last reader has run. With a
//! [`SpillDir`] only a part of them stays in memory: the oldest ones go to the disk and come back
//! map by map, so a reader never has more than one of them in memory at a time.

use crate::data::Data;
use crate::error::NodeError;
use crate::eval::budget::Budget;
use crate::eval::cache::{CacheKey, Outputs};
use crate::eval::engine::Engine;
use crate::eval::spill::{SpillDir, SpillWriter, SpilledField};
use crate::eval::tiled::{StoredData, StoredField};
use crate::field::Field;
use crate::maskset::MaskSet;
use crate::region::Region;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

/// A piece of a field that [`assemble_fields`] puts together with others.
pub(crate) trait FieldPart {
    fn region(&self) -> Region;
    /// A field that holds at least the overlap with `need`.
    fn load(&self, need: &Region) -> Result<Arc<Field>, NodeError>;
}

impl FieldPart for StoredField {
    fn region(&self) -> Region {
        StoredField::region(self)
    }
    fn load(&self, _need: &Region) -> Result<Arc<Field>, NodeError> {
        Ok(self.field())
    }
}

/// Paste the parts onto one field on `region`. Errors when they do not cover it or disagree in
/// kind or channels. One part that is exactly `region` is the result: nothing is copied.
pub(crate) fn assemble_fields<'a, P: FieldPart + 'a>(
    parts: impl Iterator<Item = &'a P>,
    region: Region,
) -> Result<Arc<Field>, NodeError> {
    let mut out: Option<Field> = None;
    let mut covered = 0u64;
    for p in parts {
        if p.region().intersect(&region).is_none() {
            continue;
        }
        let f = p.load(&region)?;
        if out.is_none() && f.region == region {
            return Ok(f);
        }
        let o = out.get_or_insert_with(|| {
            Field::with_channels(f.kind, region, f.channels).with_unit(f.unit)
        });
        if o.kind != f.kind {
            return Err(NodeError::Contract(
                "tiles of one output differ in kind".into(),
            ));
        }
        covered += o.paste(&f)?;
    }
    match out {
        Some(o) if covered == region.pixel_count() => Ok(Arc::new(o)),
        _ => Err(NodeError::Contract(format!(
            "tiles cover {covered} of {} pixels of {region:?}",
            region.pixel_count()
        ))),
    }
}

/// A kept field: in memory or on the disk.
enum KeptField {
    Ram(StoredField),
    Disk(SpilledField),
}

impl FieldPart for KeptField {
    fn region(&self) -> Region {
        match self {
            Self::Ram(f) => f.region(),
            Self::Disk(f) => f.region(),
        }
    }
    fn load(&self, need: &Region) -> Result<Arc<Field>, NodeError> {
        match self {
            Self::Ram(f) => Ok(f.field()),
            Self::Disk(f) => f.read(need).map(Arc::new),
        }
    }
}

impl KeptField {
    fn bytes(&self) -> u64 {
        match self {
            Self::Ram(f) => f.bytes(),
            Self::Disk(_) => 0,
        }
    }
    fn to_disk(&self, out: &mut SpillWriter) -> Result<Option<Self>, NodeError> {
        match self {
            Self::Ram(f) => out.write(&f.field()).map(|d| Some(Self::Disk(d))),
            Self::Disk(_) => Ok(None),
        }
    }
}

/// One kept output of a tile.
enum Kept {
    Field(KeptField),
    Masks(Vec<(Cow<'static, str>, KeptField)>),
    /// Paths or points: they belong to the world, not to the tile.
    Set(Data),
}

impl Kept {
    fn new(d: &Data, half: bool) -> Self {
        match StoredData::new(d, half) {
            Some(StoredData::Field(f)) => Self::Field(KeptField::Ram(f)),
            Some(StoredData::Masks(maps)) => {
                let ram = |(k, f)| (k, KeptField::Ram(f));
                Self::Masks(maps.into_iter().map(ram).collect())
            }
            None => Self::Set(d.clone()),
        }
    }

    fn bytes(&self) -> u64 {
        match self {
            Self::Field(f) => f.bytes(),
            Self::Masks(maps) => maps.iter().map(|(_, f)| f.bytes()).sum(),
            Self::Set(d) => d.bytes(),
        }
    }

    fn fields_mut(&mut self) -> Vec<&mut KeptField> {
        match self {
            Self::Field(f) => vec![f],
            Self::Masks(maps) => maps.iter_mut().map(|(_, f)| f).collect(),
            Self::Set(_) => Vec::new(),
        }
    }
}

/// Bytes charged to the budget while something is held.
pub(crate) struct Charge {
    budget: Budget,
    bytes: u64,
}

impl Charge {
    pub(crate) fn new(engine: &Engine, bytes: u64) -> Self {
        if !engine.cache().charge_evicting(bytes) {
            engine.budget().force_charge(bytes);
        }
        Self {
            budget: engine.budget().clone(),
            bytes,
        }
    }

    fn lower(&mut self, bytes: u64) {
        self.budget.release(self.bytes.saturating_sub(bytes));
        self.bytes = bytes;
    }
}

impl Drop for Charge {
    fn drop(&mut self) {
        self.budget.release(self.bytes);
    }
}

struct Slot {
    ports: BTreeMap<String, Kept>,
    readers: u32,
    charge: Charge,
    /// The cache can hold the same fields under these keys.
    keys: Vec<CacheKey>,
}

/// A finished tile for [`Bank::insert`].
pub(crate) struct NewTile {
    pub(crate) unit: usize,
    pub(crate) outputs: BTreeMap<String, Data>,
    /// Its steps in the cache.
    pub(crate) keys: Vec<CacheKey>,
    pub(crate) readers: u32,
}

/// The kept tiles by unit, with the readers still to run.
#[derive(Default)]
pub(crate) struct Bank {
    tiles: HashMap<usize, Slot>,
    /// The units with fields in memory, oldest first (also some that are gone).
    in_ram: VecDeque<usize>,
    spill: Option<SpillDir>,
    bytes: u64,
    peak: u64,
}

impl Bank {
    pub(crate) fn new(spill: Option<SpillDir>) -> Self {
        Self {
            spill,
            ..Self::default()
        }
    }

    /// The most bytes in memory at one time.
    pub(crate) fn peak(&self) -> u64 {
        self.peak
    }

    /// Keep the outputs of a tile for its readers (none: nothing is kept). Colour becomes 16-bit
    /// float when `half`.
    pub(crate) fn insert(&mut self, engine: &Engine, tile: NewTile, half: bool) {
        let NewTile {
            unit,
            outputs,
            keys,
            readers,
        } = tile;
        if readers == 0 {
            return;
        }
        let ports: BTreeMap<String, Kept> = outputs
            .into_iter()
            .map(|(port, d)| (port, Kept::new(&d, half)))
            .collect();
        let bytes: u64 = ports.values().map(Kept::bytes).sum();
        self.make_room(engine, bytes);
        self.bytes += bytes;
        self.peak = self.peak.max(self.bytes);
        let slot = Slot {
            ports,
            readers,
            charge: Charge::new(engine, bytes),
            keys,
        };
        self.tiles.insert(unit, slot);
        self.in_ram.push_back(unit);
        self.make_room(engine, 0);
    }

    /// Move the oldest tiles to the disk until `bytes` more fit in the part for the memory. A
    /// disk that is full is no error: the tiles then stay in memory.
    fn make_room(&mut self, engine: &Engine, bytes: u64) {
        while let Some(to) = self.spill.as_ref()
            && self.bytes > 0
            && self.bytes.saturating_add(bytes) > to.keep
        {
            let Some(unit) = self.in_ram.pop_front() else {
                return;
            };
            let Some(slot) = self.tiles.get_mut(&unit) else {
                continue;
            };
            let moved = move_to_disk(slot, to);
            let left: u64 = slot.ports.values().map(Kept::bytes).sum();
            self.bytes = (self.bytes + left).saturating_sub(slot.charge.bytes);
            slot.charge.lower(left);
            for k in slot.keys.drain(..) {
                engine.cache().remove_unpinned(&k);
            }
            if moved.is_err() {
                self.in_ram.push_front(unit);
                self.spill = None;
            }
        }
    }

    /// One reader of `unit` has run.
    pub(crate) fn release(&mut self, unit: usize) {
        let gone = match self.tiles.get_mut(&unit) {
            Some(s) => {
                s.readers = s.readers.saturating_sub(1);
                s.readers == 0
            }
            None => false,
        };
        if gone && let Some(s) = self.tiles.remove(&unit) {
            self.bytes = self.bytes.saturating_sub(s.charge.bytes);
        }
    }

    /// The outputs `ports` (`None`: all) of the tiles of `units` that touch `region`, put together
    /// on it. `None` when no tile is there.
    pub(crate) fn assemble(
        &self,
        units: impl IntoIterator<Item = usize>,
        ports: Option<&std::collections::BTreeSet<String>>,
        region: Region,
    ) -> Result<Option<Outputs>, NodeError> {
        let parts: Vec<&BTreeMap<String, Kept>> = units
            .into_iter()
            .filter_map(|u| self.tiles.get(&u).map(|s| &s.ports))
            .collect();
        let Some(first) = parts.first() else {
            return Ok(None);
        };
        let mut out = Outputs::new();
        for (port, kept) in *first {
            if ports.is_some_and(|p| !p.contains(port)) {
                continue;
            }
            let same = || parts.iter().filter_map(|m| m.get(port));
            let d = match kept {
                Kept::Set(d) => d.clone(),
                Kept::Field(_) => {
                    let fields = same().filter_map(|k| match k {
                        Kept::Field(f) => Some(f),
                        _ => None,
                    });
                    Data::Field(assemble_fields(fields, region)?)
                }
                Kept::Masks(maps) => {
                    let mut set = MaskSet::default();
                    for (key, _) in maps {
                        let fields = same().filter_map(|k| match k {
                            Kept::Masks(m) => m.iter().find(|(n, _)| n == key).map(|(_, f)| f),
                            _ => None,
                        });
                        set.maps
                            .insert(key.clone(), assemble_fields(fields, region)?);
                    }
                    Data::from(set)
                }
            };
            out.insert(port.clone(), d);
        }
        Ok(Some(out))
    }
}

fn move_to_disk(slot: &mut Slot, to: &SpillDir) -> Result<(), NodeError> {
    let mut out = SpillWriter::new(to)?;
    for f in slot.ports.values_mut().flat_map(Kept::fields_mut) {
        if let Some(d) = f.to_disk(&mut out)? {
            *f = d;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::field::FieldKind;
    use crate::registry::Registry;

    /// Two tiles side by side, 64 pixels each.
    fn tile(unit: usize) -> (Region, Arc<Field>) {
        let r = Region::on_grid(1.0, unit as i64 * 64, 0, 64, 64);
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            (x + y * 100) as f32 * 0.1 + unit as f32
        });
        (r, Arc::new(f))
    }

    #[test]
    fn tiles_on_the_disk_give_the_same_bits_and_no_memory() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = Engine::new(Arc::new(Registry::new()), Budget::new(1 << 30));
        let one = tile(0).0.pixel_count() * 4;
        let mut results = Vec::new();
        for keep in [None, Some(one), Some(0)] {
            let spill = keep.map(|keep| SpillDir {
                dir: tmp.path().into(),
                keep,
            });
            let mut bank = Bank::new(spill);
            for unit in 0..2 {
                let new = NewTile {
                    unit,
                    outputs: BTreeMap::from([("height".to_string(), Data::Field(tile(unit).1))]),
                    keys: Vec::new(),
                    readers: 1,
                };
                bank.insert(&engine, new, false);
            }
            assert_eq!(bank.bytes, keep.unwrap_or(2 * one));
            assert_eq!(engine.budget().used(), bank.bytes);
            let both = Region::on_grid(1.0, 10, 3, 100, 50);
            let got = bank.assemble(0..2, None, both).unwrap().unwrap();
            let Data::Field(f) = &got["height"] else {
                panic!("no field");
            };
            results.push(f.clone());
            bank.release(0);
            bank.release(1);
            assert_eq!((bank.bytes, engine.budget().used()), (0, 0));
            // the files go with their last reader
            assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
        }
        assert!(results.windows(2).all(|w| w[0].bits_eq(&w[1])));
    }
}
