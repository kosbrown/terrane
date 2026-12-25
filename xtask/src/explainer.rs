//! `cargo xtask explainer`: one self-contained HTML page that explains Terrane (package D2).
//!
//! The page has three inline SVG diagrams, a feature status table, a table of measured build
//! sizes, app screenshots, stills of the demo video and the video. It opens offline: images
//! are inline `data:` URIs, the styles and the small theme script are inline, and the page
//! makes no network request. It follows the system's light or dark setting, and a switch at
//! the top sets light or dark by hand. The text uses short, simple sentences (in the style of
//! ASD-STE100 Simplified Technical English).
//!
//! Inputs, all in the repository:
//!
//! | Input | Gives |
//! |---|---|
//! | `Cargo.toml` | the version |
//! | `docs/features.toml` (D3) | the status table |
//! | `tools/scale/results/*.json` (Q2) | the size table |
//! | `docs/review/result.md` (R1) | the state of the visual review |
//! | `docs/review/sheets/` (R1) | screenshots of the app and the templates |
//! | `docs/media/` (`cargo xtask video`) | the video, its stills and `demo.json` |
//!
//! ```text
//! cargo xtask explainer [--out <file>] [--video embed|link]
//! ```
//!
//! Default output: `docs/explainer/terrane-explainer.html`. `--video embed` (the default when
//! the WebM file is at most [`MAX_EMBED_BYTES`]) puts the WebM video into the page; `link`
//! points at the files in `docs/media/` next to it. Without a video, the page says how to make
//! one.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// The largest WebM file that goes into the page as a `data:` URI, bytes (8 MiB).
pub const MAX_EMBED_BYTES: u64 = 8 * 1024 * 1024;
/// The default output, relative to the workspace root.
pub const DEFAULT_OUT: &str = "docs/explainer/terrane-explainer.html";
/// Bytes in a MiB.
const MIB: f64 = 1024.0 * 1024.0;
/// Bytes in a GiB.
const GIB: f64 = 1024.0 * MIB;

/// How the page carries the video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoMode {
    /// Embed when small enough, else link.
    Auto,
    /// Always embed the WebM file.
    Embed,
    /// Link to the files in `docs/media/`.
    Link,
}

/// Options of `cargo xtask explainer`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opts {
    pub out: Option<PathBuf>,
    pub video: VideoMode,
}

impl Opts {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut opts = Opts {
            out: None,
            video: VideoMode::Auto,
        };
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--out" => opts.out = Some(PathBuf::from(it.next().ok_or("--out needs a file")?)),
                "--video" => {
                    opts.video = match it.next().map(String::as_str) {
                        Some("embed") => VideoMode::Embed,
                        Some("link") => VideoMode::Link,
                        _ => return Err("--video needs `embed` or `link`".into()),
                    }
                }
                other => return Err(format!("explainer: unknown argument `{other}`")),
            }
        }
        Ok(opts)
    }
}

pub fn run(args: &[String]) -> Result<(), String> {
    let opts = Opts::parse(args)?;
    let root = crate::root();
    let out = opts.out.clone().unwrap_or_else(|| root.join(DEFAULT_OUT));
    // links to the video are relative to the page, so both paths must be absolute
    let out = std::path::absolute(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let inputs = Inputs::read(&root)?;
    let html = render(&root, &inputs, &out, opts.video)?;
    if let Some(dir) = out.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::write(&out, &html).map_err(|e| format!("{}: {e}", out.display()))?;
    println!(
        "explainer: {} ({:.1} MiB; {} features, {} build runs)",
        out.display(),
        html.len() as f64 / MIB,
        inputs.features.len(),
        inputs.runs.len()
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Inputs

/// One row of `docs/features.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feature {
    pub group: String,
    pub name: String,
    pub status: String,
    pub proved: bool,
    pub note: String,
}

/// One measured build of Q2.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildRun {
    pub name: String,
    /// World size of the build, pixels per side.
    pub res: u64,
    /// The part that was built, pixels (width, height).
    pub region: (u64, u64),
    pub tiles: u64,
    pub wall_s: f64,
    pub peak_rss_gib: f64,
    pub disk_bytes: u64,
    pub complete: bool,
    /// The seam check passed (`None`: not run).
    pub seams_pass: Option<bool>,
    /// Tiled-against-direct windows: (bit-equal, all).
    pub windows: (usize, usize),
}

/// Everything the page reads from the repository.
pub struct Inputs {
    pub version: String,
    pub features: Vec<Feature>,
    pub features_checked: String,
    pub runs: Vec<BuildRun>,
    pub review_status: String,
    pub demo: Option<Value>,
}

impl Inputs {
    pub fn read(root: &Path) -> Result<Self, String> {
        let (features, features_checked) =
            parse_features(&read_text(&root.join("docs/features.toml"))?)?;
        Ok(Self {
            version: workspace_version(&read_text(&root.join("Cargo.toml"))?)?,
            features,
            features_checked,
            runs: read_runs(&root.join("tools/scale/results"))?,
            review_status: review_status(&read_text(&root.join("docs/review/result.md"))?),
            demo: read_text(&root.join("docs/media/demo.json"))
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok()),
        })
    }
}

fn read_text(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("explainer: {}: {e}", path.display()))
}

