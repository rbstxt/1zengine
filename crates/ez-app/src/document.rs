//! 開いているプロジェクトと、元に戻す/やり直す。
//!
//! 履歴はProject全体のコピーではなく、変更ごとの差分（[`Edit`]）で持つ。

use std::{
    any::Any,
    path::{Path, PathBuf},
};

use ez_core::{FORMAT, Project, Stage, Timeline};

use crate::archive::Assets;

const MAX_HISTORY: usize = 500;

/// 元に戻せる1回の変更。`apply` と `revert` は、続けて呼ぶと元の状態に戻る組にする。
pub trait Edit {
    fn apply(&mut self, project: &mut Project);
    fn revert(&mut self, project: &mut Project);

    /// 素材も変える変更だけ実装する。原本は `Arc` なので、履歴が増えても画素は複製されない。
    fn apply_assets(&mut self, _assets: &mut Assets) {}
    fn revert_assets(&mut self, _assets: &mut Assets) {}

    fn as_any_mut(&mut self) -> &mut dyn Any;

    /// ステージの VM を作り直す必要がある変更なら true。音だけの変更は false にする。
    fn affects_stage(&self) -> bool {
        true
    }

    /// 同じまとまりの続きを1つへ畳めるときは true。`next` はすでに現在の文書へ適用済み。
    fn merge_grouped(&mut self, _next: &mut dyn Edit) -> bool {
        false
    }
}

/// `Project` の1か所を、別の値と入れ替える差分。入れ替えは `apply` でも `revert` でも同じ操作になる。
pub struct Swap<T> {
    field: fn(&mut Project) -> &mut T,
    value: T,
}

impl<T> Swap<T> {
    /// `field` で選んだ場所を `value` にする。
    pub fn new(field: fn(&mut Project) -> &mut T, value: T) -> Self {
        Self { field, value }
    }
}

