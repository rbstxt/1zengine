//! `.sb3` の書き出し。ネイティブは別スレッド、Webは1フレーム描いてから実行する。

use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex};

use ez_build::{BuildOptions, BuildReport};
#[cfg(target_arch = "wasm32")]
use ez_core::EditList;
use ez_core::Project;
use ez_file::EzFile;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_futures::JsFuture;

use crate::archive::Assets;

#[derive(Clone)]
pub struct ExportNotice {
    pub error: bool,
    pub title: String,
    pub lines: Vec<String>,
}

enum Target {
    #[cfg(not(target_arch = "wasm32"))]
    Path(PathBuf),
    #[cfg(target_arch = "wasm32")]
    Download(String),
}

struct ExportJob {
    input: EzFile,
    target: Target,
}

enum Completion {
    Saved {
        report: BuildReport,
        destination: String,
    },
    Failed {
        messages: Vec<String>,
    },
}

#[derive(Default)]
pub struct Exporter {
    busy: bool,
    notice: Option<ExportNotice>,
    #[cfg(not(target_arch = "wasm32"))]
    inbox: Inbox,
    #[cfg(target_arch = "wasm32")]
    pending: Option<PendingBuild>,
}

impl Exporter {
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    pub fn notice(&self) -> Option<&ExportNotice> {
        self.notice.as_ref()
    }

    pub fn clear_notice(&mut self) {
        self.notice = None;
    }

    /// 書き出しを始める。ネイティブでは先に保存先を尋ねる。
    pub fn start(
        &mut self,
        project: &Project,
        assets: &Assets,
        file_name: &str,
        ctx: &egui::Context,
    ) {
        if self.busy {
            return;
        }
        let input = EzFile {
            project: project.clone(),
            assets: assets
                .iter()
                .map(|(name, bytes)| (name.to_owned(), bytes.clone()))
                .collect::<BTreeMap<_, _>>(),
        };

        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = pick_save_path(file_name) else {
                return;
            };
            let job = ExportJob {
                input,
                target: Target::Path(path),
            };
            self.busy = true;
            self.notice = None;
            let inbox = self.inbox.clone();
            let ctx = ctx.clone();
            let _join = std::thread::spawn(move || {
                let completion = complete(job);
                inbox.push(completion);
                ctx.request_repaint();
            });
        }

        #[cfg(target_arch = "wasm32")]
        {
            self.busy = true;
            self.notice = None;
            self.pending = Some(PendingBuild {
                job: ExportJob {
                    input,
                    target: Target::Download(file_name.to_owned()),
                },
                frames: 1,
                audio_prep: None,
                repaint: ctx.clone(),
            });
        }
    }

    /// 終わった書き出しを画面の状態へ写す。
    pub fn poll(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        for completion in self.inbox.take() {
            self.finish(completion);
        }

        #[cfg(target_arch = "wasm32")]
        {
            let Some(mut pending) = self.pending.take() else {
                return;
            };
            if pending.frames > 0 {
                pending.frames -= 1;
                self.pending = Some(pending);
                return;
            }
            if pending.audio_prep.is_none() {
                pending.audio_prep = Some(ExportAudioPrep::new(&pending.job.input));
            }
            let ready = match pending.audio_prep.as_mut() {
                Some(prep) => prep.poll(&mut pending.job.input),
                None => Ok(true),
            };
            match ready {
                Ok(false) => {
                    pending.repaint.request_repaint();
                    self.pending = Some(pending);
                    return;
                }
                Ok(true) => {}
                Err(error) => {
                    self.finish(Completion::Failed {
                        messages: vec![format!("Error: {error}")],
                    });
                    return;
                }
            }
            let completion = complete(pending.job);
            self.finish(completion);
        }
    }

    fn finish(&mut self, completion: Completion) {
        self.busy = false;
        self.notice = Some(match completion {
            Completion::Saved {
                report,
                destination,
            } => {
                let mut lines = vec![format!("Destination: {destination}"), report.summary_line()];
                lines.extend(
                    report
                        .warnings
                        .iter()
                        .map(|warning| format!("Warning: {warning}")),
                );
                ExportNotice {
                    error: false,
                    title: "Exported .sb3".to_owned(),
                    lines,
                }
            }
            Completion::Failed { messages } => ExportNotice {
                error: true,
                title: "Could not export .sb3".to_owned(),
                lines: messages,
            },
        });
    }
}

