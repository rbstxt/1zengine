//! ライブラリのデータ。`src/lib/libraries/*.json` と
//! `src/lib/libraries/extensions/index.jsx` の内容を Rust に移したもの。
//!
//! JSON はコンパイル時に埋め込み、初回表示時に serde で 1 度だけ解析する。

use std::sync::OnceLock;

use serde::Deserialize;

use crate::modals::frame;

/// `assets/gui/` 以下の画像 1 枚。`rw_theme::gui_asset!` と同じ配置規則。
#[derive(Clone, Copy, Debug)]
pub struct ImageAsset {
    pub uri: &'static str,
    pub bytes: &'static [u8],
}

impl ImageAsset {
    pub fn source(&self) -> egui::ImageSource<'static> {
        egui::ImageSource::Bytes {
            uri: std::borrow::Cow::Borrowed(self.uri),
            bytes: egui::load::Bytes::Static(self.bytes),
        }
    }
}

macro_rules! asset {
    ($path:literal) => {
        ImageAsset {
            uri: concat!("bytes://gui/", $path),
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/gui/",
                $path
            )),
        }
    };
}

/// ライブラリのタグ 1 つ（`tag-messages.js`）。
#[derive(Clone, Copy, Debug)]
pub struct Tag {
    pub tag: &'static str,
    /// react-intl のメッセージ ID
    pub id: &'static str,
    pub default: &'static str,
}

pub const SPRITE_TAGS: &[Tag] = &[
    Tag {
        tag: "animals",
        id: "gui.libraryTags.animals",
        default: "Animals",
    },
    Tag {
        tag: "people",
        id: "gui.libraryTags.people",
        default: "People",
    },
    Tag {
        tag: "fantasy",
        id: "gui.libraryTags.fantasy",
        default: "Fantasy",
    },
    Tag {
        tag: "dance",
        id: "gui.libraryTags.dance",
        default: "Dance",
    },
    Tag {
        tag: "music",
        id: "gui.libraryTags.music",
        default: "Music",
    },
    Tag {
        tag: "sports",
        id: "gui.libraryTags.sports",
        default: "Sports",
    },
    Tag {
        tag: "food",
        id: "gui.libraryTags.food",
        default: "Food",
    },
    Tag {
        tag: "fashion",
        id: "gui.libraryTags.fashion",
        default: "Fashion",
    },
    Tag {
        tag: "letters",
        id: "gui.libraryTags.letters",
        default: "Letters",
    },
];

pub const BACKDROP_TAGS: &[Tag] = &[
    Tag {
        tag: "fantasy",
        id: "gui.libraryTags.fantasy",
        default: "Fantasy",
    },
    Tag {
        tag: "music",
        id: "gui.libraryTags.music",
        default: "Music",
    },
    Tag {
        tag: "sports",
        id: "gui.libraryTags.sports",
        default: "Sports",
    },
    Tag {
        tag: "outdoors",
        id: "gui.libraryTags.outdoors",
        default: "Outdoors",
    },
    Tag {
        tag: "indoors",
        id: "gui.libraryTags.indoors",
        default: "Indoors",
    },
    Tag {
        tag: "space",
        id: "gui.libraryTags.space",
        default: "Space",
    },
    Tag {
        tag: "underwater",
        id: "gui.libraryTags.underwater",
        default: "Underwater",
    },
    Tag {
        tag: "patterns",
        id: "gui.libraryTags.patterns",
        default: "Patterns",
    },
];

pub const SOUND_TAGS: &[Tag] = &[
    Tag {
        tag: "animals",
        id: "gui.libraryTags.animals",
        default: "Animals",
    },
    Tag {
        tag: "effects",
        id: "gui.libraryTags.effects",
        default: "Effects",
    },
    Tag {
        tag: "loops",
        id: "gui.libraryTags.loops",
        default: "Loops",
    },
    Tag {
        tag: "notes",
        id: "gui.libraryTags.notes",
        default: "Notes",
    },
    Tag {
        tag: "percussion",
        id: "gui.libraryTags.percussion",
        default: "Percussion",
    },
    Tag {
        tag: "space",
        id: "gui.libraryTags.space",
        default: "Space",
    },
    Tag {
        tag: "sports",
        id: "gui.libraryTags.sports",
        default: "Sports",
    },
    Tag {
        tag: "voice",
        id: "gui.libraryTags.voice",
        default: "Voice",
    },
    Tag {
        tag: "wacky",
        id: "gui.libraryTags.wacky",
        default: "Wacky",
    },
];

