//! エディターの外枠。配置、ファイル操作、ショートカット、再生時計をつなぐ。

use egui::{
    Align2, Color32, CursorIcon, Key, Layout as EguiLayout, Rect, Sense, Shape, Stroke, Ui,
    UiBuilder, pos2, vec2,
};
use rw_theme::{Mode, Theme};

mod sample;

use crate::{
    archive::{ArchiveFormat, EzFileFormat},
    audio::AppAudio,
    costumes_panel::{CostumesPanel, install_paint_fonts, is_costume_file_name},
    document::Document,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeftTab {
    Code,
    Costumes,
    Sounds,
}

enum PendingOpen {
    File(Loaded),
    Sample,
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
    status: Option<String>,
    pending_open: Option<PendingOpen>,
    volume: f32,
    muted: bool,
    timeline_scrubbing: bool,
}

fn install_editor_language() {
    #[cfg(target_arch = "wasm32")]
    rw_i18n::install_locale_pack(
        "ja",
        include_bytes!("../../rw-i18n/data/gui/ja.bin").to_vec(),
        include_bytes!("../../rw-i18n/data/blocks/ja.bin").to_vec(),
        include_bytes!("../../rw-i18n/data/addons/ja.bin").to_vec(),
    );
    rw_i18n::init_locale_code("ja");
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
        let detected_accent = detected.accent;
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
        let theme = if dark == detected_dark {
            detected
        } else {
            Theme::new(
                if dark { Mode::Dark } else { Mode::Light },
                detected_accent,
                detected_blocks,
            )
        };
        theme.install(&cc.egui_ctx);
        cc.egui_ctx.options_mut(|options| {
            options.input_options.max_click_duration = 2.0;
        });
        let (sample_project, sample_assets) = sample::project_assets();

        Self {
            document: Document::new(sample_project, sample_assets, None),
            transport: Transport::default(),
            audio,
            files: Files::default(),
            exporter: Exporter::default(),
            archive: Box::new(EzFileFormat),
            blocks_panel: Box::new(BlocksPanel::new(
                cc.wgpu_render_state
                    .as_ref()
                    .map(|state| state.target_format),
            )),
            costumes_panel: CostumesPanel::default(),
            sound_panel: SoundPanel::default(),
            left_tab: LeftTab::Code,
            costume_drops: Vec::new(),
            sound_drops: Vec::new(),
            stage_panel: Box::new(StagePanel::new(
                cc.wgpu_render_state
                    .as_ref()
                    .map(|state| state.target_format),
            )),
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
            Err(error) => self.status = Some(error),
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
                    if !is_project_name(&loaded.name) {
                        self.status = Some("開けるのは `.1z` だけです".into());
                        continue;
                    }
                    if self.pending_open.is_some() {
                        self.status = Some("開く確認を先に決めてください".into());
                    } else if self.document.is_dirty() {
                        self.pending_open = Some(PendingOpen::File(loaded));
                    } else {
                        self.load_project(loaded);
                    }
                }
                FileEvent::Failed(error) => self.status = Some(error),
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input_mut(|input| std::mem::take(&mut input.raw.dropped_files));
        if dropped.is_empty() {
            return;
        }
        let project = dropped.iter().position(|file| {
            file.path()
                .file_name()
                .is_some_and(|name| is_project_name(&name.to_string_lossy()))
        });
        if let Some(index) = project {
            let file = dropped
                .into_iter()
                .nth(index)
                .expect("index は調べた範囲内");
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
                self.status = Some("コスチュームに追加できるのは SVG、PNG、JPEGだけです".into());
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
                self.status = Some("音に追加できるのは WAVとMP3だけです".into());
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
                self.status = Some(error);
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
            Err(error) => self.status = Some(error),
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
        let (rect, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
        text::paint(
            ui.painter(),
            pos2(rect.left(), rect.center().y),
            Align2::LEFT_CENTER,
            value,
            text::NORMAL,
            false,
            theme.menu_bar_foreground,
        );
    }

    fn mute_button(ui: &mut Ui, muted: bool, theme: &Theme) -> egui::Response {
        let label = if muted { "消音解除" } else { "消音" };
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

    fn volume_slider(ui: &mut Ui, volume: &mut f32, theme: &Theme) -> bool {
        let (rect, response) = ui.allocate_exact_size(vec2(108.0, 20.0), Sense::click_and_drag());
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

    fn menu_time_label(ui: &mut Ui, value: &str, theme: &Theme) {
        let (rect, _) = ui.allocate_exact_size(vec2(124.0, 20.0), Sense::hover());
        let painter = ui.painter().with_clip_rect(rect);
        text::paint(
            &painter,
            rect.center(),
            Align2::CENTER_CENTER,
            value,
            text::NORMAL,
            false,
            theme.menu_bar_foreground,
        );
    }

    fn menu_ui(&mut self, ui: &mut Ui, rect: Rect) {
        let theme = &self.theme;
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
        let playing = self.transport.is_playing();
        let timeline = &self.document.project().timeline;
        let time_label = format!(
            "{:.2}拍 {:.2}秒",
            self.transport.beat(timeline),
            self.transport.seconds()
        );
        let mut open = false;
        let mut open_sample = false;
        let mut save = false;
        let mut export = false;
        let mut undo = false;
        let mut redo = false;
        let mut toggle_play = false;
        let mut stop = false;
        let mut toggle_theme = false;
        let mut volume = self.volume;
        let mut volume_changed = false;
        let mut toggle_mute = false;

        let right_rect = ui
            .scope_builder(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(EguiLayout::right_to_left(egui::Align::Center)),
                |ui| {
                    ui.add_space(8.0);
                    let label = if self.dark { "明るく" } else { "暗く" };
                    if Self::menu_button(ui, label, true, theme).clicked() {
                        toggle_theme = true;
                    }
                    if Self::mute_button(ui, self.muted, theme).clicked() {
                        toggle_mute = true;
                    }
                    if Self::volume_slider(ui, &mut volume, theme) {
                        volume_changed = true;
                    }
                    Self::menu_label(ui, "音量", theme);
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
                ui.add_space(6.0);
                Self::menu_label(ui, APP_TITLE, theme);
                ui.add_space(4.0);
                if Self::menu_button(ui, "開く", true, theme).clicked() {
                    open = true;
                }
                if Self::menu_button(ui, "サンプル", true, theme).clicked() {
                    open_sample = true;
                }
                if Self::menu_button(ui, "保存", true, theme).clicked() {
                    save = true;
                }
                let export_busy = self.exporter.is_busy();
                let export_label = if export_busy {
                    "書き出しています"
                } else {
                    "sb3に書き出す"
                };
                if Self::menu_button(ui, export_label, !export_busy, theme).clicked()
                    && !export_busy
                {
                    export = true;
                }
                ui.add_space(4.0);
                if Self::menu_button(ui, "戻す", can_undo, theme).clicked() && can_undo {
                    undo = true;
                }
                if Self::menu_button(ui, "やり直す", can_redo, theme).clicked() && can_redo {
                    redo = true;
                }
                ui.add_space(4.0);
                let play_label = if playing { "停止" } else { "再生" };
                if Self::menu_button(ui, play_label, true, theme).clicked() {
                    toggle_play = true;
                }
                if Self::menu_button(ui, "先頭", true, theme).clicked() {
                    stop = true;
                }
                ui.add_space(4.0);
                Self::menu_time_label(ui, &time_label, theme);
                ui.add_space(8.0);
                let mut title = self.document.display_name().to_owned();
                if self.document.is_dirty() {
                    title.push('*');
                }
                let title_width = (ui.max_rect().right() - ui.cursor().left() - 4.0).max(0.0);
                let title = Self::fit_text(ui.ctx(), &title, title_width, text::NORMAL, false);
                if !title.is_empty() {
                    Self::menu_label(ui, &title, theme);
                }
            },
        );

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
        if toggle_play {
            self.transport.toggle(self.end_seconds());
            if self.transport.is_playing() {
                self.audio.resume();
            }
        }
        if stop {
            self.transport.stop();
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

        let width = 292.0_f32.min(full.width() - 16.0);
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
            "未保存の変更があります",
            text::NORMAL,
            true,
            self.theme.text_primary,
        );

        let cancel = Rect::from_min_size(
            pos2(dialog.right() - 172.0, dialog.bottom() - 36.0),
            vec2(64.0, 24.0),
        );
        let open = Rect::from_min_size(
            pos2(dialog.right() - 102.0, dialog.bottom() - 36.0),
            vec2(92.0, 24.0),
        );
        let cancel_clicked = Self::dialog_button(ui, cancel, "やめる", false, &self.theme);
        let open_clicked = Self::dialog_button(ui, open, "破棄して開く", true, &self.theme);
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

    fn left_tab_button(
        ui: &mut Ui,
        rect: Rect,
        label: &str,
        selected: bool,
        theme: &Theme,
    ) -> bool {
        let response = ui.allocate_rect(rect, Sense::click());
        if selected || response.hovered() {
            ui.painter().rect_filled(
                rect.shrink2(vec2(2.0, 2.0)),
                4.0,
                if selected {
                    theme.ui_white
                } else {
                    theme.ui_black_transparent
                },
            );
        }
        text::paint(
            ui.painter(),
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            text::NORMAL,
            selected,
            theme.text_primary,
        );
        response.clicked()
    }

    /// 左上の切り替えを描き、本文に使う残りの領域を返す。
    fn left_tab_ui(&mut self, ui: &mut Ui, rect: Rect) -> Rect {
        const TAB_H: f32 = 29.0;
        let strip = Rect::from_min_size(rect.min, vec2(rect.width(), TAB_H.min(rect.height())));
        ui.painter()
            .rect_filled(strip, 0.0, self.theme.ui_secondary);
        ui.painter().line_segment(
            [strip.left_bottom(), strip.right_bottom()],
            Stroke::new(1.0, self.theme.ui_black_transparent),
        );
        let width = 76.0_f32.min(strip.width() / 3.0);
        let mut chosen = self.left_tab;
        let code_rect = Rect::from_min_size(
            pos2(strip.left() + 4.0, strip.top()),
            vec2(width, strip.height()),
        );
        let costume_rect = Rect::from_min_size(
            pos2(code_rect.right() + 2.0, strip.top()),
            vec2(width, strip.height()),
        );
        let sound_rect = Rect::from_min_size(
            pos2(costume_rect.right() + 2.0, strip.top()),
            vec2(width, strip.height()),
        );
        if Self::left_tab_button(
            ui,
            code_rect,
            "コード",
            chosen == LeftTab::Code,
            &self.theme,
        ) {
            chosen = LeftTab::Code;
        }
        if Self::left_tab_button(
            ui,
            costume_rect,
            "コスチューム",
            chosen == LeftTab::Costumes,
            &self.theme,
        ) {
            chosen = LeftTab::Costumes;
        }
        if Self::left_tab_button(
            ui,
            sound_rect,
            "Sound",
            chosen == LeftTab::Sounds,
            &self.theme,
        ) {
            chosen = LeftTab::Sounds;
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
                &format!("ほか{more}件"),
                text::SMALL,
                false,
                self.theme.text_primary_transparent,
            );
        }

        let close = Rect::from_min_size(
            pos2(dialog.right() - 88.0, dialog.bottom() - 36.0),
            vec2(74.0, 24.0),
        );
        let close_clicked = Self::dialog_button(ui, close, "閉じる", true, &self.theme);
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
            ui.painter().rect_filled(
                rect,
                0.0,
                if response.dragged() {
                    self.theme.looks_transparent
                } else if response.hovered() {
                    self.theme.ui_black_transparent
                } else {
                    self.theme.ui_white_transparent
                },
            );
            let center = rect.center();
            let line = if cursor == CursorIcon::ResizeHorizontal {
                Rect::from_center_size(center, vec2(1.0, rect.height()))
            } else {
                Rect::from_center_size(center, vec2(rect.width(), 1.0))
            };
            ui.painter()
                .rect_filled(line, 0.0, self.theme.ui_black_transparent);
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

    fn status_ui(&self, ui: &mut Ui, rect: Rect) {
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
            status,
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
        self.handle_dropped_files(&ctx);
        self.handle_file_events();
        self.exporter.poll();
        self.handle_shortcuts(&ctx);

        let full = ui.max_rect();
        ui.painter()
            .rect_filled(full, 0.0, self.theme.page_background);
        let areas = layout::compute(full, &self.layout);
        self.menu_ui(ui, areas.menu);

        self.timeline_scrubbing = false;
        let waveform = self.audio.waveform();
        let left_rect = self.left_tab_ui(ui, areas.blocks);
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
                areas.stage_slot,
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
            self.status = Some(error);
        }
        self.splitter_ui(ui, &areas);
        self.status_ui(ui, areas.blocks);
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
