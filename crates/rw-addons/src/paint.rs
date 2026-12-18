//! Costume editor hooks for onion skins, paint-snap, vector transforms, stage eyedropper, and tool defaults.

use egui::{
    Color32, CornerRadius, CursorIcon, Id, Image, Pos2, Rect, RectAlign, Sense, Stroke, StrokeKind,
    Ui, Vec2, emath::GuiRounding as _, pos2, vec2,
};
use rw_theme::{
    Theme,
    text::{self, Overflow, TextStyle},
};

use crate::{Addons, SettingsStore};

/// The two addon bottom-row groups share the markup built by
/// `scratch-gui/src/addons/addons/paint-snap/ui.js:31-78` and
/// `addons/onion-skinning/userscript.js:582-606`: a `.button-group` (copied class from the paint
/// editor's zoom controls) holding two `.button-group-button`s whose icons are
/// `.button-group-button-icon`s.
///
/// scratch-paint components/paint-editor/paint-editor.css:51-57 (border: 1px solid $ui-pane-border,
/// border-radius: 0, padding: .35rem), :66-86 (4px radius only on the outer corners, no border-left
/// on later buttons), :104-106 (.button-group-button-icon width/height 1.25rem = 20px).
const ADDON_BUTTON_PAD: f32 = 5.59375; // paint-editor.css:55 (.35rem in Chromium layout units)
const ADDON_BUTTON_ICON: f32 = 1.25 * rw_theme::REM; // paint-editor.css:105-106
const ADDON_BUTTON_RADIUS: u8 = 4; // paint-editor.css:49,66-86 (.25rem)
const BUTTON_BORDER: f32 = 1.0; // paint-editor.css:53
/// One `.button-group-button`: padding + icon + its own border. The first button of a group also
/// carries the group's left border, so it is 1px wider (scratch-paint
/// components/paint-editor/paint-editor.css:58-60 `[dir="ltr"] .button-group-button { border-left: none }`).
const ADDON_BUTTON_REST: f32 = ADDON_BUTTON_ICON + 2.0 * ADDON_BUTTON_PAD + BUTTON_BORDER;
const ADDON_BUTTON_FIRST: f32 = ADDON_BUTTON_REST + BUTTON_BORDER;
/// Two-button group (toggle + settings) of each addon; measured live at 65.375 × 33.1875px.
pub const ADDON_GROUP_WIDTH: f32 = ADDON_BUTTON_FIRST + ADDON_BUTTON_REST;
pub const ADDON_GROUP_HEIGHT: f32 = ADDON_BUTTON_FIRST;
/// scratch-paint components/button-group/button-group.css:5-6 (`margin: 0 0 0 $space`, `$space`
/// is `0.5rem` in css/units.css:11). Each addon group is its own `.button-group`, so every group
/// carries this margin and they stack 8px apart (measured live: 548.875 + 65.375 + 8 = 622.25).
pub const ADDON_GROUP_GAP: f32 = 8.0;

/// Paint editor base font size: scratch-gui components/asset-panel/asset-panel.css:10
/// (`font-size: 0.85rem` = 13.6px), inherited by the addon controls and their popovers.
const ADDON_FONT: f32 = 0.85 * rw_theme::REM;
const ADDON_STYLE: TextStyle = TextStyle::gui(ADDON_FONT);
const NUMBER_BUTTON_CONTENT: f32 = 20.0; // paint-snap/ui.js:137, onion-skinning/userscript.js:631
const NUMBER_GROUP_WIDTH: f32 =
    2.0 * ADDON_BUTTON_REST + NUMBER_BUTTON_CONTENT + 2.0 * ADDON_BUTTON_PAD + 2.0 * BUTTON_BORDER;
const TOGGLE_ICON: f32 = ADDON_FONT; // paint-snap/userstyle.css:120-123 (1em)
const TOGGLE_BUTTON_WIDTH: f32 = TOGGLE_ICON + 2.0 * ADDON_BUTTON_PAD + BUTTON_BORDER;
const TOGGLE_GROUP_WIDTH: f32 = 2.0 * TOGGLE_BUTTON_WIDTH + BUTTON_BORDER;

// --- paint-snap / onion-skinning settings popovers -------------------------
// scratch-gui addons/paint-snap/userstyle.css:28-54 & addons/onion-skinning/style.css:29-56
const POPUP_PAD: f32 = 4.0; // padding: 4px
const POPUP_RADIUS: u8 = 4; // border-radius: 4px
const POPUP_BORDER: f32 = 1.0; // userstyle.css:34, style.css:42
const POPUP_WRAPPER: f32 = 1.95 * rw_theme::REM; // userstyle.css:23-24, style.css:30-31
const POPUP_GAP: f32 = 0.25 * ADDON_FONT; // gap: 0.25em
const POPUP_SEP_MARGIN: f32 = 4.0; // userstyle.css:97 (margin: 4px)
const POPUP_SEP_BORDER: f32 = 1.0; // userstyle.css:96 (border-bottom)
const POPUP_TITLE_MARGIN: f32 = 4.0; // userstyle.css:113 (margin-left)
const POPUP_LIFT: f32 = 22.0; // userstyle.css:50 (bottom: calc(100% + 22px))
const POPUP_TIP_W: f32 = 14.0; // ui.js:48-49 (svg width 14, height 7)
const POPUP_TIP_H: f32 = 7.0;
const POPUP_SHADOW_BLUR: u8 = 8; // userstyle.css:35 (box-shadow: 0 0 8px 1px rgba(0, 0, 0, 0.3))
const POPUP_SHADOW_SPREAD: u8 = 1;
/// `.sa-paint-snap-settings-section-title { font-size: 1.2em; font-weight: 500 }`
/// (addons/paint-snap/userstyle.css:109-114).
const POPUP_TITLE_FONT: f32 = 1.2 * ADDON_FONT;
const POPUP_TITLE_STYLE: TextStyle = TextStyle::gui(POPUP_TITLE_FONT).weight(text::Weight::Medium);
/// `.sa-paint-snap-settings-separator { border-bottom: 1px solid currentColor; margin: 4px;
/// opacity: 0.25 }` (userstyle.css:94-99).
const POPUP_SEP_ALPHA: f32 = 0.25;