pub const EXTENSION_TAGS: &[Tag] = &[
    Tag {
        tag: "scratch",
        id: "gui.libraryTags.scratch",
        default: "Scratch",
    },
    Tag {
        tag: "tw",
        id: "gui.libraryTags.tw",
        default: "RustWarp",
    },
];

pub const ALL_TAG: Tag = Tag {
    tag: "all",
    id: "gui.libraryTags.all",
    default: "All",
};

#[derive(Clone, Debug, Default)]
pub struct CostumeData {
    pub name: String,
    pub md5ext: String,
    pub bitmap_resolution: f64,
    pub rotation_center_x: f64,
    pub rotation_center_y: f64,
}

#[derive(Clone, Debug, Default)]
pub struct SoundData {
    pub name: String,
    pub md5ext: String,
    pub data_format: String,
    pub rate: u32,
    pub sample_count: u32,
}

/// 拡張機能のクレジット 1 件（リンク付きに対応）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Credit {
    pub name: String,
    pub link: Option<String>,
}

/// ライブラリのグリッドに並ぶ 1 件。
#[derive(Clone, Debug, Default)]
pub struct Item {
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    /// サムネイルの `md5ext`（Scratch CDN の URL に使う）。
    pub md5ext: Option<String>,
    /// 外部サムネイル URL（拡張機能ギャラリーの `iconURL` など）。
    pub icon_url: Option<String>,
    /// ホバー中に 300ms ごとに切り替えるコスチュームの `md5ext`。
    pub icons: Vec<String>,
    pub raw_icon: Option<&'static ImageAsset>,
    pub inset_icon: Option<&'static ImageAsset>,
    pub featured: bool,
    pub disabled: bool,
    pub incompatible_with_scratch: bool,
    pub bluetooth_required: bool,
    pub internet_required: bool,
    pub collaborator: Option<String>,
    pub credits: Vec<Credit>,
    pub docs_uri: Option<String>,
    pub samples: Vec<(String, String)>,
    pub extension_id: Option<String>,
    pub extension_url: Option<String>,
    pub href: Option<String>,
    pub coming_soon: bool,
    /// グリッド内の区切り線（favorites セクションと拡張機能ギャラリーの境目）。
    pub separator: bool,
    /// `vm.addSprite(JSON.stringify(item))` に渡す元データ。
    pub raw_sprite: Option<serde_json::Value>,
    pub costume: Option<CostumeData>,
    pub sound: Option<SoundData>,
}

impl Item {
    /// サムネイル URL（外部 `icon_url` があれば優先、無ければ Scratch CDN）。
    ///
    /// egui の SVG ローダーは URI の拡張子で形式を判定するため、実際のリクエストには
    /// 影響しない `?x=.svg`（または `.png`）を付けて拡張子を伝える。
    pub fn thumbnail_url(&self) -> Option<String> {
        if let Some(url) = &self.icon_url {
            return Some(url.clone());
        }
        self.md5ext.as_ref().map(|md5| {
            let ext = md5.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("png");
            format!("https://cdn.assets.scratch.mit.edu/internalapi/asset/{md5}/get/?x=.{ext}")
        })
    }

    pub fn separator_item() -> Self {
        Self {
            separator: true,
            ..Default::default()
        }
    }

    pub fn matches(&self, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        let q = query.to_lowercase();
        let mut haystack = self.tags.join("\n");
        haystack.push('\n');
        haystack.push_str(&self.name);
        haystack.push('\n');
        haystack.push_str(&self.description);
        haystack.to_lowercase().contains(&q)
    }

    pub fn has_tag(&self, tag: &str) -> bool {
        tag == "all" || self.tags.iter().any(|t| t.eq_ignore_ascii_case(tag))
    }
}

