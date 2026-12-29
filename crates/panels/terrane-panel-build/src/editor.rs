//! The profile editor of the Build tab (plan 5 "Build tab", "Profiles").
//!
//! The editor holds one [`BuildProfile`] and the choices its pop-ups offer. Profiles come from
//! two places: the built-in profiles of B2 (Draft 1K ... Region x4) and the profiles saved in
//! the document under the setting [`SETTINGS_KEY`], which `terrane build --profile NAME` reads
//! too (B4). Saving writes that setting in one undoable transaction.

use serde_json::{Map, Value};
use terrane_app_core::edits::{Edit, Transaction};
use terrane_core::build::profile::{self, BuildProfile, OnGpuFailure, ProfileCompute};
use terrane_core::eval::threads::ThreadSetting;
use terrane_core::region::DRect;
use terrane_core::world::WorldInfo;

/// Document setting with the saved profiles (an array of profile objects; B4 reads the same).
pub const SETTINGS_KEY: &str = profile::PROFILES_SETTING;
/// Image widths of the presets (pixels across the world, plan 5: 1024 ... 262144).
pub const RESOLUTIONS: [u32; 9] = [
    1024, 2048, 4096, 8192, 16_384, 32_768, 65_536, 131_072, 262_144,
];
/// Tile edges offered in pixels (B2 default 2048; the store accepts 16 ... 16384).
pub const TILES: [u32; 6] = [256, 512, 1024, 2048, 4096, 8192];
/// Context resolutions offered (plan 2.5: G is at most 8192).
pub const CONTEXT_RES: [u32; 5] = [512, 1024, 2048, 4096, 8192];
/// Above this resolution a build is always tiled (plan 5).
pub const ALWAYS_TILED_ABOVE: u32 = 4096;
/// Labels of the Area choice.
pub const AREA_LABELS: [&str; 2] = ["Whole terrain", "Region"];
/// Labels of the Compute choice (approved names, docs/names.md "Compute settings").
pub const COMPUTE_LABELS: [&str; 5] = [
    "Inherit",
    "Auto after benchmark",
    "Auto",
    "CPU only",
    "GPU preferred",
];
/// Labels of the On GPU failure choice; Default is B2's rule (recompute up to 256 tiles).
pub const GPU_FAILURE_LABELS: [&str; 3] = ["Default", "Recompute", "Stop"];
/// Smallest side of a drawn region as a fraction of the world (a click is not a region).
pub const MIN_REGION_FRACTION: f64 = 1.0 / 256.0;
/// Bytes in a GiB (the memory budget field is in GiB).
pub const GIB: f64 = (1u64 << 30) as f64;

/// The profile being edited and where it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileEditor {
    pub profile: BuildProfile,
    /// The profile pop-up shows this entry (index into [`ProfileEditor::names`]).
    pub selected: usize,
    /// The profile as it was loaded or saved.
    loaded: BuildProfile,
    /// The region that the user drew. The build uses the part of it that is inside the world
    /// ([`ProfileEditor::follow_world`]); undo of the image size brings the rest back.
    drawn: Option<DRect>,
    /// The region that [`ProfileEditor::follow_world`] gave to the profile.
    cut: Option<DRect>,
}

impl Default for ProfileEditor {
    fn default() -> Self {
        let profile = BuildProfile::built_in().swap_remove(0);
        Self {
            loaded: profile.clone(),
            profile,
            selected: 0,
            drawn: None,
            cut: None,
        }
    }
}

impl ProfileEditor {
    /// Every profile the pop-up offers: the built-in ones, then the saved ones.
    pub fn all(saved: &[BuildProfile]) -> Vec<BuildProfile> {
        let mut v = BuildProfile::built_in();
        v.extend(saved.iter().cloned());
        v
    }

    /// The names of [`ProfileEditor::all`].
    pub fn names(saved: &[BuildProfile]) -> Vec<String> {
        Self::all(saved).into_iter().map(|p| p.name).collect()
    }

