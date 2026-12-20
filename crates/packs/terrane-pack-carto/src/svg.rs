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
use crate::sheet::{FieldSampler, Settings, Shape, Sheet, furniture, grid_spacing, place_labels};
use crate::style::hex;
use std::fmt::Write as _;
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
    let (wpx, hpx) = (
        (world.x * k).round().max(1.0),
        (world.y * k).round().max(1.0),
    );
    let tf = |p: [f64; 2]| [(p[0] - sheet.rect.min.x) * k, (sheet.rect.max.y - p[1]) * k];
    let tol = s.simplify.max(0.0) / k;
    let st = &s.style;
    let unit_px = sheet.unit * k;
    let lw = (s.line_width * unit_px).max(0.1);
    let mut stats = SvgStats::default();
    let mut o = String::new();
    let w = &mut o;
    let fail = |e: std::fmt::Error| NodeError::Failed(format!("svg: {e}"));
    writeln!(w, r#"<?xml version="1.0" encoding="UTF-8"?>"#).map_err(fail)?;
    writeln!(
        w,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 {} {}">"#,
        num(wpx),
        num(hpx),
        num(wpx),
        num(hpx)
    )
    .map_err(fail)?;
    writeln!(w, "<title>Map Sheet ({})</title>", escape(st.id)).map_err(fail)?;
    writeln!(
        w,
        r#"<rect id="paper" x="0" y="0" width="{}" height="{}" fill="{}"/>"#,
        num(wpx),
        num(hpx),
        hex(st.paper)
    )
    .map_err(fail)?;
    // Grid.
    if s.grid {
        let g = grid_spacing(s, sheet);
        writeln!(
            w,
            r#"<g id="grid" fill="none" stroke="{}" stroke-opacity="{}" stroke-width="{}">"#,
            hex(st.grid),
            num(st.grid_alpha as f64),
            num((0.6 * lw).max(0.5))
        )
        .map_err(fail)?;
        let r = sheet.rect;
        let mut x = (r.min.x / g).ceil() * g;
        let mut n = 0;
        while x <= r.max.x && n < 10_000 {
            let (a, b) = (tf([x, r.min.y]), tf([x, r.max.y]));
            writeln!(
                w,
                r#"<path d="M{} {}L{} {}"/>"#,
                num(a[0]),
                num(a[1]),
                num(b[0]),
                num(b[1])
            )
            .map_err(fail)?;
            x += g;
            n += 1;
        }
        let mut y = (r.min.y / g).ceil() * g;
        while y <= r.max.y && n < 20_000 {
            let (a, b) = (tf([r.min.x, y]), tf([r.max.x, y]));
            writeln!(
                w,
                r#"<path d="M{} {}L{} {}"/>"#,
                num(a[0]),
                num(a[1]),
                num(b[0]),
                num(b[1])
            )
            .map_err(fail)?;
            y += g;
            n += 1;
        }
        writeln!(w, "</g>").map_err(fail)?;
    }
    // Contours.
    let (lo, hi) = finite_range(height);
    if s.contours {
        let levels = contour::levels(lo, hi, s.interval)?;
        let lines: Vec<Contour> = contour::trace(height, &levels, cancel)?
            .iter()
            .map(|c| contour::simplify(c, tol))
            .collect();
        let n = s.index_every as i64;
        let class = |c: &Contour| {
            let l = levels[c.level];
            if s.sea && l < sheet.sea_level {
                2
            } else if n > 0 && ((l / s.interval).round() as i64).rem_euclid(n) == 0 {
                1
            } else {
                0
            }
        };
        let groups = [
            ("contours", st.contour, st.contour_alpha, lw),
            ("index-contours", st.index, st.index_alpha, 2.0 * lw),
            ("depth-contours", st.depth, 0.8, lw),
        ];
        for (gi, (id, col, alpha, width)) in groups.iter().enumerate() {
            write_group(
                w,
                id,
                *col,
                *alpha,
                *width,
                lines.iter().filter(|c| class(c) == gi),
                &tf,
                &mut stats,
            )?;
        }
    }
    if cancel() {
        return Err(NodeError::Cancelled);
    }
    // Water edges and coastline.
    if let Some(wf) = water {
        let lines: Vec<Contour> = contour::trace(wf, &[0.5], cancel)?
            .iter()
            .map(|c| contour::simplify(c, tol))
            .collect();
        write_group(
            w,
            "water",
            st.water_line,
            1.0,
            lw,
            lines.iter(),
            &tf,
            &mut SvgStats::default(),
        )?;
    }
    if s.sea && lo < sheet.sea_level && sheet.sea_level <= hi {
        let lines: Vec<Contour> = contour::trace(height, &[sheet.sea_level], cancel)?
            .iter()
            .map(|c| contour::simplify(c, tol))
            .collect();
        write_group(
            w,
            "coast",
            st.coast,
            1.0,
            1.5 * lw,
            lines.iter(),
            &tf,
            &mut SvgStats::default(),
        )?;
    }
    // Labels.
    let labels = place_labels(&FieldSampler::new(height), s, sheet, seed, sheet.rect);
    stats.labels = labels.len();
    if !labels.is_empty() {
        let fs = s.label_size * unit_px;
        writeln!(
            w,
            r#"<g id="labels" font-family="sans-serif" font-size="{}" fill="{}" stroke="{}" stroke-width="{}" stroke-opacity="0.8" paint-order="stroke" text-anchor="middle" dominant-baseline="central">"#,
            num(fs * 1.35),
            hex(st.text),
            hex(st.paper),
            num(0.45 * fs)
        )
        .map_err(fail)?;
        for l in &labels {
            let p = tf(l.pos);
            let deg = fmath::atan2_64(-l.dir[1], l.dir[0]).to_degrees();
            writeln!(
                w,
                r#"<text x="{}" y="{}" transform="rotate({} {} {})">{}</text>"#,
                num(p[0]),
                num(p[1]),
                num(deg),
                num(p[0]),
                num(p[1]),
                escape(&l.text)
            )
            .map_err(fail)?;
        }
        writeln!(w, "</g>").map_err(fail)?;
    }
    // Scale bar and north arrow.
    let furn = furniture(s, sheet);
    if !furn.is_empty() {
        writeln!(w, r#"<g id="furniture">"#).map_err(fail)?;
        for sh in &furn {
            match sh {
                Shape::Fill { poly, ink, alpha } => {
                    let pts: Vec<String> = poly
                        .iter()
                        .map(|p| {
                            let q = tf(*p);
                            format!("{},{}", num(q[0]), num(q[1]))
                        })
                        .collect();
                    writeln!(
                        w,
                        r#"<polygon points="{}" fill="{}" fill-opacity="{}"/>"#,
                        pts.join(" "),
                        hex(ink.rgb(st)),
                        num(*alpha as f64)
                    )
                    .map_err(fail)?;
                }
                Shape::Stroke {
                    pts,
                    width,
                    ink,
                    closed,
                } => {
                    let tag = if *closed { "polygon" } else { "polyline" };
                    let p: Vec<String> = pts
                        .iter()
                        .map(|p| {
                            let q = tf(*p);
                            format!("{},{}", num(q[0]), num(q[1]))
                        })
                        .collect();
                    writeln!(
                        w,
                        r#"<{tag} points="{}" fill="none" stroke="{}" stroke-width="{}"/>"#,
                        p.join(" "),
                        hex(ink.rgb(st)),
                        num(width * k)
                    )
                    .map_err(fail)?;
                }
                Shape::Text {
                    text,
                    pos,
                    size,
                    ink,
                } => {
                    let q = tf(*pos);
                    writeln!(
                        w,
                        r#"<text x="{}" y="{}" font-family="sans-serif" font-size="{}" fill="{}" text-anchor="middle" dominant-baseline="central">{}</text>"#,
                        num(q[0]),
                        num(q[1]),
                        num(size * k * 1.35),
                        hex(ink.rgb(st)),
                        escape(text)
                    )
                    .map_err(fail)?;
                }
            }
        }
        writeln!(w, "</g>").map_err(fail)?;
    }
    writeln!(w, "</svg>").map_err(fail)?;
    Ok((o, stats))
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

#[allow(clippy::too_many_arguments)]
fn write_group<'a>(
    w: &mut String,
    id: &str,
    col: [f32; 3],
    alpha: f32,
    width: f64,
    lines: impl Iterator<Item = &'a Contour>,
    tf: &dyn Fn([f64; 2]) -> [f64; 2],
    stats: &mut SvgStats,
) -> Result<(), NodeError> {
    let fail = |e: std::fmt::Error| NodeError::Failed(format!("svg: {e}"));
    writeln!(
        w,
        r#"<g id="{id}" fill="none" stroke="{}" stroke-opacity="{}" stroke-width="{}" stroke-linejoin="round" stroke-linecap="round">"#,
        hex(col),
        num(alpha as f64),
        num(width)
    )
    .map_err(fail)?;
    for c in lines {
        if c.points.len() < 2 {
            continue;
        }
        let mut d = String::new();
        for (i, p) in c.points.iter().enumerate() {
            let q = tf(*p);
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
        writeln!(w, r#"<path d="{d}"/>"#).map_err(fail)?;
        stats.contours += 1;
        stats.closed += c.closed as usize;
        stats.points += c.points.len();
    }
    writeln!(w, "</g>").map_err(fail)?;
    Ok(())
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
