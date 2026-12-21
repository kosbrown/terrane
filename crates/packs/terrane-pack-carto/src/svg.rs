//! The "Export SVG" action of the Map Sheet: the vector form of the sheet.
//!
//! The contours are traced with marching squares on the evaluated height, stitched into
//! closed loops or lines that end on the border, and simplified (Douglas-Peucker, tolerance in
//! SVG pixels). The file holds, in drawing order: the paper, the grid, plain contours, index
//! contours, depth contours (under the sea), water edges, the coastline, the height labels
//! (the same placement as the raster sheet; text with a paper halo) and the scale bar and north
//! arrow. The longer side of the sheet is `svg_size` pixels (at most 8,192). North is up.
//! Number text is deterministic (at most two decimals).

use crate::contour::{self, Contour};
use crate::sheet::{
    COAST_WIDTH, FONT_EM, FieldSampler, GRID_WIDTH, INDEX_WIDTH, Label, Settings, Shape, Sheet,
    furniture, grid_spacing, place_labels,
};
use crate::style::hex;
use std::fmt::Write as _;
use terrane_color::topographic as topo;
use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::ops::fmath;

/// Largest sheet side in SVG pixels.
pub const MAX_SVG_SIZE: u32 = 8192;
/// File name the action writes.
pub const SVG_FILE: &str = "map-sheet.svg";

/// A number with at most two decimals, no trailing zeros, never `-0` or a non-finite value.
pub fn num(v: f64) -> String {
    let v = if v.is_finite() { v } else { 0.0 };
    let mut s = format!("{:.2}", (v * 100.0).round() / 100.0);
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" { "0".into() } else { s }
}

/// XML text escape.
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// What the export produced (for tests and the action's statistics).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SvgStats {
    pub contours: usize,
    pub closed: usize,
    pub points: usize,
    pub labels: usize,
}

/// Writes the SVG text of a sheet. `height` (and `water`) cover the whole world.
pub fn export_svg(
    height: &Field,
    water: Option<&Field>,
    s: &Settings,
    sheet: &Sheet,
    seed: u64,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<(String, SvgStats), NodeError> {
    let size = s.svg_size.clamp(16, MAX_SVG_SIZE) as f64;
    let world = sheet.rect.size();
    let k = size / world.x.max(world.y).max(1e-9);
    let unit_px = sheet.unit * k;
    let mut w = SvgWriter {
        out: String::new(),
        sheet,
        k,
        unit_px,
        lw: (s.line_width * unit_px).max(0.1),
        tol: s.simplify.max(0.0) / k,
        cancel,
    };
    let mut stats = SvgStats::default();
    w.header(s)?;
    if s.grid {
        w.grid(s)?;
    }
    let range = finite_range(height);
    if s.contours {
        w.contour_groups(height, s, range, &mut stats)?;
    }
    if cancel() {
        return Err(NodeError::Cancelled);
    }
    w.water_and_coast(height, water, s, range)?;
    let labels = place_labels(&FieldSampler::new(height), s, sheet, seed, sheet.rect);
    stats.labels = labels.len();
    w.labels(&labels, s)?;
    w.furniture(&furniture(s, sheet), s)?;
    w.line(format_args!("</svg>"))?;
    Ok((w.out, stats))
}

/// The SVG text being written, with the map from world metres to SVG pixels.
struct SvgWriter<'a> {
    out: String,
    sheet: &'a Sheet,
    /// SVG pixels per metre.
    k: f64,
    /// SVG pixels per sheet unit.
    unit_px: f64,
    /// Contour line width, SVG pixels.
    lw: f64,
    /// Simplification tolerance of traced lines, metres.
    tol: f64,
    cancel: &'a (dyn Fn() -> bool + Sync),
}

