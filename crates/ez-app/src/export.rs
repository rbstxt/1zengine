//! `.sb3` の書き出し。ネイティブは別スレッド、Webは1フレーム描いてから実行する。

use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex};

use ez_build::{BuildOptions, BuildReport};
use ez_core::Project;
use ez_file::EzFile;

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

pub struct Exporter {
    busy: bool,
    notice: Option<ExportNotice>,
    #[cfg(not(target_arch = "wasm32"))]
    inbox: Inbox,
    #[cfg(target_arch = "wasm32")]
    pending: Option<PendingBuild>,
}

impl Default for Exporter {
    fn default() -> Self {
        Self {
            busy: false,
            notice: None,
            #[cfg(not(target_arch = "wasm32"))]
            inbox: Inbox::default(),
            #[cfg(target_arch = "wasm32")]
            pending: None,
        }
    }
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
            std::thread::spawn(move || {
                let completion = complete(job);
                inbox.push(completion);
                ctx.request_repaint();
            });
        }

        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
            self.busy = true;
            self.notice = None;
            self.pending = Some(PendingBuild {
                job: ExportJob {
                    input,
                    target: Target::Download(file_name.to_owned()),
                },
                frames: 1,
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
                let mut lines = vec![format!("保存先: {destination}"), report.summary_line()];
                lines.extend(
                    report
                        .warnings
                        .iter()
                        .map(|warning| format!("警告: {warning}")),
                );
                ExportNotice {
                    error: false,
                    title: "sb3に書き出しました".to_owned(),
                    lines,
                }
            }
            Completion::Failed { messages } => ExportNotice {
                error: true,
                title: "sb3に書き出せませんでした".to_owned(),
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
                    .map(|error| format!("エラー: {}", error.message))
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
            messages: vec![format!("エラー: {error}")],
        },
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn pick_save_path(file_name: &str) -> Option<PathBuf> {
    let mut chosen = rfd::FileDialog::new()
        .add_filter("Scratch プロジェクト", &["sb3"])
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
    std::fs::write(&path, bytes)
        .map_err(|error| format!("ファイルを保存できませんでした: {error}"))?;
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
}