// ---------------------------------------------------------------------------
// JSON の形
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
// Only `md5ext` is consumed; the remaining fields exist so serde accepts the project shape.
#[allow(dead_code)]
struct RawCostume {
    name: String,
    md5ext: String,
    #[serde(default)]
    bitmap_resolution: f64,
    #[serde(default)]
    rotation_center_x: f64,
    #[serde(default)]
    rotation_center_y: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSound {
    name: String,
    md5ext: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    data_format: String,
    #[serde(default)]
    rate: u32,
    #[serde(default)]
    sample_count: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSprite {
    name: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    costumes: Vec<RawCostume>,
    #[serde(default)]
    is_stage: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCostumeEntry {
    name: String,
    md5ext: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    bitmap_resolution: f64,
    #[serde(default)]
    rotation_center_x: f64,
    #[serde(default)]
    rotation_center_y: f64,
}

fn is_byte_index_boundary(s: &str, i: usize) -> bool {
    s.is_char_boundary(i)
}

// ---------------------------------------------------------------------------
// 解析済みデータ（初回だけ）
// ---------------------------------------------------------------------------

const SPRITES_JSON: &str = include_str!(concat!(env!("OUT_DIR"), "/sprites.json"));
const COSTUMES_JSON: &str = include_str!(concat!(env!("OUT_DIR"), "/costumes.json"));
const BACKDROPS_JSON: &str = include_str!(concat!(env!("OUT_DIR"), "/backdrops.json"));
const SOUNDS_JSON: &str = include_str!(concat!(env!("OUT_DIR"), "/sounds.json"));

/// Share the library source with the web host's Surprise actions.
#[cfg(target_arch = "wasm32")]
pub fn library_catalog_json(kind: &str) -> Option<&'static str> {
    match kind {
        "sprites" => Some(SPRITES_JSON),
        "costumes" => Some(COSTUMES_JSON),
        "backdrops" => Some(BACKDROPS_JSON),
        "sounds" => Some(SOUNDS_JSON),
        _ => None,
    }
}

pub fn sprites() -> &'static [Item] {
    static DATA: OnceLock<Vec<Item>> = OnceLock::new();
    DATA.get_or_init(|| {
        let raw: Vec<serde_json::Value> = serde_json::from_str(SPRITES_JSON).unwrap_or_default();
        raw.into_iter()
            .filter_map(|value| {
                let sprite: RawSprite = serde_json::from_value(value.clone()).ok()?;
                if sprite.is_stage {
                    return None;
                }
                let icons = sprite.costumes.iter().map(|c| c.md5ext.clone()).collect();
                let first = sprite.costumes.first();
                Some(Item {
                    name: sprite.name,
                    tags: sprite.tags,
                    md5ext: first.map(|c| c.md5ext.clone()),
                    icons,
                    raw_sprite: Some(value),
                    ..Default::default()
                })
            })
            .collect()
    })
}

pub fn costumes() -> &'static [Item] {
    static DATA: OnceLock<Vec<Item>> = OnceLock::new();
    DATA.get_or_init(|| {
        let raw: Vec<RawCostumeEntry> = serde_json::from_str(COSTUMES_JSON).unwrap_or_default();
        raw.into_iter()
            .map(|c| Item {
                name: c.name.clone(),
                tags: c.tags,
                md5ext: Some(c.md5ext.clone()),
                costume: Some(CostumeData {
                    name: c.name,
                    md5ext: c.md5ext,
                    bitmap_resolution: c.bitmap_resolution,
                    rotation_center_x: c.rotation_center_x,
                    rotation_center_y: c.rotation_center_y,
                }),
                ..Default::default()
            })
            .collect()
    })
}

pub fn backdrops() -> &'static [Item] {
    static DATA: OnceLock<Vec<Item>> = OnceLock::new();
    DATA.get_or_init(|| {
        let raw: Vec<RawCostumeEntry> = serde_json::from_str(BACKDROPS_JSON).unwrap_or_default();
        raw.into_iter()
            .map(|c| Item {
                name: c.name.clone(),
                tags: c.tags,
                md5ext: Some(c.md5ext.clone()),
                costume: Some(CostumeData {
                    name: c.name,
                    md5ext: c.md5ext,
                    bitmap_resolution: c.bitmap_resolution,
                    rotation_center_x: c.rotation_center_x,
                    rotation_center_y: c.rotation_center_y,
                }),
                ..Default::default()
            })
            .collect()
    })
}

pub fn sounds() -> &'static [Item] {
    static DATA: OnceLock<Vec<Item>> = OnceLock::new();
    DATA.get_or_init(|| {
        let raw: Vec<RawSound> = serde_json::from_str(SOUNDS_JSON).unwrap_or_default();
        raw.into_iter()
            .map(|s| Item {
                name: s.name.clone(),
                tags: s.tags,
                raw_icon: Some(&SOUND_ICON),
                sound: Some(SoundData {
                    name: s.name,
                    md5ext: s.md5ext,
                    data_format: s.data_format,
                    rate: s.rate,
                    sample_count: s.sample_count,
                }),
                ..Default::default()
            })
            .collect()
    })
}