    /// Load entry `index` of [`ProfileEditor::all`]; `low_priority` is the app's preference
    /// (plan 2.9: on for builds started from the app), used for built-in profiles.
    pub fn load(&mut self, saved: &[BuildProfile], index: usize, low_priority: bool) {
        let all = Self::all(saved);
        let Some(p) = all.get(index) else { return };
        self.profile = p.clone();
        if index < BuildProfile::built_in().len() {
            self.profile.low_priority = low_priority;
        }
        self.selected = index;
        self.mark_saved();
    }

    /// The profile as it is now is the loaded or saved one.
    pub fn mark_saved(&mut self) {
        self.loaded = self.profile.clone();
        self.drawn = self.profile.region;
        self.cut = self.profile.region;
    }

    /// Changed since it was loaded or saved. A change that undo takes back does not count, and a
    /// region that the world cuts is not a change of the user.
    pub fn edited(&self) -> bool {
        let mine = BuildProfile {
            region: self.region_of_user(),
            ..self.profile.clone()
        };
        mine != self.loaded
    }

    /// The region that the user wants, also outside the world.
    fn region_of_user(&self) -> Option<DRect> {
        if self.profile.region == self.cut {
            self.drawn
        } else {
            self.profile.region
        }
    }

    /// The build region is the part of the drawn region inside the world: a new image size can
    /// make the world smaller. When less than a pixel is left, the build is the whole terrain.
    pub fn follow_world(&mut self, world: &WorldInfo) {
        self.drawn = self.region_of_user();
        let px = world.px_for_res(self.profile.res);
        self.cut = self.drawn.and_then(|r| {
            let part = DRect::new(r.min.max(world.rect.min), r.max.min(world.rect.max));
            if part == r {
                return Some(r);
            }
            (part.min.x + px <= part.max.x && part.min.y + px <= part.max.y).then_some(part)
        });
        self.profile.region = self.cut;
    }

    /// The profile gets the image width of the document, or its own width when the document has
    /// none (`saved` are the profiles of the document).
    pub fn follow_width(&mut self, saved: &[BuildProfile], width: Option<u32>) {
        let own = Self::all(saved).get(self.selected).map(|p| p.res);
        let Some(res) = width.or(own).filter(|r| *r != self.profile.res) else {
            return;
        };
        self.profile.res = res;
    }

    pub fn tile_index(&self) -> usize {
        nearest(&TILES, self.profile.tile)
    }

    pub fn context_index(&self) -> usize {
        nearest(&CONTEXT_RES, self.profile.context_res)
    }

    /// The Area choice: 0 whole terrain, 1 region.
    pub fn area_index(&self) -> usize {
        usize::from(self.profile.region.is_some())
    }

    /// Switch between the whole terrain and a region (the middle quarter of the world when no
    /// region was drawn yet).
    pub fn set_area(&mut self, index: usize, world: &WorldInfo) {
        if index == self.area_index() {
            return;
        }
        self.profile.region = (index == 1).then(|| centre_quarter(&world.rect));
    }

    /// The thread labels: Inherit, Auto, 1 ... cores.
    pub fn thread_labels(cores: u32) -> Vec<String> {
        let mut v = vec!["Inherit".to_string(), "Auto".to_string()];
        v.extend((1..=cores.max(1)).map(|n| n.to_string()));
        v
    }

    pub fn threads_index(&self, cores: u32) -> usize {
        match self.profile.threads {
            ThreadSetting::Inherit => 0,
            ThreadSetting::Auto => 1,
            ThreadSetting::Count(n) => 1 + n.clamp(1, cores.max(1)) as usize,
        }
    }

    pub fn set_threads_index(&mut self, index: usize) {
        self.profile.threads = match index {
            0 => ThreadSetting::Inherit,
            1 => ThreadSetting::Auto,
            n => ThreadSetting::Count(u32::try_from(n - 1).unwrap_or(1)),
        };
    }

