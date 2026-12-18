// SPDX-License-Identifier: GPL-3.0-only
//! Stage monitor collision-avoidance auto-placement layout engine.
//!
//! Ported from `web/monitor-layout.js` and
//! `reference/scratch-gui/src/reducers/monitor-layout.js` (Copyright Scratch Foundation, GPL-3.0),
//! extended to support custom TurboWarp stage dimensions (default `480×360`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Padding inserted around each auto-placed monitor (`reference/scratch-gui/src/reducers/monitor-layout.js:149`).
pub const PADDING: f64 = 5.0;
/// Minimum edge buffer used when selecting a Plan B fallback position
/// (`reference/scratch-gui/src/reducers/monitor-layout.js:153`).
pub const SCREEN_EDGE_BUFFER: f64 = 40.0;
/// Default Scratch/TurboWarp stage width in Scratch units.
pub const DEFAULT_STAGE_WIDTH: f64 = 480.0;
/// Default Scratch/TurboWarp stage height in Scratch units.
pub const DEFAULT_STAGE_HEIGHT: f64 = 360.0;
/// Horizontal column snap width used when scanning candidate X positions
/// (`reference/scratch-gui/src/reducers/monitor-layout.js:181`).
const COLUMN_SNAP_WIDTH: f64 = 50.0;

/// Axis-aligned rectangle of a stage monitor in stage-space coordinates (origin top-left).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MonitorRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl MonitorRect {
    /// Construct a `MonitorRect` from top-left `(x, y)` and `(width, height)`.
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Construct a `MonitorRect` from `upperStart` and `lowerEnd` corners (matching `scratch-gui`).
    pub fn from_corners(
        upper_start_x: f64,
        upper_start_y: f64,
        lower_end_x: f64,
        lower_end_y: f64,
    ) -> Self {
        Self {
            x: upper_start_x,
            y: upper_start_y,
            width: lower_end_x - upper_start_x,
            height: lower_end_y - upper_start_y,
        }
    }

    /// Right edge X coordinate (`lowerEnd.x`).
    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    /// Bottom edge Y coordinate (`lowerEnd.y`).
    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    /// Verify the rectangle is well-formed (`reference/scratch-gui/src/reducers/monitor-layout.js:15-26`).
    pub fn is_valid(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
    }

    /// Strict overlap check matching `_rectsIntersect` in
    /// `reference/scratch-gui/src/reducers/monitor-layout.js:155-161`.
    pub fn intersects(&self, other: &Self) -> bool {
        if self.x >= other.right() || other.x >= self.right() {
            return false;
        }
        if self.y >= other.bottom() || other.y >= self.bottom() {
            return false;
        }
        true
    }
}

