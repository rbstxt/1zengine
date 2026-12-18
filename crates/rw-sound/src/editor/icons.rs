//! サウンドエディタで使う SVG アイコン。
//!
//! TurboWarp は webpack の tw-recolor ローダで `#855cd6` をアクセント色
//! （既定テーマでは `--looks-secondary` = `#ff4c4c`）に置換する。
//! ここでは表示時に同じ置換をしてキャッシュする。

use std::borrow::Cow;
use std::collections::HashMap;

use egui::Color32;
use egui::load::Bytes;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Play,
    Stop,
    Undo,
    Redo,
    Copy,
    Paste,
    CopyToNew,
    Delete,
    Faster,
    Slower,
    Louder,
    Softer,
    Mute,
    FadeIn,
    FadeOut,
    Reverse,
    Robot,
    Echo,
    Handle,
}

impl Icon {
    pub fn path(self) -> &'static str {
        match self {
            Self::Play => "components/sound-editor/icon--play.svg",
            Self::Stop => "components/sound-editor/icon--stop.svg",
            Self::Undo => "components/sound-editor/icon--undo.svg",
            Self::Redo => "components/sound-editor/icon--redo.svg",
            Self::Copy => "components/sound-editor/icon--copy.svg",
            Self::Paste => "components/sound-editor/icon--paste.svg",
            Self::CopyToNew => "components/sound-editor/icon--copy-to-new.svg",
            Self::Delete => "components/sound-editor/icon--delete.svg",
            Self::Faster => "components/sound-editor/icon--faster.svg",
            Self::Slower => "components/sound-editor/icon--slower.svg",
            Self::Louder => "components/sound-editor/icon--louder.svg",
            Self::Softer => "components/sound-editor/icon--softer.svg",
            Self::Mute => "components/sound-editor/icon--mute.svg",
            Self::FadeIn => "components/sound-editor/icon--fade-in.svg",
            Self::FadeOut => "components/sound-editor/icon--fade-out.svg",
            Self::Reverse => "components/sound-editor/icon--reverse.svg",
            Self::Robot => "components/sound-editor/icon--robot.svg",
            Self::Echo => "components/sound-editor/icon--echo.svg",
            Self::Handle => "components/audio-trimmer/icon--handle.svg",
        }
    }

    /// tw-recolor の対象（`#855cd6` を含むアイコン）か。
    pub fn recolor(self) -> bool {
        matches!(
            self,
            Self::Undo
                | Self::Redo
                | Self::Copy
                | Self::Paste
                | Self::CopyToNew
                | Self::Delete
                | Self::Handle
        )
    }

    pub fn bytes(self) -> &'static [u8] {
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
            Self::Faster => asset!("components/sound-editor/icon--faster.svg"),
            Self::Slower => asset!("components/sound-editor/icon--slower.svg"),
            Self::Louder => asset!("components/sound-editor/icon--louder.svg"),
            Self::Softer => asset!("components/sound-editor/icon--softer.svg"),
            Self::Mute => asset!("components/sound-editor/icon--mute.svg"),
            Self::FadeIn => asset!("components/sound-editor/icon--fade-in.svg"),
            Self::FadeOut => asset!("components/sound-editor/icon--fade-out.svg"),
            Self::Reverse => asset!("components/sound-editor/icon--reverse.svg"),
            Self::Robot => asset!("components/sound-editor/icon--robot.svg"),
            Self::Echo => asset!("components/sound-editor/icon--echo.svg"),
            Self::Handle => asset!("components/audio-trimmer/icon--handle.svg"),
        }
    }

    fn static_source(self) -> egui::ImageSource<'static> {
        egui::ImageSource::Bytes {
            uri: Cow::Owned(format!("bytes://gui/{}", self.path())),
            bytes: Bytes::Static(self.bytes()),
        }
    }
}

/// アイコンのキャッシュ（アクセント色ごとの再配色 SVG）。
#[derive(Default)]
pub struct Icons {
    cache: HashMap<(&'static str, [u8; 4]), (egui::load::Bytes, &'static str)>,
}

impl Icons {
    pub fn source(&mut self, icon: Icon, accent: Color32) -> egui::ImageSource<'static> {
        if !icon.recolor() {
            return icon.static_source();
        }
        let key = (icon.path(), accent.to_array());
        let (bytes, uri) = self.cache.entry(key).or_insert_with(|| {
            let text = std::str::from_utf8(icon.bytes()).unwrap_or_default();
            let recolored = recolor_svg(text, accent);
            let uri: &'static str = Box::leak(
                format!(
                    "bytes://rw-sound/{}-{:02x}{:02x}{:02x}.svg",
                    icon.path().replace('/', "_"),
                    accent.r(),
                    accent.g(),
                    accent.b()
                )
                .into_boxed_str(),
            );
            (egui::load::Bytes::from(recolored.into_bytes()), uri)
        });
        egui::ImageSource::Bytes {
            uri: Cow::Borrowed(*uri),
            bytes: bytes.clone(),
        }
    }

    /// `rect` にアイコンを描く。`opacity` は 0..1。
    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        ui: &egui::Ui,
        icon: Icon,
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

/// `#855cd6` を `accent` に置換する（大文字小文字を無視、tw-recolor/build.js と同じ）。
fn recolor_svg(source: &str, accent: Color32) -> String {
    let accent = format!("#{:02x}{:02x}{:02x}", accent.r(), accent.g(), accent.b());
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(index) = find_ignore_ascii_case(rest, "#855cd6") {
        out.push_str(&rest[..index]);
        out.push_str(&accent);
        rest = &rest[index + 7..];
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
        .find(|&i| haystack[i..i + needle.len()].eq_ignore_ascii_case(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recolor_is_case_insensitive_and_handles_alpha() {
        let svg = r##"<path fill="#855CD6"/><path style="fill:#855cd6"/><g stroke="#855CD633"/>"##;
        let out = recolor_svg(svg, Color32::from_rgb(0xff, 0x4c, 0x4c));
        assert_eq!(
            out,
            r##"<path fill="#ff4c4c"/><path style="fill:#ff4c4c"/><g stroke="#ff4c4c33"/>"##
        );
    }

    #[test]
    fn icons_point_at_existing_assets() {
        for icon in [
            Icon::Play,
            Icon::Stop,
            Icon::Undo,
            Icon::Redo,
            Icon::Copy,
            Icon::Paste,
            Icon::CopyToNew,
            Icon::Delete,
            Icon::Faster,
            Icon::Slower,
            Icon::Louder,
            Icon::Softer,
            Icon::Mute,
            Icon::FadeIn,
            Icon::FadeOut,
            Icon::Reverse,
            Icon::Robot,
            Icon::Echo,
            Icon::Handle,
        ] {
            assert!(!icon.bytes().is_empty(), "{}", icon.path());
        }
    }
}