    pub fn compute_index(&self) -> usize {
        COMPUTE_CHOICES
            .iter()
            .position(|c| *c == self.profile.compute)
            .unwrap_or(0)
    }

    pub fn set_compute_index(&mut self, index: usize) {
        if let Some(c) = COMPUTE_CHOICES.get(index) {
            self.profile.compute = *c;
        }
    }

    pub fn gpu_failure_index(&self) -> usize {
        match self.profile.on_gpu_failure {
            None => 0,
            Some(OnGpuFailure::Recompute) => 1,
            Some(OnGpuFailure::Stop) => 2,
        }
    }

    pub fn set_gpu_failure_index(&mut self, index: usize) {
        self.profile.on_gpu_failure = match index {
            1 => Some(OnGpuFailure::Recompute),
            2 => Some(OnGpuFailure::Stop),
            _ => None,
        };
    }

    /// Whether the profile can be saved under its name (a built-in name is refused).
    pub fn can_save(&self) -> bool {
        let name = self.profile.name.trim();
        !name.is_empty() && BuildProfile::built_in_named(name).is_none()
    }
}

/// The Compute choices in the order of [`COMPUTE_LABELS`].
const COMPUTE_CHOICES: [ProfileCompute; 5] = [
    ProfileCompute::Inherit,
    ProfileCompute::AutoAfterBenchmark,
    ProfileCompute::Auto,
    ProfileCompute::CpuOnly,
    ProfileCompute::GpuPreferred,
];

/// The text of the memory budget field: "Auto (7.5 GiB)" when the profile leaves the budget at
/// Auto (`None`), with `auto_bytes`, the budget a build gets then; else "6.00 GiB".
pub fn budget_text(budget: Option<u64>, auto_bytes: u64) -> String {
    match budget {
        None => auto_budget_text(auto_bytes),
        Some(bytes) => format!("{:.2} GiB", bytes as f64 / GIB),
    }
}

/// The memory budget field at Auto: "Auto (7.5 GiB)", with the budget a build gets then.
pub fn auto_budget_text(auto_bytes: u64) -> String {
    format!("Auto ({:.1} GiB)", auto_bytes as f64 / GIB)
}

/// The profiles saved in the document settings; entries that do not parse are skipped (as the
/// command does).
pub fn saved_profiles(settings: &Map<String, Value>) -> Vec<BuildProfile> {
    profile::saved_profiles(settings).0
}

/// The transaction that saves `profile` into the document (replacing one of the same name).
pub fn save_tx(saved: &[BuildProfile], profile: &BuildProfile) -> Transaction {
    let mut list: Vec<BuildProfile> = saved
        .iter()
        .filter(|p| p.name != profile.name)
        .cloned()
        .collect();
    list.push(profile.clone());
    let value = serde_json::to_value(&list).ok();
    Transaction::new("Save build profile").with(Edit::SetSetting {
        key: SETTINGS_KEY.into(),
        value,
    })
}

/// The middle quarter of a world rectangle (the first region before one is drawn).
pub fn centre_quarter(world: &DRect) -> DRect {
    let size = world.max - world.min;
    DRect::new(world.min + size * 0.25, world.min + size * 0.75)
}

/// A region from two points given as fractions of the world (x east, y north), clamped to the
/// world; `None` when it is smaller than [`MIN_REGION_FRACTION`] on a side.
pub fn region_from_fractions(world: &DRect, a: [f64; 2], b: [f64; 2]) -> Option<DRect> {
    let clamp = |v: f64| v.clamp(0.0, 1.0);
    let (x0, x1) = (clamp(a[0].min(b[0])), clamp(a[0].max(b[0])));
    let (y0, y1) = (clamp(a[1].min(b[1])), clamp(a[1].max(b[1])));
    if x1 - x0 < MIN_REGION_FRACTION || y1 - y0 < MIN_REGION_FRACTION {
        return None;
    }
    let size = world.max - world.min;
    let at = |fx: f64, fy: f64| world.min + glam::DVec2::new(fx * size.x, fy * size.y);
    Some(DRect::new(at(x0, y0), at(x1, y1)))
}

