//! The image size of the open project: what the panels show and how they change it.
//!
//! The rule is in [`terrane_core::image_size`]. The inspector (World, Landform and Noise) and the
//! Build tab show the same value, and a change in one of them is one undo step.

use crate::edits::{Edit, Transaction};
use terrane_core::image_size::{SIDE_RANGE, WIDTH_SETTING, metres_per_pixel_text, stored_width};
use terrane_core::project::format::Project;

pub use terrane_core::image_size::ImageSize;

/// The nodes that show the image size as their first row.
pub const NODES_WITH_IMAGE_SIZE: [&str; 2] = ["landform.landform", "basic.noise"];
/// Under the size on a node: it is not a setting of that node alone.
pub const ALL_NODES_CAPTION: &str = "All nodes use this size.";
/// One undo step for a drag.
const COALESCE_KEY: &str = "image-size";

/// The image width of the profile in the Build tab, in pixels. A project that has no image size
/// yet builds with it, so the panels show it. The Build tab writes it each frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileWidth(pub u32);

impl Default for ProfileWidth {
    /// The width of the first build profile, "Draft 1K".
    fn default() -> Self {
        Self(1024)
    }
}

/// The image size of `project`: its own, else that of the build profile.
pub fn shown(project: &Project, profile: ProfileWidth) -> ImageSize {
    let width = stored_width(&project.settings).unwrap_or(profile.0);
    ImageSize::of_world(&project.world, width)
}

/// "20.48 m for each pixel".
pub fn caption(project: &Project, size: ImageSize) -> String {
    let metres = metres_per_pixel_text(&project.world, size.width);
    format!("{metres} m for each pixel")
}

/// The change to `size`: the world gets the shape of the image and the project keeps the width.
/// `dragging` joins the changes of one drag. `None` for a size that a project cannot have.
pub fn set(project: &Project, size: ImageSize, dragging: bool) -> Option<Transaction> {
    let world = size.shape(&project.world)?;
    let mut tx = Transaction::new("Image size");
    if world != project.world {
        tx = tx.with(Edit::SetWorld(world));
    }
    tx = tx.with(width_edit(size.width));
    Some(if dragging {
        tx.coalescing(COALESCE_KEY)
    } else {
        tx
    })
}

/// The change after the user edited one of the two number fields that showed `before`.
pub fn set_field(
    project: &Project,
    before: ImageSize,
    [w, h]: [u32; 2],
    dragging: bool,
) -> Option<Transaction> {
    let width_changed = w != before.width;
    let size = ImageSize::new(w, h).corrected(&project.world, width_changed);
    set(project, size, dragging)
}

/// The change to an image of `width` pixels with the same shape; the world stays as it is.
pub fn set_width(width: u32) -> Transaction {
    Transaction::new("Image size").with(width_edit(width))
}

/// The sizes of a menu: the present shape at each of `widths`, without those outside the limits.
pub fn presets(project: &Project, widths: &[u32]) -> Vec<ImageSize> {
    widths
        .iter()
        .map(|w| ImageSize::of_world(&project.world, *w))
        .filter(|s| s.is_valid())
        .collect()
}

/// The range of a side for the number fields.
pub fn side_range() -> std::ops::RangeInclusive<u32> {
    SIDE_RANGE.0..=SIDE_RANGE.1
}

