//! 画面の分割。比率だけを持ち、小さい窓では最小の大きさを守るように縮める。

use egui::{Rect, pos2, vec2};
use serde::{Deserialize, Serialize};

pub const MENU_HEIGHT: f32 = rw_theme::metrics::MENU_BAR_HEIGHT;
/// 領域の間の幅。ドラッグで動かせる境目になる。
pub const GAP: f32 = 5.0;

const MIN_BLOCKS_W: f32 = 120.0;
const MIN_RIGHT_W: f32 = 140.0;
const MIN_TOP_H: f32 = 80.0;
const MIN_TIMELINE_H: f32 = 64.0;
const MIN_STAGE_H: f32 = 80.0;
pub const MIN_CURVE_H: f32 = 56.0;
/// Easing を選んでいるときの曲線欄の最低高さ。グラフだけで80px以上にする。
pub const MIN_CURVE_H_EASING: f32 = 144.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    /// 上の段の幅のうち、ブロックが使う割合。
    pub blocks_w: f32,
    /// 右の列の高さのうち、ステージが使う割合。
    pub stage_h: f32,
    /// ブロックなどの下の段（メニューを除く高さ）のうち、タイムラインが使う割合。
    pub timeline_h: f32,
    /// 曲線欄の最低高さ。保存せず、毎フレーム Easing の選択に合わせてアプリが設定する。
    #[serde(skip)]
    pub curve_min_h: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            blocks_w: 0.6,
            stage_h: 0.7,
            timeline_h: 0.3,
            curve_min_h: MIN_CURVE_H,
        }
    }
}

/// 保存した値が壊れていても、画面を出せるようにする。
fn sane(value: f32, default: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}

impl Layout {
    pub fn sanitized(self) -> Self {
        let default = Self::default();
        Self {
            blocks_w: sane(self.blocks_w, default.blocks_w, 0.05, 0.95),
            stage_h: sane(self.stage_h, default.stage_h, 0.05, 0.95),
            timeline_h: sane(self.timeline_h, default.timeline_h, 0.05, 0.8),
            curve_min_h: if self.curve_min_h >= MIN_CURVE_H {
                self.curve_min_h
            } else {
                MIN_CURVE_H
            },
        }
    }

    pub fn drag_blocks(&mut self, areas: &Areas, x: f32) {
        self.blocks_w = (x - areas.top.left() - GAP / 2.0) / areas.top.width().max(1.0);
        *self = self.sanitized();
    }

    pub fn drag_stage(&mut self, areas: &Areas, y: f32) {
        self.stage_h = (y - areas.right.top() - GAP / 2.0) / areas.right.height().max(1.0);
        *self = self.sanitized();
    }

    pub fn drag_timeline(&mut self, areas: &Areas, y: f32) {
        let stage_height = areas.stage_slot.height();
        self.timeline_h = (areas.body.bottom() - y - GAP / 2.0) / areas.body.height().max(1.0);
        *self = self.sanitized();

        // 上の段の高さが変わっても、ステージと曲線の境は動かさない。
        // 増えた分または減った分は曲線側が受け持つ。
        let full = Rect::from_min_max(areas.menu.min, areas.body.max);
        let next = compute(full, self);
        if next.right.height() > 0.0 {
            self.stage_h = (stage_height / next.right.height()).clamp(0.05, 0.95);
        }
    }
}

pub struct Areas {
    pub menu: Rect,
    pub body: Rect,
    /// ブロックとステージ/曲線を並べた上の段。
    pub top: Rect,
    pub right: Rect,
    pub blocks: Rect,
    pub stage_slot: Rect,
    pub curve: Rect,
    pub timeline: Rect,
    pub split_blocks: Rect,
    pub split_stage: Rect,
    pub split_timeline: Rect,
}

/// `total` を `GAP` を挟んで2つに分け、前の大きさを返す。両方の最小を満たせないときは、最小の比で縮める。
fn split(total: f32, want_first: f32, min_first: f32, min_second: f32) -> f32 {
    let available = (total - GAP).max(0.0);
    if available <= min_first + min_second {
        available * min_first / (min_first + min_second)
    } else {
        want_first.clamp(min_first, available - min_second)
    }
}