impl<T: 'static> Edit for Swap<T> {
    fn apply(&mut self, project: &mut Project) {
        std::mem::swap((self.field)(project), &mut self.value);
    }

    fn revert(&mut self, project: &mut Project) {
        std::mem::swap((self.field)(project), &mut self.value);
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// 1回の元に戻す/やり直すでまとめて動く変更の列。
type Entry = Vec<Box<dyn Edit>>;

pub struct Document {
    project: Project,
    assets: Assets,
    path: Option<PathBuf>,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    /// 保存した時点の `undo.len()`。そこへ戻れなくなったら `None`。
    saved_at: Option<usize>,
    /// ドラッグ中など、同じグループの変更を1つの履歴にまとめている間の識別子。
    open_group: Option<u64>,
    /// 内容が変わるたびに増える番号。表示側の集計キャッシュに使う。
    revision: u64,
    /// ステージへ見える内容が変わるたびに増える番号。
    stage_revision: u64,
}

impl Document {
    pub fn new(project: Project, assets: Assets, path: Option<PathBuf>) -> Self {
        Self {
            project,
            assets,
            path,
            undo: Vec::new(),
            redo: Vec::new(),
            saved_at: Some(0),
            open_group: None,
            revision: 0,
            stage_revision: 0,
        }
    }

    pub fn empty() -> Self {
        Self::new(empty_project(), Assets::default(), None)
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn assets(&self) -> &Assets {
        &self.assets
    }

    pub fn assets_mut(&mut self) -> &mut Assets {
        &mut self.assets
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn set_path(&mut self, path: Option<PathBuf>) {
        self.path = path;
    }

    pub fn display_name(&self) -> &str {
        if self.project.name.is_empty() {
            "Untitled"
        } else {
            &self.project.name
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.saved_at != Some(self.undo.len())
    }

    pub fn mark_saved(&mut self) {
        self.saved_at = Some(self.undo.len());
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn undo_entry_len(&self, index: usize) -> usize {
        self.undo.get(index).map_or(0, |entry| entry.len())
    }

    /// 変更を1つの履歴として積む。
    pub fn edit(&mut self, edit: impl Edit + 'static) {
        self.push(None, Box::new(edit));
    }

    /// 同じ `group` が続く間は、変更を直前の履歴にまとめる。ドラッグ中の連続した変更に使う。
    /// 終わったら [`Document::end_group`] を呼ぶ。
    pub fn edit_grouped(&mut self, group: u64, edit: impl Edit + 'static) {
        self.push(Some(group), Box::new(edit));
    }

    pub fn end_group(&mut self) {
        self.open_group = None;
    }

    pub(crate) fn editing_group(&self, group: u64) -> bool {
        self.open_group == Some(group)
    }

    pub fn group_open(&self) -> bool {
        self.open_group.is_some()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn stage_revision(&self) -> u64 {
        self.stage_revision
    }

    /// 直前の変更を、やり直しの履歴に残さず取り消す。ドラッグの中断だけに使う。
    pub(crate) fn rollback_last(&mut self) -> bool {
        self.open_group = None;
        let Some(mut entry) = self.undo.pop() else {
            return false;
        };
        let affects_stage = entry.iter().any(|edit| edit.affects_stage());
        for edit in entry.iter_mut().rev() {
            edit.revert(&mut self.project);
            edit.revert_assets(&mut self.assets);
        }
        self.revision = self.revision.wrapping_add(1);
        if affects_stage {
            self.stage_revision = self.stage_revision.wrapping_add(1);
        }
        true
    }

    fn push(&mut self, group: Option<u64>, mut edit: Box<dyn Edit>) {
        let affects_stage = edit.affects_stage();
        edit.apply(&mut self.project);
        edit.apply_assets(&mut self.assets);
        self.revision = self.revision.wrapping_add(1);
        if affects_stage {
            self.stage_revision = self.stage_revision.wrapping_add(1);
        }
        self.redo.clear();
        if self.saved_at.is_some_and(|saved| saved > self.undo.len()) {
            self.saved_at = None;
        }
        if group.is_some() && self.open_group == group && !self.undo.is_empty() {
            if self.saved_at == Some(self.undo.len()) {
                self.saved_at = None;
            }
            if let Some(last) = self.undo.last_mut() {
                let merged = last
                    .last_mut()
                    .is_some_and(|previous| previous.merge_grouped(edit.as_mut()));
                if !merged {
                    last.push(edit);
                }
            }
            return;
        }
        self.open_group = group;
        self.undo.push(vec![edit]);
        if self.undo.len() > MAX_HISTORY {
            self.undo.remove(0);
            self.saved_at = self.saved_at.and_then(|saved| saved.checked_sub(1));
        }
    }

    pub fn undo(&mut self) -> bool {
        self.open_group = None;
        let Some(mut entry) = self.undo.pop() else {
            return false;
        };
        let affects_stage = entry.iter().any(|edit| edit.affects_stage());
        for edit in entry.iter_mut().rev() {
            edit.revert(&mut self.project);
            edit.revert_assets(&mut self.assets);
        }
        self.redo.push(entry);
        self.revision = self.revision.wrapping_add(1);
        if affects_stage {
            self.stage_revision = self.stage_revision.wrapping_add(1);
        }
        true
    }

    pub fn redo(&mut self) -> bool {
        self.open_group = None;
        let Some(mut entry) = self.redo.pop() else {
            return false;
        };
        let affects_stage = entry.iter().any(|edit| edit.affects_stage());
        for edit in entry.iter_mut() {
            edit.apply(&mut self.project);
            edit.apply_assets(&mut self.assets);
        }
        self.undo.push(entry);
        self.revision = self.revision.wrapping_add(1);
        if affects_stage {
            self.stage_revision = self.stage_revision.wrapping_add(1);
        }
        true
    }
}

/// 新規プロジェクト。1440×1080（4:3）、120BPM、64拍。
pub fn empty_project() -> Project {
    Project {
        format: FORMAT,
        name: String::new(),
        stage: Stage {
            width: 1440,
            height: 1080,
            fps: 60.0,
        },
        timeline: Timeline {
            bpm: 120.0,
            offset: 0.0,
            end: 64.0,
            music: None,
            sync: Vec::new(),
            sections: Vec::new(),
            lyrics: Vec::new(),
        },
        vars: Vec::new(),
        functions: Vec::new(),
        init: Vec::new(),
        frame: Vec::new(),
        costumes: Vec::new(),
        sounds: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(project: &mut Project) -> &mut String {
        &mut project.name
    }

    fn bpm(project: &mut Project) -> &mut f64 {
        &mut project.timeline.bpm
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    fn rename(doc: &mut Document, value: &str) {
        doc.edit(Swap::new(name, value.to_owned()));
    }

    #[test]
    fn undo_and_redo_walk_the_history() {
        let mut doc = Document::empty();
        rename(&mut doc, "a");
        rename(&mut doc, "b");
        assert_eq!(doc.project().name, "b");

        assert!(doc.undo());
        assert_eq!(doc.project().name, "a");
        assert!(doc.undo());
        assert_eq!(doc.project().name, "");
        assert!(!doc.undo());

        assert!(doc.redo());
        assert!(doc.redo());
        assert_eq!(doc.project().name, "b");
        assert!(!doc.redo());
    }

    #[test]
    fn new_edit_drops_redo() {
        let mut doc = Document::empty();
        rename(&mut doc, "a");
        doc.undo();
        rename(&mut doc, "c");
        assert!(!doc.can_redo());
        assert_eq!(doc.project().name, "c");
    }

    #[test]
    fn dirty_follows_the_saved_point() {
        let mut doc = Document::empty();
        assert!(!doc.is_dirty());
        rename(&mut doc, "a");
        assert!(doc.is_dirty());
        doc.mark_saved();
        assert!(!doc.is_dirty());

        doc.undo();
        assert!(doc.is_dirty());
        doc.redo();
        assert!(!doc.is_dirty());

        // 保存した時点が、やり直しの枝ごと消えたら、戻っても未保存のまま。
        doc.undo();
        rename(&mut doc, "b");
        doc.undo();
        assert!(doc.is_dirty());
    }

    #[test]
    fn grouped_edits_undo_together() {
        let mut doc = Document::empty();
        for value in [121.0, 122.0, 123.0] {
            doc.edit_grouped(7, Swap::new(bpm, value));
        }
        assert_close(doc.project().timeline.bpm, 123.0);
        doc.end_group();
        doc.edit_grouped(7, Swap::new(bpm, 130.0));

        assert!(doc.undo());
        assert_close(doc.project().timeline.bpm, 123.0);
        assert!(doc.undo());
        assert_close(doc.project().timeline.bpm, 120.0);
        assert!(!doc.can_undo());

        doc.redo();
        assert_close(doc.project().timeline.bpm, 123.0);
    }

    #[test]
    fn grouping_after_save_marks_dirty() {
        let mut doc = Document::empty();
        doc.edit_grouped(1, Swap::new(bpm, 130.0));
        doc.mark_saved();
        doc.edit_grouped(1, Swap::new(bpm, 140.0));
        assert!(doc.is_dirty());
    }

    #[test]
    fn history_is_capped() {
        let mut doc = Document::empty();
        doc.mark_saved();
        for i in 0..MAX_HISTORY + 10 {
            rename(&mut doc, &i.to_string());
        }
        assert_eq!(doc.undo.len(), MAX_HISTORY);
        assert!(doc.is_dirty());
        while doc.undo() {}
        assert!(doc.is_dirty());
    }
}
