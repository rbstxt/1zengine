//! 1zengine から使う、ランタイムを持たないコスチューム編集器。
//!
//! rw-paint 本体は scratch-vm と同じ更新命令を出すので、ここで受け止めて呼び出し側へ返す。

use std::sync::Arc;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use rw_bridge::Runtime;
use rw_core::{AppState, Command, Costume, Event, Target, TargetId};
use rw_theme::Theme;

use crate::{bitmap, editor::Editor};

const TARGET: &str = "1zengine-costumes";
const TEXT_GROUP_BASE: u64 = 0x1a70_a170_0000_0000;
const DRAG_GROUP_BASE: u64 = 0x1a70_b000;

/// 編集器へ渡す 1 枚。`center` と `bitmap_resolution` は scratch-vm と同じ単位。
#[derive(Clone, Debug)]
pub struct PaintCostume {
    pub name: String,
    /// 内容が変わるたびに変わる識別子。1zengine では素材ファイル名を使う。
    pub asset_id: String,
    /// `svg`、`png`、`jpg`。
    pub format: String,
    pub bytes: Arc<[u8]>,
    pub center: [f64; 2],
    pub bitmap_resolution: f64,
    /// 素材の画素数。SVG は公称サイズ。
    pub size: [f64; 2],
}

/// 編集器が確定した変更。
#[derive(Clone, Debug)]
pub enum PaintEdit {
    Rename {
        index: usize,
        name: String,
    },
    Replace {
        index: usize,
        bytes: Arc<[u8]>,
        /// 書き出した形式。ビットマップは `png`。
        format: String,
        /// scratch-vm と同じ単位。ビットマップなら `bitmap_resolution` で割るとステージ座標。
        center: [f64; 2],
        bitmap_resolution: f64,
        /// 文字入力の続きなど、アプリの履歴で 1 つにまとめるときの識別子。
        group: Option<u64>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintHistory {
    Undo,
    Redo,
}

struct PaintRuntime {
    costumes: Vec<PaintCostume>,
    events: Vec<Event>,
    edits: Vec<PaintEdit>,
}

impl PaintRuntime {
    fn costume_data_url(costume: &PaintCostume) -> String {
        let mime = match costume.format.to_ascii_lowercase().as_str() {
            "svg" => "image/svg+xml",
            "jpg" | "jpeg" => "image/jpeg",
            _ => "image/png",
        };
        format!("data:{mime};base64,{}", STANDARD.encode(&costume.bytes))
    }

    fn raw(&mut self, method: &str, args_json: &str) {
        let Ok(args) = serde_json::from_str::<serde_json::Value>(args_json) else {
            return;
        };
        let index = args
            .get(0)
            .and_then(serde_json::Value::as_u64)
            .map(|v| v as usize);
        let Some(index) = index else {
            return;
        };
        match method {
            "renameCostume" => {
                if let Some(name) = args.get(1).and_then(serde_json::Value::as_str) {
                    self.edits.push(PaintEdit::Rename {
                        index,
                        name: name.to_owned(),
                    });
                }
            }
            "updateSvg" => {
                let Some(svg) = args.get(1).and_then(serde_json::Value::as_str) else {
                    return;
                };
                let center = [
                    args.get(2)
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0),
                    args.get(3)
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0),
                ];
                self.edits.push(PaintEdit::Replace {
                    index,
                    bytes: Arc::from(svg.as_bytes().to_vec().into_boxed_slice()),
                    format: "svg".into(),
                    center,
                    bitmap_resolution: 1.0,
                    group: None,
                });
            }
            "updateBitmap" => {
                let Some(data_url) = args.get(1).and_then(serde_json::Value::as_str) else {
                    return;
                };
                let Ok(bytes) = bitmap::decode_data_url(data_url) else {
                    return;
                };
                let center = [
                    args.get(2)
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0),
                    args.get(3)
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0),
                ];
                let resolution = args
                    .get(4)
                    .and_then(serde_json::Value::as_f64)
                    .filter(|value| value.is_finite() && *value > 0.0)
                    .unwrap_or(2.0);
                self.edits.push(PaintEdit::Replace {
                    index,
                    bytes: Arc::from(bytes.into_boxed_slice()),
                    format: "png".into(),
                    center,
                    bitmap_resolution: resolution,
                    group: None,
                });
            }
            _ => {}
        }
    }
}

impl Runtime for PaintRuntime {
    fn send(&mut self, command: Command) {
        match command {
            Command::GetCostumeAsset { target, index } => {
                if target == TARGET
                    && let Some(costume) = self.costumes.get(index)
                {
                    self.events.push(Event::CostumeAsset {
                        target,
                        index,
                        asset_id: costume.asset_id.clone(),
                        data_url: Self::costume_data_url(costume),
                    });
                }
            }
            Command::Raw { method, args_json } => self.raw(&method, &args_json),
            _ => {}
        }
    }