const ICON_SNAP: &[u8] = include_bytes!("../assets/paint/snap.svg");
const ICON_SNAP_SETTINGS: &[u8] = include_bytes!("../assets/paint/snap-settings.svg");
const ICON_ONION_TOGGLE: &[u8] = include_bytes!("../assets/paint/toggle.svg");
const ICON_ONION_SETTINGS: &[u8] = include_bytes!("../assets/paint/settings.svg");
const ICON_ON: &[u8] = include_bytes!("../assets/paint/on.svg");
const ICON_OFF: &[u8] = include_bytes!("../assets/paint/off.svg");
const ICON_DECREMENT: &[u8] = include_bytes!("../assets/paint/decrement.svg");
const ICON_INCREMENT: &[u8] = include_bytes!("../assets/paint/increment.svg");

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnionLayer {
    pub costume: usize,
    pub opacity: f32,
    pub behind: bool,
    pub tint: Option<Color32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintDefaults {
    pub fill: Color32,
    pub stroke: Color32,
    pub stroke_width: f32,
    pub persist_last_colors: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SnapGuide {
    Point {
        x: f64,
        y: f64,
        color: Color32,
    },
    Line {
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        color: Color32,
    },
}

#[derive(Clone, Debug)]
pub struct StageColorPatch {
    pub rgba: [u8; 4],
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Default)]
pub struct PaintAddons {
    onion: Option<OnionSettings>,
    onion_snapshot: Option<OnionSettings>,
    snap: Option<PaintSnapState>,
    snap_snapshot: Option<PaintSnapState>,
}

#[derive(Clone, PartialEq)]
struct OnionSettings {
    show: bool,
    previous: usize,
    next: usize,
    opacity: f32,
    step: f32,
    behind: bool,
    tint: bool,
}

#[derive(Clone, PartialEq)]
pub struct PaintSnapState {
    pub enabled: bool,
    pub threshold: f64,
    pub guide_color: Color32,
    pub page_edges: bool,
    pub page_center: bool,
    pub page_axes: bool,
    pub page_corners: bool,
    pub object_edges: bool,
    pub object_centers: bool,
    pub object_midlines: bool,
    pub object_corners: bool,
    pub box_center: bool,
    pub box_corners: bool,
    pub box_edge_mids: bool,
}

impl PaintSnapState {
    fn from_settings(settings: &SettingsStore) -> Self {
        let a = "paint-snap";
        let thresh = settings.number_setting(a, "threshold");
        // scratch-gui addons/paint-snap/_manifest_entry.js (`threshold`: min 4, max 100, default 10; `guide-color`: #ff0000)
        Self {
            enabled: settings.bool_setting(a, "enable-default"),
            threshold: if thresh.is_finite() && thresh >= 4.0 {
                thresh.clamp(4.0, 100.0)
            } else {
                10.0
            },
            guide_color: settings
                .color_setting(a, "guide-color")
                .unwrap_or(Color32::from_rgb(255, 0, 0)),
            page_edges: settings.bool_setting(a, "pageEdges"),
            page_center: settings.bool_setting(a, "pageCenter"),
            page_axes: settings.bool_setting(a, "pageAxes"),
            page_corners: settings.bool_setting(a, "pageCorners"),
            object_edges: settings.bool_setting(a, "objectEdges"),
            object_centers: settings.bool_setting(a, "objectCenters"),
            object_midlines: settings.bool_setting(a, "objectMidlines"),
            object_corners: settings.bool_setting(a, "objectCorners"),
            box_center: settings.bool_setting(a, "boxCenter"),
            box_corners: settings.bool_setting(a, "boxCorners"),
            box_edge_mids: settings.bool_setting(a, "boxEdgeMids"),
        }
    }
}

impl Addons {
    pub fn paint(&mut self) -> (&SettingsStore, &mut PaintAddons) {
        (&self.active, &mut self.paint)
    }
}

impl PaintAddons {
    fn sync_onion(&mut self, settings: &SettingsStore) -> &mut OnionSettings {
        let fresh = OnionSettings::new(settings);
        if self.onion_snapshot.as_ref() != Some(&fresh) {
            self.onion_snapshot = Some(fresh.clone());
            // Every onion setting is a reload setting (`_manifest_entry.js`), so a rebuild only
            // happens on a settings edit; the session toggle and the in-popover values the user
            // changed stay live (`userscript.js:518-557`).
            let session = self.onion.take();
            let mut next = fresh;
            if let Some(session) = session {
                next.show = session.show;
            }
            self.onion = Some(next);
        }
        self.onion
            .get_or_insert_with(|| OnionSettings::new(settings))
    }

    pub fn sync_snap(&mut self, settings: &SettingsStore) -> &mut PaintSnapState {
        let fresh = PaintSnapState::from_settings(settings);
        if self.snap_snapshot.as_ref() != Some(&fresh) {
            self.snap_snapshot = Some(fresh.clone());
            // `addons/paint-snap/userscript.js:9-16`: only `guide-color` is a live setting
            // (`addon.settings.addEventListener("change", () => setGuideColor(...))`); the session
            // toggle (`enable-default`, reload) and the per-guide switches (reload) are only read
            // at init. Rebuilding on a guide-colour change must therefore keep the current session
            // toggle rather than snapping back to the manifest default.
            let session_enabled = self.snap.as_ref().map(|state| state.enabled);
            let mut next = fresh;
            if let Some(enabled) = session_enabled {
                next.enabled = enabled;
            }
            self.snap = Some(next);
        }
        self.snap
            .get_or_insert_with(|| PaintSnapState::from_settings(settings))
    }

    pub fn snap_active(&mut self, settings: &SettingsStore) -> Option<PaintSnapState> {
        if !settings.enabled("paint-snap") {
            return None;
        }
        let state = self.sync_snap(settings);
        state.enabled.then(|| state.clone())
    }
    /// Bottom-row controls for `paint-snap`
    /// (`scratch-gui/src/addons/addons/paint-snap/ui.js:31-78`,
    /// `addons/paint-snap/userstyle.css`).
    pub fn show_snap_controls(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        settings: &SettingsStore,
        theme: &Theme,
        rtl: bool,
    ) {
        if !settings.enabled("paint-snap") {
            return;
        }
        let snap = self.sync_snap(settings);
        let settings_id = ui.id().with("paint-snap-settings");
        let open = egui::Popup::is_id_open(ui.ctx(), settings_id);
        // ui.js:56-72 and :74-78 append the toggle then the settings button.
        let ordered = if rtl {
            [
                AddonButtonSpec {
                    svg: ICON_SNAP_SETTINGS,
                    filter: IconFilter::PaintGray,
                    title: rw_i18n::addon_msg_or("paint-snap/settings", "Snap Settings"),
                },
                AddonButtonSpec {
                    svg: ICON_SNAP,
                    filter: IconFilter::PaintGray,
                    title: rw_i18n::addon_msg_or("paint-snap/toggle", "Toggle Snapping"),
                },
            ]
        } else {
            [
                AddonButtonSpec {
                    svg: ICON_SNAP,
                    filter: IconFilter::PaintGray,
                    title: rw_i18n::addon_msg_or("paint-snap/toggle", "Toggle Snapping"),
                },
                AddonButtonSpec {
                    svg: ICON_SNAP_SETTINGS,
                    filter: IconFilter::PaintGray,
                    title: rw_i18n::addon_msg_or("paint-snap/settings", "Snap Settings"),
                },
            ]
        };
        // The group hugs the slot's right edge; the slot's trailing 8px is its `.button-group`
        // `margin-left`.
        let group = addon_group_rect(area, rtl);
        let hits = addon_group(
            ui,
            group,
            theme,
            rtl,
            [
                (ordered[0], !rtl && snap.enabled),
                (ordered[1], rtl && snap.enabled),
            ],
        );
        let (toggle_clicked, settings_clicked) = if rtl {
            (hits[1], hits[0])
        } else {
            (hits[0], hits[1])
        };
        if toggle_clicked {
            // ui.js:57-68: turning snapping on seeds both directions so guides appear.
            if !snap.enabled {
                if !snap.page_center
                    && !snap.page_axes
                    && !snap.page_edges
                    && !snap.page_corners
                    && !snap.object_centers
                    && !snap.object_midlines
                    && !snap.object_edges
                    && !snap.object_corners
                {
                    snap.page_center = true;
                }
                if !snap.box_center && !snap.box_corners && !snap.box_edge_mids {
                    snap.box_center = true;
                }
            }
            snap.enabled = !snap.enabled;
        }
        if settings_clicked {
            egui::Popup::toggle_id(ui.ctx(), settings_id);
        }
        // The popup is shown from the state read *before* the click: `addon_popup` builds an
        // `egui::Popup` with `CloseOnClickOutside`, and the click that opened it is outside the
        // popup's rect, so showing it on the same frame closes it again immediately (the popover
        // never appeared — see `verify_paint_addon_row.mjs`). One frame later the click is over
        // and the popup stays open.
        addon_popup(
            ui,
            settings_id,
            popup_anchor(group, rtl),
            open,
            theme,
            true,
            |ui| snap_settings(ui, snap, theme),
        );
        // ui.js:95-98: closing the popover with nothing enabled switches snapping back off.
        let snap_to_any = snap.page_center
            || snap.page_axes
            || snap.page_edges
            || snap.page_corners
            || snap.object_centers
            || snap.object_midlines
            || snap.object_edges
            || snap.object_corners;
        let snap_from_any = snap.box_center || snap.box_corners || snap.box_edge_mids;
        if !egui::Popup::is_id_open(ui.ctx(), settings_id) && (!snap_to_any || !snap_from_any) {
            snap.enabled = false;
        }
    }

    /// Bottom-row controls for `onion-skinning`
    /// (`scratch-gui/src/addons/addons/onion-skinning/userscript.js:582-606`,
    /// `addons/onion-skinning/style.css`).
    pub fn show_onion_controls(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        settings: &SettingsStore,
        theme: &Theme,
        rtl: bool,
    ) {
        if !settings.enabled("onion-skinning") {
            return;
        }
        let onion = self.sync_onion(settings);
        let settings_id = ui.id().with("onion-settings");
        let open = egui::Popup::is_id_open(ui.ctx(), settings_id);
        // userscript.js:585-594 appends the toggle then the settings button.
        let toggle = AddonButtonSpec {
            svg: ICON_ONION_TOGGLE,
            filter: IconFilter::White,
            title: rw_i18n::addon_msg_or("onion-skinning/toggle", "Toggle Onion Skinning"),
        };
        let setup = AddonButtonSpec {
            svg: ICON_ONION_SETTINGS,
            filter: IconFilter::Black,
            title: rw_i18n::addon_msg_or("onion-skinning/settings", "Onion Skinning Settings"),
        };
        // The group hugs the slot's right edge; the slot's trailing 8px is its `.button-group`
        // `margin-left`.
        let group = addon_group_rect(area, rtl);
        let hits = if rtl {
            addon_group(
                ui,
                group,
                theme,
                rtl,
                [(setup, false), (toggle, onion.show)],
            )
        } else {
            addon_group(
                ui,
                group,
                theme,
                rtl,
                [(toggle, onion.show), (setup, false)],
            )
        };
        let (toggle_clicked, settings_clicked) = if rtl {
            (hits[1], hits[0])
        } else {
            (hits[0], hits[1])
        };
        if toggle_clicked {
            // userscript.js:518-537 (setEnabled): seed counts and opacity when turning on.
            onion.show = !onion.show;
            if onion.show {
                if onion.previous == 0 && onion.next == 0 {
                    onion.previous = 1;
                }
                if onion.opacity == 0.0 {
                    onion.opacity = 25.0;
                }
            }
        }
        if settings_clicked {
            egui::Popup::toggle_id(ui.ctx(), settings_id);
        }
        // Same one-frame deferral as `show_snap_controls`: showing the popup on the click frame
        // makes `CloseOnClickOutside` treat the opening click as an outside click.
        addon_popup(
            ui,
            settings_id,
            popup_anchor(group, rtl),
            open,
            theme,
            false,
            |ui| {
                onion_settings(ui, onion, theme);
                // userscript.js:543-557 (settingsChanged): zero counts or opacity disable it.
                onion.show &= (onion.previous != 0 || onion.next != 0) && onion.opacity != 0.0;
            },
        );
    }

    pub fn onion_layers(
        &mut self,
        settings: &SettingsStore,
        index: usize,
        total: usize,
    ) -> Vec<OnionLayer> {
        if !settings.enabled("onion-skinning") || index >= total {
            return Vec::new();
        }
        let onion = self.sync_onion(settings);
        if !onion.show {
            return Vec::new();
        }
        let start = index.saturating_sub(onion.previous);
        let end = index.saturating_add(onion.next).min(total - 1);
        (start..=end)
            .filter(|&costume| costume != index)
            .filter_map(|costume| {
                let distance = costume.abs_diff(index) - 1;
                let opacity = (onion.opacity - distance as f32 * onion.step) / 100.0;
                if opacity <= 0.0 {
                    return None;
                }
                let tint = onion
                    .tint
                    .then(|| {
                        let key = if costume < index {
                            "beforeTint"
                        } else {
                            "afterTint"
                        };
                        settings.color_setting("onion-skinning", key)
                    })
                    .flatten();
                Some(OnionLayer {
                    costume,
                    opacity,
                    behind: onion.behind,
                    tint,
                })
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Shared bottom-row widgets
// ---------------------------------------------------------------------------

/// Which `filter` the addon CSS leaves on an icon when its button is *not* enabled.
///
/// All three are scratch-paint `css/filters.css:1-3` variables, which the paint editor overrides
/// per theme (`reference/scratch-gui/src/lib/themes/gui/light.js:84-95`,
/// `lib/themes/gui/dark.js:42-46`):
/// * `$filter-icon-gray` → `--paint-filter-icon-gray`, `none` in Light and `brightness(1.7)` in
///   Dark. The addons append this class to their own images
///   (`addons/paint-snap/ui.js:307-319`, `addons/onion-skinning/userscript.js:799-811`).
/// * `$filter-icon-white` (`onion-skinning/style.css:7-9`): `none` in Light,
///   `brightness(0) invert(100%)` in Dark.
/// * `$filter-icon-black` (`onion-skinning/style.css:10-12`): `none` in Light, `invert(100%)` in
///   Dark.
#[derive(Clone, Copy)]
enum IconFilter {
    PaintGray,
    White,
    Black,
}

#[derive(Clone, Copy)]
struct AddonButtonSpec {
    svg: &'static [u8],
    filter: IconFilter,
    title: &'static str,
}

fn addon_group_rect(slot: Rect, rtl: bool) -> Rect {
    let left = if rtl {
        slot.left()
    } else {
        slot.right() - ADDON_GROUP_WIDTH
    };
    Rect::from_min_size(
        pos2(left, slot.top()),
        vec2(ADDON_GROUP_WIDTH, ADDON_GROUP_HEIGHT),
    )
}

/// The addon groups are appended to `.sa-paintEditorZoomControls-wrapper`, a
/// `flex-direction: row-reverse` row (`addons/api.js:378-390`), each with
/// `margin: 0 0 0 $space` from `.button-group` (scratch-paint
/// components/button-group/button-group.css:5-6) and `order` 2 for paint-snap / 1 for
/// onion-skinning (`addons/paint-snap/ui.js:299-303`, `addons/onion-skinning/userscript.js:790-794`).
///
/// In that row-reverse container `order` 2 is laid out first, i.e. leftmost, then `order` 1:
/// measured live at 1280×720 the zoom InputGroup is 146.75px wide at x=614.25, `onion-skinning`
/// is 65.375px at x=548.875, and `paint-snap` is 65.375px at x=475.5.
///
/// Paint one addon `.button-group` and report which of its two buttons were clicked.
///
/// The markup is paint-snap / onion-skinning's copy of the paint editor's zoom-button group
/// (`addons/paint-snap/ui.js:305-319`, `addons/onion-skinning/userscript.js:797-811`), so the
/// geometry is scratch-paint components/paint-editor/paint-editor.css:51-86:
/// `padding: .35rem`, `border: 1px solid $ui-pane-border`, `border-radius: 0` with 4px on the
/// group's outer corners only, `border-left: none` on later buttons, and a 1.25rem icon.
fn addon_group(
    ui: &Ui,
    rect: Rect,
    theme: &Theme,
    rtl: bool,
    buttons: [(AddonButtonSpec, bool); 2],
) -> [bool; 2] {
    let mut hit = [false; 2];
    let rects = group_buttons(rect, [ADDON_BUTTON_ICON; 2], rtl);
    for (index, (button, (spec, enabled))) in rects.into_iter().zip(buttons).enumerate() {
        hit[index] = addon_button(ui, button, spec, enabled, theme, index, rtl);
    }
    hit
}

/// One `.button-group-button` with its 20px `.button-group-button-icon`.
fn addon_button(
    ui: &Ui,
    rect: Rect,
    spec: AddonButtonSpec,
    enabled: bool,
    theme: &Theme,
    index: usize,
    rtl: bool,
) -> bool {
    let id = ui
        .id()
        .with(("addon-button", spec.svg.len(), rect.left().to_bits()));
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(spec.title);
    // addons/paint-snap/userstyle.css:7-12 & addons/onion-skinning/style.css:15-20: an enabled
    // button is filled with `$looks-secondary` and its icon is forced to white.
    let fill = if enabled {
        theme.looks_secondary
    } else if response.is_pointer_button_down_on() {
        theme.looks_transparent // scratch-paint components/button/button.css:8-10
    } else {
        Color32::TRANSPARENT
    };
    paint_group_button(ui, rect, theme, fill, index, 2, rtl);
    // paint-editor.css:53-56 (padding .35rem) and :104-106 (1.25rem icon). Only the first button
    // of a group has a left border to offset (`border-left: none` on later ones).
    paint_addon_icon(
        ui,
        Rect::from_min_size(
            pos2(
                button_content_left(rect, index, rtl),
                rect.center().y - ADDON_BUTTON_ICON / 2.0,
            ),
            Vec2::splat(ADDON_BUTTON_ICON),
        ),
        spec.svg,
        spec.filter,
        enabled,
        theme,
    );
    response.clicked()
}

/// The 1px `$ui-pane-border` outline of one `.button-group-button`: `border-radius: 0` with 4px
/// only on the group's outer corners and no leading border on later buttons
/// (scratch-paint components/paint-editor/paint-editor.css:51-86). Dropping the shared inner side
/// leaves exactly one 1px divider between adjacent buttons instead of two.
fn paint_group_button(
    ui: &Ui,
    rect: Rect,
    theme: &Theme,
    fill: Color32,
    index: usize,
    count: usize,
    rtl: bool,
) {
    let first = index == 0;
    let last = index + 1 == count;
    let radius = CornerRadius {
        nw: if first { ADDON_BUTTON_RADIUS } else { 0 },
        sw: if first { ADDON_BUTTON_RADIUS } else { 0 },
        ne: if last { ADDON_BUTTON_RADIUS } else { 0 },
        se: if last { ADDON_BUTTON_RADIUS } else { 0 },
    };
    let rect = rect.round_to_pixels(ui.pixels_per_point());
    ui.painter().rect_filled(rect, radius, fill);
    // Move the omitted border outside the clip so the horizontal edges reach the divider.
    let mut outline = rect;
    if rtl && !last {
        outline.max.x += BUTTON_BORDER;
    } else if !rtl && !first {
        outline.min.x -= BUTTON_BORDER;
    }
    ui.painter().with_clip_rect(rect).rect_stroke(
        outline,
        radius,
        Stroke::new(BUTTON_BORDER, theme.paint_ui_pane_border),
        StrokeKind::Inside,
    );
}

fn button_widths<const N: usize>(contents: [f32; N], rtl: bool) -> [f32; N] {
    let mut widths = contents.map(|width| width + 2.0 * ADDON_BUTTON_PAD + BUTTON_BORDER);
    widths[if rtl { N - 1 } else { 0 }] += BUTTON_BORDER;
    widths
}

fn button_content_left(rect: Rect, index: usize, rtl: bool) -> f32 {
    // In RTL every button has a left border (paint-editor.css:62-64).
    rect.left()
        + ADDON_BUTTON_PAD
        + if rtl || index == 0 {
            BUTTON_BORDER
        } else {
            0.0
        }
}

/// Paint an addon icon through the filters its own CSS applies.
fn paint_addon_icon(
    ui: &Ui,
    rect: Rect,
    svg: &'static [u8],
    filter: IconFilter,
    enabled: bool,
    theme: &Theme,
) {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};

    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    struct AddonIconKey {
        ptr: usize,
        len: usize,
        key: &'static str,
        dark: bool,
    }

    static CACHE: OnceLock<Mutex<HashMap<AddonIconKey, (&'static str, Arc<[u8]>)>>> =
        OnceLock::new();

    let dark = theme.mode == rw_theme::Mode::Dark;
    let key = match (enabled, filter) {
        // `[data-enabled="true"] .…-image { filter: brightness(0) invert(1) }`
        // (paint-snap/userstyle.css:7-9, onion-skinning/style.css:15-17).
        (true, _) => "w",
        (false, IconFilter::White) if dark => "w",
        (false, IconFilter::Black) if dark => "i",
        (false, IconFilter::PaintGray) if dark => "g",
        _ => "l",
    };
    let cache_key = AddonIconKey {
        ptr: svg.as_ptr() as usize,
        len: svg.len(),
        key,
        dark,
    };
    let (uri, bytes) = {
        let mut map = CACHE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap();
        if let Some(&(uri, ref shared)) = map.get(&cache_key) {
            (uri, egui::load::Bytes::Shared(Arc::clone(shared)))
        } else {
            let source = String::from_utf8_lossy(svg);
            let replaced = match key {
                "w" => recolor_hex(&source, |_, _, _| [255, 255, 255]),
                // `$filter-icon-black: invert(100%)` (lib/themes/gui/dark.js:42).
                "i" => recolor_hex(&source, |r, g, b| {
                    let [r, g, b, _] = theme
                        .apply_filter_icon_black(Color32::from_rgb(r, g, b))
                        .to_srgba_unmultiplied();
                    [r, g, b]
                }),
                // `$filter-icon-white: brightness(0) invert(100%)` (lib/themes/gui/dark.js:44).
                "g" => recolor_hex(&source, |r, g, b| {
                    let [r, g, b, _] = theme
                        .apply_paint_filter_icon_gray(Color32::from_rgb(r, g, b))
                        .to_srgba_unmultiplied();
                    [r, g, b]
                }),
                _ => source.into_owned(),
            };
            // The URI has to end in `.svg`: `egui_extras`' `SvgLoader` claims a URI by extension
            // (`egui_extras-0.37.0/src/loaders/svg_loader.rs` `is_supported` -> `has_extension(uri,
            // "svg")`), and every other `bytes://` icon URI in the workspace ends in `.svg`
            // (`rw-paint/src/toolbar.rs`, `rw-gui/src/menu_bar/browser_icon.rs`). Without it the icons
            // fell through to `egui::Image`'s ⚠️ error glyph (paint-addon row, run 46314072810).
            let uri: &'static str =
                Box::leak(format!("bytes://addon-paint/{key}/{}.svg", svg.len()).into_boxed_str());
            let shared: Arc<[u8]> = Arc::from(replaced.into_bytes());
            map.insert(cache_key, (uri, Arc::clone(&shared)));
            (uri, egui::load::Bytes::Shared(shared))
        }
    };
    egui::Image::from_bytes(uri, bytes)
        .show_loading_spinner(false)
        .paint_at(ui, rect);
}

/// Rewrite every `#rgb` / `#rrggbb` colour in an SVG through `map`, mirroring how a CSS `filter`
/// transforms the icon's painted pixels.
fn recolor_hex(source: &str, map: impl Fn(u8, u8, u8) -> [u8; 3]) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(hash) = rest.find('#') {
        out.push_str(&rest[..hash]);
        let digits: String = rest[hash + 1..]
            .chars()
            .take_while(char::is_ascii_hexdigit)
            .collect();
        if digits.len() == 3 || digits.len() == 6 {
            let expanded: String = if digits.len() == 3 {
                digits.chars().flat_map(|c| [c, c]).collect()
            } else {
                digits.clone()
            };
            let channel =
                |i: usize| u8::from_str_radix(&expanded[i * 2..i * 2 + 2], 16).unwrap_or_default();
            let [r, g, b] = map(channel(0), channel(1), channel(2));
            out.push_str(&format!("#{r:02X}{g:02X}{b:02X}"));
            rest = &rest[hash + 1 + digits.len()..];
        } else {
            out.push('#');
            rest = &rest[hash + 1..];
        }
    }
    out.push_str(rest);
    out
}

/// The popover box: `padding: 4px; border-radius: 4px; border: 1px solid $ui-black-transparent;
/// box-shadow: 0 0 8px 1px rgba(0, 0, 0, 0.3); background: $ui-modal-background;
/// color: $ui-text-primary; gap: 0.25em; display: flex; flex-direction: column`
/// (scratch-gui addons/paint-snap/userstyle.css:28-48, addons/onion-skinning/style.css:29-56).
fn popup_frame(theme: &Theme, shadow: bool) -> egui::Frame {
    let frame = egui::Frame::new()
        .inner_margin(POPUP_PAD as i8)
        .corner_radius(CornerRadius::same(POPUP_RADIUS))
        .fill(theme.ui_modal_background)
        .stroke(Stroke::new(POPUP_BORDER, theme.ui_black_transparent));
    if shadow {
        // Only paint-snap declares box-shadow (paint-snap/userstyle.css:35).
        frame.shadow(egui::Shadow {
            offset: [0, 0],
            blur: POPUP_SHADOW_BLUR,
            spread: POPUP_SHADOW_SPREAD,
            color: Color32::from_black_alpha((0.3_f32 * 255.0).round() as u8),
        })
    } else {
        frame
    }
}

/// The absolute wrapper starts midway across the group and centers its contents
/// (paint-snap/userstyle.css:19-26, onion-skinning/style.css:26-33).
fn popup_anchor(group: Rect, rtl: bool) -> Rect {
    let x = group.center().x + if rtl { -POPUP_WRAPPER } else { POPUP_WRAPPER } / 2.0;
    Rect::from_center_size(
        pos2(x, group.top() + POPUP_WRAPPER / 2.0),
        Vec2::splat(POPUP_WRAPPER),
    )
}

/// The popup's bottom edge is 22px above the wrapper's top
/// (paint-snap/userstyle.css:49-54, onion-skinning/style.css:56-60).
fn addon_popup(
    ui: &Ui,
    id: Id,
    anchor: Rect,
    open: bool,
    theme: &Theme,
    shadow: bool,
    content: impl FnOnce(&mut Ui),
) {
    if !open {
        return;
    }
    // `egui::Popup` with `OpenKind::Open` does not re-arm its `Memory` entry each frame
    // (`containers/popup.rs` only calls `keep_popup_open` on the memory-driven path), and
    // `Memory::end_pass` drops an entry whose `open_this_frame` is false — so the popover was
    // painted for exactly one frame and the paint-addon popover checks measured a 0.00% change a
    // second after the click. Re-opening the id every frame we show it keeps the entry alive;
    // `CloseOnClickOutside` still closes it (that removes the entry, `open` turns false and this
    // stops re-arming it).
    egui::Popup::open_id(ui.ctx(), id);
    let shown = egui::Popup::new(id, ui.ctx().clone(), anchor, ui.layer_id())
        .align(RectAlign::TOP)
        .align_alternatives(&[])
        .frame(popup_frame(theme, shadow))
        .gap(POPUP_LIFT)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            // `display: flex; flex-direction: column; gap: 0.25em` (userstyle.css:45-47).
            ui.spacing_mut().item_spacing = vec2(0.0, POPUP_GAP);
            content(ui);
        });
    if let Some(shown) = shown {
        // The tip hangs below the popover's bottom edge, so paint it on the popup's own layer.
        let painter = ui
            .ctx()
            .layer_painter(egui::LayerId::new(egui::Order::Tooltip, id.with("tip")));
        paint_popup_tip(&painter, shown.response.rect, theme);
    }
}

/// The `0,0 7,7 14,0` polygon from paint-snap/ui.js:46-54 and onion-skinning/userscript.js:753-761,
/// centered below the box, filled with `$ui-modal-background` and stroked with
/// `$ui-black-transparent` (userstyle.css:83-92, style.css:90-99).
///
/// The reference paints the whole polygon (fill and stroke) as one SVG below the popup box, with
/// the box's own bottom border still drawn, so the capture keeps the box's 1px border unbroken
/// across the tip's base and only the two slanted edges are stroked. Giving the triangle an
/// all-round stroke drew a second, half-transparent border along the base *inside* the box — the
/// thin line the reporter saw between the box and the arrow. Mirror react-popover: fill the
/// triangle, stroke only the two slanted sides, then repaint the box's bottom border across the
/// base so it reads as one continuous shape.
fn paint_popup_tip(painter: &egui::Painter, popup: Rect, theme: &Theme) {
    let top = popup.bottom() - POPUP_BORDER;
    let left = popup.center().x - POPUP_TIP_W / 2.0;
    let stroke = Stroke::new(POPUP_BORDER, theme.ui_black_transparent);
    painter.add(egui::Shape::convex_polygon(
        vec![
            pos2(left, top),
            pos2(left + POPUP_TIP_W / 2.0, top + POPUP_TIP_H),
            pos2(left + POPUP_TIP_W, top),
        ],
        theme.ui_modal_background,
        Stroke::NONE,
    ));
    // Only the two slanted sides; the base is covered by the box's own bottom border below.
    painter.line_segment(
        [
            pos2(left, top),
            pos2(left + POPUP_TIP_W / 2.0, top + POPUP_TIP_H),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(left + POPUP_TIP_W / 2.0, top + POPUP_TIP_H),
            pos2(left + POPUP_TIP_W, top),
        ],
        stroke,
    );
    // The box's bottom border continues across the tip's base (react-popover paints the tip
    // behind the body, so the body's border is unbroken under it). `top` sits on the border row;
    // the half-pixel offset asks egui to paint exactly that device row.
    painter.hline(left..=left + POPUP_TIP_W, top + 0.5, stroke);
}

/// The first inline-flex button supplies the group's baseline. The inherited font's x-height
/// positions a `vertical-align: middle` image (scratch-paint paint-editor.css:104-108).
fn icon_middle(ui: &Ui) -> f32 {
    #[cfg(target_arch = "wasm32")]
    if let Some(ink) = text::measure_ink("x", ADDON_STYLE) {
        return ink.ink_ascent as f32 / 2.0;
    }
    let line = text::layout(ui.ctx(), "x", ADDON_STYLE, Overflow::Visible);
    line.baseline - line.size.y / 2.0
}

#[derive(Clone, Copy)]
struct ControlSize {
    size: Vec2,
    baseline: f32,
}

fn icon_control_size(ui: &Ui, width: f32, icon: f32, middle: f32) -> ControlSize {
    let line = text::layout(ui.ctx(), "x", ADDON_STYLE, Overflow::Visible);
    let ascent = line.baseline.max(icon / 2.0 + middle);
    let descent = (line.size.y - line.baseline).max(icon / 2.0 - middle);
    let inset = ADDON_BUTTON_PAD + BUTTON_BORDER;
    ControlSize {
        size: vec2(width, ascent + descent + 2.0 * inset),
        baseline: inset + ascent,
    }
}

/// The label and group share a baseline and sit at the end of the flex row
/// (paint-snap/userstyle.css:56-60, onion-skinning/style.css:62-67).
fn settings_line(
    ui: &mut Ui,
    label: &str,
    theme: &Theme,
    width: f32,
    group: ControlSize,
    gap: f32,
    control: impl FnOnce(&mut Ui, Rect),
) {
    let layout = text::layout(ui.ctx(), label, ADDON_STYLE, Overflow::Visible);
    let baseline = group.baseline.max(layout.baseline);
    let descent = (group.size.y - group.baseline).max(layout.size.y - layout.baseline);
    let (rect, _) = ui.allocate_exact_size(vec2(width, baseline + descent), Sense::hover());
    let rtl = rw_i18n::is_rtl();
    let group_x = if rtl {
        rect.left()
    } else {
        rect.right() - group.size.x
    };
    let label_x = if rtl {
        group_x + group.size.x + gap
    } else {
        group_x - gap - layout.size.x
    };
    layout.paint(
        ui.painter(),
        pos2(label_x, rect.top() + baseline - layout.baseline),
        theme.text_primary,
    );
    control(
        ui,
        Rect::from_min_size(
            pos2(group_x, rect.top() + baseline - group.baseline),
            group.size,
        ),
    );
}

/// `.sa-…-settings-section-title { font-size: 1.2em; font-weight: 500; align-self: flex-start;
/// margin-left: 4px }` (paint-snap userstyle.css:109-114); 1.2 × 13.6px = 16.32px.
fn section_title(ui: &mut Ui, title: &str, theme: &Theme, width: f32) {
    let layout = text::layout(ui.ctx(), title, POPUP_TITLE_STYLE, Overflow::Visible);
    let (rect, _) = ui.allocate_exact_size(vec2(width, layout.size.y), Sense::hover());
    let x = if rw_i18n::is_rtl() {
        rect.right() - layout.size.x
    } else {
        rect.left() + POPUP_TITLE_MARGIN
    };
    layout.paint(ui.painter(), pos2(x, rect.top()), theme.text_primary);
}

/// `.sa-…-settings-separator { flex-grow: 1; border-bottom: 1px solid currentColor; margin: 4px;
/// opacity: 0.25 }` (paint-snap userstyle.css:94-99).
fn settings_separator(ui: &mut Ui, theme: &Theme, width: f32) {
    let (rect, _) = ui.allocate_exact_size(
        vec2(width, 2.0 * POPUP_SEP_MARGIN + POPUP_SEP_BORDER),
        Sense::hover(),
    );
    let y = rect.top() + POPUP_SEP_MARGIN + POPUP_SEP_BORDER / 2.0;
    ui.painter().line_segment(
        [
            pos2(rect.left() + POPUP_SEP_MARGIN, y),
            pos2(rect.right() - POPUP_SEP_MARGIN, y),
        ],
        Stroke::new(
            POPUP_SEP_BORDER,
            theme.text_primary.gamma_multiply(POPUP_SEP_ALPHA),
        ),
    );
}

/// Split an inline flex group into adjacent border boxes (scratch-paint paint-editor.css:51-86).
fn group_buttons<const N: usize>(rect: Rect, contents: [f32; N], rtl: bool) -> [Rect; N] {
    let mut x = rect.left();
    button_widths(contents, rtl).map(|width| {
        let button = Rect::from_min_size(pos2(x, rect.top()), vec2(width, rect.height()));
        x += width;
        button
    })
}

/// The `On` / `Off` pair of a `paint-snap` settings row (`addons/paint-snap/ui.js:102-133`).
/// Returns `true` when either half was clicked.
fn on_off_pair(ui: &Ui, rect: Rect, icon_y: f32, on: bool, theme: &Theme) -> bool {
    // `icon1.dataset.shrink = icon2.dataset.shrink = true` (ui.js:111) → `1em` icons.
    let rtl = rw_i18n::is_rtl();
    let buttons = group_buttons(rect, [TOGGLE_ICON; 2], rtl);
    let mut clicked = false;
    for (index, button) in buttons.into_iter().enumerate() {
        let enabled = (index == 1) != rtl;
        let title = if enabled {
            rw_i18n::addon_msg_or("paint-snap/on", "On")
        } else {
            rw_i18n::addon_msg_or("paint-snap/off", "Off")
        };
        let id = ui.id().with(("addon-onoff", rect.top().to_bits(), index));
        let response = ui
            .interact(button, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(title);
        let active = on == enabled;
        let fill = if active {
            theme.looks_secondary
        } else {
            Color32::TRANSPARENT
        };
        paint_group_button(ui, button, theme, fill, index, 2, rtl);
        paint_addon_icon(
            ui,
            Rect::from_min_size(
                pos2(
                    button_content_left(button, index, rtl),
                    rect.top() + icon_y - TOGGLE_ICON / 2.0,
                ),
                Vec2::splat(TOGGLE_ICON),
            ),
            if enabled { ICON_ON } else { ICON_OFF },
            IconFilter::PaintGray,
            active,
            theme,
        );
        clicked |= response.clicked();
    }
    clicked
}

/// `−  <value>  +` from `createNumberInput` (`addons/paint-snap/ui.js:134-179`,
/// `addons/onion-skinning/userscript.js:617-690`). Returns `true` when the value changed.
fn number_input(
    ui: &mut Ui,
    rect: Rect,
    value: &mut f64,
    min: f64,
    max: f64,
    theme: &Theme,
) -> bool {
    let rtl = rw_i18n::is_rtl();
    let buttons = group_buttons(
        rect,
        [ADDON_BUTTON_ICON, NUMBER_BUTTON_CONTENT, ADDON_BUTTON_ICON],
        rtl,
    );
    let mut changed = false;
    for (index, button) in buttons.into_iter().enumerate() {
        if index == 1 {
            paint_group_button(ui, button, theme, Color32::TRANSPARENT, index, 3, rtl);
            // The input covers the whole value button (`userstyle.css:62-75`): absolute, full
            // size, centered text, no border and no background.
            let id = ui.id().with(("addon-number", rect.top().to_bits()));
            let mut draft = ui
                .ctx()
                .data(|data| data.get_temp::<String>(id))
                .filter(|_| ui.memory(|memory| memory.has_focus(id)))
                .unwrap_or_else(|| format_number(*value));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button));
            let response = child.add(
                rw_theme::TextInput::unframed(&mut draft, button, ADDON_STYLE, theme.text_primary)
                    .centered(true)
                    .id(id),
            );
            if response.has_focus() {
                ui.ctx()
                    .data_mut(|data| data.insert_temp(id, draft.clone()));
            }
            if response.changed()
                && let Ok(next) = draft.trim().parse::<f64>()
                && next.is_finite()
            {
                *value = next.clamp(min, max);
                changed = true;
            }
            continue;
        }
        let id = ui.id().with(("addon-step", rect.top().to_bits(), index));
        let response = ui
            .interact(button, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let fill = if response.is_pointer_button_down_on() {
            theme.looks_transparent // scratch-paint components/button/button.css:8-10
        } else {
            Color32::TRANSPARENT
        };
        paint_group_button(ui, button, theme, fill, index, 3, rtl);
        let decrement = (index == 0) != rtl;
        paint_addon_icon(
            ui,
            Rect::from_min_size(
                pos2(
                    button_content_left(button, index, rtl),
                    button.center().y - ADDON_BUTTON_ICON / 2.0,
                ),
                Vec2::splat(ADDON_BUTTON_ICON),
            ),
            if decrement {
                ICON_DECREMENT
            } else {
                ICON_INCREMENT
            },
            IconFilter::PaintGray,
            false,
            theme,
        );
        if response.clicked() {
            *value = if decrement {
                (*value - 1.0).max(min)
            } else {
                (*value + 1.0).min(max)
            };
            changed = true;
        }
    }
    changed
}

/// A `.button-group` of text buttons, used by onion-skinning's Mode / Layering rows
/// (`addons/onion-skinning/userscript.js:699-750`). Returns the index of the clicked option.
fn text_pair(
    ui: &mut Ui,
    rect: Rect,
    mut options: [&str; 2],
    selected: usize,
    baseline: f32,
    theme: &Theme,
) -> Option<usize> {
    let rtl = rw_i18n::is_rtl();
    if rtl {
        options.reverse();
    }
    let widths = options.map(|label| text::measure_width(ui.ctx(), label, ADDON_STYLE));
    let buttons = group_buttons(rect, widths, rtl);
    let mut clicked = None;
    for (index, button) in buttons.into_iter().enumerate() {
        let choice = if rtl { 1 - index } else { index };
        let id = ui.id().with(("addon-text", rect.top().to_bits(), index));
        let response = ui
            .interact(button, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let active = choice == selected;
        let fill = if active {
            theme.looks_secondary
        } else {
            Color32::TRANSPARENT
        };
        paint_group_button(ui, button, theme, fill, index, 2, rtl);
        text::paint_baseline(
            ui.painter(),
            pos2(
                button_content_left(button, index, rtl),
                rect.top() + baseline,
            ),
            options[index],
            ADDON_STYLE,
            if active {
                Color32::WHITE // onion-skinning/style.css:16-18
            } else {
                theme.text_primary
            },
        );
        if response.clicked() {
            clicked = Some(choice);
        }
    }
    clicked
}

fn text_control_size(ui: &Ui, options: [&str; 2]) -> ControlSize {
    let [first, second] =
        options.map(|label| text::layout(ui.ctx(), label, ADDON_STYLE, Overflow::Visible));
    let inset = ADDON_BUTTON_PAD + BUTTON_BORDER;
    ControlSize {
        size: vec2(
            button_widths([first.size.x, second.size.x], false)
                .into_iter()
                .sum(),
            first.size.y.max(second.size.y) + 2.0 * inset,
        ),
        baseline: inset + first.baseline,
    }
}

fn format_number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        format!("{value}")
    }
}

/// `threshold` row, then `snapToSection` and `snapFromSection`
/// (`scratch-gui/src/addons/addons/paint-snap/ui.js:220-281`).
fn snap_settings(ui: &mut Ui, snap: &mut PaintSnapState, theme: &Theme) {
    use rw_i18n::addon_msg_or as msg;

    let threshold_label = msg("paint-snap/threshold", "Snapping distance");
    let to_title = msg("paint-snap/snapTo", "Snap to:");
    let from_title = msg("paint-snap/snapFrom", "Snap from:");
    let mut snap_to = [
        (
            msg("paint-snap/pageCenter", "Center of the page"),
            &mut snap.page_center,
        ),
        (
            msg("paint-snap/pageAxes", "Page x and y axes"),
            &mut snap.page_axes,
        ),
        (
            msg("paint-snap/pageEdges", "Edges of the page"),
            &mut snap.page_edges,
        ),
        (
            msg("paint-snap/pageCorners", "Corners of the page"),
            &mut snap.page_corners,
        ),
        (
            msg("paint-snap/objectCenters", "Centers of objects"),
            &mut snap.object_centers,
        ),
        (
            msg("paint-snap/objectMidlines", "Midlines of objects"),
            &mut snap.object_midlines,
        ),
        (
            msg("paint-snap/objectEdges", "Edges of objects"),
            &mut snap.object_edges,
        ),
        (
            msg("paint-snap/objectCorners", "Corners of objects"),
            &mut snap.object_corners,
        ),
    ];
    let mut snap_from = [
        (
            msg("paint-snap/boxCenter", "Center of selection"),
            &mut snap.box_center,
        ),
        (
            msg("paint-snap/boxCorners", "Corners of selection"),
            &mut snap.box_corners,
        ),
        (
            msg("paint-snap/boxEdgeMids", "Selection edge midpoints"),
            &mut snap.box_edge_mids,
        ),
    ];

    // Each flex row contributes its own label, group margin, and control width
    // (paint-snap/userstyle.css:43-60, scratch-paint button-group/button-group.css:3-9).
    let label_width = |label: &str| text::measure_width(ui.ctx(), label, ADDON_STYLE);
    let threshold_width = label_width(threshold_label) + ADDON_GROUP_GAP + NUMBER_GROUP_WIDTH;
    let toggle_widths = snap_to
        .iter()
        .chain(&snap_from)
        .map(|(label, _)| label_width(label) + ADDON_GROUP_GAP + TOGGLE_GROUP_WIDTH);
    let titles = [to_title, from_title]
        .map(|title| text::measure_width(ui.ctx(), title, POPUP_TITLE_STYLE) + POPUP_TITLE_MARGIN);
    let width = toggle_widths
        .chain(titles)
        .fold(POPUP_WRAPPER.max(threshold_width), f32::max);

    let middle = icon_middle(ui);
    let number = icon_control_size(ui, NUMBER_GROUP_WIDTH, ADDON_BUTTON_ICON, middle);
    let toggle = icon_control_size(ui, TOGGLE_GROUP_WIDTH, TOGGLE_ICON, middle);
    settings_line(
        ui,
        threshold_label,
        theme,
        width,
        number,
        ADDON_GROUP_GAP,
        |ui, rect| {
            number_input(ui, rect, &mut snap.threshold, 4.0, 100.0, theme);
        },
    );
    for (title, rows) in [
        (to_title, snap_to.as_mut_slice()),
        (from_title, snap_from.as_mut_slice()),
    ] {
        settings_separator(ui, theme, width);
        section_title(ui, title, theme, width);
        for (label, flag) in rows {
            settings_line(
                ui,
                label,
                theme,
                width,
                toggle,
                ADDON_GROUP_GAP,
                |ui, rect| {
                    if on_off_pair(ui, rect, toggle.baseline - middle, **flag, theme) {
                        **flag = !**flag;
                    }
                },
            );
        }
    }
}

/// `addons/onion-skinning/userscript.js:617-750`: four number rows, then Mode and Layering.
fn onion_settings(ui: &mut Ui, onion: &mut OnionSettings, theme: &Theme) {
    use rw_i18n::addon_msg_or as msg;

    let mut values = [
        onion.previous as f64,
        onion.next as f64,
        f64::from(onion.opacity),
        f64::from(onion.step),
    ];
    let numbers = [
        msg("onion-skinning/previous", "Previous costumes"),
        msg("onion-skinning/next", "Next costumes"),
        msg("onion-skinning/opacity", "Opacity (%)"),
        msg("onion-skinning/opacityStep", "Opacity step (%)"),
    ];
    let choices = [
        (
            msg("onion-skinning/mode", "Mode"),
            [
                msg("onion-skinning/merge", "Merge"),
                msg("onion-skinning/tint", "Tint"),
            ],
            &mut onion.tint,
        ),
        (
            msg("onion-skinning/layering", "Layering"),
            [
                msg("onion-skinning/front", "Front"),
                msg("onion-skinning/behind", "Behind"),
            ],
            &mut onion.behind,
        ),
    ]
    .map(|(label, options, second)| (label, options, second, text_control_size(ui, options)));
    let gap = ADDON_GROUP_GAP + POPUP_GAP; // onion-skinning/style.css:62-67
    let row_width = |label: &str, control_width: f32| {
        text::measure_width(ui.ctx(), label, ADDON_STYLE) + gap + control_width
    };
    let width = numbers
        .iter()
        .map(|label| row_width(label, NUMBER_GROUP_WIDTH))
        .chain(
            choices
                .iter()
                .map(|(label, _, _, control)| row_width(label, control.size.x)),
        )
        .fold(POPUP_WRAPPER, f32::max);

    let number = icon_control_size(ui, NUMBER_GROUP_WIDTH, ADDON_BUTTON_ICON, icon_middle(ui));
    for (label, value) in numbers.into_iter().zip(&mut values) {
        settings_line(ui, label, theme, width, number, gap, |ui, rect| {
            number_input(ui, rect, value, 0.0, 100.0, theme);
        });
    }
    onion.previous = values[0].round().max(0.0) as usize;
    onion.next = values[1].round().max(0.0) as usize;
    onion.opacity = values[2].clamp(0.0, 100.0) as f32;
    onion.step = values[3].clamp(0.0, 100.0) as f32;
    for (label, options, second, size) in choices {
        settings_line(ui, label, theme, width, size, gap, |ui, rect| {
            if let Some(choice) = text_pair(
                ui,
                rect,
                options,
                usize::from(*second),
                size.baseline,
                theme,
            ) {
                *second = choice == 1;
            }
        });
    }
}

/// The two snapping priorities from the reference. Point targets beat axis targets, and within
/// one priority the closest candidate wins (`addons/paint-snap/updateSelectTool.js:161-186`:
/// `priority = ["point", "itemSideVert", "itemSideHoriz", "xcoord", "ycoord", "generated", undefined]`,
/// `sortByPrioOrDist`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum SnapPriority {
    /// `type: "point"` — a two-dimensional target; a hit must not slide along a line.
    Point,
    /// `xcoord` / `itemSideVert` — a vertical guide line.
    Vertical,
    /// `ycoord` / `itemSideHoriz` — a horizontal guide line.
    Horizontal,
    /// `width` / `height` — a size match, used only by the scale tool.
    Size,
}