/// `version = "..."` of `[workspace.package]`.
pub fn workspace_version(cargo_toml: &str) -> Result<String, String> {
    let t: toml::Table = cargo_toml.parse().map_err(|e| format!("Cargo.toml: {e}"))?;
    t.get("workspace")
        .and_then(|w| w.get("package"))
        .and_then(|p| p.get("version"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| "Cargo.toml: no workspace.package.version".into())
}

/// The rows of `docs/features.toml` and its `checked` date.
pub fn parse_features(text: &str) -> Result<(Vec<Feature>, String), String> {
    let t: toml::Table = text.parse().map_err(|e| format!("features.toml: {e}"))?;
    let rows = t
        .get("feature")
        .and_then(|f| f.as_array())
        .ok_or("features.toml: no [[feature]] rows")?;
    let field = |row: &toml::Value, key: &str| {
        row.get(key)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string()
    };
    let features = rows
        .iter()
        .map(|row| Feature {
            group: field(row, "group"),
            name: field(row, "name"),
            status: field(row, "status"),
            proved: field(row, "proof") == "proved",
            note: field(row, "note"),
        })
        .collect();
    let checked = t
        .get("checked")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();
    Ok((features, checked))
}

/// The `**Status: ...**` line of the review result, without the markup.
pub fn review_status(result_md: &str) -> String {
    result_md
        .lines()
        .find_map(|l| l.trim().strip_prefix("**Status:"))
        .map(|s| s.trim_end_matches('*').trim().to_string())
        .unwrap_or_else(|| "unknown".into())
}

/// Every build of the Q2 result files, sorted by world size then name.
fn read_runs(dir: &Path) -> Result<Vec<BuildRun>, String> {
    let mut runs = Vec::new();
    let entries = fs::read_dir(dir).map_err(|e| format!("explainer: {}: {e}", dir.display()))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    for f in files {
        let v: Value = serde_json::from_str(&read_text(&f)?)
            .map_err(|e| format!("explainer: {}: {e}", f.display()))?;
        runs.extend(runs_of_result(&v));
    }
    runs.sort_by(|a, b| a.res.cmp(&b.res).then(a.name.cmp(&b.name)));
    Ok(runs)
}

/// The builds of one result file: a single build, `blocks` (several) or `cpu` and `gpu`.
pub fn runs_of_result(v: &Value) -> Vec<BuildRun> {
    let name = v["name"].as_str().unwrap_or("run");
    if let Some(blocks) = v["blocks"].as_object() {
        return blocks
            .iter()
            .filter_map(|(k, b)| build_run(&format!("{name} ({k})"), b))
            .collect();
    }
    if v.get("gpu").is_some() {
        return ["cpu", "gpu"]
            .iter()
            .filter_map(|k| build_run(&format!("{name} ({k})"), &v[*k]))
            .collect();
    }
    build_run(name, v).into_iter().collect()
}

fn build_run(name: &str, v: &Value) -> Option<BuildRun> {
    let start = v.get("start")?;
    let region = &start["region_px"];
    let windows = v["windows"].as_array().map_or((0, 0), |w| {
        let equal = w.iter().filter(|x| x["bit_equal"] == true).count();
        (equal, w.len())
    });
    Some(BuildRun {
        name: name.to_string(),
        res: start["res"].as_u64()?,
        region: (region[0].as_u64()?, region[1].as_u64()?),
        tiles: start["tiles"].as_u64().unwrap_or(0),
        wall_s: v["wall_s"].as_f64()?,
        peak_rss_gib: v["peak_rss_gib"].as_f64().unwrap_or(0.0),
        disk_bytes: v["max_disk_bytes"].as_u64().unwrap_or(0),
        complete: v["done"]["outcome"] == "complete",
        seams_pass: v["seams"]["pass"].as_bool(),
        windows,
    })
}

// ---------------------------------------------------------------------------------------------
// Small helpers

/// Escape text for HTML element content and quoted attributes.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Standard base64 with padding (RFC 4648, section 4).
pub fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> shift) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The MIME type of an image or video file by its extension.
fn mime(path: &Path) -> Result<&'static str, String> {
    match path.extension().and_then(|e| e.to_str()) {
        Some("png") => Ok("image/png"),
        Some("jpg" | "jpeg") => Ok("image/jpeg"),
        Some("webp") => Ok("image/webp"),
        Some("webm") => Ok("video/webm"),
        Some("mp4") => Ok("video/mp4"),
        _ => Err(format!("explainer: no MIME type for {}", path.display())),
    }
}

/// A file as a `data:` URI.
fn data_uri(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("explainer: {}: {e}", path.display()))?;
    Ok(format!("data:{};base64,{}", mime(path)?, base64(&bytes)))
}

/// A path from the folder of `from_file` to `to`, both under the same root (for links).
pub fn relative_link(from_file: &Path, to: &Path) -> String {
    let from_dir: Vec<_> = from_file
        .parent()
        .map(|p| p.components().collect())
        .unwrap_or_default();
    let to_parts: Vec<_> = to.components().collect();
    let common = from_dir
        .iter()
        .zip(&to_parts)
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts: Vec<String> = vec!["..".into(); from_dir.len() - common];
    parts.extend(
        to_parts[common..]
            .iter()
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    parts.join("/")
}

/// Thousands with thin spaces: 16384 -> "16 384".
fn px(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('\u{2009}');
        }
        out.push(c);
    }
    out
}

/// A byte count as MiB below one GiB, else as GiB; "-" for 0 (not measured).
pub fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    if bytes == 0 {
        "-".into()
    } else if b < GIB {
        format!("{:.0} MiB", b / MIB)
    } else {
        format!("{:.2} GiB", b / GIB)
    }
}

// ---------------------------------------------------------------------------------------------
// The page

/// The whole HTML page.
pub fn render(root: &Path, inp: &Inputs, out: &Path, video: VideoMode) -> Result<String, String> {
    let mut body = String::new();
    body.push_str(&header(inp));
    body.push_str(&section_what());
    body.push_str(&section_video(root, inp, out, video)?);
    body.push_str(&section_screens(root)?);
    body.push_str(&section_diagrams());
    body.push_str(&section_status(inp));
    body.push_str(&section_sizes(inp));
    body.push_str(&section_limits(inp));
    body.push_str(&section_get());
    body.push_str(&footer(inp));
    Ok(format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; \
         media-src data: 'self' file:; style-src 'unsafe-inline'; script-src 'unsafe-inline'\">\n\
         <meta name=\"color-scheme\" content=\"light dark\">\n\
         <title>Terrane {v}: how it works</title>\n<style>{CSS}</style>\n</head>\n<body>\n\
         <main>\n{body}</main>\n<script>{SCRIPT}</script>\n</body>\n</html>\n",
        v = esc(&inp.version)
    ))
}

