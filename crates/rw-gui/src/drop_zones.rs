//! Per-frame OS file drop zone registry and animated 250ms highlight overlay for the `drag-drop` addon.

use egui::{Color32, Context, Id, Pos2, Rect};

/// `addons/addons/drag-drop/userscript.js:22-35` (`duration: 250`).
const DROP_HIGHLIGHT_ANIM_SECS: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropZone {
    SpriteList,
    StageSelector,
    CostumesList,
    SoundsList,
    EditorRoot,
}

#[derive(Clone, Default)]
pub struct DropZones {
    pub sprite_selector: Option<Rect>,
    pub stage_selector: Option<Rect>,
    pub costumes_list: Option<Rect>,
    pub sounds_list: Option<Rect>,
    pub editor_root: Option<Rect>,
}

fn registry_id() -> Id {
    Id::unique("rw_file_drop_zones")
}

impl DropZones {
    pub fn clear(ctx: &Context) {
        ctx.data_mut(|d| d.insert_temp(registry_id(), Self::default()));
    }

    pub fn update(ctx: &Context, f: impl FnOnce(&mut Self)) {
        ctx.data_mut(|d| {
            let mut zones = d.get_temp::<Self>(registry_id()).unwrap_or_default();
            f(&mut zones);
            d.insert_temp(registry_id(), zones);
        });
    }

    pub fn get(ctx: &Context) -> Self {
        ctx.data(|d| d.get_temp::<Self>(registry_id()))
            .unwrap_or_default()
    }

    /// Hit-test specific drop zones in priority order, falling back to `EditorRoot`.
    pub fn hit(&self, pos: Pos2) -> Option<(DropZone, Rect)> {
        if let Some(r) = self.sprite_selector
            && r.contains(pos)
        {
            return Some((DropZone::SpriteList, r));
        }
        if let Some(r) = self.stage_selector
            && r.contains(pos)
        {
            return Some((DropZone::StageSelector, r));
        }
        if let Some(r) = self.costumes_list
            && r.contains(pos)
        {
            return Some((DropZone::CostumesList, r));
        }
        if let Some(r) = self.sounds_list
            && r.contains(pos)
        {
            return Some((DropZone::SoundsList, r));
        }
        self.editor_root
            .filter(|r| r.contains(pos))
            .map(|r| (DropZone::EditorRoot, r))
    }

    /// Returns true when the `drag-drop` addon is enabled and OS files are being dragged over `rect`.
    pub fn file_drag_hovering(ctx: &Context, rect: Rect) -> bool {
        let enabled = rw_addons::Addons::settings_for(ctx)
            .is_some_and(|settings| settings.enabled("drag-drop"));
        if !enabled {
            return false;
        }
        ctx.input(|input| {
            !input.raw.hovered_files.is_empty()
                && input
                    .pointer
                    .latest_pos()
                    .is_some_and(|pos| rect.contains(pos))
        })
    }

    /// 250ms animated highlight factor for a specific drop zone.
    ///
    /// The `drag-drop` addon animates the element it is hovering with
    /// `element.animate([{}, {backgroundColor: "hsla(0, 100%, 77%, 1)"}], {duration: 250,
    /// fill: "forwards", easing: "ease"})` (`addons/addons/drag-drop/userscript.js:16-41`), so this
    /// is one of the few transitions TurboWarp really has. The duration and `ease` come from that
    /// call; reversing the animation (dragleave) plays the same curve backwards
    /// (`animation.playbackRate = direction` at line 41).
    fn zone_highlight_factor(ctx: &Context, zone: DropZone, hovered: bool) -> f32 {
        let key = match zone {
            DropZone::SpriteList => "sprite",
            DropZone::StageSelector => "stage",
            DropZone::CostumesList => "costumes",
            DropZone::SoundsList => "sounds",
            DropZone::EditorRoot => "root",
        };
        let linear = ctx.animate_value_with_time(
            Id::unique(("rw_drop_anim", key)),
            if hovered { 1.0 } else { 0.0 },
            DROP_HIGHLIGHT_ANIM_SECS,
        );
        rw_theme::css_ease(linear)
    }

    /// Blend the drop target's background before painting its children.
    pub fn background(ctx: &Context, zone: DropZone, hovered: bool, base: Color32) -> Color32 {
        let progress = Self::zone_highlight_factor(ctx, zone, hovered);
        // drag-drop/userscript.js:22-35 sets hsla(0, 100%, 77%, 1) in every theme.
        base.lerp_to_gamma(Color32::from_rgb(255, 138, 138), progress)
    }
}