/// One candidate of the `snapTo` set as `createSnapPoints` builds it
/// (`addons/paint-snap/genSnapPoints.js:23-235`).
#[derive(Clone, Copy, Debug)]
struct SnapTarget {
    priority: SnapPriority,
    /// The snapped position; for `Vertical`/`Horizontal` only one coordinate is read.
    x: f64,
    y: f64,
}

/// One `snapFrom` anchor of the moving selection
/// (`addons/paint-snap/genSnapPoints.js:4-22`).
#[derive(Clone, Copy, Debug)]
struct SnapOrigin {
    x: f64,
    y: f64,
}

/// Build the `snapTo` candidate set for a move drag, in the reference's stable insertion order.
fn snap_targets(state: &PaintSnapState, board: [f64; 4], siblings: &[[f64; 4]]) -> Vec<SnapTarget> {
    let [bx0, by0, bx1, by1] = board;
    let bcx = (bx0 + bx1) * 0.5;
    let bcy = (by0 + by1) * 0.5;
    let mut targets = Vec::new();
    // genSnapPoints.js:25-33 — `bounds_c` is a point.
    if state.page_center {
        targets.push(SnapTarget {
            priority: SnapPriority::Point,
            x: bcx,
            y: bcy,
        });
    }
    // genSnapPoints.js:35-41 — the two page axes.
    if state.page_axes {
        targets.push(SnapTarget {
            priority: SnapPriority::Vertical,
            x: bcx,
            y: 0.0,
        });
        targets.push(SnapTarget {
            priority: SnapPriority::Horizontal,
            x: 0.0,
            y: bcy,
        });
    }
    // genSnapPoints.js:43-81 — page edges and their midpoints.
    if state.page_edges {
        targets.extend([
            SnapTarget {
                priority: SnapPriority::Vertical,
                x: bx0,
                y: 0.0,
            },
            SnapTarget {
                priority: SnapPriority::Vertical,
                x: bx1,
                y: 0.0,
            },
            SnapTarget {
                priority: SnapPriority::Horizontal,
                x: 0.0,
                y: by0,
            },
            SnapTarget {
                priority: SnapPriority::Horizontal,
                x: 0.0,
                y: by1,
            },
            SnapTarget {
                priority: SnapPriority::Point,
                x: bx0,
                y: bcy,
            },
            SnapTarget {
                priority: SnapPriority::Point,
                x: bx1,
                y: bcy,
            },
            SnapTarget {
                priority: SnapPriority::Point,
                x: bcx,
                y: by0,
            },
            SnapTarget {
                priority: SnapPriority::Point,
                x: bcx,
                y: by1,
            },
        ]);
    }
    // genSnapPoints.js:83-96 — page corners.
    if state.page_corners {
        targets.extend([
            SnapTarget {
                priority: SnapPriority::Point,
                x: bx0,
                y: by0,
            },
            SnapTarget {
                priority: SnapPriority::Point,
                x: bx1,
                y: by0,
            },
            SnapTarget {
                priority: SnapPriority::Point,
                x: bx0,
                y: by1,
            },
            SnapTarget {
                priority: SnapPriority::Point,
                x: bx1,
                y: by1,
            },
        ]);
    }
    // genSnapPoints.js:98-235 — every other painted object, in layer order.
    for &[sx0, sy0, sx1, sy1] in siblings {
        let scx = (sx0 + sx1) * 0.5;
        let scy = (sy0 + sy1) * 0.5;
        if state.object_edges {
            targets.extend([
                SnapTarget {
                    priority: SnapPriority::Vertical,
                    x: sx1,
                    y: 0.0,
                },
                SnapTarget {
                    priority: SnapPriority::Vertical,
                    x: sx0,
                    y: 0.0,
                },
                SnapTarget {
                    priority: SnapPriority::Horizontal,
                    x: 0.0,
                    y: sy0,
                },
                SnapTarget {
                    priority: SnapPriority::Horizontal,
                    x: 0.0,
                    y: sy1,
                },
            ]);
        }
        if state.object_centers {
            targets.push(SnapTarget {
                priority: SnapPriority::Point,
                x: scx,
                y: scy,
            });
        }
        if state.object_midlines {
            targets.extend([
                SnapTarget {
                    priority: SnapPriority::Vertical,
                    x: scx,
                    y: 0.0,
                },
                SnapTarget {
                    priority: SnapPriority::Horizontal,
                    x: 0.0,
                    y: scy,
                },
            ]);
        }
        if state.object_corners {
            targets.extend([
                SnapTarget {
                    priority: SnapPriority::Point,
                    x: sx0,
                    y: sy0,
                },
                SnapTarget {
                    priority: SnapPriority::Point,
                    x: sx1,
                    y: sy0,
                },
                SnapTarget {
                    priority: SnapPriority::Point,
                    x: sx0,
                    y: sy1,
                },
                SnapTarget {
                    priority: SnapPriority::Point,
                    x: sx1,
                    y: sy1,
                },
            ]);
        }
    }
    targets
}

