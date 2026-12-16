#![cfg(not(target_arch = "wasm32"))]

use egui::{Color32, Context, RawInput};
use rw_theme::{
    Accent, Mode, Theme,
    blocks::BlockTheme,
    fonts::CostumeFont,
    preferences::Preferences,
    text::{self, Font, Overflow, TextStyle},
};

#[test]
fn default_and_dark_palettes_resolve_css_aliases() {
    let light = Theme::default();
    // `--ui-primary: hsla(215, 100%, 95%, 1)` (gui/light.js:4). Blink scales the f32 channel
    // with `* 255.0f + 0.5f`, so the `229.5` red product rounds up to 230 (CSSOM and the
    // canonical captures both show `rgb(230, 240, 255)`).
    assert_eq!(light.ui_primary, Color32::from_rgb(230, 240, 255));
    assert_eq!(light.ui_secondary, Color32::from_rgb(233, 241, 252));
    assert_eq!(light.menu_bar_background, light.looks_secondary);
    assert_eq!(light.ui_modal_overlay, light.motion_primary_transparent);

    let dark = Theme::new(Mode::Dark, Accent::Rainbow, BlockTheme::Dark);
    assert_eq!(dark.menu_bar_background, Color32::from_gray(51));
    assert_eq!(dark.project_title_inactive, dark.ui_secondary);
    assert_eq!(dark.paint_text_primary, dark.text_primary);
    assert_eq!(dark.menu_bar_background_image.unwrap().stops.len(), 11);
    assert_eq!(
        dark.block_palette().motion.primary,
        Color32::from_rgb(15, 30, 51)
    );
    assert_eq!(
        dark.stage_block_palette().motion.primary,
        light.block_palette().motion.primary
    );
}