#[cfg(test)]
#[test]
fn compact_library_catalogs_preserve_the_source_data() {
    for (source, compact) in [
        (include_str!("data/sprites.json"), SPRITES_JSON),
        (include_str!("data/costumes.json"), COSTUMES_JSON),
        (include_str!("data/backdrops.json"), BACKDROPS_JSON),
        (include_str!("data/sounds.json"), SOUNDS_JSON),
    ] {
        let parse = |json| serde_json::from_str::<serde_json::Value>(json).unwrap();
        assert_eq!(parse(compact), parse(source));
        assert!(compact.len() < source.len());
    }
}

// ---------------------------------------------------------------------------
// 拡張機能（`lib/libraries/extensions/index.jsx`）
// ---------------------------------------------------------------------------

const MUSIC_PNG: ImageAsset = asset!("lib/libraries/extensions/music/music.png");
const MUSIC_SMALL: ImageAsset = asset!("lib/libraries/extensions/music/music-small.svg");
const PEN_PNG: ImageAsset = asset!("lib/libraries/extensions/pen/pen.png");
const PEN_SMALL: ImageAsset = asset!("lib/libraries/extensions/pen/pen-small.svg");
const VIDEO_PNG: ImageAsset = asset!("lib/libraries/extensions/videoSensing/video-sensing.png");
const VIDEO_SMALL: ImageAsset =
    asset!("lib/libraries/extensions/videoSensing/video-sensing-small.svg");
const FACE_SVG: ImageAsset = asset!("lib/libraries/extensions/faceSensing/face-sensing.svg");
const FACE_SMALL: ImageAsset =
    asset!("lib/libraries/extensions/faceSensing/face-sensing-small.svg");
const TTS_PNG: ImageAsset = asset!("lib/libraries/extensions/text2speech/text2speech.png");
const TTS_SMALL: ImageAsset = asset!("lib/libraries/extensions/text2speech/text2speech-small.svg");
const TRANSLATE_PNG: ImageAsset = asset!("lib/libraries/extensions/translate/translate.png");
const TRANSLATE_SMALL: ImageAsset =
    asset!("lib/libraries/extensions/translate/translate-small.png");
const MAKEY_PNG: ImageAsset = asset!("lib/libraries/extensions/makeymakey/makeymakey.png");
const MAKEY_SMALL: ImageAsset = asset!("lib/libraries/extensions/makeymakey/makeymakey-small.svg");
const MICROBIT_PNG: ImageAsset = asset!("lib/libraries/extensions/microbit/microbit.png");
const MICROBIT_SMALL: ImageAsset = asset!("lib/libraries/extensions/microbit/microbit-small.svg");
const EV3_PNG: ImageAsset = asset!("lib/libraries/extensions/ev3/ev3.png");
const EV3_SMALL: ImageAsset = asset!("lib/libraries/extensions/ev3/ev3-small.svg");
const BOOST_PNG: ImageAsset = asset!("lib/libraries/extensions/boost/boost.png");
const BOOST_SMALL: ImageAsset = asset!("lib/libraries/extensions/boost/boost-small.svg");
const WEDO_PNG: ImageAsset = asset!("lib/libraries/extensions/wedo2/wedo.png");
const WEDO_SMALL: ImageAsset = asset!("lib/libraries/extensions/wedo2/wedo-small.svg");
const GDXFOR_PNG: ImageAsset = asset!("lib/libraries/extensions/gdxfor/gdxfor.png");
const GDXFOR_SMALL: ImageAsset = asset!("lib/libraries/extensions/gdxfor/gdxfor-small.svg");
const TW_SVG: ImageAsset = asset!("lib/libraries/extensions/tw/tw.svg");
const RETURN_SVG: ImageAsset = asset!("lib/libraries/extensions/custom/return.svg");
const CUSTOM_SVG: ImageAsset = asset!("lib/libraries/extensions/custom/custom.svg");
const GALLERY_SVG: ImageAsset = asset!("lib/libraries/extensions/gallery/gallery.svg");
const SOUND_ICON: ImageAsset = asset!("components/library-item/lib-icon--sound.svg");
const SOUND_ICON_RTL: ImageAsset = asset!("components/library-item/lib-icon--sound-rtl.svg");
const SPRITE_ICON: ImageAsset = asset!("components/action-menu/icon--sprite.svg");

