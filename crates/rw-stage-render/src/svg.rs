// SPDX-License-Identifier: GPL-3.0-only
//! Native `usvg`/`resvg` configuration for Scratch SVG costumes.
//!
//! Two things must be true for a Scratch costume to rasterize the way TurboWarp's Canvas2D
//! `SVGSkin` renders it:
//!
//! 1. **Raster images.** Scratch and the paint editor embed bitmaps inside SVGs as
//!    `<image xlink:href="data:image/png;base64,…">`. `resvg` only decodes those with its
//!    `raster-images` feature, which `rw-stage-render` enables — without it every such costume
//!    silently rasterizes to nothing (Paper Minecraft's armour, chicken, egg and inventory
//!    buttons are exactly that).
//! 2. **Text.** Costumes made with the paint editor's text tool use `<text font-family="Sans
//!    Serif">`. `scratch-gui` injects `@font-face` rules for the seven Scratch families
//!    (`scratch-gui/src/lib/tw-scratch-render-fonts/index.js`), so the same families have to be
//!    registered in the `fontdb` handed to `usvg`, and an unknown family must fall back to
//!    "Sans Serif" the way the browser falls back to `sans-serif`.
//!
//! The families and the fallback behaviour mirror `crates/rw-paint/src/fonts.rs`, which already
//! renders the same SVGs inside the costume editor.

/// Scratch's seven built-in costume font families, in `scratch-render-fonts` order.
pub const SCRATCH_FAMILIES: [&str; 7] = [
    "Sans Serif",
    "Serif",
    "Handwriting",
    "Marker",
    "Curly",
    "Pixel",
    "Scratch",
];

/// Raw SFNT bytes for [`SCRATCH_FAMILIES`], in the same order.
const FONT_FILES: [&[u8]; 7] = [
    include_bytes!("../assets/fonts/NotoSans-Medium.ttf"),
    include_bytes!("../assets/fonts/SourceSerifPro-Regular.ttf"),
    include_bytes!("../assets/fonts/handlee-regular.ttf"),
    include_bytes!("../assets/fonts/Knewave.ttf"),
    include_bytes!("../assets/fonts/Griffy-Regular.ttf"),
    include_bytes!("../assets/fonts/Grand9K-Pixel.ttf"),
    include_bytes!("../assets/fonts/ScratchSavers_b2.ttf"),
];

/// The Scratch font set, built once per process.
#[cfg(not(target_arch = "wasm32"))]
struct ScratchFonts {
    database: std::sync::Arc<resvg::usvg::fontdb::Database>,
    /// Face for each entry of [`SCRATCH_FAMILIES`], in the same order.
    ids: [Option<resvg::usvg::fontdb::ID>; SCRATCH_FAMILIES.len()],
}