fn complete(job: ExportJob) -> Completion {
    let built = match ez_build::build(&job.input, &BuildOptions::default()) {
        Ok(built) => built,
        Err(errors) => {
            return Completion::Failed {
                messages: errors
                    .iter()
                    .map(|error| format!("Error: {}", error.message))
                    .collect(),
            };
        }
    };
    match save_target(job.target, &built.sb3) {
        Ok(destination) => Completion::Saved {
            report: built.report,
            destination,
        },
        Err(error) => Completion::Failed {
            messages: vec![format!("Error: {error}")],
        },
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn pick_save_path(file_name: &str) -> Option<PathBuf> {
    let mut chosen = rfd::FileDialog::new()
        .add_filter("Scratch project", &["sb3"])
        .set_file_name(file_name)
        .save_file()?;
    if !chosen
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("sb3"))
    {
        let mut with_ext = chosen.into_os_string();
        with_ext.push(".sb3");
        chosen = PathBuf::from(with_ext);
    }
    Some(chosen)
}

#[cfg(not(target_arch = "wasm32"))]
fn save_target(target: Target, bytes: &[u8]) -> Result<String, String> {
    let Target::Path(path) = target;
    std::fs::write(&path, bytes).map_err(|error| format!("Could not save the file: {error}"))?;
    Ok(path.display().to_string())
}

#[cfg(target_arch = "wasm32")]
fn save_target(target: Target, bytes: &[u8]) -> Result<String, String> {
    let Target::Download(name) = target;
    crate::files::download_bytes(&name, bytes)?;
    Ok(name)
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Default)]
struct Inbox(Arc<Mutex<Vec<Completion>>>);

