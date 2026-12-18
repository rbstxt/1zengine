use super::*;
use rw_addons::{
    Addons, SettingsStore,
    blocks::{BlockAddons, BlockChoice, ChoicePart, FindItem, FindKind, Location, Procedure},
};

/// `hide-flyout/style.css:40` — the closed flyout's `margin-left` is
/// `calc(0px - var(--sa-flyout-width) - 10px)`; line 45 is the RTL `+ 10px` mirror.
pub(crate) const FLYOUT_HIDDEN_MARGIN: f32 = 10.0;

/// `hide-flyout` setting `toggle` — "Toggle on..."
/// scratch-gui/src/addons/addons/hide-flyout/addon.json:settings[0].potentialValues.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FlyoutToggle {
    /// `"hover"` — "Palette area hover".
    Hover,
    /// `"cathover"` — "Category hover" (the addon's default, addon.json:settings[0].default).
    CatHover,
    /// `"category"` — "Category click".
    Category,
}

impl FlyoutToggle {
    pub(crate) fn from_setting(value: &str) -> Self {
        match value {
            "hover" => Self::Hover,
            "category" => Self::Category,
            _ => Self::CatHover,
        }
    }

    /// `mouseenter`/`mouseleave` only do anything in these modes
    /// (scratch-gui/src/addons/addons/hide-flyout/userscript.js:284, 288).
    pub(crate) fn hover_mode(self) -> bool {
        matches!(self, Self::Hover | Self::CatHover)
    }

    /// `.sa-lock-object` is `display: flex` for `hover` and `cathover`, `none` for `category`
    /// (addon.json:customCssVariables `lockDisplay`).
    pub(crate) fn shows_lock(self) -> bool {
        self.hover_mode()
    }
}

/// Everything the addon's `settings` "change" handler reacts to (userscript.js:155-179).
pub(crate) type FlyoutSettings = (FlyoutToggle, bool, u64);

/// One CSS `transition: margin` on `.blocklyFlyout` / `.blocklyFlyoutScrollbar`
/// (scratch-gui/src/addons/addons/hide-flyout/style.css:33-36; `transition-duration` is set
/// inline by userscript.js:31-35).
pub(crate) struct FlyoutSlide {
    from: f32,
    to: f32,
    start: f64,
    duration: f64,
}

impl FlyoutSlide {
    fn end(&self) -> f64 {
        self.start + self.duration
    }

    fn value(&self, now: f64) -> f32 {
        if self.duration <= 0.0 {
            return self.to;
        }
        let x = ((now - self.start) / self.duration).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * css_ease(x) as f32
    }
}

/// `getSpeedValue()` — scratch-gui/src/addons/addons/hide-flyout/userscript.js:17-25.
fn flyout_speed(settings: &SettingsStore) -> f64 {
    match settings.string_setting("hide-flyout", "speed") {
        "none" => 0.0,
        "short" => 0.2,
        "long" => 0.5,
        _ => 0.3,
    }
}

/// Test-visible wrapper around [`css_ease`].
#[cfg(test)]
pub(crate) fn css_ease_pub(x: f64) -> f64 {
    css_ease(x)
}

/// The userstyle only sets `transition-property: margin` (style.css:33-36), so the timing
/// function stays at its initial value: CSS `ease` = `cubic-bezier(0.25, 0.1, 0.25, 1)`
/// (CSS Transitions Level 1 §2.3 / CSS Easing Level 1 §3.1).
fn css_ease(x: f64) -> f64 {
    cubic_bezier(0.25, 0.1, 0.25, 1.0, x)
}

/// Evaluate a CSS `cubic-bezier(x1, y1, x2, y2)` timing function at progress `x` by solving for
/// the curve parameter with Newton-Raphson and bisection, the way Chromium's
/// `gfx::CubicBezier::SolveWithEpsilon` does.
fn cubic_bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    fn sample(t: f64, p1: f64, p2: f64) -> f64 {
        let a = 3.0 * p1 - 3.0 * p2 + 1.0;
        let b = 3.0 * p2 - 6.0 * p1;
        let c = 3.0 * p1;
        ((a * t + b) * t + c) * t
    }
    fn slope(t: f64, p1: f64, p2: f64) -> f64 {
        let a = 3.0 * p1 - 3.0 * p2 + 1.0;
        let b = 3.0 * p2 - 6.0 * p1;
        let c = 3.0 * p1;
        (3.0 * a * t + 2.0 * b) * t + c
    }
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let mut t = x;
    let mut solved = None;
    for _ in 0..8 {
        let error = sample(t, x1, x2) - x;
        if error.abs() < 1e-7 {
            solved = Some(t);
            break;
        }
        let slope = slope(t, x1, x2);
        if slope.abs() < 1e-7 {
            break;
        }
        t -= error / slope;
    }
    let t = solved.unwrap_or_else(|| {
        let (mut lo, mut hi) = (0.0, 1.0);
        let mut t = x;
        for _ in 0..48 {
            let xt = sample(t, x1, x2);
            if (xt - x).abs() < 1e-7 {
                break;
            }
            if xt < x {
                lo = t;
            } else {
                hi = t;
            }
            t = (lo + hi) * 0.5;
        }
        t
    });
    sample(t, y1, y2)
}

impl Editor {
    pub(crate) fn refresh_addon_options(
        &mut self,
        ui: &egui::Ui,
        categories: Rect,
        flyout_slid: Rect,
    ) {
        let settings = Addons::settings_for(ui.ctx());
        let changed = match (&self.addon_settings, &settings) {
            (Some(old), Some(new)) => !Arc::ptr_eq(old, new),
            (None, None) => false,
            _ => true,
        };
        if changed {
            self.layout_dirty = true;
            self.flyout_dirty = true;
        }
        self.addon_settings = settings;
        self.options.clone_from(&self.base_options);
        if self.options.category_click_collapses_flyout && self.palette_collapsed {
            self.options.show_flyout = false;
        }
        let settings = self.addon_settings.clone();
        let _rtl = rw_i18n::is_rtl();
        let dt = ui.input(|i| i.stable_dt).clamp(0.0, 0.1);

        if let Some(zoom) = settings.as_deref().and_then(SettingsStore::custom_zoom) {
            // scratch-gui/src/addons/addons/custom-zoom/userscript.js:21-24 only rewrites
            // `zoomOptions.{min,max}Scale`, `startScale` and `scaleSpeed` on the live workspace.
            // `startScale` is read by the *reset* button
            // (scratch-blocks/core/zoom_controls.js:295) and by nothing else: the initial scale
            // comes from `Blocks.defaultOptions.zoom.startScale = BLOCKS_DEFAULT_SCALE`
            // (scratch-gui/src/containers/blocks.jsx:785) at inject time
            // (scratch-blocks/core/inject.js:278), which happens before the addon's userscript
            // can touch the options. The addon therefore never changes the starting zoom.
            self.options.min_zoom = zoom.min;
            self.options.max_zoom = zoom.max;
            self.options.start_zoom = zoom.start;
            self.options.zoom_step = 1.0 + (DEFAULT_ZOOM_STEP - 1.0) * zoom.speed_multiplier;
            // `custom-zoom/style.css:1-14`: a 60×148 hit rectangle pinned to the injection div's
            // bottom-right, and each zoom control translates +80px when hidden. There is no alpha
            // animation; `--sa-custom-zoom-speed` only sets the transform transition duration, so
            // `zoom_controls_alpha` here is the 0..1 slide progress of that 80px translation.
            let injection = ui.max_rect();
            let area = Rect::from_min_max(
                pos2(injection.right() - 60.0, injection.bottom() - 148.0),
                injection.right_bottom(),
            );
            let hovered = ui
                .ctx()
                .pointer_hover_pos()
                .is_some_and(|pointer| area.contains(pointer));
            let target = if !zoom.autohide || hovered { 1.0 } else { 0.0 };
            if zoom.speed_secs <= 0.001 {
                self.zoom_controls_alpha = target;
            } else if (self.zoom_controls_alpha - target).abs() > 0.005 {
                let step = dt / zoom.speed_secs;
                if self.zoom_controls_alpha < target {
                    self.zoom_controls_alpha = (self.zoom_controls_alpha + step).min(target);
                } else {
                    self.zoom_controls_alpha = (self.zoom_controls_alpha - step).max(target);
                }
                ui.ctx().request_repaint();
            } else {
                self.zoom_controls_alpha = target;
            }
            // The controls stay clickable even when slid out, matching the SVG's translated
            // (not removed) group; only the initial autohide state hides them.
            self.options.show_zoom_controls &= !zoom.autohide || self.zoom_controls_alpha > 0.01;
        } else {
            self.zoom_controls_alpha = 1.0;
        }
        self.zoom = self.zoom.clamp(self.min_zoom(), self.max_zoom());

        let Some(settings) = settings else {
            self.zoom_controls_alpha = 1.0;
            self.reset_hide_flyout();
            self.publish_debug_flyout();
            return;
        };
        if !settings.enabled("hide-flyout") {
            self.reset_hide_flyout();
            self.publish_debug_flyout();
            return;
        }
        self.hide_flyout_active = true;
        self.update_hide_flyout(ui, &settings, categories, flyout_slid);
    }

    fn reset_hide_flyout(&mut self) {
        self.hide_flyout_active = false;
        self.flyout_lock = None;
        self.flyout_progress = 1.0;
        self.flyout_slide = None;
        self.flyout_elapsed = 0.0;
        self.flyout_close_on_release = false;
        self.flyout_settings = None;
        self.flyout_category_toggle = false;
        self.flyout_category_selected = true;
        self.flyout_selected_category = None;
        self.flyout_skip_scroll_animation = false;
    }

