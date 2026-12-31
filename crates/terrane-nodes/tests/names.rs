//! The registry against `docs/names.md` (gate G1, approved names; gate HG2, proposed names):
//! every registered node's label and type id is a row of the approved tables or of the
//! proposed table, every approved row of a pack that registers nodes is registered, the
//! approved option names are the option labels the nodes use, and every node carries its docs
//! (the help text the inspector card and Help > Node Reference show). Added by the M2 contract
//! verifier; the proposed rows and the strict check by HG2.
//!
//! Strict check (HG2): with `TERRANE_NAMES_STRICT=1` the test
//! `strict_no_used_name_is_only_proposed` fails while a registered node, or an option label
//! that a node uses, still has a row with the status *proposed*. It runs at the M2.5 merge,
//! after the user approved the names:
//! `TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use terrane_core::params::ParamKind;
use terrane_core::registry::Registry;

fn names_md() -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/names.md");
    std::fs::read_to_string(p).expect("docs/names.md")
}

/// The cells of a table row (`| a | b |` -> `["a", "b"]`); `None` for other lines, the header
/// separator included.
fn row_cells(line: &str) -> Option<Vec<&str>> {
    let t = line.trim();
    if !t.starts_with('|') || t.starts_with("|---") {
        return None;
    }
    let inner = t.trim_start_matches('|').trim_end_matches('|');
    Some(inner.split('|').map(str::trim).collect())
}

/// The table rows of `md` with the `## ` and `### ` headings they stand under.
fn rows(md: &str) -> Vec<(String, String, Vec<&str>)> {
    let (mut h2, mut h3) = (String::new(), String::new());
    let mut out = Vec::new();
    for line in md.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            h2 = h.trim().to_string();
            h3.clear();
            continue;
        }
        if let Some(h) = line.strip_prefix("### ") {
            h3 = h.trim().to_string();
            continue;
        }
        if let Some(c) = row_cells(line) {
            out.push((h2.clone(), h3.clone(), c));
        }
    }
    out
}

const PROPOSED_SECTION: &str = "Proposed names (gate HG2)";

fn is_proposed(status: &str) -> bool {
    status.starts_with("proposed")
}

/// `type id -> label` of every approved node row: the "Nodes by pack" tables, and rows of the
/// proposed table whose status was changed to `approved` in place.
fn approved_nodes(md: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (h2, h3, c) in rows(md) {
        let (label, id, status) = if h2 == "Nodes by pack" && c.len() >= 3 {
            (c[0], c[1], c[2])
        } else if h2 == PROPOSED_SECTION && h3 == "Proposed nodes" && c.len() >= 5 {
            (c[1], c[2], c[4])
        } else {
            continue;
        };
        let id = id.trim_matches('`');
        if id.contains('.') && status == "approved" {
            out.insert(id.to_string(), label.to_string());
        }
    }
    out
}

/// `type id -> label` of every approved row of the "Nodes by pack" tables: the nodes that a
/// pack which registers nodes must have.
fn pack_table_nodes(md: &str) -> BTreeMap<String, String> {
    rows(md)
        .into_iter()
        .filter(|(h2, _, c)| h2 == "Nodes by pack" && c.len() >= 3 && c[2] == "approved")
        .map(|(_, _, c)| (c[1].trim_matches('`'), c[0]))
        .filter(|(id, _)| id.contains('.'))
        .map(|(id, label)| (id.to_string(), label.to_string()))
        .collect()
}

/// `type id -> label` of every node row whose status is still *proposed*: the "Proposed
/// nodes" table, and any row of "Nodes by pack" that carries a proposed status.
fn proposed_nodes(md: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (h2, h3, c) in rows(md) {
        let (label, id, status) = if h2 == "Nodes by pack" && c.len() >= 3 {
            (c[0], c[1], c[2])
        } else if h2 == PROPOSED_SECTION && h3 == "Proposed nodes" && c.len() >= 5 {
            (c[1], c[2], c[4])
        } else {
            continue;
        };
        let id = id.trim_matches('`');
        if id.contains('.') && is_proposed(status) {
            out.insert(id.to_string(), label.to_string());
        }
    }
    out
}

/// `where -> names` of every option row of the proposed table whose status is still
/// *proposed*. A cell may group names with `;` (e.g. shapes; blends) and may end with a
/// remark in brackets.
fn proposed_options(md: &str) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for (h2, h3, c) in rows(md) {
        if h2 != PROPOSED_SECTION || h3 != "Proposed option names" || c.len() < 4 {
            continue;
        }
        if c[0] == "Where" || !is_proposed(c[3]) {
            continue;
        }
        out.insert(c[0].to_string(), split_names(c[1]));
    }
    out
}

