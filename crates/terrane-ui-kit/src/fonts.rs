//! Bundled fonts (K1, plan section 4): Inter for all interface text, JetBrains Mono for numeric
//! values and key caps. Both are under the SIL OFL 1.1 (`assets/fonts/LICENSE-*.txt`); the files
//! are compiled in. egui's default fonts stay behind them as glyph fallbacks.
//!
//! egui has no weight axis for static fonts, so each weight is its own named family:
//! `FontFamily::Proportional` is Inter 400, [`medium`] Inter 500, [`semibold`] Inter 600 and
//! `FontFamily::Monospace` JetBrains Mono 400.

use egui::{FontData, FontDefinitions, FontFamily, FontId, RichText};
use std::sync::Arc;

use crate::tokens::metrics;

/// Inter 400.
pub static INTER_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.otf");
/// Inter 500.
pub static INTER_MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/Inter-Medium.otf");
/// Inter 600.
pub static INTER_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/Inter-SemiBold.otf");
/// JetBrains Mono 400.
pub static MONO_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf");
/// Licence text of Inter (shown in About).
pub static INTER_LICENSE: &str = include_str!("../../../assets/fonts/LICENSE-Inter.txt");
/// Licence text of JetBrains Mono.
pub static MONO_LICENSE: &str = include_str!("../../../assets/fonts/LICENSE-JetBrainsMono.txt");

/// Family name of Inter 500.
pub const MEDIUM: &str = "inter-medium";
/// Family name of Inter 600.
pub const SEMIBOLD: &str = "inter-semibold";

/// Font weights available for interface text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    /// 400.
    Regular,
    /// 500.
    Medium,
    /// 600.
    SemiBold,
}

/// Text roles of the type scale (`theme.css` classes in brackets).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextRole {
    /// 11/400 caption, hint, status bar (`.tr-cap`).
    Caption,
    /// 11/600 section header; the only uppercase text (`.tr-sec`).
    Section,
    /// 12/500 control label (`.tr-lab`, `.tl-field__label`).
    Label,
    /// 12/500 button text (`.tl-btn`).
    Button,
    /// 13/400 body text, rows, inputs.
    Body,
    /// 15/600 title of sheets and the inspector header.
    Title,
    /// 12/400 JetBrains Mono numeric value (`.tr-val`, `.tr-num`).
    Value,
    /// 11/400 JetBrains Mono key cap (`.tl-key`).
    Key,
}

impl TextRole {
    /// The font of this role.
    pub fn font(self) -> FontId {
        match self {
            TextRole::Caption => inter(metrics::TEXT_CAPTION, Weight::Regular),
            TextRole::Section => inter(metrics::TEXT_CAPTION, Weight::SemiBold),
            TextRole::Label | TextRole::Button => inter(metrics::TEXT_LABEL, Weight::Medium),
            TextRole::Body => inter(metrics::TEXT_BODY, Weight::Regular),
            TextRole::Title => inter(metrics::TEXT_TITLE, Weight::SemiBold),
            TextRole::Value => mono(metrics::TEXT_LABEL),
            TextRole::Key => mono(metrics::TEXT_CAPTION),
        }
    }

    /// `text` in this role's font (uppercased for [`TextRole::Section`]).
    pub fn rich(self, text: &str) -> RichText {
        let s = if self == TextRole::Section {
            text.to_uppercase()
        } else {
            text.to_owned()
        };
        RichText::new(s).font(self.font())
    }
}

/// The family of an Inter weight.
pub fn family(weight: Weight) -> FontFamily {
    match weight {
        Weight::Regular => FontFamily::Proportional,
        Weight::Medium => medium(),
        Weight::SemiBold => semibold(),
    }
}

/// Inter 500 family.
pub fn medium() -> FontFamily {
    FontFamily::Name(MEDIUM.into())
}

/// Inter 600 family.
pub fn semibold() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

/// Inter at `size` px and `weight`.
pub fn inter(size: f32, weight: Weight) -> FontId {
    FontId::new(size, family(weight))
}

