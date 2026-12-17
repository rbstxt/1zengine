//! アプリ版の曲再生。復号は別スレッドで1回だけ行い、位置は出力したサンプル数から読む。

use std::sync::{Arc, mpsc};

use ez_core::{EditList, Project, Timeline};
use rw_native_audio::{AudioBackend, DecodedSound, NativeAudioEngine, VoiceId};

use crate::{
    archive::Assets,
    audio::{AudioClock, WaveformPeaks, sound_position_at},
    transport::Transport,
};

const SOUND_ID: &str = "timeline-music";
const TARGET_ID: &str = "timeline";

#[derive(Clone, Debug, PartialEq)]
struct MusicKey {
    generation: u64,
    index: usize,
    file: String,
    edits: EditList,
}

struct DecodeResult {
    sound: Result<(DecodedSound, Arc<WaveformPeaks>), String>,
}

struct NativePlayback {
    voice: VoiceId,
    clock: AudioClock,
}

fn decode_project_sound(
    bytes: &[u8],
    extension: Option<&str>,
    edits: &EditList,
) -> Result<DecodedSound, String> {
    let clip = crate::audio_fallback::decode_clip(bytes, extension)
        .map_err(|error| format!("Could not decode the music: {error}"))?;
    let clip = if edits.is_empty() {
        clip
    } else {
        ez_audio::render(&clip, edits)
            .map_err(|error| format!("Could not apply the music edits: {error}"))?
    };
    let channels = clip.channel_count();
    let frames = clip.frame_count();
    let mut samples = Vec::with_capacity(frames * channels);
    for frame in 0..frames {
        for channel in 0..channels {
            samples.push(
                clip.channel(channel)
                    .and_then(|samples| samples.get(frame))
                    .copied()
                    .unwrap_or(0.0),
            );
        }
    }
    Ok(DecodedSound::new(
        clip.sample_rate(),
        channels as u16,
        samples,
    ))
}

pub struct AppAudio {
    repaint: egui::Context,
    key: Option<MusicKey>,
    decode_rx: Option<mpsc::Receiver<DecodeResult>>,
    decoded: Option<DecodedSound>,
    waveform: Option<Arc<WaveformPeaks>>,
    engine: Option<NativeAudioEngine>,
    playback: Option<NativePlayback>,
    wall_now: f64,
    restart_audio: bool,
    was_playing: bool,
    scrub_stopped: bool,
    start_blocked: bool,
    volume: f32,
    muted: bool,
    error: Option<String>,
}

impl AppAudio {
    pub fn new(repaint: egui::Context) -> Self {
        Self {
            repaint,
            key: None,
            decode_rx: None,
            decoded: None,
            waveform: None,
            engine: None,
            playback: None,
            wall_now: 0.0,
            restart_audio: false,
            was_playing: false,
            scrub_stopped: false,
            start_blocked: false,
            volume: 100.0,
            muted: false,
            error: None,
        }
    }

    /// 開いている作品の曲を用意する。同じ曲なら何もしない。
    pub fn ensure_project(&mut self, project: &Project, assets: &Assets, generation: u64) {
        let Some(index) = project.timeline.music else {
            if self.key.is_some() {
                self.clear_project();
            }
            return;
        };
        let (file, edits) = project
            .sounds
            .get(index)
            .map(|sound| (sound.file.clone(), sound.edits.clone()))
            .unwrap_or_default();
        let key = MusicKey {
            generation,
            index,
            file,
            edits: edits.clone(),
        };
        if self.key.as_ref() == Some(&key) {
            return;
        }
        self.clear_project();
        self.key = Some(key);
        let Some(sound) = project.sounds.get(index) else {
            self.error = Some("The timeline music index is out of range".into());
            return;
        };
        let Some(bytes) = assets.get(&sound.file).cloned() else {
            self.error = Some(format!("Missing music asset: {}", sound.file));
            return;
        };
        let extension = sound
            .file
            .rsplit('.')
            .next()
            .filter(|extension| *extension != sound.file)
            .map(str::to_owned);
        let (tx, rx) = mpsc::channel();
        let repaint = self.repaint.clone();
        std::thread::spawn(move || {
            let decoded = decode_project_sound(&bytes, extension.as_deref(), &edits);
            let sound = decoded.map(|sound| {
                let waveform = WaveformPeaks::from_interleaved(
                    sound.sample_rate,
                    sound.channels,
                    &sound.samples,
                );
                (sound, waveform)
            });
            let _ = tx.send(DecodeResult { sound });
            repaint.request_repaint();
        });
        self.decode_rx = Some(rx);
    }

    fn clear_project(&mut self) {
        self.stop();
        self.key = None;
        self.decode_rx = None;
        self.decoded = None;
        self.waveform = None;
        self.error = None;
        self.was_playing = false;
        self.scrub_stopped = false;
        self.start_blocked = false;
    }