/// The names of a cell of the proposed option table. Names are separated by `,` or `;`
/// outside brackets, so a name may hold a bracket (`Top-hat (bright)`, `OpenGL (Y up)`). A
/// bracket that is a remark, not part of a name, is dropped: one whose text holds a comma or
/// more than three words (`Godot (names of the target engines, used only ...)`).
fn split_names(cell: &str) -> Vec<String> {
    let mut items = Vec::new();
    let (mut cur, mut depth) = (String::new(), 0usize);
    for ch in cell.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' | ';' if depth == 0 => {
                items.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(ch);
    }
    items.push(cur);
    items
        .iter()
        .map(|item| strip_remark(item).trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// `item` without the bracket groups that are remarks (see [`split_names`]).
fn strip_remark(item: &str) -> String {
    let mut out = String::new();
    let mut rest = item;
    while let Some(open) = rest.find('(') {
        let Some(len) = rest[open..].find(')') else {
            break;
        };
        let inner = &rest[open + 1..open + len];
        let remark = inner.contains(',') || inner.split_whitespace().count() > 3;
        if remark {
            out.push_str(rest[..open].trim_end());
        } else {
            out.push_str(&rest[..=open + len]);
        }
        rest = &rest[open + len + 1..];
    }
    out.push_str(rest);
    out
}

/// The approved option names of the row whose first cell is `where_`.
fn approved_options(md: &str, where_: &str) -> Vec<String> {
    for line in md.lines() {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        if cells.len() >= 4 && cells[1] == where_ {
            return cells[2].split(", ").map(|s| s.trim().to_string()).collect();
        }
    }
    panic!("no row `{where_}` in docs/names.md");
}

fn registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

/// The problems of the registry against the node rows: a registered node needs an approved
/// or a proposed row with its label; an approved "Nodes by pack" row of a pack that registers
/// nodes needs its node. A row of the HG2 table needs no node yet (its package may come later).
fn node_errors(md: &str, r: &Registry) -> Vec<String> {
    let approved = approved_nodes(md);
    let proposed = proposed_nodes(md);
    let mut packs = BTreeSet::new();
    let mut errors = Vec::new();
    for n in r.iter() {
        let s = n.spec();
        if s.pack() == "trial" || s.pack() == "fixture" {
            continue;
        }
        packs.insert(s.pack());
        match approved.get(s.type_id).or_else(|| proposed.get(s.type_id)) {
            None => errors.push(format!(
                "`{}` ({}) is neither an approved nor a proposed type id",
                s.type_id, s.label
            )),
            Some(l) if l != s.label => errors.push(format!(
                "`{}`: label `{}`, docs/names.md has `{l}`",
                s.type_id, s.label
            )),
            Some(_) => {}
        }
    }
    // Approved rows of the HG2 table may name nodes of later packages (HL, M3 to M5): only
    // the "Nodes by pack" tables list nodes that must already be registered.
    for (id, label) in &pack_table_nodes(md) {
        let pack = id.split('.').next().unwrap_or("");
        if packs.contains(pack) && r.get(id).is_none() {
            errors.push(format!("approved node `{id}` ({label}) is not registered"));
        }
    }
    errors
}

#[test]
fn registered_nodes_match_the_approved_names() {
    let md = names_md();
    let approved = approved_nodes(&md);
    assert!(approved.len() > 60, "parsed only {} rows", approved.len());
    let errors = node_errors(&md, &registry());
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn the_proposed_rows_are_parsed() {
    let md = names_md();
    let nodes = proposed_nodes(&md);
    let options = proposed_options(&md);
    // Before approval: 23 node rows and 24 option rows (HG2, 2026-12-20). After approval the
    // rows move to the approved tables; the parser must then still find the approved ones.
    let approved = approved_nodes(&md);
    for (id, label) in &nodes {
        assert!(id.contains('.'), "bad proposed type id `{id}`");
        assert!(!label.is_empty(), "empty label for `{id}`");
        assert!(
            !approved.contains_key(id),
            "`{id}` is both approved and proposed"
        );
    }
    for (row, names) in &options {
        assert!(
            !names.is_empty(),
            "proposed option row `{row}` has no names"
        );
    }
    if let Some(n) = options.get("Point Stamp shapes and blends") {
        assert_eq!(
            n,
            &["Crater", "Cone", "Dome", "Island", "Input", "Max", "Add"]
        );
    }
    if let Some(n) = options.get("Splat presets") {
        assert_eq!(n, &["Unity", "Unreal", "Godot"]);
    }
    if let Some(n) = options.get("Mask Morphology operations") {
        assert_eq!(
            n,
            &[
                "Grow",
                "Shrink",
                "Open",
                "Close",
                "Top-hat (bright)",
                "Top-hat (dark)"
            ]
        );
    }
    if let Some(n) = options.get("Normal map conventions") {
        assert_eq!(n, &["OpenGL (Y up)", "DirectX (Y down)"]);
    }
}

/// Names with a bracket stay whole; a bracketed remark is dropped (fixes the HG2 parser,
/// which cut every cell at the first ` (` and so never checked `Top-hat (bright)`).
#[test]
fn split_names_keeps_brackets_inside_names() {
    assert_eq!(
        split_names("Grow, Shrink, Top-hat (bright), Top-hat (dark)"),
        ["Grow", "Shrink", "Top-hat (bright)", "Top-hat (dark)"]
    );
    assert_eq!(
        split_names("Crater, Cone; Max, Add"),
        ["Crater", "Cone", "Max", "Add"]
    );
    assert_eq!(
        split_names(
            "Unity, Unreal, Godot (names of the target engines, used only to describe the file layout)"
        ),
        ["Unity", "Unreal", "Godot"]
    );
    assert_eq!(
        split_names("OpenGL (Y up), DirectX (Y down)"),
        ["OpenGL (Y up)", "DirectX (Y down)"]
    );
    assert_eq!(split_names("A (one two three four)"), ["A"]);
}

/// The strict check sees the class labels of Landform Classes (mask names and legend, not
/// Enum options) and the bracketed Mask Morphology labels.
#[test]
fn strict_check_sees_class_labels_and_bracketed_options() {
    let md = names_md();
    let r = registry();
    let planted = format!(
        "{md}\n## {PROPOSED_SECTION}\n\n### Proposed option names\n\n\
         | Where | Names | Package | Status |\n|---|---|---|---|\n\
         | Planted classes | Ridge, Footslope | test | proposed 2026-12-20, awaiting approval |\n\
         | Planted morphology | Top-hat (bright) | test | proposed 2026-12-20, awaiting approval |\n"
    );
    let mut targets = OPTION_TARGETS.to_vec();
    targets.push((
        "Planted classes",
        Target::Nodes(&["datamaps.landform_classes"], None),
    ));
    targets.push((
        "Planted morphology",
        Target::Nodes(&["basic.mask_morphology"], None),
    ));
    let v = strict_violations(&planted, &r, &targets);
    for want in [
        "`Ridge` (Planted classes)",
        "`Footslope` (Planted classes)",
        "`Top-hat (bright)` (Planted morphology)",
    ] {
        assert!(v.iter().any(|e| e.contains(want)), "missed {want}: {v:?}");
    }
    let classes = used_labels(&r, "datamaps.landform_classes", None);
    for (_, label) in terrane_pack_datamaps::landform_classes::CLASSES {
        assert!(classes.contains(label), "{label} not seen: {classes:?}");
    }
}

/// Where the names of a proposed option row are used: the nodes (empty = every registered
/// node) and the parameter id (`None` = every Enum parameter, every output and every action of
/// those nodes). `App` rows are commands of the app, not of a node; `Tools` rows are commands,
/// flags and file names of the command-line tools (`terrane`, `cargo xtask`). This test cannot
/// see either.
#[derive(Clone, Copy)]
enum Target {
    Nodes(&'static [&'static str], Option<&'static str>),
    App,
    Tools,
}

/// Every proposed option row of docs/names.md and where its names are used. A new proposed
/// option row needs an entry here (`proposed_option_rows_have_a_target` checks it). The
/// package that builds the option may narrow the target to its parameter id.
const OPTION_TARGETS: &[(&str, Target)] = &[
    (
        "Natural Ways names (1.2.7)",
        Target::Nodes(&["resources.natural_ways"], None),
    ),
    (
        "Settlements names (1.2.7)",
        Target::Nodes(&["resources.settlements"], None),
    ),
    (
        "Resource Map names (1.2.7)",
        Target::Nodes(&["resources.resource_map"], None),
    ),
    (
        "Landform kinds (new)",
        Target::Nodes(&["landform.landform"], Some("kind")),
    ),
    (
        "Noise kinds (new)",
        Target::Nodes(&["basic.noise"], Some("kind")),
    ),
    (
        "Noise cellular modes (new)",
        Target::Nodes(&["basic.noise"], None),
    ),
    (
        "Noise kinds (later)",
        Target::Nodes(&["basic.noise"], Some("kind")),
    ),
    (
        "Mask Morphology operations",
        Target::Nodes(&["basic.mask_morphology"], None),
    ),
    (
        "Mask Regions modes",
        Target::Nodes(&["basic.mask_regions"], None),
    ),
    (
        "Landform Classes classes",
        Target::Nodes(&["datamaps.landform_classes"], None),
    ),
    (
        "Terrain Metrics modes",
        Target::Nodes(&["datamaps.terrain_metrics"], None),
    ),
    (
        "Drainage Metrics outputs",
        Target::Nodes(&["datamaps.drainage_metrics"], None),
    ),
    (
        "Feature Select modes",
        Target::Nodes(&["datamaps.feature_select"], None),
    ),
    (
        "Path Roughen modes",
        Target::Nodes(&["path.path_roughen"], None),
    ),
    (
        "Hydraulic Erosion bedrock modes",
        Target::Nodes(&["erosion.hydraulic_erosion"], Some("bedrock_mode")),
    ),
    (
        "Water Bodies flood options",
        Target::Nodes(&["water.water_bodies"], Some("flood")),
    ),
    (
        "Relief Shade lights (new)",
        Target::Nodes(&["render.relief_shade"], Some("lights")),
    ),
    (
        "Water Tint presets (new)",
        Target::Nodes(&["color.water_tint"], None),
    ),
    (
        "Value Lines options (new)",
        Target::Nodes(&["carto.value_lines"], None),
    ),
    // Every node that routes with ops::flow MFD gets `flow_spread` (HR8).
    (
        "Flow spread options",
        Target::Nodes(&[], Some("flow_spread")),
    ),
    (
        "Flow accumulation methods",
        Target::Nodes(&["water.water_bodies", "datamaps.drainage_metrics"], None),
    ),
    // The stream-power solve; the names are distinctive, so every node is scanned.
    (
        "Hydraulic Erosion routing options",
        Target::Nodes(&[], None),
    ),
    (
        "Coastline Shaper modes",
        Target::Nodes(&["water.coastline_shaper"], None),
    ),
    (
        "Point Stamp shapes and blends",
        Target::Nodes(&["compose.point_stamp"], None),
    ),
    (
        "Seamless Tile modes",
        Target::Nodes(&["compose.seamless_tile"], None),
    ),
    (
        "Output layouts (new)",
        Target::Nodes(&["basic.output"], None),
    ),
    ("Splat presets", Target::Nodes(&["basic.output"], None)),
    (
        "Normal map conventions",
        Target::Nodes(&["basic.output"], None),
    ),
    (
        "Rock Layers modes (new)",
        Target::Nodes(&["surface.rock_layers"], None),
    ),
    // Save as preset, Apply preset (HL2) and Replace with (HL13) are app menu commands.
    ("Node actions (new)", Target::App),
    // GLB mesh (HL10): an option of the Output node's format.
    (
        "Output formats (new)",
        Target::Nodes(&["basic.output"], None),
    ),
    // Copy and paste parameters, notes (HL13) and card previews (HL19): graph menu items.
    ("Node menu items (new)", Target::App),
    // The inspector's preset menu and the built-in preset names (HL2): app, not node options.
    ("Preset menu (new)", Target::App),
    // The Enum options of Light Bake and Camera View (N20).
    (
        "Render node options (new)",
        Target::Nodes(&["render.light_bake", "render.camera_view"], None),
    ),
    // Up Axis and its options, and the Curves input of Output (HL25).
    (
        "Output USD scene options (new)",
        Target::Nodes(&["basic.output"], None),
    ),
    // The Tempestarium option of Layout of Output (X1).
    (
        "Output Tempestarium layout (new)",
        Target::Nodes(&["basic.output"], Some("layout")),
    ),
    // `terrane export tempestarium` flags and files (X1), `terrane examples render` (HL24),
    // `cargo xtask package` (D1), `cargo xtask explainer` and `video` (D2).
    ("Tempestarium export (new)", Target::Tools),
    ("Examples command (new)", Target::Tools),
    ("Linux package (new)", Target::Tools),
    ("Explainer and video commands (new)", Target::Tools),
    // The Blender add-on zip and its licence in the Linux package (release 1.0.0).
    ("Blender add-on in the package (new)", Target::Tools),
    // The viewport's Layers chip, switches and View menu actions (M4 viewport layers).
    ("Viewport layers (new)", Target::App),
    ("Viewport layer actions (new)", Target::App),
    ("Viewport layers review fixes (new)", Target::App),
    // The File menu command, file browser and sheet of Import heightmap, and the Import
    // settings and Refine sections of the Import node's inspector (M4 guide): app labels.
    ("Import heightmap command (new)", Target::App),
    ("Import settings (new)", Target::App),
    ("Refine chips (new)", Target::App),
    // The fix rounds of the guided tutorial and of Generate heightmap (M4 guide): app labels,
    // probe keys and tutorial condition kinds.
    ("Tutorial review fixes (new)", Target::App),
    ("Generate heightmap, review fixes (new)", Target::App),
    // The parameter, option and output labels of the climate pack (N21b, M5), and its
    // template.
    (
        "Climate node labels (new)",
        Target::Nodes(&["climate.climate", "climate.weather_state"], None),
    ),
    ("Climate template (new)", Target::App),
    // The droplet options of Hydraulic Erosion (HL23, M5).
    (
        "Hydraulic Erosion droplet options (new)",
        Target::Nodes(&["erosion.hydraulic_erosion"], Some("droplet_flow")),
    ),
    // The File menu item, window, add-on and files of the live link (HL31, M5): app labels.
    ("Live link to Blender (new)", Target::App),
    // Guide 2: the lessons "Build a terrain from scratch" and "How nodes work" (step titles,
    // the "Do it for me" button, condition kinds, the Welcome caption).
    ("Guide 2 lessons (new)", Target::App),
    // Guide 2: the graph hints (Start here card, port tooltips, Add next chips, Help menu).
    ("Guide 2 graph hints (new)", Target::App),
    // Guide 2: the Node guide window, its page headings and the "?" buttons that open it.
    ("Guide 2 node guide (new)", Target::App),
    // The six new kinds of Generate heightmap and their sheet labels: app labels and probe keys.
    ("Generate heightmap kinds (new)", Target::App),
    // The Globe view of the viewport: app labels, settings and the probe.
    ("Globe view (new)", Target::App),
    // The work layout (spec section 11): panel names, View menu items, action ids, shortcuts
    // and the prefs key `ui.layout`; and the help texts and probe of its first packages.
    ("Workspace layout (new)", Target::App),
    ("Workspace layout help texts (new)", Target::App),
    ("Workspace layout cards and graph header (new)", Target::App),
    ("Workspace layout library and properties (new)", Target::App),
];

/// The labels a node uses for `param` (`None`: all Enum options, outputs and actions).
fn used_labels(r: &Registry, type_id: &str, param: Option<&str>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let Some(n) = r.get(type_id) else {
        return out;
    };
    let s = n.spec();
    for p in s.params {
        if param.is_some_and(|id| id != p.id) {
            continue;
        }
        if let ParamKind::Enum { options, .. } = p.kind {
            out.extend(options.iter().map(|(_, l)| l.to_string()));
        }
    }
    if param.is_none() {
        out.extend(s.outputs.iter().map(|o| o.label.to_string()));
        out.extend(s.actions.iter().map(|a| a.label.to_string()));
        out.extend(content_labels(type_id).iter().map(|l| l.to_string()));
    }
    out
}

/// Labels a node shows that are neither an Enum option, an output nor an action: the class
/// names of a class map (legend and mask names). A node whose spec cannot list such labels
/// gets an entry here so the strict check sees them.
fn content_labels(type_id: &str) -> Vec<&'static str> {
    match type_id {
        "datamaps.landform_classes" => terrane_pack_datamaps::landform_classes::CLASSES
            .iter()
            .map(|(_, label)| *label)
            .collect(),
        _ => Vec::new(),
    }
}

/// Every registered node or used option name that has only a proposed row in `md`. An empty
/// list means the strict check passes.
fn strict_violations(md: &str, r: &Registry, targets: &[(&str, Target)]) -> Vec<String> {
    let approved = approved_nodes(md);
    let mut out = Vec::new();
    for (id, label) in proposed_nodes(md) {
        if r.get(&id).is_some() && !approved.contains_key(&id) {
            out.push(format!(
                "node `{id}` ({label}) is registered but only proposed"
            ));
        }
    }
    for (row, names) in proposed_options(md) {
        let Some((_, target)) = targets.iter().find(|(w, _)| *w == row) else {
            out.push(format!(
                "proposed option row `{row}` has no target in this test"
            ));
            continue;
        };
        let Target::Nodes(ids, param) = *target else {
            continue;
        };
        let ids: Vec<&str> = if ids.is_empty() {
            r.iter().map(|n| n.spec().type_id).collect()
        } else {
            ids.to_vec()
        };
        for id in ids {
            let used = used_labels(r, id, param);
            for name in &names {
                if used.contains(name) {
                    out.push(format!(
                        "option `{name}` ({row}) is used by `{id}` but only proposed"
                    ));
                }
            }
        }
    }
    out
}

#[test]
fn proposed_option_rows_have_a_target() {
    let md = names_md();
    let rows = proposed_options(&md);
    let mut errors = Vec::new();
    for row in rows.keys() {
        if !OPTION_TARGETS.iter().any(|(w, _)| w == row) {
            errors.push(format!(
                "proposed option row `{row}`: add it to OPTION_TARGETS"
            ));
        }
    }
    let mentioned: BTreeSet<&str> = rows_where(&md);
    for (w, _) in OPTION_TARGETS {
        if !mentioned.contains(w) {
            errors.push(format!("OPTION_TARGETS row `{w}` is not in docs/names.md"));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// The first cells of every table row of `md` (to see whether a target row still exists, with
/// any status).
fn rows_where(md: &str) -> BTreeSet<&str> {
    rows(md)
        .into_iter()
        .filter_map(|(_, _, c)| c.first().copied())
        .collect()
}

/// Every option name of the tables "Option names inside nodes" and "Proposed option names",
/// whatever its status.
fn option_table_names(md: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (h2, h3, c) in rows(md) {
        let in_table = h2 == "Option names inside nodes"
            || (h2 == PROPOSED_SECTION && h3 == "Proposed option names");
        if in_table && c.len() >= 3 && c[0] != "Where" {
            out.extend(split_names(c[1]));
        }
    }
    out
}

/// Packs whose every Enum option label must have a row in docs/names.md (approved or
/// proposed). The packs of M3 that add option labels are listed here; the older packs were
/// approved with gate G1 before option rows were kept.
const PACKS_WITH_OPTION_ROWS: &[&str] = &["render"];

/// The option labels of the packs in [`PACKS_WITH_OPTION_ROWS`] that no option row of `md`
/// names, as `` `label` (type id) ``.
fn options_without_a_row(md: &str, r: &Registry) -> Vec<String> {
    let named = option_table_names(md);
    let mut missing = Vec::new();
    for n in r.iter() {
        let s = n.spec();
        if !PACKS_WITH_OPTION_ROWS.contains(&s.pack()) {
            continue;
        }
        for label in option_labels(r, s.type_id) {
            if !named.contains(&label) {
                missing.push(format!("`{label}` ({})", s.type_id));
            }
        }
    }
    missing
}

/// Every option label of the render pack (N20) has a row, so the user sees it before the
/// M3 merge (gap N20 of the M3 review); without the row the check reports the labels.
#[test]
fn render_option_labels_have_a_names_row() {
    let md = names_md();
    let r = registry();
    let missing = options_without_a_row(&md, &r);
    assert!(
        missing.is_empty(),
        "no docs/names.md row: {}",
        missing.join(", ")
    );
    let row_start = md
        .find("| Render node options (new) |")
        .expect("render row");
    let row_end = row_start + md[row_start..].find('\n').expect("row end");
    let without_row = format!("{}{}", &md[..row_start], &md[row_end + 1..]);
    let missing = options_without_a_row(&without_row, &r);
    for want in [
        "`Beauty Only` (render.camera_view)",
        "`Two` (render.light_bake)",
    ] {
        assert!(
            missing.iter().any(|m| m == want),
            "missed {want}: {missing:?}"
        );
    }
}

/// A planted proposed row makes the strict check fail and the normal check pass.
#[test]
fn strict_check_fails_on_a_planted_proposed_row() {
    let md = names_md();
    let r = registry();
    let before = strict_violations(&md, &r, OPTION_TARGETS).len();
    // A registered, approved node whose row goes back to proposed.
    let approved_row = "| Clamp | `basic.clamp` | approved |";
    assert!(md.contains(approved_row), "row of basic.clamp not found");
    let planted = md.replace(
        approved_row,
        "| Clamp | `basic.clamp` | proposed 2026-12-20, awaiting approval |",
    );
    assert!(
        node_errors(&planted, &r).is_empty(),
        "a proposed row must be accepted by the normal check"
    );
    let v = strict_violations(&planted, &r, OPTION_TARGETS);
    assert!(
        v.iter().any(|e| e.contains("`basic.clamp`")),
        "strict check missed the planted node row: {v:?}"
    );
    // A proposed option row with a name a node already uses.
    let planted = format!(
        "{md}\n## {PROPOSED_SECTION}\n\n### Proposed option names\n\n\
         | Where | Names | Package | Status |\n|---|---|---|---|\n\
         | Planted modes | Talus | test | proposed 2026-12-20, awaiting approval |\n"
    );
    let mut targets = OPTION_TARGETS.to_vec();
    targets.push((
        "Planted modes",
        Target::Nodes(&["erosion.thermal_erosion"], None),
    ));
    let v = strict_violations(&planted, &r, &targets);
    assert_eq!(v.len(), before + 1, "{v:?}");
    assert!(
        v.iter().any(|e| e.contains("`Talus` (Planted modes)")),
        "{v:?}"
    );
    // A proposed option row without a target is a violation too.
    let v = strict_violations(&planted, &r, OPTION_TARGETS);
    assert!(
        v.iter()
            .any(|e| e.contains("`Planted modes` has no target")),
        "{v:?}"
    );
}

/// The strict check of gate HG2. Off by default (build agents register proposed names);
/// `TERRANE_NAMES_STRICT=1` turns it on at the M2.5 merge.
#[test]
fn strict_no_used_name_is_only_proposed() {
    let md = names_md();
    let v = strict_violations(&md, &registry(), OPTION_TARGETS);
    if std::env::var("TERRANE_NAMES_STRICT").as_deref() == Ok("1") {
        assert!(
            v.is_empty(),
            "TERRANE_NAMES_STRICT=1: {} name(s) in use are only proposed (approve them in \
             docs/names.md first):\n{}",
            v.len(),
            v.join("\n")
        );
    } else if !v.is_empty() {
        eprintln!(
            "names: {} used name(s) are only proposed (fails with TERRANE_NAMES_STRICT=1):\n{}",
            v.len(),
            v.join("\n")
        );
    }
}

/// Rows of M4 names whose approval by the user is recorded in `docs/dev/m4/names-approval.md`
/// (2026-12-23, "Approve all names"). Their status must read `approved` in `docs/names.md`.
const USER_APPROVED_M4_ROWS: &[&str] = &[
    "Tempestarium export (new)",
    "Output Tempestarium layout (new)",
    "Explainer and video commands (new)",
];

/// The recorded M4 approval is applied: the rows above are no longer only proposed, so the
/// strict check passes for the Tempestarium layout option of Output.
#[test]
fn recorded_m4_approvals_are_applied() {
    let md = names_md();
    for name in USER_APPROVED_M4_ROWS {
        let status = rows(&md)
            .into_iter()
            .find(|(_, _, c)| c.first() == Some(name))
            .and_then(|(_, _, c)| c.last().map(|s| s.to_string()));
        assert_eq!(
            status.as_deref(),
            Some("approved"),
            "row `{name}` of docs/names.md"
        );
    }
}

/// The labels of the options of every Enum parameter of `type_id`.
fn option_labels(r: &Registry, type_id: &str) -> BTreeSet<String> {
    let n = r
        .get(type_id)
        .unwrap_or_else(|| panic!("{type_id} not registered"));
    let s = n.spec();
    let mut out = BTreeSet::new();
    for p in s.params {
        if let ParamKind::Enum { options, .. } = p.kind {
            out.extend(options.iter().map(|(_, l)| l.to_string()));
        }
    }
    out
}

#[test]
fn approved_option_names_are_used_by_the_nodes() {
    let md = names_md();
    let r = registry();
    let rows = [
        ("Landform kinds", "landform.landform"),
        ("Surface Style styles", "surface.surface_style"),
        ("Thermal Erosion modes", "erosion.thermal_erosion"),
        ("Map Sheet styles", "carto.map_sheet"),
        ("Palette Map mode", "color.palette_map"),
    ];
    let mut errors = Vec::new();
    for (row, id) in rows {
        let have = option_labels(&r, id);
        for name in approved_options(&md, row) {
            if !have.contains(&name) {
                errors.push(format!(
                    "{row}: `{name}` is not an option of {id} (has {have:?})"
                ));
            }
        }
    }
    // Rock presets are graph presets of the rock pack, not an option of a node.
    let presets: BTreeSet<String> = terrane_pack_rock::presets::PRESETS
        .iter()
        .map(|p| p.label.to_string())
        .collect();
    for name in approved_options(&md, "Rock presets") {
        if !presets.contains(&name) {
            errors.push(format!("rock preset `{name}` missing (have {presets:?})"));
        }
    }
    // Node actions (render's actions belong to N20, M3).
    let mut actions = BTreeSet::new();
    for n in r.iter() {
        actions.extend(n.spec().actions.iter().map(|a| a.label.to_string()));
    }
    for name in approved_options(&md, "Node actions") {
        if name != "Render" && !actions.contains(&name) {
            errors.push(format!(
                "action `{name}` is not used by any node (have {actions:?})"
            ));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// `where -> names` of every M2.5 row of the proposed option table that the user approved in
/// place (status `approved ...`; the Package cell names M2.5). Rows of later packages (HL)
/// are left out: their nodes may not exist yet when they are approved.
fn approved_m25_options(md: &str) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for (h2, h3, c) in rows(md) {
        if h2 != PROPOSED_SECTION || h3 != "Proposed option names" || c.len() < 4 {
            continue;
        }
        if c[0] != "Where" && c[2].contains("M2.5") && c[3].starts_with("approved") {
            out.insert(c[0].to_string(), split_names(c[1]));
        }
    }
    out
}

/// Every name of an approved M2.5 option row that no target node uses (HG2, HR14: the names
/// test checks the new options once they are approved, not only the old approved rows).
fn approved_option_errors(md: &str, r: &Registry, targets: &[(&str, Target)]) -> Vec<String> {
    let mut out = Vec::new();
    for (row, names) in approved_m25_options(md) {
        let Some((_, target)) = targets.iter().find(|(w, _)| *w == row) else {
            out.push(format!(
                "approved option row `{row}` has no target in this test"
            ));
            continue;
        };
        let Target::Nodes(ids, param) = *target else {
            continue;
        };
        let ids: Vec<&str> = if ids.is_empty() {
            r.iter().map(|n| n.spec().type_id).collect()
        } else {
            ids.to_vec()
        };
        let mut used = BTreeSet::new();
        for id in ids {
            used.extend(used_labels(r, id, param));
        }
        for name in names {
            if !used.contains(&name) {
                out.push(format!(
                    "approved option `{name}` ({row}) is not used by its node(s)"
                ));
            }
        }
    }
    out
}

/// `md` with the status of every M2.5 option row set to `approved`, as the user's approval
/// will set it.
fn approve_m25_option_rows(md: &str) -> String {
    md.lines()
        .map(|l| match row_cells(l) {
            Some(c) if c.len() >= 4 && c[2].contains("M2.5") && is_proposed(c[3]) => {
                l.replace(c[3], "approved")
            }
            _ => l.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// HR14 and HG2: once an M2.5 option row is approved, each of its names must be an option
/// (or output, action, class label) of its node(s). Checked on docs/names.md as it is, and on a
/// copy with every M2.5 option row approved (so the check already runs before the approval);
/// a misspelt approved name is reported.
#[test]
fn approved_m25_option_names_are_used_by_the_nodes() {
    let md = names_md();
    let r = registry();
    let errors = approved_option_errors(&md, &r, OPTION_TARGETS);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    let approved = approve_m25_option_rows(&md);
    let rows = approved_m25_options(&approved);
    for row in [
        "Landform kinds (new)",
        "Mask Morphology operations",
        "Landform Classes classes",
    ] {
        assert!(
            rows.contains_key(row),
            "`{row}` not approved in the copy: {rows:?}"
        );
    }
    let errors = approved_option_errors(&approved, &r, OPTION_TARGETS);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    let planted = approved.replace("Cirque, Valley Head,", "Cirque, Valley Hed,");
    let errors = approved_option_errors(&planted, &r, OPTION_TARGETS);
    assert!(
        errors
            .iter()
            .any(|e| e.contains("`Valley Hed` (Landform kinds (new))")),
        "{errors:?}"
    );
}

#[test]
fn every_node_has_its_docs() {
    let r = registry();
    let mut errors = Vec::new();
    for n in r.iter() {
        let s = n.spec();
        if s.pack() == "trial" || s.pack() == "fixture" {
            continue;
        }
        if s.help.trim().is_empty() {
            errors.push(format!("{}: no node help", s.type_id));
        }
        for p in s.params {
            if p.help.trim().is_empty() {
                errors.push(format!("{}: param `{}` has no help", s.type_id, p.id));
            }
        }
        for a in s.actions {
            if a.help.trim().is_empty() {
                errors.push(format!("{}: action `{}` has no help", s.type_id, a.id));
            }
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