    /// Port of `hide-flyout/userscript.js`'s `onmouseenter` / `onmouseleave` / `autoLock` /
    /// `ACTIVATE_TAB` / `mouseup` / settings-change handlers.
    fn update_hide_flyout(
        &mut self,
        ui: &egui::Ui,
        settings: &SettingsStore,
        categories: Rect,
        flyout_slid: Rect,
    ) {
        let now = ui.input(|input| input.time);
        self.flyout_clock = now;
        let toggle = FlyoutToggle::from_setting(settings.string_setting("hide-flyout", "toggle"));
        let lock_load = settings.bool_setting("hide-flyout", "lockLoad");
        let speed = flyout_speed(settings);

        // The addon's `settings` "change" listener re-runs its whole mode setup for any setting
        // change (userscript.js:155-179), so every setting it reads is part of the signature:
        // `toggle`/`speed` here and `lockLoad` (userscript.js:50, 141, 148, 171).
        let signature = (toggle, lock_load, speed.to_bits());
        if self.flyout_settings != Some(signature) {
            let first_setup = self.flyout_settings.is_none();
            self.flyout_settings = Some(signature);
            if first_setup {
                // `onmouseleave(null, 0)` then `toggle = false` at the end of the setup loop
                // (userscript.js:275-276) leaves the palette closed; `autoLock()` right after
                // (userscript.js:49-61) sets `toggle = true` in "category click" mode and
                // `flyoutLock = lockLoad` otherwise, removing `sa-flyoutClose` from both the flyout
                // and its scrollbar. If neither applies the `onmouseleave` above already closed it.
                self.flyout_category_toggle = lock_load && toggle == FlyoutToggle::Category;
                self.flyout_lock = Some(lock_load && toggle.hover_mode());
                // `enabledLate` setup: with "category click" and no "open by default", the addon
                // deselects the toolbox's current item (userscript.js:141-143).
                if toggle == FlyoutToggle::Category && !lock_load {
                    self.flyout_category_selected = false;
                }
                self.set_flyout_open(now, lock_load, 0.0);
            } else if toggle == FlyoutToggle::Category {
                // Switching *to* "category click": keep the palette when it is locked, otherwise
                // deselect the category and close it (userscript.js:157-168).
                if self.flyout_lock.take().unwrap_or(false) {
                    self.flyout_category_toggle = true;
                    self.flyout_lock = Some(false);
                } else {
                    self.flyout_category_selected = false;
                    self.set_flyout_open(now, false, 0.0);
                    self.flyout_category_toggle = false;
                }
            } else {
                // Switching away from "category click" sets `flyoutLock = lockLoad` and re-selects
                // the category (userscript.js:169-178); this does not re-run `autoLock`, so a
                // locked palette survives `lockLoad: false`.
                self.flyout_category_selected = true;
                self.flyout_lock = Some(lock_load);
            }
        }

        // `scratch-gui/navigation/ACTIVATE_TAB` with index 0 (`Code`): close the palette with
        // `onmouseleave(null, 0)` and reset `toggle` (userscript.js:115-127).
        if std::mem::take(&mut self.flyout_tab_activated) && toggle.hover_mode() {
            if !self.flyout_lock.unwrap_or(false) {
                self.set_flyout_open(now, false, 0.0);
            }
            self.flyout_category_toggle = false;
        }

        // `document.body` "mouseup": `if (closeOnMouseUp) { onmouseleave(); closeOnMouseUp =
        // false; }` — note `onmouseleave` here uses its default `getSpeedValue()` timing
        // (userscript.js:134-139, 82).
        if self.flyout_close_on_release && ui.input(|input| input.pointer.any_released()) {
            self.flyout_close_on_release = false;
            if !self.flyout_lock.unwrap_or(false) {
                self.set_flyout_open(now, false, speed);
            }
        }

        if toggle.hover_mode() {
            // `mouseenter`/`mouseleave` are assigned to `.blocklyToolboxDiv`, the "add extension"
            // button, `.blocklyFlyout` and `.blocklyFlyoutScrollbar` (userscript.js:281-290), and
            // — in "Palette area hover" only — to the `.sa-flyout-placeHolder` div that occupies
            // the open flyout's rectangle (userscript.js:291-296; style.css:48-62).
            let pointer = ui.ctx().pointer_hover_pos();
            let over_categories = pointer.is_some_and(|point| categories.contains(point));
            // `.blocklyFlyout` is a sibling SVG that overlays the workspace
            // (scratch-blocks/core/toolbox.js:177-179); the addon's `margin` transition moves that
            // whole element, so the live hit area is the slid rectangle.
            let over_flyout = pointer.is_some_and(|point| flyout_slid.contains(point));
            // `.sa-flyout-placeHolder` (`display: var(--hideFlyout-placeholderDisplay)`, i.e.
            // `block` for "hover" and `none` for "cathover"; addon.json customCssVariables) is the
            // invisible stand-in for the open flyout, so only "hover" reacts to that area.
            let over_placeholder = toggle == FlyoutToggle::Hover
                && pointer.is_some_and(|point| self.hide_flyout_open_rect.contains(point));
            // `MouseEvent.buttons !== 0`: a button is held, i.e. the same condition upstream
            // reads as `e.buttons` in `onmouseleave`.
            let held = ui.input(|input| input.pointer.any_down());
            let inside = over_categories || over_flyout || over_placeholder;
            let entered = inside && !self.flyout_hover_inside;
            let left = !inside && self.flyout_hover_inside;
            self.flyout_hover_inside = inside;

            if entered {
                // `if (!e || e.buttons === 0 || toolbox has blocklyToolboxDelete)` — open
                // (userscript.js:63-78). scratch-blocks adds `blocklyToolboxDelete` to the toolbox
                // for the whole drag of a deletable block (core/block_dragger.js:183-188).
                let dragging = self.drag.is_some();
                let toolbox_delete = dragging && over_categories && self.dragged_is_deletable();
                if !dragging || toolbox_delete {
                    self.set_flyout_open(now, true, speed);
                }
                // `closeOnMouseUp = false` — only close if the mouseup happens outside
                // (userscript.js:79).
                self.flyout_close_on_release = false;
            } else if left {
                if self.flyout_lock.unwrap_or(false) {
                    // userscript.js:83
                } else if held || self.drag.is_some() {
                    // `if (e && e.buttons) { closeOnMouseUp = true; return; }` — "dragging a block
                    // or scrollbar" closes on the next mouseup and must NOT close now
                    // (userscript.js:84-87).
                    //
                    // The upstream test is the *event's* `buttons`, not the drag state: a real
                    // `mouseleave` carries the buttons that are down when it fires. Reading
                    // `self.drag` here is one frame too early, because `start_drag` runs later in
                    // the same frame (`input.rs`), so a press-and-move-off-the-palette frame saw
                    // `drag == None` and closed the palette before the drag even began.
                    self.flyout_close_on_release = true;
                } else {
                    self.set_flyout_open(now, false, speed);
                }
            } else if (held || self.drag.is_some()) && !inside && !self.flyout_lock.unwrap_or(false)
            {
                // A drag that left the palette without a leaving event still arms the deferred
                // close, which is what userscript.js:84-87 does for the scrollbar case.
                self.flyout_close_on_release = true;
            }
        }
        self.options.show_flyout = self.flyout_progress > 0.0;
        self.advance_flyout_slide(now);
        if self.flyout_slide.is_some() {
            // Drive the CSS `transition: margin` frames (userscript.js:31-35, style.css:33-36).
            ui.ctx().request_repaint();
        }
        self.publish_debug_flyout();
    }

    /// Add or remove `sa-flyoutClose`; the userstyle animates the resulting `margin` change
    /// (style.css:33-45) over the duration `setTransition` writes inline (userscript.js:31-35).
    /// Interrupting a running transition restarts from the current interpolated `margin`
    /// (CSS Transitions Level 1 §4.2), which `flyout_progress` already holds.
    fn set_flyout_open(&mut self, now: f64, open: bool, duration: f64) {
        self.flyout_visible = open;
        let to = if open { 1.0 } else { 0.0 };
        let from = self.flyout_progress;
        self.flyout_elapsed = 0.0;
        if duration <= 0.0 || (from - to).abs() < f32::EPSILON {
            self.flyout_progress = to;
            self.flyout_slide = None;
            self.flyout_elapsed = duration.max(0.0);
            return;
        }
        self.flyout_seq += 1;
        self.flyout_slide = Some(FlyoutSlide {
            from,
            to,
            start: now,
            duration,
        });
    }

    fn advance_flyout_slide(&mut self, now: f64) {
        let Some(slide) = self.flyout_slide.as_ref() else {
            return;
        };
        // The time/value pair the Verify suite reads (`publish_debug_flyout`) must describe the
        // same instant: a wasm frame can take ~200 ms on a CI software GPU, so the moment the
        // page samples the mirror is not the time the progress was computed at.
        self.flyout_elapsed = (now - slide.start).clamp(0.0, slide.duration);
        if now >= slide.end() {
            self.flyout_progress = slide.to;
            self.flyout_slide = None;
            return;
        }
        self.flyout_progress = slide.value(now);
    }

    /// Publishes the palette state for the Verify suite
    /// (`tools/verify/extras/verify_hide_flyout.mjs`). Only runs when the page defines a
    /// `window.__rwBlocksDebug` object, so it never allocates in normal use.
    fn publish_debug_flyout(&self) {
        #[cfg(target_arch = "wasm32")]
        self.publish_debug_flyout_wasm();
    }

    #[cfg(target_arch = "wasm32")]
    fn publish_debug_flyout_wasm(&self) {
        use js_sys::wasm_bindgen::{JsCast as _, JsValue};
        let global = js_sys::global();
        let Ok(target) = js_sys::Reflect::get(&global, &JsValue::from_str("__rwBlocksDebug"))
        else {
            return;
        };
        let Some(target) = target.dyn_ref::<js_sys::Object>() else {
            return;
        };
        let open = self.hide_flyout_open_rect;
        let slid = self.slid_flyout_frame(
            open,
            rw_i18n::is_rtl(),
            self.hide_flyout_active,
            self.flyout_progress,
        );
        let rect = |r: Rect| {
            let array = js_sys::Array::new();
            for value in [r.left(), r.top(), r.width(), r.height()] {
                array.push(&JsValue::from(f64::from(value)));
            }
            JsValue::from(array)
        };
        let set = |key: &str, value: JsValue| {
            let _ = js_sys::Reflect::set(target, &JsValue::from_str(key), &value);
        };
        set("flyoutOpen", rect(open));
        set("flyout", rect(slid));
        set("progress", JsValue::from(f64::from(self.flyout_progress)));
        // The progress above was computed at `flyout_clock`; publish how far into the transition
        // that instant is and which transition it belongs to (see `advance_flyout_slide`).
        set(
            "slideElapsedMs",
            JsValue::from(self.flyout_elapsed * 1000.0),
        );
        set("slideSeq", JsValue::from(self.flyout_seq as f64));
        set("sliding", JsValue::from(self.flyout_slide.is_some()));
        set("open", JsValue::from(self.flyout_visible));
        set("locked", JsValue::from(self.flyout_lock.unwrap_or(false)));
        set(
            "categorySelected",
            JsValue::from(self.flyout_category_selected),
        );
        if self.hide_flyout_active && self.flyout_settings.is_some_and(|(t, _, _)| t.shows_lock()) {
            // `.sa-lock-object { transform: translate(calc(var(--sa-flyout-width) - 15px - 32px),
            // 3px) }` with `--sa-flyout-width: 250px` (hide-flyout/style.css:3-4, 63-68).
            let lock = if rw_i18n::is_rtl() {
                Rect::from_min_size(slid.left_top() + vec2(15.0, 3.0), vec2(32.0, 32.0))
            } else {
                Rect::from_min_size(slid.right_top() + vec2(-47.0, 3.0), vec2(32.0, 32.0))
            };
            set("lock", rect(lock));
        }
    }

