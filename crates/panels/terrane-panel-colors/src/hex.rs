//! Hex lists: the text form of a palette for copy and paste.
//!
//! A hex list is colours written as `#rgb`, `#rrggbb` or `#rrggbbaa` (the `#` may be left out,
//! `0x` is accepted), separated by spaces, commas, semicolons, new lines or tabs. Quotes and
//! brackets around the list or a colour are ignored, so a JSON array or a CSS list pastes too.
//! Copy writes the swatches of a palette (or its gradient stops when it has no swatches) as one
//! line of `#rrggbb` values.

use terrane_color::{Gradient, Palette, Rgba};

/// The most colours a pasted list may hold (a gradient with more stops is not useful).
pub const MAX_COLORS: usize = 64;

/// The colours of `text` when every word is a hex colour and there are at least `min` of them
/// (and at most [`MAX_COLORS`]); `None` otherwise. Plain words ("alpine") are not colours, so a
/// search text is never taken for a list.
pub fn parse_hex_list(text: &str, min: usize) -> Option<Vec<Rgba>> {
    let mut out = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';')) {
        let w = word.trim_matches(|c: char| matches!(c, '"' | '\'' | '[' | ']' | '(' | ')'));
        if w.is_empty() {
            continue;
        }
        out.push(parse_hex(w)?);
        if out.len() > MAX_COLORS {
            return None;
        }
    }
    (out.len() >= min.max(1)).then_some(out)
}

/// One colour: `#rgb`, `#rrggbb`, `#rrggbbaa`, without `#` or with `0x`.
pub fn parse_hex(word: &str) -> Option<Rgba> {
    let w = word.trim();
    let h = w
        .strip_prefix('#')
        .or_else(|| w.strip_prefix("0x"))
        .or_else(|| w.strip_prefix("0X"))
        .unwrap_or(w);
    if !matches!(h.len(), 3 | 6 | 8) {
        return None;
    }
    Rgba::from_hex(h).ok()
}

/// The colours a palette copies as: its swatches, or its gradient stops when it has none.
pub fn palette_colors(p: &Palette) -> Vec<Rgba> {
    if p.swatches.is_empty() {
        p.gradient.stops().iter().map(|s| s.color).collect()
    } else {
        p.swatches.iter().map(|s| s.color).collect()
    }
}

/// One line of hex colours (`#rrggbb`, or `#rrggbbaa` when not opaque).
pub fn format_hex_list(colors: &[Rgba]) -> String {
    colors
        .iter()
        .map(|c| c.clamped().to_hex())
        .collect::<Vec<_>>()
        .join(" ")
}

/// An evenly spaced gradient through `colors` (at least one).
pub fn gradient_of(colors: &[Rgba]) -> Option<Gradient> {
    if colors.is_empty() {
        return None;
    }
    Gradient::from_colors_even(colors).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_parse_in_every_common_form() {
        let a = parse_hex_list("#102030 #405060 #708090", 2).unwrap();
        assert_eq!(a.len(), 3);
        assert_eq!(a[0].to_srgb8(), [0x10, 0x20, 0x30, 255]);
        let b = parse_hex_list("[\"#102030\", \"#405060\", \"#708090\"]", 2).unwrap();
        assert_eq!(a, b);
        let c = parse_hex_list("102030;405060\n0x708090", 2).unwrap();
        assert_eq!(a, c);
        let d = parse_hex_list("#fff, #000", 2).unwrap();
        assert_eq!(d[0].to_srgb8(), [255, 255, 255, 255]);
        let e = parse_hex_list("#ff000080 #00ff00", 2).unwrap();
        assert_eq!(e[0].to_srgb8()[3], 0x80);
    }

    #[test]
    fn words_and_short_lists_are_not_colours() {
        assert!(parse_hex_list("alpine", 1).is_none());
        assert!(parse_hex_list("#102030 alpine", 2).is_none());
        assert!(parse_hex_list("#102030", 2).is_none());
        assert!(parse_hex_list("", 1).is_none());
        assert!(parse_hex_list("#12345", 1).is_none());
        assert!(parse_hex_list("#gggggg #000000", 2).is_none());
        // "bad" and "add" are hex-like words of length 3: they are colours, as typed
        assert!(parse_hex_list("bad add", 2).is_some());
        let many = vec!["#000000"; MAX_COLORS + 1].join(" ");
        assert!(parse_hex_list(&many, 2).is_none());
        assert_eq!(
            parse_hex("0Xabcdef").map(|c| c.to_hex()),
            Some("#abcdef".into())
        );
    }

    #[test]
    fn copy_then_parse_round_trips_and_makes_an_even_gradient() {
        let colors = vec![
            Rgba::from_u32_rgb(0x34542a),
            Rgba::from_u32_rgb(0x8c8880),
            Rgba::from_u32_rgb(0xeceef2),
        ];
        let text = format_hex_list(&colors);
        assert_eq!(text, "#34542a #8c8880 #eceef2");
        let back = parse_hex_list(&text, 2).unwrap();
        assert_eq!(back, colors);
        let g = gradient_of(&back).unwrap();
        assert_eq!(g.len(), 3);
        assert_eq!(g.stops()[1].pos, 0.5);
        assert!(gradient_of(&[]).is_none());
        let mut p = Palette::new("user.x", "X", g.clone());
        assert_eq!(palette_colors(&p).len(), 3);
        p.swatches = vec![terrane_color::Swatch::new(colors[0])];
        assert_eq!(palette_colors(&p), vec![colors[0]]);
    }
}