/// The selected `snapFrom` anchors, in reference insertion order (center, corners, edge mids —
/// `addons/paint-snap/genSnapPoints.js:4-22`).
fn snap_origins(state: &PaintSnapState, moving: [f64; 4]) -> Vec<SnapOrigin> {
    let [mx0, my0, mx1, my1] = moving;
    let mcx = (mx0 + mx1) * 0.5;
    let mcy = (my0 + my1) * 0.5;
    let mut origins = Vec::new();
    if state.box_center {
        origins.push(SnapOrigin { x: mcx, y: mcy });
    }
    if state.box_corners {
        origins.extend([
            SnapOrigin { x: mx0, y: my0 },
            SnapOrigin { x: mx1, y: my0 },
            SnapOrigin { x: mx0, y: my1 },
            SnapOrigin { x: mx1, y: my1 },
        ]);
    }
    if state.box_edge_mids {
        origins.extend([
            SnapOrigin { x: mx0, y: mcy },
            SnapOrigin { x: mx1, y: mcy },
            SnapOrigin { x: mcx, y: my0 },
            SnapOrigin { x: mcx, y: my1 },
        ]);
    }
    origins
}

/// `checkPointsClose` (`addons/paint-snap/helpers.js:6-13`): both offsets must be *strictly* under
/// the threshold, which is `threshold / paper.view.zoom` (`updateSelectTool.js:100,257`).
fn points_close(a: (f64, f64), b: (f64, f64), threshold: f64) -> bool {
    (a.0 - b.0).abs() < threshold && (a.1 - b.1).abs() < threshold
}