fn header(inp: &Inputs) -> String {
    format!(
        "<header>\n<div class=\"theme\" role=\"group\" aria-label=\"Theme\">\
         <button type=\"button\" data-set=\"auto\">Auto</button>\
         <button type=\"button\" data-set=\"light\">Light</button>\
         <button type=\"button\" data-set=\"dark\">Dark</button></div>\n\
         <p class=\"kicker\">Terrane {v} for Linux</p>\n\
         <h1>Design terrain with a node graph</h1>\n\
         <p class=\"lead\">Terrane is a desktop app for procedural terrain. You connect nodes. \
         Each node does one step: a shape, erosion, water, colour. The app shows the result \
         in 3D while you edit. When the terrain is ready, you build it at full size and export \
         height maps, colour maps and meshes.</p>\n</header>\n",
        v = esc(&inp.version)
    )
}

fn section_what() -> String {
    "<section id=\"what\">\n<h2>What you can do</h2>\n<ul class=\"cards\">\n\
     <li><b>Start from a template.</b> Twelve templates give a working graph: mountains, \
     canyon, dunes, river valley, island, glacial valley and more.</li>\n\
     <li><b>Edit the graph.</b> More than 90 node types in 20 packs. Select a node to change its \
     settings. The preview follows each edit. Every edit can be undone.</li>\n\
     <li><b>Simulate.</b> Hydraulic and thermal erosion, rivers, lakes, sand, snow, ice \
     and plants.</li>\n\
     <li><b>Paint and draw.</b> Paint masks, draw paths and shapes directly on the \
     terrain.</li>\n\
     <li><b>Colour and light.</b> More than 2,500 palettes, colour from height and slope, \
     baked light and camera renders.</li>\n\
     <li><b>Build big.</b> The same graph builds from 1,024 to 262,144 pixels per side, in \
     tiles, on all CPU cores.</li>\n</ul>\n</section>\n"
        .to_string()
}

/// The still shown before the video plays (the 3D view of scene 3).
const POSTER_STILL: usize = 2;

/// The scenes of the video, in order (the captions of `docs/media/scenes/demo.jsonl`).
const SCENES: [&str; 6] = [
    "Start from a template",
    "Select a node and drag a slider",
    "Look at the terrain in 3D",
    "Paint a mask",
    "Apply a palette",
    "Build and export",
];

fn section_video(root: &Path, inp: &Inputs, out: &Path, mode: VideoMode) -> Result<String, String> {
    let mut s = String::from("<section id=\"video\">\n<h2>The demo video</h2>\n");
    let Some(demo) = &inp.demo else {
        s.push_str(
            "<p class=\"note\">No video yet. Run <code>cargo xtask video</code>, then run \
             <code>cargo xtask explainer</code> again.</p>\n</section>\n",
        );
        return Ok(s);
    };
    let media = root.join("docs/media");
    let webm = media.join(demo["webm"]["file"].as_str().unwrap_or("terrane-demo.webm"));
    let mp4 = media.join(demo["mp4"]["file"].as_str().unwrap_or("terrane-demo.mp4"));
    let stills: Vec<PathBuf> = demo["stills"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .map(|p| media.join(p))
                .collect()
        })
        .unwrap_or_default();
    let webm_bytes = fs::metadata(&webm).map(|m| m.len()).unwrap_or(0);
    let embed = match mode {
        VideoMode::Embed => true,
        VideoMode::Link => false,
        VideoMode::Auto => webm_bytes > 0 && webm_bytes <= MAX_EMBED_BYTES,
    };
    let poster = match stills.get(POSTER_STILL).or(stills.first()) {
        Some(p) => format!(" poster=\"{}\"", data_uri(p)?),
        None => String::new(),
    };
    let _ = write!(
        s,
        "<p>Six scenes, recorded in one take from the real app (no sound; the app shows the \
         captions). Length {:.0} s, {}.</p>\n<video controls preload=\"metadata\" width=\"1600\" \
         height=\"1000\"{poster}>\n",
        demo["duration_s"].as_f64().unwrap_or(0.0),
        esc(demo["fit"].as_str().unwrap_or("real speed"))
    );
    if embed {
        let _ = writeln!(
            s,
            "<source type=\"video/webm\" src=\"{}\">",
            data_uri(&webm)?
        );
    }
    let webm_link = relative_link(out, &webm);
    let mp4_link = relative_link(out, &mp4);
    if !embed {
        let _ = writeln!(
            s,
            "<source type=\"video/webm\" src=\"{}\">",
            esc(&webm_link)
        );
    }
    let _ = write!(
        s,
        "<source type=\"video/mp4\" src=\"{}\">\n</video>\n<p class=\"small\">Files: \
         <a href=\"{}\">MP4</a> and <a href=\"{}\">WebM</a> in <code>docs/media/</code>. {}</p>\n",
        esc(&mp4_link),
        esc(&mp4_link),
        esc(&webm_link),
        if embed {
            "The WebM video is inside this page."
        } else {
            "The video is linked, not inside this page: keep the docs folder together."
        }
    );
    s.push_str(&stills_grid(&stills)?);
    s.push_str("</section>\n");
    Ok(s)
}

fn stills_grid(stills: &[PathBuf]) -> Result<String, String> {
    let mut s = String::from("<ol class=\"stills\">\n");
    for (i, p) in stills.iter().enumerate() {
        let label = SCENES.get(i).copied().unwrap_or("Scene");
        let _ = writeln!(
            s,
            "<li><img src=\"{}\" alt=\"Still {} of the video: {}\" loading=\"lazy\">\
             <span>{}. {}</span></li>",
            data_uri(p)?,
            i + 1,
            esc(label),
            i + 1,
            esc(label)
        );
    }
    s.push_str("</ol>\n");
    Ok(s)
}

/// App screenshots of the R1 review (light and dark pairs) and the template sheet.
const SCREENS: [(&str, &str); 3] = [
    (
        "01_welcome",
        "The Welcome sheet: recent files and the templates.",
    ),
    (
        "02_editor",
        "The editor: nodes on the left, 3D preview, graph below, inspector on the right.",
    ),
    (
        "04_build",
        "The Build tab: profile, size, outputs, memory and time estimate.",
    ),
];

