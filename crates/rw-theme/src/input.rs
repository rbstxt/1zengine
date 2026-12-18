use egui::{
    Align2, Color32, CornerRadius, Event, Frame, Id, ImeEvent, Key, Margin, Rect, Response, Shape,
    Stroke, StrokeKind, TextEdit, Ui, Widget,
    epaint::RectShape,
    pos2,
    text::{CCursor, CCursorRange, CharIndex},
    text_edit::TextEditState,
    vec2,
};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::{
    REM, Theme, metrics,
    text::{self, Overflow, TextStyle},
};

const INPUT_HEIGHT: f32 = 2.0 * REM; // scratch-gui components/forms/input.css:5 (height: 2rem = 32px)
const INPUT_SIZE: f32 = 0.625 * REM; // scratch-gui components/forms/input.css:9 (font-size: 0.625rem = 10px)
const INPUT_PADDING: i8 = (0.75 * REM) as i8; // scratch-gui components/forms/input.css:6 (padding: 0 0.75rem = 12px)
const SMALL_WIDTH: f32 = 3.0 * REM; // scratch-gui components/forms/input.css:45 (width: 3rem = 48px)
const SMALL_PADDING: i8 = (0.5 * REM) as i8; // scratch-gui components/forms/input.css:46 (padding: 0 0.5rem = 8px)
const INPUT_BORDER_WIDTH: f32 = 1.0; // scratch-gui components/forms/input.css:14 (border-width: 1px)
const INPUT_RADIUS: u8 = (2.0 * REM) as u8; // scratch-gui components/forms/input.css:17 (border-radius: 2rem = 32px)

#[derive(Clone, Debug, Default)]
struct ImeCompositionState {
    active: bool,
    base_text: String,
    preedit_start: usize,
    preedit_len: usize,
}

impl ImeCompositionState {
    fn clear(&mut self) {
        self.active = false;
        self.base_text.clear();
        self.preedit_start = 0;
        self.preedit_len = 0;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SnapBias {
    Left,
    Right,
    Nearest,
}

fn ime_state_id(id: Id) -> Id {
    id.with("rw_ime_composition")
}

fn load_ime_state(ctx: &egui::Context, id: Id) -> ImeCompositionState {
    ctx.data(|d| d.get_temp::<ImeCompositionState>(ime_state_id(id)))
        .unwrap_or_default()
}

fn store_ime_state(ctx: &egui::Context, id: Id, state: ImeCompositionState) {
    ctx.data_mut(|d| d.insert_temp(ime_state_id(id), state));
}

fn grapheme_char_boundaries(text: &str) -> Vec<usize> {
    let mut boundaries = Vec::with_capacity(text.len() + 1);
    let mut char_offset = 0;
    boundaries.push(0);
    for (_, grapheme) in text.grapheme_indices(true) {
        char_offset += grapheme.chars().count();
        boundaries.push(char_offset);
    }
    boundaries
}

fn snap_to_grapheme_boundary(text: &str, char_idx: usize, bias: SnapBias) -> usize {
    let boundaries = grapheme_char_boundaries(text);
    let max_idx = *boundaries.last().unwrap_or(&0);
    let clamped = char_idx.min(max_idx);
    match boundaries.binary_search(&clamped) {
        Ok(_) => clamped,
        Err(pos) => {
            let lo = boundaries[pos - 1];
            let hi = boundaries[pos];
            match bias {
                SnapBias::Left => lo,
                SnapBias::Right => hi,
                SnapBias::Nearest => {
                    if clamped - lo <= hi - clamped {
                        lo
                    } else {
                        hi
                    }
                }
            }
        }
    }
}

fn prev_grapheme_boundary(text: &str, char_idx: usize) -> usize {
    let boundaries = grapheme_char_boundaries(text);
    let clamped = char_idx.min(*boundaries.last().unwrap_or(&0));
    match boundaries.binary_search(&clamped) {
        Ok(0) => 0,
        Ok(pos) => boundaries[pos - 1],
        Err(pos) => boundaries[pos - 1],
    }
}

fn next_grapheme_boundary(text: &str, char_idx: usize) -> usize {
    let boundaries = grapheme_char_boundaries(text);
    let max_idx = *boundaries.last().unwrap_or(&0);
    let clamped = char_idx.min(max_idx);
    match boundaries.binary_search(&clamped) {
        Ok(pos) => boundaries.get(pos + 1).copied().unwrap_or(max_idx),
        Err(pos) => boundaries.get(pos).copied().unwrap_or(max_idx),
    }
}

fn snap_cursor_range(text: &str, range: CCursorRange, bias: SnapBias) -> CCursorRange {
    let mut snapped = range;
    snapped.primary.index = CharIndex(snap_to_grapheme_boundary(text, range.primary.index.0, bias));
    snapped.secondary.index = CharIndex(snap_to_grapheme_boundary(
        text,
        range.secondary.index.0,
        bias,
    ));
    snapped
}

fn current_cursor_range(state: &TextEditState, text: &str) -> CCursorRange {
    let len = text.chars().count();
    state
        .cursor
        .char_range()
        .map(|mut r| {
            r.primary.index = CharIndex(r.primary.index.0.min(len));
            r.secondary.index = CharIndex(r.secondary.index.0.min(len));
            r
        })
        .unwrap_or_else(|| CCursorRange::one(CCursor::new(len)))
}

fn text_without_char_range(text: &str, start: usize, end: usize) -> String {
    let start_byte = text
        .char_indices()
        .nth(start)
        .map_or(text.len(), |(b, _)| b);
    let end_byte = text.char_indices().nth(end).map_or(text.len(), |(b, _)| b);
    let mut out = String::with_capacity(text.len() - (end_byte - start_byte));
    out.push_str(&text[..start_byte]);
    out.push_str(&text[end_byte..]);
    out
}

/// The scratch-gui form input with egui's text editing, including the host IME and clipboard.
///
/// ```
/// # let ctx = egui::Context::default();
/// # rw_theme::Theme::default().install(&ctx);
/// # ctx.run_ui(Default::default(), |ui| {
/// let theme = rw_theme::Theme::default();
/// let mut name = String::from("Sprite1");
/// let changed = ui.add(rw_theme::TextInput::singleline(&mut name, &theme).width(100.0)).changed();
///
/// let mut notes = String::new();
/// ui.add(rw_theme::TextInput::multiline(&mut notes, &theme).rows(4));
/// # }).drop_without_applying_deltas();
/// ```
pub struct TextInput<'a> {
    value: &'a mut dyn egui::TextBuffer,
    theme: Option<&'a Theme>,
    rect: Option<Rect>,
    margin: Margin,
    id: Option<Id>,
    style: TextStyle,
    color: Color32,
    hint: String,
    /// Style for the placeholder run. `None` reuses the value's style at regular weight.
    hint_style: Option<TextStyle>,
    hint_color: Option<Color32>,
    hint_when_focused: bool,
    /// Extra horizontal inset applied to the placeholder only (`::placeholder` padding).
    hint_inset: f32,
    /// Alpha multiplier for the placeholder run. Defaults to `0.65`; CSS
    /// `::placeholder { opacity: .5 }` (scratch-gui components/filter/filter.css:125-131)
    /// overrides it for the library search field.
    hint_alpha: f32,
    /// Whether the placeholder is composited on a translucent layer (CSS `opacity < 1`).
    /// Chromium drops LCD coverage there, so the run stays grayscale.
    hint_translucent: bool,
    /// Opaque fill behind the text (`<input>` `background-color`). When set, the committed run
    /// and an opaque placeholder are painted through the LCD rasterizer.
    background: Option<Color32>,
    width: Option<f32>,
    rows: usize,
    char_limit: usize,
    multiline: bool,
    centered: bool,
    right_aligned: bool,
    interactive: bool,
    /// `true` のとき Escape を入力欄へ渡し、egui の focus 移動へ使わせない。
    capture_escape: bool,
    /// Whether an unfocused single-line value truncates with a CSS ellipsis.
    ///
    /// `.input-form` sets `text-overflow: ellipsis` (scratch-gui components/forms/input.css:26-34).
    /// `.blocklyHtmlInput`, the block field editor, sets none and therefore keeps the CSS initial
    /// `clip` (scratch-blocks core/css.js:721-735), so a block field opts out via
    /// [`Self::clip_overflow`].
    ellipsis: bool,
}

impl<'a> TextInput<'a> {
    pub fn singleline(value: &'a mut dyn egui::TextBuffer, theme: &'a Theme) -> Self {
        Self {
            theme: Some(theme),
            rect: None,
            width: None,
            ..Self::unframed(
                value,
                Rect::ZERO,
                TextStyle::gui(INPUT_SIZE).bold(),
                theme.text_primary,
            )
        }
    }