/// Compute `paint-snap` movement adjustment & visual guides for dragging `moving` (`[x0,y0,x1,y1]`).
///
/// Port of `updateSelectTool.js:104-198`: every `snapFrom` anchor is moved by the drag vector,
/// paired with every `snapTo` candidate, filtered by `checkPointsClose`, then sorted by
/// (`priority`, distance) with the reference's stable ordering. The single best pair wins, so a
/// point target always beats an axis line even when the axis line is nearer.
pub fn compute_snap_move(
    state: &PaintSnapState,
    moving: [f64; 4],
    delta: [f64; 2],
    board: [f64; 4],
    siblings: &[[f64; 4]],
    zoom: f64,
) -> ([f64; 2], Vec<SnapGuide>) {
    let threshold = state.threshold / zoom.max(0.05);
    let origins = snap_origins(state, moving);
    if origins.is_empty() {
        return ([0.0, 0.0], Vec::new());
    }
    let targets = snap_targets(state, board, siblings);
    let [bx0, by0, bx1, by1] = board;

    // `generatedSnapPoints` (updateSelectTool.js:155-160): the anchor after the drag vector.
    let mut best: Option<(SnapPriority, f64, usize, [f64; 2])> = None;
    for (origin_index, origin) in origins.iter().enumerate() {
        let moved = (origin.x + delta[0], origin.y + delta[1]);
        for target in &targets {
            let point = match target.priority {
                // A `point` target is absolute; an axis target is projected onto the moved anchor
                // so the guide line always crosses it (updateSelectTool.js:141-152).
                SnapPriority::Point => (target.x, target.y),
                SnapPriority::Vertical => (target.x, moved.1),
                SnapPriority::Horizontal => (moved.0, target.y),
                SnapPriority::Size => continue,
            };
            if !points_close(moved, point, threshold) {
                continue;
            }
            let distance = (point.0 - moved.0).hypot(point.1 - moved.1);
            let candidate = (target.priority, distance, origin_index, [point.0, point.1]);
            let better = match best {
                None => true,
                Some((priority, best_distance, best_origin, _)) => {
                    (candidate.0, candidate.2) < (priority, best_origin)
                        || ((candidate.0, candidate.2) == (priority, best_origin)
                            && candidate.1 < best_distance)
                }
            };
            if better {
                best = Some(candidate);
            }
        }
    }

    let Some((priority, _, origin_index, point)) = best else {
        return ([0.0, 0.0], Vec::new());
    };
    let origin = origins[origin_index];
    let delta = [point[0] - origin.x, point[1] - origin.y];
    let guide = match priority {
        SnapPriority::Point => SnapGuide::Point {
            x: point[0],
            y: point[1],
            color: state.guide_color,
        },
        SnapPriority::Vertical => SnapGuide::Line {
            x0: point[0],
            y0: by0,
            x1: point[0],
            y1: by1,
            color: state.guide_color,
        },
        SnapPriority::Horizontal => SnapGuide::Line {
            x0: bx0,
            y0: point[1],
            x1: bx1,
            y1: point[1],
            color: state.guide_color,
        },
        SnapPriority::Size => return ([0.0, 0.0], Vec::new()),
    };
    (delta, vec![guide])
}