/// Compute the initial non-overlapping position for a new monitor of `size = (width, height)`
/// given all `existing` monitor rectangles and the stage dimensions `(stage_w, stage_h)`.
///
/// Scans left-to-right across 50px-snapped column candidates and top-to-bottom across existing
/// monitor bottom edges (`reference/scratch-gui/src/reducers/monitor-layout.js:164-246`, with
/// the `lastY` per-column reset fix from `web/monitor-layout.js:86`).
pub fn get_initial_position(
    existing: &[MonitorRect],
    size: (f64, f64),
    stage_w: f64,
    stage_h: f64,
) -> MonitorRect {
    let (elt_width, elt_height) = size;
    let bounds_w = if stage_w.is_finite() && stage_w > 0.0 {
        stage_w
    } else {
        DEFAULT_STAGE_WIDTH
    };
    let bounds_h = if stage_h.is_finite() && stage_h > 0.0 {
        stage_h
    } else {
        DEFAULT_STAGE_HEIGHT
    };

    let mut end_xs = Vec::with_capacity(existing.len() + 1);
    let mut end_ys = Vec::with_capacity(existing.len() + 1);
    end_xs.push(0.0);
    end_ys.push(0.0);

    for rect in existing {
        // Snap candidate columns to 50px tab stops so monitors align cleanly.
        let snapped_x = (rect.right() / COLUMN_SNAP_WIDTH).ceil() * COLUMN_SNAP_WIDTH;
        end_xs.push(snapped_x);
        end_ys.push(rect.bottom().ceil());
    }

    end_xs.sort_by(|a, b| a.total_cmp(b));
    end_ys.sort_by(|a, b| a.total_cmp(b));

    let mut last_x: Option<f64> = None;
    let mut plan_b: Option<MonitorRect> = None;

    for x in end_xs {
        if last_x == Some(x) {
            continue;
        }
        last_x = Some(x);

        let mut last_y: Option<f64> = None;
        'y_loop: for &y in &end_ys {
            if last_y == Some(y) {
                continue;
            }
            last_y = Some(y);

            let monitor_rect = MonitorRect::new(x + PADDING, y + PADDING, elt_width, elt_height);
            let padded_rect =
                MonitorRect::new(x, y, elt_width + 2.0 * PADDING, elt_height + 2.0 * PADDING);

            for other in existing {
                if other.intersects(&padded_rect) {
                    continue 'y_loop;
                }
            }

            if padded_rect.right() > bounds_w || padded_rect.bottom() > bounds_h {
                if plan_b.is_none()
                    && !(padded_rect.x + SCREEN_EDGE_BUFFER > bounds_w
                        || padded_rect.y + SCREEN_EDGE_BUFFER > bounds_h)
                {
                    plan_b = Some(monitor_rect);
                }
                continue;
            }

            return monitor_rect;
        }
    }

    if let Some(fallback) = plan_b {
        return fallback;
    }

    // Plan C: deterministic fallback within the upper-left half of the stage when completely full.
    let half_w = (bounds_w / 2.0).max(1.0);
    let usable_h = (bounds_h - SCREEN_EDGE_BUFFER).max(1.0);
    let seed = (existing.len() as u64)
        .wrapping_mul(2_654_435_761)
        .wrapping_add(elt_width.to_bits())
        .wrapping_add(elt_height.to_bits());
    let frac_x = ((seed & 0xffff) as f64 + 1.0) / 65_536.0;
    let frac_y = (((seed >> 16) & 0xffff) as f64 + 1.0) / 65_536.0;
    let fallback_x = (frac_x * half_w).ceil();
    let fallback_y = (frac_y * usable_h).ceil();

    MonitorRect::new(fallback_x, fallback_y, elt_width, elt_height)
}

/// Stateful monitor layout tracker supporting custom stage dimensions and saved user positions
/// (`web/monitor-layout.js`).
#[derive(Clone, Debug)]
pub struct MonitorLayout {
    monitors: BTreeMap<String, MonitorRect>,
    saved_positions: BTreeMap<String, (f64, f64)>,
    stage_width: f64,
    stage_height: f64,
}

impl Default for MonitorLayout {
    fn default() -> Self {
        Self::new()
    }
}

impl MonitorLayout {
    /// Create a layout tracker for the default `480×360` stage.
    pub fn new() -> Self {
        Self::with_stage_size(DEFAULT_STAGE_WIDTH, DEFAULT_STAGE_HEIGHT)
    }

    /// Create a layout tracker for custom stage dimensions.
    pub fn with_stage_size(stage_width: f64, stage_height: f64) -> Self {
        Self {
            monitors: BTreeMap::new(),
            saved_positions: BTreeMap::new(),
            stage_width,
            stage_height,
        }
    }

    /// Update the stage dimensions used for future auto-placement calculations.
    pub fn set_stage_size(&mut self, stage_width: f64, stage_height: f64) {
        self.stage_width = stage_width;
        self.stage_height = stage_height;
    }

    /// Current stage dimensions `(width, height)`.
    pub fn stage_size(&self) -> (f64, f64) {
        (self.stage_width, self.stage_height)
    }

    /// Clear all active monitors and saved positions (`resetMonitorLayout`).
    pub fn reset(&mut self) {
        self.monitors.clear();
        self.saved_positions.clear();
    }

    /// Returns `true` if a monitor with `id` is currently tracked.
    pub fn has_monitor(&self, id: &str) -> bool {
        self.monitors.contains_key(id)
    }

    /// Look up the current rectangle of monitor `id`.
    pub fn get_monitor(&self, id: &str) -> Option<MonitorRect> {
        self.monitors.get(id).copied()
    }