    /// Whether the block being dragged can be trashed — the condition scratch-blocks keys
    /// `blocklyToolboxDelete` on (`core/block_dragger.js:183-188`, `core/block.js:617-620`).
    fn dragged_is_deletable(&self) -> bool {
        let Some(drag) = &self.drag else {
            return false;
        };
        drag.deletable
    }

    /// `Blockly.Toolbox.prototype.setSelectedItem` wrapper — the "category click" mode's core
    /// (scratch-gui/src/addons/addons/hide-flyout/userscript.js:181-202).
    ///
    /// `should_scroll` mirrors scratch-blocks' second parameter (`core/toolbox.js:443-460`);
    /// `false` marks the initial selection, which the addon ignores (userscript.js:187-189).
    ///
    /// Returns `true` when the palette was open on this category and the click closed it, so the
    /// caller can drop the category's selected highlight (userscript.js:195).
    pub(crate) fn flyout_category_click(&mut self, category: &str, should_scroll: bool) -> bool {
        let Some(settings) = self.addon_settings.clone() else {
            return false;
        };
        if !settings.enabled("hide-flyout")
            || self.flyout_settings.map(|(toggle, _, _)| toggle) != Some(FlyoutToggle::Category)
        {
            return false;
        }
        let previous = self.flyout_selected_category.clone();
        self.flyout_selected_category = Some(category.to_owned());
        if !should_scroll && !self.flyout_category_toggle {
            self.flyout_category_selected = false;
            return false;
        }
        self.flyout_category_selected = true;
        let now = self.flyout_clock;
        let speed = flyout_speed(&settings);
        if previous.as_deref() == Some(category) {
            // Clicking the open category again toggles the palette (userscript.js:190-196).
            self.flyout_category_toggle = !self.flyout_category_toggle;
            if self.flyout_category_toggle {
                self.set_flyout_open(now, true, speed);
                return false;
            }
            self.set_flyout_open(now, false, speed);
            self.flyout_category_selected = false;
            return true;
        }
        if !self.flyout_category_toggle {
            // The first click opens without animating the flyout's scroll to the category
            // (`scrollAnimation = false`, userscript.js:197-201, 212-222).
            self.flyout_skip_scroll_animation = true;
            self.flyout_category_toggle = true;
            self.set_flyout_open(now, true, speed);
        }
        false
    }

    // --- Test accessors for the hide-flyout state machine -------------------------------

    #[cfg(test)]
    pub(crate) fn flyout_visible(&self) -> bool {
        self.flyout_visible
    }

    #[cfg(test)]
    pub(crate) fn flyout_locked(&self) -> bool {
        self.flyout_lock.unwrap_or(false)
    }

    #[cfg(test)]
    pub(crate) fn flyout_progress(&self) -> f32 {
        self.flyout_progress
    }

    #[cfg(test)]
    pub(crate) fn flyout_open_rect(&self) -> Rect {
        self.hide_flyout_open_rect
    }

    #[cfg(test)]
    pub(crate) fn category_highlighted(&self) -> bool {
        self.flyout_category_selected
    }

    #[cfg(test)]
    pub(crate) fn set_flyout_lock_for_test(&mut self, locked: bool) {
        self.flyout_lock = Some(locked);
    }

    #[cfg(test)]
    pub(crate) fn slid_flyout(&self, flyout: Rect) -> Rect {
        self.slid_flyout_frame(
            flyout,
            rw_i18n::is_rtl(),
            self.hide_flyout_active,
            self.flyout_progress,
        )
    }

    /// Port of the modified-click routing shared by `find-bar/userscript.js:748-824` and
    /// `jump-to-def/userscript.js:13-40`.
    ///
    /// Upstream walks `getSurroundParent()` from the clicked block and, for every ancestor:
    /// * a `procedures_definition` focuses Find on that definition's own id;
    /// * a `procedures_call` — only when jump-to-def is disabled — focuses Find on the call;
    /// * `data_variable` / `data_changevariableby` / `data_setvariableto` focus Find on the
    ///   variable id (`block.getVars()[0]`);
    /// * the three broadcast opcodes focus Find on the block id.
    ///
    /// `jump-to-def` intercepts first and wins when it finds a matching definition; otherwise the
    /// Find Bar path runs. An empty-workspace middle click opens the block search popup.
    pub(crate) fn block_gesture(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        workspace: Rect,
    ) -> bool {
        let trigger = response.clicked_by(PointerButton::Middle)
            || response.clicked_by(PointerButton::Primary)
                && ui.input(|input| input.modifiers.shift);
        if !trigger {
            return false;
        }
        let settings = self.addon_settings.clone();
        let Some(pointer) = response
            .interact_pointer_pos()
            .filter(|point| workspace.contains(*point))
        else {
            return false;
        };
        let world = self.view(workspace).world(pointer);
        let viewport = self.viewport(workspace, self.view(workspace));
        let Some(block_id) = self.layout.hit_in(world, viewport).map(|b| b.id.clone()) else {
            if settings
                .as_deref()
                .is_some_and(|settings| settings.enabled("middle-click-popup"))
            {
                self.insert_at = Some(pointer);
                self.press = None;
                return true;
            }
            return false;
        };

        if settings
            .as_deref()
            .is_some_and(|settings| settings.enabled("jump-to-def"))
            && self.jump_to_definition_of(&block_id)
        {
            self.press = None;
            return true;
        }
        if settings
            .as_deref()
            .is_some_and(|settings| settings.enabled("jump-to-def"))
            && self.hook_jump_to_definition(&block_id, workspace)
        {
            self.press = None;
            return true;
        }

        let find_bar = settings
            .as_deref()
            .is_some_and(|settings| settings.enabled("find-bar"));
        let jump_to_def = settings
            .as_deref()
            .is_some_and(|settings| settings.enabled("jump-to-def"));
        let mut cursor = Some(block_id.as_str());
        let mut visited = BTreeSet::new();
        while let Some(id) = cursor
            && visited.insert(id)
        {
            let Some(block) = self.workspace.blocks.get(id) else {
                break;
            };
            if find_bar {
                // find-bar/userscript.js:767-822
                let focus = match block.opcode.as_str() {
                    "procedures_definition" => Some(FindFocus::Block(id.to_owned())),
                    "procedures_call" if !jump_to_def => Some(FindFocus::Block(id.to_owned())),
                    "data_variable" | "data_changevariableby" | "data_setvariableto" => block
                        .fields
                        .get("VARIABLE")
                        .and_then(|field| field.id.clone())
                        .map(FindFocus::Variable),
                    "event_whenbroadcastreceived"
                    | "event_broadcastandwait"
                    | "event_broadcast" => Some(FindFocus::Block(id.to_owned())),
                    _ => None,
                };
                if let Some(focus) = focus {
                    self.find_focus = Some(focus);
                    self.press = None;
                    return true;
                }
            }
            cursor = surround_parent(&self.workspace, id);
        }
        false
    }

    /// 埋め込み側の opcode に対する jump-to-def。Scratch と同じく statement input の親だけをたどる。
    fn hook_jump_to_definition(&self, start_block_id: &str, workspace: Rect) -> bool {
        let Some(hooks) = self.hooks.clone() else {
            return false;
        };
        let mut cursor = Some(start_block_id.to_owned());
        let mut visited = BTreeSet::new();
        while let Some(id) = cursor {
            if !visited.insert(id.clone()) {
                break;
            }
            let handled = {
                let Some(model_block) = self.workspace.blocks.get(&id) else {
                    break;
                };
                let Some(block) = self.layout.block(&id) else {
                    break;
                };
                hooks.jump_to_definition(BlockView {
                    id: &id,
                    opcode: &model_block.opcode,
                    position: block.at,
                    screen_rect: self.view(workspace).rect(block.bounds),
                    field: None,
                })
            };
            if handled {
                return true;
            }
            cursor = surround_parent(&self.workspace, &id).map(str::to_owned);
        }
        false
    }

    /// Port of `scratch-gui addons/jump-to-def/userscript.js:13-40`. The upstream loop walks
    /// `block.getSurroundParent()`, which skips the plain next-block chain
    /// (`scratch-blocks/core/block.js:468-480`): only a block attached through a *statement
    /// input* is a surround parent. The loop therefore never treats a previous sibling as an
    /// ancestor, and it keeps walking after a failed procedure match instead of stopping at the
    /// first call. Only top-level `procedures_definition` blocks with a matching proccode count.
    pub(crate) fn jump_to_definition_of(&mut self, start_block_id: &str) -> bool {
        let Some(settings) = self.addon_settings.as_deref() else {
            return false;
        };
        if !settings.enabled("jump-to-def") {
            return false;
        }
        let definitions: Vec<_> = self
            .workspace
            .blocks
            .iter()
            .filter(|(id, _)| self.workspace.roots.contains(*id))
            .filter(|(_, block)| block.opcode == "procedures_definition")
            .filter_map(|(id, block)| {
                let child = block.inputs.get("custom_block")?.visible()?;
                let code = self
                    .workspace
                    .blocks
                    .get(child)?
                    .mutation
                    .as_ref()?
                    .attr("proccode")?;
                (!code.is_empty()).then_some(Procedure { code, block_id: id })
            })
            .collect();
        if definitions.is_empty() {
            return false;
        }
        let mut cursor = Some(start_block_id);
        let mut visited = BTreeSet::new();
        while let Some(id) = cursor
            && visited.insert(id)
        {
            let Some(source) = self.workspace.blocks.get(id) else {
                break;
            };
            if source.opcode == "procedures_call" {
                let code = source
                    .mutation
                    .as_ref()
                    .and_then(|mutation| mutation.attr("proccode"));
                if let Some(def_id) = settings
                    .jump_to_definition(true, code, &definitions)
                    .map(str::to_owned)
                {
                    self.focus_block(&def_id);
                    return true;
                }
            }
            cursor = surround_parent(&self.workspace, id);
        }
        false
    }