/// Compute `paint-snap` delta adjustment & guides for handle scaling.
///
/// Port of `updateScaleTool.js:130-339` plus `genScalePoints.js`. The scale tool measures against
/// the *corner* position `this.corner` rather than the final selection edge (they are the same
/// only when the drag follows the handle exactly), and it also snaps to matching *sizes*:
/// `width` compares |selection width| with the distance between two `ycoord` coordinates, `height`
/// compares |selection height| with the distance between two `xcoord` coordinates.
#[allow(clippy::too_many_arguments)]
pub fn compute_snap_scale(
    state: &PaintSnapState,
    bounds: [f64; 4],
    handle_x: i8,
    handle_y: i8,
    delta: [f64; 2],
    board: [f64; 4],
    siblings: &[[f64; 4]],
    zoom: f64,
) -> ([f64; 2], Vec<SnapGuide>) {
    let threshold = state.threshold / zoom.max(0.05);
    let [bx0, by0, bx1, by1] = board;
    let bcx = (bx0 + bx1) * 0.5;
    let bcy = (by0 + by1) * 0.5;
    // `sx`/`sy` in `createScalePoints`: a width guide only exists while the x axis moves, and a
    // height guide only while the y axis moves (`genScalePoints.js:10,52-88,90-155`).
    let does_x = handle_x != 0;
    let does_y = handle_y != 0;
    // The dragged handle's new position, i.e. `this.corner` after the delta (`updateScaleTool.js:236`).
    let corner = [
        if handle_x > 0 { bounds[2] } else { bounds[0] } + delta[0],
        if handle_y > 0 { bounds[3] } else { bounds[1] } + delta[1],
    ];

    // (priority, distance, target coordinate, clamp min, clamp max) — clamped ends are the
    // perpendicular extent a size guide is drawn across.
    let mut x_candidates: Vec<(SnapPriority, f64, f64)> = Vec::new();
    let mut y_candidates: Vec<(SnapPriority, f64, f64)> = Vec::new();
    if state.page_axes {
        if does_x {
            x_candidates.push((SnapPriority::Vertical, (corner[0] - bcx).abs(), bcx));
        }
        if does_y {
            y_candidates.push((SnapPriority::Horizontal, (corner[1] - bcy).abs(), bcy));
        }
    }
    if state.page_edges {
        if does_x {
            x_candidates.extend([
                (SnapPriority::Vertical, (corner[0] - bx0).abs(), bx0),
                (SnapPriority::Vertical, (corner[0] - bx1).abs(), bx1),
            ]);
        }
        if does_y {
            y_candidates.extend([
                (SnapPriority::Horizontal, (corner[1] - by0).abs(), by0),
                (SnapPriority::Horizontal, (corner[1] - by1).abs(), by1),
            ]);
        }
        // `bounds_w`: matching the page width (bx1 − bx0) against the dragged width.
        if does_x {
            let width = (bounds[2] - bounds[0]) + delta[0] * f64::from(handle_x);
            let target = (bx1 - bx0).abs();
            x_candidates.push((SnapPriority::Size, (width.abs() - target).abs(), bx1));
        }
        // `bounds_h`: matching the page height (by1 − by0) against the dragged height.
        if does_y {
            let height = (bounds[3] - bounds[1]) + delta[1] * f64::from(handle_y);
            let target = (by1 - by0).abs();
            y_candidates.push((SnapPriority::Size, (height.abs() - target).abs(), by1));
        }
    }
    for &[sx0, sy0, sx1, sy1] in siblings {
        if state.object_edges {
            if does_x {
                x_candidates.extend([
                    (SnapPriority::Vertical, (corner[0] - sx1).abs(), sx1),
                    (SnapPriority::Vertical, (corner[0] - sx0).abs(), sx0),
                ]);
            }
            if does_y {
                y_candidates.extend([
                    (SnapPriority::Horizontal, (corner[1] - sy0).abs(), sy0),
                    (SnapPriority::Horizontal, (corner[1] - sy1).abs(), sy1),
                ]);
            }
            // `item_…_w` (genScalePoints.js:112-119) compares the dragged width with the object's
            // vertical extent; `item_…_h` compares the dragged height with the horizontal extent.
            if does_x {
                let width = (bounds[2] - bounds[0]) + delta[0] * f64::from(handle_x);
                let target = (sy1 - sy0).abs();
                x_candidates.push((SnapPriority::Size, (width.abs() - target).abs(), sx1));
            }
            if does_y {
                let height = (bounds[3] - bounds[1]) + delta[1] * f64::from(handle_y);
                let target = (sx1 - sx0).abs();
                y_candidates.push((SnapPriority::Size, (height.abs() - target).abs(), sy0));
            }
        }
        if state.object_midlines {
            let scx = (sx0 + sx1) * 0.5;
            let scy = (sy0 + sy1) * 0.5;
            if does_x {
                x_candidates.push((SnapPriority::Vertical, (corner[0] - scx).abs(), scx));
            }
            if does_y {
                y_candidates.push((SnapPriority::Horizontal, (corner[1] - scy).abs(), scy));
            }
        }
    }

    // `sortByPrioOrDist` keeps the first candidate of a priority + distance tie, which is the
    // insertion order above (`updateScaleTool.js:252-257`).
    let best = |candidates: &[(SnapPriority, f64, f64)]| {
        candidates
            .iter()
            .filter(|&&(_, distance, _)| distance < threshold)
            .copied()
            .reduce(|a, b| {
                if b.1 < a.1 || (b.1 == a.1 && b.0 < a.0) {
                    b
                } else {
                    a
                }
            })
    };

    let mut out = delta;
    let mut guides = Vec::new();
    if let Some((priority, _, coordinate)) = best(&x_candidates) {
        out[0] = coordinate - if handle_x > 0 { bounds[2] } else { bounds[0] };
        guides.push(match priority {
            // A size match shows the parallel pair of end ticks plus the middle line
            // (`updateScaleTool.js:349-382`); collapse it to the reference's axis guide line.
            SnapPriority::Size => SnapGuide::Line {
                x0: bx0,
                y0: coordinate,
                x1: bx1,
                y1: coordinate,
                color: state.guide_color,
            },
            _ => SnapGuide::Line {
                x0: coordinate,
                y0: by0,
                x1: coordinate,
                y1: by1,
                color: state.guide_color,
            },
        });
    }
    if let Some((priority, _, coordinate)) = best(&y_candidates) {
        out[1] = coordinate - if handle_y > 0 { bounds[3] } else { bounds[1] };
        guides.push(match priority {
            SnapPriority::Size => SnapGuide::Line {
                x0: coordinate,
                y0: by0,
                x1: coordinate,
                y1: by1,
                color: state.guide_color,
            },
            _ => SnapGuide::Line {
                x0: bx0,
                y0: coordinate,
                x1: bx1,
                y1: coordinate,
                color: state.guide_color,
            },
        });
    }
    (out, guides)
}

