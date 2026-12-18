use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use egui::{Color32, Context, Rect, pos2, vec2};
use roxmltree::{Document, Node};
use rw_bridge::Runtime;
use rw_core::{AppState, Target};

use crate::{
    definitions::{
        Arg, Definitions, Palette, block_msg_or, darken, definition, message, parse_color,
    },
    geometry::{CAT_HAT_HEIGHT, HAT_HEIGHT},
    layout::{Layout, is_menu, text_width},
    model::{Field, Id, ProcPart, Variable, Workspace, escape, is_valid_xml_char, parse_proccode},
};

pub(crate) const CATEGORY_WIDTH: f32 = 60.0; // scratch-blocks/core/css.js:1300 (.scratchCategoryMenu width)
pub(crate) const CATEGORY_ITEM_PADDING_Y: f32 = 6.0; // scratch-blocks/core/css.js:1331 (.scratchCategoryMenuItem padding: 0.375rem 0px)
pub(crate) const CATEGORY_BUBBLE_SIZE: f32 = 20.0; // scratch-blocks/core/css.js:1345-1347, scratch-gui/src/components/gui/gui.css:16-18 (1.25rem border box)
pub(crate) const CATEGORY_BUBBLE_MARGIN_BOTTOM: f32 = 2.0; // scratch-blocks/core/css.js:1349 (.scratchCategoryItemBubble margin: 0 auto 0.125rem)
pub(crate) const CATEGORY_LABEL_FONT_SIZE: f32 = 10.4; // scratch-gui/src/components/blocks/blocks.css:93 (.scratchCategoryMenuItemLabel font-size: 0.65rem)
pub(crate) const CATEGORY_LABEL_TOP_OFFSET: f32 =
    CATEGORY_ITEM_PADDING_Y + CATEGORY_BUBBLE_SIZE + CATEGORY_BUBBLE_MARGIN_BOTTOM; // 6 + 20 + 2 = 28px
pub(crate) const FLYOUT_SCROLLBAR_PADDING: f32 = 2.0; // scratch-blocks/core/flyout_base.js:206
pub(crate) const FLYOUT_WIDTH: f32 = 250.0; // scratch-blocks/core/flyout_vertical.js:82 (DEFAULT_WIDTH)
pub(crate) const START_SCALE: f32 = 0.675; // scratch-gui/src/lib/layout-constants.js:39 (BLOCKS_DEFAULT_SCALE)
pub(crate) const MARGIN: f32 = 12.0; // scratch-blocks/core/flyout_base.js:183 (MARGIN)
const FLYOUT_BUTTON_HEIGHT: f32 = 40.0; // scratch-blocks/core/flyout_button.js:82
const FLYOUT_BUTTON_MARGIN: f32 = 40.0; // scratch-blocks/core/flyout_button.js:70
/// Gap after every variable/list flyout block: `Blockly.DataCategory.addBlock` stamps
/// `gap="10"` on each generated block (scratch-blocks/core/data_category.js:433), overriding the
/// flyout default `GAP_Y = MARGIN` (scratch-blocks/core/flyout_base.js:199, 526).
pub(crate) const DATA_CATEGORY_BLOCK_GAP: f32 = 10.0; // scratch-blocks/core/data_category.js:433

/// `Blockly.VerticalFlyout.CHECKBOX_SIZE + CHECKBOX_MARGIN` — the span a monitored reporter's
/// checkbox takes out of the flyout row (`scratch-blocks/core/flyout_vertical.js:94-96,123-133`:
/// 25 + 12), used as `CHECKBOX_SPACE_X` in `layout_` (`:522-527`).
pub(crate) const CHECKBOX_SPACE_X: f32 = 37.0;

/// Horizontal origin of a flyout block's top-left corner, in flyout **workspace units**.
///
/// `Blockly.VerticalFlyout.layout_` places every block with
/// `moveX = this.RTL ? (flyoutWidth - MARGIN) - oldX : MARGIN` and then `block.moveBy(moveX, …)`
/// (`scratch-blocks/core/flyout_vertical.js:515-535`), where `flyoutWidth` is
/// `this.getWidth() / this.workspace_.scale` (`:498`). With a checkbox it additionally shifts by
/// `CHECKBOX_SPACE_X` on the side away from the flyout edge (`:522-527`). Because `moveBy` sets the
/// block's *top-left* translation, the RTL branch anchors the block's **right** edge at
/// `flyoutWidth - MARGIN`, which mirrors the LTR **left** edge at `MARGIN` exactly — the flyout's
/// `SCROLLBAR_PADDING` is a top/bottom inset and never enters the horizontal placement
/// (`core/flyout_base.js:205-206`, `core/flyout_vertical.js:248-252`).
pub(crate) fn flyout_block_x(flyout_world_w: f32, width: f32, monitored: bool, rtl: bool) -> f32 {
    let checkbox = if monitored { CHECKBOX_SPACE_X } else { 0.0 };
    if rtl {
        flyout_world_w - MARGIN - checkbox - width
    } else {
        MARGIN + checkbox
    }
}

pub(crate) fn flyout_label_anchor(edge: Rect, width: f32, rtl: bool) -> egui::Pos2 {
    // The label box is measured before the SVG transform and the text is
    // anchored at width / 2 (scratch-blocks/core/flyout_button.js:206-222).
    // Its starting edge is mirrored for RTL (core/flyout_vertical.js:543-546).
    if rtl {
        edge.right_center() - vec2(width * 0.5, 0.0)
    } else {
        edge.left_center() + vec2(width * 0.5, 0.0)
    }
}

#[derive(Clone)]
pub(crate) enum FlyoutAction {
    Variable(String),
    Procedure,
    Extension { key: String, data: String },
    OpenUrl(String),
}

enum Entry {
    Block(Id, Option<f32>),
    Label(String, Option<f32>),
    Button(String, FlyoutAction, Option<f32>),
}

pub(crate) struct Category {
    pub id: String,
    pub name: String,
    pub color: [Color32; 2],
    pub icon_uri: Option<String>,
    #[allow(dead_code)]
    pub show_status_button: bool,
    pub y: f32,
    entries: Vec<Entry>,
    heading_gap: f32,
    /// Ordered `(kind, label, gap)` snapshot captured before `entries` is consumed, for tests.
    #[cfg(test)]
    test_order: Vec<(&'static str, Option<String>, Option<f32>)>,
}

pub(crate) struct Label {
    pub text: String,
    pub rect: Rect,
    pub action: Option<FlyoutAction>,
    #[allow(dead_code)]
    pub status_extension_id: Option<String>,
}

pub(crate) struct Checkbox {
    pub id: Id,
    pub displayed_id: Id,
    pub source: Id,
    pub rect: Rect,
}

#[derive(Default)]
pub(crate) struct Flyout {
    pub workspace: Workspace,
    pub layout: Layout,
    pub palette: Option<Palette>,
    pub categories: Vec<Category>,
    pub labels: Vec<Label>,
    pub checkboxes: Vec<Checkbox>,
    content_height: f32,
    content_width: f32,
}

impl Category {
    /// The ordered `(kind, label, gap)` snapshot of a category's entries, for tests that check the
    /// data-category-tweaks-v2 reordering after the flyout layout consumed the live entries.
    #[cfg(test)]
    pub(crate) fn test_order(&self) -> &[(&'static str, Option<String>, Option<f32>)] {
        &self.test_order
    }
}

impl Entry {
    #[cfg(test)]
    pub(crate) fn test_gap(&self) -> Option<f32> {
        match self {
            Self::Block(_, gap) | Self::Label(_, gap) | Self::Button(_, _, gap) => *gap,
        }
    }

    #[cfg(test)]
    pub(crate) fn test_kind(&self) -> &'static str {
        match self {
            Self::Block(_, _) => "block",
            Self::Label(text, _) => {
                // Distinguish the scope headers from ordinary labels.
                if text.ends_with(':') {
                    "header"
                } else {
                    "label"
                }
            }
            Self::Button(_, _, _) => "button",
        }
    }

