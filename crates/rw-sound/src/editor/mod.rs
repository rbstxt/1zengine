//! サウンドエディタ（`components/sound-editor/sound-editor.jsx` + `containers/sound-editor.jsx`）。
//!
//! 数値は scratch-gui の CSS と、TurboWarp を 1280x720 で実測した DOM から取得している。
//! 右側のサウンド一覧（asset panel）は rw-gui の担当。このクレートは詳細ペインだけを描く。

mod icons;
#[cfg(target_arch = "wasm32")]
mod web;

use std::collections::VecDeque;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};
use rw_bridge::Runtime;
use rw_core::{AppState, Command, Event, TargetId};
use rw_theme::{
    TextInput, Theme,
    text::{self, TextStyle},
};

use crate::audio::{AudioBuffer, SOUND_BYTE_LIMIT};
use crate::effects::{self, Effect};
use crate::player::Player;
use crate::waveform::Waveform;
use icons::{Icon, Icons};

/// 1rem = 16px。sound-editor.css と実測 DOM の値。
const SPACE: f32 = 8.0; // scratch-gui css/units.css:4 ($space: 0.5rem)
const EDITOR_PADDING: f32 = 2.0 * SPACE; // scratch-gui components/sound-editor/sound-editor.css:8 (calc(2 * $space))
const ROW_GAP: f32 = 2.0 * SPACE; // scratch-gui components/sound-editor/sound-editor.css:22 (calc(2 * $space))
const LABEL_MARGIN: f32 = 8.0; // scratch-gui components/forms/label.css:29,33 (0.5rem)
const INPUT_HEIGHT: f32 = 32.0; // scratch-gui components/forms/input.css:5 (height: 2rem)
const BUTTON_GROUP_MARGIN: f32 = 16.0; // scratch-gui components/sound-editor/sound-editor.css:210,214 (1rem)
const BUTTON_RADIUS: u8 = 4; // scratch-gui css/units.css:19 ($form-radius: calc($space / 2)), components/sound-editor/sound-editor.css:75,238,245
const WAVEFORM_MARGIN_Y: f32 = 20.0; // scratch-gui components/sound-editor/sound-editor.css:71-72 (margin-top/bottom: 20px)
const WAVEFORM_RADIUS: u8 = 5; // scratch-gui components/sound-editor/sound-editor.css:69 (border-radius: 5px)
const WAVEFORM_BG_TINT: Color32 = Color32::from_rgb(207, 99, 207); // scratch-gui components/sound-editor/sound-editor.css:67 (hsl(300, 53%, 60%))
const WAVEFORM_BG_OPACITY: f32 = 0.15; // scratch-gui components/sound-editor/sound-editor.css:67 (hsla(..., 0.15))
const PLAY_BUTTON_SIZE: f32 = 48.0; // scratch-gui components/sound-editor/sound-editor.css:120-121 (3rem)
const PLAY_BUTTON_PADDING: f32 = 12.0; // scratch-gui components/sound-editor/sound-editor.css:127 (0.75rem)
const PLAY_ICON_HEIGHT: f32 = PLAY_BUTTON_SIZE - 2.0 * PLAY_BUTTON_PADDING; // scratch-gui components/sound-editor/sound-editor.css:120,127,131-134 (24px)
const PLAY_ICON_WIDTH: f32 = PLAY_ICON_HEIGHT * 49.0 / 52.0; // scratch-gui components/sound-editor/icon--play.svg:2 (49x52 aspect ratio = 22.615px)
const TOOL_ICON_SIZE: f32 = 24.0; // scratch-gui components/sound-editor/sound-editor.css:201 (height: 1.5rem)
const EFFECT_ICON_SIZE: f32 = 20.0; // scratch-gui components/sound-editor/sound-editor.css:182-183 (1.25rem)
const ICON_BUTTON_PAD_Y: f32 = 4.0; // scratch-gui components/sound-editor/sound-editor.css:174,192 (padding: 0.25rem 0)
const ICON_BUTTON_LABEL_GAP: f32 = 2.0; // scratch-gui components/icon-button/icon-button.css:19 (0.5rem) + sound-editor.css:184,202 (-0.375rem) = 0.125rem
const ICON_BUTTON_RADIUS: f32 = 8.0; // scratch-gui components/icon-button/icon-button.css:11 (border-radius: 0.5rem)
const ICON_BUTTON_DISABLED_OPACITY: f32 = 0.5; // scratch-gui components/icon-button/icon-button.css:24 (opacity: 0.5)
const UNDO_DISABLED_OPACITY: f32 = 0.25; // scratch-gui components/sound-editor/sound-editor.css:249 (opacity: 0.25)
const ALERT_RADIUS: u8 = 5; // scratch-gui components/sound-editor/sound-editor.css:266 (border-radius: 5px)
const ALERT_PADDING: f32 = SPACE; // scratch-gui components/sound-editor/sound-editor.css:267 (padding: $space = 8px)
const ALERT_BORDER: f32 = 1.0; // scratch-gui components/sound-editor/sound-editor.css:270 (border-width: 1px)
const ALERT_TOO_LARGE_BG_RGBA: [u8; 4] = [0xFF, 0x77, 0x00, 77]; // scratch-gui components/sound-editor/sound-editor.css:280 (rgba(255, 119, 0, 0.3))
const ALERT_TOO_LARGE_BORDER: Color32 = Color32::from_rgb(0xFF, 0x77, 0x00); // scratch-gui components/sound-editor/sound-editor.css:281 (rgb(255, 119, 0))
const ALERT_STEREO_BG_RGBA: [u8; 4] = [0x91, 0x91, 0xFF, 77]; // scratch-gui components/sound-editor/sound-editor.css:275 (rgba(145, 145, 255, 0.3))
const ALERT_STEREO_BORDER: Color32 = Color32::from_rgb(0x91, 0x91, 0xFF); // scratch-gui components/sound-editor/sound-editor.css:276 (rgb(145, 145, 255))

// Icon buttons are `padding: 0.25rem 0` + `img` + `.title { margin-top: 0.5rem }` and the image takes
// `margin-bottom: -0.375rem`, so the content box is `4 + img + (8 - 6) + labelLineBox + 4`
// (scratch-gui components/sound-editor/sound-editor.css:169-203,
// components/icon-button/icon-button.css:18-21). The label's line box comes from the font: 12px for
// 10px text on macOS, 11px on the Linux pixeldiff runner, which is the 1px row-height difference that
// used to push the waveform, effects and info rows down. `measure_icon_button` adds it, so the total
// matches whichever browser paints it.
const ROW_HEIGHT_MIN: f32 = 2.0 * ICON_BUTTON_PAD_Y + TOOL_ICON_SIZE + ICON_BUTTON_LABEL_GAP; // 34px
const EFFECT_HEIGHT_MIN: f32 = 2.0 * ICON_BUTTON_PAD_Y + EFFECT_ICON_SIZE + ICON_BUTTON_LABEL_GAP; // 30px
/// Fallback for native builds; on wasm the browser's own intrinsic width is measured instead.
const NAME_INPUT_WIDTH: f32 = 139.0; // scratch-gui components/sound-editor/sound-editor.css:56, components/forms/input.css:5-17 (default size=20 text input)
const UNDO_FIRST_WIDTH: f32 = 32.1875; // scratch-gui components/sound-editor/sound-editor.css:79,110,226 (1px border + 0.35rem*2 + 1.25rem)
const UNDO_SECOND_WIDTH: f32 = 33.1875; // scratch-gui components/sound-editor/sound-editor.css:79,83,110 (2px borders + 0.35rem*2 + 1.25rem)
const TOOL_BUTTON_WIDTH: f32 = 64.0; // scratch-gui components/sound-editor/sound-editor.css:200 (.tool-button img width: 4rem)
const EFFECT_WIDTH: f32 = 60.0; // scratch-gui components/sound-editor/sound-editor.css:170 (flex-basis: 60px)
const PLAY_OUTER_WIDTH: f32 = PLAY_BUTTON_SIZE + 2.0 * SPACE + 1.0; // scratch-gui components/sound-editor/sound-editor.css:39-40,121 (48px + 16px + 1px = 65px)
/// `.info-row` line box: `0.85rem` at `line-height: normal` (`asset-panel.css:10`; `sound-editor.css`
/// sets no line height). Helvetica Neue's 13.6px face measures 15px in the reference capture
/// (`layout.json`: `.info-row` is 15px; the 17px below it is the `calc(2 * $space)` margin).
const INFO_ROW_HEIGHT: f32 = 15.0;
/// `.alert` is `align-items: center` around one line of the same text (`sound-editor.css:264-272`).
const ALERT_HEIGHT: f32 = 2.0 * (ALERT_BORDER + ALERT_PADDING) + INFO_ROW_HEIGHT;

const FONT_TINY: TextStyle = TextStyle::gui(10.0); // scratch-gui components/sound-editor/sound-editor.css:172,190, components/forms/label.css:21 (0.625rem)
const FONT_BODY: TextStyle = TextStyle::gui(13.6); // scratch-gui components/asset-panel/asset-panel.css:10 (0.85rem)
const FONT_NOT_SUPPORTED: TextStyle = TextStyle::gui(20.4); // scratch-gui components/tw-sound-editor-not-supported/sound-editor-not-supported.css:8 (1.5em of 0.85rem = 20.4px)

const UNDO_STACK_SIZE: usize = 99; // scratch-gui containers/sound-editor.jsx:20
const MAX_RMS: f32 = 1.2; // scratch-gui containers/sound-editor.jsx:22
const MIN_SELECTION_DURATION_MS: f64 = 500.0; // scratch-gui containers/audio-selector.jsx:9 (MIN_DURATION = 500)
const MIN_SELECTION_LENGTH: f64 = 0.01; // scratch-gui containers/audio-selector.jsx:8 (MIN_LENGTH = 0.01)

/// AudioSelector の `selection-background` は `$looks-secondary` を opacity 0.5 で重ねる。
const SELECTION_ALPHA: u8 = 128; // scratch-gui components/audio-trimmer/audio-trimmer.css:45 (opacity: 0.5)

const HANDLE_SIZE: f32 = 30.0; // scratch-gui components/audio-trimmer/audio-trimmer.css:4-5 ($trim-handle-width/height: 30px)
const LEFT_HANDLE_OFFSET_X: f32 = -25.5; // scratch-gui components/audio-trimmer/audio-trimmer.css:4,6,114,128 (-30 + 3*1.5)
const RIGHT_HANDLE_OFFSET_X: f32 = -4.5; // scratch-gui components/audio-trimmer/audio-trimmer.css:4,6,93,128 (mirrored scaleX(-1): -3*1.5)
const TOP_HANDLE_OFFSET_Y: f32 = -26.0; // scratch-gui components/audio-trimmer/audio-trimmer.css:5-6,63,139 (-30 + 3 + 1px trim-line top border)
const BOTTOM_HANDLE_OFFSET_Y: f32 = -4.0; // scratch-gui components/audio-trimmer/audio-trimmer.css:5-6,63,143 (-(3 + 1px trim-line bottom border))

struct UndoItem {
    buffer: AudioBuffer,
    trim_start: Option<f64>,
    trim_end: Option<f64>,
}

struct LoadedSound {
    target: TargetId,
    index: usize,
    name: String,
    buffer: AudioBuffer,
    levels: Vec<f32>,
    waveform: Waveform,
    channels: u32,
    size: usize,
}

impl LoadedSound {
    fn new(
        target: TargetId,
        index: usize,
        name: String,
        buffer: AudioBuffer,
        channels: u32,
        size: usize,
    ) -> Self {
        let levels = buffer.chunk_levels(1024);
        let waveform = Waveform::from_levels(
            &levels,
            crate::waveform::VIEWBOX_WIDTH,
            crate::waveform::VIEWBOX_HEIGHT,
        );
        Self {
            target,
            index,
            name,
            buffer,
            levels,
            waveform,
            channels,
            size,
        }
    }

    fn set_buffer(&mut self, buffer: AudioBuffer) {
        self.levels = buffer.chunk_levels(1024);
        self.waveform = Waveform::from_levels(
            &self.levels,
            crate::waveform::VIEWBOX_WIDTH,
            crate::waveform::VIEWBOX_HEIGHT,
        );
        self.size = buffer.wav_byte_len();
        self.buffer = buffer;
    }
}