    /// Opt into CSS `text-overflow: clip` for an unframed input whose reference element sets no
    /// `text-overflow` (`.blocklyHtmlInput`, scratch-blocks core/css.js:721-735).
    ///
    /// Without this a narrow clip rect can elide a block field's value to `…`, or to nothing at
    /// all when even the ellipsis does not fit — which is what made a single digit vanish while a
    /// keypad was editing the field (Discord #4).
    pub fn clip_overflow(mut self) -> Self {
        self.ellipsis = false;
        self
    }

    /// ブラウザーの input と同じく、Escape では focus を外さない入力にする。
    pub fn capture_escape(mut self) -> Self {
        self.capture_escape = true;
        self
    }

    /// Use this inside a compound control that paints its own frame.
    pub fn unframed(
        value: &'a mut dyn egui::TextBuffer,
        rect: Rect,
        style: TextStyle,
        color: Color32,
    ) -> Self {
        Self {
            value,
            theme: None,
            rect: Some(rect),
            margin: Margin::ZERO,
            id: None,
            style,
            color,
            hint: String::new(),
            hint_style: None,
            hint_color: None,
            hint_when_focused: false,
            hint_inset: 0.0,
            hint_alpha: 0.65,
            hint_translucent: false,
            background: None,
            width: Some(rect.width()),
            rows: 1,
            char_limit: usize::MAX,
            multiline: false,
            centered: false,
            right_aligned: false,
            interactive: true,
            capture_escape: false,
            // Preserves the historical behaviour of every unframed caller; a block field opts out
            // with `clip_overflow` because `.blocklyHtmlInput` sets no `text-overflow`
            // (scratch-blocks core/css.js:721-735).
            ellipsis: true,
        }
    }

    pub fn multiline(value: &'a mut dyn egui::TextBuffer, theme: &'a Theme) -> Self {
        Self::singleline(value, theme).multiline_rows(3)
    }

    pub fn multiline_rows(mut self, rows: usize) -> Self {
        self.multiline = true;
        self.rows(rows)
    }

    /// The total width including the padding and border.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub fn rows(mut self, rows: usize) -> Self {
        self.rows = rows.max(1);
        self
    }

    /// Use the narrow, centered input used for sprite coordinates and other numbers.
    pub fn small(self) -> Self {
        self.width(SMALL_WIDTH).centered(true)
    }

    pub fn centered(mut self, centered: bool) -> Self {
        self.centered = centered;
        self
    }

    /// Align the text to the right edge of a single-line input.
    pub fn right_aligned(mut self, right_aligned: bool) -> Self {
        self.right_aligned = right_aligned;
        self
    }

    pub fn interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    pub fn id(mut self, id: Id) -> Self {
        self.id = Some(id);
        self
    }

    /// Set the text insets for an unframed input whose caller draws the border.
    pub fn margin(mut self, margin: Margin) -> Self {
        self.margin = margin;
        self
    }

    pub fn hint_text(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    /// Set the placeholder color independently of the input value.
    pub fn hint_color(mut self, color: Color32) -> Self {
        self.hint_color = Some(color);
        self
    }

    /// Keep the placeholder visible while the empty input has focus.
    pub fn hint_when_focused(mut self) -> Self {
        self.hint_when_focused = true;
        self
    }

    /// Placeholder text with its own CSS font size, e.g. `components/filter/filter.css:125-130`
    /// (`.filter-input::placeholder { font-size: 0.875rem }` over a `0.75rem` input value).
    pub fn hint_text_styled(mut self, hint: impl Into<String>, style: TextStyle) -> Self {
        self.hint = hint.into();
        self.hint_style = Some(style);
        self
    }

    /// Inset the placeholder by `px` from the text origin, matching a `::placeholder` padding
    /// such as `components/filter/filter.css:132-134` (`padding: 0 0 0 0.25rem`).
    pub fn hint_inset(mut self, px: f32) -> Self {
        self.hint_inset = px;
        self
    }

    /// Override the placeholder alpha, e.g. `.filter-input::placeholder { opacity: .5 }`
    /// (scratch-gui components/filter/filter.css:125-131).
    pub fn hint_alpha(mut self, alpha: f32) -> Self {
        self.hint_alpha = alpha;
        // The reference uses `opacity` here, which composites the run on a translucent layer;
        // Chromium therefore rasterizes it without LCD coverage.
        self.hint_translucent = alpha < 1.0;
        self
    }

    /// The opaque fill behind the text (`<input>` `background-color`).
    ///
    /// The reference paints input values and placeholders as DOM text on that fill, so Chromium
    /// uses LCD (subpixel) coverage. Passing the exact fill colour routes the run through
    /// [`text::paint_opaque`]; omitting it keeps the grayscale painter (translucent fills,
    /// `opacity` layers, and fields that sit on a gradient).
    pub fn background(mut self, color: Color32) -> Self {
        self.background = Some(color);
        self
    }

    pub fn char_limit(mut self, limit: usize) -> Self {
        self.char_limit = limit;
        self
    }
}

impl Widget for TextInput<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let style = self.style;
        let face = style.egui_id();
        let theme = self.theme;
        let horizontal = if self.centered {
            SMALL_PADDING
        } else {
            INPUT_PADDING
        };
        let vertical = if self.multiline {
            metrics::FORM_RADIUS as i8
        } else {
            0
        };
        let corner = CornerRadius::same(if self.multiline {
            metrics::FORM_RADIUS as u8 // scratch-gui css/units.css:19 ($form-radius: 4px)
        } else {
            INPUT_RADIUS // scratch-gui components/forms/input.css:17 (border-radius: 2rem = 32px)
        });