    pub fn show_insert(
        &mut self,
        ctx: &Context,
        settings: &SettingsStore,
        tools: &mut BlockAddons,
        rt: &mut dyn Runtime,
    ) {
        if !settings.enabled("middle-click-popup") {
            tools.show_insert(
                ctx,
                settings,
                self.workspace_rect,
                &[],
                |_, _, _, _, _, _| {},
            );
            return;
        }
        if let Some(at) = self.insert_at.take() {
            tools.open_insert(settings, at);
        }
        if !tools.needs_insert_choices(ctx) {
            return;
        }
        let mut roots = BTreeMap::new();
        let mut choices: Vec<_> = self
            .flyout
            .workspace
            .roots
            .iter()
            .filter_map(|id| {
                let block = self.flyout.workspace.blocks.get(id)?;
                let placed = self.flyout.layout.block(id)?;
                let key = flyout_key(block);
                if roots.contains_key(&key) {
                    return None;
                }
                roots.insert(key.clone(), id);
                let definition = definitions::definition(&self.definitions, &block.opcode);
                let (parts, label, aliases) = build_block_choice(
                    &self.flyout.workspace,
                    &self.flyout.layout,
                    id,
                    definition,
                    &key,
                );
                // scratch-gui addons/middle-click-popup/BlockRenderer.js:136-145.
                let preview_height: f32 = if placed.measure.outline.shape.reporter() {
                    48.0
                } else {
                    62.0
                };
                Some(BlockChoice {
                    label,
                    opcode: key,
                    category: definition
                        .map(|def| def.category.clone())
                        .unwrap_or_default(),
                    parts,
                    aliases,
                    // The shared renderer also draws hat overhangs and statement mouths.
                    preview_height: preview_height.max(placed.bounds.height()),
                })
            })
            .collect();
        // scratch-gui addons/middle-click-popup/userscript.js:117-120.
        choices.sort_by_key(|choice| {
            let category_priority = match choice.category.as_str() {
                "data" => 1_i32,
                "operators" => 0,
                _ => -1,
            };
            std::cmp::Reverse(category_priority - i32::from(choice.opcode.starts_with("data_")))
        });
        let insert = tools.show_insert(
            ctx,
            settings,
            self.workspace_rect,
            &choices,
            |painter, row, slot, choice, args, zoom| {
                let Some(palette) = self.flyout.palette else {
                    return;
                };
                let root = roots[&choice.opcode];
                let mut preview = model::Workspace::default();
                let mut ids = 0;
                let Some(id) =
                    preview.import(&self.flyout.workspace, root, Pos2::ZERO, false, || {
                        ids += 1;
                        ids.to_string()
                    })
                else {
                    return;
                };
                apply_insert_args(&mut preview, &id, args);
                // The popup paints its previews at `zoom` (its own scale), not the workspace zoom,
                // so bake the outlines for that on-screen size.
                let layout = Layout::build_with_flatten(
                    ctx,
                    &preview,
                    &self.definitions,
                    palette,
                    Some(rw_addons::theme::StackAppearance::Flyout),
                    |_, arg| arg.choices(),
                    None,
                    crate::geometry::Flatten::new(zoom, painter.pixels_per_point()),
                );
                let Some(script) = layout.scripts.first() else {
                    return;
                };
                // scratch-gui addons/middle-click-popup/userscript.js:307-313 starts each preview
                // 5 CSS px from the left of the results list.
                let anchor = pos2(row.left() + 5.0, row.center().y);
                let origin = anchor - vec2(script.bounds.left(), script.bounds.center().y) * zoom;
                render::draw(
                    painter,
                    &layout,
                    row,
                    View { origin, zoom },
                    None,
                    slot,
                    None,
                    &[],
                    None,
                    None,
                    Vec::new(),
                );
            },
        );
        let Some(insert) = insert else {
            return;
        };
        let root = roots[&insert.opcode].clone();
        let before = self.workspace.clone();
        let source = self.flyout.workspace.clone();
        let mut workspace = std::mem::take(&mut self.workspace);
        let position =
            settings.snap_script(self.view(self.workspace_rect).world(insert.screen_position));
        let imported = workspace.import(&source, &root, position, true, || self.new_id());
        if let Some(root_id) = imported.as_deref() {
            apply_insert_args(&mut workspace, root_id, &insert.args);
        }
        self.selected_block = imported;
        self.workspace = workspace;
        self.finish(before, rt);
    }

    /// Find Bar rows for the current target and tab, memoized per [`Editor::find_items_uncached`]
    /// input.
    ///
    /// `find_items_uncached` walks every script and, for custom blocks, every script again per
    /// definition — quadratic in the number of stacks, and it used to run once per frame while the
    /// dropdown was open (that report: 3010 blocks, 60 FPS → 18). The rows only change when the
    /// layout is rebuilt (workspace, definitions, palette), the editing target or tab changes, or
    /// the language changes (the labels are localized), so cache on exactly those.
    pub fn find_items(&mut self, state: &AppState) -> std::rc::Rc<Vec<FindItem>> {
        let key = find_items_key(
            self.search_generation,
            state.editing_target.as_deref(),
            state.tab,
            rw_i18n::revision(),
            // Names shown on the Costumes/Sounds tabs and the Stage globals read from the
            // target list rather than the workspace.
            target_assets_key(state),
        );
        if let Some((cached, items)) = &self.find_cache
            && *cached == key
        {
            return items.clone();
        }
        let items = std::rc::Rc::new(self.find_items_uncached(state));
        self.find_cache = Some((key, items.clone()));
        items
    }

    fn find_items_uncached(&self, state: &AppState) -> Vec<FindItem> {
        let mut items = Vec::new();
        let active_target = state.editing();
        match state.tab {
            rw_core::EditorTab::Code => {
                if let Some(target) = active_target {
                    let target_id = target.id.as_str();
                    // 1. Event hats & clone hats (grouped by label)
                    let mut hat_groups: BTreeMap<String, Vec<Location>> = BTreeMap::new();
                    for script in &self.layout.scripts {
                        let Some(root_block) = self.workspace.blocks.get(&script.root) else {
                            continue;
                        };
                        if root_block.shadow {
                            continue;
                        }
                        if is_event_hat(&root_block.opcode) {
                            let label = self
                                .layout
                                .block(&script.root)
                                .map(|b| block_label(b, &root_block.opcode))
                                .unwrap_or_else(|| root_block.opcode.replace('_', " "));
                            hat_groups.entry(label).or_default().push(Location::Block {
                                target: target_id.to_owned(),
                                block: script.root.clone(),
                            });
                        }
                    }
                    for (label, locs) in hat_groups {
                        let first = locs[0].clone();
                        items.push(FindItem {
                            label,
                            detail: "event".into(),
                            kind: FindKind::Event,
                            location: first,
                            instances: locs,
                        });
                    }

                    // 2. Custom block definitions + all calls (definition first, then calls)
                    for script in &self.layout.scripts {
                        let Some(root_block) = self.workspace.blocks.get(&script.root) else {
                            continue;
                        };
                        if root_block.opcode != "procedures_definition" {
                            continue;
                        }
                        let Some(proto_id) = root_block
                            .inputs
                            .get("custom_block")
                            .and_then(model::Input::visible)
                        else {
                            continue;
                        };
                        let Some(proccode) = self
                            .workspace
                            .blocks
                            .get(proto_id)
                            .and_then(|b| b.mutation.as_ref())
                            .and_then(|m| m.attr("proccode"))
                        else {
                            continue;
                        };
                        let mut locs = vec![Location::Block {
                            target: target_id.to_owned(),
                            block: script.root.clone(),
                        }];
                        for s in &self.layout.scripts {
                            for placed in &s.blocks {
                                if let Some(b) = self.workspace.blocks.get(&placed.id)
                                    && b.opcode == "procedures_call"
                                    && b.mutation.as_ref().and_then(|m| m.attr("proccode"))
                                        == Some(proccode)
                                {
                                    locs.push(Location::Block {
                                        target: target_id.to_owned(),
                                        block: placed.id.clone(),
                                    });
                                }
                            }
                        }
                        items.push(FindItem {
                            label: format!("define {proccode}"),
                            detail: "define".into(),
                            kind: FindKind::Define,
                            location: locs[0].clone(),
                            instances: locs,
                        });
                    }

                    // 3. Variables, Lists, and Broadcasts with all references in current target
                    let mut var_uses: BTreeMap<String, Vec<Location>> = BTreeMap::new();
                    let mut broadcast_uses: BTreeMap<String, Vec<Location>> = BTreeMap::new();
                    for script in &self.layout.scripts {
                        for placed in &script.blocks {
                            let Some(block) = self.workspace.blocks.get(&placed.id) else {
                                continue;
                            };
                            for (fname, field) in &block.fields {
                                if fname == "BROADCAST_OPTION" && !field.text.is_empty() {
                                    let target_block = if block.shadow {
                                        self.workspace
                                            .parent_of(&placed.id)
                                            .map(|s| s.parent().clone())
                                            .unwrap_or_else(|| placed.id.clone())
                                    } else {
                                        placed.id.clone()
                                    };
                                    broadcast_uses.entry(field.text.clone()).or_default().push(
                                        Location::Block {
                                            target: target_id.to_owned(),
                                            block: target_block,
                                        },
                                    );
                                } else if let Some(var_id) = &field.id
                                    && self.workspace.variables.contains_key(var_id)
                                {
                                    var_uses.entry(var_id.clone()).or_default().push(
                                        Location::Block {
                                            target: target_id.to_owned(),
                                            block: placed.id.clone(),
                                        },
                                    );
                                }
                            }
                        }
                    }
                    let mut seen_vars: BTreeSet<String> = BTreeSet::new();
                    for (var_id, var) in &self.workspace.variables {
                        if var.kind == "broadcast_msg" {
                            continue;
                        }
                        seen_vars.insert(var_id.clone());
                        let locs = var_uses.get(var_id).cloned().unwrap_or_default();
                        let is_list = var.kind == "list";
                        let detail = match (is_list, var.local) {
                            (true, true) => "list",
                            (true, false) => "LIST",
                            (false, true) => "var",
                            (false, false) => "VAR",
                        };
                        let location = locs.first().cloned().unwrap_or_else(|| Location::Block {
                            target: target_id.to_owned(),
                            block: String::new(),
                        });
                        items.push(FindItem {
                            label: var.name.clone(),
                            detail: detail.into(),
                            kind: if is_list {
                                FindKind::List
                            } else {
                                FindKind::Variable
                            },
                            location,
                            instances: locs,
                        });
                    }
                    // Include Stage global variables/lists even if not serialized into the sprite workspace XML.
                    if let Some(stage) = state.targets.iter().find(|t| t.is_stage) {
                        for var in &stage.variables {
                            if var.kind == "broadcast_msg" || !seen_vars.insert(var.id.clone()) {
                                continue;
                            }
                            let locs = var_uses.get(&var.id).cloned().unwrap_or_default();
                            let is_list = var.kind == "list";
                            let location =
                                locs.first().cloned().unwrap_or_else(|| Location::Block {
                                    target: target_id.to_owned(),
                                    block: String::new(),
                                });
                            items.push(FindItem {
                                label: var.name.clone(),
                                detail: if is_list { "LIST" } else { "VAR" }.into(),
                                kind: if is_list {
                                    FindKind::List
                                } else {
                                    FindKind::Variable
                                },
                                location,
                                instances: locs,
                            });
                        }
                    }
                    for (msg_name, locs) in broadcast_uses {
                        items.push(FindItem {
                            label: msg_name,
                            detail: "event".into(),
                            kind: FindKind::Broadcast,
                            location: locs[0].clone(),
                            instances: locs,
                        });
                    }
                }
            }
            rw_core::EditorTab::Costumes => {
                if let Some(target) = active_target {
                    for (index, item) in target.costumes.iter().enumerate() {
                        let loc = Location::Costume {
                            target: target.id.clone(),
                            index,
                        };
                        items.push(FindItem {
                            label: item.name.clone(),
                            detail: format!("#{}", index + 1),
                            kind: FindKind::Costume,
                            location: loc.clone(),
                            instances: vec![loc],
                        });
                    }
                }
            }
            rw_core::EditorTab::Sounds => {
                if let Some(target) = active_target {
                    for (index, item) in target.sounds.iter().enumerate() {
                        let loc = Location::Sound {
                            target: target.id.clone(),
                            index,
                        };
                        items.push(FindItem {
                            label: item.name.clone(),
                            detail: format!("#{}", index + 1),
                            kind: FindKind::Sound,
                            location: loc.clone(),
                            instances: vec![loc],
                        });
                    }
                }
            }
            rw_core::EditorTab::Variables => {}
        }
        items
    }