#[derive(Clone, Debug)]
enum Drag {
    None,
    NewSelection {
        initial: f64,
        press_x: f32,
        press_ms: f64,
    },
    Handle {
        side: Side,
        initial_start: f64,
        initial_end: f64,
        press_x: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Start,
    End,
}

#[derive(Clone, Copy, Debug)]
enum Action {
    Play,
    Stop,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    CopyToNew,
    Delete,
    DeleteInverse,
    SelectAll,
    ClearSelection,
    ApplyEffect(Effect),
    Rename,
}

/// Icons that receive `transform: scaleX(-1)` in RTL (`sound-editor.css` + `sound-editor.jsx`).
fn icon_flips_in_rtl(icon: Icon) -> bool {
    matches!(
        icon,
        Icon::Undo | Icon::Redo | Icon::CopyToNew | Icon::Louder | Icon::Softer | Icon::Mute
    )
}

#[derive(Clone, Debug)]
struct Layout {
    editor: Rect,
    rtl: bool,
    content: Rect,
    row1: Rect,
    name_input: Rect,
    undo_group: Rect,
    divider_1_x: f32,
    tool_rects: [Rect; 3],
    divider_2_x: f32,
    delete: Rect,
    wave_outer: Rect,
    wave_inner: Rect,
    row3: Rect,
    play: Rect,
    effects: Rect,
    effect_rects: [Rect; 10],
    info: Rect,
}

impl Layout {
    fn new(
        editor: Rect,
        label_width: f32,
        tool_sizes: [(f32, f32); 4],
        effect_sizes: [(f32, f32); 10],
        rtl: bool,
        name_input_width: f32,
    ) -> Self {
        let content = editor.shrink(EDITOR_PADDING);
        let row1_height = tool_sizes
            .iter()
            .map(|&(_, h)| h)
            .fold(ROW_HEIGHT_MIN, f32::max);
        let row1 = Rect::from_min_size(content.min, Vec2::new(content.width(), row1_height));
        // The label and undo/redo retain their intrinsic widths. The input can
        // shrink when the panel is narrower than the toolbar.
        let name_offset = label_width + LABEL_MARGIN;
        let undo_width = UNDO_FIRST_WIDTH + UNDO_SECOND_WIDTH;
        let tool_group_width = tool_sizes[0].0 + tool_sizes[1].0 + tool_sizes[2].0;
        let delete_width = tool_sizes[3].0;
        // 4 * 16px (button-group margin + 2x input-group padding/margin) + 2px (two 1px dashed borders)
        // scratch-gui components/sound-editor/sound-editor.css:30-45,209-215
        let reserved = name_offset
            + undo_width
            + BUTTON_GROUP_MARGIN * 4.0
            + 2.0
            + tool_group_width
            + delete_width;
        let input_width = name_input_width.min((content.width() - reserved).max(26.0));
        let input_top = row1.top() + ((row1_height - INPUT_HEIGHT) / 2.0).round();
        let name_input = Rect::from_min_size(
            Pos2::new(content.left() + name_offset, input_top),
            Vec2::new(input_width, INPUT_HEIGHT),
        );
        let undo_group = Rect::from_min_size(
            Pos2::new(name_input.right() + BUTTON_GROUP_MARGIN, name_input.top()),
            Vec2::new(undo_width, INPUT_HEIGHT),
        );
        // scratch-gui components/sound-editor/sound-editor.css:31,39-40 (padding 16px + 1px dashed border + margin 16px)
        let divider_1_x = undo_group.right() + ROW_GAP + 0.5;
        let tool_group_left = divider_1_x + ROW_GAP + 0.5;
        let mut tool_rects = [Rect::NOTHING; 3];
        let mut cursor_x = tool_group_left;
        // scratch-gui sound-editor.jsx:223-250 and sound-editor.css:11-29:
        // the nested input group stretches its buttons to the tallest label, while the
        // outer row centers the group and the separate Delete button independently.
        let group_height = tool_sizes[..3].iter().map(|&(_, h)| h).fold(0.0, f32::max);
        let top = row1.top() + ((row1_height - group_height) / 2.0).round();
        for i in 0..3 {
            let w = tool_sizes[i].0;
            tool_rects[i] =
                Rect::from_min_size(Pos2::new(cursor_x, top), Vec2::new(w, group_height));
            cursor_x += w;
        }
        let divider_2_x = cursor_x + ROW_GAP + 0.5;
        let delete_top = row1.top() + ((row1_height - tool_sizes[3].1) / 2.0).round();
        let delete = Rect::from_min_size(
            Pos2::new(divider_2_x + 0.5, delete_top),
            Vec2::new(delete_width, tool_sizes[3].1),
        );
        let reflect_x = |x: f32| {
            if rtl {
                content.right() - (x - content.left())
            } else {
                x
            }
        };
        let reflect_rect = |rect: Rect| {
            Rect::from_two_pos(
                Pos2::new(reflect_x(rect.left()), rect.top()),
                Pos2::new(reflect_x(rect.right()), rect.bottom()),
            )
        };
        for rect in &mut tool_rects {
            *rect = reflect_rect(*rect);
        }

        let wave_width = content.width();
        let wave_height = ((wave_width - 2.0) * crate::waveform::VIEWBOX_HEIGHT
            / crate::waveform::VIEWBOX_WIDTH
            * 64.0)
            .floor()
            / 64.0
            + 2.0; // scratch-gui components/sound-editor/sound-editor.css:68 (1px border top & bottom)
        let wave_outer = Rect::from_min_size(
            Pos2::new(content.left(), row1.bottom() + ROW_GAP + WAVEFORM_MARGIN_Y),
            Vec2::new(wave_width, wave_height),
        );
        let wave_inner = wave_outer.shrink(1.0); // scratch-gui components/sound-editor/sound-editor.css:68 (border: 1px)

        let effects_width = (content.width() - PLAY_OUTER_WIDTH).max(EFFECT_WIDTH);
        let effects_origin = Pos2::new(
            content.left() + PLAY_OUTER_WIDTH,
            wave_outer.bottom() + WAVEFORM_MARGIN_Y + ROW_GAP,
        );
        let mut effect_rects = [Rect::NOTHING; 10];
        let mut row_items: Vec<(usize, f32, f32)> = Vec::new();
        let mut row_w = 0.0f32;
        let mut cursor_y = 0.0f32;
        let flush_row =
            |items: &mut Vec<(usize, f32, f32)>, y: &mut f32, rects: &mut [Rect; 10]| {
                if items.is_empty() {
                    return;
                }
                let row_h = items
                    .iter()
                    .map(|&(_, _, h)| h)
                    .fold(EFFECT_HEIGHT_MIN, f32::max);
                let mut x = 0.0f32;
                for &(idx, w, _) in items.iter() {
                    let left = if rtl {
                        effects_origin.x + effects_width - x - w
                    } else {
                        effects_origin.x + x
                    };
                    rects[idx] = Rect::from_min_size(
                        Pos2::new(left, effects_origin.y + *y),
                        Vec2::new(w, row_h),
                    );
                    x += w;
                }
                *y += row_h;
                items.clear();
            };
        for (idx, &(w, h)) in effect_sizes.iter().enumerate() {
            if !row_items.is_empty() && row_w + w > effects_width + 0.01 {
                flush_row(&mut row_items, &mut cursor_y, &mut effect_rects);
                row_w = 0.0;
            }
            row_items.push((idx, w, h));
            row_w += w;
        }
        flush_row(&mut row_items, &mut cursor_y, &mut effect_rects);

        let effects_height = cursor_y.max(EFFECT_HEIGHT_MIN);
        let row3_height = effects_height.max(PLAY_BUTTON_SIZE);
        let row3 = Rect::from_min_size(
            Pos2::new(
                content.left(),
                wave_outer.bottom() + WAVEFORM_MARGIN_Y + ROW_GAP,
            ),
            Vec2::new(content.width(), row3_height),
        );
        let play_top = (row3.center().y - PLAY_BUTTON_SIZE / 2.0).round();
        let play = Rect::from_min_size(
            Pos2::new(row3.left(), play_top),
            Vec2::splat(PLAY_BUTTON_SIZE),
        );
        let effects = Rect::from_min_size(effects_origin, Vec2::new(effects_width, effects_height));
        let info = Rect::from_min_size(
            Pos2::new(content.left(), row3.bottom() + ROW_GAP), // scratch-gui components/sound-editor/sound-editor.css:255 (margin-top: calc(2 * $space))
            Vec2::new(content.width(), INFO_ROW_HEIGHT),
        );

        Self {
            editor,
            rtl,
            content,
            row1,
            name_input: reflect_rect(name_input),
            undo_group: reflect_rect(undo_group),
            divider_1_x: reflect_x(divider_1_x),
            tool_rects,
            divider_2_x: reflect_x(divider_2_x),
            delete: reflect_rect(delete),
            wave_outer,
            wave_inner,
            row3,
            play,
            effects,
            effect_rects,
            info,
        }
    }

    fn effect_rect(&self, index: usize) -> Rect {
        self.effect_rects[index]
    }

    fn text_anchor(&self, rect: Rect, start: bool) -> (Pos2, Align2) {
        if start != self.rtl {
            (rect.left_center(), Align2::LEFT_CENTER)
        } else {
            (rect.right_center(), Align2::RIGHT_CENTER)
        }
    }
}

/// The name input is `<input type="text">` with no `size` attribute, so Chromium sizes it from the
/// intrinsic width of `size=20` (HTMLInputElement's `kDefaultSize`): 20 average character widths plus
/// the input's own padding and border (`components/forms/input.css:5-17`). The average character width
/// comes from the primary font's OS/2 `xAvgCharWidth`, which differs per platform — Helvetica Neue on
/// macOS, Liberation Sans on the Linux CI runner — so measuring it with the browser keeps the input,
/// and everything after it, in the reference's column on both. scratch-gui
/// `components/sound-editor/sound-editor.css:55-57` (`.name-input { width: 100% }` of the intrinsic
/// size). `NAME_INPUT_WIDTH` is the macOS value used by native builds.
fn name_input_width() -> f32 {
    #[cfg(target_arch = "wasm32")]
    if let Some(width) = web::intrinsic_text_input_width() {
        return width;
    }
    NAME_INPUT_WIDTH
}

fn measure_icon_button(
    ctx: &egui::Context,
    title: &str,
    min_width: f32,
    icon_size: f32,
    min_height: f32,
) -> (f32, f32, text::TextLayout) {
    // sound-editor.css:169-202 sets vertical padding only, so the centered
    // title (icon-button.css:18-21) can use the entire cell width. The
    // tool cell's 4rem image also establishes its automatic minimum width.
    let label_layout = text::layout(ctx, title, FONT_TINY, text::Overflow::Wrap(min_width));
    // Flex items keep the fractional line box in their intrinsic height
    // (scratch-gui components/sound-editor/sound-editor.css:163-203).
    let cell_h = min_height
        .max(2.0 * ICON_BUTTON_PAD_Y + icon_size + ICON_BUTTON_LABEL_GAP + label_layout.size.y);
    (min_width, cell_h, label_layout)
}

struct SoundInfo {
    target_id: TargetId,
    index: usize,
    name: String,
    asset_id: String,
    sound_id: String,
    demo: bool,
}

/// エフェクトボタンの並び（sound-editor.jsx と同じ順）。
const EFFECTS: [(Effect, Icon, &str, &str); 10] = [
    (
        Effect::Faster,
        Icon::Faster,
        "gui.soundEditor.faster",
        "Faster",
    ),
    (
        Effect::Slower,
        Icon::Slower,
        "gui.soundEditor.slower",
        "Slower",
    ),
    (
        Effect::Louder,
        Icon::Louder,
        "gui.soundEditor.louder",
        "Louder",
    ),
    (
        Effect::Softer,
        Icon::Softer,
        "gui.soundEditor.softer",
        "Softer",
    ),
    (Effect::Mute, Icon::Mute, "gui.soundEditor.mute", "Mute"),
    (
        Effect::FadeIn,
        Icon::FadeIn,
        "gui.soundEditor.fadeIn",
        "Fade in",
    ),
    (
        Effect::FadeOut,
        Icon::FadeOut,
        "gui.soundEditor.fadeOut",
        "Fade out",
    ),
    (
        Effect::Reverse,
        Icon::Reverse,
        "gui.soundEditor.reverse",
        "Reverse",
    ),
    (Effect::Robot, Icon::Robot, "gui.soundEditor.robot", "Robot"),
    (Effect::Echo, Icon::Echo, "gui.soundEditor.echo", "Echo"),
];

pub struct Editor {
    icons: Icons,
    selected: usize,
    loaded: Option<LoadedSound>,
    copy_buffer: Option<AudioBuffer>,
    undo_stack: Vec<UndoItem>,
    redo_stack: Vec<UndoItem>,
    trim_start: Option<f64>,
    trim_end: Option<f64>,
    playhead: Option<f64>,
    player: Player,
    drag: Drag,
    name_buffer: String,
    name_input_active: bool,
    editing_target: Option<TargetId>,
    sound_count: usize,
    skip_auto_select_count: usize,
    asset_id: Option<String>,
    sound_id: Option<String>,
    pending_edits: VecDeque<(usize, u32)>,
    /// 直前に表示していた (target, sound index)。切り替えで undo 等をリセットする。
    last_key: Option<(TargetId, usize)>,
    requested: Option<(TargetId, usize)>,
    demo_enabled: bool,
    folders_enabled: bool,
    hide_labels: bool,
    name_input_id: Id,
    #[cfg(target_arch = "wasm32")]
    test_load_sound: bool,
    test_hover: Option<Effect>,
    last_waveform_uri: Option<std::sync::Arc<str>>,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            icons: Icons::default(),
            selected: 0,
            loaded: None,
            copy_buffer: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            trim_start: None,
            trim_end: None,
            playhead: None,
            player: Player::default(),
            drag: Drag::None,
            name_buffer: String::new(),
            name_input_active: false,
            editing_target: None,
            sound_count: 0,
            skip_auto_select_count: 0,
            asset_id: None,
            sound_id: None,
            pending_edits: VecDeque::new(),
            last_key: None,
            requested: None,
            demo_enabled: demo_enabled_by_env(),
            folders_enabled: false,
            hide_labels: false,
            name_input_id: Id::unique("rw_sound_name_input"),
            #[cfg(target_arch = "wasm32")]
            test_load_sound: false,
            test_hover: None,
            last_waveform_uri: None,
        }
    }
}

fn demo_enabled_by_env() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::var_os("RW_SOUND_DEMO").is_some_and(|v| !v.is_empty() && v != "0")
    }
    #[cfg(target_arch = "wasm32")]
    {
        false
    }
}

fn split_folder_name(name: &str) -> (Option<&str>, &str) {
    match name.find("//") {
        Some(idx) if idx > 0 => (Some(&name[..idx]), &name[idx + 2..]),
        _ => (None, name),
    }
}