    fn poll_decode(&mut self) {
        let Some(rx) = &self.decode_rx else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.decode_rx = None;
                self.error = Some("Music decoding stopped before completion".into());
                return;
            }
        };
        self.decode_rx = None;
        match result.sound {
            Ok((sound, waveform)) => {
                let engine = self.engine.get_or_insert_with(|| {
                    let mut engine = NativeAudioEngine::new();
                    engine.set_master_volume(self.volume / 100.0);
                    engine.set_muted(self.muted);
                    engine
                });
                engine.register_decoded_sound(SOUND_ID, sound.clone());
                self.decoded = Some(sound);
                self.waveform = Some(waveform);
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub fn waveform(&mut self) -> Option<Arc<WaveformPeaks>> {
        self.poll_decode();
        self.waveform.clone()
    }

    pub fn set_output_volume(&mut self, volume: f32, muted: bool) {
        self.volume = volume.clamp(0.0, 100.0);
        self.muted = muted;
        if let Some(engine) = &mut self.engine {
            engine.set_master_volume(self.volume / 100.0);
            engine.set_muted(muted);
        }
    }

    /// ネイティブでは操作なしでも音を出せる。Webとの共通API。
    pub fn resume(&mut self) {}

    /// 音の出力から見た作品時間。音が止まっている間は壁時計で進める。
    pub fn project_position(&mut self, wall_now: f64) -> Option<f64> {
        self.wall_now = wall_now;
        let engine = self.engine.as_ref()?;
        let playback = self.playback.as_mut()?;
        let raw_position = if engine.is_hardware_active() {
            engine.voice_position_secs(playback.voice)
        } else {
            None
        };
        let latency = engine.output_latency_secs();
        let reading = playback.clock.update(wall_now, raw_position, latency);
        self.restart_audio |= reading.restart_audio;
        Some(reading.position)
    }

    /// 再生状態とシークに合わせて曲を動かす。
    pub fn sync(&mut self, transport: &mut Transport, timeline: &Timeline, scrubbing: bool) {
        self.poll_decode();
        if let Some(engine) = &mut self.engine {
            engine.drain_completed_voices();
        }
        let seek = transport.take_seek_request();
        let playing = transport.is_playing();

        let restart_audio = self.restart_audio && self.playback.is_some();
        let explicit_start = !self.was_playing || seek.is_some() || self.scrub_stopped;
        let decode_retry = self.playback.is_none() && !self.start_blocked;
        if !scrubbing && playing && restart_audio {
            self.start_blocked = false;
            self.start(transport.seconds(), timeline);
        } else if scrubbing && self.playback.is_some() {
            self.stop();
            self.scrub_stopped = true;
        } else if !scrubbing && playing && (explicit_start || decode_retry) {
            if explicit_start {
                self.start_blocked = false;
            }
            self.start(transport.seconds(), timeline);
            self.scrub_stopped = false;
        } else if !scrubbing && !playing && self.playback.is_some() {
            self.stop();
        }
        self.was_playing = playing;
    }

    fn start(&mut self, seconds: f64, timeline: &Timeline) {
        self.stop();
        let Some(sound) = self.decoded.clone() else {
            return;
        };
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        if !engine.is_hardware_active() || seconds >= timeline.beat_to_seconds(timeline.end) {
            self.start_blocked = true;
            return;
        }
        let Some(offset) = sound_position_at(seconds, sound.duration_secs()) else {
            self.start_blocked = true;
            return;
        };
        let play_duration =
            (sound.duration_secs() - offset).min(timeline.beat_to_seconds(timeline.end) - seconds);
        if play_duration <= 0.0 {
            self.start_blocked = true;
            return;
        }
        match engine.play_sound_span(SOUND_ID, TARGET_ID, offset, play_duration) {
            Ok(voice) => {
                self.playback = Some(NativePlayback {
                    voice,
                    clock: AudioClock::new(seconds, self.wall_now),
                });
            }
            Err(error) => {
                self.start_blocked = true;
                self.error = Some(format!("Could not play the music: {error}"));
            }
        }
    }

    fn stop(&mut self) {
        if let (Some(engine), Some(playback)) = (self.engine.as_mut(), self.playback.take()) {
            engine.stop_voice(playback.voice);
        }
        self.restart_audio = false;
    }

    pub fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }
}

impl Drop for AppAudio {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_playback_uses_edited_sound() {
        let left = vec![0.0, 0.2, 0.4, 0.6, 0.8, 1.0];
        let right = vec![0.0, -0.2, -0.4, -0.6, -0.8, -1.0];
        let clip = ez_audio::AudioClip::new(48_000, vec![left, right]).unwrap();
        let wav = ez_audio::encode_wav16(&clip, None).unwrap();
        let edits = EditList {
            ops: vec![ez_core::EditOp::Trim { start: 1, end: 5 }],
        };
        let decoded = decode_project_sound(&wav, Some("wav"), &edits).unwrap();
        assert_eq!(decoded.channels, 2);
        assert_eq!(decoded.frame_count(), 4);
    }
}