/// Built `usvg` options for SVG costume rasterization.
///
/// The seven Scratch family names do not exist inside the font files themselves — a browser gets
/// them from `@font-face { font-family: "Sans Serif"; src: url(NotoSans-Medium.woff2) }`
/// (`scratch-gui/src/lib/tw-scratch-render-fonts/index.js`). `resvg` has no CSS, so the names are
/// mapped to face IDs here, exactly like `crates/rw-paint/src/fonts.rs` does for the costume
/// editor.
#[cfg(not(target_arch = "wasm32"))]
pub fn svg_options() -> resvg::usvg::Options<'static> {
    use resvg::usvg;
    use std::sync::Arc;

    static FONTS: std::sync::OnceLock<ScratchFonts> = std::sync::OnceLock::new();
    let fonts = FONTS.get_or_init(|| {
        let mut database = usvg::fontdb::Database::new();
        let ids = FONT_FILES.map(|bytes| {
            database
                .load_font_source(usvg::fontdb::Source::Binary(Arc::new(bytes)))
                .first()
                .copied()
        });
        // Point the generic `sans-serif`/`serif` keywords at the Scratch equivalents, using the
        // family name the font file actually declares (the Scratch names only exist as CSS
        // `@font-face` rules). `TextBubbleSkin.js:135` falls back to `sans-serif` the same way.
        let family_of = |database: &usvg::fontdb::Database, slot: usize| -> Option<String> {
            let face = database.face(ids[slot]?)?;
            face.families.first().map(|(name, _)| name.clone())
        };
        if let Some(name) = family_of(&database, 0) {
            database.set_sans_serif_family(name);
        }
        if let Some(name) = family_of(&database, 1) {
            database.set_serif_family(name);
        }
        ScratchFonts {
            database: Arc::new(database),
            ids,
        }
    });

    let ids = fonts.ids;
    let default_face = ids[0].or_else(|| ids.iter().flatten().next().copied());
    let mut options = usvg::Options {
        // `usvg::Options::default()` uses "Times New Roman"; Scratch's canvas default is the
        // first `scratch-render-fonts` entry.
        font_family: SCRATCH_FAMILIES[0].to_owned(),
        fontdb: Arc::clone(&fonts.database),
        // Scratch/SVG costumes never link to external files: a relative or absolute `xlink:href`
        // would make `usvg` read from the filesystem (`Options::default`'s `default_string_resolver`
        // calls `std::fs::read`), which a project must never be able to do (bug #15).
        resources_dir: None,
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            ..Default::default()
        },
        ..Default::default()
    };
    options.font_resolver = usvg::FontResolver {
        // Characters the chosen face lacks (emoji, CJK) fall back to any other registered face
        // instead of rendering tofu boxes.
        select_fallback: usvg::FontResolver::default_fallback_selector(),
        select_font: Box::new(move |font, database| {
            // `font.families()` is the parsed `font-family` list (names and generic keywords), in
            // priority order. Names are matched against the Scratch families because the font
            // files themselves carry their real names (Noto Sans, Knewave, …).
            for family in font.families() {
                let id = match family {
                    usvg::FontFamily::Named(name) => SCRATCH_FAMILIES
                        .iter()
                        .position(|candidate| candidate.eq_ignore_ascii_case(name.trim()))
                        .and_then(|slot| ids[slot]),
                    usvg::FontFamily::SansSerif => ids[0],
                    usvg::FontFamily::Serif => ids[1],
                    _ => None,
                };
                if id.is_some() {
                    return id;
                }
            }
            // A family the project invented (e.g. "Arial") behaves like the browser's
            // `font-family: …, sans-serif`: use the Scratch default face rather than no text.
            usvg::FontResolver::default_font_selector()(font, database).or(default_face)
        }),
    };
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn scratch_fonts_are_registered_and_names_resolve() {
        let options = svg_options();
        let families: Vec<String> = options
            .fontdb
            .faces()
            .flat_map(|face| face.families.iter().map(|(name, _)| name.clone()))
            .collect();
        assert!(
            options.fontdb.len() >= SCRATCH_FAMILIES.len(),
            "expected at least one face per Scratch family, got {families:?}"
        );
        assert!(
            families.iter().any(|name| name.contains("Noto Sans")),
            "Sans Serif face missing from fontdb: {families:?}"
        );
        assert!(
            families.iter().any(|name| name.contains("Source Serif")),
            "Serif face missing from fontdb: {families:?}"
        );
        // The generic family must resolve inside fontdb.
        let query = resvg::usvg::fontdb::Query {
            families: &[resvg::usvg::fontdb::Family::SansSerif],
            ..Default::default()
        };
        assert!(
            options.fontdb.query(&query).is_some(),
            "fontdb cannot resolve the generic sans-serif family"
        );
    }

    /// Every Scratch family must rasterize a text costume, because those names only exist as
    /// `@font-face` rules in the browser and `resvg` has to map them onto the bundled faces.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn every_scratch_font_family_renders_text() {
        use crate::platform::{NativeSvgRasterizer, SvgRasterizer};
        let rasterizer = NativeSvgRasterizer;
        for family in SCRATCH_FAMILIES {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="90" height="30">
                    <text x="2" y="24" font-family="{family}" font-size="24" fill="#000000">Ag</text>
                </svg>"##
            );
            let image = rasterizer
                .rasterize(svg.as_bytes(), 1.0, 2048)
                .unwrap_or_else(|err| panic!("rasterize `{family}` costume: {err}"));
            assert!(
                image.rgba8.chunks_exact(4).any(|px| px[3] != 0),
                "the `{family}` family rasterized to nothing"
            );
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn svg_options_never_read_local_files() {
        // `<image href="/etc/passwd">` (or any temp path) must not be opened from disk (bug #15):
        // the string resolver returns `None`, so `usvg` keeps no image node at all.
        let temp = std::env::temp_dir().join("rustwarp-stage-svg-guard.png");
        let mut pixmap = resvg::tiny_skia::Pixmap::new(2, 2).expect("create probe pixmap");
        pixmap.fill(resvg::tiny_skia::Color::from_rgba8(9, 8, 7, 255));
        std::fs::write(&temp, pixmap.encode_png().expect("encode probe png")).unwrap();
        let href = temp.to_string_lossy().replace('\\', "/");
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><image width="10" height="10" href="{href}"/></svg>"#
        );
        fn group_has_image(group: &resvg::usvg::Group) -> bool {
            group.children().iter().any(|node| match node {
                resvg::usvg::Node::Image(_) => true,
                resvg::usvg::Node::Group(child) => group_has_image(child),
                _ => false,
            })
        }
        let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &svg_options())
            .expect("an SVG with a file href still parses");
        assert!(
            !group_has_image(tree.root()),
            "a local-file href must never be resolved by the stage rasterizer"
        );
        let _ = std::fs::remove_file(&temp);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn text_and_embedded_bitmap_costumes_rasterize() {
        use crate::platform::{NativeSvgRasterizer, SvgRasterizer};
        let rasterizer = NativeSvgRasterizer;

        // A text costume: `<text font-family="Sans Serif">` must produce visible pixels.
        let text_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="30">
            <text x="2" y="22" font-family="Sans Serif" font-size="20" fill="#000000">Hi</text>
        </svg>"##;
        let image = rasterizer
            .rasterize(text_svg, 1.0, 2048)
            .expect("rasterize text costume");
        assert!(
            image.rgba8.chunks_exact(4).any(|px| px[3] != 0),
            "text costume rasterized to nothing"
        );

        // An embedded-bitmap costume, the shape the paint editor and Scratch produce.
        let png = embedded_png();
        let image_svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10">
                <image x="0" y="0" width="10" height="10" xlink:href="data:image/png;base64,{}"/>
            </svg>"#,
            base64_encode(&png)
        );
        let image = rasterizer
            .rasterize(image_svg.as_bytes(), 1.0, 2048)
            .expect("rasterize embedded bitmap costume");
        assert!(
            image.rgba8.chunks_exact(4).any(|px| px[3] != 0),
            "<image xlink:href=\"data:image/png;…\"> rasterized to nothing; \
             resvg is missing its `raster-images` feature"
        );
    }

    /// A 2x2 opaque PNG (200, 30, 40) encoded with `tiny-skia` (already a dependency of `resvg`).
    #[cfg(not(target_arch = "wasm32"))]
    fn embedded_png() -> Vec<u8> {
        let mut pixmap = resvg::tiny_skia::Pixmap::new(2, 2).expect("create 2x2 pixmap");
        pixmap.fill(resvg::tiny_skia::Color::from_rgba8(200, 30, 40, 255));
        pixmap.encode_png().expect("encode test PNG")
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn base64_encode(bytes: &[u8]) -> String {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            out.push(ALPHABET[(n >> 18) as usize & 63] as char);
            out.push(ALPHABET[(n >> 12) as usize & 63] as char);
            out.push(if chunk.len() > 1 {
                ALPHABET[(n >> 6) as usize & 63] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                ALPHABET[n as usize & 63] as char
            } else {
                '='
            });
        }
        out
    }
}
