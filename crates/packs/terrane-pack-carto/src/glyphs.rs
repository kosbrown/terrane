//! A small stroke font for map labels: digits, `-`, `.`, `k`, `m`, `N` and space.
//!
//! Glyphs are polylines in glyph units: x from 0 to [`GLYPH_W`], y from 0 (baseline) to 1 (cap
//! height). [`layout`] places a string on one line and returns its strokes as segments and its
//! width. Other characters are left out (they advance like a space). The font is drawn by
//! distance to its segments (see `draw`), so it can be rotated and scaled freely and looks the
//! same in every tile.

/// Glyph width in glyph units.
pub const GLYPH_W: f64 = 0.6;
/// Advance of one glyph (width plus gap).
pub const ADVANCE: f64 = 0.8;
/// Advance of a space.
pub const SPACE: f64 = 0.5;

type Poly = &'static [(f64, f64)];

/// The polylines of `c`, or `None` for a space or an unknown character.
pub fn glyph(c: char) -> Option<&'static [Poly]> {
    const ZERO: &[Poly] = &[&[
        (0.0, 0.15),
        (0.0, 0.85),
        (0.15, 1.0),
        (0.45, 1.0),
        (0.6, 0.85),
        (0.6, 0.15),
        (0.45, 0.0),
        (0.15, 0.0),
        (0.0, 0.15),
    ]];
    const ONE: &[Poly] = &[
        &[(0.1, 0.8), (0.32, 1.0), (0.32, 0.0)],
        &[(0.1, 0.0), (0.54, 0.0)],
    ];
    const TWO: &[Poly] = &[&[
        (0.0, 0.85),
        (0.15, 1.0),
        (0.45, 1.0),
        (0.6, 0.85),
        (0.6, 0.62),
        (0.0, 0.0),
        (0.6, 0.0),
    ]];
    const THREE: &[Poly] = &[
        &[
            (0.0, 0.85),
            (0.15, 1.0),
            (0.45, 1.0),
            (0.6, 0.85),
            (0.6, 0.65),
            (0.45, 0.5),
            (0.2, 0.5),
        ],
        &[
            (0.45, 0.5),
            (0.6, 0.35),
            (0.6, 0.15),
            (0.45, 0.0),
            (0.15, 0.0),
            (0.0, 0.15),
        ],
    ];
    const FOUR: &[Poly] = &[&[(0.45, 0.0), (0.45, 1.0), (0.0, 0.3), (0.6, 0.3)]];
    const FIVE: &[Poly] = &[&[
        (0.6, 1.0),
        (0.05, 1.0),
        (0.0, 0.55),
        (0.4, 0.6),
        (0.6, 0.45),
        (0.6, 0.15),
        (0.45, 0.0),
        (0.15, 0.0),
        (0.0, 0.15),
    ]];
    const SIX: &[Poly] = &[&[
        (0.55, 0.9),
        (0.4, 1.0),
        (0.2, 1.0),
        (0.0, 0.8),
        (0.0, 0.15),
        (0.15, 0.0),
        (0.45, 0.0),
        (0.6, 0.15),
        (0.6, 0.45),
        (0.45, 0.6),
        (0.15, 0.6),
        (0.0, 0.45),
    ]];
    const SEVEN: &[Poly] = &[&[(0.0, 1.0), (0.6, 1.0), (0.2, 0.0)]];
    const EIGHT: &[Poly] = &[&[
        (0.15, 0.5),
        (0.0, 0.65),
        (0.0, 0.85),
        (0.15, 1.0),
        (0.45, 1.0),
        (0.6, 0.85),
        (0.6, 0.65),
        (0.45, 0.5),
        (0.15, 0.5),
        (0.0, 0.35),
        (0.0, 0.15),
        (0.15, 0.0),
        (0.45, 0.0),
        (0.6, 0.15),
        (0.6, 0.35),
        (0.45, 0.5),
    ]];
    const NINE: &[Poly] = &[&[
        (0.05, 0.1),
        (0.2, 0.0),
        (0.4, 0.0),
        (0.6, 0.2),
        (0.6, 0.85),
        (0.45, 1.0),
        (0.15, 1.0),
        (0.0, 0.85),
        (0.0, 0.55),
        (0.15, 0.4),
        (0.45, 0.4),
        (0.6, 0.55),
    ]];
    const MINUS: &[Poly] = &[&[(0.1, 0.5), (0.5, 0.5)]];
    const DOT: &[Poly] = &[&[(0.27, 0.02), (0.33, 0.02)]];
    const K: &[Poly] = &[
        &[(0.0, 1.0), (0.0, 0.0)],
        &[(0.55, 0.65), (0.0, 0.25)],
        &[(0.18, 0.38), (0.6, 0.0)],
    ];
    const M: &[Poly] = &[
        &[(0.0, 0.0), (0.0, 0.6)],
        &[
            (0.0, 0.45),
            (0.15, 0.6),
            (0.25, 0.6),
            (0.3, 0.5),
            (0.3, 0.0),
        ],
        &[
            (0.3, 0.45),
            (0.45, 0.6),
            (0.55, 0.6),
            (0.6, 0.5),
            (0.6, 0.0),
        ],
    ];
    const N: &[Poly] = &[&[(0.0, 0.0), (0.0, 1.0), (0.6, 0.0), (0.6, 1.0)]];
    Some(match c {
        '0' => ZERO,
        '1' => ONE,
        '2' => TWO,
        '3' => THREE,
        '4' => FOUR,
        '5' => FIVE,
        '6' => SIX,
        '7' => SEVEN,
        '8' => EIGHT,
        '9' => NINE,
        '-' => MINUS,
        '.' => DOT,
        'k' => K,
        'm' => M,
        'N' => N,
        _ => return None,
    })
}