impl SvgWriter<'_> {
    /// Writes one line of text.
    fn line(&mut self, text: std::fmt::Arguments) -> Result<(), NodeError> {
        self.out
            .write_fmt(text)
            .map_err(|e| NodeError::Failed(format!("svg: {e}")))?;
        self.out.push('\n');
        Ok(())
    }

    /// A world point in SVG pixels (y down, north up).
    fn tf(&self, p: [f64; 2]) -> [f64; 2] {
        let r = self.sheet.rect;
        [(p[0] - r.min.x) * self.k, (r.max.y - p[1]) * self.k]
    }

    /// The `points` attribute of a polygon or polyline in world metres.
    fn points_attr(&self, pts: &[[f64; 2]]) -> String {
        let pts: Vec<String> = pts
            .iter()
            .map(|p| {
                let q = self.tf(*p);
                format!("{},{}", num(q[0]), num(q[1]))
            })
            .collect();
        pts.join(" ")
    }

    /// Sheet size in SVG pixels.
    fn size_px(&self) -> (f64, f64) {
        let world = self.sheet.rect.size();
        (
            (world.x * self.k).round().max(1.0),
            (world.y * self.k).round().max(1.0),
        )
    }

    /// The XML declaration, the `<svg>` element, the title and the paper.
    fn header(&mut self, s: &Settings) -> Result<(), NodeError> {
        let (wpx, hpx) = self.size_px();
        self.line(format_args!(r#"<?xml version="1.0" encoding="UTF-8"?>"#))?;
        self.line(format_args!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 {} {}">"#,
            num(wpx),
            num(hpx),
            num(wpx),
            num(hpx)
        ))?;
        self.line(format_args!(
            "<title>Map Sheet ({})</title>",
            escape(s.style.id)
        ))?;
        self.line(format_args!(
            r#"<rect id="paper" x="0" y="0" width="{}" height="{}" fill="{}"/>"#,
            num(wpx),
            num(hpx),
            hex(s.style.paper)
        ))
    }

    /// One straight line between two world points.
    fn segment(&mut self, a: [f64; 2], b: [f64; 2]) -> Result<(), NodeError> {
        let (a, b) = (self.tf(a), self.tf(b));
        self.line(format_args!(
            r#"<path d="M{} {}L{} {}"/>"#,
            num(a[0]),
            num(a[1]),
            num(b[0]),
            num(b[1])
        ))
    }

    /// Grid lines every grid spacing metres from the world origin: north-south lines first.
    fn grid(&mut self, s: &Settings) -> Result<(), NodeError> {
        let g = grid_spacing(s, self.sheet);
        let st = &s.style;
        self.line(format_args!(
            r#"<g id="grid" fill="none" stroke="{}" stroke-opacity="{}" stroke-width="{}">"#,
            hex(st.grid),
            num(st.grid_alpha as f64),
            num((GRID_WIDTH * self.lw).max(0.5))
        ))?;
        let r = self.sheet.rect;
        // A cap on the number of lines, for a spacing far too small for the sheet.
        let mut n = 0;
        let mut x = (r.min.x / g).ceil() * g;
        while x <= r.max.x && n < 10_000 {
            self.segment([x, r.min.y], [x, r.max.y])?;
            x += g;
            n += 1;
        }
        let mut y = (r.min.y / g).ceil() * g;
        while y <= r.max.y && n < 20_000 {
            self.segment([r.min.x, y], [r.max.x, y])?;
            y += g;
            n += 1;
        }
        self.line(format_args!("</g>"))
    }

    /// Plain, index and depth contours, one group each. `range` is the finite height range.
    fn contour_groups(
        &mut self,
        height: &Field,
        s: &Settings,
        range: (f64, f64),
        stats: &mut SvgStats,
    ) -> Result<(), NodeError> {
        let levels = contour::levels(range.0, range.1, s.interval)?;
        let lines = self.simplified_contours(height, &levels)?;
        let n = s.index_every as i64;
        let sea_level = self.sheet.sea_level;
        let group_of = |c: &Contour| {
            let l = levels[c.level];
            if s.sea && l < sea_level {
                2
            } else if n > 0 && ((l / s.interval).round() as i64).rem_euclid(n) == 0 {
                1
            } else {
                0
            }
        };
        let st = &s.style;
        let lw = self.lw;
        let groups = [
            ("contours", st.contour, st.contour_alpha, lw),
            ("index-contours", st.index, st.index_alpha, INDEX_WIDTH * lw),
            ("depth-contours", st.depth, topo::DEPTH_CONTOUR_ALPHA, lw),
        ];
        for (gi, (id, col, alpha, width)) in groups.iter().enumerate() {
            let members = lines.iter().filter(|c| group_of(c) == gi);
            self.group(id, *col, *alpha, *width, members, stats)?;
        }
        Ok(())
    }

    /// The water edge (water mask 0.5) and the coastline (sea level, when it is inside the
    /// finite height `range`).
    fn water_and_coast(
        &mut self,
        height: &Field,
        water: Option<&Field>,
        s: &Settings,
        (lo, hi): (f64, f64),
    ) -> Result<(), NodeError> {
        let st = &s.style;
        let lw = self.lw;
        if let Some(wf) = water {
            let lines = self.simplified_contours(wf, &[0.5])?;
            self.group(
                "water",
                st.water_line,
                1.0,
                lw,
                lines.iter(),
                &mut SvgStats::default(),
            )?;
        }
        let sea_level = self.sheet.sea_level;
        if s.sea && lo < sea_level && sea_level <= hi {
            let lines = self.simplified_contours(height, &[sea_level])?;
            self.group(
                "coast",
                st.coast,
                1.0,
                COAST_WIDTH * lw,
                lines.iter(),
                &mut SvgStats::default(),
            )?;
        }
        Ok(())
    }

    /// The height labels: text along the contour with a paper halo.
    fn labels(&mut self, labels: &[Label], s: &Settings) -> Result<(), NodeError> {
        if labels.is_empty() {
            return Ok(());
        }
        let st = &s.style;
        let fs = s.label_size * self.unit_px;
        self.line(format_args!(
            r#"<g id="labels" font-family="sans-serif" font-size="{}" fill="{}" stroke="{}" stroke-width="{}" stroke-opacity="0.8" paint-order="stroke" text-anchor="middle" dominant-baseline="central">"#,
            num(fs * FONT_EM),
            hex(st.text),
            hex(st.paper),
            num(0.45 * fs)
        ))?;
        for l in labels {
            let p = self.tf(l.pos);
            let deg = fmath::atan2_64(-l.dir[1], l.dir[0]).to_degrees();
            self.line(format_args!(
                r#"<text x="{}" y="{}" transform="rotate({} {} {})">{}</text>"#,
                num(p[0]),
                num(p[1]),
                num(deg),
                num(p[0]),
                num(p[1]),
                escape(&l.text)
            ))?;
        }
        self.line(format_args!("</g>"))
    }

    /// The scale bar and the north arrow.
    fn furniture(&mut self, shapes: &[Shape], s: &Settings) -> Result<(), NodeError> {
        if shapes.is_empty() {
            return Ok(());
        }
        let st = &s.style;
        self.line(format_args!(r#"<g id="furniture">"#))?;
        for sh in shapes {
            match sh {
                Shape::Fill { poly, ink, alpha } => self.line(format_args!(
                    r#"<polygon points="{}" fill="{}" fill-opacity="{}"/>"#,
                    self.points_attr(poly),
                    hex(ink.rgb(st)),
                    num(*alpha as f64)
                ))?,
                Shape::Stroke {
                    pts,
                    width,
                    ink,
                    closed,
                } => {
                    let tag = if *closed { "polygon" } else { "polyline" };
                    self.line(format_args!(
                        r#"<{tag} points="{}" fill="none" stroke="{}" stroke-width="{}"/>"#,
                        self.points_attr(pts),
                        hex(ink.rgb(st)),
                        num(width * self.k)
                    ))?
                }
                Shape::Text {
                    text,
                    pos,
                    size,
                    ink,
                } => {
                    let q = self.tf(*pos);
                    self.line(format_args!(
                        r#"<text x="{}" y="{}" font-family="sans-serif" font-size="{}" fill="{}" text-anchor="middle" dominant-baseline="central">{}</text>"#,
                        num(q[0]),
                        num(q[1]),
                        num(size * self.k * FONT_EM),
                        hex(ink.rgb(st)),
                        escape(text)
                    ))?
                }
            }
        }
        self.line(format_args!("</g>"))
    }

    /// One group of contour lines as `<path>` elements; counts them in `stats`.
    fn group<'c>(
        &mut self,
        id: &str,
        col: [f32; 3],
        alpha: f32,
        width: f64,
        lines: impl Iterator<Item = &'c Contour>,
        stats: &mut SvgStats,
    ) -> Result<(), NodeError> {
        self.line(format_args!(
            r#"<g id="{id}" fill="none" stroke="{}" stroke-opacity="{}" stroke-width="{}" stroke-linejoin="round" stroke-linecap="round">"#,
            hex(col),
            num(alpha as f64),
            num(width)
        ))?;
        for c in lines {
            if c.points.len() < 2 {
                continue;
            }
            let d = self.path_data(c);
            self.line(format_args!(r#"<path d="{d}"/>"#))?;
            stats.contours += 1;
            stats.closed += c.closed as usize;
            stats.points += c.points.len();
        }
        self.line(format_args!("</g>"))
    }

    /// The `d` attribute of a contour: `M x y L x y ...`, `Z` when closed.
    fn path_data(&self, c: &Contour) -> String {
        let mut d = String::new();
        for (i, p) in c.points.iter().enumerate() {
            let q = self.tf(*p);
            let _ = write!(
                d,
                "{}{} {}",
                if i == 0 { "M" } else { "L" },
                num(q[0]),
                num(q[1])
            );
        }
        if c.closed {
            d.push('Z');
        }
        d
    }

    /// The contours of `field` at `levels`, each simplified.
    fn simplified_contours(
        &self,
        field: &Field,
        levels: &[f64],
    ) -> Result<Vec<Contour>, NodeError> {
        Ok(contour::trace(field, levels, self.cancel)?
            .iter()
            .map(|c| contour::simplify(c, self.tol))
            .collect())
    }
}

/// The finite min and max of channel 0 (0..0 when there is none).
fn finite_range(f: &Field) -> (f64, f64) {
    let ch = f.channels.max(1) as usize;
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for v in f.data().iter().step_by(ch) {
        if v.is_finite() {
            lo = lo.min(*v as f64);
            hi = hi.max(*v as f64);
        }
    }
    if lo > hi { (0.0, 0.0) } else { (lo, hi) }
}

#[cfg(test)]
pub mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn numbers_are_short_and_finite() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(1.256), "1.26");
        assert_eq!(num(-0.001), "0");
        assert_eq!(num(f64::NAN), "0");
        assert_eq!(num(10.5), "10.5");
        assert_eq!(escape("a<b&\"c\">"), "a&lt;b&amp;&quot;c&quot;&gt;");
    }

    /// A small well-formedness check: tags nest and close, attributes are quoted, text has no
    /// raw `<` or `&` outside entities. Returns the element names in document order.
    pub fn check_xml(s: &str) -> Result<Vec<String>, String> {
        let body = s
            .strip_prefix(r#"<?xml version="1.0" encoding="UTF-8"?>"#)
            .ok_or("no XML declaration")?;
        let mut stack: Vec<String> = Vec::new();
        let mut names = Vec::new();
        let mut rest = body;
        let mut roots = 0;
        while let Some(lt) = rest.find('<') {
            let text = &rest[..lt];
            check_text(text)?;
            if !text.trim().is_empty() && stack.is_empty() {
                return Err(format!("text outside the root: {text:?}"));
            }
            let gt = rest[lt..].find('>').ok_or("unclosed tag")? + lt;
            let tag = &rest[lt + 1..gt];
            rest = &rest[gt + 1..];
            if let Some(name) = tag.strip_prefix('/') {
                let open = stack.pop().ok_or(format!("stray </{name}>"))?;
                if open != name.trim() {
                    return Err(format!("<{open}> closed by </{name}>"));
                }
                continue;
            }
            let selfclosing = tag.ends_with('/');
            let tag = tag.trim_end_matches('/');
            let name: String = tag.chars().take_while(|c| !c.is_whitespace()).collect();
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return Err(format!("bad element name {name:?}"));
            }
            check_attrs(&tag[name.len()..])?;
            if stack.is_empty() {
                roots += 1;
            }
            names.push(name.clone());
            if !selfclosing {
                stack.push(name);
            }
        }
        check_text(rest)?;
        if !rest.trim().is_empty() {
            return Err("text after the root".into());
        }
        if !stack.is_empty() {
            return Err(format!("unclosed elements {stack:?}"));
        }
        if roots != 1 {
            return Err(format!("{roots} root elements"));
        }
        Ok(names)
    }

    fn check_text(t: &str) -> Result<(), String> {
        let mut r = t;
        while let Some(i) = r.find('&') {
            let semi = r[i..].find(';').ok_or("bare &")? + i;
            let ent = &r[i + 1..semi];
            if !["amp", "lt", "gt", "quot", "apos"].contains(&ent) {
                return Err(format!("unknown entity {ent}"));
            }
            r = &r[semi + 1..];
        }
        Ok(())
    }

    fn check_attrs(a: &str) -> Result<(), String> {
        let mut r = a.trim();
        let mut seen = std::collections::BTreeSet::new();
        while !r.is_empty() {
            let eq = r
                .find('=')
                .ok_or(format!("attribute without value: {r:?}"))?;
            let key = r[..eq].trim();
            if key.is_empty()
                || !key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == ':')
            {
                return Err(format!("bad attribute name {key:?}"));
            }
            if !seen.insert(key.to_string()) {
                return Err(format!("duplicate attribute {key}"));
            }
            let v = r[eq + 1..].trim_start();
            let v = v
                .strip_prefix('"')
                .ok_or(format!("unquoted value of {key}"))?;
            let end = v.find('"').ok_or("unterminated value")?;
            let val = &v[..end];
            if val.contains('<') {
                return Err(format!("< in attribute {key}"));
            }
            check_text(val)?;
            r = v[end + 1..].trim_start();
        }
        Ok(())
    }

    #[test]
    fn the_checker_rejects_bad_xml() {
        let d = r#"<?xml version="1.0" encoding="UTF-8"?>"#;
        assert!(check_xml(&format!("{d}<svg><g></svg>")).is_err());
        assert!(check_xml(&format!("{d}<svg a=1/>")).is_err());
        assert!(check_xml(&format!("{d}<svg>a & b</svg>")).is_err());
        assert!(check_xml(&format!("{d}<svg/><svg/>")).is_err());
        assert_eq!(
            check_xml(&format!("{d}<svg a=\"1\"><g/>x &amp; y</svg>")).unwrap(),
            vec!["svg", "g"]
        );
    }
}