        let id = self.id.unwrap_or_else(|| {
            let id = ui.next_auto_id();
            ui.skip_ahead_auto_ids(1);
            id
        });
        let had_focus = self.interactive && ui.memory(|mem| mem.has_focus(id));
        let owns_ime = had_focus && ui.memory(|mem| mem.owns_ime_events(id));
        let mut ime_state = load_ime_state(ui.ctx(), id);
        if !had_focus && ime_state.active {
            ime_state.clear();
        }

        let mut pre_mutated_text = false;
        let mut interrupt_ime = false;
        if had_focus {
            let mut edit_state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
            let mut pre_mutated_state = false;
            let now = ui.input(|i| i.time);
            let os = ui.os();
            let is_mutable = self.value.is_mutable();
            let char_limit = self.char_limit;
            let multiline = self.multiline;

            let events = ui.ctx().input_mut(|i| std::mem::take(&mut i.events));
            let has_ime_event = owns_ime
                && is_mutable
                && events.iter().any(|e| matches!(e, Event::Ime(_)));
            let mut remaining = Vec::with_capacity(events.len());
            let mut copy_override: Option<String> = None;

            for event in events {
                match event {
                    Event::Text(ref text_to_insert)
                        if has_ime_event
                            && !ime_state.active
                            && is_mutable
                            && !text_to_insert.is_empty()
                            && text_to_insert != "\n"
                            && text_to_insert != "\r" =>
                    {
                        let range = current_cursor_range(&edit_state, self.value.as_str());
                        let mut undoer = edit_state.undoer();
                        undoer.feed_state(now, &(range, self.value.as_str().to_owned()));
                        edit_state.set_undoer(undoer);
                        let mut ccursor = self.value.delete_selected(&range);
                        self.value
                            .insert_text_at(&mut ccursor, text_to_insert, char_limit);
                        edit_state
                            .cursor
                            .set_char_range(Some(CCursorRange::one(ccursor)));
                        pre_mutated_text = true;
                        pre_mutated_state = true;
                    }
                    Event::Ime(ImeEvent::Preedit {
                        ref text,
                        active_range_chars,
                    }) if owns_ime && is_mutable => {
                        if text == "\n" || text == "\r" {
                            // Ignore newline preedits, matching egui::TextEdit.
                        } else if text.is_empty() {
                            if ime_state.active {
                                self.value.replace_with(&ime_state.base_text);
                                edit_state.cursor.set_char_range(Some(CCursorRange::one(
                                    CCursor::new(ime_state.preedit_start),
                                )));
                                ime_state.clear();
                                remaining.retain(|e| {
                                    !matches!(e, Event::Ime(ImeEvent::Preedit { .. }))
                                });
                                remaining.push(Event::Ime(ImeEvent::Commit(String::new())));
                                pre_mutated_text = true;
                                pre_mutated_state = true;
                            }
                        } else {
                            if !ime_state.active {
                                let range = current_cursor_range(&edit_state, self.value.as_str());
                                let sorted = range.as_sorted_char_range();
                                ime_state.active = true;
                                ime_state.base_text = text_without_char_range(
                                    self.value.as_str(),
                                    sorted.start.0,
                                    sorted.end.0,
                                );
                                ime_state.preedit_start = sorted.start.0;
                            }
                            ime_state.preedit_len = text.chars().count();
                            remaining.push(Event::Ime(ImeEvent::Preedit {
                                text: text.clone(),
                                active_range_chars,
                            }));
                        }
                    }
                    #[expect(deprecated)]
                    Event::Ime(ImeEvent::Disabled) if owns_ime && is_mutable => {
                        if ime_state.active {
                            self.value.replace_with(&ime_state.base_text);
                            edit_state.cursor.set_char_range(Some(CCursorRange::one(
                                CCursor::new(ime_state.preedit_start),
                            )));
                            ime_state.clear();
                            remaining
                                .retain(|e| !matches!(e, Event::Ime(ImeEvent::Preedit { .. })));
                            remaining.push(Event::Ime(ImeEvent::Commit(String::new())));
                            pre_mutated_text = true;
                            pre_mutated_state = true;
                        }
                    }
                    Event::Ime(ImeEvent::Commit(ref commit_text)) if owns_ime && is_mutable => {
                        if commit_text == "\n" || commit_text == "\r" {
                            // Ignore newline commits, matching egui::TextEdit.
                        } else if ime_state.active {
                            self.value.replace_with(&ime_state.base_text);
                            let mut ccursor = CCursor::new(ime_state.preedit_start);
                            if !commit_text.is_empty() {
                                self.value
                                    .insert_text_at(&mut ccursor, commit_text, char_limit);
                            }
                            edit_state
                                .cursor
                                .set_char_range(Some(CCursorRange::one(ccursor)));
                            ime_state.clear();
                            remaining
                                .retain(|e| !matches!(e, Event::Ime(ImeEvent::Preedit { .. })));
                            remaining.push(Event::Ime(ImeEvent::Commit(String::new())));
                            pre_mutated_text = true;
                            pre_mutated_state = true;
                        } else {
                            remaining.push(Event::Ime(ImeEvent::Commit(commit_text.clone())));
                        }
                    }
                    Event::Key {
                        key: Key::Escape,
                        pressed: true,
                        ..
                    } if ime_state.active && is_mutable => {
                        self.value.replace_with(&ime_state.base_text);
                        edit_state.cursor.set_char_range(Some(CCursorRange::one(
                            CCursor::new(ime_state.preedit_start),
                        )));
                        ime_state.clear();
                        remaining.retain(|e| !matches!(e, Event::Ime(ImeEvent::Preedit { .. })));
                        remaining.push(Event::Ime(ImeEvent::Commit(String::new())));
                        pre_mutated_text = true;
                        pre_mutated_state = true;
                        interrupt_ime = true;
                    }
                    Event::Copy if ime_state.active => {
                        // During active IME composition egui stores the preedit span in
                        // `cursor_range`, so `TextEdit` would copy only the preedit substring
                        // (dropping base text when the browser's TextAgent swallowed Cmd+A).
                        copy_override = Some(self.value.as_str().to_owned());
                    }
                    Event::Key {
                        key: Key::ArrowLeft | Key::ArrowRight,
                        pressed: true,
                        modifiers,
                        ..
                    } if !ime_state.active
                        && !modifiers.alt
                        && !modifiers.ctrl
                        && !modifiers.mac_cmd
                        && !modifiers.command =>
                    {
                        let key = match event {
                            Event::Key { key, .. } => key,
                            _ => unreachable!(),
                        };
                        let text = self.value.as_str();
                        let range = current_cursor_range(&edit_state, text);
                        let new_range = if !modifiers.shift && !range.is_empty() {
                            let [min, max] = range.sorted_cursors();
                            let target = if key == Key::ArrowLeft {
                                snap_to_grapheme_boundary(text, min.index.0, SnapBias::Left)
                            } else {
                                snap_to_grapheme_boundary(text, max.index.0, SnapBias::Right)
                            };
                            CCursorRange::one(CCursor::new(target))
                        } else {
                            let next = if key == Key::ArrowLeft {
                                prev_grapheme_boundary(text, range.primary.index.0)
                            } else {
                                next_grapheme_boundary(text, range.primary.index.0)
                            };
                            let primary = CCursor::new(next);
                            if modifiers.shift {
                                let secondary = CCursor::new(snap_to_grapheme_boundary(
                                    text,
                                    range.secondary.index.0,
                                    SnapBias::Nearest,
                                ));
                                CCursorRange {
                                    primary,
                                    secondary,
                                    h_pos: None,
                                }
                            } else {
                                CCursorRange::one(primary)
                            }
                        };
                        edit_state.cursor.set_char_range(Some(new_range));
                        pre_mutated_state = true;
                    }
                    Event::Key {
                        key: Key::Home | Key::End,
                        pressed: true,
                        modifiers,
                        ..
                    } if !ime_state.active
                        && !multiline
                        && !modifiers.alt
                        && !modifiers.ctrl
                        && !modifiers.mac_cmd
                        && !modifiers.command =>
                    {
                        let key = match event {
                            Event::Key { key, .. } => key,
                            _ => unreachable!(),
                        };
                        let text = self.value.as_str();
                        let range = current_cursor_range(&edit_state, text);
                        let target = if key == Key::Home {
                            0
                        } else {
                            text.chars().count()
                        };
                        let primary = CCursor::new(target);
                        let new_range = if modifiers.shift {
                            CCursorRange {
                                primary,
                                secondary: range.secondary,
                                h_pos: None,
                            }
                        } else {
                            CCursorRange::one(primary)
                        };
                        edit_state.cursor.set_char_range(Some(new_range));
                        pre_mutated_state = true;
                    }
                    Event::Key {
                        key: Key::Backspace,
                        pressed: true,
                        modifiers,
                        ..
                    } if !ime_state.active
                        && is_mutable
                        && !modifiers.alt
                        && !modifiers.ctrl
                        && !modifiers.mac_cmd
                        && !modifiers.command =>
                    {
                        let range = current_cursor_range(&edit_state, self.value.as_str());
                        let (start, end) = if let Some(cursor) = range.single() {
                            let end = snap_to_grapheme_boundary(
                                self.value.as_str(),
                                cursor.index.0,
                                SnapBias::Right,
                            );
                            let start = prev_grapheme_boundary(self.value.as_str(), end);
                            (start, end)
                        } else {
                            let [min, max] = range.sorted_cursors();
                            (
                                snap_to_grapheme_boundary(
                                    self.value.as_str(),
                                    min.index.0,
                                    SnapBias::Left,
                                ),
                                snap_to_grapheme_boundary(
                                    self.value.as_str(),
                                    max.index.0,
                                    SnapBias::Right,
                                ),
                            )
                        };
                        if start < end {
                            let mut undoer = edit_state.undoer();
                            undoer.feed_state(now, &(range, self.value.as_str().to_owned()));
                            edit_state.set_undoer(undoer);
                            self.value
                                .delete_char_range(CharIndex(start)..CharIndex(end));
                            edit_state
                                .cursor
                                .set_char_range(Some(CCursorRange::one(CCursor::new(start))));
                            pre_mutated_text = true;
                            pre_mutated_state = true;
                        }
                    }
                    Event::Key {
                        key: Key::Delete,
                        pressed: true,
                        modifiers,
                        ..
                    } if !ime_state.active
                        && is_mutable
                        && !modifiers.alt
                        && !modifiers.ctrl
                        && !modifiers.mac_cmd
                        && !modifiers.command
                        && (!modifiers.shift || os != egui::os::OperatingSystem::Windows) =>
                    {
                        let range = current_cursor_range(&edit_state, self.value.as_str());
                        let (start, end) = if let Some(cursor) = range.single() {
                            let start = snap_to_grapheme_boundary(
                                self.value.as_str(),
                                cursor.index.0,
                                SnapBias::Left,
                            );
                            let end = next_grapheme_boundary(self.value.as_str(), start);
                            (start, end)
                        } else {
                            let [min, max] = range.sorted_cursors();
                            (
                                snap_to_grapheme_boundary(
                                    self.value.as_str(),
                                    min.index.0,
                                    SnapBias::Left,
                                ),
                                snap_to_grapheme_boundary(
                                    self.value.as_str(),
                                    max.index.0,
                                    SnapBias::Right,
                                ),
                            )
                        };
                        if start < end {
                            let mut undoer = edit_state.undoer();
                            undoer.feed_state(now, &(range, self.value.as_str().to_owned()));
                            edit_state.set_undoer(undoer);
                            self.value
                                .delete_char_range(CharIndex(start)..CharIndex(end));
                            edit_state
                                .cursor
                                .set_char_range(Some(CCursorRange::one(CCursor::new(start))));
                            pre_mutated_text = true;
                            pre_mutated_state = true;
                        }
                    }
                    other => {
                        if ime_state.active
                            && matches!(other, Event::Text(_) | Event::Paste(_) | Event::Cut)
                        {
                            ime_state.clear();
                        }
                        remaining.push(other);
                    }
                }
            }

            ui.ctx().input_mut(|i| i.events = remaining);
            if let Some(copied) = copy_override {
                ui.ctx().copy_text(copied);
            }
            if pre_mutated_state {
                edit_state.store(ui.ctx(), id);
            }
        }