    /// ブロックの左端を優先して表示する。全体が入るときだけ右端も合わせる。
    pub fn focus_block_start(&mut self, id: &str) -> bool {
        let Some(block) = self.layout.block(id) else {
            return false;
        };
        if self.workspace_rect.is_positive() {
            let view = self.view(self.workspace_rect);
            let top_left = view.point(block.at);
            let size = block.measure.outline.size * view.zoom;
            let min = self.workspace_rect.min + vec2(32.0, 32.0);
            let max = self.workspace_rect.max - vec2(8.0, 8.0);
            let right = top_left.x + size.x;
            let bottom = top_left.y + size.y;
            let available_x = (max.x - min.x).max(0.0);
            let available_y = (max.y - min.y).max(0.0);
            let mut delta = Vec2::ZERO;

            if size.x > available_x || top_left.x < min.x {
                delta.x = min.x - top_left.x;
            } else if right > max.x {
                delta.x = max.x - right;
            }
            if size.y > available_y || top_left.y < min.y {
                delta.y = min.y - top_left.y;
            } else if bottom > max.y {
                delta.y = max.y - bottom;
            }
            self.pan += delta;
        }
        self.flash_pending = Some(id.to_owned());
        true
    }

    pub fn focus_block(&mut self, id: &str) -> bool {
        let Some(block) = self.layout.block(id) else {
            return false;
        };
        if self.scroll_view_rect.is_positive() {
            let parents = self.workspace.parents();
            let mut root = id;
            let mut base = id;
            // find-bar/blockly/Utils.js:85-109,121-126 and scratch-blocks/core/block.js:468-479.
            while let Some(socket) = parents.get(root) {
                root = socket.parent();
                if matches!(socket, model::Socket::Input(..))
                    && self.workspace.blocks[base]
                        .shape(&self.definitions)
                        .reporter()
                {
                    base = root;
                }
            }
            let view = self.view(self.workspace_rect);
            let root = self.layout.block(root).unwrap_or(block);
            let base = self.layout.block(base).unwrap_or(block);
            // Scratch's RTL SVG path extends left of its group origin, whereas RustWarp
            // stores the left edge (block_svg.js:366–382, block_render_svg_vertical.js:1171–1173).
            let root_x = if rw_i18n::is_rtl() {
                root.at.x + root.measure.outline.size.x
            } else {
                root.at.x
            };
            let anchor = view.point(pos2(root_x, base.at.y));
            let bounds = Rect::from_min_size(anchor, block.measure.outline.size);
            // find-bar/blockly/Utils.js:19-20,95-104 uses 32 CSS px and a 4px tolerance.
            let offset = vec2(32.0, 32.0);
            let destination = self.scroll_view_rect.min + offset;
            let visible =
                Rect::from_min_max(destination - vec2(4.0, 4.0), self.scroll_view_rect.max);
            if !visible.contains_rect(bounds) {
                // Utils.js:102–109 and core/workspace_svg.js:2165–2174:
                // the content origin cancels when the scrollbar offset becomes a translation.
                self.pan += destination - anchor;
            }
        }
        self.flash_pending = Some(id.to_owned());
        true
    }

    pub fn current_target(&self) -> Option<&str> {
        self.target.as_deref()
    }

    /// 対象のワークスペースが、切り替えキャッシュに残っているか。
    pub fn target_cached(&self, target: &str) -> bool {
        self.target_cache
            .iter()
            .any(|entry| entry.target == target && Some(entry.palette) == self.palette_signature)
    }

    /// 変数一覧のような全対象共通の状態が変わったとき、古い対象を捨てる。
    pub fn clear_target_cache(&mut self) {
        self.target_cache.clear();
    }
}

/// `Blockly.Block.getSurroundParent` (`scratch-blocks/core/block.js:468-480`): walk up the parent
/// chain while each parent is reached through a `next` connection, and return the first ancestor
/// attached through any other socket (a statement input). Unlike [`Workspace::parent_of`] this
/// deliberately skips the previous-sibling chain, so a block inside a C-block reports the C-block
/// while a block stacked under a plain block reports nothing.
pub(crate) fn surround_parent<'a>(
    workspace: &'a model::Workspace,
    mut block: &'a str,
) -> Option<&'a str> {
    loop {
        match workspace.parent_of(block)? {
            // A block reached through a `next` connection is a plain stack sibling, not a
            // surround parent; keep walking up (`block.js:471-477`).
            model::Socket::Next(parent) => {
                block = workspace.blocks.get_key_value(parent.as_str())?.0.as_str();
            }
            // Any other socket (a statement input) makes that block the surround parent.
            model::Socket::Input(parent, _) => {
                return Some(workspace.blocks.get_key_value(parent.as_str())?.0.as_str());
            }
        }
    }
}

fn is_event_hat(opcode: &str) -> bool {
    matches!(
        opcode,
        "event_whenflagclicked"
            | "event_whenkeypressed"
            | "event_whenthisspriteclicked"
            | "event_whenstageclicked"
            | "event_whenbackdropswitchesto"
            | "event_whengreaterthan"
            | "event_whenbroadcastreceived"
            | "control_start_as_clone"
    )
}

fn image_token(source: &str) -> Option<&'static str> {
    if source.ends_with("rotate-right.svg") {
        Some(rw_i18n::addon_msg_or(
            "_general/blocks/clockwise",
            "clockwise",
        ))
    } else if source.ends_with("rotate-left.svg") {
        Some(rw_i18n::addon_msg_or(
            "_general/blocks/anticlockwise",
            "anti-clockwise",
        ))
    } else if source.ends_with("green-flag.svg") {
        Some(rw_i18n::addon_msg_or("_general/blocks/green-flag", "flag"))
    } else {
        None
    }
}

fn flyout_key(block: &model::Block) -> String {
    block
        .mutation
        .as_ref()
        .and_then(|mutation| mutation.attr("proccode"))
        .map(str::to_owned)
        .unwrap_or_else(|| block.opcode.clone())
}