/// A region as fractions of the world: `[x0, y0, x1, y1]`.
pub fn region_fractions(world: &DRect, region: &DRect) -> [f64; 4] {
    let size = world.max - world.min;
    let fx = |x: f64| ((x - world.min.x) / size.x.max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
    let fy = |y: f64| ((y - world.min.y) / size.y.max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
    [
        fx(region.min.x),
        fy(region.min.y),
        fx(region.max.x),
        fy(region.max.y),
    ]
}

/// Index of the entry of `options` nearest to `value`.
fn nearest(options: &[u32], value: u32) -> usize {
    options
        .iter()
        .enumerate()
        .min_by_key(|(_, o)| o.abs_diff(value))
        .map_or(0, |(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;

    fn world() -> WorldInfo {
        WorldInfo::default()
    }

    #[test]
    fn loading_a_built_in_profile_takes_the_apps_low_priority() {
        let mut e = ProfileEditor::default();
        assert_eq!(e.profile.name, "Draft 1K");
        e.load(&[], 1, true);
        assert_eq!(e.profile.name, "Preview 4K");
        assert!(e.profile.low_priority);
        assert_eq!(e.profile.res, 4096);
        assert_eq!(CONTEXT_RES[e.context_index()], 2048);
        assert_eq!(TILES[e.tile_index()], 2048);
        e.load(&[], 99, false);
        assert_eq!(e.profile.name, "Preview 4K", "a bad index changes nothing");
    }

    #[test]
    fn the_width_of_the_document_wins_and_the_own_width_comes_back() {
        let mut e = ProfileEditor::default();
        e.follow_width(&[], None);
        assert_eq!((e.profile.res, e.edited()), (1024, false));
        e.follow_width(&[], Some(800));
        assert_eq!((e.profile.res, e.edited()), (800, true));
        // the document lost its size (undo, or another document)
        e.follow_width(&[], None);
        assert_eq!(e.profile.res, 1024);
        // a saved profile with a width that is not in the list of presets keeps it
        let saved = [BuildProfile::new("Mine", 1500, 512)];
        e.load(&saved, 7, false);
        e.follow_width(&saved, None);
        assert_eq!((e.profile.res, e.edited()), (1500, false));
    }

    #[test]
    fn saved_profiles_round_trip_through_the_document_setting() {
        let mut p = BuildProfile::new("Mine", 2048, 1024);
        p.threads = ThreadSetting::Count(2);
        p.compute = ProfileCompute::CpuOnly;
        let tx = save_tx(&[], &p);
        let Some(Edit::SetSetting { key, value }) = tx.edits.first() else {
            panic!("one setting edit");
        };
        assert_eq!(key, SETTINGS_KEY);
        let mut settings = Map::new();
        settings.insert(SETTINGS_KEY.into(), value.clone().expect("value"));
        settings
            .get_mut(SETTINGS_KEY)
            .and_then(Value::as_array_mut)
            .expect("array")
            .push(serde_json::json!("not a profile"));
        let saved = saved_profiles(&settings);
        assert_eq!(saved, [p.clone()]);
        // saving again under the same name replaces it
        let mut q = p.clone();
        q.res = 4096;
        let Some(Edit::SetSetting { value, .. }) = save_tx(&saved, &q).edits.first().cloned()
        else {
            panic!("edit");
        };
        assert_eq!(value.and_then(|v| v.as_array().map(Vec::len)), Some(1));
        let names = ProfileEditor::names(&saved);
        assert_eq!(names.last().map(String::as_str), Some("Mine"));
        assert_eq!(names.len(), 8);
    }

    #[test]
    fn built_in_names_cannot_be_overwritten() {
        let mut e = ProfileEditor::default();
        assert!(!e.can_save());
        e.profile.name = "  ".into();
        assert!(!e.can_save());
        e.profile.name = "Ridge test".into();
        assert!(e.can_save());
    }

    #[test]
    fn thread_compute_and_failure_choices_map_to_the_profile() {
        let mut e = ProfileEditor::default();
        assert_eq!(
            ProfileEditor::thread_labels(4),
            ["Inherit", "Auto", "1", "2", "3", "4"]
        );
        e.set_threads_index(4);
        assert_eq!(e.profile.threads, ThreadSetting::Count(3));
        assert_eq!(e.threads_index(4), 4);
        e.set_threads_index(1);
        assert_eq!(e.profile.threads, ThreadSetting::Auto);
        for i in 0..COMPUTE_LABELS.len() {
            e.set_compute_index(i);
            assert_eq!(e.compute_index(), i);
        }
        assert_eq!(e.profile.compute, ProfileCompute::GpuPreferred);
        for i in 0..GPU_FAILURE_LABELS.len() {
            e.set_gpu_failure_index(i);
            assert_eq!(e.gpu_failure_index(), i);
        }
        assert_eq!(e.profile.on_gpu_failure, Some(OnGpuFailure::Stop));
    }

    #[test]
    fn the_memory_budget_reads_auto_with_its_size_never_zero() {
        let auto = (6 << 30) + (512 << 20);
        assert_eq!(budget_text(None, auto), "Auto (6.5 GiB)");
        assert_eq!(budget_text(Some(3 << 30), auto), "3.00 GiB");
        assert_eq!(
            ProfileEditor::default().profile.mem_budget,
            None,
            "a fresh profile is at Auto"
        );
    }

    #[test]
    fn regions_are_drawn_in_world_fractions() {
        let w = world().rect;
        let r = region_from_fractions(&w, [0.75, 0.5], [0.25, -1.0]).expect("region");
        assert_eq!(r.min, DVec2::new(4096.0, 0.0));
        assert_eq!(r.max, DVec2::new(12_288.0, 8192.0));
        assert_eq!(region_fractions(&w, &r), [0.25, 0.0, 0.75, 0.5]);
        assert!(region_from_fractions(&w, [0.5, 0.5], [0.5, 0.9]).is_none());
        let mut e = ProfileEditor::default();
        e.set_area(1, &world());
        assert_eq!(e.area_index(), 1);
        assert_eq!(e.profile.region, Some(centre_quarter(&w)));
        assert!(e.edited());
        e.set_area(0, &world());
        assert_eq!(e.profile.region, None);
    }

    #[test]
    fn undo_of_every_change_makes_the_profile_unedited() {
        let mut e = ProfileEditor::default();
        e.follow_width(&[], Some(800));
        assert!(e.edited());
        e.follow_width(&[], None);
        assert!(!e.edited());
        e.set_area(1, &world());
        assert!(e.edited());
        e.set_area(0, &world());
        assert!(!e.edited());
    }

    #[test]
    fn a_region_is_cut_to_the_world_and_comes_back_with_it() {
        let whole = world();
        let shorter = |h: f64| {
            let mut w = whole.clone();
            w.rect.max.y = h;
            w
        };
        let mut e = ProfileEditor::default();
        e.set_area(1, &whole);
        e.follow_world(&whole);
        let drawn = e.profile.region.expect("region");
        assert_eq!(drawn, centre_quarter(&whole.rect));
        // half of the region is left
        e.follow_world(&shorter(8192.0));
        let part = e.profile.region.expect("a part");
        assert_eq!(part, DRect::new(drawn.min, DVec2::new(drawn.max.x, 8192.0)));
        // nothing is left: the whole terrain
        e.follow_world(&shorter(4096.0));
        assert_eq!((e.profile.region, e.area_index()), (None, 0));
        // undo of the size
        e.follow_world(&whole);
        assert_eq!(e.profile.region, Some(drawn));
        // a region that the user draws in the smaller world replaces the old one
        e.follow_world(&shorter(8192.0));
        let new = centre_quarter(&shorter(8192.0).rect);
        e.profile.region = Some(new);
        e.follow_world(&whole);
        assert_eq!(e.profile.region, Some(new));
    }
}
