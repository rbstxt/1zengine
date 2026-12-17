//! 音エディターのSVGアイコン。TurboWarpと同じ画像を使い、テーマ色へ塗り替える。

use std::borrow::Cow;
use std::collections::HashMap;

use egui::{Color32, load::Bytes};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SoundIcon {
    Play,
    Stop,
    Undo,
    Redo,
    Copy,
    Paste,
    CopyToNew,
    Delete,
    Trim,
    FadeIn,
    FadeOut,
    Reverse,
    Faster,
    Slower,
    Louder,
    Softer,
    Mute,
    AddSound,
    Handle,
    Sound,
}

impl SoundIcon {
    fn path(self) -> &'static str {
        match self {
            Self::Play => "components/sound-editor/icon--play.svg",
            Self::Stop => "components/sound-editor/icon--stop.svg",
            Self::Undo => "components/sound-editor/icon--undo.svg",
            Self::Redo => "components/sound-editor/icon--redo.svg",
            Self::Copy => "components/sound-editor/icon--copy.svg",
            Self::Paste => "components/sound-editor/icon--paste.svg",
            Self::CopyToNew => "components/sound-editor/icon--copy-to-new.svg",
            Self::Delete => "components/sound-editor/icon--delete.svg",
            Self::Trim => "components/sound-editor/icon--trim.svg",
            Self::FadeIn => "components/sound-editor/icon--fade-in.svg",
            Self::FadeOut => "components/sound-editor/icon--fade-out.svg",
            Self::Reverse => "components/sound-editor/icon--reverse.svg",
            Self::Faster => "components/sound-editor/icon--faster.svg",
            Self::Slower => "components/sound-editor/icon--slower.svg",
            Self::Louder => "components/sound-editor/icon--louder.svg",
            Self::Softer => "components/sound-editor/icon--softer.svg",
            Self::Mute => "components/sound-editor/icon--mute.svg",
            Self::AddSound => "components/asset-panel/icon--add-sound-lib.svg",
            Self::Handle => "components/audio-trimmer/icon--handle.svg",
            Self::Sound => "components/asset-panel/icon--sound.svg",
        }
    }

    fn recolor(self) -> bool {
        matches!(
            self,
            Self::Undo
                | Self::Redo
                | Self::Copy
                | Self::Paste
                | Self::CopyToNew
                | Self::Delete
                | Self::Handle
                | Self::Sound
        )
    }

    /// 塗り替える元の色。tw-recolor は `#855cd6` を置換するが、一覧のスピーカーだけは
    /// `icon--sound.svg` の `#575E75` をアクセント色へ替える。
    fn recolor_token(self) -> &'static str {
        match self {
            Self::Sound => "#575e75",
            _ => "#855cd6",
        }
    }

    fn bytes(self) -> &'static [u8] {
        macro_rules! asset {
            ($path:literal) => {
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../assets/gui/",
                    $path
                ))
            };
        }
        match self {
            Self::Play => asset!("components/sound-editor/icon--play.svg"),
            Self::Stop => asset!("components/sound-editor/icon--stop.svg"),
            Self::Undo => asset!("components/sound-editor/icon--undo.svg"),
            Self::Redo => asset!("components/sound-editor/icon--redo.svg"),
            Self::Copy => asset!("components/sound-editor/icon--copy.svg"),
            Self::Paste => asset!("components/sound-editor/icon--paste.svg"),
            Self::CopyToNew => asset!("components/sound-editor/icon--copy-to-new.svg"),
            Self::Delete => asset!("components/sound-editor/icon--delete.svg"),
            Self::Trim => asset!("components/sound-editor/icon--trim.svg"),
            Self::FadeIn => asset!("components/sound-editor/icon--fade-in.svg"),
            Self::FadeOut => asset!("components/sound-editor/icon--fade-out.svg"),
            Self::Reverse => asset!("components/sound-editor/icon--reverse.svg"),
            Self::Faster => asset!("components/sound-editor/icon--faster.svg"),
            Self::Slower => asset!("components/sound-editor/icon--slower.svg"),
            Self::Louder => asset!("components/sound-editor/icon--louder.svg"),
            Self::Softer => asset!("components/sound-editor/icon--softer.svg"),
            Self::Mute => asset!("components/sound-editor/icon--mute.svg"),
            Self::AddSound => asset!("components/asset-panel/icon--add-sound-lib.svg"),
            Self::Handle => asset!("components/audio-trimmer/icon--handle.svg"),
            Self::Sound => asset!("components/asset-panel/icon--sound.svg"),
        }
    }

    fn static_source(self) -> egui::ImageSource<'static> {
        egui::ImageSource::Bytes {
            uri: Cow::Owned(format!("bytes://gui/{}", self.path())),
            bytes: Bytes::Static(self.bytes()),
        }
    }
}

#[derive(Default)]
pub struct SoundIcons {
    cache: HashMap<(&'static str, [u8; 4]), (Bytes, &'static str)>,
}

impl SoundIcons {
    pub fn source(&mut self, icon: SoundIcon, accent: Color32) -> egui::ImageSource<'static> {
        if !icon.recolor() {
            return icon.static_source();
        }
        let key = (icon.path(), accent.to_array());
        let (bytes, uri) = self.cache.entry(key).or_insert_with(|| {
            let text = std::str::from_utf8(icon.bytes()).unwrap_or_default();
            let recolored = recolor_svg(text, accent, icon.recolor_token());
            let uri: &'static str = Box::leak(
                format!(
                    "bytes://sound-icon/{}-{:02x}{:02x}{:02x}.svg",
                    icon.path().replace('/', "_"),
                    accent.r(),
                    accent.g(),
                    accent.b()
                )
                .into_boxed_str(),
            );
            (Bytes::from(recolored.into_bytes()), uri)
        });
        egui::ImageSource::Bytes {
            uri: Cow::Borrowed(*uri),
            bytes: bytes.clone(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        ui: &egui::Ui,
        icon: SoundIcon,
        rect: egui::Rect,
        accent: Color32,
        opacity: f32,
        flip_x: bool,
        flip_y: bool,
    ) {
        let source = self.source(icon, accent);
        let mut image = egui::Image::new(source)
            .maintain_aspect_ratio(false)
            .fit_to_exact_size(rect.size());
        let mut uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        if flip_x {
            uv = egui::Rect::from_min_max(egui::pos2(1.0, uv.top()), egui::pos2(0.0, uv.bottom()));
        }
        if flip_y {
            uv = egui::Rect::from_min_max(egui::pos2(uv.left(), 1.0), egui::pos2(uv.right(), 0.0));
        }
        image = image.uv(uv);
        if opacity < 1.0 {
            image = image.tint(Color32::from_white_alpha(
                (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
            ));
        }
        image.paint_at(ui, rect);
    }
}

fn recolor_svg(source: &str, accent: Color32, token: &str) -> String {
    let accent = format!("#{:02x}{:02x}{:02x}", accent.r(), accent.g(), accent.b());
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(index) = find_ignore_ascii_case(rest, token) {
        out.push_str(&rest[..index]);
        out.push_str(&accent);
        rest = &rest[index + token.len()..];
    }
    out.push_str(rest);
    out
}

fn find_ignore_ascii_case(haystack: &str, needle: &str) -> Option<usize> {
    let haystack = haystack.as_bytes();
    let needle = needle.as_bytes();
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    (0..=haystack.len() - needle.len())
        .find(|&index| haystack[index..index + needle.len()].eq_ignore_ascii_case(needle))
}
