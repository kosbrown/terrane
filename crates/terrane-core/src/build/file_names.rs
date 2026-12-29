//! The names of the files that a build writes, known before the build calculates anything.
//!
//! Two Outputs with one file name would write over each other, so the plan refuses them
//! ([`same_file`]). A test in terrane-nodes compares [`file_names`] with the files of real builds.

use crate::build::export::{OutFormat, OutLayout, PlannedOutput, tile_set_spec};
use crate::build::export_mesh::texture_file_names;
use crate::build::export_splat::{normal_file_name, splat_file_names};
use crate::build::export_tempestarium::FILE_NAMES;
use crate::build::export_usd::texture_file_name;
use crate::graph::NodeId;
use crate::io::common::Norm;
use crate::io::raw::sidecar_path;
use crate::io::tiles_out::TileGrid;
use crate::region::Region;
use std::collections::HashMap;
use std::path::Path;

/// Most tiles of one tile set whose names are compared. A larger set gives the names of its first
/// tiles, row by row: two sets with the same pattern already meet at their first tile.
const MAX_TILE_NAMES: usize = 1 << 18;

/// Every file that `out` writes for a build of `region`, relative to the output folder.
pub fn file_names(out: &PlannedOutput, region: &Region) -> Vec<String> {
    let settings = &out.settings;
    let has_color = out.layers.iter().any(|l| l.port == "color");
    match settings.layout {
        OutLayout::Tempestarium => FILE_NAMES.iter().map(|n| (*n).to_string()).collect(),
        OutLayout::Splat => splat_file_names(out),
        OutLayout::NormalMap => vec![normal_file_name(settings)],
        OutLayout::UsdScene => {
            let stage = settings.file_name();
            let texture = has_color.then(|| texture_file_name(&stage));
            std::iter::once(stage).chain(texture).collect()
        }
        OutLayout::AdaptiveMesh => {
            let mesh = settings.file_name();
            // A GLB file holds its texture.
            let beside =
                (has_color && settings.format == OutFormat::Obj).then(|| texture_file_names(&mesh));
            std::iter::once(mesh)
                .chain(beside.into_iter().flatten())
                .collect()
        }
        OutLayout::Single => with_sidecars(settings.format, vec![settings.file_name()]),
        OutLayout::Tiles => with_sidecars(settings.format, tile_names(out, region)),
    }
}

/// A RAW file has a JSON file beside it.
fn with_sidecars(format: OutFormat, mut names: Vec<String>) -> Vec<String> {
    if format == OutFormat::Raw {
        let sidecars: Vec<String> = names
            .iter()
            .map(|n| sidecar_path(Path::new(n)).display().to_string())
            .collect();
        names.extend(sidecars);
    }
    names
}

/// The tiles of a tile set. Settings that cannot be written give no name: the plan has refused
/// them before.
fn tile_names(out: &PlannedOutput, region: &Region) -> Vec<String> {
    let Ok(spec) = tile_set_spec(out, Norm::unit()) else {
        return Vec::new();
    };
    let Ok(grid) = TileGrid::new(
        region.w,
        region.h,
        spec.tile_px,
        spec.shared_edge,
        spec.y_up,
    ) else {
        return Vec::new();
    };
    (0..grid.rows())
        .flat_map(|row| (0..grid.cols()).map(move |col| (col, row)))
        .take(MAX_TILE_NAMES)
        .map(|(col, row)| spec.file_name(&grid.tile(col, row), 0))
        .collect()
}

/// The first file that two of the outputs write, with the second of them. Upper and lower case
/// count as equal: `Hill.png` and `hill.png` are one file on Windows and macOS.
pub fn same_file(outputs: &[PlannedOutput], region: &Region) -> Option<(NodeId, String)> {
    if outputs.len() < 2 {
        return None;
    }
    let mut writers: HashMap<String, NodeId> = HashMap::new();
    for out in outputs {
        for name in file_names(out, region) {
            let writer = *writers.entry(name.to_lowercase()).or_insert(out.node);
            if writer != out.node {
                return Some((out.node, name));
            }
        }
    }
    None
}
