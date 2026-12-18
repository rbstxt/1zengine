//! サウンドエディタ単体のプレビュー（ネイティブ）。
//!
//! ```sh
//! cargo run -p rw-sound --example editor_preview
//! ```
//!
//! 629x592 のウィンドウは TurboWarp 1280x720 のサウンド詳細ペインと同じサイズ。
//! `screencapture` で撮って `tools/pixeldiff` の参照画像と比較するために使う。

use rw_bridge::NullRuntime;
use rw_core::{AppState, Event};
use rw_sound::Editor;
use rw_theme::Theme;

struct Preview {
    state: AppState,
    editor: Editor,
    runtime: NullRuntime,
    theme: Theme,
    initialized: bool,
    trim_set: bool,
}

impl Preview {
    fn new() -> Self {
        let target = rw_sound::demo::target();
        let state = AppState {
            editing_target: Some(target.id.clone()),
            targets: vec![target],
            project_title: "Project".into(),
            ..Default::default()
        };
        Self {
            state,
            editor: Editor::default(),
            runtime: NullRuntime::default(),
            theme: Theme::default(),
            initialized: false,
            trim_set: false,
        }
    }
}

impl eframe::App for Preview {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if !self.initialized {
            let target = &self.state.targets[0];
            let mut buffer = rw_sound::demo::buffer();
            if std::env::var_os("RW_SOUND_SILENT").is_some() {
                buffer.samples.fill(0.0);
            }
            let size = std::env::var("RW_SOUND_SIZE")
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or_else(|| buffer.wav_byte_len());
            let channels = std::env::var("RW_SOUND_CHANNELS")
                .ok()
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(1);
            self.editor.on_event(&Event::SoundData {
                target: target.id.clone(),
                index: 0,
                name: target.sounds[0].name.clone(),
                samples: buffer.samples,
                rate: buffer.sample_rate,
                channels,
                size,
            });
            self.initialized = true;
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(self.theme.ui_white))
            .show(ui, |ui| {
                self.editor
                    .show(ui, &self.state, &mut self.runtime, &self.theme);
            });

        if self.initialized && !self.trim_set {
            self.trim_set = true;
            if let Ok(value) = std::env::var("RW_SOUND_TRIM") {
                let mut parts = value
                    .split(',')
                    .filter_map(|p| p.trim().parse::<f64>().ok());
                if let (Some(start), Some(end)) = (parts.next(), parts.next()) {
                    self.editor.set_trim(start, end);
                    ui.ctx().request_repaint();
                }
            }
        }
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RustWarp sound editor preview")
            .with_inner_size([629.0, 592.0]),
        ..Default::default()
    };
    eframe::run_native(
        "RustWarp sound editor preview",
        options,
        Box::new(|cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            Ok(Box::new(Preview::new()))
        }),
    )
}