        let background = theme.map(|_| ui.painter().add(Shape::Noop));
        // Slot for a focused single-line value's LCD tile. It is reserved before the editor
        // paints, so the tile lands after the field fill but under the caret the editor draws.
        let focused_tile = ui.painter().add(Shape::Noop);
        // Chromium's UA `::selection` only colours the highlight on macOS: selected glyphs keep the
        // field's own `color` (`layout_theme_mac.h` `SupportsSelectionForegroundColors()` is false,
        // so `DefaultForegroundColor` returns nullopt). egui reads the highlight from
        // `selection.bg_fill` and the glyph colour from `selection.stroke`, so keep the enclosing
        // highlight and bind only the glyph colour to this field's `self.color`.
        let previous_selection = ui.visuals().selection;
        ui.visuals_mut().selection.stroke = Stroke::new(1.0, self.color);
        // `<input>` `background-color` (scratch-gui components/forms/input.css:12) or the fill the
        // caller painted under an unframed field.
        let fill = self.background.or_else(|| theme.map(|theme| theme.input_background));
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (fill, focused_tile);
        let mut edit = if self.multiline {
            TextEdit::multiline(self.value)
        } else {
            TextEdit::singleline(self.value)
        };
        let align = if self.multiline {
            Align2::LEFT_TOP
        } else if self.centered {
            Align2::CENTER_CENTER
        } else if self.right_aligned {
            Align2::RIGHT_CENTER
        } else {
            Align2::LEFT_CENTER
        };

