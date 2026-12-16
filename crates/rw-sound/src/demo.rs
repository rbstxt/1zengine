//! ネイティブ実行時の開発用デモサウンド。
//!
//! `RW_SOUND_DEMO=1 cargo run -p rw-app` のときだけ使う。デフォルトでは無効。

use rw_core::{Sound, Target};

use crate::audio::AudioBuffer;

pub const DEMO_RATE: u32 = 44_100;
pub const DEMO_SECONDS: f32 = 1.0;
pub const DEMO_FREQUENCY: f32 = 440.0;
pub const DEMO_AMPLITUDE: f32 = 0.4;

/// 440Hz・1 秒のサイン波（TurboWarp の参照スクリーンショットと同じ見た目になる）。
pub fn buffer() -> AudioBuffer {
    let len = (DEMO_RATE as f32 * DEMO_SECONDS) as usize;
    let mut samples = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f32 / DEMO_RATE as f32;
        samples.push((std::f32::consts::TAU * DEMO_FREQUENCY * t).sin() * DEMO_AMPLITUDE);
    }
    AudioBuffer::new(samples, DEMO_RATE)
}

pub fn target() -> Target {
    Target {
        id: "rw-sound-demo-target".into(),
        name: "Sprite1".into(),
        sounds: vec![Sound {
            name: "tone".into(),
            asset_id: "demo".into(),
            sound_id: "demo-sound-id".into(),
            data_format: "wav".into(),
            rate: DEMO_RATE,
            sample_count: (DEMO_RATE as f32 * DEMO_SECONDS) as u32,
        }],
        size: 100.0,
        visible: true,
        ..Default::default()
    }
}