#[test]
fn preferences_only_store_overrides() {
    let system = Preferences::from_system(true, true);
    assert_eq!(system.mode, Mode::Light);
    assert_eq!(system.blocks, BlockTheme::HighContrast);
    assert_eq!(
        Preferences::from_storage(Some("dark"), system).mode,
        Mode::Dark
    );
    assert_eq!(
        Preferences::from_storage(Some("<bad json>"), system),
        system
    );
    assert_eq!(
        Preferences::from_storage(Some(r#"{"blocks":"invalid"}"#), system).blocks,
        BlockTheme::Three
    );

    let custom = Preferences {
        mode: Mode::Dark,
        accent: Accent::Blue,
        blocks: BlockTheme::Custom,
    };
    let saved = custom.to_storage(system).unwrap();
    assert_eq!(saved, r#"{"accent":"blue","gui":"dark"}"#);
    assert_eq!(
        Preferences::from_storage(Some(&saved), system),
        Preferences {
            blocks: system.blocks,
            ..custom
        }
    );
    assert_eq!(system.to_storage(system), None);
}

fn with_fonts(test: impl Fn(&Context)) {
    let ctx = Context::default();
    Theme::default().install(&ctx);
    ctx.run_ui(RawInput::default(), |ui| test(ui.ctx()))
        .drop_without_applying_deltas();
}

#[test]
fn native_measurement_preserves_spaces_and_line_height() {
    with_fonts(|ctx| {
        let style = TextStyle::gui(16.0).line_height(21.0);
        let narrow = text::measure(ctx, "iii", style);
        let wide = text::measure(ctx, "WWW", style);
        assert!(wide.x > narrow.x);
        assert!(text::measure(ctx, "iii ", style).x > narrow.x);
        assert_eq!(wide.y, 21.0);
        assert_eq!(text::measure(ctx, "i\nW\n", style).y, 63.0);
        assert!(text::measure(ctx, "WWW", TextStyle::gui(32.0)).x > 1.9 * wide.x);
    });
}

#[cfg(target_os = "macos")]
#[test]
fn helvetica_neue_shaping_applies_kerning() {
    with_fonts(|ctx| {
        let style = TextStyle::gui(32.0);
        let pair = text::measure(ctx, "AV", style).x;
        let individual = text::measure(ctx, "A", style).x + text::measure(ctx, "V", style).x;
        assert!(
            pair < individual,
            "pair {pair} and separate glyphs {individual}"
        );
        let bold = text::measure(ctx, "offices", style.bold()).x;
        assert_ne!(bold, text::measure(ctx, "offices", style).x);
    });
}

#[test]
fn wrapping_and_ellipsis_keep_graphemes_together() {
    with_fonts(|ctx| {
        let style = TextStyle::gui(16.0);
        let width = text::measure(ctx, "alpha beta", style).x + 0.01;
        let wrapped = text::layout(ctx, "alpha beta gamma", style, Overflow::Wrap(width));
        assert_eq!(
            wrapped
                .lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            ["alpha beta", "gamma"]
        );

        let cluster = "e\u{301}";
        let wrapped = text::layout(ctx, &cluster.repeat(2), style, Overflow::Wrap(0.0));
        assert_eq!(wrapped.lines.len(), 2);
        assert!(wrapped.lines.iter().all(|line| line.text == cluster));

        let width = text::measure(ctx, "alpha…", style).x + 0.01;
        let elided = text::layout(ctx, "alpha bravo charlie", style, Overflow::Ellipsis(width));
        assert!(elided.elided);
        assert_eq!(elided.lines[0].text, "alpha…");
        assert!(elided.size.x <= width);

        let clipped = text::layout(ctx, "alpha", style, Overflow::Ellipsis(0.0));
        assert!(clipped.elided);
        assert!(clipped.lines[0].text.is_empty());

        // Chromium's `text-overflow: ellipsis` keeps a space that still fits in front of the `…`.
        let spaced_width = text::measure(ctx, "alpha …", style).x + 0.01;
        let spaced = text::layout(
            ctx,
            "alpha bravo charlie",
            style,
            Overflow::EllipsisKeepingSpace(spaced_width),
        );
        assert!(spaced.elided);
        assert_eq!(spaced.lines[0].text, "alpha …");
        assert!(spaced.size.x <= spaced_width);
        let trimmed = text::layout(
            ctx,
            "alpha bravo charlie",
            style,
            Overflow::Ellipsis(spaced_width),
        );
        assert_eq!(trimmed.lines[0].text, "alpha…");
    });
}

/// CSS `overflow-wrap: normal` (the HTML default) vs `break-word`.
///
/// The toolbox rail labels are plain `<div class="scratchCategoryMenuItemLabel">` inside the 60px
/// `.scratchCategoryMenu` (`scratch-blocks/core/css.js:1299-1302,1330-1349`), so Chromium never
/// breaks Bulgarian `Променливи` (61.9px at the 10.4px `.scratchCategoryMenuItemLabel` font,
/// `scratch-gui/src/components/blocks/blocks.css:92-94`) and paints it on one line. `Overflow::Wrap`
/// must break at graphemes instead (the editor's own soft-wrap), while `Overflow::WrapWord` keeps
/// the whole word and lets it overflow.
#[test]
fn word_wrap_keeps_an_overlong_word_on_one_line() {
    with_fonts(|ctx| {
        let style = TextStyle::gui(16.0);
        let word = "Променливи";
        let natural = text::measure(ctx, word, style).x;
        let limit = natural - 2.0;

        let broken = text::layout(ctx, word, style, Overflow::Wrap(limit));
        assert!(
            broken.lines.len() > 1,
            "break-word must split the overlong word: {:?}",
            broken.lines
        );

        let kept = text::layout(ctx, word, style, Overflow::WrapWord(limit));
        assert_eq!(
            kept.lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            [word],
            "overflow-wrap: normal must keep the word on one overflowing line"
        );
        assert!(kept.size.x > limit);

        // Words still break at spaces: `WrapWord` only changes the mid-word fallback.
        let narrow = text::measure(ctx, "alpha", style).x + 1.0;
        let two = text::layout(ctx, "alpha beta", style, Overflow::WrapWord(narrow));
        assert_eq!(
            two.lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "beta"],
            "{:?}",
            two.lines
        );
    });
}

#[test]
fn all_costume_fonts_can_be_measured() {
    with_fonts(|ctx| {
        for font in CostumeFont::ALL {
            let style = TextStyle::new(Font::Costume(font), 24.0);
            assert!(
                ctx.fonts_mut(|fonts| fonts.has_glyph(&style.egui_id(), 'A')),
                "{}",
                font.name()
            );
            let measured = text::measure(ctx, "ABC", style);
            assert!(
                measured.x.is_finite() && measured.x > 0.0,
                "{}",
                font.name()
            );
        }
    });
}
