//! エディターの外枠。配置、ファイル操作、ショートカット、再生時計をつなぐ。

use egui::{
    Align2, Color32, CursorIcon, Key, Layout as EguiLayout, Rect, Sense, Shape, Stroke, Ui,
    UiBuilder, pos2, vec2,
};
use rw_theme::{Accent, Mode, TextInput, Theme, text::TextStyle};

mod sample;

use crate::{
    archive::{ArchiveFormat, EzFileFormat},
    audio::AppAudio,
    chrome::{self, BarIcon, EditorMenu, MenuAction, MenuRow},
    costumes_panel::{CostumesPanel, LeftTab, install_paint_fonts, is_costume_file_name},
    document::{Document, Swap},
    export::Exporter,
    files::{FileEvent, Files, Loaded, Saved, is_project_name},
    layout::{self, Layout},
    panels::{BlocksPanel, CurvePanel, Panel, PanelContext, StagePanel, TimelinePanel},
    shortcuts,
    sound_panel::SoundPanel,
    text,
    transport::{Clock, Transport},
};

const LAYOUT_KEY: &str = "ez-app/layout";
const DARK_KEY: &str = "ez-app/dark";
const VOLUME_KEY: &str = "ez-app/volume";
const MUTED_KEY: &str = "ez-app/muted";
const APP_TITLE: &str = concat!(
    "1zengine v",
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR"),
    " BETA"
);

struct EguiClock {
    now: f64,
    audio_position: Option<f64>,
}

impl Clock for EguiClock {
    fn now(&self) -> f64 {
        self.now
    }

    fn audio_position(&self) -> Option<f64> {
        self.audio_position
    }
}

enum PendingOpen {
    File(Loaded),
    Sample,
}

/// お知らせを出しておく秒数。
const STATUS_SECONDS: f64 = 6.0;

/// 下の帯に出すお知らせ。
struct Status {
    text: String,
    /// 保存や読み込みの失敗は、時間では消さず、次に成功するまで残す。
    sticky: bool,
    /// 最初に描いた時刻。設定する所では時刻を持っていないので、描くときに決める。
    shown_at: Option<f64>,
}

impl Status {
    fn failure(text: String) -> Self {
        Self {
            text,
            sticky: true,
            shown_at: None,
        }
    }
}

impl From<String> for Status {
    fn from(text: String) -> Self {
        Self {
            text,
            sticky: false,
            shown_at: None,
        }
    }
}

impl From<&str> for Status {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

pub struct EditorApp {
    document: Document,
    transport: Transport,
    audio: AppAudio,
    files: Files,
    exporter: Exporter,
    archive: Box<dyn ArchiveFormat>,
    blocks_panel: Box<dyn Panel>,
    costumes_panel: CostumesPanel,
    sound_panel: SoundPanel,
    left_tab: LeftTab,
    costume_drops: Vec<egui::DroppedFileHandle>,
    sound_drops: Vec<egui::DroppedFileHandle>,
    stage_panel: Box<dyn Panel>,
    curve_panel: Box<dyn Panel>,
    timeline_panel: Box<dyn Panel>,
    layout: Layout,
    theme: Theme,
    dark: bool,
    selected_block: Option<ez_core::BlockId>,
    selected_time_arg: Option<(ez_core::BlockId, usize)>,
    timeline_reveal: Option<ez_timeline::TrackId>,
    document_generation: u64,
    status: Option<Status>,
    pending_open: Option<PendingOpen>,
    volume: f32,
    muted: bool,
    timeline_scrubbing: bool,
    open_menu: Option<EditorMenu>,
}

fn install_editor_language() {
    rw_i18n::init_locale_code("en");
}

impl EditorApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        install_editor_language();
        install_paint_fonts();
        let layout: Layout = cc
            .storage
            .and_then(|storage| eframe::get_value::<Layout>(storage, LAYOUT_KEY))
            .unwrap_or_default()
            .sanitized();
        let detected = Theme::detect(&cc.egui_ctx);
        let detected_dark = detected.mode == Mode::Dark;
        let detected_blocks = detected.blocks;
        let dark = cc
            .storage
            .and_then(|storage| eframe::get_value::<bool>(storage, DARK_KEY))
            .unwrap_or(detected_dark);
        let volume = cc
            .storage
            .and_then(|storage| eframe::get_value::<f32>(storage, VOLUME_KEY))
            .unwrap_or(100.0)
            .clamp(0.0, 100.0);
        let muted = cc
            .storage
            .and_then(|storage| eframe::get_value::<bool>(storage, MUTED_KEY))
            .unwrap_or(false);
        let mut audio = AppAudio::new(cc.egui_ctx.clone());
        audio.set_output_volume(volume, muted);
        let theme = Theme::new(
            if dark { Mode::Dark } else { Mode::Light },
            Accent::Blue,
            detected_blocks,
        );
        theme.install(&cc.egui_ctx);
        cc.egui_ctx.options_mut(|options| {
            options.input_options.max_click_duration = 2.0;
        });
        let (sample_project, sample_assets) = sample::project_assets();
        let stage_panel = StagePanel::new(
            cc.wgpu_render_state
                .as_ref()
                .map(|state| state.target_format),
        );
        let vm_shared = stage_panel.vm_shared();

