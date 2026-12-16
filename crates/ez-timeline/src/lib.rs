//! タイムラインと曲線の編集ウィジェット。
//!
//! どちらも `Project` を直接書き換えず、操作の内容をイベントとして返す。
//! アプリ側がイベントを `Project` に反映し、確定したイベントを元に戻す単位にする。

mod curve;
mod timeline;

pub use curve::{
    CurveEditor, CurveEditorState, CurveEvent, CurveField, CurveMath, EasingArgs, EasingKind,
    EzCurveMath, GraphMode,
};
pub use timeline::{
    BeatTransform, Timeline, TimelineEvent, TimelineInput, TimelineState, Track, TrackId, snap_beat,
};