fn width_edit(width: u32) -> Edit {
    Edit::SetSetting {
        key: WIDTH_SETTING.into(),
        value: Some(width.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::document::Document;
    use crate::state::history::History;
    use glam::DVec2;

    fn document() -> Document {
        Document::from_project(Project::new("t"), None)
    }

    #[test]
    fn a_project_without_a_size_shows_the_one_of_the_profile() {
        let d = document();
        let size = shown(&d.project, ProfileWidth(4096));
        assert_eq!(size, ImageSize::new(4096, 4096));
        assert_eq!(caption(&d.project, size), "4 m for each pixel");
    }

    #[test]
    fn a_new_size_is_one_undo_step_and_redo_brings_it_back() {
        let mut d = document();
        let mut h = History::new();
        let before = d.project.world.clone();
        let tx = set(&d.project, ImageSize::new(800, 600), false).unwrap();
        h.commit(&mut d, tx).unwrap();
        let profile = ProfileWidth::default();
        assert_eq!(shown(&d.project, profile), ImageSize::new(800, 600));
        assert_eq!(d.project.world.rect.size(), DVec2::new(16_384.0, 12_288.0));
        h.undo(&mut d).unwrap();
        assert_eq!(d.project.world, before);
        assert_eq!(stored_width(&d.project.settings), None);
        assert_eq!(shown(&d.project, profile), ImageSize::new(1024, 1024));
        h.redo(&mut d).unwrap();
        assert_eq!(shown(&d.project, profile), ImageSize::new(800, 600));
    }

    #[test]
    fn a_drag_is_one_undo_step() {
        let mut d = document();
        let mut h = History::new();
        let before = d.project.world.clone();
        // the size with the shape of the world has no world edit: the steps still join
        for height in [1000, 1024, 900, 600] {
            let tx = set(&d.project, ImageSize::new(1024, height), true).unwrap();
            h.commit(&mut d, tx).unwrap();
        }
        assert_eq!(
            shown(&d.project, ProfileWidth(1)),
            ImageSize::new(1024, 600)
        );
        h.undo(&mut d).unwrap();
        assert_eq!(d.project.world, before);
        assert_eq!(stored_width(&d.project.settings), None);
    }

    #[test]
    fn metres_change_the_height_and_the_metres_for_each_pixel_only() {
        let mut d = document();
        let tx = set(&d.project, ImageSize::new(800, 600), false).unwrap();
        tx.apply(&mut d).unwrap();
        let r = &mut d.project.world.rect;
        r.max = r.min + DVec2::new(8000.0, 16_000.0);
        let size = shown(&d.project, ProfileWidth::default());
        assert_eq!(size, ImageSize::new(800, 1600));
        assert_eq!(caption(&d.project, size), "10 m for each pixel");
    }

    #[test]
    fn a_preset_keeps_the_shape_and_the_world() {
        let mut d = document();
        let tx = set(&d.project, ImageSize::new(8000, 16_000), false).unwrap();
        tx.apply(&mut d).unwrap();
        let world = d.project.world.clone();
        let list = presets(&d.project, &[1024, 131_072, 262_144]);
        assert_eq!(
            list,
            [ImageSize::new(1024, 2048), ImageSize::new(131_072, 262_144)],
            "twice as high as 262,144 is too much"
        );
        for size in list {
            set(&d.project, size, false).unwrap().apply(&mut d).unwrap();
            assert_eq!(d.project.world, world);
        }
        set_width(2048).apply(&mut d).unwrap();
        assert_eq!(
            shown(&d.project, ProfileWidth(1)),
            ImageSize::new(2048, 4096)
        );
    }

    #[test]
    fn a_size_outside_the_limits_changes_nothing() {
        let d = document();
        assert!(set(&d.project, ImageSize::new(8, 600), false).is_none());
        assert!(set(&d.project, ImageSize::new(800, 262_145), false).is_none());
    }

    #[test]
    fn a_typed_side_always_gives_a_size() {
        let mut d = document();
        let r = &mut d.project.world.rect;
        r.max = r.min + DVec2::new(16_384.0, 100.0);
        let flat = shown(&d.project, ProfileWidth(1024));
        assert_eq!(flat, ImageSize::new(1024, 7));
        let tx = set_field(&d.project, flat, [800, 7], false).unwrap();
        tx.apply(&mut d).unwrap();
        let now = shown(&d.project, ProfileWidth(1024));
        assert_eq!(now, ImageSize::new(800, 16));
        let tx = set_field(&d.project, now, [800, 600], false).unwrap();
        tx.apply(&mut d).unwrap();
        assert_eq!(
            shown(&d.project, ProfileWidth(1024)),
            ImageSize::new(800, 600)
        );
    }
}
