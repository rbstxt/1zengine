//! ステージの画質選択と、表示サイズから切り離した描画先の大きさ。

use egui::{Align2, Sense, Ui, pos2, vec2};
use rw_theme::Theme;
use serde::{Deserialize, Serialize};

use crate::text;

const QUALITY_ID: &str = "ez-app/stage-quality";
const RESIZE_QUIET_SECONDS: f64 = 0.1;
const DOWNGRADE_MARGIN: f32 = 1.1;
const TIER_COUNT: usize = 4;

/// 保存する画質。`Auto` 以外は 480 × 360 を 1、2、3、4 倍した段。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    #[default]
    Auto,
    Size480,
    Size960,
    Size1440,
    Size1920,
}

impl Quality {
    const ALL: [Self; 5] = [
        Self::Auto,
        Self::Size480,
        Self::Size960,
        Self::Size1440,
        Self::Size1920,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Size480 => "480 × 360",
            Self::Size960 => "960 × 720",
            Self::Size1440 => "1440 × 1080",
            Self::Size1920 => "1920 × 1440",
        }
    }

    fn tier(self) -> Option<usize> {
        match self {
            Self::Auto => None,
            Self::Size480 => Some(0),
            Self::Size960 => Some(1),
            Self::Size1440 => Some(2),
            Self::Size1920 => Some(3),
        }
    }
}

/// egui の永続化したメモリに置いた選択を読む。
pub fn selected_quality(ctx: &egui::Context) -> Quality {
    ctx.data_mut(|data| data.get_persisted(egui::Id::new(QUALITY_ID)))
        .unwrap_or_default()
}

fn set_selected_quality(ctx: &egui::Context, quality: Quality) {
    ctx.data_mut(|data| {
        data.insert_persisted(egui::Id::new(QUALITY_ID), quality);
    });
}

/// 作品のステージ比を保ったまま、段の倍率を掛けた画素数。
pub fn tier_size(stage: [u32; 2], tier: usize) -> [u32; 2] {
    let scale = tier.min(TIER_COUNT - 1) as u32 + 1;
    [
        stage[0].max(1).saturating_mul(scale),
        stage[1].max(1).saturating_mul(scale),
    ]
}

fn tier_covers(stage: [u32; 2], viewport: [u32; 2], margin: f32, tier: usize) -> bool {
    let size = tier_size(stage, tier);
    f32::max(1.0, size[0] as f32) >= viewport[0] as f32 * margin
        && f32::max(1.0, size[1] as f32) >= viewport[1] as f32 * margin
}

fn first_covering_tier(stage: [u32; 2], viewport: [u32; 2], margin: f32) -> usize {
    (0..TIER_COUNT)
        .find(|&tier| tier_covers(stage, viewport, margin, tier))
        .unwrap_or(TIER_COUNT - 1)
}

/// 上げるときは足りなくなった時点で、下げるときは余裕ができてから段を選ぶ。
pub fn auto_tier_after(current: usize, stage: [u32; 2], viewport: [u32; 2]) -> usize {
    let current = current.min(TIER_COUNT - 1);
    let required = first_covering_tier(stage, viewport, 1.0);
    if required > current {
        return required;
    }
    let comfortable = first_covering_tier(stage, viewport, DOWNGRADE_MARGIN);
    if comfortable < current {
        comfortable
    } else {
        current
    }
}

/// Auto の段と、リサイズ中の保留。表示の画素数は計画の鍵に入れない。
#[derive(Clone, Copy, Debug, Default)]
pub struct QualityControl {
    auto_tier: usize,
    viewport_seen: Option<[u32; 2]>,
    viewport_changed_at: f64,
}

