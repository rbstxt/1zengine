use serde::{Deserialize, Serialize};

fn default_one() -> u32 {
    1
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RuntimeState {
    pub generation: u32,
    pub paused: bool,
    pub volume: f32,
    pub clones: u32,
    pub block_count: u32,
    pub executing_blocks: Vec<String>,
    pub fullscreen_exit: u32,
    pub max_clones: Option<u32>,
    pub mouse: [f64; 2],
    pub debugger: Vec<DebuggerEntry>,
    pub debugger_state: DebuggerState,
    pub gamepad: GamepadState,
    pub media_recorder: MediaRecorderState,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MediaRecorderState {
    pub recording: bool,
    pub stopping: bool,
    pub mime_type: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebuggerEntry {
    pub kind: String,
    pub message: String,
    pub target: String,
    #[serde(default)]
    pub target_name: String,
    pub block: String,
    #[serde(default = "default_one")]
    pub count: u32,
    #[serde(default)]
    pub internal: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DebuggerState {
    pub compiler_enabled: bool,
    /// Monotonic count of breakpoint hits (`userscript.js:31-41` shows the window on each hit).
    pub breakpoint_count: u32,
    pub threads: Vec<DebuggerThread>,
    pub perf_fps: Vec<f32>,
    pub perf_clones: Vec<f32>,
    pub max_fps: f32,
    pub timers: Vec<DebuggerTimer>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DebuggerThread {
    pub id: u32,
    pub target: String,
    pub target_name: String,
    pub is_compiled: bool,
    pub running: bool,
    pub stack: Vec<DebuggerStackFrame>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DebuggerStackFrame {
    pub block: String,
    pub label: String,
    /// `createBlockPreview`'s `data-shape` (`round` for reporters, `stacked` otherwise) —
    /// `userscript.js:550-553`.
    pub shape: String,
    /// The preview's fill colour (`createBlockPreview`'s category class) as `#rrggbb`.
    pub color: Option<String>,
    pub border: Option<String>,
    pub text_color: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DebuggerTimer {
    pub label: String,
    pub total_time: f64,
    pub call_count: u32,
    pub is_active: bool,
    pub target: String,
    pub target_name: String,
    pub block: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct GamepadState {
    pub connected: bool,
    pub stored: bool,
    pub controllers: Vec<Controller>,
    pub cursor: Option<GamepadCursor>,
}

#[derive(Deserialize)]
pub struct GamepadCursor {
    pub x: f32,
    pub y: f32,
    pub down: bool,
}

#[derive(Deserialize)]
pub struct Controller {
    pub id: String,
    pub buttons: Vec<Mapping>,
    pub axes: Vec<Mapping>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Mapping {
    #[serde(rename = "type")]
    pub kind: String,
    pub high: Option<String>,
    pub low: Option<String>,
    pub dead_zone: f32,
    pub sensitivity: f32,
    pub button: u32,
}

impl Default for Mapping {
    fn default() -> Self {
        Self {
            kind: "key".to_owned(),
            high: None,
            low: None,
            dead_zone: 0.5,
            sensitivity: 0.6,
            button: 0,
        }
    }
}