impl Editor {
    /// Load the same sound as the upstream capture, using the normal VM asset path.
    #[cfg(target_arch = "wasm32")]
    pub fn test_state(&mut self, name: &str, state: &AppState, rt: &mut dyn Runtime) {
        self.selected = 0;
        self.last_key = None;
        self.reset_for_sound_change(false);
        self.copy_buffer = None;
        self.test_load_sound =
            matches!(name, "sounds" | "context-sound") || name.starts_with("sounds-hover-");
        self.test_hover = name
            .strip_prefix("sounds-hover-")
            .and_then(|suffix| match suffix {
                "louder" => Some(Effect::Louder),
                "softer" => Some(Effect::Softer),
                "fade-in" => Some(Effect::FadeIn),
                "fade-out" => Some(Effect::FadeOut),
                id => Effect::from_id(id),
            });
        if self.test_load_sound {
            let bytes = include_bytes!("../../../../tools/pixeldiff/fixtures/Pixel tone.wav");
            send_json(
                rt,
                "addSound",
                &serde_json::json!([
                    {"name": "Pixel tone", "dataFormat": "wav", "bytes": bytes.as_slice()},
                    state.editing_target,
                ]),
            );
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub fn test_ready(&self) -> bool {
        !self.test_load_sound || self.loaded.is_some()
    }

    /// The Sounds tab unmounts the editor and its preview when it is hidden.
    pub fn hide(&mut self) {
        if self.last_key.is_some() {
            self.last_key = None;
            self.selected = 0;
            self.copy_buffer = None;
            self.reset_for_sound_change(false);
        }
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_native_preview(
        &mut self,
        play: impl Fn(&[f32], u32) -> Option<Box<dyn FnOnce()>> + 'static,
    ) {
        self.player.set_native_preview(play);
    }

    pub fn set_folders_enabled(&mut self, enabled: bool) {
        self.folders_enabled = enabled;
    }

    pub fn set_hide_labels(&mut self, hide: bool) {
        self.hide_labels = hide;
    }

    /// Consumes a pending skip-auto-select flag set by Copy to New (which keeps the
    /// currently selected sound in TurboWarp, unlike Library/Surprise/Upload/Record).
    pub fn take_skip_auto_select(&mut self) -> bool {
        if self.skip_auto_select_count > 0 {
            self.skip_auto_select_count -= 1;
            true
        } else {
            false
        }
    }

    /// サウンド一覧から選択が変わったときに呼ぶ。undo/redo・選択範囲をリセットする。
    pub fn set_selected_index(&mut self, index: usize) {
        if index == self.selected {
            return;
        }
        self.selected = index;
        self.reset_for_sound_change(false);
        self.last_key = None;
    }

    /// 選択範囲を設定する（0..1）。`trimEnd > trimStart` に正規化する。
    /// 主にプレビュー・テスト用。UI 上ではマウス操作で設定される。
    pub fn set_trim(&mut self, start: f64, end: f64) {
        let start = start.clamp(0.0, 1.0);
        let end = end.clamp(0.0, 1.0);
        let (start, end) = if end < start {
            (end, start)
        } else {
            (start, end)
        };
        self.trim_start = Some(start);
        self.trim_end = Some(end);
        self.stop();
    }

    pub fn clear_trim(&mut self) {
        self.trim_start = None;
        self.trim_end = None;
        self.stop();
    }

    /// The current selection as `(trimStart, trimEnd)` fractions of the sound, or
    /// `(None, None)` when nothing is selected (`containers/sound-editor.jsx:53-55`).
    #[doc(hidden)]
    pub fn trim(&self) -> (Option<f64>, Option<f64>) {
        (self.trim_start, self.trim_end)
    }

    pub fn on_event(&mut self, ev: &Event) {
        match ev {
            Event::ProjectLoaded => {
                self.selected = 0;
                self.last_key = None;
                self.copy_buffer = None;
                self.skip_auto_select_count = 0;
                self.reset_for_sound_change(false);
            }
            Event::TargetsUpdate {
                targets,
                editing_target,
            } => {
                if &self.editing_target != editing_target {
                    self.selected = 0;
                    self.last_key = None;
                    self.skip_auto_select_count = 0;
                    self.reset_for_sound_change(false);
                    self.editing_target.clone_from(editing_target);
                }
                let Some(target) = targets
                    .iter()
                    .find(|target| Some(&target.id) == editing_target.as_ref())
                else {
                    return;
                };
                let count_changed = self.sound_count != target.sounds.len();
                self.sound_count = target.sounds.len();
                self.set_selected_index(self.selected.min(self.sound_count.saturating_sub(1)));
                let Some(sound) = target.sounds.get(self.selected) else {
                    self.last_key = None;
                    self.reset_for_sound_change(false);
                    return;
                };
                if !self
                    .last_key
                    .as_ref()
                    .is_some_and(|(id, index)| *id == target.id && *index == self.selected)
                {
                    return;
                }
                // scratch-gui containers/sound-editor.jsx:68-76 resets history on
                // soundId changes. The VM rewrites assetId on every audio edit.
                let sound_id = (!sound.sound_id.is_empty()).then_some(sound.sound_id.as_str());
                let id_changed = self.sound_id.as_deref() != sound_id;
                let legacy_asset_changed =
                    sound_id.is_none() && self.asset_id.as_ref() != Some(&sound.asset_id);
                let acknowledged = sound_id.is_none()
                    && !count_changed
                    && !id_changed
                    && self.pending_edits.front()
                        == Some(&(sound.sample_count as usize, sound.rate))
                    && self
                        .loaded
                        .as_ref()
                        .is_some_and(|loaded| loaded.name == sound.name);
                if acknowledged {
                    self.pending_edits.pop_front();
                } else if id_changed || legacy_asset_changed {
                    self.reset_for_sound_change(false);
                    self.last_key = None;
                }
                self.sound_id = sound_id.map(str::to_owned);
                self.asset_id = Some(sound.asset_id.clone());
                if let Some(loaded) = &mut self.loaded {
                    loaded.name.clone_from(&sound.name);
                }
            }
            Event::SoundData {
                target,
                index,
                name,
                samples,
                rate,
                channels,
                size,
            } => {
                let requested = self
                    .requested
                    .as_ref()
                    .is_some_and(|(id, requested_index)| id == target && requested_index == index);
                // The native preview sends its initial buffer before its first frame.
                let preview = cfg!(not(target_arch = "wasm32"))
                    && self.editing_target.is_none()
                    && self.last_key.is_none()
                    && *index == self.selected;
                if !requested && !preview {
                    return;
                }
                let buffer = AudioBuffer::new(samples.clone(), *rate);
                self.loaded = Some(LoadedSound::new(
                    target.clone(),
                    *index,
                    name.clone(),
                    buffer,
                    *channels,
                    *size,
                ));
                self.requested = None;
            }
            _ => {}
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        state: &AppState,
        rt: &mut dyn Runtime,
        theme: &Theme,
    ) {
        let editor_rect = ui.available_rect_before_wrap();

        if self.player.is_playing() {
            self.playhead = self.player.poll();
            if self.player.is_playing() {
                ui.ctx().request_repaint();
            }
        }

        let Some(sound) = self.resolve_sound(state) else {
            self.last_key = None;
            self.reset_for_sound_change(false);
            return;
        };
        if !state.audio_supported {
            let inner = editor_rect.shrink(EDITOR_PADDING);
            if inner.width() > 0.0 && inner.height() > 0.0 {
                let message = rw_i18n::t(
                    "tw.soundEditorNotSupported",
                    "Sound editor is not supported in this browser.",
                );
                let style = FONT_NOT_SUPPORTED;
                let layout = text::layout(
                    ui.ctx(),
                    &message,
                    style,
                    text::Overflow::Wrap(inner.width()),
                );
                let top = inner.center().y - layout.size.y / 2.0;
                let mut y = top;
                for line in &layout.lines {
                    let x = inner.center().x - line.width / 2.0;
                    text::paint_baseline(
                        ui.painter(),
                        Pos2::new(x, y + line.baseline),
                        &line.text,
                        style,
                        theme.text_primary,
                    );
                    y += line.height;
                }
            }
            return;
        }
        if sound.index != self.selected {
            self.selected = sound.index;
        }
        let key = (sound.target_id.clone(), sound.index);
        let display_name = if self.folders_enabled {
            split_folder_name(&sound.name).1
        } else {
            sound.name.as_str()
        };
        let id_changed =
            !sound.sound_id.is_empty() && self.sound_id.as_deref() != Some(sound.sound_id.as_str());
        if self.last_key.as_ref() != Some(&key) || id_changed {
            let keep_loaded = !id_changed
                && self
                    .loaded
                    .as_ref()
                    .is_some_and(|l| l.target == key.0 && l.index == key.1);
            self.reset_for_sound_change(keep_loaded);
            self.last_key = Some(key.clone());
            self.asset_id = Some(sound.asset_id.clone());
            self.sound_id = (!sound.sound_id.is_empty()).then(|| sound.sound_id.clone());
            self.name_buffer = display_name.to_owned();
        }

        if sound.demo {
            let needs_buffer = self
                .loaded
                .as_ref()
                .map(|l| l.target != key.0 || l.index != key.1)
                .unwrap_or(true);
            if needs_buffer {
                let buffer = crate::demo::buffer();
                let size = buffer.wav_byte_len();
                self.loaded = Some(LoadedSound::new(
                    key.0.clone(),
                    key.1,
                    sound.name.clone(),
                    buffer,
                    1,
                    size,
                ));
                self.requested = None;
            }
        }

        let loaded_matches = self
            .loaded
            .as_ref()
            .is_some_and(|l| l.target == key.0 && l.index == key.1);
        if !loaded_matches {
            if !sound.demo && self.requested.as_ref() != Some(&key) {
                send_json(rt, "getSoundBuffer", &serde_json::json!([key.1, key.0]));
                self.requested = Some(key.clone());
            }
            return;
        }

        if !self.name_input_active
            && !self.name_input_focused(ui)
            && self.name_buffer != display_name
        {
            self.name_buffer = display_name.to_owned();
        }

        let label = rw_i18n::t("gui.soundEditor.sound", "Sound");
        let label_width = text::measure(ui.ctx(), &label, FONT_TINY.bold()).x;
        let name_input_width = name_input_width();
        let tool_labels = [
            rw_i18n::t("gui.soundEditor.copy", "Copy"),
            rw_i18n::t("gui.soundEditor.paste", "Paste"),
            rw_i18n::t("gui.soundEditor.copyToNew", "Copy to New"),
            rw_i18n::t("gui.soundEditor.delete", "Delete"),
        ];
        let mut tool_sizes = [(TOOL_BUTTON_WIDTH, ROW_HEIGHT_MIN); 4];
        let mut tool_layouts = Vec::with_capacity(4);
        for (i, title) in tool_labels.iter().enumerate() {
            let (w, h, text_layout) = if self.hide_labels {
                (
                    32.0,
                    32.0,
                    text::layout(ui.ctx(), "", FONT_TINY, text::Overflow::Wrap(1.0)),
                )
            } else {
                measure_icon_button(
                    ui.ctx(),
                    title,
                    TOOL_BUTTON_WIDTH,
                    TOOL_ICON_SIZE,
                    ROW_HEIGHT_MIN,
                )
            };
            tool_sizes[i] = (w, h);
            tool_layouts.push(text_layout);
        }
        let mut effect_sizes = [(EFFECT_WIDTH, EFFECT_HEIGHT_MIN); 10];
        let mut effect_layouts = Vec::with_capacity(10);
        let mut effect_titles = Vec::with_capacity(10);
        for (i, (_, _, id, default)) in EFFECTS.iter().enumerate() {
            let title = rw_i18n::t(id, default);
            let (w, h, text_layout) = if self.hide_labels {
                (
                    28.0,
                    28.0,
                    text::layout(ui.ctx(), "", FONT_TINY, text::Overflow::Wrap(1.0)),
                )
            } else {
                measure_icon_button(
                    ui.ctx(),
                    &title,
                    EFFECT_WIDTH,
                    EFFECT_ICON_SIZE,
                    EFFECT_HEIGHT_MIN,
                )
            };
            effect_sizes[i] = (w, h);
            effect_layouts.push(text_layout);
            effect_titles.push(title);
        }
        let layout = Layout::new(
            editor_rect,
            label_width,
            tool_sizes,
            effect_sizes,
            rw_i18n::is_rtl(),
            name_input_width,
        );
        if layout.content.width() < 100.0 || layout.content.height() < 100.0 {
            return;
        }

        let alerts = self.alert_rects(&layout);
        self.handle_pointer(ui, &layout, &alerts);
        let mut actions: Vec<Action> = Vec::new();
        if let Some(action) = self.handle_keyboard(ui, state) {
            actions.push(action);
        }

        let painter = ui.painter().clone();
        // 1 行目: 名前 + undo/redo + ツール
        // The name label and info row inherit CanvasText via color-scheme.
        // scratch-gui components/forms/label.css:20-38, components/sound-editor/sound-editor.css:252-262,
        // lib/themes/global-styles.css:6-8, lib/themes/gui/{light,dark}.js:2
        let color = if theme.mode == rw_theme::Mode::Dark {
            Color32::WHITE
        } else {
            Color32::BLACK
        };
        let (anchor, align) = layout.text_anchor(layout.row1, true);
        paint_aligned_opaque(
            &painter,
            anchor,
            align,
            &label,
            FONT_TINY.bold(),
            color,
            theme.assets_background,
        );
        if let Some(action) = self.draw_name_input(ui, &layout, theme) {
            actions.push(action);
        }
        if let Some(action) = self.draw_undo_group(ui, &layout, theme) {
            actions.push(action);
        }
        if let Some(action) =
            self.draw_tool_group(ui, &layout, theme, &tool_layouts[..3], &tool_labels[..3])
        {
            actions.push(action);
        }
        if let Some(action) =
            self.draw_delete_button(ui, &layout, theme, &tool_layouts[3], &tool_labels[3])
        {
            actions.push(action);
        }
        paint_divider(&painter, layout.divider_1_x, layout.undo_group, theme);
        // The second divider is the border of the nested tool group, whose
        // stretch height is shared by all its buttons (sound-editor.css:25-46).
        paint_divider(&painter, layout.divider_2_x, layout.tool_rects[0], theme);

        // 2 行目: 波形と選択
        self.draw_waveform(ui, &layout, theme);

        // RTL reverses this flex row twice, so the play button stays at the left.
        paint_divider(&painter, layout.effects.left() - 0.5, layout.row3, theme);
        let playing = self.playhead.is_some() || self.player.is_playing();
        if self.draw_play_button(ui, &layout, theme, playing) {
            actions.push(if playing { Action::Stop } else { Action::Play });
        }
        if let Some(effect) = self.draw_effects(ui, &layout, theme, &effect_layouts, &effect_titles)
        {
            actions.push(Action::ApplyEffect(effect));
        }

        // 情報行 + 警告
        if let Some(loaded) = self.loaded.as_ref() {
            let duration = loaded.buffer.duration();
            let duration_text =
                format_duration(self.playhead, self.trim_start, self.trim_end, duration);
            let (anchor, align) = layout.text_anchor(layout.info, true);
            paint_aligned_opaque(
                &painter,
                anchor,
                align,
                &duration_text,
                FONT_BODY.bold(),
                color,
                theme.assets_background,
            );
            let channels = if loaded.channels == 1 {
                rw_i18n::t("tw.mono", "Mono")
            } else {
                rw_i18n::t("tw.stereo", "Stereo")
            };
            let advanced = format!("{} ({})", channels, format_sound_size(loaded.size));
            let (anchor, align) = layout.text_anchor(layout.info, false);
            paint_aligned_opaque(
                &painter,
                anchor,
                align,
                &advanced,
                FONT_BODY,
                color,
                theme.assets_background,
            );

            if loaded.size >= SOUND_BYTE_LIMIT
                && let Some(rect) = alerts.first()
            {
                let [r, g, b, a] = ALERT_TOO_LARGE_BG_RGBA;
                paint_alert(
                    &painter,
                    *rect,
                    Color32::from_rgba_unmultiplied(r, g, b, a),
                    ALERT_TOO_LARGE_BORDER,
                    &rw_i18n::t(
                        "tw.tooLarge",
                        "This sound may be too large to upload to Scratch.",
                    ),
                    layout.rtl,
                    color,
                );
            }
            if loaded.channels != 1
                && let Some(rect) = alerts.last()
            {
                let [r, g, b, a] = ALERT_STEREO_BG_RGBA;
                paint_alert(
                    &painter,
                    *rect,
                    Color32::from_rgba_unmultiplied(r, g, b, a),
                    ALERT_STEREO_BORDER,
                    &rw_i18n::t(
                        "tw.stereoAlert",
                        "Editing this stereo sound will irreversibly convert it to mono.",
                    ),
                    layout.rtl,
                    color,
                );
            }
        }

        for action in actions {
            self.apply_action(action, rt);
        }
    }

    fn alert_rects(&self, layout: &Layout) -> Vec<Rect> {
        let Some(loaded) = self.loaded.as_ref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut y = layout.info.bottom() + ROW_GAP; // scratch-gui components/sound-editor/sound-editor.css:265 (margin-top: calc(2 * $space))
        if loaded.size >= SOUND_BYTE_LIMIT {
            out.push(Rect::from_min_size(
                Pos2::new(layout.content.left(), y),
                Vec2::new(layout.content.width(), ALERT_HEIGHT),
            ));
            y += ALERT_HEIGHT + ROW_GAP; // scratch-gui components/sound-editor/sound-editor.css:282
        }
        if loaded.channels != 1 {
            out.push(Rect::from_min_size(
                Pos2::new(layout.content.left(), y),
                Vec2::new(layout.content.width(), ALERT_HEIGHT),
            ));
        }
        out
    }

    fn name_input_focused(&self, ui: &egui::Ui) -> bool {
        ui.memory(|m| m.has_focus(self.name_input_id))
    }

    fn resolve_sound(&self, state: &AppState) -> Option<SoundInfo> {
        if let Some(target) = state.editing()
            && !target.sounds.is_empty()
        {
            let index = self.selected.min(target.sounds.len() - 1);
            let sound = &target.sounds[index];
            return Some(SoundInfo {
                target_id: target.id.clone(),
                index,
                name: sound.name.clone(),
                asset_id: sound.asset_id.clone(),
                sound_id: sound.sound_id.clone(),
                demo: false,
            });
        }
        if self.demo_enabled {
            let demo = crate::demo::target();
            return Some(SoundInfo {
                target_id: demo.id,
                index: 0,
                name: demo.sounds[0].name.clone(),
                asset_id: String::new(),
                sound_id: String::new(),
                demo: true,
            });
        }
        None
    }

    fn reset_for_sound_change(&mut self, keep_loaded: bool) {
        self.player.stop();
        self.playhead = None;
        self.trim_start = None;
        self.trim_end = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        if !keep_loaded {
            self.loaded = None;
            self.asset_id = None;
            self.sound_id = None;
            self.pending_edits.clear();
        }
        self.name_input_active = false;
        self.requested = None;
        self.drag = Drag::None;
    }

    fn current_undo_item(&self) -> Option<UndoItem> {
        self.loaded.as_ref().map(|loaded| UndoItem {
            buffer: loaded.buffer.clone(),
            trim_start: self.trim_start,
            trim_end: self.trim_end,
        })
    }

    fn submit_new_samples(
        &mut self,
        samples: Vec<f32>,
        rate: u32,
        skip_undo: bool,
        rt: &mut dyn Runtime,
    ) -> bool {
        if samples.is_empty() || rate == 0 {
            return false;
        }
        let Some(loaded) = self.loaded.as_ref() else {
            return false;
        };
        let index = loaded.index;
        let target = loaded.target.clone();
        let buffer = AudioBuffer::new(samples, rate).downsample_if_needed();
        if buffer.samples.is_empty() || buffer.sample_rate == 0 {
            return false;
        }

        if !skip_undo {
            self.redo_stack.clear();
            if self.undo_stack.len() >= UNDO_STACK_SIZE {
                self.undo_stack.remove(0);
            }
            if let Some(item) = self.current_undo_item() {
                self.undo_stack.push(item);
            }
        }
        if let Some(loaded) = self.loaded.as_mut() {
            loaded.set_buffer(buffer);
            // 編集結果はモノラルで書き戻すので、ステレオ警告は消える。
            loaded.channels = 1;
        }
        self.player.stop();
        self.playhead = None;

        let Some(loaded) = self.loaded.as_ref() else {
            return false;
        };
        if self.sound_id.is_none() {
            self.pending_edits
                .push_back((loaded.buffer.samples.len(), loaded.buffer.sample_rate));
        }
        let pcm = Pcm {
            sample_rate: loaded.buffer.sample_rate,
            channels: [&loaded.buffer.samples],
        };
        send_json(rt, "updateSoundBuffer", &(index, pcm, &target));
        true
    }

    fn play(&mut self) {
        let Some(loaded) = self.loaded.as_ref() else {
            return;
        };
        // scratch-gui containers/sound-editor.jsx:141-148:
        //   this.audioBufferPlayer.play(this.state.trimStart || 0, this.state.trimEnd || 1, ...)
        // `||` means a zero-length selection starting at 0 still previews the whole
        // sound (trimEnd 0 is falsy), unlike every other zero-length selection.
        let start = self.trim_start.unwrap_or(0.0);
        let end = match self.trim_end {
            Some(end) if end != 0.0 => end,
            _ => 1.0,
        };
        self.player.play(&loaded.buffer, start, end);
        self.playhead = self.player.is_playing().then_some(start);
    }

    fn stop(&mut self) {
        self.player.stop();
        self.playhead = None;
    }

    fn apply_action(&mut self, action: Action, rt: &mut dyn Runtime) {
        match action {
            Action::Play => self.play(),
            Action::Stop => self.stop(),
            Action::Undo => self.undo(rt),
            Action::Redo => self.redo(rt),
            Action::Copy => self.copy(),
            Action::Cut => self.cut(rt),
            Action::Paste => self.paste(rt),
            Action::CopyToNew => self.copy_to_new(rt),
            Action::Delete => self.delete_selection(false, rt),
            Action::DeleteInverse => self.delete_selection(true, rt),
            Action::SelectAll => {
                self.trim_start = Some(0.0);
                self.trim_end = Some(1.0);
                self.stop();
            }
            Action::ClearSelection => {
                self.trim_start = None;
                self.trim_end = None;
                self.stop();
            }
            Action::ApplyEffect(effect) => self.apply_effect(effect, rt),
            Action::Rename => self.rename(rt),
        }
    }

    fn undo(&mut self, rt: &mut dyn Runtime) {
        let Some(item) = self.undo_stack.pop() else {
            return;
        };
        let current = self.current_undo_item();
        if !self.submit_new_samples(
            item.buffer.samples.clone(),
            item.buffer.sample_rate,
            true,
            rt,
        ) {
            self.undo_stack.push(item);
            return;
        }
        if let Some(current) = current {
            self.redo_stack.push(current);
        }
        self.trim_start = item.trim_start;
        self.trim_end = item.trim_end;
        self.play();
    }

    fn redo(&mut self, rt: &mut dyn Runtime) {
        let Some(item) = self.redo_stack.pop() else {
            return;
        };
        let current = self.current_undo_item();
        if !self.submit_new_samples(
            item.buffer.samples.clone(),
            item.buffer.sample_rate,
            true,
            rt,
        ) {
            self.redo_stack.push(item);
            return;
        }
        if let Some(current) = current {
            self.undo_stack.push(current);
        }
        self.trim_start = item.trim_start;
        self.trim_end = item.trim_end;
        self.play();
    }

    #[doc(hidden)]
    pub fn copy(&mut self) {
        let Some(loaded) = self.loaded.as_ref() else {
            return;
        };
        let len = loaded.buffer.samples.len();
        let start = slice_index(self.trim_start.unwrap_or(0.0), len);
        let end = slice_index(self.trim_end.unwrap_or(1.0), len);
        let samples = loaded.buffer.samples[start..end.max(start)].to_vec();
        self.copy_buffer = Some(AudioBuffer::new(samples, loaded.buffer.sample_rate));
    }

    fn cut(&mut self, rt: &mut dyn Runtime) {
        self.copy();
        if self.trim_start.is_some() {
            self.delete_selection(false, rt);
        }
    }

    fn copy_to_new(&mut self, rt: &mut dyn Runtime) {
        self.copy();
        let Some(copy) = self.copy_buffer.as_ref() else {
            return;
        };
        let Some(loaded) = self.loaded.as_ref() else {
            return;
        };
        if !copy.samples.is_empty() {
            let sound = NewSound {
                name: &loaded.name,
                sample_rate: copy.sample_rate,
                samples: &copy.samples,
            };
            self.skip_auto_select_count += 1;
            send_json(rt, "addSound", &(sound, &loaded.target));
        }
    }

    fn paste(&mut self, rt: &mut dyn Runtime) {
        let Some(copy) = self.copy_buffer.clone() else {
            return;
        };
        let Some(loaded) = self.loaded.as_ref() else {
            return;
        };
        let current_rate = loaded.buffer.sample_rate;
        let copy = if copy.sample_rate != current_rate {
            let resampled = copy.resample_to(current_rate);
            self.copy_buffer = Some(resampled.clone());
            resampled
        } else {
            copy
        };

        let samples = loaded.buffer.samples.clone();
        let len = samples.len();
        if self.trim_start.is_none() {
            let mut new_samples = samples;
            new_samples.extend_from_slice(&copy.samples);
            if self.submit_new_samples(new_samples, current_rate, false, rt) {
                self.play();
            }
        } else {
            let start_f = self.trim_start.unwrap_or(0.0) * len as f64;
            let end_f = self.trim_end.unwrap_or(1.0) * len as f64;
            let start = slice_index_f(start_f, len);
            let end = slice_index_f(end_f, len);
            let mut new_samples =
                Vec::with_capacity(start + copy.samples.len() + len.saturating_sub(end));
            new_samples.extend_from_slice(&samples[..start]);
            new_samples.extend_from_slice(&copy.samples);
            new_samples.extend_from_slice(&samples[end..]);

            let trim_start_seconds = start_f / current_rate as f64;
            let trim_end_seconds =
                trim_start_seconds + copy.samples.len() as f64 / copy.sample_rate as f64;
            let new_duration_seconds = new_samples.len() as f64 / copy.sample_rate as f64;
            let adjusted_start = if new_duration_seconds > 0.0 {
                trim_start_seconds / new_duration_seconds
            } else {
                0.0
            };
            let adjusted_end = if new_duration_seconds > 0.0 {
                trim_end_seconds / new_duration_seconds
            } else {
                0.0
            };
            if self.submit_new_samples(new_samples, current_rate, false, rt) {
                self.trim_start = Some(adjusted_start);
                self.trim_end = Some(adjusted_end);
                self.play();
            }
        }
    }

    fn delete_selection(&mut self, inverse: bool, rt: &mut dyn Runtime) {
        let Some(loaded) = self.loaded.as_ref() else {
            return;
        };
        let samples = loaded.buffer.samples.clone();
        let rate = loaded.buffer.sample_rate;
        let len = samples.len();
        let start = (self.trim_start.unwrap_or(0.0) * len as f64)
            .floor()
            .max(0.0) as usize;
        let end = (self.trim_end.unwrap_or(0.0) * len as f64).floor().max(0.0) as usize;
        let start = start.min(len);
        let end = end.clamp(start, len);

        let new_samples = if inverse {
            let clipped = &samples[start..end];
            if clipped.is_empty() {
                vec![0.0]
            } else {
                clipped.to_vec()
            }
        } else {
            let mut out = Vec::with_capacity(start + len - end);
            out.extend_from_slice(&samples[..start]);
            out.extend_from_slice(&samples[end..]);
            if out.is_empty() {
                out.push(0.0);
            }
            out
        };
        if self.submit_new_samples(new_samples, rate, false, rt) {
            self.trim_start = None;
            self.trim_end = None;
        }
    }

    /// Applies one sound-editor effect (`handleEffect`) to the current selection. Public only
    /// so the tear tests can drive it without synthesising button clicks.
    #[doc(hidden)]
    pub fn apply_effect(&mut self, effect: Effect, rt: &mut dyn Runtime) {
        let Some(loaded) = self.loaded.as_ref() else {
            return;
        };
        let trim_start = self.trim_start.unwrap_or(0.0);
        let trim_end = self.trim_end.unwrap_or(1.0);
        let Some(processed) = effects::apply(effect, &loaded.buffer, trim_start, trim_end) else {
            return;
        };
        let rate = processed.buffer.sample_rate;
        if self.submit_new_samples(processed.buffer.samples, rate, false, rt) {
            if self.trim_start.is_some() {
                self.trim_start = Some(processed.adjusted_trim_start);
                self.trim_end = Some(processed.adjusted_trim_end);
            }
            self.play();
        }
    }

    fn rename(&mut self, rt: &mut dyn Runtime) {
        let Some(loaded) = &self.loaded else { return };
        let next_name = if self.folders_enabled
            && split_folder_name(&self.name_buffer).0.is_none()
            && let Some(folder) = split_folder_name(&loaded.name).0
        {
            format!("{folder}//{}", self.name_buffer)
        } else {
            self.name_buffer.clone()
        };
        if next_name != loaded.name {
            send_json(
                rt,
                "renameSound",
                &serde_json::json!([loaded.index, next_name, loaded.target]),
            );
        }
    }

    fn handle_keyboard(&self, ui: &mut egui::Ui, state: &AppState) -> Option<Action> {
        if state.fullscreen
            || state.modals.blocks_input()
            || self.name_input_focused(ui)
            || self.name_input_active
            || ui.ctx().text_edit_focused()
        {
            return None;
        }
        use egui::{Key, Modifiers};
        let cmd = Modifiers::COMMAND;
        let cmd_shift = cmd | Modifiers::SHIFT;
        let playing = self.playhead.is_some() || self.player.is_playing();
        let has_redo = !self.redo_stack.is_empty();
        let has_undo = !self.undo_stack.is_empty();

        ui.input_mut(|input| {
            let take_event = |input: &mut egui::InputState, pred: fn(&egui::Event) -> bool| {
                if let Some(pos) = input.events.iter().position(pred) {
                    input.events.remove(pos);
                    true
                } else {
                    false
                }
            };
            if input.consume_key(cmd_shift, Key::Z) || input.consume_key(cmd, Key::Y) {
                has_redo.then_some(Action::Redo)
            } else if input.consume_key(cmd, Key::Z) {
                has_undo.then_some(Action::Undo)
            } else if take_event(input, |e| matches!(e, egui::Event::Copy))
                | input.consume_key(cmd, Key::C)
            {
                Some(Action::Copy)
            } else if take_event(input, |e| matches!(e, egui::Event::Cut))
                | input.consume_key(cmd, Key::X)
            {
                Some(Action::Cut)
            } else if take_event(input, |e| matches!(e, egui::Event::Paste(_)))
                | input.consume_key(cmd, Key::V)
            {
                Some(Action::Paste)
            } else if input.consume_key(cmd, Key::A) {
                Some(Action::SelectAll)
            } else if input.consume_key(Modifiers::SHIFT, Key::Delete)
                || input.consume_key(Modifiers::SHIFT, Key::Backspace)
            {
                Some(Action::DeleteInverse)
            } else if input.consume_key(Modifiers::NONE, Key::Delete)
                || input.consume_key(Modifiers::NONE, Key::Backspace)
            {
                Some(Action::Delete)
            } else if input.consume_key(Modifiers::NONE, Key::Space) {
                Some(if playing { Action::Stop } else { Action::Play })
            } else if input.consume_key(Modifiers::NONE, Key::Escape) {
                Some(Action::ClearSelection)
            } else {
                None
            }
        })
    }

    fn handle_pointer(&mut self, ui: &mut egui::Ui, layout: &Layout, alerts: &[Rect]) {
        let (pressed, released, down, pointer) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_released(),
                i.pointer.primary_down(),
                i.pointer.interact_pos(),
            )
        });
        let inner = layout.wave_inner;

        if pressed && let Some(pos) = pointer {
            if let Some(side) = self.handle_hit(inner, pos) {
                self.drag = Drag::Handle {
                    side,
                    initial_start: self.trim_start.unwrap_or(0.0),
                    initial_end: self.trim_end.unwrap_or(1.0),
                    press_x: pos.x,
                };
            } else if inner.contains(pos) {
                self.stop();
                let initial =
                    (f64::from(pos.x - inner.left()) / f64::from(inner.width())).clamp(0.0, 1.0);
                self.trim_start = Some(initial);
                self.trim_end = Some(initial);
                self.drag = Drag::NewSelection {
                    initial,
                    press_x: pos.x,
                    press_ms: now_ms(),
                };
            } else if is_container_click(layout, alerts, pos) {
                if self.trim_start.is_some() {
                    self.trim_start = None;
                    self.trim_end = None;
                }
                self.stop();
            }
        }

        if down && let Some(pos) = pointer {
            let width = f64::from(inner.width().max(1.0));
            match self.drag {
                Drag::NewSelection {
                    initial, press_x, ..
                } => {
                    let delta = f64::from(pos.x - press_x) / width;
                    let (start, end) = drag_new_selection(initial, delta);
                    self.trim_start = Some(start);
                    self.trim_end = Some(end);
                }
                Drag::Handle {
                    side,
                    initial_start,
                    initial_end,
                    press_x,
                } => {
                    let delta = f64::from(pos.x - press_x) / width;
                    let (start, end) = match side {
                        Side::Start => drag_start_handle(initial_start, initial_end, delta),
                        Side::End => drag_end_handle(initial_start, initial_end, delta),
                    };
                    self.trim_start = Some(start);
                    self.trim_end = Some(end);
                }
                Drag::None => {}
            }
        }

        if released {
            if let Drag::NewSelection { press_ms, .. } = self.drag {
                let too_fast = (now_ms() - press_ms) < MIN_SELECTION_DURATION_MS;
                let too_short = (self.trim_end.unwrap_or(0.0) - self.trim_start.unwrap_or(0.0))
                    < MIN_SELECTION_LENGTH;
                if too_fast && too_short {
                    self.trim_start = None;
                    self.trim_end = None;
                }
                self.stop();
            } else if let Drag::Handle { .. } = self.drag {
                self.stop();
            }
            self.drag = Drag::None;
        }

        if let Some(pos) = pointer
            && (inner.contains(pos) || self.handle_hit(inner, pos).is_some())
        {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
    }

    fn handle_hit(&self, inner: Rect, pos: Pos2) -> Option<Side> {
        let (Some(start), Some(end)) = (self.trim_start, self.trim_end) else {
            return None;
        };
        let x0 = inner.left() + (start * f64::from(inner.width())) as f32;
        let x1 = inner.left() + (end * f64::from(inner.width())) as f32;
        let top = inner.top() + TOP_HANDLE_OFFSET_Y;
        let bottom = inner.bottom() + BOTTOM_HANDLE_OFFSET_Y;
        let left_line = Rect::from_min_max(
            Pos2::new(x0 - 1.0, inner.top()),
            Pos2::new(x0 + 1.0, inner.bottom()),
        );
        let right_line = Rect::from_min_max(
            Pos2::new(x1 - 1.0, inner.top()),
            Pos2::new(x1 + 1.0, inner.bottom()),
        );
        let left_top = Rect::from_min_size(
            Pos2::new(x0 + LEFT_HANDLE_OFFSET_X, top),
            Vec2::splat(HANDLE_SIZE),
        );
        let left_bottom = Rect::from_min_size(
            Pos2::new(x0 + LEFT_HANDLE_OFFSET_X, bottom),
            Vec2::splat(HANDLE_SIZE),
        );
        let right_top = Rect::from_min_size(
            Pos2::new(x1 + RIGHT_HANDLE_OFFSET_X, top),
            Vec2::splat(HANDLE_SIZE),
        );
        let right_bottom = Rect::from_min_size(
            Pos2::new(x1 + RIGHT_HANDLE_OFFSET_X, bottom),
            Vec2::splat(HANDLE_SIZE),
        );
        if left_line.contains(pos) || left_top.contains(pos) || left_bottom.contains(pos) {
            Some(Side::Start)
        } else if right_line.contains(pos) || right_top.contains(pos) || right_bottom.contains(pos)
        {
            Some(Side::End)
        } else {
            None
        }
    }

    fn draw_name_input(
        &mut self,
        ui: &mut egui::Ui,
        layout: &Layout,
        theme: &Theme,
    ) -> Option<Action> {
        let mut input_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(layout.name_input)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        input_ui.spacing_mut().item_spacing = Vec2::ZERO;
        let response = input_ui.add(
            TextInput::singleline(&mut self.name_buffer, theme)
                .width(layout.name_input.width())
                .right_aligned(layout.rtl)
                .id(self.name_input_id),
        );
        let focused = response.has_focus();
        let escaped = (self.name_input_active || response.lost_focus())
            && ui.ctx().input(|i| i.key_pressed(egui::Key::Escape));
        if escaped {
            if let Some(loaded) = &self.loaded {
                let display = if self.folders_enabled {
                    split_folder_name(&loaded.name).1
                } else {
                    loaded.name.as_str()
                };
                self.name_buffer = display.to_owned();
            }
            self.name_input_active = false;
            return None;
        }
        let submit = self.name_input_active && !focused || response.lost_focus();
        self.name_input_active = focused;
        submit.then_some(Action::Rename)
    }

    fn draw_undo_group(
        &mut self,
        ui: &mut egui::Ui,
        layout: &Layout,
        theme: &Theme,
    ) -> Option<Action> {
        let rect = layout.undo_group;
        let split = if layout.rtl {
            rect.right() - UNDO_FIRST_WIDTH
        } else {
            rect.left() + UNDO_FIRST_WIDTH
        };
        let left = Rect::from_min_max(rect.min, Pos2::new(split, rect.bottom()));
        let right = Rect::from_min_max(Pos2::new(split, rect.top()), rect.max);
        let (first, second) = if layout.rtl {
            (right, left)
        } else {
            (left, right)
        };
        let can_undo = !self.undo_stack.is_empty();
        let can_redo = !self.redo_stack.is_empty();
        let mut r1 = ui.interact(
            first,
            Id::unique("rw_sound_undo"),
            if can_undo {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let mut r2 = ui.interact(
            second,
            Id::unique("rw_sound_redo"),
            if can_redo {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if can_undo {
            r1 = r1
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(rw_i18n::t("gui.soundEditor.undo", "Undo"));
        }
        if can_redo {
            r2 = r2
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(rw_i18n::t("gui.soundEditor.redo", "Redo"));
        }

        let painter = ui.painter().clone();
        let left_corner = CornerRadius {
            nw: BUTTON_RADIUS,
            ne: 0,
            sw: BUTTON_RADIUS,
            se: 0,
        };
        let right_corner = CornerRadius {
            nw: 0,
            ne: BUTTON_RADIUS,
            sw: 0,
            se: BUTTON_RADIUS,
        };
        let (first_corner, second_corner) = if layout.rtl {
            (right_corner, left_corner)
        } else {
            (left_corner, right_corner)
        };
        painter.rect(
            rect,
            CornerRadius::same(BUTTON_RADIUS),
            theme.ui_white,
            Stroke::NONE,
            StrokeKind::Inside,
        );
        if can_undo && r1.is_pointer_button_down_on() {
            painter.rect(
                first,
                first_corner,
                theme.looks_transparent,
                Stroke::NONE,
                StrokeKind::Inside,
            );
        }
        if can_redo && r2.is_pointer_button_down_on() {
            painter.rect(
                second,
                second_corner,
                theme.looks_transparent,
                Stroke::NONE,
                StrokeKind::Inside,
            );
        }
        painter.rect(
            rect,
            CornerRadius::same(BUTTON_RADIUS),
            Color32::TRANSPARENT,
            Stroke::new(1.0, theme.ui_black_transparent), // scratch-gui components/sound-editor/sound-editor.css:83
            StrokeKind::Inside,
        );
        painter.line_segment(
            [
                Pos2::new(
                    split + if layout.rtl { -0.5 } else { 0.5 },
                    rect.top() + 1.0,
                ),
                Pos2::new(
                    split + if layout.rtl { -0.5 } else { 0.5 },
                    rect.bottom() - 1.0,
                ),
            ],
            Stroke::new(1.0, theme.ui_black_transparent),
        );
        // scratch-gui components/sound-editor/sound-editor.css:78-79,106-111 (min-width: 1.25rem = 20px; max-height = 32 - 2*1 - 2*0.35rem = 18.8px)
        let size = Vec2::new(20.0, 18.8125);
        let offset = if layout.rtl { -0.5 } else { 0.5 };
        for (icon, rect, enabled) in [
            (Icon::Undo, first, can_undo),
            (Icon::Redo, second, can_redo),
        ] {
            let x = rect.center().x + if icon == Icon::Undo { offset } else { 0.0 };
            self.icons.paint(
                ui,
                icon,
                Rect::from_center_size(Pos2::new(x, rect.center().y), size),
                theme.looks_secondary,
                if enabled { 1.0 } else { UNDO_DISABLED_OPACITY },
                layout.rtl && icon_flips_in_rtl(icon),
                false,
            );
        }

        if r1.clicked() {
            Some(Action::Undo)
        } else if r2.clicked() {
            Some(Action::Redo)
        } else {
            None
        }
    }

    fn draw_tool_group(
        &mut self,
        ui: &mut egui::Ui,
        layout: &Layout,
        theme: &Theme,
        label_layouts: &[text::TextLayout],
        titles: &[String],
    ) -> Option<Action> {
        let buttons = [
            (Icon::Copy, true, Action::Copy),
            (Icon::Paste, self.copy_buffer.is_some(), Action::Paste),
            (Icon::CopyToNew, true, Action::CopyToNew),
        ];
        let mut action = None;
        for (i, (icon, enabled, act)) in buttons.into_iter().enumerate() {
            let rect = layout.tool_rects[i];
            if draw_icon_button(
                &mut self.icons,
                ui,
                rect,
                icon,
                &label_layouts[i],
                self.hide_labels.then_some(titles[i].as_str()),
                enabled,
                layout.rtl && icon_flips_in_rtl(icon),
                false,
                Id::unique(("rw_sound_tool", i)),
                theme,
                TOOL_ICON_SIZE,
            ) {
                action = action.or(Some(act));
            }
        }
        action
    }

    fn draw_delete_button(
        &mut self,
        ui: &mut egui::Ui,
        layout: &Layout,
        theme: &Theme,
        label_layout: &text::TextLayout,
        title: &str,
    ) -> Option<Action> {
        let enabled = self.trim_start.is_some();
        if draw_icon_button(
            &mut self.icons,
            ui,
            layout.delete,
            Icon::Delete,
            label_layout,
            self.hide_labels.then_some(title),
            enabled,
            false,
            false,
            Id::unique("rw_sound_delete"),
            theme,
            TOOL_ICON_SIZE,
        ) {
            Some(Action::Delete)
        } else {
            None
        }
    }

    fn draw_play_button(
        &mut self,
        ui: &mut egui::Ui,
        layout: &Layout,
        theme: &Theme,
        playing: bool,
    ) -> bool {
        let rect = layout.play;
        let response = ui.interact(rect, Id::unique("rw_sound_play"), Sense::click());
        let title = if playing {
            rw_i18n::t("gui.soundEditor.stop", "Stop")
        } else {
            rw_i18n::t("gui.soundEditor.play", "Play")
        };
        let response = response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(title);
        let painter = ui.painter().clone();
        painter.circle_filled(rect.center(), PLAY_BUTTON_SIZE / 2.0, theme.looks_secondary);
        let icon = if playing { Icon::Stop } else { Icon::Play };
        let icon_rect = if playing {
            // scratch-gui components/sound-editor/icon--stop.svg:2 (52x52 square)
            Rect::from_center_size(rect.center(), Vec2::splat(PLAY_ICON_HEIGHT))
        } else {
            Rect::from_center_size(rect.center(), Vec2::new(PLAY_ICON_WIDTH, PLAY_ICON_HEIGHT))
        };
        self.icons.paint(
            ui,
            icon,
            icon_rect,
            theme.looks_secondary,
            1.0,
            false,
            false,
        );
        response.clicked()
    }

    fn draw_effects(
        &mut self,
        ui: &mut egui::Ui,
        layout: &Layout,
        theme: &Theme,
        label_layouts: &[text::TextLayout],
        titles: &[String],
    ) -> Option<Effect> {
        let loud = self.too_loud();
        let mut action = None;
        for (i, (effect, icon, _, _)) in EFFECTS.iter().enumerate() {
            let enabled = !(*effect == Effect::Louder && loud);
            let rect = layout.effect_rect(i);
            if draw_icon_button(
                &mut self.icons,
                ui,
                rect,
                *icon,
                &label_layouts[i],
                self.hide_labels.then_some(titles[i].as_str()),
                enabled,
                layout.rtl && icon_flips_in_rtl(*icon),
                self.test_hover == Some(*effect),
                Id::unique(("rw_sound_effect", i)),
                theme,
                EFFECT_ICON_SIZE,
            ) {
                action = action.or(Some(*effect));
            }
        }
        action
    }

    fn too_loud(&self) -> bool {
        let Some(loaded) = self.loaded.as_ref() else {
            return false;
        };
        too_loud(&loaded.levels, self.trim_start, self.trim_end)
    }

    fn draw_waveform(&mut self, ui: &mut egui::Ui, layout: &Layout, theme: &Theme) {
        let painter = ui.painter().clone();
        // CSS paints the waveform background under its translucent border.
        // scratch-gui components/sound-editor/sound-editor.css:67-69
        let wave_bg = blend_over(
            theme.assets_background,
            WAVEFORM_BG_TINT,
            WAVEFORM_BG_OPACITY,
        );
        let [r, g, b, a] = theme.ui_black_transparent.to_srgba_unmultiplied();
        let wave_border = blend_over_floor(
            wave_bg,
            Color32::from_rgb(r, g, b),
            (f32::from(a) / 255.0).max(WAVEFORM_BG_OPACITY),
        );
        painter.rect(
            layout.wave_outer,
            CornerRadius::same(WAVEFORM_RADIUS),
            wave_bg,
            Stroke::new(1.0, wave_border),
            StrokeKind::Inside,
        );
        if let Some(loaded) = self.loaded.as_ref() {
            let painted_uri = loaded.waveform.paint_cached(ui, layout.wave_inner);
            if !match (&painted_uri, &self.last_waveform_uri) {
                (Some(painted), Some(last)) => std::sync::Arc::ptr_eq(painted, last),
                (None, None) => true,
                _ => false,
            } {
                if let Some(previous) = self.last_waveform_uri.take() {
                    ui.ctx().forget_image(&previous);
                }
                self.last_waveform_uri = painted_uri;
            }
        }

        if let (Some(start), Some(end)) = (self.trim_start, self.trim_end) {
            let inner = layout.wave_inner;
            let x0 = inner.left() + (start * f64::from(inner.width())) as f32;
            let x1 = inner.left() + (end * f64::from(inner.width())) as f32;
            let selection = Color32::from_rgba_unmultiplied(
                theme.looks_secondary.r(),
                theme.looks_secondary.g(),
                theme.looks_secondary.b(),
                SELECTION_ALPHA,
            );
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x0, inner.top()), Pos2::new(x1, inner.bottom())),
                0.0,
                selection,
            );
            // scratch-gui components/audio-trimmer/audio-trimmer.css:61,67 (.trim-line width: 0; border: 1px solid $looks-secondary -> 2px total)
            painter.rect_filled(
                Rect::from_min_max(
                    Pos2::new(x0 - 1.0, inner.top()),
                    Pos2::new(x0 + 1.0, inner.bottom()),
                ),
                0.0,
                theme.looks_secondary,
            );
            painter.rect_filled(
                Rect::from_min_max(
                    Pos2::new(x1 - 1.0, inner.top()),
                    Pos2::new(x1 + 1.0, inner.bottom()),
                ),
                0.0,
                theme.looks_secondary,
            );

            // SelectionHandle: 上は scaleY(-1)、右側は親の scaleX(-1) も受ける。
            let top_y = inner.top() + TOP_HANDLE_OFFSET_Y;
            let bottom_y = inner.bottom() + BOTTOM_HANDLE_OFFSET_Y;
            let accent = theme.looks_secondary;
            self.icons.paint(
                ui,
                Icon::Handle,
                Rect::from_min_size(
                    Pos2::new(x0 + LEFT_HANDLE_OFFSET_X, top_y),
                    Vec2::splat(HANDLE_SIZE),
                ),
                accent,
                1.0,
                false,
                true,
            );
            self.icons.paint(
                ui,
                Icon::Handle,
                Rect::from_min_size(
                    Pos2::new(x0 + LEFT_HANDLE_OFFSET_X, bottom_y),
                    Vec2::splat(HANDLE_SIZE),
                ),
                accent,
                1.0,
                false,
                false,
            );
            self.icons.paint(
                ui,
                Icon::Handle,
                Rect::from_min_size(
                    Pos2::new(x1 + RIGHT_HANDLE_OFFSET_X, top_y),
                    Vec2::splat(HANDLE_SIZE),
                ),
                accent,
                1.0,
                true,
                true,
            );
            self.icons.paint(
                ui,
                Icon::Handle,
                Rect::from_min_size(
                    Pos2::new(x1 + RIGHT_HANDLE_OFFSET_X, bottom_y),
                    Vec2::splat(HANDLE_SIZE),
                ),
                accent,
                1.0,
                true,
                false,
            );
        }

        if let Some(playhead) = self.playhead {
            let inner = layout.wave_inner;
            let x = inner.left() + (playhead.clamp(0.0, 1.0) * f64::from(inner.width())) as f32;
            // scratch-gui components/audio-trimmer/audio-trimmer.css:86 (border-left: 1px solid $looks-secondary)
            painter.rect_filled(
                Rect::from_min_max(
                    Pos2::new(x, inner.top()),
                    Pos2::new(x + 1.0, inner.bottom()),
                ),
                0.0,
                theme.looks_secondary,
            );
        }
    }
}

fn blend_over(background: Color32, foreground: Color32, opacity: f32) -> Color32 {
    let blend = |a, b| (f32::from(a) * (1.0 - opacity) + f32::from(b) * opacity).round() as u8;
    Color32::from_rgb(
        blend(background.r(), foreground.r()),
        blend(background.g(), foreground.g()),
        blend(background.b(), foreground.b()),
    )
}

fn blend_over_floor(background: Color32, foreground: Color32, opacity: f32) -> Color32 {
    let blend = |a, b| (f32::from(a) * (1.0 - opacity) + f32::from(b) * opacity).floor() as u8;
    Color32::from_rgb(
        blend(background.r(), foreground.r()),
        blend(background.g(), foreground.g()),
        blend(background.b(), foreground.b()),
    )
}

/// Paint a run at the top left of its CSS line box through the browser's LCD (subpixel)
/// rasterizer when the run sits on an opaque panel.
///
/// Blink only enables subpixel coverage for text drawn onto an opaque surface; the plain
/// grayscale painter used for canvas shapes loses the coloured fringes the reference has
/// on every sound-editor label (`$assets-background` under
/// `components/sound-editor/sound-editor.css:56-60,150-186,252-262`).
fn paint_text_opaque(
    painter: &egui::Painter,
    position: Pos2,
    value: &str,
    style: TextStyle,
    color: Color32,
    background: Color32,
) {
    let layout = text::layout(painter.ctx(), value, style, text::Overflow::Visible);
    paint_layout_opaque(painter, position, &layout, color, background);
}

/// Same as [`paint_text_opaque`] for an already laid out run.
fn paint_layout_opaque(
    painter: &egui::Painter,
    position: Pos2,
    layout: &text::TextLayout,
    color: Color32,
    background: Color32,
) {
    #[cfg(target_arch = "wasm32")]
    if text::paint_opaque(
        painter.ctx(),
        painter,
        Rect::from_min_size(position, layout.size),
        layout,
        color,
        background,
    )
    .is_some()
    {
        return;
    }
    layout.paint(painter, position, color);
}

/// [`paint_text_opaque`] with the `rw_theme::text::paint_aligned` positioning rules.
fn paint_aligned_opaque(
    painter: &egui::Painter,
    anchor: Pos2,
    align: Align2,
    value: &str,
    style: TextStyle,
    color: Color32,
    background: Color32,
) {
    let layout = text::layout(painter.ctx(), value, style, text::Overflow::Visible);
    let mut position = align.anchor_size(anchor, layout.size).min;
    if align.y() == egui::Align::Center {
        // Keep the flexbox centering rounding of `text::paint_aligned`.
        position.y = position.y.round();
    }
    paint_layout_opaque(painter, position, &layout, color, background);
}

fn paint_divider(painter: &egui::Painter, x: f32, row: Rect, theme: &Theme) {
    let top = row.top().round();
    let bottom = row.bottom().round();
    // `border-right: 1px dashed $ui-black-transparent` on `.input-group`
    // (scratch-gui components/sound-editor/sound-editor.css:38-46).
    //
    // Chromium does not paint a hand-placed ink/gap rhythm: it strokes the side with a Skia
    // dash path effect. `blink::StyledStrokeData::DashEffectFromStrokeStyle`
    // (third_party/blink/renderer/platform/graphics/styled_stroke_data.cc:64-74,81-113) sizes the
    // dash to `DashLengthRatio` x thickness (3x below 3px) and the gap to `DashGapRatio` x
    // thickness (2x below 3px), then `SelectBestDashGap` (:40-58) picks the dash count whose
    // stretched gap deviates least from the ideal so the side starts and ends on a dash. Skia
    // then antialiases each dash end, so a dash that begins or ends inside a device row only
    // covers the fraction it occupies there.
    //
    // Measured on `tools/pixeldiff/reference/sounds/reference.png`: the 32px divider after the
    // undo group runs the 0.16/0.84 ... 0.34/0.66 ... 0.5/0.5 sequence of a 3px dash with a
    // 1.83333px gap, which matches this model to 0.009 of a pixel. A uniform 4px/1px pattern
    // (what this used to draw) leaves ~20 whole rows per divider wrong.
    let x = x.round();
    let height = bottom - top;
    if height <= 0.0 {
        return;
    }
    let Some((count, dash, gap)) = dashes(1.0, height) else {
        // `DashEffectFromStrokeStyle` returns `nullopt` when the side is too short for two dashes
        // and `SetupPaintDashPathEffect` then leaves `kPathEffect` unset
        // (styled_stroke_data.cc:93-96,169-180), so Chromium paints a *solid* 1px line.
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(x, top), Vec2::new(1.0, height)),
            0.0,
            theme.ui_black_transparent,
        );
        return;
    };
    let mut mesh = egui::Mesh::default();
    let mut quad = |lo: f32, hi: f32, coverage: f32| {
        if hi <= lo || coverage <= 0.0 {
            return;
        }
        // `Color32` is premultiplied, so scaling all four channels keeps the colour valid and
        // gives the partial coverage Skia paints at a dash end.
        let color = theme
            .ui_black_transparent
            .gamma_multiply(coverage.clamp(0.0, 1.0));
        let min = Pos2::new(x, top + lo);
        let max = Pos2::new(x + 1.0, top + hi);
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(min, color);
        mesh.colored_vertex(Pos2::new(max.x, min.y), color);
        mesh.colored_vertex(max, color);
        mesh.colored_vertex(Pos2::new(min.x, max.y), color);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    };
    let step = dash + gap;
    for i in 0..count {
        let from_dash = i as f32 * step;
        let to_dash = (from_dash + dash).min(height);
        if to_dash <= from_dash {
            continue;
        }
        // Partial coverage in the rows the dash starts/ends inside, full coverage between.
        let first = from_dash.ceil();
        let last = to_dash.floor();
        quad(from_dash, first.min(to_dash), first - from_dash);
        quad(first.max(from_dash), last.max(from_dash), 1.0);
        quad(last.max(from_dash), to_dash, to_dash - last);
    }
    if !mesh.vertices.is_empty() {
        painter.add(mesh);
    }
}

/// `SelectBestDashGap` (styled_stroke_data.cc:40-58) for an open path: the dash count and the
/// stretched gap, choosing between `floor((length + gap) / (dash + gap))` dashes and one more so
/// the side both starts and ends with a dash.
fn dashes(thickness: f32, length: f32) -> Option<(usize, f32, f32)> {
    // styled_stroke_data.cc:64-74
    let (dash_ratio, gap_ratio) = if thickness >= 3.0 {
        (2.0, 1.0)
    } else {
        (3.0, 2.0)
    };
    let dash = thickness * dash_ratio;
    let gap = thickness * gap_ratio;
    if length <= dash * 2.0 {
        // styled_stroke_data.cc:93-96 (no room for two dashes)
        return None;
    }
    let two_dashes_with_gap = 2.0 * dash + gap;
    if length <= two_dashes_with_gap {
        // styled_stroke_data.cc:101-107 (two proportionally scaled dashes)
        let multiplier = length / two_dashes_with_gap;
        return Some((2, dash * multiplier, gap * multiplier));
    }
    let available = length + gap;
    let min_dashes = (available / (dash + gap)).floor();
    let min_gap = (length - min_dashes * dash) / (min_dashes - 1.0);
    let max_gap = (length - (min_dashes + 1.0) * dash) / min_dashes;
    if max_gap <= 0.0 || (min_gap - gap).abs() < (max_gap - gap).abs() {
        Some((min_dashes as usize, dash, min_gap))
    } else {
        Some((min_dashes as usize + 1, dash, max_gap))
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_icon_button(
    icons: &mut Icons,
    ui: &egui::Ui,
    rect: Rect,
    icon: Icon,
    label_layout: &text::TextLayout,
    compact_tooltip: Option<&str>,
    enabled: bool,
    flip: bool,
    test_hover: bool,
    id: Id,
    theme: &Theme,
    icon_size: f32,
) -> bool {
    let mut response = ui.interact(
        rect,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if let Some(tooltip) = compact_tooltip {
        response = response.on_hover_text(tooltip);
    }
    if enabled && (response.hovered() || test_hover) {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    let pressed = enabled && response.is_pointer_button_down_on();
    if pressed {
        painter.rect_filled(rect, ICON_BUTTON_RADIUS, theme.looks_light_transparent);
    }
    let opacity = if enabled {
        1.0
    } else {
        ICON_BUTTON_DISABLED_OPACITY
    };
    let center = if compact_tooltip.is_some() {
        rect.center()
    } else {
        Pos2::new(
            rect.center().x,
            rect.top() + ICON_BUTTON_PAD_Y + icon_size / 2.0,
        )
    };
    icons.paint(
        ui,
        icon,
        Rect::from_center_size(center, Vec2::splat(icon_size)),
        theme.looks_secondary,
        opacity,
        flip,
        false,
    );
    if compact_tooltip.is_none() {
        let color = theme.text_primary.gamma_multiply(opacity);
        let mut top = rect.top() + ICON_BUTTON_PAD_Y + icon_size + ICON_BUTTON_LABEL_GAP;
        for line in &label_layout.lines {
            let x = rect.center().x - line.width / 2.0;
            if pressed {
                // `$looks-light-transparent` sits under the active label, so Blink drops
                // back to grayscale coverage (`components/icon-button/icon-button.css:28-30`).
                text::paint_baseline(
                    painter,
                    Pos2::new(x, top + line.baseline),
                    &line.text,
                    FONT_TINY,
                    color,
                );
            } else {
                // The label sits on the opaque editor panel, so Blink rasterizes it with
                // subpixel coverage (`components/sound-editor/sound-editor.css:150-186`).
                paint_text_opaque(
                    painter,
                    Pos2::new(x, top),
                    &line.text,
                    FONT_TINY,
                    color,
                    theme.assets_background,
                );
            }
            top += line.height;
        }
    }
    enabled && response.clicked()
}

fn paint_alert(
    painter: &egui::Painter,
    rect: Rect,
    fill: Color32,
    border: Color32,
    message: &str,
    rtl: bool,
    color: Color32,
) {
    painter.rect(
        rect,
        CornerRadius::same(ALERT_RADIUS),
        fill,
        Stroke::new(ALERT_BORDER, border),
        StrokeKind::Inside,
    );
    let inner = rect.shrink(ALERT_PADDING + ALERT_BORDER);
    let (anchor, align) = if rtl {
        (inner.right_center(), Align2::RIGHT_CENTER)
    } else {
        (inner.left_center(), Align2::LEFT_CENTER)
    };
    text::paint_aligned(painter, anchor, align, message, FONT_BODY, color);
}

fn is_container_click(layout: &Layout, alerts: &[Rect], pos: Pos2) -> bool {
    if !layout.editor.contains(pos) {
        return false;
    }
    let wave_row = Rect::from_min_max(
        Pos2::new(
            layout.content.left(),
            layout.wave_outer.top() - WAVEFORM_MARGIN_Y,
        ),
        Pos2::new(
            layout.content.right(),
            layout.wave_outer.bottom() + WAVEFORM_MARGIN_Y,
        ),
    );
    let mut children = vec![layout.row1, wave_row, layout.row3, layout.info];
    children.extend_from_slice(alerts);
    !children.iter().any(|r| r.contains(pos))
}

fn drag_new_selection(initial: f64, delta: f64) -> (f64, f64) {
    let new_trim = (initial + delta).clamp(0.0, 1.0);
    if new_trim < initial {
        (new_trim, initial)
    } else {
        (initial, new_trim)
    }
}

fn drag_start_handle(initial_start: f64, initial_end: f64, delta: f64) -> (f64, f64) {
    let new_trim = (initial_start + delta).clamp(0.0, 1.0);
    if new_trim > initial_end {
        (initial_end, new_trim)
    } else {
        (new_trim, initial_end)
    }
}

fn drag_end_handle(initial_start: f64, initial_end: f64, delta: f64) -> (f64, f64) {
    let new_trim = (initial_end + delta).clamp(0.0, 1.0);
    if new_trim < initial_start {
        (new_trim, initial_start)
    } else {
        (initial_start, new_trim)
    }
}

/// `formatTime`。
fn format_time(seconds: f64) -> String {
    let minutes = (seconds / 60.0).floor();
    let seconds = seconds % 60.0;
    format!("{:02}:{:05.2}", minutes as i64, seconds)
}

/// `formatDuration`。Canvas2D の `ctx.direction = "rtl"` が UBA 規則で自動的に視覚順序を反転するため、
/// 論理文字列は常に `<current> / <total>`（`scratch-gui/src/components/sound-editor/sound-editor.jsx` と同一）を返す。
fn format_duration(
    playhead: Option<f64>,
    trim_start: Option<f64>,
    trim_end: Option<f64>,
    duration: f64,
) -> String {
    let trim_start = trim_start.unwrap_or(0.0);
    let trim_end = trim_end.unwrap_or(1.0);
    let playhead = playhead.unwrap_or(trim_start);
    let size = {
        let size = trim_end - trim_start;
        if size == 0.0 { 1.0 } else { size }
    };
    let trim_duration = size * duration;
    let progress = (playhead - trim_start) / size;
    let current = progress * trim_duration;
    let current_str = format_time(current);
    let total_str = format_time(trim_duration);
    format!("{current_str} / {total_str}")
}

/// `formatSoundSize`。
fn format_sound_size(bytes: usize) -> String {
    if bytes > 1000 * 1000 {
        format!("{:.2}MB", bytes as f64 / 1000.0 / 1000.0)
    } else {
        format!("{:.2}KB", bytes as f64 / 1000.0)
    }
}

/// `tooLoud`。選択チャンクの最大 RMS が 1.2 を超えるか。
fn too_loud(levels: &[f32], trim_start: Option<f64>, trim_end: Option<f64>) -> bool {
    let num_chunks = levels.len();
    if num_chunks == 0 {
        return false;
    }
    let start = trim_start
        .map(|t| (t * num_chunks as f64).floor() as usize)
        .unwrap_or(0)
        .min(num_chunks);
    let end = trim_end
        .map(|t| (t * num_chunks as f64).ceil() as usize)
        .unwrap_or(num_chunks - 1)
        .min(num_chunks);
    if start >= end {
        return false;
    }
    levels[start..end].iter().copied().fold(0.0, f32::max) > MAX_RMS
}

fn slice_index(trim: f64, len: usize) -> usize {
    ((trim * len as f64) as usize).min(len)
}

fn slice_index_f(value: f64, len: usize) -> usize {
    if value.is_nan() || value <= 0.0 {
        0
    } else if value >= len as f64 {
        len
    } else {
        value as usize
    }
}

fn now_ms() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64() * 1000.0)
            .unwrap_or(0.0)
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Pcm<'a> {
    sample_rate: u32,
    channels: [&'a [f32]; 1],
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct NewSound<'a> {
    name: &'a str,
    sample_rate: u32,
    samples: &'a [f32],
}

fn send_json(rt: &mut dyn Runtime, method: &str, args: &impl serde::Serialize) {
    if let Ok(args_json) = serde_json::to_string(args) {
        rt.send(Command::Raw {
            method: method.into(),
            args_json,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_core::{Sound, Target};

    struct Recorder {
        commands: Vec<Command>,
    }

    impl Runtime for Recorder {
        fn send(&mut self, cmd: Command) {
            self.commands.push(cmd);
        }
        fn poll(&mut self) -> Vec<Event> {
            Vec::new()
        }
        fn set_stage_rect(&mut self, _rect: Option<[f32; 4]>) {}
    }

    fn setup() -> (Editor, AppState, Recorder) {
        let target = Target {
            id: "t1".into(),
            name: "Sprite1".into(),
            sounds: vec![Sound {
                name: "tone".into(),
                asset_id: "asset".into(),
                sound_id: "s1".into(),
                data_format: "wav".into(),
                rate: 6,
                sample_count: 6,
            }],
            ..Default::default()
        };
        let state = AppState {
            editing_target: Some("t1".into()),
            targets: vec![target],
            ..Default::default()
        };
        let mut editor = Editor {
            demo_enabled: false,
            last_key: Some(("t1".into(), 0)),
            requested: Some(("t1".into(), 0)),
            editing_target: Some("t1".into()),
            asset_id: Some("asset".into()),
            sound_id: Some("s1".into()),
            sound_count: 1,
            ..Default::default()
        };
        editor.on_event(&Event::SoundData {
            target: "t1".into(),
            index: 0,
            name: "tone".into(),
            samples: vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            rate: 6,
            channels: 1,
            size: 56,
        });
        (
            editor,
            state,
            Recorder {
                commands: Vec::new(),
            },
        )
    }

    fn raw_commands(recorder: &Recorder) -> Vec<(&str, &str)> {
        recorder
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::Raw { method, args_json } => Some((method.as_str(), args_json.as_str())),
                _ => None,
            })
            .collect()
    }

    fn samples(editor: &Editor) -> Vec<f32> {
        editor.loaded.as_ref().unwrap().buffer.samples.clone()
    }

    #[test]
    fn delete_selection_and_undo_round_trip() {
        let (mut editor, _state, mut rt) = setup();
        editor.set_trim(2.0 / 6.0, 4.0 / 6.0);
        editor.delete_selection(false, &mut rt);
        assert_eq!(samples(&editor), vec![1.0, 2.0, 5.0, 6.0]);
        assert_eq!(editor.undo_stack.len(), 1);
        assert_eq!(raw_commands(&rt)[0].0, "updateSoundBuffer");

        editor.undo(&mut rt);
        assert_eq!(samples(&editor), vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(editor.redo_stack.len(), 1);
        assert_eq!(editor.trim_start, Some(2.0 / 6.0));

        editor.redo(&mut rt);
        assert_eq!(samples(&editor), vec![1.0, 2.0, 5.0, 6.0]);
    }

    #[test]
    fn delete_inverse_keeps_selection_only() {
        let (mut editor, _state, mut rt) = setup();
        editor.set_trim(2.0 / 6.0, 4.0 / 6.0);
        editor.delete_selection(true, &mut rt);
        assert_eq!(samples(&editor), vec![3.0, 4.0]);
        assert_eq!(editor.trim_start, None);
    }

    #[test]
    fn copy_and_paste_appends_without_selection() {
        let (mut editor, _state, mut rt) = setup();
        editor.set_trim(0.5, 1.0);
        editor.copy();
        assert_eq!(
            editor.copy_buffer.as_ref().unwrap().samples,
            vec![4.0, 5.0, 6.0]
        );
        editor.clear_trim();
        editor.paste(&mut rt);
        assert_eq!(
            samples(&editor),
            vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 4.0, 5.0, 6.0]
        );
    }

    #[test]
    fn paste_replaces_selection_and_adjusts_trim() {
        let (mut editor, _state, mut rt) = setup();
        editor.set_trim(0.5, 1.0);
        editor.copy();
        editor.set_trim(0.0, 2.0 / 6.0);
        editor.paste(&mut rt);
        // [] + [4,5,6] + [3,4,5,6]
        assert_eq!(samples(&editor), vec![4.0, 5.0, 6.0, 3.0, 4.0, 5.0, 6.0]);
        let start = editor.trim_start.unwrap();
        let end = editor.trim_end.unwrap();
        assert!((start - 0.0).abs() < 1e-6);
        // (3 / 6) / (7 / 6) = 3/7
        assert!((end - 3.0 / 7.0).abs() < 1e-5, "{end}");
    }

    #[test]
    fn reverse_effect_adjusts_trim_and_keeps_stack() {
        let (mut editor, _state, mut rt) = setup();
        editor.set_trim(1.0 / 6.0, 4.0 / 6.0);
        editor.apply_effect(Effect::Reverse, &mut rt);
        assert_eq!(samples(&editor), vec![1.0, 4.0, 3.0, 2.0, 5.0, 6.0]);
        assert_eq!(editor.undo_stack.len(), 1);
        assert!((editor.trim_start.unwrap() - 1.0 / 6.0).abs() < 1e-6);
        assert!((editor.trim_end.unwrap() - 4.0 / 6.0).abs() < 1e-6);
    }

    #[test]
    fn rename_sends_command_and_applies_vm_name() {
        let (mut editor, mut state, mut rt) = setup();
        editor.name_buffer = "new name".into();
        editor.rename(&mut rt);
        let commands = raw_commands(&rt);
        assert_eq!(commands[0].0, "renameSound");
        assert_eq!(commands[0].1, r#"[0,"new name","t1"]"#);
        state.targets[0].sounds[0].name = "unique name".into();
        editor.on_event(&Event::TargetsUpdate {
            targets: state.targets,
            editing_target: state.editing_target,
        });
        assert_eq!(editor.loaded.as_ref().unwrap().name, "unique name");
    }

    #[test]
    fn same_length_edit_keeps_history_across_vm_updates() {
        let (mut editor, mut state, mut rt) = setup();
        let original = samples(&editor);
        editor.apply_effect(Effect::Reverse, &mut rt);
        let reversed = samples(&editor);

        // An unrelated snapshot arrives while the host encodes the edit.
        editor.on_event(&Event::TargetsUpdate {
            targets: state.targets.clone(),
            editing_target: state.editing_target.clone(),
        });
        state.targets[0].sounds[0].asset_id = "reversed".into();
        editor.on_event(&Event::TargetsUpdate {
            targets: state.targets.clone(),
            editing_target: state.editing_target.clone(),
        });
        assert_eq!(editor.undo_stack.len(), 1);
        editor.undo(&mut rt);
        assert_eq!(samples(&editor), original);

        state.targets[0].sounds[0].asset_id = "original".into();
        editor.on_event(&Event::TargetsUpdate {
            targets: state.targets,
            editing_target: state.editing_target,
        });
        assert_eq!(editor.redo_stack.len(), 1);
        editor.redo(&mut rt);
        assert_eq!(samples(&editor), reversed);
    }

    #[test]
    fn vm_edits_preserve_undo_and_deleted_assets_reload() {
        let (mut editor, mut state, mut rt) = setup();
        editor.set_trim(0.0, 0.5);
        editor.delete_selection(false, &mut rt);

        let mut sound = state.targets[0].sounds[0].clone();
        sound.asset_id = "edited asset".into();
        sound.sample_count = 3;
        state.targets[0].sounds[0] = sound;
        editor.on_event(&Event::TargetsUpdate {
            targets: state.targets.clone(),
            editing_target: state.editing_target.clone(),
        });
        assert_eq!(editor.undo_stack.len(), 1);
        assert!(editor.loaded.is_some());

        state.targets[0].sounds[0] = Sound {
            asset_id: "replacement".into(),
            name: "replacement".into(),
            rate: 6,
            sample_count: 3,
            ..Default::default()
        };
        editor.on_event(&Event::TargetsUpdate {
            targets: state.targets,
            editing_target: state.editing_target,
        });
        assert!(editor.undo_stack.is_empty());
        assert!(editor.loaded.is_none());
    }

    /// The `.input-group` dividers are `border-right: 1px dashed` (`sound-editor.css:38-46`), so
    /// Chromium strokes them with Skia's dash path effect instead of placing ink by hand:
    /// `DashLengthRatio`/`DashGapRatio` give a 3px dash / 2px gap for a 1px border and
    /// `SelectBestDashGap` stretches the gap so the side starts and ends on a dash
    /// (`third_party/blink/renderer/platform/graphics/styled_stroke_data.cc:40-113`).
    ///
    /// The expected numbers below are read off `tools/pixeldiff/reference/sounds/reference.png`
    /// (column x=464, rows 116-147): the 32px divider after the undo group shows the
    /// 0.16/0.84 … 0.34/0.66 … 0.5/0.5 partial-coverage sequence of a 3px dash with a 1.83333px
    /// gap. The old hand-placed 4px ink / 1px gap pattern was wrong on 15 of those 32 rows.
    #[test]
    fn dividers_follow_blinks_dash_path_effect() {
        let (count, dash, gap) = dashes(1.0, 32.0).expect("32px divider has room for dashes");
        assert_eq!(count, 7);
        assert!((dash - 3.0).abs() < 1e-4, "dash {dash}");
        assert!((gap - 11.0 / 6.0).abs() < 1e-4, "gap {gap}");

        // Coverage of each device row, the way Skia antialiases a dash that starts or ends inside
        // it. This is what the reference capture measures.
        let coverage = |length: f32| -> Vec<f32> {
            let (count, dash, gap) = dashes(1.0, length).unwrap();
            let step = dash + gap;
            let mut rows = vec![0.0f32; length.ceil() as usize];
            for i in 0..count {
                let from = i as f32 * step;
                let to = (from + dash).min(length);
                for (row, value) in rows.iter_mut().enumerate() {
                    let (lo, hi) = (row as f32, row as f32 + 1.0);
                    *value += (to.min(hi) - from.max(lo)).max(0.0);
                }
            }
            rows
        };
        let measured = [
            1.0, 1.0, 1.0, 0.0, 0.16, 1.0, 1.0, 0.84, 0.0, 0.34, 1.0, 1.0, 0.66, 0.0, 0.5, 1.0,
            1.0, 0.5, 0.0, 0.66, 1.0, 1.0, 0.34, 0.0, 0.84, 1.0, 1.0, 0.16, 0.0, 1.0, 1.0, 1.0,
        ];
        for (row, &expected) in measured.iter().enumerate() {
            let actual = coverage(32.0)[row];
            assert!(
                (actual - expected).abs() < 0.02,
                "row {row}: model {actual} vs reference {expected}"
            );
        }

        // The taller row-1 divider spans the full 46px `.row` and gets 10 dashes with the 16/9px
        // gap that `SelectBestDashGap` computes for an open 46px side.
        let (count, dash, gap) = dashes(1.0, 46.0).unwrap();
        assert_eq!(count, 10);
        assert!((dash - 3.0).abs() < 1e-4);
        assert!((gap - 16.0 / 9.0).abs() < 1e-4);

        // Too short for two dashes: `DashEffectFromStrokeStyle` gives up and the border is
        // stroked solid (`styled_stroke_data.cc:93-96`).
        assert!(dashes(1.0, 5.0).is_none());
    }

    #[test]
    fn icon_button_height_includes_the_measured_label_line_box() {
        // Total = padding(2×4) + img + (title margin 8 − img margin-bottom 6) + label line box.
        // The reference macOS capture renders a 12px line box for 10px text (`layout.json`:
        // tool-button 46px = 34 + 12, effect-button 42px = 30 + 12); the Linux runner's is 11px,
        // which is why the row height is measured instead of hard-coded.
        let ctx = egui::Context::default();
        Theme::default().install(&ctx);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let (_, tool_h, tool_label) = measure_icon_button(
                ui.ctx(),
                "Copy",
                TOOL_BUTTON_WIDTH,
                TOOL_ICON_SIZE,
                ROW_HEIGHT_MIN,
            );
            let (_, effect_h, effect_label) = measure_icon_button(
                ui.ctx(),
                "Faster",
                EFFECT_WIDTH,
                EFFECT_ICON_SIZE,
                EFFECT_HEIGHT_MIN,
            );
            // `measure_icon_button` ceils the content box, so compare against the unrounded sum.
            for (actual, minimum, label) in [
                (tool_h, ROW_HEIGHT_MIN, &tool_label),
                (effect_h, EFFECT_HEIGHT_MIN, &effect_label),
            ] {
                let expected = minimum + label.size.y;
                assert!(
                    actual >= expected && actual < expected + 1.0,
                    "button height {actual} must be its minimum {minimum} plus the {}px label line box",
                    label.size.y
                );
            }
        });
        output.textures_delta.clear();
    }

    #[test]
    fn info_row_and_alert_match_the_reference_capture() {
        // `tools/pixeldiff/reference/sounds-hover-mute/layout.json`: `.info-row` is 15px tall at
        // y=487.66 (16px text line box floored to the CSS row, not the previous 8px `ROW_GAP`).
        // `.alert` wraps one line of the same text in 8px padding and a 1px border
        // (`components/sound-editor/sound-editor.css:264-272`), so it is 33px.
        assert_eq!(INFO_ROW_HEIGHT, 15.0);
        assert_eq!(ALERT_HEIGHT, 2.0 + 16.0 + INFO_ROW_HEIGHT);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(629.0, 592.0));
        let tools = [(TOOL_BUTTON_WIDTH, ROW_HEIGHT_MIN); 4];
        let effects = [(EFFECT_WIDTH, EFFECT_HEIGHT_MIN); 10];
        let layout = Layout::new(rect, 30.578125, tools, effects, false, NAME_INPUT_WIDTH);
        assert_eq!(layout.info.height(), INFO_ROW_HEIGHT);
        assert_eq!(layout.info.top(), layout.row3.bottom() + ROW_GAP);
    }

    #[test]
    fn name_input_width_uses_the_macos_intrinsic_size_on_native() {
        // The browser probe only exists on wasm; native keeps the macOS Helvetica Neue value that the
        // committed reference capture was taken with (139px = 20 × 5.65 + 0.75rem×2 padding + 1px×2).
        assert_eq!(name_input_width(), NAME_INPUT_WIDTH);
    }

    #[test]
    fn wrapped_tool_label_stretches_its_siblings_to_the_group_height() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(629.0, 592.0));
        let mut tools = [(TOOL_BUTTON_WIDTH, ROW_HEIGHT_MIN); 4];
        tools[2].1 += 12.0; // A second line in Copy to New.
        let effects = [(EFFECT_WIDTH, EFFECT_HEIGHT_MIN); 10];
        for rtl in [false, true] {
            let layout = Layout::new(rect, 30.578125, tools, effects, rtl, NAME_INPUT_WIDTH);
            let group_top = layout.tool_rects[2].top();
            for button in layout.tool_rects {
                assert_eq!(button.top(), group_top);
                assert_eq!(button.height(), tools[2].1);
            }
            assert_eq!(layout.delete.height(), tools[3].1);
        }
    }

    #[test]
    fn rtl_reverses_the_toolbar_and_effects_but_keeps_play_at_left() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(629.0, 592.0));
        let tools = [(TOOL_BUTTON_WIDTH, ROW_HEIGHT_MIN); 4];
        let effects = [(EFFECT_WIDTH, EFFECT_HEIGHT_MIN); 10];
        let ltr = Layout::new(rect, 30.578125, tools, effects, false, NAME_INPUT_WIDTH);
        let rtl = Layout::new(rect, 30.578125, tools, effects, true, NAME_INPUT_WIDTH);
        assert!((ltr.name_input.left() - (rect.right() - rtl.name_input.right())).abs() < 0.001);
        assert_eq!(ltr.play, rtl.play);
        assert_eq!(ltr.effect_rect(0).left(), ltr.effects.left());
        assert_eq!(rtl.effect_rect(0).right(), rtl.effects.right());
        assert!(rtl.effect_rect(1).right() < rtl.effect_rect(0).left() + 1.0);
    }

    #[test]
    fn multilocale_layout_keeps_the_flex_basis_and_avoids_overlap() {
        // `.effect-button` is `flex-basis: 60px` with `flex-grow: 0` (`sound-editor.css:169-179`), so a
        // long label wraps inside its 60px column instead of widening it; the column only gets taller.
        let ctx = egui::Context::default();
        Theme::default().install(&ctx);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(629.0, 592.0));
        let de_effects = [
            "Schneller",
            "Langsamer",
            "Lauter",
            "Leiser",
            "Stummschalten",
            "Einblenden",
            "Ausblenden",
            "Umkehren",
            "Roboter",
            "Echo",
        ];
        let mut sizes = [(EFFECT_WIDTH, EFFECT_HEIGHT_MIN); 10];
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for (i, label) in de_effects.iter().enumerate() {
                let (w, h, _) =
                    measure_icon_button(ui.ctx(), label, EFFECT_WIDTH, 20.0, EFFECT_HEIGHT_MIN);
                sizes[i] = (w, h);
            }
        });
        output.textures_delta.clear();
        for (size, label) in sizes.iter().zip(de_effects) {
            assert_eq!(
                size.0, EFFECT_WIDTH,
                "{label} must keep its 60px flex-basis"
            );
        }
        assert!(
            sizes[4].1 > EFFECT_HEIGHT_MIN + 11.0,
            "Stummschalten wraps onto a second 12px label line, got {}",
            sizes[4].1
        );
        let layout = Layout::new(
            rect,
            32.0,
            [(TOOL_BUTTON_WIDTH, ROW_HEIGHT_MIN); 4],
            sizes,
            false,
            NAME_INPUT_WIDTH,
        );
        for i in 0..10 {
            for j in (i + 1)..10 {
                let overlap = layout.effect_rect(i).intersect(layout.effect_rect(j));
                assert!(
                    !overlap.is_positive(),
                    "effect {i} and {j} overlapped: {overlap:?}"
                );
            }
        }
    }

    #[test]
    fn copy_to_new_sends_samples() {
        let (mut editor, _state, mut rt) = setup();
        editor.set_trim(0.0, 0.5);
        editor.copy_to_new(&mut rt);
        let commands = raw_commands(&rt);
        assert_eq!(commands[0].0, "addSound");
        let args: serde_json::Value = serde_json::from_str(commands[0].1).unwrap();
        assert_eq!(args[0]["name"], "tone");
        assert_eq!(args[0]["sampleRate"], 6);
        assert_eq!(args[0]["samples"], serde_json::json!([1.0, 2.0, 3.0]));
    }

    #[test]
    fn show_requests_samples_for_selected_sound() {
        let target = Target {
            id: "t1".into(),
            name: "Sprite1".into(),
            sounds: vec![Sound {
                name: "tone".into(),
                asset_id: "asset".into(),
                sound_id: "s1".into(),
                data_format: "wav".into(),
                rate: 44_100,
                sample_count: 44_100,
            }],
            ..Default::default()
        };
        let state = AppState {
            editing_target: Some("t1".into()),
            targets: vec![target],
            ..Default::default()
        };
        let mut editor = Editor {
            demo_enabled: false,
            ..Default::default()
        };
        let mut rt = Recorder {
            commands: Vec::new(),
        };
        let theme = Theme::default();
        let ctx = egui::Context::default();
        theme.install(&ctx);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                editor.show(ui, &state, &mut rt, &theme);
            });
        });
        output.textures_delta.clear();
        let commands = raw_commands(&rt);
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].0, "getSoundBuffer");
        assert_eq!(commands[0].1, r#"[0,"t1"]"#);
    }

    #[test]
    fn show_renders_headlessly_with_selection() {
        let (mut editor, state, mut rt) = setup();
        editor.set_trim(0.2, 0.5);
        let theme = Theme::default();
        let ctx = egui::Context::default();
        theme.install(&ctx);
        for _ in 0..3 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    editor.show(ui, &state, &mut rt, &theme);
                });
            });
            output.textures_delta.clear();
        }
        assert!(editor.loaded.is_some());
    }

    #[test]
    fn format_time_matches_javascript() {
        assert_eq!(format_time(0.0), "00:00.00");
        assert_eq!(format_time(1.0), "00:01.00");
        assert_eq!(format_time(61.234), "01:01.23");
        assert_eq!(format_time(59.999), "00:60.00");
        assert_eq!(format_time(3600.0), "60:00.00");
    }

    #[test]
    fn format_duration_uses_selection() {
        assert_eq!(
            format_duration(Some(0.5), None, None, 2.0),
            "00:01.00 / 00:02.00"
        );
        assert_eq!(
            format_duration(Some(0.75), Some(0.5), Some(1.0), 2.0),
            "00:00.50 / 00:01.00"
        );
        // playhead null -> trim start
        assert_eq!(
            format_duration(None, Some(0.5), Some(1.0), 2.0),
            "00:00.00 / 00:01.00"
        );
        // zero-length selection behaves as the whole sound
        assert_eq!(
            format_duration(None, Some(0.4), Some(0.4), 2.0),
            "00:00.00 / 00:02.00"
        );
        // Logical string is always `<current> / <total>` (matching scratch-gui sound-editor.jsx)
        // so Canvas2D `direction = "rtl"` applies UBA once without double-reversing.
        assert_eq!(
            format_duration(None, None, None, 2.0),
            "00:00.00 / 00:02.00"
        );
    }

    #[test]
    fn format_sound_size_matches_javascript() {
        assert_eq!(format_sound_size(88_244), "88.24KB");
        assert_eq!(format_sound_size(1_000_000), "1000.00KB");
        assert_eq!(format_sound_size(1_500_000), "1.50MB");
    }

    #[test]
    fn too_loud_uses_selected_chunks() {
        let levels = vec![0.5, 1.3, 0.4, 1.4];
        assert!(too_loud(&levels, None, None));
        assert!(!too_loud(&levels, Some(0.0), Some(0.25)));
        assert!(too_loud(&levels, Some(0.75), Some(1.0)));
    }

    #[test]
    fn drag_helpers_match_audio_selector() {
        let close =
            |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-12 && (a.1 - b.1).abs() < 1e-12;
        assert!(close(drag_new_selection(0.5, 0.1), (0.5, 0.6)));
        assert!(close(drag_new_selection(0.5, -0.1), (0.4, 0.5)));
        assert!(close(drag_start_handle(0.3, 0.6, 0.5), (0.6, 0.8)));
        assert!(close(drag_start_handle(0.3, 0.6, -0.1), (0.2, 0.6)));
        assert!(close(drag_end_handle(0.3, 0.6, -0.5), (0.1, 0.3)));
        assert!(close(drag_end_handle(0.3, 0.6, 0.1), (0.3, 0.7)));
    }

    #[test]
    fn f64_trim_avoids_one_sample_right_edge_drift() {
        assert_eq!(slice_index(0.7, 32_000), 22_400);
        // 23800 = 40 * 595 samples @ 22050 Hz; dragging integer pixels 149..446 on 595px width
        // hits sample 17840 exactly in f64 (whereas f32 drifts past 17840 and zeros it out).
        let buf = AudioBuffer::new(vec![0.5; 23_800], 22_050);
        let processed =
            effects::apply(Effect::FadeOut, &buf, 149.0 / 595.0, 446.0 / 595.0).unwrap();
        assert!(processed.buffer.samples[17_839] < 0.001);
        assert!((processed.buffer.samples[17_840] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn submit_new_samples_rejects_empty_and_zero_rate() {
        let (mut editor, _state, mut rt) = setup();
        let before = samples(&editor);
        assert!(!editor.submit_new_samples(Vec::new(), 16_000, false, &mut rt));
        assert!(!editor.submit_new_samples(vec![0.1], 0, false, &mut rt));
        assert_eq!(samples(&editor), before);
        assert!(editor.undo_stack.is_empty());
        assert!(editor.pending_edits.is_empty());
        assert!(rt.commands.is_empty());
    }

    #[test]
    fn handle_hit_matches_visual_handle_rects() {
        let (mut editor, _state, _rt) = setup();
        editor.set_trim(0.25, 0.75);
        let inner = Rect::from_min_size(Pos2::new(100.0, 200.0), Vec2::new(400.0, 160.0));
        let x0 = inner.left() + 0.25 * inner.width(); // 200.0
        let x1 = inner.left() + 0.75 * inner.width(); // 400.0
        let top = inner.top() + TOP_HANDLE_OFFSET_Y;
        assert_eq!(
            editor.handle_hit(inner, Pos2::new(x0 + 3.0, top + 10.0)),
            Some(Side::Start)
        );
        assert_eq!(
            editor.handle_hit(inner, Pos2::new(x0 - 28.0, top + 10.0)),
            None
        );
        assert_eq!(
            editor.handle_hit(inner, Pos2::new(x1 - 3.0, top + 10.0)),
            Some(Side::End)
        );
        assert_eq!(
            editor.handle_hit(inner, Pos2::new(x1 + 28.0, top + 10.0)),
            None
        );
    }

    #[test]
    fn space_toggles_playback_and_escape_clears_the_selection() {
        // scratch-gui containers/sound-editor.jsx:99-131: Space starts/stops the
        // preview and Escape clears the trim range.
        let (mut editor, state, mut rt) = setup();
        let theme = Theme::default();
        let ctx = egui::Context::default();
        theme.install(&ctx);
        let run_key = |editor: &mut Editor, rt: &mut Recorder, key: egui::Key| {
            let mut raw = egui::RawInput::default();
            raw.events.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
            let mut output = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    editor.show(ui, &state, rt, &theme);
                });
            });
            output.textures_delta.clear();
        };

        run_key(&mut editor, &mut rt, egui::Key::Space);
        assert!(
            editor.player.is_playing(),
            "Space should start preview playback"
        );
        assert!(editor.playhead.is_some());
        run_key(&mut editor, &mut rt, egui::Key::Space);
        assert!(
            !editor.player.is_playing(),
            "Space should stop preview playback"
        );
        assert!(editor.playhead.is_none());

        editor.set_trim(0.2, 0.5);
        run_key(&mut editor, &mut rt, egui::Key::Escape);
        assert_eq!(editor.trim_start, None);
        assert_eq!(editor.trim_end, None);
    }

    #[test]
    fn zero_length_selection_at_zero_plays_the_whole_sound() {
        // scratch-gui containers/sound-editor.jsx:146 `trimEnd || 1` — only the
        // 0..0 selection is promoted to the whole sound.
        let (mut editor, _state, _rt) = setup();
        editor.set_trim(0.0, 0.0);
        editor.play();
        assert!(editor.player.is_playing());
        assert_eq!(editor.playhead, Some(0.0));

        editor.stop();
        editor.set_trim(0.5, 0.5);
        editor.play();
        assert!(!editor.player.is_playing());
        assert_eq!(editor.playhead, None);
    }

    #[test]
    fn applying_an_effect_repaints_the_waveform() {
        // LoadedSound::set_buffer recomputes chunk RMS + the Waveform SVG, so the
        // visible waveform must change after an effect (sound-editor.jsx:228-244).
        let (mut editor, _state, mut rt) = setup();
        editor.set_trim(0.25, 0.75);
        let before = editor.loaded.as_ref().unwrap().waveform.points.clone();
        editor.apply_effect(Effect::Mute, &mut rt);
        let after = editor.loaded.as_ref().unwrap().waveform.points.clone();
        assert_ne!(
            before, after,
            "Mute must rebuild the waveform from the new chunk RMS"
        );
    }

    #[test]
    fn escape_in_name_input_cancels_without_renaming() {
        let (mut editor, state, mut rt) = setup();
        editor.name_buffer = "AbortedName".into();
        editor.name_input_active = true;
        let theme = Theme::default();
        let ctx = egui::Context::default();
        theme.install(&ctx);
        let mut raw = egui::RawInput::default();
        raw.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut output = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                editor.show(ui, &state, &mut rt, &theme);
            });
        });
        output.textures_delta.clear();
        assert_eq!(editor.name_buffer, "tone");
        assert!(!editor.name_input_active);
        assert!(
            raw_commands(&rt).iter().all(|(m, _)| *m != "renameSound"),
            "Escape must not dispatch renameSound"
        );
    }

    #[test]
    fn unsupported_audio_skips_get_sound_buffer() {
        let target = Target {
            id: "t1".into(),
            name: "Sprite1".into(),
            sounds: vec![Sound {
                name: "tone".into(),
                asset_id: "asset".into(),
                sound_id: "s1".into(),
                data_format: "wav".into(),
                rate: 44_100,
                sample_count: 44_100,
            }],
            ..Default::default()
        };
        let state = AppState {
            editing_target: Some("t1".into()),
            targets: vec![target],
            audio_supported: false,
            ..Default::default()
        };
        let mut editor = Editor {
            demo_enabled: false,
            ..Default::default()
        };
        let mut rt = Recorder {
            commands: Vec::new(),
        };
        let theme = Theme::default();
        let ctx = egui::Context::default();
        theme.install(&ctx);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                editor.show(ui, &state, &mut rt, &theme);
            });
        });
        output.textures_delta.clear();
        assert!(rt.commands.is_empty());
    }

    #[test]
    fn copy_buffer_persists_across_sprite_switch_but_clears_on_hide_and_project_load() {
        let (mut editor, mut state, mut rt) = setup();
        editor.set_trim(0.5, 1.0);
        editor.copy();
        assert_eq!(
            editor.copy_buffer.as_ref().unwrap().samples,
            vec![4.0, 5.0, 6.0]
        );

        let sprite2 = Target {
            id: "t2".into(),
            name: "Sprite2".into(),
            sounds: vec![Sound {
                name: "tone2".into(),
                asset_id: "asset2".into(),
                sound_id: "s2".into(),
                data_format: "wav".into(),
                rate: 6,
                sample_count: 3,
            }],
            ..Default::default()
        };
        state.targets.push(sprite2);
        editor.on_event(&Event::TargetsUpdate {
            targets: state.targets.clone(),
            editing_target: Some("t2".into()),
        });
        assert!(editor.copy_buffer.is_some());

        // Load sprite2's buffer and paste from sprite1's clipboard.
        editor.requested = Some(("t2".into(), 0));
        editor.on_event(&Event::SoundData {
            target: "t2".into(),
            index: 0,
            name: "tone2".into(),
            samples: vec![7.0, 8.0, 9.0],
            rate: 6,
            channels: 1,
            size: 50,
        });
        editor.paste(&mut rt);
        assert_eq!(samples(&editor), vec![7.0, 8.0, 9.0, 4.0, 5.0, 6.0]);

        editor.last_key = Some(("t2".into(), 0));
        editor.hide();
        assert!(editor.copy_buffer.is_none());

        editor.copy_buffer = Some(AudioBuffer::new(vec![1.0], 6));
        editor.on_event(&Event::ProjectLoaded);
        assert!(editor.copy_buffer.is_none());
    }

    #[test]
    fn deleting_duplicate_asset_id_sound_resets_via_sound_id() {
        let (mut editor, mut state, mut rt) = setup();
        // Two sounds with the exact same asset_id but distinct sound_id.
        let mut dup = state.targets[0].sounds[0].clone();
        dup.sound_id = "s2".into();
        state.targets[0].sounds.push(dup);
        editor.sound_count = 2;

        // Start playback and push an undo entry on sound 0 ("s1").
        editor.set_trim(0.0, 0.5);
        editor.delete_selection(false, &mut rt);
        editor.play();
        assert!(editor.player.is_playing());
        assert_eq!(editor.undo_stack.len(), 1);

        // Delete sound 0 -> sound "s2" (same asset_id!) shifts into index 0.
        state.targets[0].sounds.remove(0);
        editor.on_event(&Event::TargetsUpdate {
            targets: state.targets,
            editing_target: state.editing_target,
        });
        assert!(!editor.player.is_playing());
        assert!(editor.undo_stack.is_empty());
        assert!(editor.loaded.is_none());
        assert_eq!(editor.sound_id.as_deref(), Some("s2"));
    }

    #[test]
    fn rtl_icon_flips_match_sound_editor_css() {
        for icon in [
            Icon::Undo,
            Icon::Redo,
            Icon::CopyToNew,
            Icon::Louder,
            Icon::Softer,
            Icon::Mute,
        ] {
            assert!(icon_flips_in_rtl(icon), "{icon:?} should flip in RTL");
        }
        for icon in [
            Icon::Play,
            Icon::Stop,
            Icon::Copy,
            Icon::Paste,
            Icon::Delete,
            Icon::Faster,
            Icon::Slower,
            Icon::FadeIn,
            Icon::FadeOut,
            Icon::Reverse,
            Icon::Robot,
            Icon::Echo,
        ] {
            assert!(!icon_flips_in_rtl(icon), "{icon:?} should not flip in RTL");
        }
    }

    #[test]
    fn web_clipboard_events_copy_cut_and_paste() {
        let (mut editor, mut state, mut rt) = setup();
        let theme = Theme::default();
        let ctx = egui::Context::default();
        theme.install(&ctx);

        let run_event =
            |editor: &mut Editor, state: &AppState, rt: &mut Recorder, events: Vec<egui::Event>| {
                let mut raw = egui::RawInput::default();
                raw.events = events;
                let mut output = ctx.run_ui(raw, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        editor.show(ui, state, rt, &theme);
                    });
                });
                output.textures_delta.clear();
            };

        // Web Event::Copy copies the active selection.
        editor.set_trim(0.5, 1.0);
        run_event(&mut editor, &state, &mut rt, vec![egui::Event::Copy]);
        assert_eq!(
            editor.copy_buffer.as_ref().unwrap().samples,
            vec![4.0, 5.0, 6.0]
        );

        // Web Event::Paste appends when no selection is active.
        editor.clear_trim();
        run_event(
            &mut editor,
            &state,
            &mut rt,
            vec![egui::Event::Paste(String::new())],
        );
        assert_eq!(
            samples(&editor),
            vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 4.0, 5.0, 6.0]
        );

        // Web Event::Cut copies the selection and removes it from the buffer.
        editor.set_trim(0.0, 3.0 / 9.0);
        run_event(&mut editor, &state, &mut rt, vec![egui::Event::Cut]);
        assert_eq!(
            editor.copy_buffer.as_ref().unwrap().samples,
            vec![1.0, 2.0, 3.0]
        );
        assert_eq!(samples(&editor), vec![4.0, 5.0, 6.0, 4.0, 5.0, 6.0]);

        // Clipboard events are ignored when a modal blocks input or name input is active.
        state.modals.open(rw_core::ModalKind::Settings);
        editor.copy_buffer = None;
        run_event(&mut editor, &state, &mut rt, vec![egui::Event::Copy]);
        assert!(editor.copy_buffer.is_none());
        state.modals.close();

        editor.name_input_active = true;
        run_event(&mut editor, &state, &mut rt, vec![egui::Event::Copy]);
        assert!(editor.copy_buffer.is_none());
    }
}