    fn poll(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    fn set_stage_rect(&mut self, _rect: Option<[f32; 4]>) {}
}

/// rw-paint の編集画面。状態の同期と更新命令の受け取りだけをここで行う。
pub struct PaintEditor {
    editor: Editor,
    runtime: PaintRuntime,
    state: AppState,
    target: TargetId,
    drag_group: Option<u64>,
    release_group: Option<u64>,
    drag_was_down: bool,
    next_drag_group: u64,
    sync_key: Option<(u64, Option<usize>, [u32; 2])>,
}

impl Default for PaintEditor {
    fn default() -> Self {
        Self {
            editor: Editor::default(),
            runtime: PaintRuntime {
                costumes: Vec::new(),
                events: Vec::new(),
                edits: Vec::new(),
            },
            state: AppState::default(),
            target: TARGET.into(),
            drag_group: None,
            release_group: None,
            drag_was_down: false,
            next_drag_group: DRAG_GROUP_BASE,
            sync_key: None,
        }
    }
}

impl PaintEditor {
    fn sync_state(
        &mut self,
        costumes: &[PaintCostume],
        stage_size: [f32; 2],
        selected: Option<usize>,
        revision: u64,
    ) -> bool {
        let key = (
            revision,
            selected,
            [stage_size[0].to_bits(), stage_size[1].to_bits()],
        );
        if self.sync_key == Some(key) {
            return false;
        }
        self.sync_key = Some(key);
        self.runtime.costumes = costumes.to_vec();
        self.state.custom_stage_size.width = stage_size[0];
        self.state.custom_stage_size.height = stage_size[1];
        let target = Target {
            id: self.target.clone(),
            name: "コスチューム".into(),
            is_stage: true,
            current_costume: selected.unwrap_or(0),
            costumes: costumes
                .iter()
                .map(|costume| Costume {
                    name: costume.name.clone(),
                    asset_id: costume.asset_id.clone(),
                    data_format: costume.format.clone(),
                    bitmap_resolution: costume.bitmap_resolution,
                    rotation_center_x: costume.center[0],
                    rotation_center_y: costume.center[1],
                    size: Some(costume.size),
                })
                .collect(),
            ..Default::default()
        };
        self.state.targets = vec![target];
        self.state.editing_target = Some(self.target.clone());
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        costumes: &[PaintCostume],
        selected: Option<usize>,
        stage_size: [f32; 2],
        theme: &Theme,
        can_undo: bool,
        can_redo: bool,
        revision: u64,
    ) {
        if ui.input(|input| input.pointer.primary_down()) {
            if self.drag_group.is_none() {
                self.drag_group = Some(self.next_drag_group);
                self.next_drag_group = self.next_drag_group.wrapping_add(1);
            }
            self.drag_was_down = true;
        } else {
            if self.drag_was_down {
                self.release_group = self.drag_group;
            }
            self.drag_was_down = false;
            self.drag_group = None;
        }
        let synced = self.sync_state(costumes, stage_size, selected, revision);
        self.editor.set_external_history(can_undo, can_redo);
        if synced {
            // 直前の編集が文書へ反映されたことを、rw-paint の pending_updates へ知らせる。
            let update = Event::TargetsUpdate {
                targets: self.state.targets.clone(),
                editing_target: Some(self.target.clone()),
            };
            self.editor.on_event(&update);
        }
        for event in self.runtime.poll() {
            self.editor.on_event(&event);
        }
        self.editor
            .show_for_costume(ui, &self.state, &mut self.runtime, theme, selected);
        for event in self.runtime.poll() {
            self.editor.on_event(&event);
        }
    }

    /// 確定した変更を取り出す。文字入力中の連続した更新には同じグループを付ける。
    pub fn take_edits(&mut self) -> Vec<PaintEdit> {
        let mut edits = std::mem::take(&mut self.runtime.edits);
        let release_group = self.release_group.take();
        for edit in &mut edits {
            if let PaintEdit::Replace { group, .. } = edit {
                *group = if let Some(text) = &self.editor.text {
                    Some(TEXT_GROUP_BASE.wrapping_add(text.serial))
                } else {
                    self.drag_group.or(release_group)
                };
            }
        }
        edits
    }

    pub fn take_history(&mut self) -> Option<PaintHistory> {
        match self.editor.take_history_request() {
            Some(true) => Some(PaintHistory::Redo),
            Some(false) => Some(PaintHistory::Undo),
            None => None,
        }
    }

    /// アプリ側の履歴移動のあと、表示中の素材を読み直す。
    pub fn reload_active(&mut self) {
        self.editor.reload_active();
    }

    /// タブを離れるときに、浮かんだ選択や文字入力を確定する。
    pub fn hide(&mut self) {
        self.editor.hide(&mut self.runtime);
        for event in self.runtime.poll() {
            self.editor.on_event(&event);
        }
    }

    /// 別のプロジェクトを開いたとき、前の素材への参照を捨てる。
    pub fn reset(&mut self) {
        self.editor.on_event(&Event::ProjectLoaded);
        self.runtime.events.clear();
        self.runtime.edits.clear();
        self.sync_key = None;
    }

    pub fn error(&self) -> Option<&str> {
        self.editor.error.as_deref()
    }
}
