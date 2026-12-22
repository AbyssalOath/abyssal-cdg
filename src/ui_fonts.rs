//! The fonts the app's own windows are drawn with: egui's, then one with
//! Chinese, Japanese and Korean for the characters those haven't got.
//!
//! The same character can look a little different in China, Japan and
//! Korea. Only one form fits in, and it's the Simplified Chinese one.
//!
//! Exports draw their lyrics themselves (`cdg_text.rs`, `video.rs`), with
//! this font for these characters too (`font_fallback.rs`), so the
//! preview's lyrics and cards ([`LYRICS`]) have it as well.

use eframe::egui::{FontData, FontDefinitions, FontFamily};
use std::sync::Arc;

/// Noto Sans CJK, as it comes from Google (OFL, see its folder).
pub static CJK: &[u8] = include_bytes!("../assets/fonts/noto-cjk/NotoSansCJKsc-Regular.otf");
const CJK_KEY: &str = "cjk";
/// The font family of the preview's lyrics and title card.
pub const LYRICS: &str = "lyrics";
const LYRIC_KEY: &str = "lyric-font";

/// Every font, with the lyrics in `lyric_font` (a font file) if there is one.
pub fn definitions(lyric_font: Option<&[u8]>) -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let lyrics = match lyric_font {
        Some(bytes) => {
            let data = FontData::from_owned(bytes.to_vec());
            defs.font_data.insert(LYRIC_KEY.into(), Arc::new(data));
            vec![LYRIC_KEY.to_string()]
        }
        None => defs.families[&FontFamily::Proportional].clone(),
    };
    defs.font_data
        .insert(CJK_KEY.into(), Arc::new(FontData::from_static(CJK)));
    defs.families
        .insert(FontFamily::Name(LYRICS.into()), lyrics);
    for family in defs.families.values_mut() {
        family.push(CJK_KEY.into());
    }
    defs
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui;

    #[test]
    fn chinese_japanese_and_korean_show_everywhere() {
        let ctx = egui::Context::default();
        ctx.set_fonts(definitions(None));
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
        let has = |family: FontFamily, c: char| {
            ctx.fonts_mut(|f| f.has_glyph(&egui::FontId::new(14.0, family), c))
        };
        for c in "月亮代表我的心繁體ひらカタ漢字사랑해「」".chars() {
            assert!(has(FontFamily::Proportional, c), "{c}");
            assert!(has(FontFamily::Monospace, c), "{c}");
            assert!(has(FontFamily::Name(LYRICS.into()), c), "{c}");
        }
        assert!(has(FontFamily::Name(LYRICS.into()), 'é'));
    }

    /// Choosing a lyric font replaces all of them: this one has to stay.
    #[test]
    fn a_chosen_lyric_font_changes_only_the_preview() {
        let defs = definitions(Some(crate::video::DEJAVU_BOLD));
        assert_eq!(
            defs.families[&FontFamily::Name(LYRICS.into())],
            [LYRIC_KEY, CJK_KEY]
        );
        for f in [FontFamily::Proportional, FontFamily::Monospace] {
            assert_eq!(defs.families[&f].last().unwrap(), CJK_KEY);
        }
    }

    /// Plain text sits and measures as it always did.
    #[test]
    fn other_text_is_drawn_as_before() {
        let size = |defs: Option<FontDefinitions>| {
            let ctx = egui::Context::default();
            if let Some(d) = defs {
                ctx.set_fonts(d);
            }
            let mut size = egui::Vec2::ZERO;
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let font = egui::FontId::proportional(14.0);
                let white = egui::Color32::WHITE;
                size = ui
                    .painter()
                    .layout_no_wrap("Beyoncé 🎤 Halo".into(), font, white)
                    .size();
            });
            out.textures_delta.clear();
            size
        };
        assert_eq!(size(None), size(Some(definitions(None))));
    }
}