fn section_screens(root: &Path) -> Result<String, String> {
    let ui = root.join("docs/review/sheets/ui");
    let mut s = String::from(
        "<section id=\"screens\">\n<h2>The app</h2>\n<p>The app follows the Apple Human \
         Interface Guidelines in layout: a toolbar, a sidebar, an inspector. It has a light and \
         a dark theme. The pictures follow the theme of this page.</p>\n",
    );
    for (stem, caption) in SCREENS {
        let _ = write!(
            s,
            "<figure>\n<img class=\"only-light\" src=\"{}\" alt=\"{c} Light theme.\">\n\
             <img class=\"only-dark\" src=\"{}\" alt=\"{c} Dark theme.\">\n\
             <figcaption>{c}</figcaption>\n</figure>\n",
            data_uri(&ui.join(format!("{stem}_light.webp")))?,
            data_uri(&ui.join(format!("{stem}_dark.webp")))?,
            c = esc(caption)
        );
    }
    let _ = write!(
        s,
        "<figure>\n<img src=\"{}\" alt=\"Thumbnails of the twelve templates.\">\n\
         <figcaption>The twelve templates, rendered with the <code>terrane</code> command.\
         </figcaption>\n</figure>\n</section>\n",
        data_uri(&root.join("docs/review/sheets/templates.webp"))?
    );
    Ok(s)
}

fn section_diagrams() -> String {
    format!(
        "<section id=\"how\">\n<h2>How it works</h2>\n\
         <h3>1. The parts</h3>\n<p>A headless core does all terrain work. Node packs add the \
         node types. The command line and the app use the same core. The app draws with \
         wgpu; terrain work never needs a GPU.</p>\n<figure class=\"diagram\">{DIAGRAM_PARTS}\
         </figure>\n\
         <h3>2. From graph to files</h3>\n<p>One evaluation path serves the preview and the \
         build. The preview evaluates at 256 to 8,192 pixels. The build plans the work, \
         evaluates tiles, stores them and writes the exports.</p>\n<figure class=\"diagram\">\
         {DIAGRAM_FLOW}</figure>\n\
         <h3>3. Tiles and threads</h3>\n<p>A big build is cut into tiles. Each tile reads a \
         margin (halo) around it, so the tiles join without seams. Inside a tile, the rows \
         are cut into bands of 32. One pool of threads works on the bands. On the CPU, the \
         result does not depend on the number of threads.</p>\n<figure class=\"diagram\">\
         {DIAGRAM_TILES}</figure>\n</section>\n"
    )
}

/// Counts of features per group: (proved, not proved).
pub fn status_by_group(features: &[Feature]) -> BTreeMap<String, (usize, usize)> {
    let mut m: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for f in features {
        let e = m.entry(f.group.clone()).or_default();
        if f.proved {
            e.0 += 1;
        } else {
            e.1 += 1;
        }
    }
    m
}

fn section_status(inp: &Inputs) -> String {
    let proved = inp.features.iter().filter(|f| f.proved).count();
    let total = inp.features.len();
    let later = inp
        .features
        .iter()
        .filter(|f| f.status == "later" && !f.proved)
        .count();
    let mut s = format!(
        "<section id=\"status\">\n<h2>Feature status</h2>\n<p>The plan lists {total} features. \
         {proved} are proved by a test or a measured report. {not} are not proved yet; {later} \
         of them are planned for later. Source: <code>docs/features.toml</code>, checked \
         {checked}.</p>\n<table>\n<thead><tr><th>Group</th><th class=\"n\">Proved</th>\
         <th class=\"n\">Not proved</th></tr></thead>\n<tbody>\n",
        not = total - proved,
        checked = esc(&inp.features_checked)
    );
    for (group, (yes, no)) in status_by_group(&inp.features) {
        let _ = writeln!(
            s,
            "<tr><td>{}</td><td class=\"n\">{yes}</td><td class=\"n\">{no}</td></tr>",
            esc(&group)
        );
    }
    let _ = write!(
        s,
        "</tbody>\n<tfoot><tr><td>All</td><td class=\"n\">{proved}</td><td class=\"n\">{}</td>\
         </tr></tfoot>\n</table>\n<details>\n<summary>All {total} features</summary>\n<table \
         class=\"wide\">\n<thead><tr><th>Feature</th><th>Plan</th><th>Proof</th><th>Note</th>\
         </tr></thead>\n<tbody>\n",
        total - proved
    );
    for f in &inp.features {
        let (cls, word) = if f.proved {
            ("ok", "proved")
        } else {
            ("no", "not proved")
        };
        let _ = writeln!(
            s,
            "<tr><td>{}</td><td>{}</td><td><span class=\"tag {cls}\">{word}</span></td>\
             <td>{}</td></tr>",
            esc(&f.name),
            esc(&f.status),
            esc(&f.note)
        );
    }
    s.push_str("</tbody>\n</table>\n</details>\n</section>\n");
    s
}

fn section_sizes(inp: &Inputs) -> String {
    let mut s = String::from(
        "<section id=\"sizes\">\n<h2>Sizes and measured builds</h2>\n<p>The preview \
         evaluates at 256, 1,024, 4,096 or 8,192 pixels per side. Builds go to 262,144 pixels \
         per side (256K). The table shows the builds of the scale check (package Q2) on the \
         development machine: 4 cores, 15 GB of memory, no GPU, a memory budget of 4 GiB and \
         2,048-pixel tiles. Other work ran on the machine at the same time.</p>\n\
         <div class=\"scroll\"><table class=\"wide\">\n<thead><tr><th>Run</th>\
         <th class=\"n\">World (px)</th><th class=\"n\">Built (px)</th>\
         <th class=\"n\">Tiles</th><th class=\"n\">Time</th><th class=\"n\">Peak RAM</th>\
         <th class=\"n\">Disk</th><th>Complete</th><th>Seams</th><th class=\"n\">Tiled = direct</th></tr>\
         </thead>\n<tbody>\n",
    );
    for r in &inp.runs {
        let _ = writeln!(s, "{}", size_row(r));
    }
    s.push_str(
        "</tbody>\n</table></div>\n<p class=\"small\">\"Tiled = direct\": windows of 4,096 \
         pixels built in one piece and compared with the tiled build, bit for bit; the column counts the equal windows. The GPU run \
         used the software Vulkan driver (lavapipe); its difference to the CPU is within the \
         kernel tolerance. Source: <code>tools/scale/results/</code> and \
         <code>docs/verification.md</code>.</p>\n</section>\n",
    );
    s
}