#[allow(clippy::too_many_arguments)]
fn ext(
    name_id: &'static str,
    name_default: &'static str,
    extension_id: &'static str,
    icon: &'static ImageAsset,
    inset: Option<&'static ImageAsset>,
    description_id: &'static str,
    description_default: &'static str,
    tags: &[&str],
) -> Item {
    Item {
        name: rw_i18n::t(name_id, name_default),
        description: rw_i18n::t(description_id, description_default),
        tags: tags.iter().map(|s| s.to_string()).collect(),
        raw_icon: Some(icon),
        inset_icon: inset,
        featured: true,
        extension_id: Some(extension_id.to_owned()),
        ..Default::default()
    }
}

/// 組み込み拡張機能（ギャラリーセクションを含まない）。
pub fn builtin_extensions() -> Vec<Item> {
    vec![
        ext(
            "gui.extension.music.name",
            "Music",
            "music",
            &MUSIC_PNG,
            Some(&MUSIC_SMALL),
            "gui.extension.music.description",
            "Play instruments and drums.",
            &["scratch"],
        ),
        ext(
            "gui.extension.pen.name",
            "Pen",
            "pen",
            &PEN_PNG,
            Some(&PEN_SMALL),
            "gui.extension.pen.description",
            "Draw with your sprites.",
            &["scratch"],
        ),
        ext(
            "gui.extension.videosensing.name",
            "Video Sensing",
            "videoSensing",
            &VIDEO_PNG,
            Some(&VIDEO_SMALL),
            "gui.extension.videosensing.description",
            "Sense motion with the camera.",
            &["scratch"],
        ),
        Item {
            extension_url: Some("https://extensions.turbowarp.org/lab/face-sensing.js".into()),
            ..ext(
                "tw.extension.faceSensing.name",
                "Face Sensing",
                "faceSensing",
                &FACE_SVG,
                Some(&FACE_SMALL),
                "tw.extension.faceSensing.description",
                "Sense faces with the camera.",
                &["scratch"],
            )
        },
        Item {
            collaborator: Some("Amazon Web Services".into()),
            internet_required: true,
            ..ext(
                "gui.extension.text2speech.name",
                "Text to Speech",
                "text2speech",
                &TTS_PNG,
                Some(&TTS_SMALL),
                "gui.extension.text2speech.description",
                "Make your projects talk.",
                &["scratch"],
            )
        },
        Item {
            collaborator: Some("Google".into()),
            internet_required: true,
            ..ext(
                "gui.extension.translate.name",
                "Translate",
                "translate",
                &TRANSLATE_PNG,
                Some(&TRANSLATE_SMALL),
                "gui.extension.translate.description",
                "Translate text into many languages.",
                &["scratch"],
            )
        },
        Item {
            collaborator: Some("JoyLabz".into()),
            ..ext(
                "gui.extension.makeymakey.name",
                "Makey Makey",
                "makeymakey",
                &MAKEY_PNG,
                Some(&MAKEY_SMALL),
                "gui.extension.makeymakey.description",
                "Make anything into a key.",
                &["scratch"],
            )
        },
        Item {
            collaborator: Some("micro:bit".into()),
            bluetooth_required: true,
            internet_required: true,
            ..ext(
                "gui.extension.microbit.name",
                "micro:bit",
                "microbit",
                &MICROBIT_PNG,
                Some(&MICROBIT_SMALL),
                "gui.extension.microbit.description",
                "Connect your projects with the world.",
                &["scratch"],
            )
        },
        Item {
            collaborator: Some("LEGO".into()),
            bluetooth_required: true,
            internet_required: true,
            ..ext(
                "gui.extension.ev3.name",
                "LEGO MINDSTORMS EV3",
                "ev3",
                &EV3_PNG,
                Some(&EV3_SMALL),
                "gui.extension.ev3.description",
                "Build interactive robots and more.",
                &["scratch"],
            )
        },
        Item {
            collaborator: Some("LEGO".into()),
            bluetooth_required: true,
            internet_required: true,
            ..ext(
                "gui.extension.boost.name",
                "LEGO BOOST",
                "boost",
                &BOOST_PNG,
                Some(&BOOST_SMALL),
                "gui.extension.boost.description",
                "Bring robotic creations to life.",
                &["scratch"],
            )
        },
        Item {
            collaborator: Some("LEGO".into()),
            bluetooth_required: true,
            internet_required: true,
            ..ext(
                "gui.extension.wedo2.name",
                "LEGO Education WeDo 2.0",
                "wedo2",
                &WEDO_PNG,
                Some(&WEDO_SMALL),
                "gui.extension.wedo2.description",
                "Build with motors and sensors.",
                &["scratch"],
            )
        },
        Item {
            collaborator: Some("Vernier".into()),
            bluetooth_required: true,
            internet_required: true,
            ..ext(
                "gui.extension.gdxfor.name",
                "Go Direct Force & Acceleration",
                "gdxfor",
                &GDXFOR_PNG,
                Some(&GDXFOR_SMALL),
                "gui.extension.gdxfor.description",
                "Sense push, pull, motion, and spin.",
                &["scratch"],
            )
        },
        Item {
            incompatible_with_scratch: true,
            ..ext(
                "tw.customReporters.name",
                "Custom Reporters",
                "procedures_enable_return",
                &RETURN_SVG,
                None,
                "tw.customReporters.description",
                "Allow custom blocks to output values and be used as inputs.",
                &["tw"],
            )
        },
        Item {
            incompatible_with_scratch: true,
            ..ext(
                "tw.twExtension.name",
                "RustWarp Blocks",
                "tw",
                &TW_SVG,
                None,
                "tw.twExtension.description",
                "Weird new blocks.",
                &["tw"],
            )
        },
        Item {
            ..ext(
                "tw.customExtension.name",
                "Custom Extension",
                "custom_extension",
                &CUSTOM_SVG,
                None,
                "tw.customExtension.description",
                "Load custom extensions from URLs, files, or JavaScript source code.",
                &["tw"],
            )
        },
    ]
}