        // Single-line text is painted separately so an unfocused field can show CSS ellipsis.
        let overlay = !self.multiline || cfg!(target_arch = "wasm32");
        let mut layouter = |ui: &Ui, value: &dyn egui::TextBuffer, width| {
            let mut job = if self.multiline {
                egui::text::LayoutJob::simple(
                    value.as_str().to_owned(),
                    face.clone(),
                    self.color,
                    if cfg!(target_arch = "wasm32") {
                        f32::INFINITY
                    } else {
                        width
                    },
                )
            } else {
                egui::text::LayoutJob::simple_singleline(
                    value.as_str().to_owned(),
                    face.clone(),
                    self.color,
                )
            };
            job.keep_trailing_whitespace = true;
            let mut galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
            if overlay {
                let galley = std::sync::Arc::make_mut(&mut galley);
                // The widget still inserts its own selection mesh into these rows.
                galley.mesh_bounds = egui::Rect::NOTHING;
                galley.num_indices = 0;
                galley.num_vertices = 0;
                for placed in &mut galley.rows {
                    let row = std::sync::Arc::make_mut(&mut placed.row);
                    row.visuals = Default::default();
                    for glyph in &mut row.glyphs {
                        glyph.first_vertex = 0;
                    }
                }
                #[cfg(target_arch = "wasm32")]
                set_web_geometry(ui.ctx(), galley, style, self.multiline.then_some(width));
            }
            galley
        };
        edit = edit
            .id(id)
            .font(face.clone())
            .text_color(self.color)
            .desired_rows(self.rows)
            .min_size(
                self.rect
                    .map_or(vec2(self.width.unwrap_or(0.0), INPUT_HEIGHT), |rect| {
                        rect.size()
                    }),
            )
            .frame(if theme.is_some() {
                Frame::new().inner_margin(Margin::symmetric(horizontal + 1, vertical + 1))
            } else {
                Frame::NONE.inner_margin(self.margin)
            })
            .interactive(self.interactive)
            .char_limit(self.char_limit)
            .align(align)
            .layouter(&mut layouter);
        if self.capture_escape {
            let mut filter = edit.get_event_filter();
            filter.escape = true;
            edit = edit.event_filter(filter);
        }
        if let Some(width) = self.width {
            edit = edit.desired_width(width);
        }
        let mut output = if let Some(rect) = self.rect {
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |ui| edit.show(ui),
            )
            .inner
        } else {
            edit.show(ui)
        };
        ui.visuals_mut().selection = previous_selection;
        let mut response = output.response.response;
        if pre_mutated_text {
            response.mark_changed();
        }
        let focused = response.has_focus();
        // Captured before the cursor range is re-stored (which moves `output.state`): an empty
        // selection is what lets the focused run use the opaque LCD tile under the caret.
        #[cfg(target_arch = "wasm32")]
        let focused_selection_empty = output
            .state
            .cursor
            .char_range()
            .is_none_or(|range| range.primary.index == range.secondary.index);
        if !focused && ime_state.active {
            ime_state.clear();
        }
        if focused && ime_state.active {
            // Keep focus locked across `Escape` while an IME composition is active so
            // `Key::Escape` cancels only the preedit without blurring or closing modals.
            ui.memory_mut(|mem| {
                mem.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        tab: self.multiline,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            });
        }
        if interrupt_ime {
            ui.memory_mut(|mem| mem.interrupt_ime());
        }
        // Snap pointer click/drag cursor positions to extended grapheme-cluster boundaries.
        if !ime_state.active
            && let Some(range) = output.state.cursor.char_range()
        {
            let snapped = snap_cursor_range(output.galley.text(), range, SnapBias::Right);
            if snapped != range {
                output.state.cursor.set_char_range(Some(snapped));
                output.state.store(ui.ctx(), id);
            }
        }
        #[cfg(target_arch = "wasm32")]
        let ime_active = ime_state.active;
        store_ime_state(ui.ctx(), id, ime_state);

        if let (Some(theme), Some(background)) = (theme, background) {
            // CSS :hover persists while a press or text selection is in progress.
            // scratch-gui components/forms/input.css:35-41
            let border = if focused || (response.enabled() && response.contains_pointer()) {
                theme.looks_secondary
            } else {
                theme.ui_black_transparent
            };
            let fill = Shape::Rect(RectShape::new(
                response.rect,
                corner,
                theme.input_background, // scratch-gui components/forms/input.css:12
                Stroke::new(INPUT_BORDER_WIDTH, border), // scratch-gui components/forms/input.css:14,16,36,40
                StrokeKind::Inside,
            ));
            let frame = if focused {
                let shadow = theme.focus_shadow().as_shape(response.rect, corner);
                Shape::Vec(vec![Shape::Rect(shadow), fill])
            } else {
                fill
            };
            ui.painter().set(background, frame);
        }

        let clip_rect = if theme.is_some() {
            let margin = Margin::symmetric(horizontal + 1, vertical + 1);
            Rect::from_min_max(
                pos2(
                    response.rect.left() + f32::from(margin.left),
                    response.rect.top() + f32::from(margin.top),
                ),
                pos2(
                    response.rect.right() - f32::from(margin.right),
                    response.rect.bottom() - f32::from(margin.bottom),
                ),
            )
        } else {
            // An explicitly positioned input supplies its own CSS content box.
            // egui's text atom may be narrower (for example in a centered readout).
            self.rect.map_or(output.text_clip_rect, |rect| rect - self.margin)
        };
        let ink = ui.painter_at(clip_rect);
        if output.galley.text().is_empty()
            && !self.hint.is_empty()
            && (!focused || self.hint_when_focused)
        {
            // The empty TextEdit atom's ink rect can collapse around the caret.
            // CSS placeholders use the full padded input box (filter.css:117-137),
            // independently of the editable run's dimensions.
            let hint_rect = self.rect.map_or(clip_rect, |rect| rect - self.margin);
            let hint_ink = ui.painter_at(hint_rect);
            let hint_style = self
                .hint_style
                .unwrap_or_else(|| style.weight(text::Weight::Regular));
            let layout = text::layout(ui.ctx(), &self.hint, hint_style, Overflow::Visible);
            // The placeholder's line box is built from the *field's* font, not the hint's:
            // `components/filter/filter.css:104-123` sets `.filter-input { font-size: .75rem }`
            // with `line-height: normal`, and `filter.css:125-131`
            // `.filter-input::placeholder { font-size: .875rem }` only overrides the glyph size.
            // The inner editor centres that 12px strut inside the field (`align-items: center`),
            // so the taller placeholder run hangs on the strut's baseline instead of being
            // centred by its own metrics — one CSS px higher than `Align2::CENTER` on the hint
            // layout gives. Measured in the TurboWarp capture: the "Search" ink spans y 79–89
            // there, and 80–90 when the 14px run is centred by its own line box.
            let (strut_height, strut_baseline) = text::line_metrics(ui.ctx(), "", style);
            let position = pos2(
                if self.centered {
                    hint_rect.center().x - layout.size.x / 2.0
                } else if self.right_aligned {
                    hint_rect.right() - self.hint_inset - layout.size.x
                } else {
                    hint_rect.left() + self.hint_inset
                },
                hint_rect.center().y - strut_height / 2.0 + strut_baseline - layout.baseline,
            );
            let color = self
                .hint_color
                .unwrap_or(self.color)
                .gamma_multiply(self.hint_alpha);
            // A placeholder without `opacity` is DOM text on the opaque field fill, so Chromium
            // uses LCD coverage; `opacity < 1` (`filter.css:125-131`) composites it on a
            // translucent layer and stays grayscale.
            #[cfg(target_arch = "wasm32")]
            if let Some(background) = fill
                && !self.hint_translucent
                && text::paint_opaque(
                    ui.ctx(),
                    &hint_ink,
                    Rect::from_min_size(position, layout.size),
                    &layout,
                    color,
                    background,
                )
                .is_some()
            {
                // Already painted.
            } else {
                layout.paint(&hint_ink, position, color);
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                // Native has no LCD rasterizer; the field only selects the web tile.
                let _ = self.hint_translucent;
                layout.paint(&hint_ink, position, color);
            }
        } else if overlay && !self.multiline && !focused {
            // CSS `text-overflow` for the unfocused single-line value.
            //
            // `.input-form` truncates with `text-overflow: ellipsis; white-space: nowrap`
            // (scratch-gui components/forms/input.css:26-34), and `.input-small` overrides that
            // with `text-overflow: clip` (`:45-50`). `.blocklyHtmlInput`, the block field editor,
            // sets no `text-overflow` at all, so it keeps the CSS initial `clip`
            // (scratch-blocks core/css.js:721-735): a block field's glyphs are never replaced by
            // an ellipsis. Conflating the two made a single digit vanish mid-entry (Discord #4).
            let overflow = if self.ellipsis {
                Overflow::Ellipsis(clip_rect.width())
            } else {
                // The painter is already `painter_at(clip_rect)`, so overflow is clipped exactly
                // like the reference's `overflow: hidden` wrapper.
                Overflow::Visible
            };
            let layout = text::layout(ui.ctx(), output.galley.text(), style, overflow);
            // `.input-small` centres its text (`forms/input.css:45-50` `text-align: center`).
            let position = if self.centered {
                pos2(
                    clip_rect.center().x - layout.size.x / 2.0,
                    response.rect.center().y - layout.size.y / 2.0,
                )
            } else {
                pos2(
                    if self.right_aligned {
                        clip_rect.right() - layout.size.x
                    } else {
                        clip_rect.left()
                    },
                    response.rect.center().y - layout.size.y / 2.0,
                )
            };
            // Reference inputs are HTML text on the opaque `$input-background` pill
            // (scratch-gui components/forms/input.css:12), so Chromium uses LCD coverage.
            #[cfg(target_arch = "wasm32")]
            if let Some(background) = fill
                && text::paint_opaque(
                    ui.ctx(),
                    &ink,
                    Rect::from_min_size(position, layout.size),
                    &layout,
                    self.color,
                    background,
                )
                .is_some()
            {
                // Already painted.
            } else {
                layout.paint(&ink, position, self.color);
            }
            #[cfg(not(target_arch = "wasm32"))]
            layout.paint(&ink, position, self.color);
        } else if overlay {
            let origin = output.galley_pos - vec2(output.galley.rect.left(), 0.0);
            // A focused field is still DOM text on the opaque fill, so the reference keeps LCD
            // coverage while the caret blinks over it. The tile is installed into the slot
            // reserved before the editor painted, which leaves the caret on top; a selection is
            // left to the grayscale run so its highlight stays exactly as egui paints it.
            #[cfg(target_arch = "wasm32")]
            let lcd = {
                let mut painted = false;
                if focused
                    && !self.multiline
                    && !ime_active
                    && focused_selection_empty
                    && let Some(background) = fill
                    && let Some(row) = output.galley.rows.first()
                    && let Some(glyph) = row.glyphs.first()
                    && !output.galley.text().is_empty()
                {
                    // The row may already be visually reordered by the font shaper.
                    // Canvas2D must receive the original logical input and apply bidi once.
                    let layout = text::layout(
                        ui.ctx(),
                        output.galley.text(),
                        style,
                        Overflow::Visible,
                    );
                    if let Some(line) = layout.lines.first() {
                        let baseline = origin + row.pos.to_vec2() + vec2(0.0, glyph.pos.y);
                        let rect = Rect::from_min_size(
                            pos2(baseline.x, baseline.y - line.baseline),
                            layout.size,
                        );
                        if clip_rect.contains_rect(rect)
                            && text::paint_opaque_into(
                                &ui.painter(),
                                focused_tile,
                                rect,
                                &layout,
                                self.color,
                                background,
                            )
                            .is_some()
                        {
                            painted = true;
                        }
                    }
                }
                painted
            };
            #[cfg(not(target_arch = "wasm32"))]
            let lcd = false;
            if !lcd {
                for row in &output.galley.rows {
                    if let Some(glyph) = row.glyphs.first() {
                        let baseline = origin + row.pos.to_vec2() + vec2(0.0, glyph.pos.y);
                        let paragraph;
                        let value = if self.multiline {
                            paragraph = row.text();
                            paragraph.as_str()
                        } else {
                            output.galley.text()
                        };
                        text::paint_baseline(&ink, baseline, value, style, self.color);
                    }
                }
            }
        }

        response
    }
}