        Self {
            document: Document::new(sample_project, sample_assets, None),
            transport: Transport::default(),
            audio,
            files: Files::default(),
            exporter: Exporter::default(),
            archive: Box::new(EzFileFormat),
            blocks_panel: Box::new(BlocksPanel::with_vm_shared(
                cc.wgpu_render_state
                    .as_ref()
                    .map(|state| state.target_format),
                vm_shared,
            )),
            costumes_panel: CostumesPanel::default(),
            sound_panel: SoundPanel::default(),
            left_tab: LeftTab::Code,
            costume_drops: Vec::new(),
            sound_drops: Vec::new(),
            stage_panel: Box::new(stage_panel),
            curve_panel: Box::new(CurvePanel::default()),
            timeline_panel: Box::new(TimelinePanel::default()),
            layout,
            theme,
            dark,
            selected_block: None,
            selected_time_arg: None,
            timeline_reveal: None,
            document_generation: 0,
            status: None,
            pending_open: None,
            volume,
            muted,
            timeline_scrubbing: false,
            open_menu: None,
        }
    }

    /// ファイル形式を、描画や入力の実装から切り離す。
    pub fn set_archive_format(&mut self, archive: Box<dyn ArchiveFormat>) {
        self.archive = archive;
    }

    fn end_seconds(&self) -> f64 {
        let timeline = &self.document.project().timeline;
        timeline.beat_to_seconds(timeline.end).max(0.0)
    }

    fn project_file_name(&self) -> String {
        if let Some(path) = self.document.path()
            && let Some(name) = path.file_name()
        {
            return name.to_string_lossy().into_owned();
        }
        let mut name = self.document.display_name().to_owned();
        if !is_project_name(&name) {
            name.push_str(".1z");
        }
        name
    }

    fn sb3_file_name(&self) -> String {
        let name = self.project_file_name();
        if is_project_name(&name) {
            format!("{}sb3", &name[..name.len() - 2])
        } else {
            format!("{name}.sb3")
        }
    }

    fn start_export(&mut self, ctx: &egui::Context) {
        self.document.end_group();
        let file_name = self.sb3_file_name();
        self.exporter.start(
            self.document.project(),
            self.document.assets(),
            &file_name,
            ctx,
        );
    }

    fn load_project(&mut self, loaded: Loaded) {
        self.costumes_panel.leave(&mut self.document);
        self.sound_panel.stop_preview();
        match self.archive.read(&loaded.bytes) {
            Ok(archive) => {
                self.document = Document::new(archive.project, archive.assets, loaded.path);
                self.transport = Transport::default();
                self.selected_block = None;
                self.selected_time_arg = None;
                self.timeline_reveal = None;
                self.document_generation = self.document_generation.wrapping_add(1);
                self.status = None;
            }
            Err(error) => self.status = Some(Status::failure(error)),
        }
    }

    fn load_sample(&mut self) {
        self.costumes_panel.leave(&mut self.document);
        let (project, assets) = sample::project_assets();
        self.document = Document::new(project, assets, None);
        self.transport = Transport::default();
        self.selected_block = None;
        self.selected_time_arg = None;
        self.timeline_reveal = None;
        self.document_generation = self.document_generation.wrapping_add(1);
        self.status = None;
    }

    fn request_sample(&mut self) {
        if self.pending_open.is_some() {
            return;
        }
        if self.document.is_dirty() {
            self.pending_open = Some(PendingOpen::Sample);
        } else {
            self.load_sample();
        }
    }

    fn handle_file_events(&mut self) {
        for event in self.files.take_events() {
            match event {
                FileEvent::Loaded(loaded) => {
                    self.clear_notice();
                    if !is_project_name(&loaded.name) {
                        self.status = Some("Only .1z files can be opened".into());
                        continue;
                    }
                    if self.pending_open.is_some() {
                        self.status = Some("Finish the open confirmation first".into());
                    } else if self.document.is_dirty() {
                        self.pending_open = Some(PendingOpen::File(loaded));
                    } else {
                        self.load_project(loaded);
                    }
                }
                FileEvent::Failed(error) => self.status = Some(Status::failure(error)),
                FileEvent::Rejected(notice) => self.status = Some(notice.into()),
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input_mut(|input| std::mem::take(&mut input.raw.dropped_files));
        if dropped.is_empty() {
            return;
        }
        // 新しく落とした時点で、前のお知らせは役目を終える。受け付けられなければ下で出し直す。
        self.clear_notice();
        let project = dropped.iter().position(|file| {
            file.path()
                .file_name()
                .is_some_and(|name| is_project_name(&name.to_string_lossy()))
        });
        if let Some(index) = project {
            let file = dropped
                .into_iter()
                .nth(index)
                .expect("index is within the checked range");
            self.files.drop_open(vec![file], ctx);
            return;
        }
        if self.left_tab == LeftTab::Costumes {
            let mut rejected = false;
            for file in dropped {
                let name = file
                    .path()
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if is_costume_file_name(&name) {
                    self.costume_drops.push(file);
                } else {
                    rejected = true;
                }
            }
            if rejected {
                self.status = Some("Only SVG, PNG, and JPEG files can be added to costumes".into());
            }
        } else if self.left_tab == LeftTab::Sounds {
            let mut rejected = false;
            for file in dropped {
                let name = file
                    .path()
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let lower = name.to_ascii_lowercase();
                if lower.ends_with(".wav") || lower.ends_with(".mp3") {
                    self.sound_drops.push(file);
                } else {
                    rejected = true;
                }
            }
            if rejected {
                self.status = Some("Only WAV and MP3 files can be added as sounds".into());
            }
        } else {
            self.files.drop_open(dropped, ctx);
        }
    }

    fn request_open(&self, ctx: &egui::Context) {
        self.files.request_open(ctx);
    }

    fn save_document(&mut self, ask: bool) {
        self.document.end_group();
        let bytes = match self
            .archive
            .write(self.document.project(), self.document.assets())
        {
            Ok(bytes) => bytes,
            Err(error) => {
                self.status = Some(Status::failure(error));
                return;
            }
        };
        let name = self.project_file_name();
        match self.files.save(&name, &bytes, self.document.path(), ask) {
            Ok(Saved::Path(path)) => {
                self.document.set_path(Some(path));
                self.document.mark_saved();
                self.status = None;
            }
            Ok(Saved::Downloaded) => {
                self.document.mark_saved();
                self.status = None;
            }
            Ok(Saved::Cancelled) => {}
            Err(error) => self.status = Some(Status::failure(error)),
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let actions = shortcuts::consume(ctx, self.left_tab == LeftTab::Costumes);
        let end_seconds = self.end_seconds();
        if actions.toggle_play {
            self.transport.toggle(end_seconds);
            if self.transport.is_playing() {
                self.audio.resume();
            }
        }
        if actions.undo {
            self.document.undo();
            self.costumes_panel.reload_paint();
        }
        if actions.redo {
            self.document.redo();
            self.costumes_panel.reload_paint();
        }
        if actions.save || actions.save_as {
            self.save_document(actions.save_as);
        }
        if actions.open {
            self.request_open(ctx);
        }
        if actions.home {
            self.transport.stop();
            self.transport.seek(0.0);
        }
        if actions.frame_steps != 0 || actions.beat_steps != 0 {
            let project = self.document.project();
            let fps = project.stage.fps;
            let frame_seconds = if fps.is_finite() && fps > 0.0 {
                1.0 / fps
            } else {
                1.0 / 60.0
            };
            let bpm = project.timeline.bpm;
            let beat_seconds = if bpm.is_finite() && bpm > 0.0 {
                60.0 / bpm
            } else {
                0.5
            };
            let delta = f64::from(actions.frame_steps) * frame_seconds
                + f64::from(actions.beat_steps) * beat_seconds;
            let next = (self.transport.seconds() + delta).clamp(0.0, end_seconds);
            self.transport.seek(next);
        }
    }

    fn toggle_theme(&mut self, ctx: &egui::Context) {
        self.dark = !self.dark;
        self.theme = Theme::new(
            if self.dark { Mode::Dark } else { Mode::Light },
            self.theme.accent,
            self.theme.blocks,
        );
        self.theme.apply(ctx);
    }

    fn menu_button(ui: &mut Ui, label: &str, enabled: bool, theme: &Theme) -> egui::Response {
        let width = text::width(ui.ctx(), label, text::NORMAL, true) + 18.0;
        let (rect, response) = ui.allocate_exact_size(vec2(width.max(34.0), 24.0), Sense::click());
        if enabled && response.hovered() {
            ui.painter()
                .rect_filled(rect, 3.0, theme.ui_black_transparent);
        }
        text::paint(
            ui.painter(),
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            text::NORMAL,
            true,
            if enabled {
                theme.menu_bar_foreground
            } else {
                theme.text_primary_transparent
            },
        );
        response
    }

    fn menu_label(ui: &mut Ui, value: &str, theme: &Theme) {
        let width = text::width(ui.ctx(), value, text::NORMAL, false) + 4.0;
        Self::menu_label_width(ui, value, width, theme);
    }

    fn menu_label_width(ui: &mut Ui, value: &str, width: f32, theme: &Theme) {
        let (rect, _) = ui.allocate_exact_size(vec2(width.max(0.0), 20.0), Sense::hover());
        let value = Self::fit_text(ui.ctx(), value, width - 4.0, text::NORMAL, false);
        if value.is_empty() {
            return;
        }
        text::paint(
            ui.painter(),
            pos2(rect.left(), rect.center().y),
            Align2::LEFT_CENTER,
            &value,
            text::NORMAL,
            false,
            theme.menu_bar_foreground,
        );
    }

    fn mute_button(ui: &mut Ui, muted: bool, theme: &Theme) -> egui::Response {
        let label = if muted { "Unmute" } else { "Mute" };
        let (rect, response) = ui.allocate_exact_size(vec2(34.0, 24.0), Sense::click());
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, 3.0, theme.ui_black_transparent);
        }
        let color = theme.menu_bar_foreground;
        let stroke = Stroke::new(1.3, color);
        let x = rect.left() + 14.0;
        let y = rect.center().y;
        ui.painter().add(Shape::line(
            vec![
                pos2(x - 5.0, y - 2.5),
                pos2(x - 2.0, y - 2.5),
                pos2(x + 2.0, y - 6.0),
                pos2(x + 2.0, y + 6.0),
                pos2(x - 2.0, y + 2.5),
                pos2(x - 5.0, y + 2.5),
                pos2(x - 5.0, y - 2.5),
            ],
            stroke,
        ));
        if muted {
            ui.painter().line_segment(
                [pos2(x + 4.0, y - 5.0), pos2(x + 10.0, y + 5.0)],
                Stroke::new(1.5, color),
            );
        } else {
            ui.painter().add(Shape::line(
                vec![
                    pos2(x + 4.0, y - 3.5),
                    pos2(x + 6.0, y),
                    pos2(x + 4.0, y + 3.5),
                ],
                stroke,
            ));
            ui.painter().add(Shape::line(
                vec![
                    pos2(x + 7.0, y - 5.0),
                    pos2(x + 10.0, y),
                    pos2(x + 7.0, y + 5.0),
                ],
                stroke,
            ));
        }
        response.on_hover_text(label)
    }

    fn volume_slider(ui: &mut Ui, volume: &mut f32, width: f32, theme: &Theme) -> bool {
        let (rect, response) = ui.allocate_exact_size(
            vec2(width.clamp(64.0, 108.0), 20.0),
            Sense::click_and_drag(),
        );
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let track_left = rect.left() + 5.0;
        let track_right = rect.right() - 33.0;
        let track_width = (track_right - track_left).max(1.0);
        let mut changed = false;
        if response.is_pointer_button_down_on()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let next = (((pos.x - track_left) / track_width) * 100.0)
                .round()
                .clamp(0.0, 100.0);
            if next != *volume {
                *volume = next;
                changed = true;
            }
        }

        let center_y = rect.center().y;
        let ratio = (*volume / 100.0).clamp(0.0, 1.0);
        let track = Rect::from_min_max(
            pos2(track_left, center_y - 2.0),
            pos2(track_right, center_y + 2.0),
        );
        ui.painter()
            .rect_filled(track, 2.0, theme.menu_bar_foreground.gamma_multiply(0.35));
        let handle_x = track_left + track_width * ratio;
        if ratio > 0.0 {
            ui.painter().rect_filled(
                Rect::from_min_max(
                    track.min,
                    pos2(handle_x.max(track_left + 1.0), track.bottom()),
                ),
                2.0,
                theme.menu_bar_foreground.gamma_multiply(0.78),
            );
        }
        ui.painter()
            .circle_filled(pos2(handle_x, center_y), 4.5, theme.menu_bar_foreground);
        ui.painter().circle_stroke(
            pos2(handle_x, center_y),
            4.5,
            Stroke::new(1.0, theme.ui_black_transparent),
        );
        text::paint(
            ui.painter(),
            pos2(rect.right() - 3.0, center_y),
            Align2::RIGHT_CENTER,
            &format!("{:.0}%", *volume),
            text::SMALL,
            false,
            theme.menu_bar_foreground,
        );
        changed
    }

    fn title_input_ui(&mut self, ui: &mut Ui, rect: Rect) {
        if rect.width() < 24.0 || rect.height() < 20.0 {
            return;
        }
        const TITLE_GROUP: u64 = 3;
        fn project_name(project: &mut ez_core::Project) -> &mut String {
            &mut project.name
        }

        let id = egui::Id::unique("ez_menu_title");
        let input_h = 32.0_f32.min(rect.height() - 4.0).max(20.0);
        let input_rect = Rect::from_center_size(rect.center(), vec2(rect.width(), input_h));
        let focused = ui.memory(|memory| memory.has_focus(id));
        let hovered = ui
            .input(|input| input.pointer.hover_pos())
            .is_some_and(|pos| input_rect.contains(pos));
        let background = if focused {
            self.theme.ui_white
        } else if hovered {
            self.theme.project_title_hover
        } else {
            self.theme.project_title_inactive
        };
        if focused {
            ui.painter()
                .rect_filled(input_rect.expand(4.0), 8.0, Color32::from_white_alpha(64));
        }
        ui.painter()
            .rect_filled(input_rect.shrink(1.0), 3.0, background);
        ui.painter().rect_stroke(
            input_rect,
            4.0,
            Stroke::new(1.0, self.theme.ui_black_transparent),
            egui::StrokeKind::Inside,
        );

        let content = input_rect.shrink2(vec2(9.0, 6.0));
        if !content.is_positive() {
            return;
        }
        let text_color = if focused {
            self.theme.text_primary
        } else {
            self.theme.menu_bar_foreground
        };
        let mut title = self.document.project().name.clone();
        let input = TextInput::unframed(
            &mut title,
            content,
            TextStyle::gui(0.8 * rw_theme::REM).bold(),
            text_color,
        )
        .id(id)
        .hint_text("Untitled")
        .hint_color(self.theme.ui_white_dim)
        .hint_when_focused()
        .char_limit(100);
        let input = if focused {
            input.background(self.theme.ui_white)
        } else {
            input
        };
        let response = ui.add(input);
        if response.changed() {
            self.document
                .edit_grouped(TITLE_GROUP, Swap::new(project_name, title));
        }
        if response.lost_focus() {
            self.document.end_group();
        }
    }

    fn menu_ui(&mut self, ui: &mut Ui, rect: Rect) {
        let theme = self.theme.clone();
        ui.painter()
            .rect_filled(rect, 0.0, theme.menu_bar_background);
        if let Some(gradient) = theme.menu_bar_background_image {
            gradient.paint(ui.painter(), rect);
        }
        ui.painter().line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            Stroke::new(1.0, theme.ui_black_transparent),
        );

        let can_undo = self.document.can_undo();
        let can_redo = self.document.can_redo();
        let export_busy = self.exporter.is_busy();
        let mut open = false;
        let mut open_sample = false;
        let mut save = false;
        let mut export = false;
        let mut undo = false;
        let mut redo = false;
        let mut go_start = false;
        let mut toggle_theme = false;
        let mut volume = self.volume;
        let mut volume_changed = false;
        let mut toggle_mute = false;
        let mut just_opened = false;
        let mut settings_anchor = None;
        let mut file_anchor = None;
        let mut edit_anchor = None;

        let right_rect = ui
            .scope_builder(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(EguiLayout::right_to_left(egui::Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(8.0);
                    if self.document.is_dirty()
                        && Self::menu_button(ui, "Save to your computer", true, &theme).clicked()
                    {
                        save = true;
                    }
                    ui.add_space(8.0);
                    if Self::mute_button(ui, self.muted, &theme).clicked() {
                        toggle_mute = true;
                    }
                    ui.add_space(8.0);
                    let slider_width = if rect.width() < 900.0 { 76.0 } else { 108.0 };
                    if Self::volume_slider(ui, &mut volume, slider_width, &theme) {
                        volume_changed = true;
                    }
                    ui.add_space(8.0);
                    Self::menu_label(ui, "Volume", &theme);
                },
            )
            .response
            .rect;
        let left_right = (right_rect.left() - 8.0).max(rect.left());
        let left_rect = Rect::from_min_max(rect.min, pos2(left_right, rect.bottom()));

        ui.scope_builder(
            UiBuilder::new()
                .max_rect(left_rect)
                .layout(EguiLayout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let menu_items = [
                    (EditorMenu::Settings, BarIcon::Settings, "Settings"),
                    (EditorMenu::File, BarIcon::File, "File"),
                    (EditorMenu::Edit, BarIcon::Edit, "Edit"),
                ];
                ui.add_space(6.0);
                for (menu, icon, label) in menu_items {
                    let width = chrome::bar_item_width(ui.ctx(), label);
                    if ui.available_width() < width {
                        break;
                    }
                    let (item_rect, response) =
                        ui.allocate_exact_size(vec2(width, left_rect.height()), Sense::click());
                    let open_item = self.open_menu == Some(menu);
                    chrome::paint_bar_item(
                        ui, &response, item_rect, icon, label, open_item, &theme,
                    );
                    if response.clicked() {
                        if open_item {
                            self.open_menu = None;
                        } else {
                            self.open_menu = Some(menu);
                            just_opened = true;
                        }
                    }
                    match menu {
                        EditorMenu::Settings => settings_anchor = Some(item_rect),
                        EditorMenu::File => file_anchor = Some(item_rect),
                        EditorMenu::Edit => edit_anchor = Some(item_rect),
                    }
                    ui.add_space(chrome::SPACE);
                }

                let divider_h = chrome::DIVIDER_HEIGHT.min(left_rect.height() - 8.0);
                if divider_h > 0.0 && ui.available_width() > 1.0 {
                    let (divider_rect, _) =
                        ui.allocate_exact_size(vec2(1.0, divider_h), Sense::hover());
                    for shape in egui::Shape::dashed_line(
                        &[divider_rect.center_top(), divider_rect.center_bottom()],
                        Stroke::new(1.0, theme.ui_black_transparent),
                        3.0,
                        2.0,
                    ) {
                        ui.painter().add(shape);
                    }
                    ui.add_space(chrome::SPACE);
                }

                let title_width = ui.available_width().min(12.0 * rw_theme::REM);
                if title_width >= 12.0 {
                    let (title_rect, _) = ui
                        .allocate_exact_size(vec2(title_width, left_rect.height()), Sense::hover());
                    self.title_input_ui(ui, title_rect);
                }
            },
        );

        if self.open_menu.is_some() && ui.input(|input| input.key_pressed(Key::Escape)) {
            self.open_menu = None;
        }
        if let Some(menu) = self.open_menu {
            let anchor = match menu {
                EditorMenu::Settings => settings_anchor,
                EditorMenu::File => file_anchor,
                EditorMenu::Edit => edit_anchor,
            };
            if let Some(anchor) = anchor {
                let rows = match menu {
                    EditorMenu::Settings => vec![
                        MenuRow::new(APP_TITLE, MenuAction::Version, false),
                        MenuRow::new(
                            if self.dark {
                                "Switch To Light Mode"
                            } else {
                                "Switch To Dark Mode"
                            },
                            MenuAction::ToggleTheme,
                            true,
                        )
                        .section(),
                    ],
                    EditorMenu::File => vec![
                        MenuRow::new("Load from your computer", MenuAction::Open, true),
                        MenuRow::new("Open sample", MenuAction::OpenSample, true),
                        MenuRow::new("Save to your computer", MenuAction::Save, true),
                        MenuRow::new(
                            if export_busy {
                                "Exporting .sb3"
                            } else {
                                "Export as .sb3"
                            },
                            MenuAction::Export,
                            !export_busy,
                        )
                        .section(),
                    ],
                    EditorMenu::Edit => vec![
                        MenuRow::new("Undo", MenuAction::Undo, can_undo),
                        MenuRow::new("Redo", MenuAction::Redo, can_redo),
                        MenuRow::new("Go to start", MenuAction::GoStart, true).section(),
                    ],
                };
                let outcome = chrome::show_dropdown(ui.ctx(), menu, anchor, &rows, &theme);
                if let Some(action) = outcome.clicked {
                    match action {
                        MenuAction::Open => open = true,
                        MenuAction::OpenSample => open_sample = true,
                        MenuAction::Save => save = true,
                        MenuAction::Export => export = true,
                        MenuAction::Undo => undo = can_undo,
                        MenuAction::Redo => redo = can_redo,
                        MenuAction::GoStart => go_start = true,
                        MenuAction::ToggleTheme => toggle_theme = true,
                        MenuAction::Version => {}
                    }
                    self.open_menu = None;
                } else {
                    let clicked = ui.input(|input| input.pointer.any_click());
                    let click_pos = ui.input(|input| input.pointer.interact_pos());
                    let inside = click_pos.is_some_and(|pos| {
                        outcome.rect.contains(pos)
                            || settings_anchor.is_some_and(|rect| rect.contains(pos))
                            || file_anchor.is_some_and(|rect| rect.contains(pos))
                            || edit_anchor.is_some_and(|rect| rect.contains(pos))
                    });
                    if clicked && !just_opened && !inside {
                        self.open_menu = None;
                    }
                }
            } else {
                self.open_menu = None;
            }
        }

        if open {
            self.request_open(ui.ctx());
        }
        if open_sample {
            self.request_sample();
        }
        if save {
            self.save_document(false);
        }
        if export {
            self.start_export(ui.ctx());
        }
        if undo {
            self.document.undo();
            self.costumes_panel.reload_paint();
        }
        if redo {
            self.document.redo();
            self.costumes_panel.reload_paint();
        }
        if go_start {
            self.transport.stop();
            self.transport.seek(0.0);
        }
        if toggle_theme {
            self.toggle_theme(ui.ctx());
        }
        if toggle_mute {
            self.muted = !self.muted;
        }
        if volume_changed {
            self.volume = volume.clamp(0.0, 100.0);
        }
        if toggle_mute || volume_changed {
            self.audio.set_output_volume(self.volume, self.muted);
        }
    }

    fn dialog_button(ui: &mut Ui, rect: Rect, label: &str, primary: bool, theme: &Theme) -> bool {
        let response = ui.allocate_rect(rect, Sense::click());
        let fill = if primary {
            theme.looks_transparent
        } else if response.hovered() {
            theme.ui_tertiary
        } else {
            theme.input_background
        };
        ui.painter().rect(
            rect,
            4.0,
            fill,
            Stroke::new(
                if primary { 1.5 } else { 1.0 },
                if primary {
                    theme.looks_secondary
                } else {
                    theme.ui_black_transparent
                },
            ),
            egui::StrokeKind::Inside,
        );
        text::paint(
            ui.painter(),
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            text::NORMAL,
            primary,
            theme.text_primary,
        );
        response.clicked()
    }

    fn open_confirm_ui(&mut self, ui: &mut Ui, full: Rect) {
        if self.pending_open.is_none() {
            return;
        }
        ui.allocate_rect(full, Sense::click());
        ui.painter()
            .rect_filled(full, 0.0, Color32::from_black_alpha(70));

        let cancel_w = text::width(ui.ctx(), "Cancel", text::NORMAL, false) + 24.0;
        let open_w = text::width(ui.ctx(), "Discard and open", text::NORMAL, true) + 24.0;
        let width = (cancel_w + open_w + 26.0)
            .max(292.0)
            .min((full.width() - 16.0).max(220.0));
        let height = 86.0;
        let dialog = Rect::from_center_size(full.center(), vec2(width, height));
        ui.painter().rect(
            dialog,
            5.0,
            self.theme.ui_secondary,
            Stroke::new(1.0, self.theme.ui_black_transparent),
            egui::StrokeKind::Inside,
        );
        text::paint(
            ui.painter(),
            pos2(dialog.left() + 14.0, dialog.top() + 23.0),
            Align2::LEFT_CENTER,
            "You have unsaved changes",
            text::NORMAL,
            true,
            self.theme.text_primary,
        );

        let open = Rect::from_min_size(
            pos2(dialog.right() - 10.0 - open_w, dialog.bottom() - 36.0),
            vec2(open_w, 24.0),
        );
        let cancel = Rect::from_min_size(
            pos2(open.left() - 8.0 - cancel_w, dialog.bottom() - 36.0),
            vec2(cancel_w, 24.0),
        );
        let cancel_clicked = Self::dialog_button(ui, cancel, "Cancel", false, &self.theme);
        let open_clicked = Self::dialog_button(ui, open, "Discard and open", true, &self.theme);
        let escape = ui.input(|input| input.key_pressed(Key::Escape));
        if cancel_clicked || escape {
            self.pending_open = None;
        } else if open_clicked {
            match self.pending_open.take() {
                Some(PendingOpen::File(loaded)) => self.load_project(loaded),
                Some(PendingOpen::Sample) => self.load_sample(),
                None => {}
            }
        }
    }

    fn stage_control_button(
        ui: &mut Ui,
        id: &'static str,
        rect: Rect,
        active: bool,
        theme: &Theme,
    ) -> egui::Response {
        let response = ui.interact(rect, ui.scope_id().with(id), Sense::click());
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if active {
            ui.painter().rect_filled(rect, 4.0, theme.looks_transparent);
        } else if response.hovered() {
            ui.painter()
                .rect_filled(rect, 4.0, theme.looks_light_transparent);
        }
        response
    }

    fn stage_header_ui(&mut self, ui: &mut Ui, rect: Rect) {
        if !rect.is_positive() {
            return;
        }
        let theme = self.theme.clone();
        ui.painter().rect_filled(rect, 0.0, theme.ui_primary);

        // green-flag.css / stop-all.css: 2rem = 32px、padding 0.375rem = 6px。
        let size = 32.0_f32.min(rect.height() - 8.0).max(20.0);
        let y = rect.center().y - size * 0.5;
        let mut x = rect.left() + chrome::SPACE;
        let flag = Rect::from_min_size(pos2(x, y), vec2(size, size));
        x += size;
        let pause = Rect::from_min_size(pos2(x, y), vec2(size, size));
        x += size;
        let stop = Rect::from_min_size(pos2(x, y), vec2(size, size));
        x += size + chrome::SPACE;

        let playing = self.transport.is_playing();
        let flag_response =
            Self::stage_control_button(ui, "stage-green-flag", flag, playing, &theme)
                .on_hover_text("Play from start");
        chrome::paint_stage_icon(ui, chrome::StageIcon::GreenFlag, flag.shrink(6.0), None);
        let stop_response = Self::stage_control_button(ui, "stage-stop-all", stop, playing, &theme)
            .on_hover_text("Stop");
        let stop_tint = (!playing).then(|| Color32::from_white_alpha(128));
        chrome::paint_stage_icon(ui, chrome::StageIcon::StopAll, stop.shrink(6.0), stop_tint);
        let pause_response = Self::stage_control_button(ui, "stage-pause", pause, false, &theme)
            .on_hover_text(if playing {
                "Pause"
            } else {
                "Play from current position"
            });
        chrome::paint_stage_icon(
            ui,
            if playing {
                chrome::StageIcon::Pause
            } else {
                chrome::StageIcon::Play
            },
            pause.shrink(6.0),
            None,
        );

        // 右端の110pxは画質ドロップダウン用に空けておく。
        if x + 140.0 <= rect.right() - 110.0 {
            let time_rect = Rect::from_min_size(pos2(x, rect.center().y - 12.0), vec2(132.0, 24.0));
            ui.painter().rect(
                time_rect,
                4.0,
                theme.input_background,
                Stroke::new(1.0, theme.ui_black_transparent),
                egui::StrokeKind::Inside,
            );
            let timeline = &self.document.project().timeline;
            let label = format!(
                "{:.2} beats, {:.2} s",
                self.transport.beat(timeline),
                self.transport.seconds()
            );
            text::paint(
                ui.painter(),
                time_rect.center(),
                Align2::CENTER_CENTER,
                &label,
                text::SMALL,
                false,
                theme.text_primary,
            );
        }

        if x + 110.0 <= rect.right() {
            let area = Rect::from_min_max(
                pos2(rect.right() - 110.0, rect.top()),
                pos2(rect.right(), rect.bottom()),
            );
            crate::stage_quality::header_ui(ui, area, &theme);
        }

        if flag_response.clicked() {
            self.transport.seek(0.0);
            self.transport.play();
            self.audio.resume();
        }
        if stop_response.clicked() {
            self.transport.stop();
        }
        if pause_response.clicked() {
            if playing {
                self.transport.pause();
            } else {
                self.transport.play();
                self.audio.resume();
            }
        }
    }

    fn left_tab_button(
        ui: &mut Ui,
        rect: Rect,
        icon: chrome::TabIcon,
        label: &str,
        selected: bool,
        theme: &Theme,
    ) -> bool {
        let response = ui.allocate_rect(rect, Sense::click());
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let radius = egui::CornerRadius {
            nw: 16,
            ne: 16,
            sw: 0,
            se: 0,
        };
        let fill = if selected {
            theme.ui_white
        } else if response.hovered() {
            theme.ui_primary
        } else {
            theme.ui_tertiary
        };
        ui.painter().rect(
            rect,
            radius,
            fill,
            Stroke::new(1.0, theme.ui_black_transparent),
            egui::StrokeKind::Inside,
        );

        // gui.css: アイコン 1.375rem、文字 0.75rem、アイコンの右余白 0.125rem。
        let icon_side = 22.0;
        let gap = 2.0;
        let font_size = 0.75 * rw_theme::REM;
        let text_width = text::width(ui.ctx(), label, font_size, false);
        let content_width = icon_side + gap + text_width;
        let mut x = rect.center().x - content_width * 0.5;
        let icon_rect = Rect::from_center_size(
            pos2(x + icon_side * 0.5, rect.center().y),
            vec2(icon_side, icon_side),
        );
        let tint = (!selected).then_some(theme.text_primary_transparent);
        chrome::paint_tab_icon(ui, icon, icon_rect, tint);
        x += icon_side + gap;
        text::paint(
            ui.painter(),
            pos2(x, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font_size,
            false,
            if selected {
                theme.looks_secondary
            } else {
                theme.text_primary_transparent
            },
        );
        response.clicked()
    }

    /// 左上の切り替えを描き、本文に使う残りの領域を返す。
    fn left_tab_ui(&mut self, ui: &mut Ui, rect: Rect) -> Rect {
        let strip_h = chrome::STAGE_HEADER_HEIGHT.min(rect.height());
        let strip = Rect::from_min_size(rect.min, vec2(rect.width(), strip_h));
        ui.painter().rect_filled(strip, 0.0, self.theme.ui_primary);

        let tabs = [
            (LeftTab::Code, chrome::TabIcon::Code, "Code"),
            (LeftTab::Costumes, chrome::TabIcon::Costumes, "Costumes"),
            (LeftTab::Sounds, chrome::TabIcon::Sounds, "Sounds"),
        ];
        let overlap = 0.5 * rw_theme::REM;
        let padding_x = 1.25 * rw_theme::REM;
        let font_size = 0.75 * rw_theme::REM;
        let content_width = tabs
            .iter()
            .map(|(_, _, label)| 22.0 + 2.0 + text::width(ui.ctx(), label, font_size, false))
            .fold(0.0_f32, f32::max);
        let needed_width = (content_width + 2.0 * padding_x) * tabs.len() as f32
            - overlap * (tabs.len() - 1) as f32;
        let list_width = needed_width.max(250.0).min(strip.width());
        let tab_width = (list_width + overlap * (tabs.len() - 1) as f32) / tabs.len() as f32;
        let tab_step = tab_width - overlap;
        let mut tab_rects = Vec::with_capacity(tabs.len());
        let mut x = strip.left();
        for (index, _) in tabs.iter().enumerate() {
            let selected = self.left_tab == tabs[index].0;
            let height = strip.height() * if selected { 0.9 } else { 0.8 };
            tab_rects.push(Rect::from_min_max(
                pos2(x, strip.bottom() - height),
                pos2(x + tab_width, strip.bottom()),
            ));
            x += tab_step;
        }

        let mut chosen = self.left_tab;
        let selected_index = tabs
            .iter()
            .position(|(tab, _, _)| *tab == self.left_tab)
            .unwrap_or(0);
        for index in [2, 1, 0] {
            if index == selected_index {
                continue;
            }
            let (tab, icon, label) = tabs[index];
            if Self::left_tab_button(ui, tab_rects[index], icon, label, false, &self.theme) {
                chosen = tab;
            }
        }
        let (tab, icon, label) = tabs[selected_index];
        if Self::left_tab_button(
            ui,
            tab_rects[selected_index],
            icon,
            label,
            true,
            &self.theme,
        ) {
            chosen = tab;
        }

        if chosen != self.left_tab {
            if self.left_tab == LeftTab::Costumes {
                self.costumes_panel.leave(&mut self.document);
            }
            if self.left_tab == LeftTab::Sounds {
                self.sound_panel.stop_preview();
            }
            self.costume_drops.clear();
            self.sound_drops.clear();
            self.left_tab = chosen;
        }
        Rect::from_min_max(pos2(rect.left(), strip.bottom()), rect.max)
    }

    fn fit_text(ctx: &egui::Context, value: &str, width: f32, size: f32, bold: bool) -> String {
        if width <= 0.0 {
            return String::new();
        }
        if text::width(ctx, value, size, bold) <= width {
            return value.to_owned();
        }
        if text::width(ctx, "…", size, bold) > width {
            return String::new();
        }
        let mut out = String::new();
        for ch in value.chars() {
            let mut candidate = out.clone();
            candidate.push(ch);
            candidate.push('…');
            if text::width(ctx, &candidate, size, bold) > width {
                break;
            }
            out.push(ch);
        }
        out.push('…');
        out
    }

    fn export_notice_ui(&mut self, ui: &mut Ui, full: Rect) {
        let Some(notice) = self.exporter.notice().cloned() else {
            return;
        };
        ui.allocate_rect(full, Sense::click());
        ui.painter()
            .rect_filled(full, 0.0, Color32::from_black_alpha(70));

        let width = 520.0_f32.min((full.width() - 16.0).max(220.0));
        let rows = (((full.height() - 128.0) / 18.0).floor() as usize)
            .clamp(1, 7)
            .min(notice.lines.len().max(1));
        let more = notice.lines.len().saturating_sub(rows);
        let height = 92.0 + rows as f32 * 18.0 + if more > 0 { 18.0 } else { 0.0 };
        let dialog = Rect::from_center_size(full.center(), vec2(width, height));
        ui.painter().rect(
            dialog,
            5.0,
            self.theme.ui_secondary,
            Stroke::new(1.0, self.theme.ui_black_transparent),
            egui::StrokeKind::Inside,
        );
        let title_color = if notice.error {
            self.theme.error_primary
        } else {
            self.theme.text_primary
        };
        text::paint(
            ui.painter(),
            pos2(dialog.left() + 14.0, dialog.top() + 23.0),
            Align2::LEFT_CENTER,
            &notice.title,
            text::NORMAL,
            true,
            title_color,
        );
        let line_width = width - 28.0;
        for (index, line) in notice.lines.iter().take(rows).enumerate() {
            let line = Self::fit_text(ui.ctx(), line, line_width, text::SMALL, false);
            text::paint(
                ui.painter(),
                pos2(
                    dialog.left() + 14.0,
                    dialog.top() + 48.0 + index as f32 * 18.0,
                ),
                Align2::LEFT_CENTER,
                &line,
                text::SMALL,
                false,
                self.theme.text_primary,
            );
        }
        if more > 0 {
            text::paint(
                ui.painter(),
                pos2(
                    dialog.left() + 14.0,
                    dialog.top() + 48.0 + rows as f32 * 18.0,
                ),
                Align2::LEFT_CENTER,
                &format!("{more} more"),
                text::SMALL,
                false,
                self.theme.text_primary_transparent,
            );
        }

        let close_w = (text::width(ui.ctx(), "Close", text::NORMAL, true) + 24.0).max(74.0);
        let close = Rect::from_min_size(
            pos2(dialog.right() - 14.0 - close_w, dialog.bottom() - 36.0),
            vec2(close_w, 24.0),
        );
        let close_clicked = Self::dialog_button(ui, close, "Close", true, &self.theme);
        let escape = ui.input(|input| input.key_pressed(Key::Escape));
        if close_clicked || escape {
            self.exporter.clear_notice();
        }
    }

    fn splitter_ui(&mut self, ui: &mut Ui, areas: &layout::Areas) {
        let splitters = [
            (areas.split_blocks, CursorIcon::ResizeHorizontal, 0),
            (areas.split_stage, CursorIcon::ResizeVertical, 1),
            (areas.split_timeline, CursorIcon::ResizeVertical, 2),
        ];
        for (rect, cursor, index) in splitters {
            let response = ui.allocate_rect(rect, Sense::click_and_drag());
            if response.hovered() || response.dragged() {
                ui.ctx().set_cursor_icon(cursor);
            }
            if response.dragged()
                && let Some(pos) = response.interact_pointer_pos()
            {
                match index {
                    0 => self.layout.drag_blocks(areas, pos.x),
                    1 => self.layout.drag_stage(areas, pos.y),
                    _ => self.layout.drag_timeline(areas, pos.y),
                }
            }
            if response.dragged() || response.hovered() {
                ui.painter().rect_filled(
                    rect,
                    0.0,
                    if response.dragged() {
                        self.theme.looks_transparent
                    } else {
                        self.theme.ui_black_transparent
                    },
                );
            }
        }
    }

    fn show_panel(
        panel: &mut dyn Panel,
        ui: &mut Ui,
        rect: Rect,
        salt: &'static str,
        ctx: &mut PanelContext,
    ) {
        ui.scope_builder(UiBuilder::new().id_salt(salt).max_rect(rect), |panel_ui| {
            panel.ui(panel_ui, ctx)
        });
    }

    /// 時間で消えるお知らせだけを消す。失敗の知らせは次に成功するまで残す。
    fn clear_notice(&mut self) {
        if self.status.as_ref().is_some_and(|status| !status.sticky) {
            self.status = None;
        }
    }

    fn status_ui(&mut self, ui: &mut Ui, rect: Rect, now: f64) {
        let Some(status) = &mut self.status else {
            return;
        };
        if !status.sticky {
            let shown_at = *status.shown_at.get_or_insert(now);
            let remaining = STATUS_SECONDS - (now - shown_at);
            if remaining <= 0.0 {
                self.status = None;
                return;
            }
            // 毎フレーム描き直さず、消す時刻に1回だけ起こす。
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(remaining));
        }
        let Some(status) = &self.status else {
            return;
        };
        let strip = Rect::from_min_size(
            pos2(rect.left(), rect.bottom() - 20.0),
            vec2(rect.width(), 20.0),
        );
        ui.painter()
            .rect_filled(strip, 0.0, self.theme.error_transparent);
        text::paint(
            ui.painter(),
            pos2(strip.left() + 8.0, strip.center().y),
            Align2::LEFT_CENTER,
            &status.text,
            text::SMALL,
            false,
            self.theme.error_primary,
        );
    }
}