    /// Read-only view of all active monitors.
    pub fn monitors(&self) -> &BTreeMap<String, MonitorRect> {
        &self.monitors
    }

    /// Add a monitor rectangle. Returns `false` if `id` already exists or `rect` is invalid.
    pub fn add_monitor(
        &mut self,
        id: impl Into<String>,
        rect: MonitorRect,
        save_position: bool,
    ) -> bool {
        let id = id.into();
        if self.monitors.contains_key(&id) || !rect.is_valid() {
            return false;
        }
        if save_position {
            self.saved_positions.insert(id.clone(), (rect.x, rect.y));
        }
        self.monitors.insert(id, rect);
        true
    }

    /// Move an existing monitor to `(new_x, new_y)` and record the user-chosen position.
    ///
    /// If `id` is not currently visible, still records the saved position so re-showing it
    /// restores `(new_x, new_y)` (`web/monitor-layout.js:36-49`).
    pub fn move_monitor(&mut self, id: &str, new_x: f64, new_y: f64) -> bool {
        if !new_x.is_finite() || !new_y.is_finite() {
            return false;
        }
        self.saved_positions.insert(id.to_owned(), (new_x, new_y));
        if let Some(rect) = self.monitors.get_mut(id) {
            rect.x = new_x;
            rect.y = new_y;
            return true;
        }
        false
    }

    /// Resize an existing monitor while preserving its top-left origin.
    pub fn resize_monitor(&mut self, id: &str, new_width: f64, new_height: f64) -> bool {
        if !new_width.is_finite()
            || !new_height.is_finite()
            || new_width <= 0.0
            || new_height <= 0.0
        {
            return false;
        }
        let Some(rect) = self.monitors.get_mut(id) else {
            return false;
        };
        rect.width = new_width;
        rect.height = new_height;
        true
    }

    /// Remove a monitor from the active layout (preserving any saved position).
    pub fn remove_monitor(&mut self, id: &str) -> Option<MonitorRect> {
        self.monitors.remove(id)
    }

    /// Compute the initial rectangle for `id`, restoring its saved position if one exists,
    /// otherwise running [`get_initial_position`] against all active monitors.
    pub fn get_initial_position_for(&self, id: &str, size: (f64, f64)) -> MonitorRect {
        if let Some(&(x, y)) = self.saved_positions.get(id) {
            return MonitorRect::new(x, y, size.0, size.1);
        }
        let existing: Vec<MonitorRect> = self.monitors.values().copied().collect();
        get_initial_position(&existing, size, self.stage_width, self.stage_height)
    }