pub fn compute(full: Rect, layout: &Layout) -> Areas {
    let layout = layout.sanitized();
    let menu_h = MENU_HEIGHT.min(full.height());
    let menu = Rect::from_min_size(full.min, vec2(full.width(), menu_h));
    let body = Rect::from_min_max(pos2(full.left(), menu.bottom()), full.max);

    let timeline_want = body.height() * layout.timeline_h;
    let top_h = split(
        body.height(),
        body.height() - GAP - timeline_want,
        MIN_TOP_H,
        MIN_TIMELINE_H,
    );
    let top = Rect::from_min_size(body.min, vec2(body.width(), top_h));
    let split_timeline = Rect::from_min_max(
        pos2(body.left(), top.bottom()),
        pos2(body.right(), top.bottom() + GAP),
    );
    let timeline = Rect::from_min_max(pos2(body.left(), split_timeline.bottom()), body.max);

    let blocks_w = split(
        top.width(),
        top.width() * layout.blocks_w,
        MIN_BLOCKS_W,
        MIN_RIGHT_W,
    );
    let blocks = Rect::from_min_size(top.min, vec2(blocks_w, top.height()));
    let split_blocks = Rect::from_min_max(
        pos2(blocks.right(), top.top()),
        pos2(blocks.right() + GAP, top.bottom()),
    );
    let right = Rect::from_min_max(pos2(split_blocks.right(), top.top()), top.max);

    let stage_h = split(
        right.height(),
        right.height() * layout.stage_h,
        MIN_STAGE_H,
        layout.curve_min_h,
    );
    let stage_slot = Rect::from_min_size(right.min, vec2(right.width(), stage_h));
    let split_stage = Rect::from_min_max(
        pos2(right.left(), stage_slot.bottom()),
        pos2(right.right(), stage_slot.bottom() + GAP),
    );
    let curve = Rect::from_min_max(pos2(right.left(), split_stage.bottom()), right.max);

    Areas {
        menu,
        body,
        top,
        right,
        blocks,
        stage_slot,
        curve,
        timeline,
        split_blocks,
        split_stage,
        split_timeline,
    }
}

/// `slot` に収まる最大のステージ比を、中央に置く。
pub fn fit_stage(slot: Rect, stage_width: u32, stage_height: u32) -> Rect {
    let aspect = stage_width.max(1) as f32 / stage_height.max(1) as f32;
    let width = slot.width().min(slot.height() * aspect).max(0.0);
    Rect::from_center_size(slot.center(), vec2(width, width / aspect))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_drag_keeps_the_stage_split_in_place() {
        let full = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 800.0));
        let mut layout = Layout::default();
        let before = compute(full, &layout);
        let stage_height = before.stage_slot.height();
        let y = before.split_timeline.center().y - 60.0;

        layout.drag_timeline(&before, y);
        let after = compute(full, &layout);

        assert!(
            (after.stage_slot.height() - stage_height).abs() < 0.01,
            "stage height changed: {stage_height} -> {}",
            after.stage_slot.height()
        );
    }

    #[test]
    fn easing_curve_minimum_survives_stage_growth() {
        for size in [vec2(1280.0, 800.0), vec2(1440.0, 900.0)] {
            let full = Rect::from_min_size(pos2(0.0, 0.0), size);
            let layout = Layout {
                curve_min_h: MIN_CURVE_H_EASING,
                ..Default::default()
            };
            let areas = compute(full, &layout);
            assert!(
                areas.curve.height() >= MIN_CURVE_H_EASING - 0.01,
                "curve {} at {size:?}",
                areas.curve.height()
            );
            // ステージを最大まで広げても曲線欄はつぶれない。
            let layout = Layout {
                stage_h: 0.95,
                curve_min_h: MIN_CURVE_H_EASING,
                ..Default::default()
            };
            let areas = compute(full, &layout);
            assert!(
                areas.curve.height() >= MIN_CURVE_H_EASING - 0.01,
                "curve {} at {size:?}",
                areas.curve.height()
            );
        }
    }
}