fn gallery_card(description_id: &'static str, description_default: &'static str) -> Item {
    Item {
        name: rw_i18n::t_args(
            "tw.extensionGallery.name",
            "{APP_NAME} Extension Gallery",
            &[("APP_NAME", rw_i18n::APP_NAME)],
        ),
        description: rw_i18n::t(description_id, description_default),
        tags: vec!["tw".into()],
        raw_icon: Some(&GALLERY_SVG),
        featured: true,
        href: Some("https://extensions.turbowarp.org/".into()),
        extension_id: Some("gallery".into()),
        ..Default::default()
    }
}

pub fn gallery_more_item() -> Item {
    gallery_card(
        "tw.extensionGallery.more",
        "Learn more about extensions at extensions.turbowarp.org.",
    )
}

pub fn gallery_loading_item() -> Item {
    gallery_card(
        "tw.extensionGallery.loading",
        "Loading extension gallery...",
    )
}

pub fn gallery_error_item() -> Item {
    gallery_card(
        "tw.extensionGallery.error",
        "Error loading extension gallery. Visit extensions.turbowarp.org to find more extensions.",
    )
}

/// 組み込み拡張機能 + TurboWarp 独自の項目 + ギャラリーへのリンク。
pub fn extensions() -> Vec<Item> {
    let mut items = builtin_extensions();
    items.push(Item::separator_item());
    items.push(gallery_more_item());
    items
}

/// サウンドライブラリのサムネイル（サウンドアイコン）。
pub fn sound_icon() -> &'static ImageAsset {
    &SOUND_ICON
}

/// RTL 時のサウンドライブラリサムネイル。
pub fn sound_icon_rtl() -> &'static ImageAsset {
    &SOUND_ICON_RTL
}

/// アイコンが無い拡張機能用（`action-menu/icon--sprite.svg`）。
pub fn sprite_icon() -> &'static ImageAsset {
    &SPRITE_ICON
}

/// `tw-extension-separator/removed-trademarks.jsx` の文言。
pub fn removed_trademarks() -> String {
    rw_i18n::t(
        "tw.removedTrademarks",
        "Some items that contained Scratch trademarks are no longer listed here.",
    )
}

/// `frame` の色を 1 度だけ作るための小さなヘルパ。
pub fn palette_cached() -> &'static frame::Palette {
    static P: OnceLock<frame::Palette> = OnceLock::new();
    P.get_or_init(|| frame::palette(&rw_theme::Theme::default()))
}

/// 名前の切り詰め（`text-overflow: ellipsis` の代わり）。
pub fn ellipsize(text: &str, max_bytes: usize) -> String {
    if !is_byte_index_boundary(text, text.len().min(max_bytes)) {
        return text.to_string();
    }
    if text.len() <= max_bytes {
        text.to_string()
    } else {
        format!("{}…", &text[..max_bytes])
    }
}