    /// Compute initial placement for `id` and add it to the layout.
    pub fn place_and_add_monitor(
        &mut self,
        id: impl Into<String>,
        size: (f64, f64),
    ) -> MonitorRect {
        let id = id.into();
        let rect = self.get_initial_position_for(&id, size);
        self.monitors.insert(id, rect);
        rect
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_stage_collision_free_column_and_wrap() {
        let mut layout = MonitorLayout::new();
        let mut placed = Vec::new();

        // Place 15 monitors of size 100x30 on a 480x360 stage; none should overlap.
        for i in 0..15 {
            let rect = layout.place_and_add_monitor(format!("m{i}"), (100.0, 30.0));
            assert!(rect.is_valid());
            assert!(
                rect.right() <= DEFAULT_STAGE_WIDTH && rect.bottom() <= DEFAULT_STAGE_HEIGHT,
                "monitor {i} out of 480x360 bounds: {rect:?}"
            );
            for prev in &placed {
                assert!(
                    !rect.intersects(prev),
                    "monitor {i} ({rect:?}) collided with {prev:?}"
                );
            }
            placed.push(rect);
        }

        // First monitor starts at (PADDING, PADDING) = (5, 5).
        assert_eq!(placed[0], MonitorRect::new(5.0, 5.0, 100.0, 30.0));
        // Second stacks vertically underneath in column 0: y = ceil(35) + 5 = 40.
        assert_eq!(placed[1], MonitorRect::new(5.0, 40.0, 100.0, 30.0));
        // Once column 0 fills vertically (9 monitors * 35px = 315; 10th would need 355+5=360,
        // padded bottom = 315 + 40 = 355 <= 360 -> 9th at y=320? Let's verify column wrap occurred).
        assert!(
            placed.iter().any(|r| r.x > 100.0),
            "expected monitors to wrap into a second column"
        );
    }

    #[test]
    fn custom_widescreen_640x360_stage_uses_extra_horizontal_space() {
        let mut layout = MonitorLayout::with_stage_size(640.0, 360.0);
        let mut placed = Vec::new();

        // Each monitor is 140x160; 2 fit vertically per column (360 height),
        // and columns snap by 50px: x=0 -> right=145 -> snap 150 -> right=295 -> snap 300 ->
        // right=445 -> snap 450 -> right=595 <= 640 (4 columns = 8 monitors fit on 640x360!).
        for i in 0..8 {
            let rect = layout.place_and_add_monitor(format!("wide_{i}"), (140.0, 160.0));
            assert!(
                rect.right() <= 640.0 && rect.bottom() <= 360.0,
                "monitor {i} out of 640x360 bounds: {rect:?}"
            );
            for prev in &placed {
                assert!(!rect.intersects(prev));
            }
            placed.push(rect);
        }

        // Verify at least one monitor was placed past the standard 480px boundary.
        assert!(
            placed.iter().any(|r| r.right() > 480.0),
            "expected placement beyond x=480 on 640x360 stage: {placed:?}"
        );
    }

    #[test]
    fn move_remove_and_restore_saved_position() {
        let mut layout = MonitorLayout::new();
        let initial = layout.place_and_add_monitor("score", (80.0, 24.0));
        assert_eq!(initial, MonitorRect::new(5.0, 5.0, 80.0, 24.0));

        assert!(layout.move_monitor("score", 210.0, 120.0));
        assert_eq!(
            layout.get_monitor("score"),
            Some(MonitorRect::new(210.0, 120.0, 80.0, 24.0))
        );

        assert!(layout.resize_monitor("score", 110.0, 32.0));
        assert_eq!(
            layout.get_monitor("score"),
            Some(MonitorRect::new(210.0, 120.0, 110.0, 32.0))
        );

        let removed = layout.remove_monitor("score");
        assert!(removed.is_some());
        assert!(!layout.has_monitor("score"));

        // Re-showing restores the saved user position (210, 120).
        let restored = layout.place_and_add_monitor("score", (90.0, 24.0));
        assert_eq!(restored, MonitorRect::new(210.0, 120.0, 90.0, 24.0));
    }

    #[test]
    fn free_function_plan_b_and_plan_c_fallbacks() {
        // Oversized monitor triggers Plan B at (5, 5) instead of panicking.
        let rect = get_initial_position(&[], (500.0, 40.0), 480.0, 360.0);
        assert_eq!(rect, MonitorRect::new(5.0, 5.0, 500.0, 40.0));

        // Completely covered stage triggers deterministic Plan C fallback.
        let full_cover = vec![MonitorRect::new(0.0, 0.0, 480.0, 360.0)];
        let fallback_a = get_initial_position(&full_cover, (80.0, 24.0), 480.0, 360.0);
        let fallback_b = get_initial_position(&full_cover, (80.0, 24.0), 480.0, 360.0);
        assert_eq!(fallback_a, fallback_b);
        assert!(fallback_a.is_valid());
    }

    #[test]
    fn add_rejects_invalid_and_duplicate_and_reset_clears_saved_positions() {
        let mut layout = MonitorLayout::new();
        assert!(!layout.add_monitor("bad", MonitorRect::new(0.0, 0.0, 0.0, 20.0), false));
        assert!(!layout.add_monitor("nan", MonitorRect::new(f64::NAN, 0.0, 20.0, 20.0), false));

        assert!(layout.add_monitor("v1", MonitorRect::new(10.0, 20.0, 80.0, 24.0), true));
        assert!(!layout.add_monitor("v1", MonitorRect::new(50.0, 50.0, 80.0, 24.0), false));

        layout.reset();
        assert!(!layout.has_monitor("v1"));
        // After reset, previously saved position (10, 20) is cleared, so auto-place starts at (5, 5).
        assert_eq!(
            layout.get_initial_position_for("v1", (80.0, 24.0)),
            MonitorRect::new(5.0, 5.0, 80.0, 24.0)
        );
    }
}