#[cfg(not(target_arch = "wasm32"))]
impl Inbox {
    fn push(&self, completion: Completion) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(completion);
    }

    fn take(&self) -> Vec<Completion> {
        std::mem::take(
            &mut *self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
}

#[cfg(target_arch = "wasm32")]
struct PendingBuild {
    job: ExportJob,
    frames: u8,
    audio_prep: Option<ExportAudioPrep>,
    repaint: egui::Context,
}

/// Webでは、編集した音を書き出し本体の前に少しずつWAVへする。
#[cfg(target_arch = "wasm32")]
struct ExportAudioPrep {
    queue: std::collections::VecDeque<ExportSoundTarget>,
    current: Option<ExportSoundWork>,
}

#[cfg(target_arch = "wasm32")]
struct ExportSoundTarget {
    index: usize,
    edits: EditList,
}

#[cfg(target_arch = "wasm32")]
enum ExportSoundWork {
    Decoding {
        outcome: std::rc::Rc<std::cell::RefCell<Option<Result<web_sys::AudioBuffer, String>>>>,
        target: ExportSoundTarget,
    },
    Extracting {
        buffer: web_sys::AudioBuffer,
        extract: ExportExtract,
        target: ExportSoundTarget,
    },
    Rendering {
        job: ez_audio::RenderJob,
        target: ExportSoundTarget,
    },
    Encoding {
        encoder: ez_audio::WavEncoder,
        target: ExportSoundTarget,
    },
}

#[cfg(target_arch = "wasm32")]
struct ExportExtract {
    planar: Vec<Vec<f32>>,
    frames: usize,
    next_frame: usize,
}

#[cfg(target_arch = "wasm32")]
impl ExportExtract {
    fn new(buffer: &web_sys::AudioBuffer) -> Self {
        let frames = buffer.length() as usize;
        let channels = buffer.number_of_channels().clamp(1, 2) as usize;
        Self {
            planar: (0..channels).map(|_| Vec::with_capacity(frames)).collect(),
            frames,
            next_frame: 0,
        }
    }

    fn poll(&mut self, buffer: &web_sys::AudioBuffer) -> Result<bool, String> {
        if self.next_frame >= self.frames {
            return Ok(true);
        }
        let start = self.next_frame;
        let len = (self.frames - start).min(1_048_576);
        let end = start + len;
        for (index, channel) in self.planar.iter_mut().enumerate() {
            if channel.len() < end {
                channel.resize(end, 0.0);
            }
            buffer
                .copy_from_channel_with_start_in_channel(
                    &mut channel[start..end],
                    index as i32,
                    start as u32,
                )
                .map_err(|error| format!("Could not read the sound: {error:?}"))?;
        }
        self.next_frame += len;
        Ok(self.next_frame >= self.frames)
    }
}

#[cfg(target_arch = "wasm32")]
impl ExportAudioPrep {
    fn new(input: &EzFile) -> Self {
        let queue = input
            .project
            .sounds
            .iter()
            .enumerate()
            .filter(|(index, sound)| {
                !sound.edits.is_empty() && input.project.timeline.music == Some(*index)
            })
            .map(|(index, sound)| ExportSoundTarget {
                index,
                edits: sound.edits.clone(),
            })
            .collect();
        Self {
            queue,
            current: None,
        }
    }

    fn poll(&mut self, input: &mut EzFile) -> Result<bool, String> {
        loop {
            if self.current.is_none() {
                let Some(target) = self.queue.pop_front() else {
                    return Ok(true);
                };
                let Some(sound) = input.project.sounds.get(target.index) else {
                    continue;
                };
                let Some(bytes) = input.assets.get(&sound.file).cloned() else {
                    return Err(format!("Missing sound asset: {}", sound.file));
                };
                self.current = Some(start_export_decode(bytes, target)?);
            }
            let Some(work) = self.current.take() else {
                continue;
            };
            match work.step()? {
                ExportSoundStep::Working(work) => {
                    self.current = Some(work);
                    return Ok(false);
                }
                ExportSoundStep::Done { target, wav } => {
                    let file = ez_file::asset_file_name(&wav, "wav");
                    input
                        .assets
                        .insert(file.clone(), std::sync::Arc::from(wav.into_boxed_slice()));
                    if let Some(sound) = input.project.sounds.get_mut(target.index) {
                        sound.file = file;
                        sound.edits = EditList::new();
                    }
                }
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
enum ExportSoundStep {
    Working(ExportSoundWork),
    Done {
        target: ExportSoundTarget,
        wav: Vec<u8>,
    },
}

#[cfg(target_arch = "wasm32")]
impl ExportSoundWork {
    fn step(self) -> Result<ExportSoundStep, String> {
        match self {
            Self::Decoding { outcome, target } => {
                let result = outcome.borrow_mut().take();
                let Some(result) = result else {
                    return Ok(ExportSoundStep::Working(Self::Decoding { outcome, target }));
                };
                let buffer = result?;
                Ok(ExportSoundStep::Working(Self::Extracting {
                    extract: ExportExtract::new(&buffer),
                    buffer,
                    target,
                }))
            }
            Self::Extracting {
                buffer,
                mut extract,
                target,
            } => {
                if !extract.poll(&buffer)? {
                    return Ok(ExportSoundStep::Working(Self::Extracting {
                        buffer,
                        extract,
                        target,
                    }));
                }
                let clip = ez_audio::AudioClip::new_presuming_finite(
                    buffer.sample_rate().max(1.0) as u32,
                    extract.planar,
                )
                .map_err(|error| error.to_string())?;
                Ok(ExportSoundStep::Working(Self::Rendering {
                    job: ez_audio::RenderJob::new_owned(clip, target.edits.clone()),
                    target,
                }))
            }
            Self::Rendering { mut job, target } => {
                if !job
                    .step(1_048_576)
                    .map_err(|error| format!("Could not apply the sound edits: {error}"))?
                {
                    return Ok(ExportSoundStep::Working(Self::Rendering { job, target }));
                }
                let mut clip = job
                    .finish()
                    .map_err(|error| format!("Could not apply the sound edits: {error}"))?;
                if clip.channel_count() == 1
                    && let Some(channel) = clip.channel(0).map(<[f32]>::to_vec)
                {
                    clip = ez_audio::AudioClip::new(
                        clip.sample_rate(),
                        vec![channel.clone(), channel],
                    )
                    .map_err(|error| error.to_string())?;
                }
                let encoder = ez_audio::WavEncoder::new_owned(clip, Some(48_000))
                    .map_err(|error| error.to_string())?;
                Ok(ExportSoundStep::Working(Self::Encoding { encoder, target }))
            }
            Self::Encoding {
                mut encoder,
                target,
            } => {
                if !encoder.step(1_048_576).map_err(|error| error.to_string())? {
                    return Ok(ExportSoundStep::Working(Self::Encoding { encoder, target }));
                }
                let wav = encoder.finish().map_err(|error| error.to_string())?;
                Ok(ExportSoundStep::Done { target, wav })
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn export_audio_context() -> Result<web_sys::AudioContext, String> {
    thread_local! {
        static CONTEXT: std::cell::RefCell<Option<web_sys::AudioContext>> = const { std::cell::RefCell::new(None) };
    }
    CONTEXT.with(|stored| {
        let mut stored = stored.borrow_mut();
        if stored.is_none() {
            *stored =
                Some(web_sys::AudioContext::new().map_err(|error| {
                    format!("Could not create the audio environment: {error:?}")
                })?);
        }
        Ok(stored.as_ref().expect("context was initialized").clone())
    })
}

#[cfg(target_arch = "wasm32")]
fn start_export_decode(
    bytes: std::sync::Arc<[u8]>,
    target: ExportSoundTarget,
) -> Result<ExportSoundWork, String> {
    let context = export_audio_context()?;
    let array = js_sys::Uint8Array::from(&bytes[..]);
    let promise = context
        .decode_audio_data(&array.buffer())
        .map_err(|error| format!("Could not start decoding the sound: {error:?}"))?;
    let outcome = std::rc::Rc::new(std::cell::RefCell::new(None));
    let pending = std::rc::Rc::clone(&outcome);
    let fallback_context = context.clone();
    let fallback_bytes = bytes.clone();
    wasm_bindgen_futures::spawn_local(async move {
        let result = match JsFuture::from(promise).await {
            Ok(value) => value
                .dyn_into::<web_sys::AudioBuffer>()
                .map_err(|value| format!("The decoded sound is invalid: {value:?}")),
            Err(error) => match crate::audio_fallback::decode_legacy_buffer(
                &fallback_context,
                &fallback_bytes,
                None,
            ) {
                Ok(buffer) => Ok(buffer),
                Err(fallback) => Err(format!("Could not decode the sound: {error:?}. {fallback}")),
            },
        };
        *pending.borrow_mut() = Some(result);
    });
    Ok(ExportSoundWork::Decoding { outcome, target })
}