    #[cfg(test)]
    pub(crate) fn test_label(&self) -> Option<&str> {
        match self {
            Self::Label(text, _) | Self::Button(text, _, _) => Some(text),
            Self::Block(_, _) => None,
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Defaults {
    target: String,
    stage: bool,
    initial: bool,
    procedure_returns: bool,
    costume: String,
    backdrop: String,
    sound: String,
    xml_override: Option<String>,
}

impl Defaults {
    pub fn new(state: &AppState) -> Self {
        let target = state.editing();
        let last_costume = |target: Option<&Target>| {
            target
                .and_then(|t| t.costumes.last())
                .map(|c| c.name.clone())
                .unwrap_or_default()
        };
        Self {
            target: target.map(|t| t.id.clone()).unwrap_or_default(),
            stage: target.is_some_and(|t| t.is_stage),
            initial: target.is_none(),
            procedure_returns: state.procedure_returns_enabled,
            costume: last_costume(target),
            backdrop: last_costume(state.targets.iter().find(|t| t.is_stage)),
            sound: target
                .and_then(|t| t.sounds.last())
                .map(|s| s.name.clone())
                .unwrap_or_default(),
            xml_override: None,
        }
    }

    pub(crate) fn set_xml_override(&mut self, xml: Option<String>) {
        self.xml_override = xml;
    }

    fn xml(&self) -> String {
        if let Some(xml) = &self.xml_override {
            return xml.clone();
        }
        let template = if self.initial && cfg!(target_arch = "wasm32") {
            include_str!("../data/toolbox-initial.xml")
        } else if self.stage {
            include_str!("../data/toolbox-stage.xml")
        } else {
            include_str!("../data/toolbox-sprite.xml")
        };
        substitute_tokens(
            template,
            &[
                ("@TARGET@", &self.target),
                ("@COSTUME@", &self.costume),
                ("@BACKDROP@", &self.backdrop),
                ("@SOUND@", &self.sound),
            ],
        )
    }
}

/// Fill the `@TARGET@`/`@COSTUME@`/`@BACKDROP@`/`@SOUND@` placeholders of a toolbox template in
/// one pass, escaping each value.
///
/// A single pass matters: `str::replace` chain would rescan the text it just inserted, so a
/// costume named `@SOUND@` (or a target id containing `@COSTUME@`) would be replaced by the next
/// substitution instead of staying literal. Scratch interpolates the names into the toolbox
/// template once (`scratch-gui/src/lib/make-toolbox-xml.js:780-782` escapes them, then the
/// template literals interpolate), so an interpolated name is never re-read as a placeholder.
fn substitute_tokens(template: &str, tokens: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len() + 64);
    let mut rest = template;
    while let Some(start) = rest.find('@') {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        match tokens.iter().find(|(token, _)| after.starts_with(*token)) {
            Some((token, value)) => {
                escape(&mut out, value);
                rest = &after[token.len()..];
            }
            None => {
                out.push('@');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[doc(hidden)]
pub fn flyout_defaults_xml(state: &AppState) -> String {
    Defaults::new(state).xml()
}

pub(super) fn flyout_view_height(height: f32) -> f32 {
    (height - 2.0 * FLYOUT_SCROLLBAR_PADDING).max(0.0)
}

/// The sliding flyout and scrollbar are underneath the toolbox
/// (reference/scratch-gui/src/addons/addons/hide-flyout/style.css:7–30, 102–110).
pub(super) fn flyout_slide_clip(open: Rect, rtl: bool) -> Rect {
    let mut clip = Rect::EVERYTHING;
    if rtl {
        clip.max.x = open.right();
    } else {
        clip.min.x = open.left();
    }
    clip
}

#[cfg(test)]
#[test]
fn sliding_flyout_is_masked_at_the_toolbox_edge_in_both_directions() {
    let open = Rect::from_min_max(egui::pos2(60.0, 0.0), egui::pos2(310.0, 400.0));
    for rtl in [false, true] {
        let direction = if rtl { 1.0 } else { -1.0 };
        let clip = flyout_slide_clip(open, rtl);
        assert_eq!(open.intersect(clip), open);
        let sliding = open.translate(vec2(direction * 120.0, 0.0)).intersect(clip);
        assert!(open.contains_rect(sliding));
        assert_eq!(sliding.width(), 130.0);
        assert!(
            !open
                .translate(vec2(direction * 260.0, 0.0))
                .intersect(clip)
                .is_positive()
        );
    }
}

pub(super) fn flyout_clip(rect: Rect) -> Rect {
    // scratch-blocks/core/flyout_vertical.js:162-174,248-252,303-304.
    Rect::from_min_size(
        rect.min,
        vec2(
            (rect.width() - FLYOUT_SCROLLBAR_PADDING).max(0.0),
            flyout_view_height(rect.height()),
        ),
    )
}

impl Flyout {
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        ctx: &Context,
        defaults: &Defaults,
        extensions_xml: &str,
        project: &Workspace,
        definitions: &Definitions,
        palette: Palette,
        state: &AppState,
        field_overrides: &BTreeMap<(Id, String), Field>,
    ) -> Self {
        let mut result = Self {
            palette: Some(palette),
            ..Self::default()
        };
        let xml = defaults.xml();
        let safe_ext: String = extensions_xml
            .chars()
            .filter(|&c| is_valid_xml_char(c))
            .collect();
        let Ok(builtins) = Document::parse(&xml) else {
            return result;
        };
        // Parse each extension's `<category>...</category>` independently (and sanitize bare `&`)
        // so one malformed `BlockType.XML` extension can never wipe all other extension categories.
        let ext_chunks = prepare_extension_category_chunks(&safe_ext);
        let ext_docs: Vec<Document<'_>> = ext_chunks
            .iter()
            .filter_map(|chunk| Document::parse(chunk).ok())
            .collect();
        let extended: Vec<Node<'_, '_>> = ext_docs
            .iter()
            .filter_map(|doc| {
                let root = doc.root_element();
                if root.has_tag_name("category") {
                    Some(root)
                } else {
                    root.children().find(|n| n.has_tag_name("category"))
                }
            })
            .collect();
        let separate_lists = separate_list_category(ctx);
        let data_tweaks = data_category_tweaks(ctx);
        let mut used = Vec::new();
        for node in builtins
            .root_element()
            .children()
            .filter(|n| n.has_tag_name("category"))
        {
            let id = node.attribute("id").unwrap_or_default();
            let extension_id = match id {
                "myBlocks" => "procedures",
                "events" => "event",
                "variables" => "data",
                other => other,
            };
            if let Some(ext) = extended
                .iter()
                .find(|n| n.attribute("id") == Some(extension_id))
            {
                result.add_category(
                    *ext,
                    palette,
                    project,
                    true,
                    defaults.procedure_returns,
                    data_tweaks,
                );
                used.push(extension_id);
            } else {
                result.add_category(
                    node,
                    palette,
                    project,
                    false,
                    defaults.procedure_returns,
                    data_tweaks,
                );
            }
        }
        if let Some(turbo) = extended.iter().find(|n| n.attribute("id") == Some("tw")) {
            result.add_category(
                *turbo,
                palette,
                project,
                true,
                defaults.procedure_returns,
                data_tweaks,
            );
            used.push("tw");
        }
        for ext in extended
            .iter()
            .filter(|node| !used.contains(&node.attribute("id").unwrap_or_default()))
        {
            result.add_category(
                *ext,
                palette,
                project,
                true,
                defaults.procedure_returns,
                data_tweaks,
            );
        }
        // data-category-tweaks-v2/userscript.js:154-172 replaces the data
        // category with Variables then Lists when `separateListCategory` is on.
        if separate_lists {
            result.split_list_category(palette);
        }
        if let Some(target) = state.editing().filter(|t| !t.is_stage) {
            result.set_motion_xy(target.x.round() as i32, target.y.round() as i32);
        }
        initialize_fields(&mut result.workspace, project, definitions, state);
        for ((id, name), field) in field_overrides {
            if let Some(block) = result.workspace.blocks.get_mut(id) {
                block.fields.insert(name.clone(), field.clone());
            }
        }
        let choices =
            |block: &crate::model::Block, arg: &Arg| menu_options(project, state, block, arg);
        // The flyout always renders at `BLOCKS_DEFAULT_SCALE` (`scratch-gui/src/lib/layout-constants.js:39`,
        // `Editor::flyout_view`), so its arcs bake for that scale and DPR instead of the workspace's.
        let mut layout = Layout::build_with_flatten(
            ctx,
            &result.workspace,
            definitions,
            palette,
            Some(rw_addons::theme::StackAppearance::Flyout),
            choices,
            None,
            crate::geometry::Flatten::new(START_SCALE, ctx.pixels_per_point()),
        );
        let rtl = rw_i18n::is_rtl();
        // Flyout content width in workspace units (scratch-blocks/core/flyout_vertical.js:497:
        // `this.getWidth() / this.workspace_.scale`); the scrollbar lives outside this box.
        let flyout_world_w = FLYOUT_WIDTH / START_SCALE;
        let mut sizes: BTreeMap<_, _> = layout
            .scripts
            .iter()
            .enumerate()
            .map(|(i, s)| (s.root.clone(), i))
            .collect();
        let mut y = MARGIN;
        for cat in &mut result.categories {
            cat.y = y;
            let label_x = if rtl { flyout_world_w - MARGIN } else { MARGIN };
            result.labels.push(Label {
                text: cat.name.clone(),
                rect: Rect::from_min_size(pos2(label_x, y), vec2(0.0, FLYOUT_BUTTON_HEIGHT)),
                action: None,
                status_extension_id: cat.show_status_button.then(|| cat.id.clone()),
            });
            y += FLYOUT_BUTTON_HEIGHT + cat.heading_gap;
            #[cfg(test)]
            {
                cat.test_order = cat
                    .entries
                    .iter()
                    .map(|entry| {
                        (
                            entry.test_kind(),
                            entry.test_label().map(str::to_owned),
                            entry.test_gap(),
                        )
                    })
                    .collect();
            }
            for entry in std::mem::take(&mut cat.entries) {
                match entry {
                    Entry::Block(id, gap) => {
                        let Some(script_idx) = sizes.remove(&id) else {
                            continue;
                        };
                        let (y_pos, at) = {
                            let script = &layout.scripts[script_idx];
                            let first = &script.blocks[0].measure;
                            // `flyout_vertical.js:532-539` offsets and advances by
                            // `START_HAT_HEIGHT` for every `startHat_` block. The cat-blocks addon
                            // raises that constant to 31 (`cat-blocks/userscript.js:13`) so the
                            // ears get their own room; the gap between hats and the space below
                            // the category label both grow (bug #1208).
                            let hat_height = if first.outline.cat_ears.is_some() {
                                CAT_HAT_HEIGHT
                            } else {
                                HAT_HEIGHT
                            };
                            let y_pos = y
                                + if first.outline.shape == crate::definitions::Shape::Hat
                                    || first.outline.define_hat
                                {
                                    hat_height
                                } else {
                                    0.0
                                };
                            let monitor = monitor_id(&result.workspace, &id, definitions);
                            if let Some(monitor) = &monitor
                                && let Some(block) = result.workspace.blocks.get(&id)
                            {
                                let cb_x = if rtl {
                                    flyout_world_w - MARGIN - 12.5
                                } else {
                                    MARGIN + 12.5
                                };
                                result.checkboxes.push(Checkbox {
                                    id: monitor.clone(),
                                    displayed_id: monitored_value_id(monitor, block),
                                    source: id.clone(),
                                    rect: Rect::from_center_size(
                                        // Uses the pre-hat cursor Y, as `createCheckbox_` runs
                                        // before `moveBy` adds START_HAT_HEIGHT
                                        // (scratch-blocks/core/flyout_vertical.js:608-610:
                                        // `cursorY + blockHW.height / 2 - CHECKBOX_SIZE / 2`).
                                        pos2(cb_x, y + first.stack_height / 2.0),
                                        vec2(25.0, 25.0),
                                    ),
                                });
                            }
                            let x_pos = flyout_block_x(
                                flyout_world_w,
                                first.stack_width,
                                monitor.is_some(),
                                rtl,
                            );
                            (y_pos, pos2(x_pos, y_pos))
                        };
                        if let Some(block) = result.workspace.blocks.get_mut(&id) {
                            block.at = at;
                        }
                        let delta = at - layout.scripts[script_idx].blocks[0].at;
                        layout.translate_script(script_idx, delta);
                        y = y_pos
                            + first_height(&layout.scripts[script_idx])
                            + gap.unwrap_or(MARGIN);
                    }
                    Entry::Label(text, gap) => {
                        let lx = if rtl { flyout_world_w - MARGIN } else { MARGIN };
                        result.labels.push(Label {
                            text,
                            rect: Rect::from_min_size(pos2(lx, y), vec2(0.0, FLYOUT_BUTTON_HEIGHT)),
                            action: None,
                            status_extension_id: None,
                        });
                        y += FLYOUT_BUTTON_HEIGHT + gap.unwrap_or(MARGIN);
                    }
                    Entry::Button(text, action, gap) => {
                        let width = text_width(ctx, &text, crate::geometry::FIELD_TEXT_FONT_SIZE)
                            + 2.0 * FLYOUT_BUTTON_MARGIN;
                        let bx = if rtl {
                            (flyout_world_w - MARGIN - width).max(MARGIN)
                        } else {
                            MARGIN
                        };
                        result.labels.push(Label {
                            text,
                            rect: Rect::from_min_size(
                                pos2(bx, y),
                                vec2(width, FLYOUT_BUTTON_HEIGHT),
                            ),
                            action: Some(action),
                            status_extension_id: None,
                        });
                        y += FLYOUT_BUTTON_HEIGHT + gap.unwrap_or(MARGIN);
                    }
                }
            }
        }
        layout.rebuild_spatial_index();
        // scratch-blocks/core/flyout_vertical.js:185-220 measures blocks and buttons,
        // excluding the trailing layout gap.
        let mut top = f32::INFINITY;
        let mut bottom = f32::NEG_INFINITY;
        let mut right = 0.0_f32;
        // getBoundingRectangle starts at the root's origin even for a hat and ends at
        // origin + getHeightWidth().height (scratch-blocks/core/block_svg.js:533-546,
        // core/block_render_svg_vertical.js:613-624). Script bounds also include ink and inputs.
        for script in &layout.scripts {
            let root = &script.blocks[0];
            top = top.min(root.at.y);
            bottom = bottom.max(root.at.y + root.measure.stack_height);
            right = right.max(script.bounds.right());
        }
        if layout.scripts.is_empty() {
            top = 0.0;
            bottom = 0.0;
        }
        for label in &result.labels {
            top = top.min(label.rect.top());
            bottom = bottom.max(label.rect.bottom());
            right = right.max(label.rect.right());
        }
        for checkbox in &result.checkboxes {
            right = right.max(checkbox.rect.right());
        }
        result.content_height = (bottom - top) * START_SCALE;
        result.content_width = right * START_SCALE;
        result.layout = layout;
        result
    }

    pub(crate) fn set_motion_xy(&mut self, x: i32, y: i32) -> bool {
        let xs = x.to_string();
        let ys = y.to_string();
        let mut changed = false;
        for (id, val) in [
            ("movex", &xs),
            ("movey", &ys),
            ("glidex", &xs),
            ("glidey", &ys),
            ("setx", &xs),
            ("sety", &ys),
        ] {
            if let Some(block) = self.workspace.blocks.get_mut(id)
                && let Some(field) = block.fields.get_mut("NUM")
                && field.text != *val
            {
                field.text.clone_from(val);
                changed = true;
            }
        }
        changed
    }

    fn add_category(
        &mut self,
        node: Node<'_, '_>,
        palette: Palette,
        project: &Workspace,
        extension: bool,
        procedure_returns: bool,
        data_tweaks: DataTweaks,
    ) {
        let id = node.attribute("id").unwrap_or_default().to_owned();
        let name = addon_category_name(
            &id,
            branded_category_name(
                &id,
                message(node.attribute("name").unwrap_or(&id)).into_owned(),
            ),
        );
        let icon_uri = node
            .attribute("iconURI")
            .or_else(|| node.attribute("iconuri"))
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let colors = palette.category(&id);
        let mut entries = Vec::new();
        // `make-toolbox-xml.js:750-757,807-810` prepends two argument reporters to the TurboWarp
        // category by inserting them *before the first `<block`* of the generated category XML:
        //
        // ```js
        // if (turbowarpXML && !turbowarpXML.includes(extraTurboWarpBlocks)) {
        //     turbowarpXML = turbowarpXML.replace('<block', `${extraTurboWarpBlocks}<block`);
        // }
        // ```
        //
        // scratch-vm emits the `docsURI` button before the extension's own blocks
        // (`runtime.js:1155-1168` pushes it into `categoryInfo.blocks` first), so the button stays
        // above them and the reporters land between the button and the first real block.
        //
        // These two reporters are looked up by name inside scratch-vm
        // (`scratch3_procedures.js:120-127`, `compiler/irgen.js:246`): the `VALUE` field must stay
        // exactly "is compiled?" / "is TurboWarp?" or the blocks stop reporting true. The second
        // one is an identity check that genuinely answers "am I running on a
        // TurboWarp-compatible runtime?", so the upstream label is also correct here.
        let mut pending_tw_extras = id == "tw" && !tw_extras_present(node);
        let mut heading_gap = MARGIN;
        match node.attribute("custom") {
            Some("VARIABLE") => {
                add_variables(&mut self.workspace, &mut entries, project, data_tweaks)
            }
            Some("PROCEDURE") => {
                let returns_active = procedure_returns
                    || project.blocks.values().any(|block| {
                        block.opcode == "procedures_return"
                            || (block.opcode == "procedures_call"
                                && block
                                    .mutation
                                    .as_ref()
                                    .and_then(|m| m.attr("return"))
                                    .is_some())
                    });
                if returns_active {
                    entries.push(Entry::Button(
                        block_msg_or("PROCEDURES_DOCS", "How to use return").into_owned(),
                        FlyoutAction::OpenUrl("https://docs.turbowarp.org/return".into()),
                        None,
                    ));
                    add_block(
                        &mut self.workspace,
                        &mut entries,
                        "procedures_return",
                        "",
                        Field::default(),
                        &[("VALUE", "text", "")],
                    );
                }
                add_procedures(&mut self.workspace, &mut entries, project);
            }
            _ => {
                for child in node.children().filter(Node::is_element) {
                    match child.tag_name().name() {
                        "block" | "shadow" => {
                            if pending_tw_extras && child.has_tag_name("block") {
                                pending_tw_extras = false;
                                add_tw_extras(&mut self.workspace, &mut entries);
                            }
                            self.workspace.add_root(child);
                            if let Some(id) = self.workspace.roots.last().cloned() {
                                if !extension {
                                    localize_toolbox_text_fields(&mut self.workspace, &id);
                                }
                                self.workspace.restore_call_shadows();
                                let gap = child.attribute("gap").and_then(|s| s.parse().ok());
                                entries.push(Entry::Block(id, gap));
                            }
                        }
                        "label" => entries.push(Entry::Label(
                            message(child.attribute("text").unwrap_or_default()).into_owned(),
                            None,
                        )),
                        "button" => {
                            let key = child
                                .attribute("callbackKey")
                                .or_else(|| child.attribute("callbackkey"))
                                .unwrap_or_default()
                                .to_owned();
                            let data = child
                                .attribute("callbackData")
                                .or_else(|| child.attribute("callbackdata"))
                                .unwrap_or_default()
                                .to_owned();
                            let action = match key.as_str() {
                                "MAKE_A_VARIABLE" => FlyoutAction::Variable(String::new()),
                                "MAKE_A_LIST" => FlyoutAction::Variable("list".into()),
                                "MAKE_A_PROCEDURE" => FlyoutAction::Procedure,
                                "OPEN_EXTENSION_DOCS" => FlyoutAction::OpenUrl(data),
                                "OPEN_RETURN_DOCS" => FlyoutAction::OpenUrl(
                                    "https://docs.turbowarp.org/return".into(),
                                ),
                                _ => FlyoutAction::Extension { key, data },
                            };
                            entries.push(Entry::Button(
                                message(child.attribute("text").unwrap_or_default()).into_owned(),
                                action,
                                None,
                            ));
                        }
                        "sep" => {
                            if let Some(gap) = child
                                .attribute("gap")
                                .and_then(|gap| gap.parse::<i32>().ok())
                            {
                                // The toolbox emits the heading before its entries
                                // (core/toolbox.js:202-215), so a leading separator overwrites
                                // the heading's gap (core/flyout_base.js:527-537).
                                if let Some(
                                    Entry::Block(_, previous)
                                    | Entry::Label(_, previous)
                                    | Entry::Button(_, _, previous),
                                ) = entries.last_mut()
                                {
                                    *previous = Some(gap as f32);
                                } else {
                                    heading_gap = gap as f32;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        let show_status_button = node
            .attribute("showStatusButton")
            .or_else(|| node.attribute("showstatusbutton"))
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        // A trailing category separator already provides room for this category's next heading.
        let color = if extension
            && let Some(colors) =
                palette.extension_category(node.attribute("colour").and_then(parse_color))
        {
            colors
        } else if extension {
            let primary = node.attribute("colour").and_then(parse_color);
            let secondary = node.attribute("secondaryColour").and_then(parse_color);
            match (primary, secondary) {
                (Some(p), Some(s)) => [p, s],
                (Some(p), None) => [p, darken(p, 0.1)],
                (None, Some(s)) => [colors[0], s],
                (None, None) => [colors[0], colors[2]],
            }
        } else {
            [colors[0], colors[2]]
        };
        self.categories.push(Category {
            id,
            name,
            color,
            icon_uri,
            show_status_button,
            y: 0.0,
            entries,
            heading_gap,
            #[cfg(test)]
            test_order: Vec::new(),
        });
    }

    /// Move the Make a List button and every list block into their own palette
    /// category. The addon slices the generated data flyout at that button
    /// (`callbackkey === "CREATE_LIST"`, userscript.js:13-20) and inserts the
    /// Lists category immediately after Variables (make-toolbox-xml.js:802-822
    /// places the replaced `data` XML between operators and myBlocks).
    fn split_list_category(&mut self, palette: Palette) {
        let Some(index) = self
            .categories
            .iter()
            .position(|category| category.id == "variables")
        else {
            return;
        };
        let Some(split) = self.categories[index].entries.iter().position(|entry| {
            matches!(
                entry,
                Entry::Button(_, FlyoutAction::Variable(kind), _) if kind == "list"
            )
        }) else {
            return;
        };
        let entries = self.categories[index].entries.split_off(split);
        // userscript.js:166-172. `secondaryColour` is the block tertiary color
        // (make-toolbox-xml.js:724). `data_lists` primary/tertiary:
        // scratch-blocks/core/colours.js:84-88 and
        // scratch-gui/src/lib/themes/blocks/three.js:58-61.
        let colors = palette.category("lists");
        // userscript.js:167 `safeMsg("list-category")`; addons-l10n/en.json:34 "Lists".
        let name =
            rw_i18n::addon_msg_or("data-category-tweaks-v2/list-category", "Lists").to_owned();
        self.categories.insert(
            index + 1,
            Category {
                id: "lists".into(),
                name,
                color: [colors[0], colors[2]],
                icon_uri: None,
                show_status_button: false,
                y: 0.0,
                entries,
                heading_gap: MARGIN,
                #[cfg(test)]
                test_order: Vec::new(),
            },
        );
    }
}

/// userscript.js:154-155: the addon is on and `separateListCategory` is true
/// (manifest default `true`, `_manifest_entry.js:24`).
fn separate_list_category(ctx: &Context) -> bool {
    rw_addons::Addons::settings_for(ctx).is_some_and(|settings| {
        settings.enabled("data-category-tweaks-v2")
            && settings.bool_setting("data-category-tweaks-v2", "separateListCategory")
    })
}

/// `data-category-tweaks-v2/userscript.js:113-132` runs `moveReportersDown` before
/// `separateLocalVariables`, each gated on its own setting and the addon being enabled.
fn data_category_tweaks(ctx: &Context) -> DataTweaks {
    let Some(settings) = rw_addons::Addons::settings_for(ctx) else {
        return DataTweaks::default();
    };
    if !settings.enabled("data-category-tweaks-v2") {
        return DataTweaks::default();
    }
    DataTweaks {
        move_reporters_down: settings.bool_setting("data-category-tweaks-v2", "moveReportersDown"),
        separate_local_variables: settings
            .bool_setting("data-category-tweaks-v2", "separateLocalVariables"),
    }
}

fn localize_toolbox_text_fields(workspace: &mut Workspace, root: &str) {
    let mut stack = vec![root.to_owned()];
    let mut visited = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !visited.insert(id.clone()) {
            continue;
        }
        let Some(block) = workspace.blocks.get_mut(&id) else {
            continue;
        };
        if block.opcode == "text"
            && let Some(field) = block.fields.get_mut("TEXT")
            && field.text.contains("%{BKY_")
        {
            field.text = message(&field.text).into_owned();
        }
        for input in block.inputs.values() {
            if let Some(child) = &input.active {
                stack.push(child.clone());
            }
            if let Some(shadow) = &input.shadow {
                stack.push(shadow.clone());
            }
        }
        if let Some(next) = &block.next {
            stack.push(next.clone());
        }
    }
}

fn add_block_with_gap(
    workspace: &mut Workspace,
    entries: &mut Vec<Entry>,
    opcode: &str,
    name: &str,
    field: Field,
    inputs: &[(&str, &str, &str)],
    gap: Option<f32>,
) {
    use crate::model::{Block, Input};
    let id = format!("@dynamic-{}", workspace.roots.len());
    let mut block = Block {
        opcode: opcode.into(),
        ..Block::default()
    };
    if !name.is_empty() {
        block.fields.insert(name.into(), field);
    }
    for (i, &(name, opcode, value)) in inputs.iter().enumerate() {
        let child_id = format!("{id}-shadow-{i}");
        let mut child = Block {
            opcode: opcode.into(),
            shadow: true,
            ..Block::default()
        };
        child.fields.insert(
            if opcode == "text" { "TEXT" } else { "NUM" }.into(),
            Field {
                text: value.into(),
                ..Field::default()
            },
        );
        workspace.blocks.insert(child_id.clone(), child);
        block.inputs.insert(
            name.into(),
            Input {
                shadow: Some(child_id),
                ..Input::default()
            },
        );
    }
    workspace.blocks.insert(id.clone(), block);
    workspace.roots.push(id.clone());
    entries.push(Entry::Block(id, gap));
}

fn add_block(
    workspace: &mut Workspace,
    entries: &mut Vec<Entry>,
    opcode: &str,
    name: &str,
    field: Field,
    inputs: &[(&str, &str, &str)],
) {
    add_block_with_gap(workspace, entries, opcode, name, field, inputs, None);
}

/// `make-toolbox-xml.js:808`: the two reporters are only injected when the category XML does not
/// already contain them (`.includes(extraTurboWarpBlocks)`).
fn tw_extras_present(node: Node<'_, '_>) -> bool {
    const EXTRA: [&str; 2] = ["is compiled?", "is TurboWarp?"];
    EXTRA.iter().all(|label| {
        node.children().any(|child| {
            child.has_tag_name("block")
                && child.attribute("type") == Some("argument_reporter_boolean")
                && child.children().any(|field| {
                    field.has_tag_name("field")
                        && field.attribute("name") == Some("VALUE")
                        && field.text().map(str::trim) == Some(*label)
                })
        })
    })
}

/// `make-toolbox-xml.js:750-757` `extraTurboWarpBlocks`.
fn add_tw_extras(workspace: &mut Workspace, entries: &mut Vec<Entry>) {
    for label in ["is compiled?", "is TurboWarp?"] {
        add_block(
            workspace,
            entries,
            "argument_reporter_boolean",
            "VALUE",
            Field {
                text: label.to_owned(),
                ..Field::default()
            },
            &[],
        );
    }
}

pub(crate) fn compare_var_names(
    a_cloud: bool,
    a_name: &str,
    b_cloud: bool,
    b_name: &str,
) -> Ordering {
    let ac = a_cloud || a_name.starts_with('☁');
    let bc = b_cloud || b_name.starts_with('☁');
    bc.cmp(&ac)
        .then_with(|| compare_natural_ci(a_name, b_name))
        .then_with(|| a_name.cmp(b_name))
}

fn compare_natural_ci(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ac), Some(bc)) if ac.is_ascii_digit() && bc.is_ascii_digit() => {
                let mut an = String::new();
                while let Some(&c) = ai.peek() {
                    if c.is_ascii_digit() {
                        an.push(c);
                        ai.next();
                    } else {
                        break;
                    }
                }
                let mut bn = String::new();
                while let Some(&c) = bi.peek() {
                    if c.is_ascii_digit() {
                        bn.push(c);
                        bi.next();
                    } else {
                        break;
                    }
                }
                let at = an.trim_start_matches('0');
                let bt = bn.trim_start_matches('0');
                let ord = at.len().cmp(&bt.len()).then_with(|| at.cmp(bt));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(ac), Some(bc)) => {
                ai.next();
                bi.next();
                let ord = ac.to_lowercase().cmp(bc.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

fn add_variables(
    workspace: &mut Workspace,
    entries: &mut Vec<Entry>,
    project: &Workspace,
    tweaks: DataTweaks,
) {
    let default_item = block_msg_or("DEFAULT_LIST_ITEM", "thing").into_owned();
    for (kind, label, field_name, reporter) in [
        (
            "",
            message("%{BKY_NEW_VARIABLE}").into_owned(),
            "VARIABLE",
            "data_variable",
        ),
        (
            "list",
            message("%{BKY_NEW_LIST}").into_owned(),
            "LIST",
            "data_listcontents",
        ),
    ] {
        let button = Entry::Button(label, FlyoutAction::Variable(kind.into()), None);
        let mut vars: Vec<_> = project
            .variables
            .iter()
            .filter(|(_, v)| variable_kind_matches(&v.kind, kind))
            .collect();
        vars.sort_by(|(id_a, a), (id_b, b)| {
            compare_var_names(a.cloud, &a.name, b.cloud, &b.name).then_with(|| id_a.cmp(id_b))
        });
        let field = |id: &Id, var: &Variable| Field {
            text: var.name.clone(),
            id: Some(id.clone()),
            variable_type: Some(kind.into()),
        };
        // Every generated block carries `gap="10"` (scratch-blocks/core/data_category.js:433);
        // `setAttribute('gap', 28)` only follows the last variable/list reporter
        // (core/data_category.js:55,73).
        //
        // The reporter section is built first so the `data-category-tweaks-v2` transformations can
        // reorder it before the command block references the first variable.
        let mut reporters: Vec<Entry> = Vec::with_capacity(vars.len());
        for (idx, (id, var)) in vars.iter().enumerate() {
            let gap = if idx + 1 == vars.len() {
                28.0
            } else {
                DATA_CATEGORY_BLOCK_GAP
            };
            add_block_with_gap(
                workspace,
                &mut reporters,
                reporter,
                field_name,
                field(id, var),
                &[],
                Some(gap),
            );
        }

        // Build the command section verbatim from `Blockly.DataCategory` so the Entry list can be
        // reordered by the tweaks without touching the generated geometry.
        let mut commands: Vec<Entry> = Vec::new();
        // Reporter entries are keyed by their generator id; the scope split needs the variable's
        // `isLocal` (`data_category.js:100-107`, `addDataVariable` sets the XML `id`).
        let scopes: BTreeMap<Id, bool> = vars
            .iter()
            .map(|(id, var)| ((*id).clone(), var.local))
            .collect();
        if let Some((id, first)) = vars.first() {
            let mut add = |opcode, inputs: &[(&str, &str, &str)], gap: f32| {
                add_block_with_gap(
                    workspace,
                    &mut commands,
                    opcode,
                    field_name,
                    field(id, first),
                    inputs,
                    Some(gap),
                );
            };
            if kind.is_empty() {
                add(
                    "data_setvariableto",
                    &[("VALUE", "text", "0")],
                    DATA_CATEGORY_BLOCK_GAP,
                );
                add(
                    "data_changevariableby",
                    &[("VALUE", "math_number", "1")],
                    DATA_CATEGORY_BLOCK_GAP,
                );
                add("data_showvariable", &[], DATA_CATEGORY_BLOCK_GAP);
                add("data_hidevariable", &[], DATA_CATEGORY_BLOCK_GAP);
            } else {
                let item = default_item.as_str();
                // `addSep` after Add/Replace/Contains sets a 36 gap
                // (scratch-blocks/core/data_category.js:77-88,483-489).
                add("data_addtolist", &[("ITEM", "text", item)], 36.0);
                add(
                    "data_deleteoflist",
                    &[("INDEX", "math_integer", "1")],
                    DATA_CATEGORY_BLOCK_GAP,
                );
                add("data_deletealloflist", &[], DATA_CATEGORY_BLOCK_GAP);
                add(
                    "data_insertatlist",
                    &[("INDEX", "math_integer", "1"), ("ITEM", "text", item)],
                    DATA_CATEGORY_BLOCK_GAP,
                );
                add(
                    "data_replaceitemoflist",
                    &[("INDEX", "math_integer", "1"), ("ITEM", "text", item)],
                    36.0,
                );
                add(
                    "data_itemoflist",
                    &[("INDEX", "math_integer", "1")],
                    DATA_CATEGORY_BLOCK_GAP,
                );
                add(
                    "data_itemnumoflist",
                    &[("ITEM", "text", item)],
                    DATA_CATEGORY_BLOCK_GAP,
                );
                add("data_lengthoflist", &[], DATA_CATEGORY_BLOCK_GAP);
                add("data_listcontainsitem", &[("ITEM", "text", item)], 36.0);
                add("data_showlist", &[], DATA_CATEGORY_BLOCK_GAP);
                add("data_hidelist", &[], DATA_CATEGORY_BLOCK_GAP);
            }
        }

        // data-category-tweaks-v2/userscript.js:83-108 `moveReportersDown`: commands first, then
        // the reporters and the create button, with a BIG_GAP (24) after the last command.
        let mut section: Vec<Entry> = Vec::new();
        if tweaks.move_reporters_down {
            if let Some(last) = commands.last_mut() {
                set_entry_gap(last, DATA_CATEGORY_BIG_GAP);
            }
            section.extend(commands);
            section.push(button);
            section.extend(reporters);
        } else {
            section.push(button);
            section.extend(reporters);
            section.extend(commands);
        }

        if tweaks.separate_local_variables {
            entries.extend(split_by_scope(workspace, section, field_name, &scopes));
        } else {
            entries.extend(section);
        }
    }
}

/// Split a Variables or Lists section into scoped groups
/// (`data-category-tweaks-v2/userscript.js:41-81`).
///
/// Entries carrying an `id` (the reporter blocks, matching upstream's `hasAttribute("id")`)
/// go into the global or local group by their variable's `isLocal`. Once either group is
/// non-empty, any `id`-less entry is kept in `after`; before that, `id`-less entries stay in
/// `before`. Each non-empty group gets a localized header, gap `8` inside it (`SMALL_GAP`) and
/// gap `24` after its last entry (`BIG_GAP`).
fn split_by_scope(
    workspace: &Workspace,
    section: Vec<Entry>,
    field_name: &str,
    scopes: &BTreeMap<Id, bool>,
) -> Vec<Entry> {
    let global_label = rw_i18n::addon_msg_or(
        "data-category-tweaks-v2/for-all-sprites",
        "For all sprites:",
    )
    .to_owned();
    let local_label = rw_i18n::addon_msg_or(
        "data-category-tweaks-v2/for-this-sprite-only",
        "For this sprite only:",
    )
    .to_owned();
    let mut before = Vec::new();
    let mut global = Vec::new();
    let mut local = Vec::new();
    let mut after = Vec::new();
    for entry in section {
        // Reporter entries carry the generated block id; resolve the variable id from the block's
        // `VARIABLE`/`LIST` field, which is what `workspace.getVariableById` reads upstream
        // (`userscript.js:48-55`).
        let var_id = entry_id(&entry).map(|block_id| {
            workspace
                .blocks
                .get(block_id)
                .and_then(|block| block.fields.get(field_name))
                .and_then(|field| field.id.clone())
                .unwrap_or_else(|| block_id.clone())
        });
        match var_id {
            Some(id) => {
                if scopes.get(&id).copied().unwrap_or(false) {
                    local.push(entry);
                } else {
                    global.push(entry);
                }
            }
            None if !global.is_empty() || !local.is_empty() => after.push(entry),
            None => before.push(entry),
        }
    }
    let mut result = before;
    if !global.is_empty() {
        result.push(Entry::Label(global_label, None));
        fix_scoped_gaps(&mut global);
        result.extend(global);
    }
    if !local.is_empty() {
        result.push(Entry::Label(local_label, None));
        fix_scoped_gaps(&mut local);
        result.extend(local);
    }
    result.extend(after);
    result
}

/// `fixGaps` (`userscript.js:32-39`): gap `8` between entries and `24` after the last one.
fn fix_scoped_gaps(group: &mut [Entry]) {
    let Some((last, rest)) = group.split_last_mut() else {
        return;
    };
    for entry in rest {
        set_entry_gap(entry, DATA_CATEGORY_SMALL_GAP);
    }
    set_entry_gap(last, DATA_CATEGORY_BIG_GAP);
}

/// The variable id a flyout reporter entry was generated for (`addDataVariable` /
/// `addDataList` set the XML `id` attribute, `data_category.js:100-107`).
fn entry_id(entry: &Entry) -> Option<&Id> {
    match entry {
        Entry::Block(id, _) => Some(id),
        Entry::Label(_, _) | Entry::Button(_, _, _) => None,
    }
}

/// `data-category-tweaks-v2` gaps (`userscript.js:4-5`).
const DATA_CATEGORY_SMALL_GAP: f32 = 8.0;
const DATA_CATEGORY_BIG_GAP: f32 = 24.0;

/// The data-category-tweaks-v2 settings that reorder the Variables/Lists flyout
/// (`userscript.js:83-110,23-81,154-172`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DataTweaks {
    pub move_reporters_down: bool,
    pub separate_local_variables: bool,
}

fn set_entry_gap(entry: &mut Entry, gap: f32) {
    match entry {
        Entry::Block(_, entry_gap)
        | Entry::Label(_, entry_gap)
        | Entry::Button(_, _, entry_gap) => *entry_gap = Some(gap),
    }
}

fn add_procedures(workspace: &mut Workspace, entries: &mut Vec<Entry>, project: &Workspace) {
    use crate::model::{Block, Input};
    entries.push(Entry::Button(
        message("%{BKY_NEW_PROCEDURE}").into_owned(),
        FlyoutAction::Procedure,
        None,
    ));
    let mut returning_codes: BTreeSet<&str> = BTreeSet::new();
    for (def_id, block) in &project.blocks {
        if block.opcode != "procedures_definition" {
            continue;
        }
        let has_return = project.descendants(def_id).into_iter().any(|desc_id| {
            project
                .blocks
                .get(desc_id)
                .is_some_and(|b| b.opcode == "procedures_return")
        });
        if has_return
            && let Some(proto_id) = block
                .inputs
                .get("custom_block")
                .and_then(crate::model::Input::visible)
            && let Some(code) = project
                .blocks
                .get(proto_id)
                .and_then(|p| p.mutation.as_ref())
                .and_then(|m| m.attr("proccode"))
        {
            returning_codes.insert(code);
        }
    }
    let mut prototypes: Vec<_> = project
        .blocks
        .values()
        .filter(|b| b.opcode == "procedures_prototype")
        .collect();
    // scratch-blocks/core/procedures.js:104-114,226-228 and
    // core/scratch_blocks_utils.js:113-118 use the browser's numeric, base-sensitivity collation.
    #[cfg(target_arch = "wasm32")]
    let (locales, options) = {
        use js_sys::{Array, Object, Reflect};
        use wasm_bindgen::JsValue;
        let options = Object::new();
        let _ = Reflect::set(&options, &"sensitivity".into(), &"base".into());
        let _ = Reflect::set(&options, &"numeric".into(), &JsValue::TRUE);
        (Array::new(), options)
    };
    prototypes.sort_by(|a, b| {
        let a = a
            .mutation
            .as_ref()
            .and_then(|m| m.attr("proccode"))
            .unwrap_or_default();
        let b = b
            .mutation
            .as_ref()
            .and_then(|m| m.attr("proccode"))
            .unwrap_or_default();
        #[cfg(target_arch = "wasm32")]
        {
            js_sys::JsString::from(a)
                .locale_compare(b, &locales, &options)
                .cmp(&0)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            compare_natural_ci(a, b)
        }
    });
    for proto in prototypes {
        let id = format!("@procedure-{}", workspace.roots.len());
        let mut mutation = proto.mutation.clone();
        if let Some(m) = mutation.as_mut()
            && let Some(code) = m.attr("proccode")
            && returning_codes.contains(code)
            && !m.attrs.contains_key("return")
        {
            m.attrs.insert("return".into(), "1".into());
        }
        let mut block = Block {
            opcode: "procedures_call".into(),
            mutation,
            ..Block::default()
        };
        let defaults: Vec<String> = proto
            .mutation
            .as_ref()
            .and_then(|m| m.attr("argumentdefaults"))
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let kinds = parse_proccode(
            proto
                .mutation
                .as_ref()
                .and_then(|m| m.attr("proccode"))
                .unwrap_or_default(),
        )
        .into_iter()
        .filter_map(|p| match p {
            ProcPart::Arg(c) => Some(c),
            ProcPart::Label(_) => None,
        });
        for (i, (arg, kind)) in proto.argument_ids().into_iter().zip(kinds).enumerate() {
            if kind != 'b' {
                let child_id = format!("{id}-shadow-{i}");
                let text = defaults.get(i).cloned().unwrap_or_default();
                let child = Block {
                    opcode: "text".into(),
                    shadow: true,
                    fields: BTreeMap::from([(
                        "TEXT".into(),
                        Field {
                            text,
                            ..Field::default()
                        },
                    )]),
                    ..Block::default()
                };
                workspace.blocks.insert(child_id.clone(), child);
                block.inputs.insert(
                    arg,
                    Input {
                        shadow: Some(child_id),
                        ..Input::default()
                    },
                );
            }
        }
        workspace.blocks.insert(id.clone(), block);
        workspace.roots.push(id.clone());
        entries.push(Entry::Block(id, None));
    }
}

pub(crate) fn initialize_fields(
    workspace: &mut Workspace,
    project: &Workspace,
    defs: &Definitions,
    state: &AppState,
) {
    for block in workspace.blocks.values_mut() {
        let Some(def) = definition(defs, &block.opcode) else {
            continue;
        };
        for arg in def.rows.iter().flat_map(|(_, args, _)| args) {
            if arg.name.is_empty()
                || !arg.kind.starts_with("field_")
                || block.fields.contains_key(&arg.name)
            {
                continue;
            }
            // FieldNumberDropdown inherits the editable text default from
            // scratch-blocks/core/field_textdropdown.js, independently of its options.
            let first_choice = if is_menu(arg) && arg.kind != "field_numberdropdown" {
                first_menu_option(project, state, block, arg)
            } else {
                None
            };
            let field = if let Some((label, value)) = first_choice {
                if arg.kind == "field_variable" {
                    Field {
                        text: label,
                        id: Some(value),
                        variable_type: Some(variable_kind(arg).into()),
                    }
                } else {
                    Field {
                        text: value,
                        ..Field::default()
                    }
                }
            } else {
                Field {
                    text: arg.default_value(),
                    ..Field::default()
                }
            };
            block.fields.insert(arg.name.clone(), field);
        }
    }
}

pub(crate) fn variable_kind(arg: &Arg) -> &str {
    if arg.name == "BROADCAST_OPTION" {
        "broadcast_msg"
    } else if arg.name == "LIST" {
        "list"
    } else {
        arg.variable_types
            .first()
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
    }
}

/// 1z の固定長配列は、本家の変数と同じ橙色の仲間として扱う。
pub(crate) fn variable_kind_matches(actual: &str, wanted: &str) -> bool {
    if wanted == "array" {
        actual.starts_with("array:")
    } else if wanted.is_empty() {
        actual.is_empty() || actual.starts_with("array:")
    } else {
        actual == wanted
    }
}

pub(crate) fn first_menu_option(
    project: &Workspace,
    state: &AppState,
    block: &crate::model::Block,
    arg: &Arg,
) -> Option<(String, String)> {
    if arg.kind != "field_variable" {
        if let Some(first) = arg.choices().into_iter().next()
            && arg.dynamic_menu != "soundsMenu"
            && arg.dynamic_menu != "cloneMenu"
            && arg.dynamic_menu != "properties"
        {
            return Some(first);
        }
        match arg.dynamic_menu.as_str() {
            "costumesMenu" => {
                if let Some(c) = state.editing().and_then(|t| t.costumes.first()) {
                    return Some((c.name.clone(), c.name.clone()));
                }
            }
            "soundsMenu" => {
                if let Some(s) = state.editing().and_then(|t| t.sounds.first()) {
                    return Some((s.name.clone(), s.name.clone()));
                }
            }
            "backdropNamesMenu" | "backdropsMenu" => {
                if let Some(c) = state
                    .targets
                    .iter()
                    .find(|t| t.is_stage)
                    .and_then(|t| t.costumes.first())
                {
                    return Some((c.name.clone(), c.name.clone()));
                }
            }
            _ => {}
        }
    }
    menu_options(project, state, block, arg).into_iter().next()
}

pub(crate) fn menu_options(
    project: &Workspace,
    state: &AppState,
    block: &crate::model::Block,
    arg: &Arg,
) -> Vec<(String, String)> {
    menu_options_with_runtime(project, state, block, arg, None)
}

pub(crate) fn menu_options_with_runtime(
    project: &Workspace,
    state: &AppState,
    block: &crate::model::Block,
    arg: &Arg,
    rt: Option<&dyn Runtime>,
) -> Vec<(String, String)> {
    if arg.kind == "field_variable" {
        let mut options: Vec<_> = project
            .variables
            .iter()
            .filter(|(_, v)| variable_kind_matches(&v.kind, variable_kind(arg)))
            .map(|(id, var)| (var.cloud, var.name.clone(), id.clone()))
            .collect();
        options.sort_by(|(ca, na, ia), (cb, nb, ib)| {
            compare_var_names(*ca, na, *cb, nb).then_with(|| ia.cmp(ib))
        });
        return options
            .into_iter()
            .map(|(_, name, id)| (name, id))
            .collect();
    }
    if arg.dynamic_menu.contains('\0')
        && let Some(rt) = rt
        && let Some(dynamic) = rt.extension_menu_options(&block.opcode, &arg.name)
    {
        return dynamic;
    }
    let mut choices = arg.choices();
    let pair = |s: &str| (s.to_owned(), s.to_owned());
    let stage = state.targets.iter().find(|t| t.is_stage);
    let sprites = state
        .targets
        .iter()
        .filter(|t| !t.is_stage && Some(&t.id) != state.editing_target.as_ref())
        .map(|t| pair(&t.name));
    match arg.dynamic_menu.as_str() {
        "spriteMenu" => choices.extend(sprites),
        "cloneMenu" => {
            if state.editing().is_some_and(|t| t.is_stage) {
                choices.clear();
            }
            choices.extend(sprites);
        }
        "soundsMenu" => {
            let record = std::mem::take(&mut choices);
            choices.extend(
                state
                    .editing()
                    .into_iter()
                    .flat_map(|t| &t.sounds)
                    .map(|s| pair(&s.name)),
            );
            choices.extend(record);
        }
        "costumesMenu" => choices.extend(
            state
                .editing()
                .into_iter()
                .flat_map(|t| &t.costumes)
                .map(|c| pair(&c.name)),
        ),
        "backdropNamesMenu" | "backdropsMenu" => {
            choices.extend(
                stage
                    .into_iter()
                    .flat_map(|t| &t.costumes)
                    .map(|c| pair(&c.name)),
            );
            if arg.dynamic_menu == "backdropsMenu" {
                choices.extend([
                    (
                        block_msg_or("LOOKS_NEXTBACKDROP", "next backdrop").into_owned(),
                        "next backdrop".to_owned(),
                    ),
                    (
                        block_msg_or("LOOKS_PREVIOUSBACKDROP", "previous backdrop").into_owned(),
                        "previous backdrop".to_owned(),
                    ),
                    (
                        block_msg_or("LOOKS_RANDOMBACKDROP", "random backdrop").into_owned(),
                        "random backdrop".to_owned(),
                    ),
                ]);
            }
        }
        "properties" => {
            let object = block
                .inputs
                .get("OBJECT")
                .and_then(|i| i.visible())
                .and_then(|id| project.blocks.get(id))
                .and_then(|b| b.fields.get("OBJECT"))
                .map(|f| f.text.as_str())
                .unwrap_or("_stage_");
            let (props, target): (&[(&str, &str)], Option<&Target>) = if object == "_stage_" {
                (
                    &[
                        ("SENSING_OF_BACKDROPNUMBER", "backdrop #"),
                        ("SENSING_OF_BACKDROPNAME", "backdrop name"),
                        ("SENSING_OF_VOLUME", "volume"),
                    ],
                    stage,
                )
            } else {
                (
                    &[
                        ("SENSING_OF_XPOSITION", "x position"),
                        ("SENSING_OF_YPOSITION", "y position"),
                        ("SENSING_OF_DIRECTION", "direction"),
                        ("SENSING_OF_COSTUMENUMBER", "costume #"),
                        ("SENSING_OF_COSTUMENAME", "costume name"),
                        ("SENSING_OF_SIZE", "size"),
                        ("SENSING_OF_VOLUME", "volume"),
                    ],
                    state
                        .targets
                        .iter()
                        .find(|t| !t.is_stage && t.name == object),
                )
            };
            choices = props
                .iter()
                .map(|&(msg_key, canonical)| {
                    (
                        block_msg_or(msg_key, canonical).into_owned(),
                        canonical.to_owned(),
                    )
                })
                .collect();
            if let Some(t) = target {
                if !t.variables.is_empty() {
                    let mut target_vars: Vec<_> =
                        t.variables.iter().filter(|v| v.kind.is_empty()).collect();
                    target_vars.sort_by(|a, b| {
                        compare_var_names(a.is_cloud, &a.name, b.is_cloud, &b.name)
                    });
                    choices.extend(target_vars.into_iter().map(|v| pair(&v.name)));
                } else if state.editing_target.as_deref() == Some(t.id.as_str()) {
                    choices.extend(
                        project
                            .variables
                            .values()
                            .filter(|v| v.kind.is_empty() && v.local != t.is_stage)
                            .map(|v| pair(&v.name)),
                    );
                }
            }
        }
        _ => {}
    }
    choices
}

pub(crate) fn canonical_flyout_id(workspace: &Workspace, id: &Id, definitions: &Definitions) -> Id {
    if let Some(mon) = monitor_id(workspace, id, definitions) {
        return mon;
    }
    if !id.starts_with('@') {
        return id.clone();
    }
    workspace
        .blocks
        .get(id)
        .map_or_else(|| id.clone(), |b| b.opcode.clone())
}

fn monitor_id(workspace: &Workspace, id: &Id, definitions: &Definitions) -> Option<Id> {
    let block = workspace.blocks.get(id)?;
    if !definition(definitions, &block.opcode)?.checkbox {
        return None;
    }
    match block.opcode.as_str() {
        "data_variable" => block.fields.get("VARIABLE")?.id.clone(),
        "data_listcontents" => block.fields.get("LIST")?.id.clone(),
        _ if !id.starts_with('@') => Some(id.clone()),
        _ => Some(block.opcode.clone()),
    }
}

fn monitored_value_id(base: &str, block: &crate::model::Block) -> String {
    let mut id = base.to_owned();
    if matches!(block.opcode.as_str(), "data_variable" | "data_listcontents") {
        return id;
    }
    for (name, field) in &block.fields {
        id.push('_');
        if name == "CURRENTMENU" {
            id.push_str(&field.text.to_lowercase());
        } else {
            id.push_str(&field.text);
        }
    }
    id
}

fn first_height(script: &crate::layout::Script) -> f32 {
    script.blocks[0].measure.stack_height
}

/// Extract individual `<category ...>...</category>` (or self-closing `<category .../>`) chunks
/// from concatenated extension toolbox XML so each extension parses in isolation (`NEW-EXT-1`).
fn split_extension_categories(raw: &str) -> Vec<&str> {
    let bytes = raw.as_bytes();
    let mut chunks = Vec::new();
    let mut pos = 0;
    while let Some(rel) = raw[pos..].find("<category") {
        let start = pos + rel;
        let after_tag = start + "<category".len();
        if let Some(&next) = bytes.get(after_tag)
            && !matches!(next, b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')
        {
            pos = after_tag;
            continue;
        }
        // Scan opening `<category ...>` tag respecting quoted attribute values.
        let mut i = after_tag;
        let mut quote: Option<u8> = None;
        let mut open_end = None;
        while i < bytes.len() {
            let b = bytes[i];
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
            } else if b == b'"' || b == b'\'' {
                quote = Some(b);
            } else if b == b'>' {
                open_end = Some(i);
                break;
            }
            i += 1;
        }
        let Some(gt) = open_end else {
            break;
        };
        let self_closing = gt > after_tag && bytes[gt - 1] == b'/';
        if self_closing {
            chunks.push(&raw[start..=gt]);
            pos = gt + 1;
            continue;
        }
        if let Some(close_rel) = raw[gt + 1..].find("</category>") {
            let end = gt + 1 + close_rel + "</category>".len();
            chunks.push(&raw[start..end]);
            pos = end;
        } else {
            break;
        }
    }
    chunks
}

/// Escape bare `&` characters that are not part of a valid XML entity reference (`NEW-EXT-1`).
pub(crate) fn sanitize_xml_ampersands(xml: &str) -> String {
    if !xml.contains('&') {
        return xml.to_owned();
    }
    let bytes = xml.as_bytes();
    let mut out = String::with_capacity(xml.len() + 16);
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(semi_rel) = xml[i + 1..].find(';') {
                let entity = &xml[i + 1..i + 1 + semi_rel];
                let valid = matches!(entity, "amp" | "lt" | "gt" | "quot" | "apos")
                    || entity
                        .strip_prefix("#x")
                        .or_else(|| entity.strip_prefix("#X"))
                        .is_some_and(|hex| {
                            !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())
                        })
                    || entity.strip_prefix('#').is_some_and(|dec| {
                        !dec.is_empty() && dec.bytes().all(|b| b.is_ascii_digit())
                    });
                if valid {
                    out.push('&');
                    i += 1;
                    continue;
                }
            }
            out.push_str("&amp;");
            i += 1;
        } else {
            let ch = xml[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Prepare each `<category>` chunk independently: keep chunks that parse as-is, fall back to
/// escaping bare `&` (`NEW-EXT-1`), and drop only individual malformed categories.
fn prepare_extension_category_chunks(safe_ext: &str) -> Vec<String> {
    let mut valid = Vec::new();
    for chunk in split_extension_categories(safe_ext) {
        if Document::parse(chunk).is_ok() {
            valid.push(chunk.to_owned());
        } else {
            let sanitized = sanitize_xml_ampersands(chunk);
            if Document::parse(&sanitized).is_ok() {
                valid.push(sanitized);
            }
        }
    }
    valid
}

impl Flyout {
    pub(crate) fn scroll_content_width(&self) -> f32 {
        self.content_width + MARGIN * START_SCALE
    }

    pub(crate) fn scroll_content_height(&self, view_height: f32) -> f32 {
        // scratch-blocks/core/flyout_vertical.js:255-268 extends the scroll range
        // so the final heading can always reach the top.
        let padding = self.categories.last().map_or(MARGIN, |category| {
            let final_category_height = self.content_height - category.y * START_SCALE;
            if final_category_height < view_height {
                view_height - final_category_height
            } else {
                MARGIN
            }
        });
        self.content_height + padding
    }

    pub(crate) fn scroll_limit(&self, view_height: f32) -> f32 {
        // scratch-blocks/core/flyout_vertical.js:406-416,437-441.
        (self.scroll_content_height(view_height) - view_height).max(0.0)
    }

    pub(crate) fn scroll_to_category_y(&self, label_y: f32, view_height: f32) -> f32 {
        (label_y * START_SCALE).clamp(0.0, self.scroll_limit(view_height))
    }

    /// Compute `(flyout_scroll, category_scroll)` to jump directly to `category_id` (`WP-7`).
    pub(crate) fn category_scroll_target(
        &self,
        category_id: &str,
        flyout_height: f32,
        rail_height: f32,
        row_heights: &[f32],
        fallback_row_height: f32,
        current_category_scroll: f32,
    ) -> Option<(f32, f32)> {
        let (idx, cat) = self
            .categories
            .iter()
            .enumerate()
            .find(|(_, c)| c.id == category_id)?;
        let view_height = flyout_view_height(flyout_height);
        let flyout_scroll = self.scroll_to_category_y(cat.y, view_height);
        let category_scroll = ensure_category_visible_heights(
            idx,
            row_heights,
            fallback_row_height,
            rail_height,
            current_category_scroll,
            self.categories.len(),
        );
        Some((flyout_scroll, category_scroll))
    }
}

/// Adjust `category_scroll` so `category_index` stays inside the visible rail viewport (`NEW-EXT-6`).
pub(crate) fn ensure_category_visible_heights(
    category_index: usize,
    row_heights: &[f32],
    fallback_row_height: f32,
    rail_height: f32,
    current_scroll: f32,
    total_categories: usize,
) -> f32 {
    if total_categories == 0 || rail_height <= 0.0 || fallback_row_height <= 0.0 {
        return 0.0;
    }
    let height_at = |i: usize| {
        row_heights
            .get(i)
            .copied()
            .filter(|h| *h > 0.0)
            .unwrap_or(fallback_row_height)
    };
    let idx = category_index.min(total_categories - 1);
    let mut row_top = 0.0_f32;
    let mut total_h = 0.0_f32;
    for i in 0..total_categories {
        if i == idx {
            row_top = total_h;
        }
        total_h += height_at(i);
    }
    let row_bottom = row_top + height_at(idx);
    let max_scroll = (total_h - rail_height).max(0.0);
    let next = if row_top < current_scroll {
        row_top
    } else if row_bottom > current_scroll + rail_height {
        row_bottom - rail_height
    } else {
        current_scroll
    };
    next.clamp(0.0, max_scroll)
}

/// Adjust `category_scroll` for uniform-height category rows (`NEW-EXT-6`).
pub(crate) fn ensure_category_visible(
    category_index: usize,
    row_height: f32,
    rail_height: f32,
    current_scroll: f32,
    total_categories: usize,
) -> f32 {
    ensure_category_visible_heights(
        category_index,
        &[],
        row_height,
        rail_height,
        current_scroll,
        total_categories,
    )
}

/// Exact CSS box-model height of a single `.scratchCategoryMenuItem` row:
/// - `padding: 0.375rem 0px` -> `6px` top + `6px` bottom (`scratch-blocks/core/css.js:1331`)
/// - `.scratchCategoryItemBubble`: `height: 1.25rem` (`20px`, `box-sizing: border-box` via
///   `scratch-gui/src/components/gui/gui.css:16-18`) + `margin-bottom: 0.125rem` (`2px`)
///   (`scratch-blocks/core/css.js:1345-1349`)
/// - `.scratchCategoryMenuItemLabel`: `font-size: 0.65rem` (`10.4px`,
///   `scratch-gui/src/components/blocks/blocks.css:93`) wrapped to `.scratchCategoryMenu`
///   width `60px` (`scratch-blocks/core/css.js:1300`, 0px horizontal padding).
///
/// Each row sizes independently to its own label height (so a wrapped 2-line label such as
/// Japanese `ブロック定義` only expands its own row rather than inflating every preceding row).
pub(crate) fn category_item_height(ctx: &Context, name: &str) -> f32 {
    let text = category_label_text(name);
    let label_height = if text.is_empty() {
        0.0
    } else {
        rw_theme::text::layout(
            ctx,
            &text,
            category_label_style(),
            rw_theme::text::Overflow::WrapWord(CATEGORY_WIDTH),
        )
        .size
        .y
    };
    CATEGORY_LABEL_TOP_OFFSET + label_height + CATEGORY_ITEM_PADDING_Y
}

pub(crate) fn category_label_text(name: &str) -> std::borrow::Cow<'_, str> {
    // The label is plain text inside a div (scratch-blocks/core/toolbox.js:712-731).
    // Default CSS white-space: normal collapses ASCII spaces, tabs and segment breaks.
    let is_css_space = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c');
    if name.trim_matches(is_css_space) != name
        || name.contains("  ")
        || name.contains(['\t', '\n', '\r', '\x0c'])
    {
        name.split(is_css_space)
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
            .into()
    } else {
        name.into()
    }
}

pub(crate) fn category_label_style() -> rw_theme::text::TextStyle {
    // .blocklyToolboxDiv supplies the inherited font stack (scratch-blocks/core/css.js:859-868).
    rw_theme::text::TextStyle::new(rw_theme::text::Font::Blocks, CATEGORY_LABEL_FONT_SIZE)
}

/// The visible name of a toolbox category.
///
/// scratch-vm's `tw` extension reports `name: 'TurboWarp'`
/// (`scratch-vm/src/extensions/tw/index.js`) and RustWarp renders that category
/// label in its own palette, so the label is rebranded while the id stays `tw`
/// (the VM, palette colors and CSS all key off the id).
fn branded_category_name(id: &str, name: String) -> String {
    if id == "tw" && name == "TurboWarp" {
        "RustWarp".to_owned()
    } else {
        name
    }
}

/// The visible name of the toolbox category holding addon blocks.
///
/// scratch-vm creates that category the first time an addon calls `vm.addAddonBlock`
/// (`scratch-vm/src/engine/runtime.js:2819-2828`) with id `a-b` and a message descriptor
/// `{id: 'tw.blocks.addons', default: 'Addons'}`. `maybeFormatMessage`
/// (`scratch-vm/src/util/maybe-format-message.js:14-19`) then resolves it through the VM locale,
/// so the palette says アドオン in Japanese (`scratch-gui/src/lib/tw-translations/generated-translations.json`
/// `ja` → `tw.blocks.addons`). The name inside the extension XML is the *English* default,
/// because the VM formats the category name once when the category is created — before
/// `tw.setLocale` installs the real locale — so the raw XML attribute must not be trusted.
/// Resolve the message id here on every toolbox rebuild instead; `Flyout::build` already runs
/// again when the locale/table revision changes (`lib.rs` `palette_signature`), which is what
/// follows a runtime language switch.
fn addon_category_name(id: &str, name: String) -> String {
    if matches!(id, "a-b" | "addons") {
        // The fallback is the literal English default from scratch-vm, not the XML attribute:
        // if the XML was built while Japanese was active the attribute says アドオン, and a
        // later switch to a locale without a `tw.blocks.addons` translation must show "Addons"
        // rather than keep the stale Japanese name.
        return rw_i18n::t("tw.blocks.addons", "Addons");
    }
    name
}

/// Compute per-row heights for all categories in `.scratchCategoryMenu`.
pub(crate) fn category_row_heights(ctx: &Context, categories: &[Category]) -> Vec<f32> {
    categories
        .iter()
        .map(|cat| category_item_height(ctx, &cat.name))
        .collect()
}

/// Paint a wrapped category label with each line centered around `center_x`
/// (centers wrapped 2nd-line CJK characters such as `義` in `ブロック定義`).
pub(crate) fn paint_centered_category_label(
    painter: &egui::Painter,
    center_x: f32,
    top_y: f32,
    layout: &rw_theme::text::TextLayout,
    style: rw_theme::text::TextStyle,
    color: Color32,
) {
    let mut line_y = top_y;
    for line in &layout.lines {
        rw_theme::text::paint_baseline(
            painter,
            pos2(center_x - line.width * 0.5, line_y + line.baseline),
            &line.text,
            style,
            color,
        );
        line_y += line.height;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_core::Target;
    use rw_theme::Theme;

    #[test]
    fn category_row_combines_border_box_chrome_and_each_labels_line_height() {
        let ctx = Context::default();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let ctx = ui.ctx();
            // scratch-blocks/core/css.js:1300,1331,1345-1349; scratch-gui blocks.css:93.
            // The browser supplies the normal line-box height, so don't hardcode a font metric.
            let line_height = rw_theme::text::measure(ctx, "Motion", category_label_style()).y;
            assert_eq!(
                category_item_height(ctx, "Motion"),
                6.0 + 20.0 + 2.0 + line_height + 6.0
            );
            assert_eq!(category_item_height(ctx, "  Motion\t"), 34.0 + line_height);
            assert_eq!(category_item_height(ctx, "   "), 34.0);
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn flyout_scroll_uses_label_origin_scale_padding_and_scrollbar_limit() {
        let category = |id: &str, y| Category {
            id: id.to_owned(),
            name: id.to_owned(),
            color: [Color32::TRANSPARENT; 2],
            icon_uri: None,
            show_status_button: false,
            y,
            entries: Vec::new(),
            heading_gap: MARGIN,
            #[cfg(test)]
            test_order: Vec::new(),
        };
        let flyout = Flyout {
            categories: vec![category("variables", 780.0), category("myBlocks", 900.0)],
            content_height: 700.0,
            ..Default::default()
        };
        // scratch-blocks/core/flyout_vertical.js:248-278,406-416.
        let view_height = flyout_view_height(594.0);
        assert_eq!(view_height, 590.0);
        assert_eq!(flyout.scroll_limit(view_height), 607.5);
        let scroll = flyout.scroll_to_category_y(780.0, view_height);
        assert_eq!(scroll, 526.5);
        assert_eq!(flyout.scroll_to_category_y(1000.0, view_height), 607.5);
        assert_eq!(flyout.scroll_to_category_y(900.0, 80.0), 607.5);
        // core/scrollbar.js:580-589,824-848,857-859. Multiplying by P/C then C/P
        // gives back the scroll offset, and WorkspaceSvg.translate rounds 2 - offset.
        let track = view_height - 1.0;
        let content = flyout.scroll_content_height(view_height);
        let ratio = track / content;
        let knob = (scroll * ratio).clamp(0.0, track - view_height * ratio);
        assert!((content * (knob / track) - scroll).abs() < 0.001);
        let editor = crate::Editor {
            flyout_scroll: scroll,
            ..crate::Editor::new(None)
        };
        let bounds = Rect::from_min_size(pos2(61.0, 93.0), vec2(250.0, 594.0));
        assert_eq!(editor.flyout_view(bounds).origin.y, 93.0 - 524.0);
        assert_eq!(editor.flyout_view(bounds).point(pos2(0.0, 780.0)).y, 95.5);
    }

    #[test]
    fn flyout_block_x_mirrors_the_margin_between_ltr_and_rtl() {
        // Bug #14. scratch-blocks/core/flyout_vertical.js:497-535 pins the block's top-left at
        // `MARGIN` in LTR and its right edge at `flyoutWidth - MARGIN` in RTL, both in flyout
        // workspace units, and both are `moveBy` translations of the same layout_ cursor.
        let flyout_world_w = FLYOUT_WIDTH / START_SCALE; // core/flyout_vertical.js:498
        let width = 188.78_f32;
        let ltr = flyout_block_x(flyout_world_w, width, false, false);
        let rtl = flyout_block_x(flyout_world_w, width, false, true);
        assert_eq!(ltr, MARGIN);
        assert_eq!(rtl + width, flyout_world_w - MARGIN);
        // The gap to the flyout edge is the same on both sides: MARGIN * scale == 8.1 CSS px at
        // the default 0.675 flyout scale. This is the invariant the report measured against
        // TurboWarp (tools/pixeldiff/reference/code-sensing/layout.json: flyout x=61, block
        // x=69.1, so the gap is 8.1).
        let ltr_gap = ltr * START_SCALE;
        let rtl_gap = (flyout_world_w - (rtl + width)) * START_SCALE;
        assert!((ltr_gap - MARGIN * START_SCALE).abs() < 1e-4);
        assert!(
            (rtl_gap - ltr_gap).abs() < 1e-4,
            "RTL gap {rtl_gap} != LTR gap {ltr_gap}"
        );
        assert!((ltr_gap - 8.1).abs() < 1e-4, "reference gap is 8.1 CSS px");
    }

    #[test]
    fn flyout_block_x_reserves_the_checkbox_span_on_the_edge_side() {
        // scratch-blocks/core/flyout_vertical.js:522-527 shifts the block by
        // CHECKBOX_SIZE + CHECKBOX_MARGIN (25 + 12 = 37) away from the flyout edge for a monitored
        // reporter; the direction of that shift mirrors with the flyout.
        let flyout_world_w = FLYOUT_WIDTH / START_SCALE;
        let width = 60.0_f32;
        assert_eq!(CHECKBOX_SPACE_X, 37.0);
        assert_eq!(
            flyout_block_x(flyout_world_w, width, true, false),
            MARGIN + CHECKBOX_SPACE_X
        );
        assert_eq!(
            flyout_block_x(flyout_world_w, width, true, true) + width,
            flyout_world_w - MARGIN - CHECKBOX_SPACE_X
        );
    }

    #[test]
    fn flyout_heading_uses_half_the_authored_width_on_both_sides() {
        // Box height from scratch-blocks/core/flyout_button.js:82. A
        // representative fractional width exercises the width / 2 anchor.
        let edge = Rect::from_min_size(pos2(MARGIN, MARGIN), vec2(0.0, FLYOUT_BUTTON_HEIGHT));
        let width = 51.25;
        assert_eq!(
            flyout_label_anchor(edge, width, false),
            pos2(MARGIN + width / 2.0, edge.center().y),
        );
        assert_eq!(
            flyout_label_anchor(edge, width, true),
            pos2(MARGIN - width / 2.0, edge.center().y),
        );
    }

    #[test]
    fn sep_after_label_overrides_the_labels_own_gap() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        // scratch-blocks/core/flyout_base.js:508-517 applies `<sep gap>` to the gap of
        // whichever item precedes it, labels included; the label itself still advances
        // by its 40px height (core/flyout_button.js:82) plus that gap.
        let ctx = Context::default();
        Theme::default().install(&ctx);
        let state = AppState::default();
        let defs = Definitions::new();
        let palette = Palette::new(&Theme::default(), false, false);
        let project = Workspace::default();
        let fields = BTreeMap::new();
        let ext_xml = r##"<category name="Sep" id="sep" colour="#8B5CF6"><label text="First"/><sep gap="36"/><label text="Second"/></category>"##;

        ctx.run_ui(Default::default(), |ui| {
            let flyout = Flyout::build(
                ui.ctx(),
                &Defaults::new(&state),
                ext_xml,
                &project,
                &defs,
                palette,
                &state,
                &fields,
            );
            let first = flyout
                .labels
                .iter()
                .find(|l| l.text == "First")
                .expect("First label");
            let second = flyout
                .labels
                .iter()
                .find(|l| l.text == "Second")
                .expect("Second label");
            assert!((second.rect.top() - first.rect.top() - (40.0 + 36.0)).abs() < 1e-4);
            let category = flyout
                .categories
                .iter()
                .find(|c| c.id == "sep")
                .expect("sep category");
            assert!((first.rect.top() - category.y - (40.0 + MARGIN)).abs() < 1e-4);
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn new_ext_1_malformed_extension_xml_does_not_wipe_valid_extensions() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        Theme::default().install(&ctx);
        let state = AppState::default();
        let defaults = Defaults::new(&state);
        let defs = Definitions::new();
        let palette = Palette::new(&Theme::default(), false, false);
        let project = Workspace::default();
        let fields = BTreeMap::new();

        let ext_xml = concat!(
            r##"<category name="Pen" id="pen" colour="#0FBD8C" secondaryColour="#0DA57A"><block type="pen_clear"></block></category>"##,
            r##"<category name="BadAmp" id="badamp" colour="#8B5CF6"><label text="A & B unescaped"></label></category>"##,
            r##"<category name="Broken" id="broken" colour="#123456"><block type="x"><unclosed></category>"##,
            r##"<category name="Music" id="music" colour="#CF63CF" secondaryColour="#C94FC9"><block type="music_getTempo"></block></category>"##,
        );

        ctx.run_ui(Default::default(), |ui| {
            let flyout = Flyout::build(
                ui.ctx(),
                &defaults,
                ext_xml,
                &project,
                &defs,
                palette,
                &state,
                &fields,
            );
            let ids: Vec<&str> = flyout.categories.iter().map(|c| c.id.as_str()).collect();
            assert!(ids.contains(&"pen"), "valid pen category lost: {ids:?}");
            assert!(
                ids.contains(&"badamp"),
                "sanitized & category lost: {ids:?}"
            );
            assert!(ids.contains(&"music"), "valid music category lost: {ids:?}");
            assert!(
                !ids.contains(&"broken"),
                "broken XML should be skipped cleanly"
            );
            assert!(
                flyout.labels.iter().any(|l| l.text == "A & B unescaped"),
                "unsanitized & label should survive sanitization"
            );
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn sanitize_xml_ampersands_preserves_valid_entities() {
        let input = r#"<label text="A & B &amp; &lt;tag&gt; &#169; &#x1F600; C&D"></label>"#;
        let out = sanitize_xml_ampersands(input);
        assert_eq!(
            out,
            r#"<label text="A &amp; B &amp; &lt;tag&gt; &#169; &#x1F600; C&amp;D"></label>"#
        );
    }

    #[test]
    fn new_ext_2_extension_monitors_use_canonical_global_opcode_ids() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        Theme::default().install(&ctx);
        let palette = Palette::new(&Theme::default(), false, false);
        let project = Workspace::default();
        let fields = BTreeMap::new();
        let defs = crate::definitions::load_extensions(
            r#"[
                {"type":"music_getTempo","message0":"tempo","output":"Number","checkboxInFlyout":true,"extensions":["scratch_extension"]},
                {"type":"ext_repCounter","message0":"counter","output":"Number","checkboxInFlyout":true,"extensions":["scratch_extension"]}
            ]"#,
        )
        .expect("defs");
        let ext_xml = concat!(
            r##"<category name="Music" id="music" colour="#CF63CF"><block type="music_getTempo"></block></category>"##,
            r##"<category name="Custom" id="ext" colour="#8B5CF6"><block type="ext_repCounter"></block></category>"##,
        );

        let sprite_state = AppState {
            targets: vec![
                Target {
                    id: "stage-id".into(),
                    is_stage: true,
                    ..Target::default()
                },
                Target {
                    id: "sprite1-id".into(),
                    is_stage: false,
                    ..Target::default()
                },
            ],
            editing_target: Some("sprite1-id".into()),
            ..AppState::default()
        };
        let stage_state = AppState {
            targets: sprite_state.targets.clone(),
            editing_target: Some("stage-id".into()),
            ..AppState::default()
        };

        ctx.run_ui(Default::default(), |ui| {
            let sprite_flyout = Flyout::build(
                ui.ctx(),
                &Defaults::new(&sprite_state),
                ext_xml,
                &project,
                &defs,
                palette,
                &sprite_state,
                &fields,
            );
            let stage_flyout = Flyout::build(
                ui.ctx(),
                &Defaults::new(&stage_state),
                ext_xml,
                &project,
                &defs,
                palette,
                &stage_state,
                &fields,
            );

            for flyout in [&sprite_flyout, &stage_flyout] {
                let ids: Vec<&str> = flyout.checkboxes.iter().map(|c| c.id.as_str()).collect();
                assert!(
                    ids.contains(&"music_getTempo"),
                    "missing canonical music_getTempo: {ids:?}"
                );
                assert!(
                    ids.contains(&"ext_repCounter"),
                    "missing canonical ext_repCounter: {ids:?}"
                );
                assert!(
                    !ids.iter().any(
                        |id| id.ends_with("_music_getTempo") || id.ends_with("_ext_repCounter")
                    ),
                    "extension monitor must not be target-prefixed: {ids:?}"
                );
            }
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn new_ext_3_color1_only_category_dot_auto_darkens_border() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        Theme::default().install(&ctx);
        let state = AppState::default();
        let defaults = Defaults::new(&state);
        let defs = Definitions::new();
        let palette = Palette::new(&Theme::default(), false, false);
        let project = Workspace::default();
        let fields = BTreeMap::new();
        let ext_xml = r##"<category name="Color1 Only" id="color1only" colour="#FF6B00" secondaryColour="undefined"></category>"##;

        ctx.run_ui(Default::default(), |ui| {
            let flyout = Flyout::build(
                ui.ctx(),
                &defaults,
                ext_xml,
                &project,
                &defs,
                palette,
                &state,
                &fields,
            );
            let cat = flyout
                .categories
                .iter()
                .find(|c| c.id == "color1only")
                .expect("color1only category");
            let primary = Color32::from_rgb(0xFF, 0x6B, 0x00);
            assert_eq!(cat.color[0], primary);
            assert_eq!(cat.color[1], darken(primary, 0.1));
            assert_ne!(cat.color[1], Color32::from_rgb(0x0B, 0x8E, 0x69));
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn new_ext_6_and_wp7_category_rail_auto_scrolls_to_active_category() {
        // 15 categories * 46px = 690px total; rail height 460px (10 visible rows).
        assert_eq!(ensure_category_visible(0, 46.0, 460.0, 0.0, 15), 0.0);
        assert_eq!(ensure_category_visible(14, 46.0, 460.0, 0.0, 15), 230.0);
        // Scrolling back to category 2 pulls rail scroll up to row 2's top (92px).
        assert_eq!(ensure_category_visible(2, 46.0, 460.0, 230.0, 15), 92.0);
    }

    #[test]
    fn category_label_follows_the_border_box_and_uses_the_toolbox_font() {
        // scratch-blocks/core/css.js:862-868,1330-1349 and
        // scratch-gui/src/components/gui/gui.css:16-18.
        assert_eq!(CATEGORY_BUBBLE_SIZE, 20.0);
        assert_eq!(CATEGORY_LABEL_TOP_OFFSET, 28.0);
        assert_eq!(category_label_style().font, rw_theme::text::Font::Blocks);
    }

    #[test]
    fn tw_category_puts_the_extra_reporters_after_the_docs_button() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        // scratch-vm/src/engine/runtime.js:1155-1168 pushes the docsURI button into
        // categoryInfo.blocks before the extension's own blocks, and
        // scratch-gui/src/lib/make-toolbox-xml.js:807-810 splices the two
        // `extraTurboWarpBlocks` in front of the first `<block`. The resulting order is
        // docs button, `is compiled?`, `is TurboWarp?`, then the extension's blocks.
        let ctx = Context::default();
        Theme::default().install(&ctx);
        let state = AppState::default();
        let defs = Definitions::new();
        let palette = Palette::new(&Theme::default(), false, false);
        let project = Workspace::default();
        let fields = BTreeMap::new();
        let ext_xml = concat!(
            r##"<category name="TurboWarp" id="tw" colour="#ff4c4c" secondaryColour="#e64444">"##,
            r##"<button text="Open Documentation" callbackKey="OPEN_EXTENSION_DOCS" callbackData="https://docs.turbowarp.org/blocks"></button>"##,
            r##"<block type="tw_getLastKeyPressed"></block>"##,
            r##"<block type="tw_getButtonIsDown"><value name="MOUSE_BUTTON"><shadow type="tw_menu_mouseButton"></shadow></value></block>"##,
            r##"</category>"##,
        );

        ctx.run_ui(Default::default(), |ui| {
            let flyout = Flyout::build(
                ui.ctx(),
                &Defaults::new(&state),
                ext_xml,
                &project,
                &defs,
                palette,
                &state,
                &fields,
            );
            let order = flyout
                .categories
                .iter()
                .find(|c| c.id == "tw")
                .expect("tw category")
                .test_order()
                .to_vec();
            let kinds: Vec<&str> = order.iter().map(|(k, _, _)| *k).collect();
            // One docs button, the two extra reporters, then the extension's two blocks.
            assert_eq!(
                kinds,
                ["button", "block", "block", "block", "block"],
                "docs button first, then the two extra reporters, then the extension blocks"
            );
            assert_eq!(order[0].1.as_deref(), Some("Open Documentation"));
            // The extras must sit above the extension's own blocks.
            let reporter_tops: Vec<f32> = flyout
                .layout
                .scripts
                .iter()
                .filter(|script| {
                    flyout
                        .workspace
                        .blocks
                        .get(&script.root)
                        .is_some_and(|block| block.opcode == "argument_reporter_boolean")
                })
                .map(|script| script.bounds.min.y)
                .collect();
            let first_real = flyout
                .layout
                .scripts
                .iter()
                .find(|script| {
                    flyout
                        .workspace
                        .blocks
                        .get(&script.root)
                        .is_some_and(|block| block.opcode == "tw_getLastKeyPressed")
                })
                .map(|script| script.bounds.min.y)
                .expect("extension block");
            assert_eq!(reporter_tops.len(), 2);
            assert!(
                reporter_tops.iter().all(|top| *top < first_real),
                "reporters {reporter_tops:?} must be above the extension block at {first_real}"
            );
            let button = flyout
                .labels
                .iter()
                .find(|label| label.text == "Open Documentation")
                .expect("docs button");
            assert!(
                reporter_tops.iter().all(|top| *top > button.rect.top()),
                "reporters must be below the docs button"
            );
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn tw_category_keeps_authored_extras_when_the_xml_already_has_them() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        // `make-toolbox-xml.js:808`: `.includes(extraTurboWarpBlocks)` skips the splice when the
        // category XML already carries both reporters, so they must not be duplicated.
        let ctx = Context::default();
        Theme::default().install(&ctx);
        let state = AppState::default();
        let defs = Definitions::new();
        let palette = Palette::new(&Theme::default(), false, false);
        let project = Workspace::default();
        let fields = BTreeMap::new();
        let ext_xml = concat!(
            r##"<category name="TurboWarp" id="tw" colour="#ff4c4c" secondaryColour="#e64444">"##,
            r##"<block type="argument_reporter_boolean"><field name="VALUE">is compiled?</field></block>"##,
            r##"<block type="argument_reporter_boolean"><field name="VALUE">is TurboWarp?</field></block>"##,
            r##"<block type="tw_getLastKeyPressed"></block>"##,
            r##"</category>"##,
        );

        ctx.run_ui(Default::default(), |ui| {
            let flyout = Flyout::build(
                ui.ctx(),
                &Defaults::new(&state),
                ext_xml,
                &project,
                &defs,
                palette,
                &state,
                &fields,
            );
            let reporters = flyout
                .layout
                .scripts
                .iter()
                .filter_map(|script| flyout.workspace.blocks.get(&script.root))
                .filter(|block| block.opcode == "argument_reporter_boolean")
                .count();
            assert_eq!(reporters, 2, "authored extras must not be duplicated");
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn tw_category_renders_as_rustwarp_without_changing_its_id() {
        // scratch-vm/src/extensions/tw/index.js reports `name: 'TurboWarp'`.
        assert_eq!(
            branded_category_name("tw", "TurboWarp".to_owned()),
            "RustWarp"
        );
        // The id stays `tw` and every other category keeps its upstream name.
        assert_eq!(branded_category_name("pen", "Pen".to_owned()), "Pen");
        assert_eq!(
            branded_category_name("tw", "Blöcke von RustWarp".to_owned()),
            "Blöcke von RustWarp"
        );
    }

    #[test]
    fn addon_category_name_follows_the_locale_even_when_the_xml_says_addons() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        // scratch-vm/src/engine/runtime.js:2822-2828 formats `tw.blocks.addons` once, when the
        // category is created, so the extension XML RustWarp receives carries that default.
        assert_eq!(addon_category_name("a-b", "Addons".to_owned()), "Addons");
        assert_eq!(addon_category_name("addons", "Addons".to_owned()), "Addons");
        // Every other category keeps the name from its own extension metadata.
        assert_eq!(addon_category_name("pen", "Pen".to_owned()), "Pen");
        assert_eq!(
            addon_category_name("tw", "TurboWarp".to_owned()),
            "TurboWarp"
        );

        assert!(rw_i18n::set_locale_code("ja"));
        // `scratch-gui/src/lib/tw-translations/generated-translations.json` ja: アドオン.
        assert_eq!(addon_category_name("a-b", "Addons".to_owned()), "アドオン");
        assert_eq!(addon_category_name("pen", "Pen".to_owned()), "Pen");
        // The XML attribute may already say アドオン (built while Japanese was active), but a
        // locale without a `tw.blocks.addons` translation must fall back to the English default,
        // not keep the stale Japanese name.
        assert!(rw_i18n::set_locale_code("en"));
        assert_eq!(addon_category_name("a-b", "アドオン".to_owned()), "Addons");
        // Switching back at runtime restores the English default.
        assert_eq!(addon_category_name("a-b", "Addons".to_owned()), "Addons");
    }

    #[test]
    fn wrapped_category_label_only_expands_its_own_row_without_drifting_preceding_rows() {
        let ctx = Context::default();
        Theme::default().install(&ctx);
        let mk = |id: &str, name: &str| Category {
            id: id.into(),
            name: name.into(),
            color: [Color32::BLUE, Color32::DARK_BLUE],
            icon_uri: None,
            show_status_button: false,
            y: 0.0,
            entries: Vec::new(),
            heading_gap: MARGIN,
            #[cfg(test)]
            test_order: Vec::new(),
        };
        // Mix of single-line labels followed by a wrapped 2-line label (like Japanese `ブロック定義`
        // or English `"Text to Speech"`).
        let cats = vec![
            mk("motion", "Motion"),
            mk("looks", "Looks"),
            mk("sound", "Sound"),
            mk("events", "Events"),
            mk("control", "Control"),
            mk("sensing", "Sensing"),
            mk("operators", "Operators"),
            mk("variables", "Variables"),
            mk("text2speech", "Text to Speech"),
        ];
        ctx.run_ui(Default::default(), |ui| {
            let heights = category_row_heights(ui.ctx(), &cats);
            assert_eq!(heights.len(), 9);
            let single_h = heights[0];
            // Single-line CSS box model: 6px top + 20px bubble + 2px margin + line_h + 6px bottom = 34 + line_h
            let style = category_label_style();
            let single_line_h = rw_theme::text::layout(
                ui.ctx(),
                "Motion",
                style,
                rw_theme::text::Overflow::WrapWord(CATEGORY_WIDTH),
            )
            .size
            .y;
            assert!((single_h - (34.0 + single_line_h)).abs() < 1e-4);
            // Rows 0..=7 must all keep the exact single-line height (no +3..+8px/row drift!).
            for (idx, &h) in heights[..8].iter().enumerate() {
                assert!(
                    (h - single_h).abs() < 1e-4,
                    "row {idx} drifted from single-line height {single_h}: got {h}"
                );
            }
            // Cumulative Y of row 8 equals exact sum of rows 0..8 = 8 * single_h.
            let row8_y: f32 = heights[..8].iter().sum();
            assert!((row8_y - 8.0 * single_h).abs() < 1e-4);
            // Only the wrapped 2-line row expands beyond single-line height.
            let two_line_h = rw_theme::text::layout(
                ui.ctx(),
                "Text to Speech",
                style,
                rw_theme::text::Overflow::WrapWord(CATEGORY_WIDTH),
            )
            .size
            .y;
            assert!((heights[8] - (34.0 + two_line_h)).abs() < 1e-4);
            assert!(
                heights[8] > single_h + 4.0,
                "wrapped row 8 ({}) should be taller than single-line rows ({single_h})",
                heights[8]
            );
            // Variable-height rail auto-scroll positions row 8 accurately.
            let total_h: f32 = heights.iter().sum();
            let rail_h = 300.0;
            let scrolled = ensure_category_visible_heights(8, &heights, 46.0, rail_h, 0.0, 9);
            assert!((scrolled - (total_h - rail_h)).abs() < 1e-4);
        })
        .drop_without_applying_deltas();
    }

    fn install_addons(ctx: &Context, json: &str) {
        let store =
            rw_addons::SettingsStore::from_local_storage(json, rw_addons::Capabilities::default());
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::unique("rw-active-addons"),
                std::sync::Arc::new(store),
            );
        });
    }

    fn script_top(flyout: &Flyout, opcode: &str) -> f32 {
        flyout
            .layout
            .scripts
            .iter()
            .find(|script| {
                flyout
                    .workspace
                    .blocks
                    .get(&script.root)
                    .is_some_and(|block| block.opcode == opcode)
            })
            .map(|script| script.bounds.min.y)
            .unwrap_or_else(|| panic!("missing flyout block {opcode}"))
    }

    #[test]
    fn separate_list_category_inserts_a_lists_palette_after_variables() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        // userscript.js:13-20 and :154-172.
        let ctx = Context::default();
        Theme::default().install(&ctx);
        let state = AppState::default();
        let defs = Definitions::new();
        let palette = Palette::new(&Theme::default(), false, false);
        let mut project = Workspace::default();
        project.variables.insert(
            "score".into(),
            Variable {
                name: "score".into(),
                ..Variable::default()
            },
        );
        project.variables.insert(
            "items".into(),
            Variable {
                name: "items".into(),
                kind: "list".into(),
                ..Variable::default()
            },
        );
        let fields = BTreeMap::new();
        let defaults = Defaults::new(&state);

        ctx.run_ui(Default::default(), |ui| {
            let off = Flyout::build(
                ui.ctx(),
                &defaults,
                "",
                &project,
                &defs,
                palette,
                &state,
                &fields,
            );
            assert!(off.categories.iter().all(|category| category.id != "lists"));

            install_addons(
                ui.ctx(),
                r#"{"data-category-tweaks-v2":{"enabled":true,"separateListCategory":false}}"#,
            );
            let disabled = Flyout::build(
                ui.ctx(),
                &defaults,
                "",
                &project,
                &defs,
                palette,
                &state,
                &fields,
            );
            assert!(
                disabled
                    .categories
                    .iter()
                    .all(|category| category.id != "lists")
            );

            install_addons(ui.ctx(), r#"{"data-category-tweaks-v2":{"enabled":true}}"#);
            let flyout = Flyout::build(
                ui.ctx(),
                &defaults,
                "",
                &project,
                &defs,
                palette,
                &state,
                &fields,
            );
            let ids: Vec<&str> = flyout.categories.iter().map(|c| c.id.as_str()).collect();
            let variables = ids.iter().position(|id| *id == "variables").unwrap();
            let lists = ids.iter().position(|id| *id == "lists").unwrap();
            let my_blocks = ids.iter().position(|id| *id == "myBlocks").unwrap();
            assert_eq!(lists, variables + 1);
            assert!(lists < my_blocks);

            let category = flyout
                .categories
                .iter()
                .find(|category| category.id == "lists")
                .unwrap();
            let [primary, _, tertiary] = palette.category("data_lists");
            // colours.js:85,88 — primary `#FF661A`, tertiary `#E64D00`.
            assert_eq!(category.color, [primary, tertiary]);
            assert_eq!(category.color[0], Color32::from_rgb(0xFF, 0x66, 0x1A));
            assert_eq!(category.color[1], Color32::from_rgb(0xE6, 0x4D, 0x00));
            assert_eq!(
                category.name,
                rw_i18n::addon_msg_or("data-category-tweaks-v2/list-category", "Lists")
            );

            let lists_y = category.y;
            assert!(script_top(&flyout, "data_setvariableto") < lists_y);
            assert!(script_top(&flyout, "data_variable") < lists_y);
            assert!(script_top(&flyout, "data_addtolist") >= lists_y);
            assert!(script_top(&flyout, "data_listcontents") >= lists_y);
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn data_category_tweaks_reorder_reporters_and_split_scopes() {
        let ctx = Context::default();
        Theme::default().install(&ctx);
        let state = AppState::default();
        let defs = Definitions::new();
        let palette = Palette::new(&Theme::default(), false, false);
        let mut project = Workspace::default();
        project.variables.insert(
            "global".into(),
            Variable {
                name: "global".into(),
                local: false,
                ..Variable::default()
            },
        );
        project.variables.insert(
            "local".into(),
            Variable {
                name: "local".into(),
                local: true,
                ..Variable::default()
            },
        );
        let fields = BTreeMap::new();
        let defaults = Defaults::new(&state);

        let build = |json: &str| {
            let store = rw_addons::SettingsStore::from_local_storage(
                json,
                rw_addons::Capabilities::default(),
            );
            ctx.data_mut(|data| {
                data.insert_temp(
                    egui::Id::unique("rw-active-addons"),
                    std::sync::Arc::new(store),
                );
            });
            let mut flyout = None;
            ctx.run_ui(Default::default(), |ui| {
                flyout = Some(Flyout::build(
                    ui.ctx(),
                    &defaults,
                    "",
                    &project,
                    &defs,
                    palette,
                    &state,
                    &fields,
                ));
            })
            .drop_without_applying_deltas();
            flyout.unwrap()
        };

        // Default: create button first, then reporters, then command blocks.
        let flyout = build(r#"{"data-category-tweaks-v2":{"enabled":true}}"#);
        let order = flyout
            .categories
            .iter()
            .find(|c| c.id == "variables")
            .unwrap()
            .test_order()
            .to_vec();
        assert_eq!(order.first().map(|(k, _, _)| *k), Some("button"));
        let first_command = order.iter().position(|(k, _, _)| *k == "block").unwrap();
        assert!(first_command > 0);

        // moveReportersDown: commands first, BIG_GAP (24) after the last command, then the
        // reporters and the create button.
        let flyout =
            build(r#"{"data-category-tweaks-v2":{"enabled":true,"moveReportersDown":true}}"#);
        let order = flyout
            .categories
            .iter()
            .find(|c| c.id == "variables")
            .unwrap()
            .test_order()
            .to_vec();
        assert_eq!(order.first().map(|(k, _, _)| *k), Some("block"));
        // Commands come first, then the button and reporters; `moveReportersDown` marks the last
        // command with BIG_GAP (24) so the palette opens a gap before the reporters.
        let button = order.iter().position(|(k, _, _)| *k == "button").unwrap();
        assert_eq!(order[button - 1].2, Some(DATA_CATEGORY_BIG_GAP));
        assert!(
            order[button..].iter().any(|(k, _, _)| *k == "block"),
            "reporters follow the create button"
        );

        // separateLocalVariables: headers for each non-empty scope.
        let flyout =
            build(r#"{"data-category-tweaks-v2":{"enabled":true,"separateLocalVariables":true}}"#);
        let order = flyout
            .categories
            .iter()
            .find(|c| c.id == "variables")
            .unwrap()
            .test_order()
            .to_vec();
        let headers: Vec<String> = order
            .iter()
            .filter(|(k, _, _)| *k == "header")
            .filter_map(|(_, label, _)| label.clone())
            .collect();
        assert_eq!(
            headers,
            vec![
                rw_i18n::addon_msg_or(
                    "data-category-tweaks-v2/for-all-sprites",
                    "For all sprites:"
                ),
                rw_i18n::addon_msg_or(
                    "data-category-tweaks-v2/for-this-sprite-only",
                    "For this sprite only:"
                ),
            ]
        );
    }
}