/// The width of `s` in glyph units.
pub fn width(s: &str) -> f64 {
    let mut x: f64 = 0.0;
    let mut last_gap = 0.0;
    for c in s.chars() {
        if glyph(c).is_some() {
            x += ADVANCE;
            last_gap = ADVANCE - GLYPH_W;
        } else {
            x += SPACE;
            last_gap = 0.0;
        }
    }
    (x - last_gap).max(0.0)
}

/// The strokes of `s` as segments `[x0, y0, x1, y1]` in glyph units (baseline at y 0, the
/// first glyph at x 0), and the width of the line.
pub fn layout(s: &str) -> (Vec<[f64; 4]>, f64) {
    let mut segs = Vec::new();
    let mut x = 0.0;
    for c in s.chars() {
        match glyph(c) {
            Some(polys) => {
                for p in polys {
                    for w in p.windows(2) {
                        segs.push([x + w[0].0, w[0].1, x + w[1].0, w[1].1]);
                    }
                }
                x += ADVANCE;
            }
            None => x += SPACE,
        }
    }
    (segs, width(s))
}

/// A height label: whole metres when the step allows it, else up to two decimals.
pub fn format_level(level: f64, step: f64) -> String {
    let decimals = if step >= 1.0 {
        0
    } else if step >= 0.1 {
        1
    } else {
        2
    };
    let s = format!("{level:.decimals$}");
    // No "-0".
    if s.trim_start_matches('-')
        .chars()
        .all(|c| c == '0' || c == '.')
    {
        s.trim_start_matches('-').to_string()
    } else {
        s
    }
}

/// A distance for the scale bar: `500 m`, `2 km`, `1.5 km`.
pub fn format_distance(m: f64) -> String {
    if m >= 1000.0 {
        let km = m / 1000.0;
        if (km - km.round()).abs() < 1e-9 {
            format!("{} km", km.round() as i64)
        } else {
            format!("{km:.1} km")
        }
    } else if m >= 1.0 {
        format!("{} m", m.round() as i64)
    } else {
        format!("{m:.2} m")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_label_character_has_a_glyph_in_the_box() {
        for c in "0123456789-.kmN".chars() {
            let g = glyph(c).unwrap_or_else(|| panic!("{c}"));
            for p in g {
                assert!(p.len() >= 2);
                for &(x, y) in *p {
                    assert!(
                        (0.0..=GLYPH_W).contains(&x) && (0.0..=1.0).contains(&y),
                        "{c}"
                    );
                }
            }
        }
        assert!(glyph(' ').is_none());
        assert!(glyph('x').is_none());
    }

    #[test]
    fn layout_advances_and_measures() {
        let (segs, w) = layout("10");
        assert!((w - (ADVANCE + GLYPH_W)).abs() < 1e-12);
        assert!(segs.iter().any(|s| s[0] >= ADVANCE));
        assert_eq!(layout("").1, 0.0);
        assert!((width("2 km") - (ADVANCE + SPACE + ADVANCE + GLYPH_W)).abs() < 1e-12);
    }

    #[test]
    fn numbers_format_for_labels() {
        assert_eq!(format_level(1250.0, 250.0), "1250");
        assert_eq!(format_level(-0.0, 5.0), "0");
        assert_eq!(format_level(-40.0, 20.0), "-40");
        assert_eq!(format_level(2.5, 0.5), "2.5");
        assert_eq!(format_level(0.25, 0.05), "0.25");
        assert_eq!(format_distance(2000.0), "2 km");
        assert_eq!(format_distance(1500.0), "1.5 km");
        assert_eq!(format_distance(500.0), "500 m");
        assert_eq!(format_distance(0.5), "0.50 m");
    }
}