fn size_row(r: &BuildRun) -> String {
    let seams = match r.seams_pass {
        Some(true) => "<span class=\"tag ok\">pass</span>",
        Some(false) => "<span class=\"tag no\">fail</span>",
        None => "-",
    };
    let windows = if r.windows.1 == 0 {
        "-".to_string()
    } else {
        format!("{} of {}", r.windows.0, r.windows.1)
    };
    format!(
        "<tr><td class=\"name\">{}</td><td class=\"n\">{}</td><td class=\"n\">{} x {}</td>\
         <td class=\"n\">{}</td><td class=\"n\">{:.0} s</td><td class=\"n\">{:.2} GiB</td>\
         <td class=\"n\">{}</td><td>{}</td><td>{seams}</td><td class=\"n\">{windows}</td></tr>",
        esc(&r.name),
        px(r.res),
        px(r.region.0),
        px(r.region.1),
        r.tiles,
        r.wall_s,
        r.peak_rss_gib,
        size_text(r.disk_bytes),
        if r.complete { "yes" } else { "no" }
    )
}

fn section_limits(inp: &Inputs) -> String {
    format!(
        "<section id=\"limits\">\n<h2>Known limits</h2>\n<p>These limits are true for this \
         version. We report them as measured.</p>\n<ul>\n\
         <li><b>Memory.</b> Full builds use more memory than the budget: 6.0 to 8.7 GiB peak \
         with a 4 GiB budget (1.5 to 2.2 times). The use stays bounded.</li>\n\
         <li><b>Heavy chains.</b> Long erosion chains (the alpine test chain, the \
         Mountain Range template) need more memory than this machine with 15 GB gives at \
         4,096 pixels and above: the Mountain Range built 4,096 with 8.8 GiB and ran out of \
         memory at 8,192. Lighter \
         graphs build to 64K, and the scale check built 256K in blocks and one tile row. No \
         complete 256K build was made.</li>\n\
         <li><b>GPU.</b> The GPU kernels are tested for correctness on a software driver only. \
         There is no speed figure for a real GPU. Builds stay on the CPU by default.</li>\n\
         <li><b>Estimates.</b> Measured build times are 0.34 to 3.0 times the planned \
         time (7 of 12 builds within 2 times). The planned peak memory is 1.5 to 4 times too \
         low at 4,096 pixels and above.</li>\n\
         <li><b>Light.</b> The sky light is weak, so shadows look dark blue-grey.</li>\n\
         <li><b>App.</b> The template grid shows an icon, not the thumbnail. A colour node \
         shows as a flat plate in the 3D preview. The video and the screenshots come from \
         software rendering (no anti-aliasing).</li>\n\
         <li><b>Platform.</b> Linux x86_64 only, tested on Ubuntu 24.04 (glibc 2.39).</li>\n\
         </ul>\n<p><b>Visual review (gate R1):</b> {}. The reviewer is the user.</p>\n\
         </section>\n",
        esc(&inp.review_status)
    )
}

fn section_get() -> String {
    "<section id=\"get\">\n<h2>Get it and run it</h2>\n<ol>\n\
     <li>Make the package: <code>cargo xtask package</code>. It writes a <code>.tar.gz</code> \
     file.</li>\n<li>Unpack it and run <code>./install.sh</code>. Or run \
     <code>bin/terrane-app</code> directly.</li>\n\
     <li>Use the command line for builds without the app: <code>terrane build \
     project.terrane --out folder</code>.</li>\n</ol>\n<p>Read <code>README.md</code> for \
     the details.</p>\n</section>\n"
        .to_string()
}

fn footer(inp: &Inputs) -> String {
    format!(
        "<footer><p>Made by <code>cargo xtask explainer</code> from the files in the \
         repository. Terrane {}.</p></footer>\n",
        esc(&inp.version)
    )
}

// ---------------------------------------------------------------------------------------------
// Styles, script and diagrams