impl OnionSettings {
    fn new(settings: &SettingsStore) -> Self {
        let get = |key| {
            settings
                .number_setting("onion-skinning", key)
                .clamp(0.0, 100.0)
        };
        Self {
            show: settings.bool_setting("onion-skinning", "default"),
            previous: get("previous") as usize,
            next: get("next") as usize,
            opacity: get("opacity") as f32,
            step: get("opacityStep") as f32,
            behind: settings.string_setting("onion-skinning", "layering") == "behind",
            tint: settings.string_setting("onion-skinning", "mode") == "tint",
        }
    }
}

impl SettingsStore {
    pub fn paint_defaults(&self) -> Option<PaintDefaults> {
        let addon = "default-costume-editor-color";
        if !self.enabled(addon) {
            return None;
        }
        Some(PaintDefaults {
            fill: self.color_setting(addon, "fill")?,
            stroke: self.color_setting(addon, "stroke")?,
            stroke_width: self.number_setting(addon, "strokeSize").clamp(0.0, 100.0) as f32,
            persist_last_colors: self.bool_setting(addon, "persistence"),
        })
    }

    pub fn paste_offset(&self, offset: Vec2) -> Vec2 {
        if self.enabled("disable-paste-offset") {
            Vec2::ZERO
        } else {
            offset
        }
    }

    pub fn paint_shear(
        &self,
        bounds: Rect,
        handle: Pos2,
        delta: Vec2,
        centered: bool,
    ) -> Option<(Pos2, Vec2)> {
        if !self.enabled("paint-skew") || bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            return None;
        }
        let center = bounds.center();
        let relative = handle - center;
        // `addons/paint-skew/userscript.js:27-47`: the shear anchor is the *group centre* plus or
        // minus half the original bounds, not the opposite handle:
        //   topCenter / leftCenter  → position + (bounds.width / 2, bounds.height / 2)
        //   bottomCenter/rightCenter→ position − (bounds.width / 2, bounds.height / 2)
        // Alt (`skewCenter`) uses the group centre itself.
        let pivot = if centered {
            center
        } else {
            let plus =
                (relative.x == 0.0 && relative.y < 0.0) || (relative.y == 0.0 && relative.x < 0.0);
            let half = vec2(bounds.width() / 2.0, bounds.height() / 2.0);
            if plus { center + half } else { center - half }
        };
        // `shearMult = this.skewCenter ? 2 : 1` (userscript.js:53).
        let mult = if centered { 2.0 } else { 1.0 };
        // userscript.js:56-58: `shearX = skx / bounds.height * shearMult`,
        // `shearY = sky / bounds.width * shearMult` — each axis is divided by the dimension
        // *perpendicular* to the movement. The signs come from the `doShear` switch
        // (userscript.js:96-120): top is −dx, bottom +dx, left is −dy, right +dy.
        let shear_x = if relative.y.abs() > 0.0 {
            relative.y.signum() * delta.x * mult / bounds.height()
        } else {
            0.0
        };
        let shear_y = if relative.x.abs() > 0.0 {
            relative.x.signum() * delta.y * mult / bounds.width()
        } else {
            0.0
        };
        Some((pivot, vec2(shear_x, shear_y)))
    }
}

/// 5.5px outer and 4px inner radius, 1px lines, `rgba(0,0,0,0.12)` shadow
/// (`addons/paint-snap/updateSelectTool.js:51-70`: `radius: 5.5 / paper.view.zoom`,
/// `opacity: 0.12`, `radius: 4 / paper.view.zoom`, `strokeWidth: 1 / paper.view.zoom`,
/// `fillColor: "black"`).
pub fn snap_guide_colors(color: Color32) -> (Color32, Color32) {
    (color, Color32::from_black_alpha(SNAP_GUIDE_SHADOW_ALPHA))
}

/// `opacity: 0.12` on a black fill is `rgba(0, 0, 0, 0.12)` → 0.12 × 255 = 30.6 → 31.
pub const SNAP_GUIDE_SHADOW_ALPHA: u8 = 31;

/// One row of `TOOL_INFO` in `addons/default-costume-editor-color/userscript.js:56-100`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToolColorDefaults {
    /// `resetsFill` — the tool re-applies the persisted fill on activation.
    pub resets_fill: bool,
    /// `resetsStroke` — the tool re-applies the persisted stroke (and width) on activation.
    pub resets_stroke: bool,
    /// `requiresNonZeroStrokeWidth` — a 0 width is replaced by 1 so the stroke is visible.
    pub requires_non_zero_stroke_width: bool,
    /// `supportsGradient` — a gradient survives the switch; otherwise only the primary colour is
    /// written and the existing gradient type/secondary stay (`userscript.js:120-137`).
    pub supports_gradient: bool,
}

/// `TOOL_INFO[state.scratchPaint.mode]` (`addons/default-costume-editor-color/userscript.js:56-100`).
/// The keys are scratch-paint's mode names (`src/lib/modes.js`), which append `BIT_` in raster
/// mode. `ERASER` and `BIT_ERASER` are empty objects.
pub fn tool_color_defaults(mode: &str) -> ToolColorDefaults {
    let flags = |resets_fill: bool, resets_stroke: bool, non_zero: bool, gradient: bool| {
        ToolColorDefaults {
            resets_fill,
            resets_stroke,
            requires_non_zero_stroke_width: non_zero,
            supports_gradient: gradient,
        }
    };
    match mode {
        "BRUSH" => flags(true, false, false, false),
        "ERASER" | "BIT_ERASER" => flags(false, false, false, false),
        "LINE" => flags(false, true, true, true),
        "FILL" => flags(true, false, false, true),
        "SELECT" | "RESHAPE" => flags(false, false, false, true),
        "OVAL" | "RECT" => flags(true, true, false, true),
        "TEXT" => flags(true, true, false, false),
        "BIT_BRUSH" => flags(true, false, false, false),
        "BIT_LINE" => flags(true, false, true, false),
        "BIT_OVAL" | "BIT_RECT" => flags(true, true, false, true),
        "BIT_TEXT" => flags(true, true, false, false),
        "BIT_FILL" => flags(true, false, false, true),
        "BIT_SELECT" => flags(false, false, false, true),
        _ => flags(false, false, false, false),
    }
}

/// `addons/default-costume-editor-color/userscript.js:120-137` — a tool swap only rewrites the
/// secondary colour and gradient type when the tool `supportsGradient`.
pub fn tool_supports_gradient(mode: &str) -> bool {
    tool_color_defaults(mode).supports_gradient
}

/// `addons/default-costume-editor-color/userscript.js:143-147`: `width === 0 && mustBeNonZero`
/// becomes `1`, always clamped by the manifest's 0..100 `strokeSize` range.
pub fn stroke_width_for(width: f32, requires_non_zero: bool) -> f32 {
    let width = width.clamp(0.0, 100.0);
    if width == 0.0 && requires_non_zero {
        1.0
    } else {
        width
    }
}

/// `addons/default-costume-editor-color/userscript.js:220-222` `isValidColorToPersist`:
/// `primary !== null && primary !== MIXED`.
pub fn is_valid_color_to_persist(primary: Option<Color32>, mixed: bool) -> bool {
    primary.is_some() && !mixed
}

pub fn tint_onion_rgba(pixels: &mut [u8], color: Color32) {
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        if pixel[3] == 0 {
            continue;
        }
        let average =
            (f64::from(pixel[0]) + f64::from(pixel[1]) + f64::from(pixel[2])) / (255.0 * 3.0);
        let weight = average / 1.5 + (1.0 - 1.0 / 1.5);
        for (channel, reference) in pixel[0..3].iter_mut().zip([r, g, b]) {
            *channel = (f64::from(reference) * weight).round_ties_even() as u8;
        }
    }
}

pub fn shear_point(point: Pos2, pivot: Pos2, shear: Vec2) -> Pos2 {
    let local = point - pivot;
    pos2(point.x + shear.x * local.y, point.y + shear.y * local.x)
}

pub fn shade_gradient() -> Image<'static> {
    Image::from_bytes(
        "bytes://addon-paint/sv-gr.png",
        include_bytes!("../assets/paint/sv-gr.png").as_slice(),
    )
}

impl Addons {
    /// Copy a single selected bitmap, using its PNG bytes from the paint model.
    pub fn copy_bitmap(&self, png: &[u8]) -> bool {
        self.active.enabled("bitmap-copy") && self.platform.copy_png(png)
    }

    /// Sample the VM renderer using a position inside the stage in CSS coordinates.
    pub fn pick_stage_color(&self, stage: Rect, pointer: Pos2) -> Option<Color32> {
        if !self.active.enabled("pick-colors-from-stage") || !stage.contains(pointer) {
            return None;
        }
        let cursor = pointer - stage.min;
        let color = self.invoke(
            "stageColor",
            &serde_json::json!({ "x": cursor.x, "y": cursor.y }),
        )?;
        let channel = |name| u8::try_from(color.get(name)?.as_u64()?).ok();
        let a = channel("a").unwrap_or(255);
        Some(Color32::from_rgba_unmultiplied(
            channel("r")?,
            channel("g")?,
            channel("b")?,
            a,
        ))
    }

    /// Sample a magnifying loupe patch around `pointer` on the Stage for `pick-colors-from-stage`.
    pub fn stage_color_patch(
        &self,
        stage: Rect,
        pointer: Pos2,
        radius: u32,
    ) -> Option<StageColorPatch> {
        if !self.active.enabled("pick-colors-from-stage") || !stage.contains(pointer) {
            return None;
        }
        let cursor = pointer - stage.min;
        let val = self.invoke(
            "stageColorPatch",
            &serde_json::json!({ "x": cursor.x, "y": cursor.y, "radius": radius }),
        )?;
        let width = u32::try_from(val.get("width")?.as_u64()?).ok()?;
        let height = u32::try_from(val.get("height")?.as_u64()?).ok()?;
        let rgba_arr = val.get("rgba")?.as_array()?;
        if rgba_arr.len() != 4 {
            return None;
        }
        let rgba = [
            rgba_arr[0].as_u64()? as u8,
            rgba_arr[1].as_u64()? as u8,
            rgba_arr[2].as_u64()? as u8,
            rgba_arr[3].as_u64()? as u8,
        ];
        let pixels: Vec<u8> = val
            .get("pixels")?
            .as_array()?
            .iter()
            .filter_map(|v| v.as_u64().map(|n| n as u8))
            .collect();
        if pixels.len() != (width as usize) * (height as usize) * 4 {
            return None;
        }
        Some(StageColorPatch {
            rgba,
            width,
            height,
            pixels,
        })
    }
}

