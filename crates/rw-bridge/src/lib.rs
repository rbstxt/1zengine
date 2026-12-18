//! Rust のエディタと TurboWarp の JS ランタイム（scratch-vm / scratch-render / scratch-audio）をつなぐ層。
//!
//! - wasm32: `web/` の JS ホストが `window.rustwarpHost` を用意し、ここから呼ぶ
//! - native: ランタイムなしのスタブ（UI 開発とテスト用）

use rw_core::{Command, Event};

pub trait Runtime {
    fn send(&mut self, cmd: Command);
    /// 前回から届いた通知をすべて取り出す。毎フレーム呼ぶ。
    fn poll(&mut self) -> Vec<Event>;
    /// The stage recorder's idle file extension or current recording status.
    fn stage_recording_status(&self) -> Option<String> {
        None
    }
    /// Whether a new stage question has requested focus.
    fn take_stage_question_focus(&self) -> bool {
        false
    }
    /// ステージの canvas を置く矩形（論理ピクセル）。None なら隠す。
    fn set_stage_rect(&mut self, rect: Option<[f32; 4]>);
    /// 動的関数メニューの選択肢を同期取得する（wasm32 のみ）。
    fn extension_menu_options(&self, _opcode: &str, _field: &str) -> Option<Vec<(String, String)>> {
        None
    }
    /// モーダルや前面ポップアップによるステージ入力ブロック状態を JS 側へ伝える。
    fn set_stage_input_blocked(
        &mut self,
        _modal_open: bool,
        _popup_open: bool,
        _popup_rects: &[[f32; 4]],
    ) {
    }
}

/// ランタイムなしで UI だけ動かすためのスタブ。
#[derive(Default)]
pub struct NullRuntime {
    queue: Vec<Event>,
}

impl Runtime for NullRuntime {
    fn send(&mut self, cmd: Command) {
        log::debug!("NullRuntime: {cmd:?}");
        match cmd {
            Command::GreenFlag => self.queue.push(Event::RunningChanged { running: true }),
            Command::StopAll => self.queue.push(Event::RunningChanged { running: false }),
            Command::SetTurboMode { enabled } => {
                self.queue.push(Event::TurboModeChanged { enabled })
            }
            _ => {}
        }
    }
    fn poll(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.queue)
    }
    fn set_stage_rect(&mut self, _rect: Option<[f32; 4]>) {}
}

#[cfg(target_arch = "wasm32")]
pub mod web;

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    static NEXT_NATIVE_RUNTIME: std::cell::RefCell<Option<Box<dyn Runtime>>> =
        const { std::cell::RefCell::new(None) };
}

/// Register a native runtime to be consumed by the next [`default_runtime`] call on this thread.
#[cfg(not(target_arch = "wasm32"))]
pub fn install_next_runtime(rt: Box<dyn Runtime>) {
    NEXT_NATIVE_RUNTIME.with(|slot| {
        *slot.borrow_mut() = Some(rt);
    });
}

/// 実行環境に合ったランタイムを返す。
pub fn default_runtime() -> Box<dyn Runtime> {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(rt) = web::WebRuntime::connect() {
            return Box::new(rt);
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Some(rt) = NEXT_NATIVE_RUNTIME.with(|slot| slot.borrow_mut().take()) {
            return rt;
        }
    }
    Box::new(NullRuntime::default())
}