const CSS: &str = r#"
:root{--bg:#f6f6f8;--card:#fff;--text:#1d1d1f;--muted:#5f6068;--line:#d8d8de;--accent:#0a66d8;--ok:#1d7a3a;--no:#a1521b;--box:#eef3fb;--box2:#f3efe6;--box3:#eaf5ee;--tile:#dfe6f0;--band1:#5b8def;--band2:#e0904a;--band3:#4ea672;--band4:#a679d6;color-scheme:light}
@media (prefers-color-scheme:dark){:root:not([data-theme=light]){--bg:#16171a;--card:#1f2024;--text:#ececf0;--muted:#a3a4ad;--line:#36373d;--accent:#5aa2ff;--ok:#5fcf85;--no:#f0a36a;--box:#1f2c42;--box2:#3a3122;--box3:#1d3527;--tile:#2a3140;color-scheme:dark}}
:root[data-theme=dark]{--bg:#16171a;--card:#1f2024;--text:#ececf0;--muted:#a3a4ad;--line:#36373d;--accent:#5aa2ff;--ok:#5fcf85;--no:#f0a36a;--box:#1f2c42;--box2:#3a3122;--box3:#1d3527;--tile:#2a3140;color-scheme:dark}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--text);font:17px/1.55 system-ui,-apple-system,"Segoe UI",Inter,Roboto,sans-serif}
main{max-width:1040px;margin:0 auto;padding:32px 24px 64px}
header{padding:24px 0 8px;position:relative}
h1{font-size:40px;line-height:1.15;margin:4px 0 12px;letter-spacing:-.01em}
h2{font-size:28px;margin:56px 0 12px}
h3{font-size:20px;margin:28px 0 8px}
p,li{max-width:72ch}
.kicker{color:var(--accent);font-weight:600;margin:0}
.lead{font-size:20px;color:var(--muted)}
.small,.note,figcaption{color:var(--muted);font-size:15px}
code{font:14px/1.4 ui-monospace,"JetBrains Mono",monospace;background:var(--card);border:1px solid var(--line);border-radius:5px;padding:1px 5px}
a{color:var(--accent)}
.theme{position:absolute;right:0;top:20px;display:flex;border:1px solid var(--line);border-radius:8px;overflow:hidden}
.theme button{font:inherit;font-size:14px;padding:5px 12px;border:0;background:var(--card);color:var(--text);cursor:pointer}
.theme button[aria-pressed=true]{background:var(--accent);color:#fff}
.cards{list-style:none;padding:0;display:grid;grid-template-columns:repeat(auto-fill,minmax(300px,1fr));gap:12px}
.cards li{background:var(--card);border:1px solid var(--line);border-radius:12px;padding:14px 16px}
video,figure img{width:100%;height:auto;border-radius:10px;border:1px solid var(--line);background:#000;display:block}
figure{margin:20px 0}
.stills{list-style:none;padding:0;display:grid;grid-template-columns:repeat(3,1fr);gap:10px}
.stills img{width:100%;border-radius:8px;border:1px solid var(--line);display:block}
.stills span{font-size:14px;color:var(--muted)}
.diagram{background:var(--card);border:1px solid var(--line);border-radius:12px;padding:12px}
.diagram svg{width:100%;height:auto;display:block}
svg text{fill:var(--text);font:14px system-ui,sans-serif}
svg .t-small{font-size:12px;fill:var(--muted)}
svg .b1{fill:var(--box);stroke:var(--line)} svg .b2{fill:var(--box2);stroke:var(--line)} svg .b3{fill:var(--box3);stroke:var(--line)}
svg .arrow{stroke:var(--muted);stroke-width:1.6;fill:none;marker-end:url(#ah)}
svg .ah{fill:var(--muted)}
svg .tile{fill:var(--tile);stroke:var(--muted);stroke-opacity:.45} svg .halo{fill:none;stroke:var(--accent);stroke-width:2;stroke-dasharray:6 4}
svg .k1{fill:var(--band1)} svg .k2{fill:var(--band2)} svg .k3{fill:var(--band3)} svg .k4{fill:var(--band4)}
table{border-collapse:collapse;margin:12px 0;background:var(--card);border-radius:10px;overflow:hidden;font-size:15px}
th,td{padding:7px 12px;border-bottom:1px solid var(--line);text-align:left;vertical-align:top}
th{font-weight:600} td.n,th.n{text-align:right;font-variant-numeric:tabular-nums;white-space:nowrap}
tfoot td{font-weight:600}
.wide{width:100%} td.name{white-space:nowrap}
.scroll{overflow-x:auto} .scroll table{font-size:14px} .scroll th,.scroll td{padding:6px 8px}
.tag{border-radius:6px;padding:1px 7px;font-size:13px;white-space:nowrap;border:1px solid currentColor}
.tag.ok{color:var(--ok)} .tag.no{color:var(--no)}
details{margin:12px 0} summary{cursor:pointer;color:var(--accent)}
.only-dark{display:none}
@media (prefers-color-scheme:dark){:root:not([data-theme=light]) .only-dark{display:block}:root:not([data-theme=light]) .only-light{display:none}}
:root[data-theme=dark] .only-dark{display:block} :root[data-theme=dark] .only-light{display:none}
footer{margin-top:64px;border-top:1px solid var(--line)}
@media (max-width:700px){.theme{position:static;margin-bottom:12px;width:max-content}.stills{grid-template-columns:1fr 1fr}h1{font-size:30px}}
"#;

/// The theme switch: Auto follows the system; the choice is kept for this page only.
const SCRIPT: &str = r#"
(function(){var r=document.documentElement,b=document.querySelectorAll('.theme button');
function set(m){if(m==='auto'){r.removeAttribute('data-theme')}else{r.setAttribute('data-theme',m)}
b.forEach(function(x){x.setAttribute('aria-pressed',String(x.dataset.set===m))})}
b.forEach(function(x){x.addEventListener('click',function(){set(x.dataset.set)})});set('auto')})();
"#;

/// Diagram 1: the crates and their direction of use (plan 2.1).
const DIAGRAM_PARTS: &str = r##"<svg viewBox="0 0 960 330" role="img" aria-label="Diagram: the parts of Terrane. Colour and core at the bottom, then testkit and light, then twenty node packs, then the node list, then the command line and the app.">
<defs><marker id="ah" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path class="ah" d="M0,0L10,5L0,10z"/></marker></defs>
<rect class="b1" x="20" y="130" width="130" height="60" rx="10"/><text x="85" y="157" text-anchor="middle">Colour</text><text class="t-small" x="85" y="176" text-anchor="middle">Oklab, palettes</text>
<rect class="b1" x="190" y="130" width="150" height="60" rx="10"/><text x="265" y="157" text-anchor="middle">Core</text><text class="t-small" x="265" y="176" text-anchor="middle">fields, graph, engine, IO</text>
<rect class="b1" x="380" y="70" width="140" height="50" rx="10"/><text x="450" y="100" text-anchor="middle">Light</text>
<rect class="b1" x="380" y="200" width="140" height="50" rx="10"/><text x="450" y="230" text-anchor="middle">Testkit</text>
<rect class="b3" x="560" y="120" width="150" height="80" rx="10"/><text x="635" y="152" text-anchor="middle">20 node packs</text><text class="t-small" x="635" y="172" text-anchor="middle">90+ node types</text><text class="t-small" x="635" y="188" text-anchor="middle">CPU kernels</text>
<rect class="b1" x="560" y="250" width="150" height="56" rx="10"/><text x="635" y="275" text-anchor="middle">GPU kernels</text><text class="t-small" x="635" y="293" text-anchor="middle">by node type, optional</text>
<rect class="b1" x="740" y="130" width="90" height="60" rx="10"/><text x="785" y="165" text-anchor="middle">Nodes</text>
<rect class="b2" x="860" y="70" width="90" height="56" rx="10"/><text x="905" y="95" text-anchor="middle">terrane</text><text class="t-small" x="905" y="113" text-anchor="middle">command</text>
<rect class="b2" x="860" y="200" width="90" height="56" rx="10"/><text x="905" y="225" text-anchor="middle">App</text><text class="t-small" x="905" y="243" text-anchor="middle">egui, wgpu</text>
<path class="arrow" d="M150,160H186"/><path class="arrow" d="M340,150L376,104"/><path class="arrow" d="M340,170L376,218"/>
<path class="arrow" d="M340,160H556"/><path class="arrow" d="M520,100L556,140"/>
<path class="arrow" d="M710,160H736"/><path class="arrow" d="M830,150L856,104"/><path class="arrow" d="M830,170L856,220"/>
<path class="arrow" d="M710,278H905V260"/>
<text class="t-small" x="20" y="40">An arrow means "is used by". Packs never use each other. Only the app and the GPU parts link wgpu.</text>
</svg>"##;

/// Diagram 2: one evaluation path for the preview and the build (plan 2.5, 5).
const DIAGRAM_FLOW: &str = r##"<svg viewBox="0 0 960 300" role="img" aria-label="Diagram: the node graph goes to the engine. The engine feeds the preview at 256 to 8192 pixels and the build. The build plans, evaluates tiles, stores them and writes exports.">
<rect class="b3" x="20" y="115" width="140" height="70" rx="10"/><text x="90" y="145" text-anchor="middle">Node graph</text><text class="t-small" x="90" y="165" text-anchor="middle">.terrane document</text>
<rect class="b1" x="200" y="115" width="160" height="70" rx="10"/><text x="280" y="145" text-anchor="middle">Engine</text><text class="t-small" x="280" y="165" text-anchor="middle">requests, cache, budget</text>
<rect class="b1" x="410" y="30" width="200" height="70" rx="10"/><text x="510" y="60" text-anchor="middle">Preview</text><text class="t-small" x="510" y="80" text-anchor="middle">256 → 1K → 4K → 8K px</text>
<rect class="b2" x="660" y="30" width="140" height="70" rx="10"/><text x="730" y="60" text-anchor="middle">3D view</text><text class="t-small" x="730" y="80" text-anchor="middle">while you edit</text>
<rect class="b1" x="410" y="200" width="100" height="60" rx="10"/><text x="460" y="235" text-anchor="middle">Plan</text>
<rect class="b1" x="530" y="200" width="110" height="60" rx="10"/><text x="585" y="227" text-anchor="middle">Tiles</text><text class="t-small" x="585" y="245" text-anchor="middle">all cores</text>
<rect class="b1" x="660" y="200" width="110" height="60" rx="10"/><text x="715" y="227" text-anchor="middle">Tile store</text><text class="t-small" x="715" y="245" text-anchor="middle">resume</text>
<rect class="b2" x="790" y="190" width="150" height="80" rx="10"/><text x="865" y="218" text-anchor="middle">Exports</text><text class="t-small" x="865" y="238" text-anchor="middle">height, colour,</text><text class="t-small" x="865" y="254" text-anchor="middle">masks, meshes</text>
<g class="arrow"><path d="M160,150H196"/><path d="M360,140L406,72"/><path d="M360,160L406,226"/><path d="M610,65H656"/><path d="M510,230H526"/><path d="M640,230H656"/><path d="M770,230H786"/></g>
<text class="t-small" x="410" y="290">Build: a separate process, from the app or the command line.</text>
</svg>"##;

/// Diagram 3: tiles with a halo, bands of 32 rows, one thread pool (plan 2.5, 2.9).
const DIAGRAM_TILES: &str = r##"<svg viewBox="0 0 960 320" role="img" aria-label="Diagram: a world cut into 4 by 4 tiles. One tile has a dashed halo around it. That tile is cut into bands of 32 rows, and four threads take the bands in turn.">
<g>
<rect class="tile" x="40" y="30" width="60" height="60"/><rect class="tile" x="100" y="30" width="60" height="60"/><rect class="tile" x="160" y="30" width="60" height="60"/><rect class="tile" x="220" y="30" width="60" height="60"/>
<rect class="tile" x="40" y="90" width="60" height="60"/><rect class="tile" x="100" y="90" width="60" height="60"/><rect class="tile" x="160" y="90" width="60" height="60"/><rect class="tile" x="220" y="90" width="60" height="60"/>
<rect class="tile" x="40" y="150" width="60" height="60"/><rect class="tile" x="100" y="150" width="60" height="60"/><rect class="tile" x="160" y="150" width="60" height="60"/><rect class="tile" x="220" y="150" width="60" height="60"/>
<rect class="tile" x="40" y="210" width="60" height="60"/><rect class="tile" x="100" y="210" width="60" height="60"/><rect class="tile" x="160" y="210" width="60" height="60"/><rect class="tile" x="220" y="210" width="60" height="60"/>
<rect class="b3" x="100" y="90" width="60" height="60"/>
<rect class="halo" x="86" y="76" width="88" height="88" rx="4"/>
</g>
<text x="40" y="300">World in tiles (2,048 px each)</text>
<text class="t-small" x="190" y="72">halo</text>
<path class="arrow" d="M300,120H380"/>
<g>
<rect class="k1" x="400" y="30" width="220" height="28"/><rect class="k2" x="400" y="60" width="220" height="28"/><rect class="k3" x="400" y="90" width="220" height="28"/><rect class="k4" x="400" y="120" width="220" height="28"/>
<rect class="k1" x="400" y="150" width="220" height="28"/><rect class="k2" x="400" y="180" width="220" height="28"/><rect class="k3" x="400" y="210" width="220" height="28"/><rect class="k4" x="400" y="240" width="220" height="28"/>
</g>
<text x="400" y="300">One tile in bands of 32 rows</text>
<path class="arrow" d="M640,150H700"/>
<rect class="k1" x="720" y="40" width="24" height="24" rx="4"/><text x="756" y="58">Thread 1</text>
<rect class="k2" x="720" y="80" width="24" height="24" rx="4"/><text x="756" y="98">Thread 2</text>
<rect class="k3" x="720" y="120" width="24" height="24" rx="4"/><text x="756" y="138">Thread 3</text>
<rect class="k4" x="720" y="160" width="24" height="24" rx="4"/><text x="756" y="178">Thread 4</text>
<text class="t-small" x="720" y="220">One pool per process.</text>
<text class="t-small" x="720" y="240">Sums are added in a fixed order,</text>
<text class="t-small" x="720" y="260">so 1 or 4 threads give</text>
<text class="t-small" x="720" y="280">the same result on the CPU.</text>
</svg>"##;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn base64_matches_rfc_4648_vectors() {
        let cases = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (raw, enc) in cases {
            assert_eq!(base64(raw.as_bytes()), enc, "{raw}");
        }
        assert_eq!(base64(&[0xff, 0xfe, 0xfd]), "//79");
    }

    #[test]
    fn escape_covers_markup_characters() {
        assert_eq!(
            esc(r#"<a href="x">&'</a>"#),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;&lt;/a&gt;"
        );
    }

    #[test]
    fn relative_links_climb_out_of_the_page_folder() {
        let l = relative_link(
            Path::new("/r/docs/explainer/page.html"),
            Path::new("/r/docs/media/v.webm"),
        );
        assert_eq!(l, "../media/v.webm");
    }

    #[test]
    fn thousands_get_thin_spaces() {
        assert_eq!(px(262144), "262\u{2009}144");
        assert_eq!(px(1024), "1\u{2009}024");
        assert_eq!(px(256), "256");
    }

    #[test]
    fn sizes_switch_from_mib_to_gib() {
        assert_eq!(size_text(0), "-");
        assert_eq!(size_text(5 * 1024 * 1024), "5 MiB");
        assert_eq!(size_text(3 * 1024 * 1024 * 1024 / 2), "1.50 GiB");
    }

    #[test]
    fn options_parse() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let o = Opts::parse(&a(&["--out", "x.html", "--video", "link"])).unwrap();
        assert_eq!(o.video, VideoMode::Link);
        assert_eq!(o.out, Some(PathBuf::from("x.html")));
        assert!(Opts::parse(&a(&["--video", "stream"])).is_err());
    }

    #[test]
    fn features_parse_and_group() {
        let text = r#"
checked = "2026-12-23"
[[feature]]
group = "A"
name = "One"
status = "v1"
proof = "proved"
note = "n"
[[feature]]
group = "A"
name = "Two"
status = "later"
proof = "not proved"
"#;
        let (f, checked) = parse_features(text).unwrap();
        assert_eq!(checked, "2026-12-23");
        assert_eq!(f.len(), 2);
        assert!(f[0].proved && !f[1].proved);
        assert_eq!(status_by_group(&f)["A"], (1, 1));
        assert!(parse_features("x = 1").is_err());
    }

    #[test]
    fn review_status_is_read_from_the_bold_line() {
        let md = "# Title\n\n**Status: signed off (2026-12-23)**\n";
        assert_eq!(review_status(md), "signed off (2026-12-23)");
        assert_eq!(review_status("nothing"), "unknown");
    }

    fn run_json(res: u64) -> Value {
        json!({
            "start": {"res": res, "region_px": [4096, 2048], "tiles": 2},
            "wall_s": 3.5, "peak_rss_gib": 0.9, "max_disk_bytes": 1024,
            "done": {"outcome": "complete"}, "seams": {"pass": true},
            "windows": [{"bit_equal": true}, {"bit_equal": false}]
        })
    }

    #[test]
    fn result_files_of_every_shape_give_runs() {
        let mut one = run_json(16384);
        one["name"] = json!("light-16k");
        let r = runs_of_result(&one);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].region, (4096, 2048));
        assert_eq!(r[0].windows, (1, 2));
        assert!(r[0].complete && r[0].seams_pass == Some(true));

        let blocks =
            json!({"name": "b", "blocks": {"far": run_json(262144), "origin": run_json(262144)}});
        let r = runs_of_result(&blocks);
        assert_eq!(
            r.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(),
            ["b (far)", "b (origin)"]
        );

        let gpu =
            json!({"name": "g", "cpu": run_json(8192), "gpu": run_json(8192), "gpu_vs_cpu": {}});
        assert_eq!(runs_of_result(&gpu).len(), 2);

        assert!(runs_of_result(&json!({"name": "empty"})).is_empty());
    }

    #[test]
    fn the_page_is_self_contained_and_complete() {
        let root = crate::root();
        let inputs = Inputs::read(&root).unwrap();
        assert!(inputs.features.len() > 100, "features.toml rows");
        assert!(!inputs.runs.is_empty(), "Q2 results");
        let out = root.join(DEFAULT_OUT);
        let html = render(&root, &inputs, &out, VideoMode::Link).unwrap();
        assert_eq!(html.matches("<svg ").count(), 3, "three inline diagrams");
        for bad in ["src=\"http", "href=\"http", "url(http", "@import"] {
            assert!(!html.contains(bad), "external reference {bad}");
        }
        for img in html.split("<img ").skip(1) {
            assert!(
                img.trim_start().contains("src=\"data:image/"),
                "inline image"
            );
        }
        assert!(html.contains("data-theme"), "theme switch");
        assert!(html.contains(&inputs.review_status));
    }

    #[test]
    fn known_limits_carry_the_measured_m4_figures() {
        let inputs = Inputs::read(&crate::root()).unwrap();
        let limits = section_limits(&inputs);
        // The M3 figure (2 to 25 times too low) was replaced by Q1b's measured costs
        // (docs/perf/final/README.md, "Error of the estimate").
        assert!(!limits.contains("2 to 25"), "stale M3 estimate error");
        assert!(
            limits.contains("0.34 to 3.0"),
            "Q1b measured / estimate range"
        );
        // The Mountain Range template finished at 4,096 px (8.82 GiB) and failed at 8,192.
        assert!(limits.contains("8.8 GiB"), "Q1b 4K mountain peak");
    }
}