/// Hashes the parts of [`AppState`] that `find_items` reads outside the workspace: the editing
/// target's costume and sound names (Costumes/Sounds tabs) and the Stage's global variables
/// (merged into the Code tab even when they are not serialized into the sprite workspace XML).
fn target_assets_key(state: &AppState) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    if let Some(stage) = state.targets.iter().find(|target| target.is_stage) {
        for variable in &stage.variables {
            variable.id.hash(&mut hasher);
            variable.name.hash(&mut hasher);
            variable.kind.hash(&mut hasher);
        }
    }
    if let Some(target) = state.editing() {
        for costume in &target.costumes {
            costume.name.hash(&mut hasher);
        }
        for sound in &target.sounds {
            sound.name.hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// Every input [`Editor::find_items`] memoizes on. Any change here must produce different items.
fn find_items_key(
    search_generation: u64,
    target: Option<&str>,
    tab: rw_core::EditorTab,
    translations: usize,
    target_assets: u64,
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    search_generation.hash(&mut hasher);
    target.hash(&mut hasher);
    std::mem::discriminant(&tab).hash(&mut hasher);
    translations.hash(&mut hasher);
    target_assets.hash(&mut hasher);
    hasher.finish()
}

fn block_label(block: &layout::PlacedBlock, fallback: &str) -> String {
    let label = block
        .measure
        .decorations
        .iter()
        .filter_map(|decoration| match decoration {
            layout::Visual::Text { text, .. } => Some(text.as_str()),
            layout::Visual::Image { source, .. } => image_token(source),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ");
    if label.is_empty() {
        fallback.replace('_', " ")
    } else {
        label
    }
}

fn build_block_choice(
    workspace: &model::Workspace,
    layout: &layout::Layout,
    block_id: &str,
    definition: Option<&definitions::Definition>,
    fallback: &str,
) -> (Vec<ChoicePart>, String, Vec<String>) {
    let mut parts = Vec::new();
    let mut aliases = Vec::new();
    if let Some(block) = workspace.blocks.get(block_id) {
        if block.opcode == "motion_turnright" {
            aliases.extend(["right".into(), "cw".into(), "clockwise".into()]);
        } else if block.opcode == "motion_turnleft" {
            aliases.extend(["left".into(), "ccw".into(), "counterclockwise".into()]);
        } else if block.opcode == "event_whenflagclicked" {
            aliases.extend(["flag".into(), "green flag".into(), "gf".into()]);
        }
        if let Some(def) = definition {
            for (raw_message, args, _) in &def.rows {
                let message = definitions::message(raw_message);
                let mut rest = message.as_ref();
                while let Some(pct) = rest.find('%') {
                    let before = rest[..pct].trim();
                    if !before.is_empty() {
                        parts.push(ChoicePart::Literal(before.to_owned()));
                    }
                    let after = &rest[pct + 1..];
                    let digits_len = after.bytes().take_while(|b| b.is_ascii_digit()).count();
                    if digits_len == 0 {
                        rest = after;
                        continue;
                    }
                    let idx: usize = after[..digits_len].parse().unwrap_or(0);
                    rest = &after[digits_len..];
                    if let Some(arg) = idx.checked_sub(1).and_then(|i| args.get(i)) {
                        match arg.kind.as_str() {
                            "field_image" => {
                                if let Some(tok) = image_token(&arg.src) {
                                    parts.push(ChoicePart::Literal(tok.to_owned()));
                                }
                            }
                            "input_statement" => {}
                            "input_value" => {
                                let default = block
                                    .inputs
                                    .get(&arg.name)
                                    .and_then(model::Input::visible)
                                    .and_then(|cid| workspace.blocks.get(cid))
                                    .and_then(|child| child.fields.values().next())
                                    .map(|f| f.text.clone())
                                    .unwrap_or_default();
                                parts.push(ChoicePart::Input {
                                    name: arg.name.clone(),
                                    default,
                                    options: Vec::new(),
                                });
                            }
                            _ => {
                                let default = block
                                    .fields
                                    .get(&arg.name)
                                    .map(|f| f.text.clone())
                                    .unwrap_or_else(|| arg.default_value());
                                let options =
                                    arg.choices().into_iter().map(|(lbl, _)| lbl).collect();
                                parts.push(ChoicePart::Input {
                                    name: arg.name.clone(),
                                    default,
                                    options,
                                });
                            }
                        }
                    }
                }
                let tail = rest.trim();
                if !tail.is_empty() {
                    parts.push(ChoicePart::Literal(tail.to_owned()));
                }
            }
        }
    }
    let label = if !parts.is_empty() {
        parts
            .iter()
            .map(|p| match p {
                ChoicePart::Literal(text) => text.clone(),
                ChoicePart::Input { default, .. } => {
                    if default.is_empty() {
                        "()".to_owned()
                    } else {
                        format!("({default})")
                    }
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        layout
            .block(block_id)
            .map(|b| block_label(b, fallback))
            .unwrap_or_else(|| fallback.to_owned())
    };
    (parts, label, aliases)
}

fn apply_insert_args(workspace: &mut model::Workspace, root_id: &str, args: &[(String, String)]) {
    if args.is_empty() {
        return;
    }
    for (name, value) in args {
        let mut target_shadow: Option<Id> = None;
        if let Some(root) = workspace.blocks.get_mut(root_id) {
            if let Some(field) = root.fields.get_mut(name) {
                field.text.clone_from(value);
                continue;
            }
            if let Some(input) = root.inputs.get(name) {
                target_shadow = input.visible().cloned();
            }
        }
        if let Some(shadow_id) = target_shadow
            && let Some(shadow) = workspace.blocks.get_mut(&shadow_id)
        {
            let key = ["NUM", "TEXT", "VALUE"]
                .into_iter()
                .find(|k| shadow.fields.contains_key(*k))
                .map(str::to_owned)
                .or_else(|| shadow.fields.keys().next().cloned());
            if let Some(key) = key
                && let Some(field) = shadow.fields.get_mut(&key)
            {
                field.text.clone_from(value);
            }
        }
    }
}

impl Editor {
    /// Port of `scratch-gui addons/editor-devtools/DevTools.js:194-283` `doCleanUp()`.
    ///
    /// One undo group (a single `finish`) covers the moves, the orphan deletion and the unused
    /// local variable/list removal, mirroring `UndoGroup.startUndoGroup/endUndoGroup`
    /// (`editor-devtools/UndoGroup.js:10-31`). On the web the questions are answered with the
    /// browser's blocking `confirm()`; on native they are queued into a [`widgets::CleanUpRun`]
    /// dialog so both kinds of prompt are asked (no prompt is silently skipped or overwritten).
    pub(crate) fn cleanup_plus(&mut self, make_space: Option<&str>, rt: &mut dyn Runtime) {
        use rw_addons::blocks::confirm;

        // `DevTools.js:195-196`: `makeSpaceForBlock = block && block.getRootBlock()`.
        let root_for = |id: &str| {
            self.layout
                .scripts
                .iter()
                .find(|script| script.blocks.iter().any(|block| block.id == id))
                .map(|script| script.root.clone())
        };
        let make_space_root = make_space.and_then(root_for);

        // `DevTools.js:330` iterates `w.getTopBlocks()`, whose order is `workspace.roots`; the
        // column running-average is order-dependent, so capture this order once, as owned data
        // (the run may span frames while dialogs are open).
        let bounds: Vec<widgets::CleanUpBounds> =
            self.layout
                .scripts
                .iter()
                .filter_map(|script| {
                    let root = self.workspace.blocks.get(&script.root)?;
                    // `DevTools.js:338-359`: grow the stack width by each attached comment's right
                    // edge relative to the root block.
                    let width_with_comments =
                        self.workspace
                            .comments
                            .values()
                            .filter(|comment| {
                                comment.block.as_deref().is_some_and(|id| {
                                    script.blocks.iter().any(|block| block.id == id)
                                })
                            })
                            .map(|comment| comment.at.x + comment.size.x - root.at.x)
                            .fold(script.bounds.width(), f32::max);
                    // `getHeightWidth` (`core/block_render_svg_vertical.js:613-624`) returns the
                    // distance from the block's own top-left to the stack's bottom-right, so anchor
                    // at `root.at` (a hat paints above it) to keep `cursorY += height + 72` exact.
                    Some(widgets::CleanUpBounds {
                        id: script.root.clone(),
                        position: root.at,
                        size: script.bounds.max - root.at,
                        width_with_comments,
                        orphan: root.shape(&self.definitions).reporter(),
                    })
                })
                .collect();

        // Questions, in upstream order: orphaned reporters (`:201-203`), then unused local
        // variables and lists (`:245-283`). Each list page asks about one kind.
        let orphan_count = bounds.iter().filter(|b| b.orphan).count();
        let mut pages = Vec::new();
        let mut locals = Vec::new();
        let orphan_page = if orphan_count > 0 && make_space_root.is_none() {
            let page = pages.len();
            pages.push(widgets::CleanUpPage::Orphans(orphan_count));
            Some(page)
        } else {
            None
        };
        if self
            .addon_settings
            .as_deref()
            .is_some_and(|s| s.enabled("editor-devtools"))
        {
            let referenced: BTreeSet<&str> = self
                .workspace
                .blocks
                .values()
                .flat_map(|b| b.fields.values())
                .filter_map(|f| f.id.as_deref())
                .collect();
            for kind in ["", "list"] {
                let local_ids: Vec<&str> = self
                    .workspace
                    .variables
                    .iter()
                    .filter(|(_, v)| v.local && v.kind == kind)
                    .map(|(id, _)| id.as_str())
                    .collect();
                let unused: Vec<Id> = rw_addons::blocks::unused_locals(local_ids, &referenced)
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
                if unused.is_empty() {
                    continue;
                }
                let names: Vec<String> = unused
                    .iter()
                    .filter_map(|id| self.workspace.variables.get(id).map(|v| v.name.clone()))
                    .collect();
                let page = pages.len();
                pages.push(widgets::CleanUpPage::Locals {
                    kind: kind.to_owned(),
                    names,
                });
                locals.push(widgets::CleanUpLocals { ids: unused, page });
            }
        }

        let run = widgets::CleanUpRun {
            before: self.workspace.clone(),
            bounds,
            make_space_root,
            pages,
            locals,
            orphan_page,
            answers: Vec::new(),
            page: 0,
        };

        // Answer as many questions as the host can without a dialog. `confirm()` returns `Some`
        // on the web; native returns `None`, which stops here and shows the queued dialog.
        let mut run = run;
        while run.page < run.pages.len() {
            let message = match &run.pages[run.page] {
                widgets::CleanUpPage::Orphans(count) => widgets::orphaned_reporters_message(*count),
                widgets::CleanUpPage::Locals { kind, names } => {
                    widgets::unused_locals_message_for(kind, names)
                }
            };
            match confirm(&message) {
                Some(answer) => run.answers.push(answer),
                None => {
                    self.dialog = Some(widgets::Dialog::CleanUp(Box::new(run)));
                    return;
                }
            }
            run.page += 1;
        }
        self.finish_clean_up(&run, rt);
    }

    /// Apply a fully answered "Clean up Blocks +" run and record it as one undo entry.
    pub(crate) fn finish_clean_up(&mut self, run: &widgets::CleanUpRun, rt: &mut dyn Runtime) {
        use rw_addons::blocks::{OrphanAction, ScriptBounds, clean_up};

        let orphan_action = match run.orphan_page {
            Some(page) if run.answers.get(page) == Some(&true) => OrphanAction::Delete,
            Some(_) => OrphanAction::KeepColumn,
            None => OrphanAction::Leave,
        };
        let scripts: Vec<ScriptBounds> = run
            .bounds
            .iter()
            .map(|b| ScriptBounds {
                id: b.id.as_str(),
                position: b.position,
                size: b.size,
                width_with_comments: b.width_with_comments,
                orphan_reporter: b.orphan,
            })
            .collect();
        let plan = clean_up(&scripts, run.make_space_root.as_deref(), orphan_action);

        // The run captured `before` when it started; `finish` diffs against it so the moves, the
        // orphan disposal and the variable deletion all land in one undo entry.
        let before = run.before.clone();
        for (root, position) in &plan.moves {
            let Some(original) = self.workspace.blocks.get(*root).map(|block| block.at) else {
                continue;
            };
            if original == *position {
                continue;
            }
            let script: BTreeSet<_> = self
                .workspace
                .descendants(root)
                .into_iter()
                .map(str::to_owned)
                .collect();
            for comment in self.workspace.comments.values_mut() {
                if comment
                    .block
                    .as_deref()
                    .is_some_and(|id| script.contains(id))
                {
                    comment.at += *position - original;
                }
            }
            if let Some(block) = self.workspace.blocks.get_mut(*root) {
                block.at = *position;
            }
        }
        // `DevTools.js:206-210`: `block.dispose()` for each orphaned reporter.
        for id in &plan.orphan_reporters {
            self.workspace.remove_tree(id);
        }
        for group in &run.locals {
            if run.answers.get(group.page) == Some(&true) {
                for id in &group.ids {
                    self.workspace.variables.remove(id);
                }
            }
        }
        self.finish(before, rt);
    }

    pub(crate) fn switch_block(
        &mut self,
        id: &str,
        rule: &rw_addons::switches::BlockSwitch,
        rt: &mut dyn Runtime,
    ) {
        if rule.is_noop {
            return;
        }
        // `block-switching/userscript.js:795-800`: a rule with `fieldValue` only sets `VALUE` on
        // the original reporter and returns, so the block keeps its id, connection and drag/undo
        // identity. Falling through to the reimport path below would replace that identity.
        if let Some(value) = &rule.field_value {
            let before = self.workspace.clone();
            if let Some(field) = self
                .workspace
                .blocks
                .get_mut(id)
                .and_then(|block| block.fields.get_mut("VALUE"))
            {
                field.text.clone_from(value);
                self.finish(before, rt);
            }
            return;
        }
        let before = self.workspace.clone();
        let parent = before.parents().get(id).cloned();
        let at = self
            .layout
            .block(id)
            .map_or(self.context_at, |block| block.at);
        let mut source = before.clone();
        let Some(mut block) = source.blocks.remove(id) else {
            return;
        };
        for name in &rule.split_inputs {
            if let Some(input) = block.inputs.remove(name) {
                if let Some(shadow) = input.shadow {
                    source.remove_tree(&shadow);
                }
                if let Some(active) = input.active.filter(|id| source.blocks.contains_key(id)) {
                    let at = self
                        .layout
                        .block(&active)
                        .map_or(at + vec2(48.0, 48.0), |block| block.at);
                    source.detach(&active, at);
                }
            }
        }
        for (name, opcode) in &rule.remap_shadow_type {
            if let Some(shadow) = block
                .inputs
                .get(name)
                .and_then(|input| input.shadow.as_ref())
                .and_then(|id| source.blocks.get_mut(id))
            {
                let text = shadow
                    .fields
                    .values()
                    .next()
                    .map(|field| field.text.clone())
                    .unwrap_or_default();
                shadow.fields.clear();
                let field = match opcode.as_str() {
                    "text" => "TEXT",
                    "colour_picker" => "COLOUR",
                    _ => "NUM",
                };
                shadow.fields.insert(
                    field.to_owned(),
                    model::Field {
                        text,
                        ..Default::default()
                    },
                );
                shadow.opcode.clone_from(opcode);
            }
        }
        for (old, new) in &rule.remap_input_name {
            if let Some(input) = block.inputs.remove(old) {
                block.inputs.insert(new.clone(), input);
            }
            if let Some(field) = block.fields.remove(old) {
                block.fields.insert(new.clone(), field);
            }
        }
        for (name, values) in &rule.map_field_values {
            let name = rule.remap_input_name.get(name).unwrap_or(name);
            if let Some(field) = block.fields.get_mut(name)
                && let Some(value) = values.get(&field.text)
            {
                field.text.clone_from(value);
            }
        }
        if let Some(opcode) = &rule.opcode {
            block.opcode.clone_from(opcode);
        }
        if !rule.mutate.is_empty() {
            let mutation = block
                .mutation
                .get_or_insert_with(|| model::Xml::new("mutation"));
            for (key, value) in &rule.mutate {
                mutation
                    .attrs
                    .insert(key.clone(), definitions::value_text(value));
            }
        }
        for (name, input) in &rule.create_inputs {
            if block.inputs.contains_key(name) {
                continue;
            }
            let id = self.new_id();
            let random_rgb = (self.sequence as u32).wrapping_mul(0x4b1d_a867);
            let text = definitions::value_text(&input.resolve(random_rgb));
            source.blocks.insert(
                id.clone(),
                model::Block {
                    opcode: input.shadow_type.clone(),
                    shadow: true,
                    fields: BTreeMap::from([(
                        input.field().to_owned(),
                        model::Field {
                            text,
                            ..Default::default()
                        },
                    )]),
                    ..Default::default()
                },
            );
            block.inputs.insert(
                name.clone(),
                model::Input {
                    shadow: Some(id),
                    ..Default::default()
                },
            );
        }
        source.blocks.insert(id.to_owned(), block);
        let mut workspace = source.clone();
        workspace.remove_tree(id);
        let Some(replacement) = workspace.import(&source, id, at, true, || self.new_id()) else {
            return;
        };
        if let Some(parent) = parent {
            let statement = match &parent {
                model::Socket::Next(_) => true,
                model::Socket::Input(parent, name) => before
                    .blocks
                    .get(parent)
                    .and_then(|block| block.inputs.get(name))
                    .is_some_and(|input| input.statement),
            };
            workspace.connect(&replacement, &parent, statement, at);
        }
        self.selected_block = Some(replacement);
        self.workspace = workspace;
        self.finish(before, rt);
    }
}

impl Editor {
    /// `.sa-lock-object` / `.sa-lock-button` — scratch-gui/src/addons/addons/hide-flyout/
    /// style.css:63-99.
    pub(crate) fn draw_flyout_lock(
        &mut self,
        ui: &mut egui::Ui,
        flyout: Rect,
        clip: Rect,
        theme: &Theme,
    ) {
        let Some(settings) = self.addon_settings.as_deref() else {
            return;
        };
        if !settings.enabled("hide-flyout") {
            return;
        }
        let toggle = FlyoutToggle::from_setting(settings.string_setting("hide-flyout", "toggle"));
        // `--hideFlyout-lockDisplay` is `none` in "category click" mode (addon.json
        // customCssVariables).
        if !toggle.shows_lock() {
            return;
        }
        let Some(locked) = self.flyout_lock.as_mut() else {
            return;
        };
        // `.sa-lock-object { transform: translate(calc(var(--sa-flyout-width) - 15px - 32px), 3px) }`
        // with `--sa-flyout-width: 250px` (style.css:3-4, 63-68); RTL mirrors the inset
        // (`translate(15px, 3px)`, style.css:70-72). The flyout is positioned at the open
        // `margin`, so the lock follows the sliding palette.
        let rect = if rw_i18n::is_rtl() {
            Rect::from_min_size(flyout.left_top() + vec2(15.0, 3.0), vec2(32.0, 32.0))
        } else {
            Rect::from_min_size(flyout.right_top() + vec2(-47.0, 3.0), vec2(32.0, 32.0))
        };
        let hit = rect.intersect(clip);
        if !hit.is_positive() {
            return;
        }
        let painter = ui.painter().with_clip_rect(clip);
        let button = ui
            .interact(hit, ui.scope_id().with("flyout-lock"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(if *locked {
                rw_i18n::addon_msg_or("hide-flyout/unlock", "Unlock Palette")
            } else {
                rw_i18n::addon_msg_or("hide-flyout/lock", "Lock Palette")
            });
        // `.sa-lock-button { background-color: var(--editorDarkMode-accent); border: 1px solid
        // var(--editorDarkMode-border); border-radius: 4px }` (style.css:74-82); the locked state
        // swaps to `var(--editorDarkMode-primary)` / `var(--editorDarkMode-primary-variant)`
        // (style.css:84-87). Both variables resolve to `$ui-modal-background`, `$ui-black-transparent`,
        // `$looks-secondary` and `$looks-secondary-dark` (scratch-gui/src/lib/themes/global-styles.css:26-33).
        let (fill, stroke) = if *locked {
            (
                theme.editor_dark_mode.primary,
                theme.editor_dark_mode.primary_variant,
            )
        } else {
            (theme.editor_dark_mode.accent, theme.editor_dark_mode.border)
        };
        painter.rect(
            rect,
            4.0,
            fill,
            egui::Stroke::new(1.0, stroke),
            egui::StrokeKind::Inside,
        );
        // `.sa-lock-button img { width: 20px }` (style.css:92-94).
        let mut icon_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        icon_ui.set_clip_rect(clip);
        rw_addons::blocks::flyout_lock_icon(*locked).paint_at(
            &icon_ui,
            Rect::from_center_size(rect.center(), vec2(20.0, 20.0)),
        );
        if button.clicked() {
            // `lockButton.onclick = () => { flyoutLock = !flyoutLock; updateLockDisplay(); }`
            // (userscript.js:267-270). Locking pins the palette open, so the pointer leaving the
            // flyout (it is already outside the 32×32 lock button) cannot close it again.
            *locked = !*locked;
            ui.ctx().request_repaint();
        }
    }

    pub(crate) fn draw_comment_preview(&mut self, ui: &egui::Ui, canvas: Rect, view: View) {
        let Some(settings) = self
            .addon_settings
            .as_deref()
            .filter(|settings| settings.enabled("editor-comment-previews"))
        else {
            self.comment_hover = None;
            return;
        };
        // `userscript.js:132-150`: a mousedown hides the preview and suppresses it until the mouse
        // moves again (`doNotShowUntilMoveMouse`).
        let pointer_moved = ui.input(|input| input.pointer.delta() != egui::Vec2::ZERO);
        if ui.input(|input| input.pointer.any_pressed()) {
            self.comment_preview_armed = false;
        } else if pointer_moved {
            self.comment_preview_armed = true;
        }
        let pointer = ui
            .ctx()
            .pointer_hover_pos()
            .filter(|point| canvas.contains(*point) && self.drag.is_none());
        // While the preview is visible, updates apply immediately instead of restarting the timer
        // (`userscript.js:10-20`: `afterDelay` short-circuits when not hidden).
        let preview_visible = self.comment_hover.is_some();
        // Computed before the closure so it does not capture `self` immutably for the whole body.
        let viewport = self.viewport(canvas, view);
        let found = pointer.and_then(|point| {
            let world = view.world(point);
            // Collapsed-comment bubble previews gated only by `hover-view`
            // (`userscript.js:94-105`); the thin connector line never shows a preview.
            if settings.bool_setting("editor-comment-previews", "hover-view")
                && let Some((id, comment)) = self.workspace.comments.iter().find(|(_, comment)| {
                    comment.minimized && input::comment_header(comment).contains(world)
                })
            {
                let delay = match settings.string_setting("editor-comment-previews", "delay") {
                    "none" => 0.0,
                    "long" => 0.5,
                    _ => 0.3,
                };
                return Some((
                    id,
                    comment,
                    view.rect(input::comment_header(comment)),
                    delay,
                ));
            }
            let placed = self.layout.hit_in(world, viewport)?;
            let block = self.workspace.blocks.get(&placed.id)?;
            // `hover-view-block` shows the block's own attached comment (`:110-111`).
            if let Some((id, comment)) = self
                .workspace
                .comments
                .iter()
                .find(|(_, comment)| comment.block.as_ref() == Some(&placed.id))
                && let Some(delay) = settings.comment_delay(false)
            {
                return Some((id, comment, view.rect(placed.bounds), delay));
            }
            // `hover-view-procedure` shows the definition's comment for a call (`:112-119`).
            let delay = settings.comment_delay(true)?;
            if block.opcode != "procedures_call" {
                return None;
            }
            let code = block.mutation.as_ref()?.attr("proccode")?;
            let (definition, _) = self.workspace.blocks.iter().find(|(_, def)| {
                def.opcode == "procedures_definition"
                    && def
                        .inputs
                        .get("custom_block")
                        .and_then(model::Input::visible)
                        .and_then(|id| self.workspace.blocks.get(id))
                        .and_then(|block| block.mutation.as_ref())
                        .and_then(|mutation| mutation.attr("proccode"))
                        == Some(code)
            })?;
            let (id, comment) = self
                .workspace
                .comments
                .iter()
                .find(|(_, comment)| comment.block.as_ref() == Some(definition))?;
            Some((id, comment, view.rect(placed.bounds), delay))
        });
        let Some((id, comment, anchor, delay)) = found
            .filter(|_| self.comment_preview_armed)
            .filter(|(_, comment, _, _)| !comment.text.trim().is_empty())
        else {
            self.comment_hover = None;
            return;
        };
        let time = ui.input(|input| input.time);
        let entry = self.comment_hover.get_or_insert_with(|| (id.clone(), time));
        if entry.0 != *id {
            *entry = (id.clone(), time);
        }
        // A visible preview updates immediately; a hidden one waits out the delay
        // (`userscript.js:10-20`).
        let remaining = if preview_visible {
            0.0
        } else {
            f64::from(delay) - (time - entry.1)
        };
        if remaining > 0.0 {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(remaining));
            return;
        }
        // `userscript.js:64-66,132-139`: the outer div is translated to mouse + (8, 8); the inner
        // box draws at that origin. When `follow-mouse` is off the position is pinned at the
        // pointer position from the frame the preview appeared, which is what `paint_comment_preview`
        // uses as its `anchor` origin.
        let anchor = if settings.bool_setting("editor-comment-previews", "follow-mouse") {
            pointer.map_or(anchor, |point| Rect::from_pos(point))
        } else {
            anchor
        };
        rw_addons::blocks::paint_comment_preview(
            ui,
            anchor,
            &comment.text,
            settings.bool_setting("editor-comment-previews", "reduce-transparency"),
            settings,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_core::{AppState, Target, TargetVariable};

    #[test]
    fn find_items_lists_events_stage_variables_and_skips_spurious_entries() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = rw_theme::Theme::default();
        theme.install(&ctx);

        let mut editor = Editor::default();
        editor.workspace.blocks.insert(
            "flag1".into(),
            model::Block {
                opcode: "event_whenflagclicked".into(),
                next: Some("move1".into()),
                ..Default::default()
            },
        );
        editor.workspace.blocks.insert(
            "move1".into(),
            model::Block {
                opcode: "motion_movesteps".into(),
                ..Default::default()
            },
        );
        editor.workspace.roots.push("flag1".into());
        editor.workspace.variables.insert(
            "v_local".into(),
            model::Variable {
                name: "hp".into(),
                kind: String::new(),
                local: true,
                cloud: false,
            },
        );
        ctx.run_ui(egui::RawInput::default(), |_ui| {
            editor.layout = layout::Layout::build(
                &ctx,
                &editor.workspace,
                &editor.definitions,
                Palette::new(&theme, false, false),
                None,
                |_, _| Vec::new(),
            );
        })
        .drop_without_applying_deltas();
        let stage = Target {
            id: "stage".into(),
            name: "Stage".into(),
            is_stage: true,
            variables: vec![TargetVariable {
                id: "v_global".into(),
                name: "score".into(),
                kind: String::new(),
                is_cloud: false,
            }],
            ..Default::default()
        };
        let sprite = Target {
            id: "sprite1".into(),
            name: "Sprite1".into(),
            is_stage: false,
            variables: vec![TargetVariable {
                id: "v_local".into(),
                name: "hp".into(),
                kind: String::new(),
                is_cloud: false,
            }],
            ..Default::default()
        };
        let state = AppState {
            targets: vec![stage, sprite],
            editing_target: Some("sprite1".into()),
            tab: rw_core::EditorTab::Code,
            ..Default::default()
        };

        let items = editor.find_items(&state);

        assert!(
            items.iter().any(|item| item.kind == FindKind::Event),
            "expected event hat in find items, got {:?}",
            items.iter().map(|i| &i.label).collect::<Vec<_>>()
        );
        assert!(
            items
                .iter()
                .any(|item| item.kind == FindKind::Variable && item.label.contains("score")),
            "expected Stage global variable in find items"
        );
        assert!(
            items
                .iter()
                .any(|item| item.kind == FindKind::Variable && item.label.contains("hp")),
            "expected sprite local variable in find items"
        );
        assert!(
            items
                .iter()
                .all(|item| !matches!(item.kind, FindKind::Block | FindKind::Sprite)),
            "spurious Block/Sprite entries must not be listed"
        );
    }

    /// The Find Bar dropdown used to re-run `find_items` (an O(blocks²) scan of every script)
    /// on every frame while it was open, which is what dropped a 3010-block project to 18 FPS.
    /// The memo must serve repeat calls from the cache and drop it when `show` rebuilds the
    /// layout (a real frame, not a hand-bumped generation), the editing target, the tab or the
    /// message table changes.
    #[test]
    fn find_items_memoizes_and_invalidates_on_layout_target_tab_and_locale() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut editor = Editor::default();
        let mut runtime = rw_bridge::NullRuntime::default();
        let mut state = AppState {
            targets: vec![
                rw_core::Target {
                    id: "stage".into(),
                    name: "Stage".into(),
                    is_stage: true,
                    ..Default::default()
                },
                rw_core::Target {
                    id: "sprite1".into(),
                    name: "Sprite1".into(),
                    ..Default::default()
                },
            ],
            editing_target: Some("sprite1".into()),
            ..Default::default()
        };
        editor.on_event(&Event::ProjectLoaded);
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite1".into(),
            xml: r#"<xml>
                <block id="flag1" type="event_whenflagclicked" x="20" y="50"/>
            </xml>"#
                .into(),
        });
        // A real frame: `show` -> `rebuild` -> `rebuild_layout` bumps the generation. Take the
        // state/runtime as parameters so the borrow ends between frames and `find_items(&state)`
        // can run in between.
        let frame = |editor: &mut Editor, state: &mut AppState, runtime: &mut dyn Runtime| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(780.0, 630.0))),
                    ..Default::default()
                },
                |ui| editor.show(ui, state, runtime, &theme),
            )
            .drop_without_applying_deltas();
        };
        frame(&mut editor, &mut state, &mut runtime);
        assert!(
            !editor.layout.scripts.is_empty(),
            "layout built by the frame"
        );

        // Same inputs: the second call must return the very same allocation.
        let first = editor.find_items(&state);
        let second = editor.find_items(&state);
        assert!(
            std::rc::Rc::ptr_eq(&first, &second),
            "unchanged inputs must hit the memo"
        );

        // Editing the workspace and drawing a frame rebuilds the layout through the real path,
        // which must invalidate the memo without the test touching `search_generation`.
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite1".into(),
            xml: r#"<xml>
                <block id="flag1" type="event_whenflagclicked" x="20" y="50"/>
                <block id="hat2" type="event_whenkeypressed" x="20" y="200"/>
            </xml>"#
                .into(),
        });
        frame(&mut editor, &mut state, &mut runtime);
        let after_layout = editor.find_items(&state);
        assert!(
            !std::rc::Rc::ptr_eq(&first, &after_layout),
            "a rebuilt layout must invalidate the memo"
        );

        // Switching sprite, switching tab and switching language all change the rows.
        let mut other_state = AppState {
            targets: state.targets.clone(),
            editing_target: Some("stage".into()),
            ..Default::default()
        };
        let other_target = editor.find_items(&other_state);
        assert!(
            !std::rc::Rc::ptr_eq(&after_layout, &other_target),
            "changing the editing target must invalidate the memo"
        );
        other_state.tab = rw_core::EditorTab::Costumes;
        assert!(
            !std::rc::Rc::ptr_eq(&other_target, &editor.find_items(&other_state)),
            "changing the tab must invalidate the memo"
        );
        let before_locale = editor.find_items(&state);
        assert!(rw_i18n::set_locale_code("ja"));
        assert!(
            !std::rc::Rc::ptr_eq(&before_locale, &editor.find_items(&state)),
            "changing the language relabels every row, so the memo must be dropped"
        );
    }
}