/// Assign web glyph geometry per extended grapheme cluster so multi-scalar Emoji ZWJ sequences
/// and combining marks never expose intermediate hit-testing stops inside a cluster.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn layout_grapheme_glyphs(
    line: &str,
    glyphs: &mut [egui::epaint::text::Glyph],
    baseline: f32,
    line_height: f32,
    mut width_of: impl FnMut(&str) -> f32,
) -> f32 {
    let mut previous = 0.0_f32;
    let mut glyph_idx = 0;
    for (byte, grapheme) in line.grapheme_indices(true) {
        let cluster_end = width_of(&line[..byte + grapheme.len()]);
        let cluster_width = (cluster_end - previous).max(0.0);
        let scalar_count = grapheme.chars().count();
        for offset in 0..scalar_count {
            let Some(glyph) = glyphs.get_mut(glyph_idx) else {
                break;
            };
            if offset == 0 {
                glyph.pos = pos2(previous, baseline);
                glyph.advance_width = cluster_width;
            } else {
                glyph.pos = pos2(cluster_end, baseline);
                glyph.advance_width = 0.0;
            }
            glyph.line_height = line_height;
            glyph_idx += 1;
        }
        previous = cluster_end;
    }
    previous
}

/// Epaint's glyph slots can be reordered or merged by HarfRust. The text edit
/// indexes the logical input, and the overlay shapes that input independently.
#[cfg(any(target_arch = "wasm32", test))]
fn restore_logical_glyph_slots(value: &str, glyphs: &mut Vec<egui::epaint::text::Glyph>) {
    let Some(template) = glyphs.first().copied() else {
        return;
    };
    if glyphs.iter().map(|glyph| glyph.chr).eq(value.chars()) {
        return;
    }
    glyphs.resize(value.chars().count(), template);
    for (glyph, ch) in glyphs.iter_mut().zip(value.chars()) {
        glyph.chr = ch;
    }
}