impl QualityControl {
    pub fn desired_size(
        &mut self,
        selection: Quality,
        stage: [u32; 2],
        viewport: [u32; 2],
        resizing: bool,
        now: f64,
    ) -> [u32; 2] {
        if let Some(tier) = selection.tier() {
            return tier_size(stage, tier);
        }
        let first = self.viewport_seen.is_none();
        if self.viewport_seen != Some(viewport) {
            self.viewport_seen = Some(viewport);
            self.viewport_changed_at = now;
            if first {
                self.auto_tier = first_covering_tier(stage, viewport, 1.0);
            }
        }
        if !resizing && now - self.viewport_changed_at >= RESIZE_QUIET_SECONDS {
            self.auto_tier = auto_tier_after(self.auto_tier, stage, viewport);
        }
        tier_size(stage, self.auto_tier)
    }
}

/// メニューの右側に置く画質選択。文字はメニューの前景色、ポップアップは rw-theme の色を使う。
pub fn menu_ui(ui: &mut Ui, theme: &Theme) {
    let current = selected_quality(ui.ctx());
    let label_width = Quality::ALL
        .iter()
        .map(|quality| text::width(ui.ctx(), quality.label(), text::NORMAL, true))
        .fold(0.0_f32, f32::max);
    let width = label_width + 28.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width.max(76.0), 24.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, 3.0, theme.ui_black_transparent);
    }
    text::paint(
        ui.painter(),
        pos2(rect.left() + 9.0, rect.center().y),
        Align2::LEFT_CENTER,
        current.label(),
        text::NORMAL,
        true,
        theme.menu_bar_foreground,
    );
    text::paint(
        ui.painter(),
        pos2(rect.right() - 8.0, rect.center().y - 1.0),
        Align2::RIGHT_CENTER,
        "▾",
        text::NORMAL,
        false,
        theme.menu_bar_foreground,
    );

    let mut chosen = None;
    egui::Popup::menu(&response).show(|ui| {
        for quality in Quality::ALL {
            if ui
                .selectable_label(current == quality, quality.label())
                .clicked()
            {
                chosen = Some(quality);
            }
        }
    });
    if let Some(quality) = chosen {
        set_selected_quality(ui.ctx(), quality);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier_sizes_follow_the_project_aspect() {
        assert_eq!(tier_size([480, 360], 0), [480, 360]);
        assert_eq!(tier_size([480, 360], 3), [1920, 1440]);
        assert_eq!(tier_size([640, 360], 1), [1280, 720]);
        assert_eq!(tier_size([320, 480], 2), [960, 1440]);
    }

    #[test]
    fn auto_picks_the_smallest_covering_tier() {
        assert_eq!(auto_tier_after(0, [480, 360], [480, 360]), 0);
        assert_eq!(auto_tier_after(0, [480, 360], [481, 360]), 1);
        assert_eq!(auto_tier_after(1, [480, 360], [961, 720]), 2);
        assert_eq!(auto_tier_after(3, [480, 360], [4000, 3000]), 3);
    }

    #[test]
    fn auto_does_not_oscillate_at_tier_boundaries() {
        let current = auto_tier_after(1, [480, 360], [479, 359]);
        assert_eq!(current, 1, "少し小さくなっただけでは下げない");
        assert_eq!(auto_tier_after(1, [480, 360], [430, 320]), 0);
    }

    #[test]
    fn auto_can_drop_more_than_one_tier() {
        assert_eq!(auto_tier_after(3, [480, 360], [430, 320]), 0);
    }

    #[test]
    fn dragging_keeps_the_current_tier() {
        let mut control = QualityControl::default();
        let first = control.desired_size(Quality::Auto, [480, 360], [480, 360], false, 1.0);
        assert_eq!(first, [480, 360]);
        let dragging = control.desired_size(Quality::Auto, [480, 360], [960, 720], true, 1.05);
        assert_eq!(dragging, [480, 360]);
        let released = control.desired_size(Quality::Auto, [480, 360], [960, 720], false, 1.2);
        assert_eq!(released, [960, 720]);
    }

    #[test]
    fn manual_quality_ignores_the_display_size() {
        let mut control = QualityControl::default();
        assert_eq!(
            control.desired_size(Quality::Size1440, [480, 360], [100, 80], false, 0.0),
            [1440, 1080]
        );
    }
}