impl SettingsStore {
    pub fn copy_selected_bitmap(&self, png: &[u8]) -> bool {
        self.enabled("bitmap-copy") && crate::platform::Platform::new().copy_png(png)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> PaintSnapState {
        PaintSnapState {
            enabled: true,
            // paint-snap/_manifest_entry.js: `threshold` default 10, `guide-color` #ff0000.
            threshold: 10.0,
            guide_color: Color32::from_rgb(255, 0, 0),
            page_edges: true,
            page_center: true,
            page_axes: true,
            page_corners: false,
            object_edges: true,
            object_centers: true,
            object_midlines: true,
            object_corners: false,
            box_center: true,
            box_corners: false,
            box_edge_mids: false,
        }
    }

    const BOARD: [f64; 4] = [0.0, 0.0, 960.0, 720.0];

    /// The reference sorts candidates by (`priority`, distance) with the priority list
    /// `["point", "itemSideVert", "itemSideHoriz", "xcoord", "ycoord", "generated", undefined]`
    /// (`updateSelectTool.js:161-186`). A nearby axis line must lose to a farther point target.
    #[test]
    fn point_target_beats_a_nearer_axis_line() {
        let mut state = state();
        // Page centre is a point at (480, 360); page axes add x=480 / y=360 lines.
        state.page_center = true;
        state.box_center = true;
        // Selection centre 6px below the centre: distance to the point is 6, to the y axis 6;
        // the point wins on priority, not distance.
        let moving = [470.0, 354.0, 490.0, 366.0]; // centre (480, 360) exactly
        let _ = moving;
        // Offset the centre so both a point and an axis are within the 10px threshold.
        let moving = [478.0, 352.0, 482.0, 356.0]; // centre (480, 354), 6 from the y axis
        let (delta, guides) = compute_snap_move(&state, moving, [0.0, 0.0], BOARD, &[], 1.0);
        assert_eq!(delta, [0.0, 6.0]);
        assert!(matches!(
            guides.as_slice(),
            [SnapGuide::Point { x: 480.0, .. }]
        ));
    }

    /// `checkPointsClose` (`helpers.js:6-13`) uses strict `<` on *both* offsets, and the threshold
    /// is `threshold / view.zoom` (`updateSelectTool.js:100`).
    #[test]
    fn threshold_is_scaled_by_zoom_and_strict() {
        let base = state();
        // Centre 9px from the y axis, zoom 1 → within 10, snaps exactly onto the axis.
        let moving = [469.0, 400.0, 487.0, 420.0]; // centre (478, 410)
        let (delta, guides) = compute_snap_move(&base, moving, [0.0, 0.0], BOARD, &[], 1.0);
        assert_eq!(delta, [2.0, 0.0]);
        assert!(matches!(
            guides.as_slice(),
            [SnapGuide::Line {
                x0: 480.0,
                x1: 480.0,
                ..
            }]
        ));
        // A point target needs *both* offsets under the threshold. Centre (475, 375) is 5 from
        // the page centre horizontally and 15 vertically: 15 ≥ 10 at zoom 1, so no point snap.
        let moving = [470.0, 370.0, 480.0, 380.0]; // centre (475, 375)
        let mut point_only = state();
        point_only.page_axes = false;
        point_only.page_edges = false;
        let (delta, guides) = compute_snap_move(&point_only, moving, [0.0, 0.0], BOARD, &[], 1.0);
        assert_eq!(delta, [0.0, 0.0]);
        assert!(guides.is_empty());
        // Zoom 0.5 doubles the world threshold to 20, so the same gap now snaps to the centre.
        let (delta, _) = compute_snap_move(&point_only, moving, [0.0, 0.0], BOARD, &[], 0.5);
        assert_eq!(delta, [5.0, -15.0]);
    }

    /// `boxCenter` / `boxCorners` / `boxEdgeMids` anchor sets
    /// (`genSnapPoints.js:4-22`). Only the configured anchors participate.
    #[test]
    fn from_anchor_selection_controls_the_snap() {
        let mut state = state();
        state.box_center = false;
        state.box_corners = true;
        // With only corners enabled, a corner landing on the page centre's axes snaps.
        let moving = [482.0, 0.0, 522.0, 40.0]; // top-left x = 482, 2 from the x axis
        let (delta, _) = compute_snap_move(&state, moving, [0.0, 0.0], BOARD, &[], 1.0);
        assert_eq!(delta, [-2.0, 0.0]);
    }

    /// A click that creates no snap returns the identity and paints nothing.
    #[test]
    fn no_candidates_means_no_adjustment_and_no_guides() {
        let mut state = state();
        state.page_center = false;
        state.page_axes = false;
        state.page_edges = false;
        let (delta, guides) = compute_snap_move(
            &state,
            [100.0, 100.0, 200.0, 200.0],
            [0.0, 0.0],
            BOARD,
            &[],
            1.0,
        );
        assert_eq!(delta, [0.0, 0.0]);
        assert!(guides.is_empty());
    }

    /// The scale tool snaps the *corner* to targets (`updateScaleTool.js:236,277-301`); the guide
    /// must span the page, matching `axisLineX` endpoints (`bounds.top`/`bounds.bottom`).
    #[test]
    fn scale_snaps_the_dragged_corner_to_an_axis() {
        let mut state = state();
        state.page_axes = true;
        state.page_edges = false;
        state.object_edges = false;
        state.object_midlines = false;
        state.page_center = false;
        // Bounds end at x=477; dragging the right edge +5 puts the corner at 482, 2 from the page
        // x axis at 480, so the snapped x is 480 and the delta adjustment is +3 (480 − 477).
        let bounds = [400.0, 100.0, 477.0, 200.0];
        let (delta, guides) = compute_snap_scale(&state, bounds, 1, 0, [5.0, 0.0], BOARD, &[], 1.0);
        assert_eq!(delta, [3.0, 0.0]);
        assert!(matches!(
            guides.as_slice(),
            [SnapGuide::Line {
                x0: 480.0,
                x1: 480.0,
                y0: 0.0,
                y1: 720.0,
                ..
            }]
        ));
    }

    /// `paint-skew/userscript.js:27-47`: the off-centre pivot is the group centre ± half the
    /// original bounds — plus for top/left, minus for bottom/right.
    #[test]
    fn skew_pivot_is_centre_offset_by_half_the_bounds() {
        let mut settings = SettingsStore::default();
        settings.set_enabled("paint-skew", Some(true)).unwrap();
        let bounds = egui::Rect::from_min_size(egui::pos2(100.0, 100.0), egui::vec2(40.0, 20.0));
        let center = bounds.center();
        // Left handle → center + (w/2, h/2) = (140, 120).
        let (pivot, _) = settings
            .paint_shear(bounds, egui::pos2(80.0, 110.0), egui::vec2(1.0, 0.0), false)
            .unwrap();
        assert_eq!(pivot, egui::pos2(140.0, 120.0));
        // Right handle → center − (w/2, h/2) = (100, 100).
        let (pivot, _) = settings
            .paint_shear(
                bounds,
                egui::pos2(140.0, 110.0),
                egui::vec2(1.0, 0.0),
                false,
            )
            .unwrap();
        assert_eq!(pivot, egui::pos2(100.0, 100.0));
        // Alt uses the centre and doubles the shear (`userscript.js:53`): delta 10 over the 20px
        // height × 2 = 1.0. Only the top/bottom handles shear horizontally, so use the top one.
        let (pivot, shear) = settings
            .paint_shear(bounds, egui::pos2(120.0, 90.0), egui::vec2(10.0, 0.0), true)
            .unwrap();
        assert_eq!(pivot, center);
        assert_eq!(shear.x, -1.0); // top handle: −10 / 20 × 2
    }

    /// `addons/paint-snap/updateSelectTool.js:51-70`.
    #[test]
    fn snap_guide_shadow_uses_the_authored_alpha() {
        assert_eq!(SNAP_GUIDE_SHADOW_ALPHA, 31); // opacity 0.12 × 255 = 30.6 → 31
        let (color, shadow) = snap_guide_colors(Color32::from_rgb(255, 0, 0));
        assert_eq!(color, Color32::from_rgb(255, 0, 0));
        assert_eq!(shadow.to_srgba_unmultiplied(), [0, 0, 0, 31]);
    }

    /// `addons/paint-snap/userscript.js:9-16`: only `guide-color` is live, so a colour change must
    /// keep the session toggle rather than snapping back to the manifest default.
    #[test]
    fn changing_the_guide_colour_keeps_the_session_toggle() {
        let mut settings = SettingsStore::default();
        settings.set_enabled("paint-snap", Some(true)).unwrap();
        let mut paint = PaintAddons::default();
        paint.sync_snap(&settings).enabled = false; // the user switched snapping off in the popover
        settings
            .set_setting("paint-snap", "guide-color", serde_json::json!("#00ff00"))
            .unwrap();
        let state = paint.sync_snap(&settings);
        assert!(
            !state.enabled,
            "session toggle must survive a guide-colour change"
        );
        assert_eq!(state.guide_color, Color32::from_rgb(0, 255, 0));
    }

    /// `TOOL_INFO` in `addons/default-costume-editor-color/userscript.js:56-100`.
    #[test]
    fn tool_color_table_matches_the_reference_flags() {
        // Vector tools.
        assert_eq!(
            tool_color_defaults("BRUSH"),
            ToolColorDefaults {
                resets_fill: true,
                resets_stroke: false,
                requires_non_zero_stroke_width: false,
                supports_gradient: false,
            }
        );
        assert_eq!(
            tool_color_defaults("LINE"),
            ToolColorDefaults {
                resets_fill: false,
                resets_stroke: true,
                requires_non_zero_stroke_width: true,
                supports_gradient: true,
            }
        );
        assert_eq!(
            tool_color_defaults("RECT"),
            ToolColorDefaults {
                resets_fill: true,
                resets_stroke: true,
                requires_non_zero_stroke_width: false,
                supports_gradient: true,
            }
        );
        assert_eq!(
            tool_color_defaults("TEXT"),
            ToolColorDefaults {
                resets_fill: true,
                resets_stroke: true,
                requires_non_zero_stroke_width: false,
                supports_gradient: false,
            }
        );
        // Erasers reset nothing.
        assert_eq!(tool_color_defaults("ERASER"), ToolColorDefaults::default());
        assert_eq!(
            tool_color_defaults("BIT_ERASER"),
            ToolColorDefaults::default()
        );
        // Raster line/brush have no stroke at all.
        assert!(tool_color_defaults("BIT_LINE").resets_fill);
        assert!(!tool_color_defaults("BIT_LINE").resets_stroke);
        assert!(tool_color_defaults("BIT_LINE").requires_non_zero_stroke_width);
        // Select/reshape only preserve gradients.
        for mode in ["SELECT", "RESHAPE", "BIT_SELECT"] {
            let tool = tool_color_defaults(mode);
            assert!(!tool.resets_fill && !tool.resets_stroke && tool.supports_gradient);
        }
    }

    /// `applyStrokeWidth` (`addons/default-costume-editor-color/userscript.js:143-147`).
    #[test]
    fn stroke_width_rule_matches_the_reference() {
        assert_eq!(stroke_width_for(0.0, true), 1.0);
        assert_eq!(stroke_width_for(0.0, false), 0.0);
        assert_eq!(stroke_width_for(4.0, true), 4.0);
        assert_eq!(stroke_width_for(150.0, false), 100.0); // manifest max 100
    }

    /// `isValidColorToPersist` (`addons/default-costume-editor-color/userscript.js:220-222`).
    #[test]
    fn persistence_rejects_missing_and_mixed_colours() {
        assert!(is_valid_color_to_persist(Some(Color32::BLACK), false));
        assert!(!is_valid_color_to_persist(None, false));
        assert!(!is_valid_color_to_persist(Some(Color32::BLACK), true));
    }
}