/// Match the web run widths used for painting, including characters outside egui's font coverage.
#[cfg(target_arch = "wasm32")]
fn set_web_geometry(
    ctx: &egui::Context,
    galley: &mut egui::Galley,
    style: TextStyle,
    wrap_width: Option<f32>,
) {
    use std::sync::Arc;

    // Use the same fallback-font strut for focused and unfocused RTL single-line inputs.
    let singleline = wrap_width.is_none().then(|| galley.job.clone());
    let sample = if style.resolved_direction().is_rtl() {
        singleline.as_ref().map_or("Mg", |job| job.text.as_str())
    } else {
        "Mg"
    };
    let (line_height, baseline) = text::line_metrics(ctx, sample, style);
    let width_of = |value: &str| text::run_metrics(ctx, value, style).width;
    let mut widest: f32 = 0.0;
    let mut top = 0.0;
    for mut paragraph in std::mem::take(&mut galley.rows) {
        let shaped;
        let value = if let Some(job) = &singleline {
            job.text.as_str()
        } else {
            shaped = paragraph.text();
            shaped.as_str()
        };
        let mut glyphs = std::mem::take(&mut Arc::make_mut(&mut paragraph.row).glyphs);
        if singleline.is_some() {
            restore_logical_glyph_slots(value, &mut glyphs);
        }
        let mut remaining = value;
        let mut glyph_start = 0;
        loop {
            let end = match wrap_width {
                Some(width) if !remaining.is_empty() => {
                    text::wrapped_prefix(remaining, width.max(0.0), true, width_of)
                }
                _ => remaining.len(),
            };
            let (line, rest) = remaining.split_at(end);
            let glyph_start_clamped = glyph_start.min(glyphs.len());
            let glyph_end = (glyph_start_clamped + line.chars().count()).min(glyphs.len());
            let mut placed = paragraph.clone();
            placed.ends_with_newline &= rest.is_empty();
            placed.pos = pos2(0.0, top);
            top += line_height;

            let row = Arc::make_mut(&mut placed.row);
            row.glyphs
                .extend_from_slice(&glyphs[glyph_start_clamped..glyph_end]);
            let row_width =
                layout_grapheme_glyphs(line, &mut row.glyphs, baseline, line_height, width_of);
            row.size = vec2(row_width, line_height);
            widest = widest.max(row_width);
            galley.rows.push(placed);
            if rest.is_empty() {
                break;
            }
            remaining = rest;
            glyph_start = glyph_end;
        }
    }
    galley.rect.max = pos2(widest, top);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Modifiers, OutputCommand, RawInput};

    fn key_press(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn run_frame(
        ctx: &Context,
        id: Id,
        text: &mut String,
        events: Vec<Event>,
        focus: bool,
    ) -> (Response, Vec<OutputCommand>) {
        let theme = Theme::default();
        let mut input = RawInput {
            events,
            focused: true,
            ..Default::default()
        };
        input.screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 100.0)));
        let mut resp = None;
        let mut output = ctx.run_ui(input, |ui| {
            if focus {
                ui.memory_mut(|m| m.request_focus(id));
            }
            resp = Some(ui.add(TextInput::singleline(text, &theme).id(id).width(240.0)));
        });
        output.textures_delta.clear();
        (resp.unwrap(), output.platform_output.commands)
    }

    fn cursor_index(ctx: &Context, id: Id) -> usize {
        TextEditState::load(ctx, id)
            .and_then(|s| s.cursor.char_range())
            .map(|r| r.primary.index.0)
            .unwrap()
    }

    #[test]
    fn web_input_glyph_slots_follow_logical_text_after_shaping() {
        let ctx = Context::default();
        Theme::default().install(&ctx);
        let output = ctx.run_ui(RawInput::default(), |ui| {
            let value = "المظهر 1";
            let galley = ui.fonts_mut(|fonts| {
                fonts.layout_no_wrap(
                    "render".to_owned(),
                    TextStyle::gui(14.0).egui_id(),
                    Color32::BLACK,
                )
            });
            // Model a shaper returning one visual glyph for several logical scalars.
            let mut glyphs = vec![galley.rows[0].glyphs[0]];
            restore_logical_glyph_slots(value, &mut glyphs);
            assert!(glyphs.iter().map(|glyph| glyph.chr).eq(value.chars()));
        });
        output.drop_without_applying_deltas();
    }

    #[test]
    fn grapheme_geometry_keeps_clusters_atomic_for_hit_testing() {
        let ctx = Context::default();
        Theme::default().install(&ctx);
        let style = TextStyle::gui(14.0);

        let text = "a👨‍👩‍👧‍👦e\u{301}مرحبا";
        ctx.run_ui(RawInput::default(), |ui| {
            let job = egui::text::LayoutJob::simple_singleline(
                text.to_owned(),
                style.egui_id(),
                Color32::BLACK,
            );
            let mut galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
            let galley_mut = std::sync::Arc::make_mut(&mut galley);
            let row = std::sync::Arc::make_mut(&mut galley_mut.rows[0].row);

            // Give each grapheme cluster a fixed 10px advance.
            let total = layout_grapheme_glyphs(text, &mut row.glyphs, 12.0, 16.0, |prefix| {
                prefix.graphemes(true).count() as f32 * 10.0
            });
            row.size = vec2(total, 16.0);

            // Emoji cluster occupies scalars 1..8 at x=10..20.
            assert_eq!(row.glyphs[1].pos.x, 10.0);
            assert_eq!(row.glyphs[1].advance_width, 10.0);
            for g in &row.glyphs[2..8] {
                assert_eq!(g.pos.x, 20.0);
                assert_eq!(g.advance_width, 0.0);
            }

            // Combining accent `e\u{301}` occupies scalars 8..10 at x=20..30.
            assert_eq!(row.glyphs[8].pos.x, 20.0);
            assert_eq!(row.glyphs[8].advance_width, 10.0);
            assert_eq!(row.glyphs[9].pos.x, 30.0);
            assert_eq!(row.glyphs[9].advance_width, 0.0);

            // Left half of emoji hits start boundary (1); right half snaps cleanly to end boundary (8).
            let left_hit = row.char_at(12.0).0;
            let right_hit = row.char_at(18.0).0;
            assert_eq!(snap_to_grapheme_boundary(text, left_hit, SnapBias::Right), 1);
            assert_eq!(snap_to_grapheme_boundary(text, right_hit, SnapBias::Right), 8);

            // Left half of `e\u{301}` hits 8; right half snaps to 10.
            let acc_left = row.char_at(22.0).0;
            let acc_right = row.char_at(28.0).0;
            assert_eq!(snap_to_grapheme_boundary(text, acc_left, SnapBias::Right), 8);
            assert_eq!(snap_to_grapheme_boundary(text, acc_right, SnapBias::Right), 10);
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn grapheme_cursor_navigation_and_deletion_handle_emoji_combining_and_bidi() {
        let ctx = Context::default();
        Theme::default().install(&ctx);
        let id = Id::unique("grapheme_input");

        // 1. ZWJ family emoji: `a👨‍👩‍👧‍👦b` (1 + 7 + 1 = 9 scalars, 3 graphemes).
        let mut text = String::from("a👨‍👩‍👧‍👦b");
        run_frame(&ctx, id, &mut text, vec![], true);
        // Move to start, then ArrowRight across 'a', then ArrowRight over entire emoji in 1 press.
        run_frame(&ctx, id, &mut text, vec![key_press(Key::Home)], false);
        assert_eq!(cursor_index(&ctx, id), 0);
        run_frame(&ctx, id, &mut text, vec![key_press(Key::ArrowRight)], false);
        assert_eq!(cursor_index(&ctx, id), 1);
        run_frame(&ctx, id, &mut text, vec![key_press(Key::ArrowRight)], false);
        assert_eq!(cursor_index(&ctx, id), 8);
        // ArrowLeft steps back over entire emoji in 1 press.
        run_frame(&ctx, id, &mut text, vec![key_press(Key::ArrowLeft)], false);
        assert_eq!(cursor_index(&ctx, id), 1);
        // Delete removes entire emoji cluster in 1 press.
        let (resp, _) = run_frame(&ctx, id, &mut text, vec![key_press(Key::Delete)], false);
        assert!(resp.changed());
        assert_eq!(text, "ab");
        assert_eq!(cursor_index(&ctx, id), 1);

        // 2. Combining accent `e\u{301}`: End + Backspace deletes the full 2-scalar cluster.
        let mut accent_text = String::from("cafe\u{301}");
        let id2 = Id::unique("accent_input");
        run_frame(&ctx, id2, &mut accent_text, vec![], true);
        run_frame(
            &ctx,
            id2,
            &mut accent_text,
            vec![key_press(Key::End), key_press(Key::Backspace)],
            false,
        );
        assert_eq!(accent_text, "caf");
        assert_eq!(cursor_index(&ctx, id2), 3);

        // 3. Mixed Arabic + Latin Bidi with Arabic diacritics (fatha `\u{064E}` / sukun `\u{0652}`):
        // End + Backspace removes the full final Arabic letter+diacritic grapheme cluster (`بَ`).
        let mut bidi_text = String::from("hi مَرْحَبَ");
        let id3 = Id::unique("bidi_input");
        run_frame(&ctx, id3, &mut bidi_text, vec![], true);
        run_frame(
            &ctx,
            id3,
            &mut bidi_text,
            vec![key_press(Key::End), key_press(Key::Backspace)],
            false,
        );
        assert_eq!(bidi_text, "hi مَرْحَ");
        // ArrowLeft steps over `حَ` (2 scalars) and then `رْ` (2 scalars) in one press each.
        let end_idx = cursor_index(&ctx, id3);
        run_frame(&ctx, id3, &mut bidi_text, vec![key_press(Key::ArrowLeft)], false);
        let after_ha = cursor_index(&ctx, id3);
        assert_eq!(end_idx - after_ha, 2);
        run_frame(&ctx, id3, &mut bidi_text, vec![key_press(Key::ArrowLeft)], false);
        let after_ra = cursor_index(&ctx, id3);
        assert_eq!(after_ha - after_ra, 2);
    }

    #[test]
    fn ime_escape_and_cancel_events_preserve_base_text() {
        let ctx = Context::default();
        Theme::default().install(&ctx);

        // Case 1: Type "base", start IME preedit "てすと", press Escape -> restores "base",
        // consumes Escape, and keeps focus.
        let id1 = Id::unique("ime_escape");
        let mut text1 = String::from("base");
        run_frame(&ctx, id1, &mut text1, vec![], true);
        run_frame(&ctx, id1, &mut text1, vec![key_press(Key::End)], false);
        run_frame(
            &ctx,
            id1,
            &mut text1,
            vec![Event::Ime(ImeEvent::Preedit {
                text: "てすと".to_owned(),
                active_range_chars: Some(3..3),
            })],
            false,
        );
        assert_eq!(text1, "baseてすと");

        let (resp, _) = run_frame(&ctx, id1, &mut text1, vec![key_press(Key::Escape)], false);
        assert_eq!(text1, "base");
        assert!(resp.has_focus());
        assert_eq!(cursor_index(&ctx, id1), 4);
        // Escape was consumed by IME cancellation and not left in ctx events.
        assert!(!ctx.input(|i| i.key_pressed(Key::Escape)));

        // Case 2: Preedit("") cancels composition while preserving "base".
        let id2 = Id::unique("ime_empty_preedit");
        let mut text2 = String::from("base");
        run_frame(&ctx, id2, &mut text2, vec![], true);
        run_frame(&ctx, id2, &mut text2, vec![key_press(Key::End)], false);
        run_frame(
            &ctx,
            id2,
            &mut text2,
            vec![Event::Ime(ImeEvent::Preedit {
                text: "てすと".to_owned(),
                active_range_chars: Some(3..3),
            })],
            false,
        );
        run_frame(
            &ctx,
            id2,
            &mut text2,
            vec![Event::Ime(ImeEvent::Preedit {
                text: String::new(),
                active_range_chars: None,
            })],
            false,
        );
        assert_eq!(text2, "base");
        assert_eq!(cursor_index(&ctx, id2), 4);

        // Case 3: ImeEvent::Disabled cancels composition while preserving "base".
        let id3 = Id::unique("ime_disabled");
        let mut text3 = String::from("base");
        run_frame(&ctx, id3, &mut text3, vec![], true);
        run_frame(&ctx, id3, &mut text3, vec![key_press(Key::End)], false);
        run_frame(
            &ctx,
            id3,
            &mut text3,
            vec![Event::Ime(ImeEvent::Preedit {
                text: "てすと".to_owned(),
                active_range_chars: Some(3..3),
            })],
            false,
        );
        #[expect(deprecated)]
        run_frame(&ctx, id3, &mut text3, vec![Event::Ime(ImeEvent::Disabled)], false);
        assert_eq!(text3, "base");
        assert_eq!(cursor_index(&ctx, id3), 4);

        // Case 4: ImeEvent::Commit("テスト") commits cleanly on top of "base",
        // and ImeEvent::Commit("") cancels cleanly back to "base".
        let id4 = Id::unique("ime_commit");
        let mut text4 = String::from("base");
        run_frame(&ctx, id4, &mut text4, vec![], true);
        run_frame(&ctx, id4, &mut text4, vec![key_press(Key::End)], false);
        run_frame(
            &ctx,
            id4,
            &mut text4,
            vec![Event::Ime(ImeEvent::Preedit {
                text: "てすと".to_owned(),
                active_range_chars: Some(3..3),
            })],
            false,
        );
        run_frame(
            &ctx,
            id4,
            &mut text4,
            vec![Event::Ime(ImeEvent::Commit("テスト".to_owned()))],
            false,
        );
        assert_eq!(text4, "baseテスト");
        assert_eq!(cursor_index(&ctx, id4), 7);

        // Case 5: Event::Copy while IME preedit is active copies full buffer ("baseてすと"),
        // not only the preedit slice ("てすと").
        let id5 = Id::unique("ime_copy");
        let mut text5 = String::from("base");
        run_frame(&ctx, id5, &mut text5, vec![], true);
        run_frame(&ctx, id5, &mut text5, vec![key_press(Key::End)], false);
        run_frame(
            &ctx,
            id5,
            &mut text5,
            vec![Event::Ime(ImeEvent::Preedit {
                text: "てすと".to_owned(),
                active_range_chars: Some(3..3),
            })],
            false,
        );
        let (_, commands) = run_frame(&ctx, id5, &mut text5, vec![Event::Copy], false);
        let copied = commands.iter().find_map(|cmd| match cmd {
            OutputCommand::CopyText(s) => Some(s.as_str()),
            _ => None,
        });
        assert_eq!(copied, Some("baseてすと"));
    }
}