impl eframe::App for EditorApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|input| input.time);
        let end_seconds = self.end_seconds();
        self.audio.ensure_project(
            self.document.project(),
            self.document.assets(),
            self.document_generation,
        );
        let audio_position = self.audio.project_position(now);
        self.transport.tick(
            &EguiClock {
                now,
                audio_position,
            },
            end_seconds,
        );
        let modal_open = self.pending_open.is_some() || self.exporter.notice().is_some();
        if !modal_open {
            self.handle_dropped_files(&ctx);
            self.handle_shortcuts(&ctx);
        }
        self.handle_file_events();
        self.exporter.poll();

        let full = ui.max_rect();
        ui.painter()
            .rect_filled(full, 0.0, self.theme.page_background);
        // Easing を選んでいるときは曲線欄の最低高さを守り、足りない分はステージが縮む。
        let easing_selected = self.selected_time_arg.is_some_and(|(block, param)| {
            crate::time_ranges::easing_args(
                self.document.project(),
                ez_timeline::TrackId { block, param },
            )
            .is_some()
        });
        self.layout.curve_min_h = if easing_selected {
            layout::MIN_CURVE_H_EASING
        } else {
            layout::MIN_CURVE_H
        };
        let areas = layout::compute(full, &self.layout);
        ui.add_enabled_ui(!modal_open, |ui| {
            self.menu_ui(ui, areas.menu);

            self.timeline_scrubbing = false;
            let waveform = self.audio.waveform();
            let left_rect = self.left_tab_ui(ui, areas.blocks);
            let stage_header_h = chrome::STAGE_HEADER_HEIGHT.min(areas.stage_slot.height());
            let stage_header = Rect::from_min_size(
                areas.stage_slot.min,
                vec2(areas.stage_slot.width(), stage_header_h),
            );
            let stage_body = Rect::from_min_max(
                pos2(areas.stage_slot.left(), stage_header.bottom()),
                areas.stage_slot.max,
            );
            self.stage_header_ui(ui, stage_header);
            {
                let mut panel_ctx = PanelContext {
                    document: &mut self.document,
                    transport: &mut self.transport,
                    selected_block: &mut self.selected_block,
                    selected_time_arg: &mut self.selected_time_arg,
                    timeline_reveal: &mut self.timeline_reveal,
                    document_generation: self.document_generation,
                    costume_drops: &mut self.costume_drops,
                    sound_drops: &mut self.sound_drops,
                    waveform,
                    timeline_scrubbing: &mut self.timeline_scrubbing,
                    output_volume: self.volume,
                    output_muted: self.muted,
                    theme: &self.theme,
                };
                match self.left_tab {
                    LeftTab::Code => Self::show_panel(
                        self.blocks_panel.as_mut(),
                        ui,
                        left_rect,
                        "blocks",
                        &mut panel_ctx,
                    ),
                    LeftTab::Costumes => Self::show_panel(
                        &mut self.costumes_panel,
                        ui,
                        left_rect,
                        "costumes",
                        &mut panel_ctx,
                    ),
                    LeftTab::Sounds => Self::show_panel(
                        &mut self.sound_panel,
                        ui,
                        left_rect,
                        "sounds",
                        &mut panel_ctx,
                    ),
                }
                Self::show_panel(
                    self.stage_panel.as_mut(),
                    ui,
                    stage_body,
                    "stage",
                    &mut panel_ctx,
                );
                Self::show_panel(
                    self.curve_panel.as_mut(),
                    ui,
                    areas.curve,
                    "curve",
                    &mut panel_ctx,
                );
                Self::show_panel(
                    self.timeline_panel.as_mut(),
                    ui,
                    areas.timeline,
                    "timeline",
                    &mut panel_ctx,
                );
            }
            let scrubbing = self.timeline_scrubbing;
            self.audio.sync(
                &mut self.transport,
                &self.document.project().timeline,
                scrubbing,
            );
            if let Some(error) = self.audio.take_error() {
                self.status = Some(error.into());
            }
            self.splitter_ui(ui, &areas);
            self.status_ui(ui, areas.blocks, now);
        });
        self.open_confirm_ui(ui, full);
        self.export_notice_ui(ui, full);
        #[cfg(target_arch = "wasm32")]
        crate::web_runner::set_unsaved_changes(self.document.is_dirty());

        if self.transport.is_playing() || self.exporter.is_busy() {
            ctx.request_repaint();
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, LAYOUT_KEY, &self.layout.sanitized());
        eframe::set_value(storage, DARK_KEY, &self.dark);
        eframe::set_value(storage, VOLUME_KEY, &self.volume);
        eframe::set_value(storage, MUTED_KEY, &self.muted);
    }

    #[cfg(target_arch = "wasm32")]
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}