/// JetBrains Mono at `size` px.
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// Font definitions: the bundled fonts first, egui's default fonts as fallbacks.
pub fn definitions() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let fallback_prop = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let fallback_mono = defs
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    for (name, bytes) in [
        ("Inter-Regular", INTER_REGULAR),
        ("Inter-Medium", INTER_MEDIUM),
        ("Inter-SemiBold", INTER_SEMIBOLD),
        ("JetBrainsMono-Regular", MONO_REGULAR),
    ] {
        defs.font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }
    let chain = |first: &[&str], rest: &[String]| -> Vec<String> {
        first
            .iter()
            .map(|s| (*s).to_owned())
            .chain(rest.iter().cloned())
            .collect()
    };
    defs.families.insert(
        FontFamily::Proportional,
        chain(&["Inter-Regular"], &fallback_prop),
    );
    defs.families.insert(
        FontFamily::Monospace,
        chain(&["JetBrainsMono-Regular", "Inter-Regular"], &fallback_mono),
    );
    defs.families.insert(
        medium(),
        chain(&["Inter-Medium", "Inter-Regular"], &fallback_prop),
    );
    defs.families.insert(
        semibold(),
        chain(&["Inter-SemiBold", "Inter-Regular"], &fallback_prop),
    );
    defs
}

/// Install the fonts in `ctx` (once per context; later calls do nothing).
pub fn install(ctx: &egui::Context) {
    let key = egui::Id::unique("terrane-ui-kit::fonts-installed");
    let done = ctx.data(|d| d.get_temp::<bool>(key).unwrap_or(false));
    if !done {
        ctx.set_fonts(definitions());
        ctx.data_mut(|d| d.insert_temp(key, true));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_files_are_fonts() {
        // OpenType CFF ("OTTO") for Inter, TrueType (0x00010000) for JetBrains Mono.
        for f in [INTER_REGULAR, INTER_MEDIUM, INTER_SEMIBOLD] {
            assert_eq!(&f[..4], b"OTTO");
        }
        assert_eq!(&MONO_REGULAR[..4], &[0, 1, 0, 0]);
        assert!(INTER_LICENSE.contains("SIL OPEN FONT LICENSE Version 1.1"));
        assert!(MONO_LICENSE.contains("SIL OPEN FONT LICENSE Version 1.1"));
    }

    #[test]
    fn definitions_put_bundled_fonts_first() {
        let d = definitions();
        let first = |f: &FontFamily| d.families.get(f).and_then(|v| v.first()).cloned();
        assert_eq!(
            first(&FontFamily::Proportional).as_deref(),
            Some("Inter-Regular")
        );
        assert_eq!(
            first(&FontFamily::Monospace).as_deref(),
            Some("JetBrainsMono-Regular")
        );
        assert_eq!(first(&medium()).as_deref(), Some("Inter-Medium"));
        assert_eq!(first(&semibold()).as_deref(), Some("Inter-SemiBold"));
        // Inter 400 backs up the other weights (egui's default fonts follow when the
        // `default_fonts` feature of egui is on, as in the app).
        assert_eq!(
            d.families
                .get(&medium())
                .and_then(|v| v.get(1))
                .map(String::as_str),
            Some("Inter-Regular")
        );
        for names in d.families.values() {
            for n in names {
                assert!(d.font_data.contains_key(n), "{n}");
            }
        }
    }

    #[test]
    fn roles_follow_the_type_scale() {
        assert_eq!(TextRole::Caption.font().size, 11.0);
        assert_eq!(TextRole::Label.font().family, medium());
        assert_eq!(TextRole::Button.font().size, 12.0);
        assert_eq!(TextRole::Body.font(), inter(13.0, Weight::Regular));
        assert_eq!(TextRole::Title.font(), FontId::new(15.0, semibold()));
        assert_eq!(TextRole::Section.font().family, semibold());
        assert_eq!(TextRole::Value.font(), mono(12.0));
        assert_eq!(TextRole::Key.font().family, FontFamily::Monospace);
        assert_eq!(TextRole::Section.rich("Water").text(), "WATER");
        assert_eq!(TextRole::Body.rich("Water").text(), "Water");
        assert_eq!(family(Weight::Regular), FontFamily::Proportional);
        assert_eq!(family(Weight::Medium), medium());
        assert_eq!(family(Weight::SemiBold), semibold());
    }

    #[test]
    fn install_lays_out_text_with_inter() {
        let ctx = egui::Context::default();
        install(&ctx);
        install(&ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let g = ui.ctx().fonts_mut(|f| {
                f.layout_no_wrap(
                    "Hydraulic erosion".into(),
                    TextRole::Body.font(),
                    egui::Color32::WHITE,
                )
            });
            assert!(g.size().x > 50.0 && g.size().y >= 13.0, "{:?}", g.size());
            let m = ui.ctx().fonts_mut(|f| {
                f.layout_no_wrap("0.62".into(), TextRole::Value.font(), egui::Color32::WHITE)
            });
            assert!(m.size().x > 20.0);
        });
        out.textures_delta.clear();
    }
}
