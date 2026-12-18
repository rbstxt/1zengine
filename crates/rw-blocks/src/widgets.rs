mod procedure_dialog;

use super::*;
use egui::{Align2, Frame, Margin, Response, Stroke, StrokeKind};
use model::{Block, Comment, Field, Input, Variable, Xml};
use rw_theme::text::{Font, TextStyle, Weight};

pub(super) enum Dialog {
    Variable {
        request: Option<u64>,
        kind: String,
        id: Option<Id>,
        value: String,
        local: bool,
        cloud: bool,
        target_block: Option<(Id, String)>,
    },
    DeleteVariable(Id),
    /// A "Clean up Blocks +" run waiting on its per-question prompts (`DevTools.js:194-283`).
    /// Native has no `window.confirm()`, so the questions are asked one page at a time here and
    /// every edit they authorise is applied through a single `finish` (one undo group).
    CleanUp(Box<CleanUpRun>),
    Procedure(Procedure),
    DeleteAll,
}

/// Owned snapshot of a "Clean up Blocks +" run, captured before any edit so its questions can be
/// asked across frames and the whole run lands in one undo entry.
pub(super) struct CleanUpRun {
    /// Workspace before the run; `Editor::finish` records exactly one undo entry from it.
    pub(super) before: Workspace,
    /// Per-stack bounds captured before the run (`DevTools.js:320-406`).
    pub(super) bounds: Vec<CleanUpBounds>,
    pub(super) make_space_root: Option<Id>,
    /// The `getTopBlocks()` order the bounds were captured in.
    pub(super) pages: Vec<CleanUpPage>,
    /// Unused-local groups whose deletions are authorised by `answers[page]`.
    pub(super) locals: Vec<CleanUpLocals>,
    /// Index into `pages` of the orphan-reporter question, when the run has one.
    pub(super) orphan_page: Option<usize>,
    /// One answer per answered page (true = accepted).
    pub(super) answers: Vec<bool>,
    /// The page currently on screen.
    pub(super) page: usize,
}

pub(super) struct CleanUpBounds {
    pub(super) id: Id,
    pub(super) position: Pos2,
    pub(super) size: egui::Vec2,
    pub(super) width_with_comments: f32,
    pub(super) orphan: bool,
}

pub(super) struct CleanUpLocals {
    pub(super) ids: Vec<Id>,
    pub(super) page: usize,
}

pub(super) enum CleanUpPage {
    /// `DevTools.js:201-203`: `confirm(msg("orphaned", {count}))`.
    Orphans(usize),
    /// `DevTools.js:248-278`: `confirm(msg("unused-var"/"unused-list") + names)`.
    Locals { kind: String, names: Vec<String> },
}

#[derive(Clone)]
enum Part {
    Label(String),
    Input {
        kind: char,
        name: String,
        id: String,
    },
}

/// Title and name label for the variable/list/message prompt.
///
/// Both strings come from scratch-blocks' `Blockly.Msg` table and are picked by variable
/// type, exactly like `Blockly.Variables.createVariable` (`core/variables.js:282-292`) and
/// `renameVariable` (`core/variables.js:481-494`). With the `swap-local-global` addon the
/// edit headers come from the addon instead
/// (`src/addons/addons/swap-local-global/userscript.js:248-255`).
///
/// Resolved on every call, never cached, so a Settings → Language switch relabels an open
/// prompt in the new locale.
fn variable_dialog_title(kind: &str, exists: bool, swap: bool, var_name: &str) -> (String, String) {
    let msg = |key: &str, fallback: &str| definitions::block_msg_or(key, fallback).into_owned();
    match (kind, exists, swap) {
        ("broadcast_msg", _, _) => (
            msg("BROADCAST_MODAL_TITLE", "New Message"),
            msg("NEW_BROADCAST_MESSAGE_TITLE", "New message name:"),
        ),
        ("list", true, true) => (
            // swap-local-global only rewrites the modal header
            // (src/addons/addons/swap-local-global/userscript.js:248-255); the prompt text is
            // still scratch-blocks' `RENAME_LIST_TITLE` (core/variables.js:485-487).
            rw_i18n::addon_msg_or("swap-local-global/edit-list-header", "Edit List").to_owned(),
            msg("RENAME_LIST_TITLE", "Rename all \"%1\" lists to:").replace("%1", var_name),
        ),
        ("list", true, false) => (
            msg("RENAME_LIST_MODAL_TITLE", "Rename List"),
            msg("RENAME_LIST_TITLE", "Rename all \"%1\" lists to:").replace("%1", var_name),
        ),
        ("list", false, _) => (
            msg("LIST_MODAL_TITLE", "New List"),
            msg("NEW_LIST_TITLE", "New list name:"),
        ),
        (_, true, true) => (
            rw_i18n::addon_msg_or("swap-local-global/edit-variable-header", "Edit Variable")
                .to_owned(),
            msg("RENAME_VARIABLE_TITLE", "Rename all \"%1\" variables to:").replace("%1", var_name),
        ),
        (_, true, false) => (
            msg("RENAME_VARIABLE_MODAL_TITLE", "Rename Variable"),
            msg("RENAME_VARIABLE_TITLE", "Rename all \"%1\" variables to:").replace("%1", var_name),
        ),
        (_, false, _) => (
            msg("VARIABLE_MODAL_TITLE", "New Variable"),
            msg("NEW_VARIABLE_TITLE", "New variable name:"),
        ),
    }
}

/// editor-devtools' unused-local prompts (`DevTools.js:245-283`): the addon's plural
/// `editor-devtools/unused-var` / `unused-list` string followed by the `", "`-joined names.
pub(super) fn unused_locals_message_for(kind: &str, names: &[String]) -> String {
    let id = if kind == "list" {
        "editor-devtools/unused-list"
    } else {
        "editor-devtools/unused-var"
    };
    let mut message = rw_i18n::addon_msg_args(id, &[("count", &names.len().to_string())]);
    for (i, name) in names.iter().enumerate() {
        if i > 0 {
            message.push_str(", ");
        }
        message.push_str(name);
    }
    message
}

/// `DevTools.js:201-203`: `this.msg("orphaned", {count})` from `addons-l10n/en.json`
/// `editor-devtools/orphaned`, which is a `{count, plural, …}` ICU message.
pub(super) fn orphaned_reporters_message(count: usize) -> String {
    rw_i18n::addon_msg_args("editor-devtools/orphaned", &[("count", &count.to_string())])
}

pub(super) struct Procedure {
    parts: Vec<Part>,
    warp: bool,
    pub(super) editing: Option<String>,
    return_kind: Option<String>,
    output_text: String,
    locals_text: String,
    outputs_enabled: bool,
    extra_attrs: BTreeMap<String, String>,
    focus_part: Option<usize>,
    /// Persists the focused/selected part across mousedown -> mouseup on `<`/`>` arrows and Add cards.
    selected_part: Option<usize>,
    pan: Vec2,
}

impl Default for Procedure {
    fn default() -> Self {
        // A brand-new procedure starts with `Blockly.Msg.PROCEDURE_DEFAULT_NAME`
        // (scratch-blocks core/procedures.js:411-419), resolved when the dialog opens so a
        // live locale switch uses the current language.
        Self {
            parts: vec![Part::Label(
                definitions::block_msg_or("PROCEDURE_DEFAULT_NAME", "block name").into_owned(),
            )],
            warp: false,
            editing: None,
            return_kind: None,
            output_text: String::new(),
            locals_text: String::new(),
            outputs_enabled: false,
            extra_attrs: BTreeMap::new(),
            focus_part: Some(0),
            selected_part: Some(0),
            pan: Vec2::ZERO,
        }
    }
}

impl Procedure {
    pub(super) fn from_mutation(mutation: &Xml) -> Self {
        let code = mutation.attr("proccode").unwrap_or_default();
        let mut ids = mutation
            .attr("argumentids")
            .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
            .unwrap_or_default()
            .into_iter();
        let mut names = mutation
            .attr("argumentnames")
            .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
            .unwrap_or_default()
            .into_iter();
        let mut parts = Vec::new();
        for part in model::parse_proccode(code) {
            match part {
                model::ProcPart::Label(text) => {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        parts.push(Part::Label(trimmed.to_owned()));
                    }
                }
                model::ProcPart::Arg(kind) => {
                    if let (Some(id), Some(name)) = (ids.next(), names.next()) {
                        parts.push(Part::Input { kind, name, id });
                    }
                }
            }
        }
        let focus_part = parts.len().checked_sub(1);
        let outputs: Vec<String> = mutation
            .attr("ezoutputs")
            .and_then(|value| serde_json::from_str(value).ok())
            .unwrap_or_default();
        let locals: Vec<String> = mutation
            .attr("ezlocals")
            .and_then(|value| serde_json::from_str(value).ok())
            .unwrap_or_default();
        let extra_attrs = mutation
            .attrs
            .iter()
            .filter(|(key, _)| {
                key.starts_with("ez")
                    && !matches!(
                        key.as_str(),
                        "ezoutputs" | "ezlocals" | "ezgenerated" | "ezname"
                    )
            })
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        Self {
            parts,
            focus_part,
            selected_part: focus_part,
            pan: Vec2::ZERO,
            warp: mutation.attr("warp") == Some("true"),
            editing: Some(code.to_owned()),
            return_kind: mutation.attr("return").map(str::to_owned),
            output_text: outputs.join(", "),
            locals_text: locals.join(", "),
            outputs_enabled: false,
            extra_attrs,
        }
    }

    fn mutation(&self) -> Xml {
        let mut mutation = Xml::new("mutation");
        let mut ids = Vec::new();
        let mut names = Vec::new();
        let mut defaults = Vec::new();
        let mut code = Vec::new();
        for part in &self.parts {
            match part {
                Part::Label(text) if !text.trim().is_empty() => {
                    code.push(model::escape_proccode_label(text.trim()));
                }
                Part::Label(_) => {}
                Part::Input { kind, name, id } => {
                    code.push(format!("%{kind}"));
                    ids.push(id);
                    names.push(name);
                    defaults.push(if *kind == 'b' { "false" } else { "" });
                }
            }
        }
        mutation.attrs.extend([
            ("proccode".into(), code.join(" ")),
            ("argumentids".into(), json!(ids).to_string()),
            ("argumentnames".into(), json!(names).to_string()),
            ("argumentdefaults".into(), json!(defaults).to_string()),
            ("warp".into(), self.warp.to_string()),
        ]);
        if let Some(value) = &self.return_kind {
            mutation.attrs.insert("return".into(), value.clone());
        }
        for (key, value) in &self.extra_attrs {
            mutation.attrs.insert(key.clone(), value.clone());
        }
        if self.outputs_enabled {
            let outputs: Vec<String> = self
                .output_text
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect();
            mutation
                .attrs
                .insert("ezoutputs".into(), json!(outputs).to_string());
            let locals: Vec<String> = self
                .locals_text
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect();
            mutation
                .attrs
                .insert("ezlocals".into(), json!(locals).to_string());
        }
        mutation
    }
}

#[derive(Clone)]
enum MenuAction {
    Duplicate(Id),
    Delete(Id),
    ToggleComment(Id),
    Comment,
    Cleanup,
    Undo,
    Redo,
    DeleteAll,
    Rename(Id),
    ConvertVariable(Id),
    DeleteVariable(Id),
    SwitchVariable(Id, Id, String),
    EditProcedure(Id),
    ToggleProcedureReturn(Id),
    JumpToDefinition(Id),
    BlockAddon(rw_addons::blocks::BlockAction),
    Switch(rw_addons::switches::BlockSwitch),
    Addon(String),
}

struct MenuEntry {
    enabled: bool,
    label: String,
    action: MenuAction,
    separator_before: bool,
}

/// Radius of the `.injectionDiv` corner arc (scratch-gui/src/components/blocks/blocks.css:21-36:
/// `border-top-right-radius: $space`, and `css/units.css` `$space: 0.5rem` = 8px).
const INJECTION_RADIUS: u8 = 8;

/// Repaint the four corner squares outside the `border-radius` arc in `color`.
///
/// The workspace fill, grid and blocks are painted square (egui cannot arc-clip a mesh), so this
/// masks the outside of each rounded corner with the colour the browser shows there, i.e. what is
/// behind the `.injectionDiv`: the page background. Without it the square `.blocklySvg` fill peeks
/// out past the border arc as a slightly-different-coloured corner.
///
/// `inset` is the border width: the border box has the outer radius, and the content inside its
/// 1px border is clipped by the concentric arc `radius - inset`.
fn paint_corner_masks(
    painter: &egui::Painter,
    rect: Rect,
    corners: egui::CornerRadius,
    inset: f32,
    color: Color32,
) {
    let mesh = corner_mask_mesh(rect, corners, inset, color);
    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// The corner-square-minus-arc mesh used by [`paint_corner_masks`].
fn corner_mask_mesh(
    rect: Rect,
    corners: egui::CornerRadius,
    inset: f32,
    color: Color32,
) -> egui::Mesh {
    const SEGMENTS: usize = 8;
    let mut mesh = egui::Mesh::default();
    // (outer radius, arc centre, corner point, direction from the arc centre towards the corner)
    let entries = [
        (
            corners.nw,
            pos2(rect.left() + f32::from(corners.nw), rect.top() + f32::from(corners.nw)),
            rect.left_top(),
            vec2(-1.0, -1.0),
        ),
        (
            corners.ne,
            pos2(rect.right() - f32::from(corners.ne), rect.top() + f32::from(corners.ne)),
            rect.right_top(),
            vec2(1.0, -1.0),
        ),
        (
            corners.sw,
            pos2(rect.left() + f32::from(corners.sw), rect.bottom() - f32::from(corners.sw)),
            rect.left_bottom(),
            vec2(-1.0, 1.0),
        ),
        (
            corners.se,
            pos2(rect.right() - f32::from(corners.se), rect.bottom() - f32::from(corners.se)),
            rect.right_bottom(),
            vec2(1.0, 1.0),
        ),
    ];
    for (outer_radius, center, corner, dir) in entries {
        let radius = f32::from(outer_radius) - inset;
        if radius <= 0.0 {
            continue;
        }
        // The corner square minus the quarter disc: fan from the square's outer corner to the arc.
        let base = dir.y.atan2(dir.x);
        let start = base - std::f32::consts::FRAC_PI_4;
        let step = std::f32::consts::FRAC_PI_2 / SEGMENTS as f32;
        let arc = |t: usize| {
            let angle = start + step * t as f32;
            center + vec2(angle.cos(), angle.sin()) * radius
        };
        let mut prev = arc(0);
        for t in 1..=SEGMENTS {
            let next = arc(t);
            let index = mesh.vertices.len() as u32;
            mesh.colored_vertex(corner, color);
            mesh.colored_vertex(prev, color);
            mesh.colored_vertex(next, color);
            mesh.add_triangle(index, index + 1, index + 2);
            prev = next;
        }
    }
    mesh
}

impl Editor {
    /// The rounded `.injectionDiv` corners for a fill at `radius`.
    ///
    /// scratch-gui/src/components/blocks/blocks.css:21-36 rounds the stage-facing side by 8px
    /// (`$space` = 0.5rem, `css/units.css`); `editor-stage-left` flips the side, RTL mirrors it, and
    /// `hide-stage/style.css:6-10` squares every corner while the stage is hidden.
    ///
    /// The border stroke uses the outer 8px radius; the workspace fill and grid sit inside the 1px
    /// border, so they are clipped to the inner `border-radius` (`8 - 1 = 7`), exactly like the
    /// browser clips a descendant's content box.
    fn panel_corners(&self, ctx: &egui::Context, rtl: bool, radius: u8) -> egui::CornerRadius {
        let hidden = rw_addons::Addons::stage_hidden_for(ctx);
        match self.addon_settings.as_deref() {
            Some(settings) => {
                let [nw, ne, sw, se] = settings.editor_panel_radius_when(rtl, radius, hidden);
                egui::CornerRadius { nw, ne, sw, se }
            }
            None if rtl => egui::CornerRadius {
                nw: radius,
                sw: radius,
                ..Default::default()
            },
            None => egui::CornerRadius {
                ne: radius,
                se: radius,
                ..Default::default()
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &mut self,
        ui: &mut egui::Ui,
        outer: Rect,
        workspace: Rect,
        flyout: Rect,
        category_rect: Rect,
        state: &mut AppState,
        rt: &mut dyn Runtime,
        theme: &Theme,
        palette: Palette,
    ) {
        let rtl = rw_i18n::is_rtl();
        let painter = ui.painter().clone();
        // .blocklySvg owns the workspace color (scratch-blocks/core/css.js:131-132).
        painter.rect_filled(workspace, 0.0, palette.get("workspace"));
        let flyout_painter = if self.hide_flyout_active {
            painter.with_clip_rect(toolbox::flyout_slide_clip(self.hide_flyout_open_rect, rtl))
        } else {
            painter.clone()
        };
        let view = self.view(workspace);
        let wp = painter.with_clip_rect(painter.clip_rect().intersect(workspace));
        let grid_size = self
            .addon_settings
            .as_deref()
            .and_then(rw_addons::SettingsStore::script_grid)
            .unwrap_or(render::GRID_SPACING);
        let workspace_grid = (self.options.show_grid && workspace.is_positive()).then_some(
            render::GridSpec {
                color: palette.get("gridColor"),
                size: grid_size,
                view,
                cover: None,
            },
        );
        // reference/scratch-blocks/core/css.js:214–223 allows overflow, and
        // reference/scratch-gui/src/components/blocks/blocks.css:78–85 puts it on the GUI drag layer.
        let drag_layer = egui::LayerId::new(
            egui::Order::TOP,
            WidgetId::unique((&self.instance_key, "drag-overlay")),
        );
        let preview = self.drag.as_ref().and_then(|drag| drag.preview.as_ref());
        // Scratch moves the dragged stack to its own surface even while an insertion marker
        // is connected to a stationary script (core/block_dragger.js:177–180).
        let dragged_script = self.drag.as_ref().and_then(|drag| drag.hidden_script);
        let replaced_script = preview.and_then(|preview| preview.hidden_script);
        let mut skipped = [0; 2];
        let mut skip_count = 0;
        for script in dragged_script.into_iter().chain(replaced_script) {
            skipped[skip_count] = script;
            skip_count += 1;
        }
        let skipped_scripts = &skipped[..skip_count];
        let now = ui.input(|i| i.time);
        if let Some(id) = self.flash_pending.take() {
            self.flash = Some((id, now));
        }
        // find-bar/blockly/BlockFlasher.js:17–39 alternates the SVG fill every 200ms.
        let flashing = if let Some((_, started)) = &self.flash {
            let phase = ((now - *started) / 0.2) as u32;
            if phase >= 3 {
                self.flash = None;
                None
            } else {
                let remaining = 0.2 * f64::from(phase + 1) - (now - *started);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(remaining.max(0.0)));
                self.flash
                    .as_ref()
                    .filter(|_| phase.is_multiple_of(2))
                    .map(|(id, _)| id)
            }
        } else {
            None
        };
        self.stack_glow_textures
            .retain(|id, _| self.script_glows.contains(id));
        let mut grouped_glows = Vec::new();
        let stack_glows: Vec<_> =
            self.script_glows
                .iter()
                .filter_map(|id| {
                    // Flyout-only scripts are drawn by the flyout pass below, which shares this cache.
                    if !self.workspace.blocks.contains_key(id) {
                        return None;
                    }
                    let cache = self.stack_glow_textures.entry(id.clone()).or_default();
                    let color = palette.get("stackGlow");
                    let shape =
                        cache.shape(
                            preview.is_none().then_some(&self.layout),
                            id,
                            &[],
                            &wp,
                            view,
                            color,
                            |glow| {
                                let blocks = self.workspace.descendants(id).into_iter().filter_map(
                                    |desc_id| {
                                        preview
                                            .and_then(|p| p.overlay.block(desc_id))
                                            .or_else(|| self.layout.block(desc_id))
                                    },
                                );
                                stack_glow::StackGlow::shape(
                                    glow,
                                    &wp,
                                    view,
                                    color,
                                    stack_glow::StackFilter::Glow,
                                    blocks,
                                    &[],
                                )
                            },
                        )?;
                    if let Some(&(script, _)) = self.layout.block_index.get(id)
                        && self.format.is_some()
                        && self.layout.scripts[script].opacity < 1.0
                        && !skipped_scripts.contains(&script)
                        && let Some(glow) = cache.glow.as_ref()
                    {
                        grouped_glows.push((script, glow.group_image()));
                        return None;
                    }
                    Some(shape)
                })
                .collect();
        let workspace_grid = if stack_glows.is_empty() {
            workspace_grid
        } else {
            // The filter composites its glow over the workspace grid and under the stack
            // (scratch-blocks core/inject.js:164–178, core/block_svg.js:234–242).
            if workspace_grid.is_some() {
                render::draw(
                    &painter,
                    &Layout::default(),
                    workspace,
                    view,
                    self.format,
                    WidgetId::unique((&self.instance_key, "workspace-glow-grid")),
                    workspace_grid,
                    &[],
                    None,
                    None,
                    Vec::new(),
                );
            }
            wp.extend(stack_glows);
            None
        };
        let tinted_solid = layout::TintedSolid::resolve(
            &mut self.tinted_solid,
            &self.layout,
            &self.block_glows,
            flashing.map(String::as_str),
        );
        render::draw(
            &painter,
            &self.layout,
            workspace,
            view,
            self.format,
            WidgetId::unique((&self.instance_key, "workspace")),
            workspace_grid,
            skipped_scripts,
            tinted_solid,
            Some(&self.script_glows),
            grouped_glows,
        );
        if let Some((id, name, value)) = &self.field_preview
            && let Some(block) = self.layout.block(id)
            && let Some(field) = block.measure.fields.iter().find(|field| field.arg.name == *name)
        {
            let rect = view.rect(field.rect.translate(block.at.to_vec2()));
            if wp.clip_rect().intersects(rect) {
                let mut style = layout::block_text_style(self.addon_settings.as_deref(), geometry::FIELD_TEXT_FONT_SIZE);
                style.size *= view.zoom;
                let width = rw_theme::text::measure_width(wp.ctx(), value, style);
                let available = (rect.width() - 4.0 * view.zoom).max(1.0);
                if width > available {
                    style.size *= available / width;
                }
                let color = self.layout.text.runs[block.run_range.clone()].iter()
                    .find(|run| rect.contains(view.point(run.world_pos)))
                    .map_or(Color32::WHITE, |run| run.color);
                wp.rect_filled(rect, 0.0, block.measure.colors[0]);
                render::paint_text(&wp, rect.center(), Align2::CENTER_CENTER, value, style, color);
            }
        }
        // editor-stepping/highlighter.js:56–94,116–120 filters each active block's SVG
        // path. Its glow can cover earlier paths, while its own path and later paths cover it.
        if let Some(color) = self
            .addon_settings
            .as_deref()
            .filter(|settings| settings.enabled("editor-stepping"))
            .and_then(|settings| settings.color_setting("editor-stepping", "highlight-color"))
        {
            self.stepping_textures
                .retain(|id, _| self.executing_blocks.contains(id));
            let mut active: Vec<_> = self
                .executing_blocks
                .iter()
                .filter_map(|id| self.layout.block_index.get(id).copied())
                .filter(|(script, _)| !skipped_scripts.contains(script))
                .collect();
            active.sort_unstable();
            active.dedup();
            for (script, index) in active {
                let block = &self.layout.scripts[script].blocks[index];
                let cache = self.stepping_textures.entry(block.id.clone()).or_default();
                if let Some(shape) = cache.shape(
                    Some(&self.layout),
                    &block.id,
                    skipped_scripts,
                    &wp,
                    view,
                    color,
                    |glow| {
                        let occluders: Vec<_> = self
                            .layout
                            .scripts
                            .iter()
                            .enumerate()
                            .skip(script)
                            .filter(|(i, _)| !skipped_scripts.contains(i))
                            .flat_map(|(i, script_blocks)| {
                                script_blocks.blocks.iter().skip(if i == script {
                                    index + 1
                                } else {
                                    0
                                })
                            })
                            .collect();
                        stack_glow::StackGlow::shape(
                            glow,
                            &wp,
                            view,
                            color,
                            stack_glow::StackFilter::PathGlow,
                            std::iter::once(block),
                            &occluders,
                        )
                    },
                ) {
                    wp.add(shape);
                }
            }
        } else {
            self.stepping_textures.clear();
        }
        if let Some(preview) = preview {
            render::draw(
                &painter,
                &preview.overlay,
                workspace,
                view,
                self.format,
                WidgetId::unique((&self.instance_key, "preview")),
                None,
                &[],
                None,
                None,
                Vec::new(),
            );
        }
        self.draw_comments(ui, &wp, view, rt);
        self.draw_comment_preview(ui, workspace, view);
        if let Some(hooks) = &self.hooks {
            hooks.overlay(
                WorkspaceView {
                    rect: workspace,
                    origin: view.origin,
                    zoom: view.zoom,
                },
                &wp,
            );
        }
        let show_flyout =
            self.options.show_flyout && flyout.intersect(flyout_painter.clip_rect()).is_positive();
        if show_flyout {
            let fp = flyout_painter.with_clip_rect(toolbox::flyout_clip(flyout));
            let clip = fp.clip_rect();
            // Zero-radius flyout path (scratch-blocks/core/flyout_base.js:176,
            // core/flyout_vertical.js:370-391).
            let cover = render::GridCover {
                workspace: palette.get("workspace"),
                flyout: palette.get("flyout"),
            };
            flyout_painter.rect_filled(flyout, 0.0, cover.background());
            let flyout_grid = self.options.show_grid.then_some(render::GridSpec {
                color: palette.get("gridColor"),
                size: grid_size,
                view,
                cover: Some(cover),
            });
            let fview = self.flyout_view(flyout);
            // A script clicked in the flyout glows there too: `Blockly.Workspace.prototype.getBlockById`
            // falls back to the flyout's block store (scratch-blocks core/workspace.js:579-585), so
            // `glowStack` applies the filter to the flyout block's own `<g>`
            // (core/workspace_svg.js:1075-1084) over the flyout background and under its blocks
            // (core/inject.js:164-178).
            let mut grouped_glows = Vec::new();
            let flyout_glows: Vec<_> = self
                .script_glows
                .iter()
                .filter_map(|id| {
                    // Workspace scripts are drawn by the workspace pass above, which shares this cache.
                    if self.workspace.blocks.contains_key(id) {
                        return None;
                    }
                    // Flyout clicks send a VM-side canonical id (`input.rs`), so resolve it to the
                    // local flyout root before walking the stack.
                    let root = self.flyout_report_map.get(id).unwrap_or(id);
                    let cache = self.stack_glow_textures.entry(id.clone()).or_default();
                    let color = palette.get("stackGlow");
                    let shape = cache.shape(
                        Some(&self.flyout.layout),
                        root,
                        &[],
                        &fp,
                        fview,
                        color,
                        |glow| {
                            let blocks = self.flyout.workspace.descendants(root).into_iter()
                                .filter_map(|desc_id| self.flyout.layout.block(desc_id));
                            stack_glow::StackGlow::shape(
                                glow, &fp, fview, color, stack_glow::StackFilter::Glow, blocks, &[],
                            )
                        },
                    )?;
                    if let Some(&(script, _)) = self.flyout.layout.block_index.get(root)
                        && self.format.is_some()
                        && self.flyout.layout.scripts[script].opacity < 1.0
                        && let Some(glow) = cache.glow.as_ref()
                    {
                        grouped_glows.push((script, glow.group_image()));
                        return None;
                    }
                    Some(shape)
                })
                .collect();
            if flyout_grid.is_some() {
                // The clip path is on the inner workspace group, leaving the
                // background path full-size (scratch-blocks/core/flyout_base.js:294-298,
                // core/flyout_vertical.js:162-174,303-304).
                render::draw(
                    &flyout_painter,
                    &Layout::default(),
                    flyout,
                    fview,
                    self.format,
                    WidgetId::unique((&self.instance_key, "flyout-grid")),
                    flyout_grid,
                    &[],
                    None,
                    None,
                    Vec::new(),
                );
            }
            fp.extend(flyout_glows);
            let pointer = ui.ctx().pointer_hover_pos();
            let hovered_overflow = pointer.and_then(|pointer| {
                if !clip.contains(pointer) {
                    return None;
                }
                let at = fview.world(pointer);
                let viewport = self.viewport(clip, fview);
                let hit = self.flyout.layout.hit_in(at, viewport)?;
                let (script_index, _) = *self.flyout.layout.block_index.get(&hit.id)?;
                let script = self.flyout.layout.scripts.get(script_index)?;
                let ink = script
                    .blocks
                    .iter()
                    .fold(Rect::NOTHING, |rect, block| rect.union(block.ink));
                let screen_ink = fview.rect(ink);
                (screen_ink.left() < clip.left() - 1.0 || screen_ink.right() > clip.right() + 1.0)
                    .then_some(script_index)
            });
            let flyout_skip: Vec<_> = hovered_overflow.into_iter().collect();
            render::draw(
                &fp,
                &self.flyout.layout,
                flyout,
                fview,
                self.format,
                WidgetId::unique((&self.instance_key, "flyout")),
                None,
                &flyout_skip,
                None,
                None,
                grouped_glows,
            );
            if let Some(script_index) = hovered_overflow {
                let overflow_clip = if rtl {
                    Rect::from_min_max(
                        pos2(outer.left(), clip.top()),
                        pos2(flyout.right(), clip.bottom()),
                    )
                } else {
                    Rect::from_min_max(
                        pos2(flyout.left(), clip.top()),
                        pos2(outer.right(), clip.bottom()),
                    )
                };
                if overflow_clip.is_positive() {
                    let overlay = flyout_painter
                        .with_clip_rect(flyout_painter.clip_rect().intersect(overflow_clip));
                    let overlay_skip: Vec<_> = (0..self.flyout.layout.scripts.len())
                        .filter(|index| *index != script_index)
                        .collect();
                    render::draw(
                        &overlay,
                        &self.flyout.layout,
                        overflow_clip,
                        fview,
                        self.format,
                        WidgetId::unique((&self.instance_key, "flyout-hover")),
                        None,
                        &overlay_skip,
                        None,
                        None,
                        Vec::new(),
                    );
                }
            }
            for label in &self.flyout.labels {
                let rect = fview.rect(label.rect);
                if !rect.expand(1.0).intersects(flyout) {
                    continue;
                }
                if label.action.is_some() {
                    let fill = if pointer.is_some_and(|p| rect.contains(p)) {
                        palette.get("buttonActiveBackground")
                    } else {
                        Color32::TRANSPARENT
                    };
                    fp.rect(
                        rect,
                        4.0 * fview.zoom,
                        fill,
                        Stroke::new(fview.zoom, palette.get("buttonBorder")),
                        StrokeKind::Middle,
                    );
                    render::paint_flyout_text(
                        &fp,
                        rect.center(),
                        &label.text,
                        // scratch-blocks/core/css.js:468-473 (.blocklyText).
                        TextStyle::new(Font::Blocks, 16.0).weight(Weight::Medium),
                        fview.zoom,
                        palette.get("buttonForeground"),
                    );
                } else {
                    // scratch-blocks/core/css.js:537-541 (.blocklyFlyoutLabelText, 14pt).
                    // `custom-block-text/userscript.js:23-24` scales it by setting × 0.14pt.
                    let scale = self
                        .addon_settings
                        .as_deref()
                        .and_then(rw_addons::SettingsStore::flyout_label_scale)
                        .unwrap_or(1.0);
                    let style = TextStyle::new(Font::Blocks, 56.0 / 3.0 * scale).bold();
                    let width = rw_theme::text::measure_width(ui.ctx(), &label.text, style);
                    render::paint_flyout_text(
                        &fp,
                        toolbox::flyout_label_anchor(rect, width * fview.zoom, rtl),
                        &label.text,
                        style,
                        fview.zoom,
                        palette.get("flyoutLabelColor"),
                    );
                }
            }
            for checkbox in &self.flyout.checkboxes {
                let rect = fview.rect(checkbox.rect);
                if !rect.intersects(flyout) {
                    continue;
                }
                let checked = self.monitors.contains(&checkbox.displayed_id);
                let (fill, border) = if checked {
                    (
                        palette.get("checkboxActiveBackground"),
                        palette.get("checkboxActiveBorder"),
                    )
                } else {
                    (
                        palette.get("checkboxInactiveBackground"),
                        palette.get("checkboxInactiveBorder"),
                    )
                };
                // SVG strokes are centred on the path (the flyout checkbox is a plain
                // `<rect rx=5 ry=5>` with the CSS `stroke`; scratch-blocks
                // core/flyout_vertical.js:617-623, core/css.js:1277-1280).
                fp.rect(
                    rect,
                    5.0 * fview.zoom,
                    fill,
                    Stroke::new(fview.zoom, border),
                    StrokeKind::Middle,
                );
                if checked {
                    // `.blocklyFlyoutCheckboxPath` is
                    // `M6.25 12.5 L10.42 16.67 L18.75 8.33` in a 25x25 box
                    // (scratch-blocks core/flyout_vertical.js:104-110) stroked with
                    // `stroke-width: 3; stroke-linecap: round; stroke-linejoin: round`
                    // (scratch-blocks core/css.js:1287-1293). egui's `Shape::line` uses butt caps
                    // and miter joins, so the rounded ends and the elbow are added as filled
                    // discs of the same half-width — otherwise the tick ends square, which is
                    // bug #32.
                    let pts = [
                        (1.0 / 4.0, 1.0 / 2.0),
                        (5.0 / 12.0, 2.0 / 3.0),
                        (3.0 / 4.0, 1.0 / 3.0),
                    ];
                    let half = 1.5 * fview.zoom; // `stroke-width: 3` half-width
                    let color = palette.get("checkboxCheck");
                    let points: Vec<Pos2> = pts
                        .iter()
                        .map(|(x, y)| rect.min + vec2(rect.width() * x, rect.height() * y))
                        .collect();
                    fp.add(egui::Shape::line(
                        points.clone(),
                        Stroke::new(2.0 * half, color),
                    ));
                    for point in points {
                        fp.add(egui::Shape::circle_filled(point, half, color));
                    }
                }
            }
        }
        if show_flyout {
            // reference/scratch-gui/src/components/blocks/blocks.css:44, 60, 68, 74.
            let stroke = Stroke::new(1.0, theme.ui_black_transparent);
            let side = if rtl { flyout.left() } else { flyout.right() };
            flyout_painter.vline(
                side + if rtl { -0.5 } else { 0.5 },
                flyout.y_range(),
                stroke,
            );
            if !self.hide_flyout_active {
                let rail_side = if rtl {
                    flyout.right() - 0.5
                } else {
                    flyout.left() + 0.5
                };
                let band = Rect::from_center_size(
                    pos2(rail_side, flyout.center().y),
                    vec2(1.0, flyout.height()),
                );
                flyout_painter.rect_filled(band, 0.0, palette.get("toolbox"));
                flyout_painter.vline(rail_side, flyout.y_range(), stroke);
            }
            self.draw_flyout_lock(ui, flyout, flyout_painter.clip_rect(), theme);
        }
        // `.injectionDiv` has no background, so its 1px `$ui-black-transparent` border
        // (scratch-gui/src/components/blocks/blocks.css:21-29) composites over the page behind
        // it and paints above the Blockly SVG, which is inset by the border. Repaint the right
        // and bottom border bands with `$ui-primary` (`.body-wrapper { background-color:
        // $ui-primary }`, scratch-gui/src/components/gui/gui.css:11-13) so the translucent
        // border composites over the page instead of over the workspace fill / block pixels.
        // The left band keeps the toolbox background it already has.
        let page_background = theme.ui_primary;
        painter.rect_filled(
            Rect::from_min_max(
                pos2(outer.left(), outer.bottom() - 1.0),
                outer.right_bottom(),
            ),
            0.0,
            page_background,
        );
        painter.rect_filled(
            Rect::from_min_max(pos2(outer.right() - 1.0, outer.top()), outer.right_bottom()),
            0.0,
            page_background,
        );
        // The extension button sits above the injection div border and toolbox
        // divider (scratch-gui/src/components/gui/gui.css:236-247).
        let border = Stroke::new(1.0, theme.ui_black_transparent);
        // The workspace was painted square. `.injectionDiv` clips its subtree to the arc inside its
        // 1px border (scratch-blocks/core/css.js:152-157 `overflow: hidden`,
        // scratch-gui/src/components/blocks/blocks.css:21-36), so cover what is outside that arc
        // with the page background, then stroke the border. Both use `outer`, because with
        // `editor-stage-left` the rounded side is the toolbox rather than `workspace`.
        let corners = self.panel_corners(ui.ctx(), rtl, INJECTION_RADIUS);
        paint_corner_masks(&painter, outer, corners, 1.0, page_background);
        painter.rect_stroke(outer, corners, border, StrokeKind::Inside);
        let bars = self.scrollbars(workspace, flyout);
        let hovered_bar = ui.ctx().pointer_hover_pos().and_then(|pointer| {
            bars.iter().rposition(|bar| self.scrollbar_track(bar).contains(pointer))
        });
        for (index, bar) in bars.into_iter().enumerate() {
            let hover = hovered_bar == Some(index);
            let bar_painter = if bar.flyout {
                &flyout_painter
            } else {
                &painter
            };
            let color = input::Scrollbar::color(palette, hover);
            let radius = bar.corner_radius();
            let handle = bar.handle;
            if !handle.is_positive() {
                continue;
            }
            let bar_painter = bar_painter.with_clip_rect(bar.track);
            if handle.size().min_elem() >= 2.0 * radius {
                bar_painter.add(
                    egui::epaint::RectShape::filled(handle, radius, color)
                        .with_round_to_pixels(false),
                );
            } else {
                // SVG rx and ry clamp independently to half the corresponding
                // rect dimension (rx/ry authored in scratch-blocks/core/scrollbar.js:619-626).
                let scale = (handle.size() / (2.0 * radius)).min(Vec2::splat(1.0));
                let unscaled = Rect::from_min_size(Pos2::ZERO, handle.size() / scale);
                let mut outline = Vec::new();
                egui::epaint::tessellator::path::rounded_rectangle(
                    &mut outline,
                    egui::epaint::RoundedRect::new(unscaled, radius),
                );
                for point in &mut outline {
                    *point = handle.min + point.to_vec2() * scale;
                }
                bar_painter.add(egui::Shape::convex_polygon(outline, color, Stroke::NONE));
            }
        }
        // hide-flyout/style.css:105-110 puts the toolbox above the flyout scrollbar.
        self.draw_categories(ui, outer, category_rect, state, palette, theme);
        // The toolbox just covered its own top corner, which `editor-stage-left` rounds. The bottom
        // one is under the extension button (scratch-gui/src/components/gui/gui.css:236-247).
        let (toolbox_corner, radius) = if rtl {
            (outer.right_top(), corners.ne)
        } else {
            (outer.left_top(), corners.nw)
        };
        if radius > 0 {
            let side = f32::from(radius);
            let corner = Rect::from_two_pos(
                toolbox_corner,
                toolbox_corner + vec2(if rtl { -side } else { side }, side),
            );
            let painter = painter.with_clip_rect(painter.clip_rect().intersect(corner));
            paint_corner_masks(&painter, outer, corners, 1.0, page_background);
            painter.rect_stroke(outer, corners, border, StrokeKind::Inside);
        }
        if self.options.show_zoom_controls {
            let icons = if theme.mode == rw_theme::Mode::Dark {
                [
                    "zoom-in-dark.svg",
                    "zoom-out-dark.svg",
                    "zoom-reset-dark.svg",
                ]
            } else {
                ["zoom-in.svg", "zoom-out.svg", "zoom-reset.svg"]
            };
            for (rect, image) in self.zoom_button_rects().into_iter().zip(icons) {
                render::paint_media(&wp, image, rect);
            }
        }
        // VISUAL_REPORT value bubble: painted AFTER workspace & flyout so flyout clicks display
        // cleanly over the flyout with wrapping, caret, shadow, min-width 50, max 300x200.
        self.report_copy_rect = None;
        // `Blockly.hideChaff` -> `DropDownDiv.hideWithoutAnimation` (scratch-blocks core/blockly.js:341-344)
        // runs at the start of every workspace gesture (core/gesture.js:501,638-643), so a primary press
        // inside the blocks area dismisses the bubble immediately, with no exit animation. The bubble is a
        // detached `document.body` child (core/dropdowndiv.js:119-120), so pressing inside it is not a
        // workspace gesture and leaves it alone.
        let now = ui.input(|i| i.time);
        let keep = self
            .report_rect
            .map(|rect| rect.expand(VALUE_REPORT_CARET_LIFT));
        // A report that arrived in this very frame (its serial has no animation yet) is the result of
        // this press, not something the press may dismiss.
        let bubble_serial = self.report_anim.map(|(serial, _)| serial);
        if bubble_serial == Some(self.report_serial)
            && ui.input(|i| i.pointer.primary_pressed())
            && ui.ctx().pointer_interact_pos().is_some_and(|pointer| {
                outer.contains(pointer) && !keep.is_some_and(|rect| rect.contains(pointer))
            })
        {
            self.report = None;
        }
        if self.report.is_none() {
            self.report_anim = None;
            self.report_rect = None;
        }
        if let Some((id, text)) = self.report.clone() {
            let copy_enabled = self
                .addon_settings
                .as_deref()
                .is_some_and(|s| s.enabled("copy-reporter"));
            let anchor_rect = self
                .layout
                .block(&id)
                .map(|b| view.rect(b.bounds))
                .or_else(|| {
                    if !self.options.show_flyout {
                        return None;
                    }
                    let mapped = self.flyout_report_map.get(&id).unwrap_or(&id);
                    let fview = self.flyout_view(flyout);
                    self.flyout
                        .layout
                        .block(mapped)
                        .or_else(|| self.flyout.layout.block(&id))
                        .map(|b| fview.rect(b.bounds))
                });
            if let Some(anchor_rect) = anchor_rect {
                let rp = painter.with_clip_rect(painter.clip_rect().intersect(outer));
                // `.valueReportBox` font-size: `.8em` (scratch-blocks core/css.js:346-362) against the
                // 16px document font size (scratch-gui sets only `font-family` on `body`,
                // src/css/typography.css:1-3), so 12.8px.
                let text_style = TextStyle::gui(VALUE_REPORT_FONT_SIZE);
                let copy_extra: f32 = if copy_enabled { 24.0 } else { 0.0 };
                let measured = rw_theme::text::layout(
                    ui.ctx(),
                    &text,
                    text_style,
                    rw_theme::text::Overflow::Wrap(
                        (VALUE_REPORT_MAX_W - copy_extra).max(40.0),
                    ),
                );
                // Shrink-to-fit width bounded by `.valueReportBox` `min-width: 50px` /
                // `max-width: 300px`, plus the drop-down's `padding: 4px` and `border: 1px` on each
                // side (scratch-blocks core/css.js:239-252,346-362).
                let inner_w = (measured.size.x + copy_extra)
                    .clamp(VALUE_REPORT_MIN_W, VALUE_REPORT_MAX_W);
                let inner_h = measured.size.y.min(VALUE_REPORT_MAX_H);
                // The DropDownDiv has a 15px minimum content height (core/css.js:239–251).
                let size = vec2(inner_w, inner_h.max(15.0)) + Vec2::splat(VALUE_REPORT_INSETS);
                // The box starts at its initial origin and transitions `transform: translate()` to the
                // final origin over `ANIMATION_TIME` 0.25s with the CSS default `ease` timing function
                // (scratch-blocks core/dropdowndiv.js:96,127-129,254-256,330-342).
                let started = match self.report_anim {
                    Some((serial, started)) if serial == self.report_serial => started,
                    _ => {
                        self.report_anim = Some((self.report_serial, now));
                        now
                    }
                };
                let elapsed = (now - started).max(0.0);
                if elapsed < VALUE_REPORT_ANIMATION {
                    ui.ctx().request_repaint();
                }
                let progress =
                    css_ease((elapsed / VALUE_REPORT_ANIMATION).clamp(0.0, 1.0) as f32);
                // Primary below the block, secondary above it, clamped into the blocks area
                // (scratch-blocks core/dropdowndiv.js:186-205,269-347).
                let (origin, above) = dropdown_ui::position(anchor_rect, size, outer, progress);
                let rect = Rect::from_min_size(origin, size);
                self.report_rect = Some(rect);
                let bg = palette.get("valueReportBackground");
                let border = palette.get("valueReportBorder");
                let fg = palette.get("valueReportForeground");
                rp.add(dropdown_ui::shadow_shape(
                    rect,
                    palette.get("dropDownShadow"),
                    1.0,
                ));
                rp.rect(
                    rect,
                    VALUE_REPORT_RADIUS,
                    bg,
                    Stroke::new(1.0, border),
                    StrokeKind::Inside,
                );
                dropdown_ui::paint_arrow(&rp, rect, anchor_rect.center().x, above, bg, border);
                let content_rect = if copy_enabled {
                    Rect::from_min_max(
                        rect.min + Vec2::splat(VALUE_REPORT_INSETS * 0.5),
                        pos2(rect.right() - 22.0, rect.bottom() - VALUE_REPORT_INSETS * 0.5),
                    )
                } else {
                    rect.shrink(VALUE_REPORT_INSETS * 0.5)
                };
                if measured.size.y > VALUE_REPORT_MAX_H {
                    let text_clone = text.clone();
                    egui::Area::new(WidgetId::unique((&self.instance_key, "visual_report_scroll")))
                        .order(egui::Order::Foreground)
                        .fixed_pos(content_rect.min)
                        .show(ui.ctx(), |ui| {
                            ui.set_max_size(content_rect.size());
                            egui::ScrollArea::vertical()
                                .max_height(content_rect.height())
                                .show(ui, |ui| {
                                    let lay = rw_theme::text::layout(
                                        ui.ctx(),
                                        &text_clone,
                                        text_style,
                                        rw_theme::text::Overflow::Wrap(
                                            content_rect.width().max(1.0),
                                        ),
                                    );
                                    let (alloc, _) = ui.allocate_exact_size(
                                        vec2(content_rect.width(), lay.size.y.max(1.0)),
                                        Sense::hover(),
                                    );
                                    paint_centered_lines(
                                        ui.painter(),
                                        &lay,
                                        alloc.min.x,
                                        alloc.min.y,
                                        content_rect.width(),
                                        fg,
                                    );
                                });
                        });
                } else {
                    let clipped = rp.with_clip_rect(content_rect);
                    paint_centered_lines(
                        &clipped,
                        &measured,
                        content_rect.left(),
                        content_rect.center().y - inner_h / 2.0,
                        content_rect.width(),
                        fg,
                    );
                }
                if copy_enabled {
                    let btn_rect = Rect::from_center_size(
                        pos2(rect.right() - 12.0, rect.center().y),
                        vec2(18.0, 18.0),
                    );
                    self.report_copy_rect = Some(btn_rect);
                    let copy_resp = ui
                        .interact(
                            btn_rect,
                            WidgetId::unique((&self.instance_key, "report_copy")),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(rw_i18n::addon_msg_or("copy-reporter/copy-value", "Copy value"));
                    if copy_resp.hovered() {
                        rp.rect_filled(btn_rect, 3.0, Color32::from_black_alpha(20));
                    }
                    rw_addons::blocks::copy_icon()
                        .tint(fg)
                        // copy-reporter/style.css:7-8 (`.sa-copy-reporter-icon` 14×14)
                        .paint_at(ui, Rect::from_center_size(btn_rect.center(), vec2(14.0, 14.0)));
                    if copy_resp.clicked() {
                        rw_addons::blocks::copy_text_to_clipboard(ui.ctx(), &text);
                    }
                }
            }
        }
        if let Some(drag) = &self.drag {
            if drag.preview.is_none()
                && let Some(connect::Dock::At(socket, _)) =
                    drag.snap.as_ref().map(|snap| &snap.dock)
            {
                let outline = if let Some(block) =
                    connect::occupant(&self.workspace, socket).and_then(|id| self.layout.block(id))
                {
                    Some((block.measure.outline.points(), block.at))
                } else {
                    self.layout.block(socket.parent()).and_then(|block| {
                        let port = block
                            .measure
                            .ports
                            .iter()
                            .find(|port| port.socket == *socket)?;
                        let (shape, offset) =
                            block.measure.empty.iter().find(|(shape, offset)| {
                                pos2(offset.x, offset.y + shape.size.y / 2.0).distance(port.at)
                                    < 0.01
                            })?;
                        Some((shape.points(), block.at + *offset))
                    })
                };
                if let Some((points, at)) = outline {
                    let points = points
                        .into_iter()
                        .map(|point| view.point(at + point.to_vec2()))
                        .collect();
                    wp.add(egui::Shape::closed_line(
                        points,
                        Stroke::new(4.0 * view.zoom, palette.get("replacementGlow")),
                    ));
                }
            }
            let editor_rect = ui.ctx().content_rect();
            if editor_rect.is_positive() {
                let origin = view.point(drag.at);
                let drag_painter = ui.ctx().layer_painter(drag_layer);
                let shadow_painter = drag_painter.with_clip_rect(editor_rect);
                let drag_view = View {
                    origin,
                    zoom: view.zoom,
                };
                let grouped = self.format.is_some()
                    && drag
                        .layout
                        .scripts
                        .iter()
                        .any(|script| script.opacity < 1.0);
                let color = Color32::from_black_alpha(palette.drag_shadow_alpha());
                if grouped {
                    let cached_shadow = self.drag_shadow_texture.as_mut().and_then(|shadow| {
                        shadow.translated_drag_shape(&shadow_painter, drag_view, color)
                    });
                    let _ = cached_shadow.or_else(|| {
                        stack_glow::StackGlow::shape(
                            &mut self.drag_shadow_texture,
                            &shadow_painter,
                            drag_view,
                            color,
                            stack_glow::StackFilter::DragShadow,
                            drag.layout.scripts.iter().flat_map(|s| &s.blocks),
                            &[],
                        )
                    });
                } else {
                    let ppp = shadow_painter.pixels_per_point();
                    let texture_limit = shadow_painter.ctx().input(|i| i.max_texture_side) as f32;
                    let whole_px = drag.layout.bounds.map_or(vec2(0.0, 0.0), |b| {
                        (b.size() + vec2(64.0, 64.0)) * view.zoom * ppp
                    });
                    // 画面より高い塊は、見えている小分けだけを作る。
                    let whole_fits = drag.layout.bounds.is_some()
                        && whole_px.x * whole_px.y <= 1024.0 * 1024.0
                        && whole_px.x <= texture_limit
                        && whole_px.y <= texture_limit
                        && whole_px.y <= editor_rect.height() * ppp;
                    if whole_fits {
                        let cached_shadow = self.drag_shadow_texture.as_mut().and_then(|shadow| {
                            shadow.translated_drag_shape(&shadow_painter, drag_view, color)
                        });
                        if let Some(shadow) = cached_shadow.or_else(|| {
                            stack_glow::StackGlow::shape(
                                &mut self.drag_shadow_texture,
                                &shadow_painter,
                                drag_view,
                                color,
                                stack_glow::StackFilter::DragShadow,
                                drag.layout.scripts.iter().flat_map(|s| &s.blocks),
                                &[],
                            )
                        }) {
                            shadow_painter.add(shadow);
                        }
                    } else {
                        // 画面より大きい塊は、影を8ブロックずつ作り置き、見える分だけ平行移動で描く。
                        if self.drag_shadow_tiles.is_empty() {
                            let mut bounds: Vec<Rect> = Vec::new();
                            let mut current = Rect::NOTHING;
                            let mut count = 0;
                            for block in drag.layout.scripts.iter().flat_map(|s| &s.blocks) {
                                current = current.union(block.bounds);
                                count += 1;
                                if count == 8 {
                                    bounds.push(current);
                                    current = Rect::NOTHING;
                                    count = 0;
                                }
                            }
                            if count > 0 {
                                bounds.push(current);
                            }
                            self.drag_shadow_tiles = (0..bounds.len()).map(|_| None).collect();
                            self.drag_shadow_tile_bounds = bounds;
                        }
                        let tile_count = self.drag_shadow_tile_bounds.len();
                        for tile in 0..tile_count {
                            let bounds = self.drag_shadow_tile_bounds[tile];
                            if !bounds.is_positive() {
                                continue;
                            }
                            if !drag_view.rect(bounds).intersects(editor_rect.expand(96.0)) {
                                continue;
                            }
                            let px = (bounds.size() + vec2(64.0, 64.0)) * view.zoom * ppp;
                            if px.x > texture_limit
                                || px.y > texture_limit
                                || px.x * px.y > 1024.0 * 1024.0
                            {
                                continue;
                            }
                            let built = self.drag_shadow_tiles[tile].as_mut().and_then(|t| {
                                t.translated_drag_shape(&shadow_painter, drag_view, color)
                            });
                            let shadow = built.or_else(|| {
                                stack_glow::StackGlow::shape(
                                    &mut self.drag_shadow_tiles[tile],
                                    &shadow_painter,
                                    drag_view,
                                    color,
                                    stack_glow::StackFilter::DragShadow,
                                    drag.layout
                                        .scripts
                                        .iter()
                                        .flat_map(|s| &s.blocks)
                                        .skip(tile * 8)
                                        .take(8),
                                    &[],
                                )
                            });
                            if let Some(shadow) = shadow
                                && self.drag_shadow_tiles[tile]
                                    .as_ref()
                                    .is_some_and(|t| t.is_whole_drag_surface())
                            {
                                shadow_painter.add(shadow);
                            }
                        }
                    }
                }
                render::draw(
                    &drag_painter,
                    &drag.layout,
                    editor_rect,
                    drag_view,
                    self.format,
                    WidgetId::unique((&self.instance_key, "drag")),
                    None,
                    &[],
                    None,
                    None,
                    self.drag_shadow_texture
                        .as_ref()
                        .filter(|_| grouped)
                        .map(|shadow| (0, shadow.group_image()))
                        .into_iter()
                        .collect(),
                );
            }
        }
        if self.drag.is_none() {
            self.drag_shadow_texture = None;
            self.drag_shadow_tiles.clear();
            self.drag_shadow_tile_bounds.clear();
        }
        // The dragged stack's attached comments are drawn last, above the blocks on the drag
        // surface, matching `.blocklyBubbleCanvas` sitting above `.blocklyBlockCanvas`
        // (scratch-blocks core/workspace_svg.js:430-462).
        if self.drag.is_some() {
            let editor_rect = ui.ctx().content_rect();
            if editor_rect.is_positive() {
                let dp = ui.ctx().layer_painter(drag_layer).with_clip_rect(editor_rect);
                self.draw_drag_comments(ui, &dp, view, rt);
            }
        }
    }
}

/// One device pixel of the `.scratchCategoryItemBubble` raster.
#[derive(Clone, Copy)]
struct BubblePixel {
    /// Device-pixel offset from the border box's top-left corner.
    dx: i16,
    dy: i16,
    /// Ring (1px border) coverage and inner (background) coverage, in 1/255ths.
    ring: u8,
    inner: u8,
}

/// Cached per-device-pixel coverage for `.scratchCategoryItemBubble`
/// (scratch-blocks/core/css.js:1344-1350: `width/height: 1.25rem`, `border: 1px solid`,
/// `border-radius: 100%`), i.e. the 20px border box Chrome rasterizes as a disc of radius 10
/// with a 1px border ring (inner radius 9) on its padding box.
///
/// egui feathers both edges of a 1px rounded-rect stroke, which spreads the ring past the
/// analytic edge and lightens the arc by up to 0.2 coverage (~20/255 over the light toolbox
/// background) at the category dots' left/right extremes. Painting the bubble as one quad per
/// device pixel with the exact disc/annulus area matches the reference rasterization.
#[derive(Default)]
pub(super) struct BubbleRaster {
    key: (u32, u32),
    pixels: Vec<BubblePixel>,
}

impl BubbleRaster {
    fn pixels(&mut self, dp: f32, size: f32) -> &[BubblePixel] {
        let key = ((dp * 64.0).round() as u32, (size * 64.0).round() as u32);
        if self.key != key || self.pixels.is_empty() {
            self.pixels = bubble_pixels(dp, size);
            self.key = key;
        }
        &self.pixels
    }
}

/// Area of the unit square `[x, x + 1] x [y, y + 1]` covered by a disc, integrated over 16
/// horizontal sub-scanlines: the chord is exact on every scanline, so only the boundary's
/// vertical curvature (far below 1/16 px per pixel) is approximated.
fn disc_pixel_area(cx: f32, cy: f32, radius: f32, x: f32, y: f32) -> f32 {
    const SUB: usize = 16;
    let step = 1.0 / SUB as f32;
    let mut area = 0.0;
    for i in 0..SUB {
        let dy = y + (i as f32 + 0.5) * step - cy;
        let h2 = radius * radius - dy * dy;
        if h2 <= 0.0 {
            continue;
        }
        let half = h2.sqrt();
        let left = (cx - half).max(x);
        let right = (cx + half).min(x + 1.0);
        if right > left {
            area += (right - left) * step;
        }
    }
    area.min(1.0)
}

fn bubble_pixels(dp: f32, size: f32) -> Vec<BubblePixel> {
    let size_dev = (size * dp).round().max(2.0);
    let center = size_dev * 0.5;
    let radius = center;
    let inner_radius = (center - dp).max(0.0);
    let margin = dp.ceil() as i16 + 1;
    let last = size_dev.round() as i16 + margin;
    let mut pixels = Vec::new();
    for iy in -margin..=last {
        for ix in -margin..=last {
            let (x, y) = (ix as f32, iy as f32);
            let outer_area = disc_pixel_area(center, center, radius, x, y);
            let inner_area = disc_pixel_area(center, center, inner_radius, x, y);
            let fill = ((inner_area * 255.0).round() as i32).clamp(0, 255);
            let ring = (((outer_area - inner_area) * 255.0).round() as i32).clamp(0, 255 - fill);
            if ring + fill == 0 {
                continue;
            }
            pixels.push(BubblePixel {
                dx: ix,
                dy: iy,
                ring: ring as u8,
                inner: fill as u8,
            });
        }
    }
    pixels
}

/// Paint the category bubble disc with precomputed per-device-pixel coverage, premultiplied so
/// it composites correctly over the (possibly hovered/selected) toolbox row.
fn paint_category_bubble(
    painter: &Painter,
    raster: &mut BubbleRaster,
    rect: Rect,
    fill: Color32,
    border: Color32,
) {
    let dp = painter.pixels_per_point();
    // Chrome rasterizes the CSS circle in device space; snap the border box so every quad lands
    // on exactly one device pixel (the rail is 60px wide, so the box stays integral at DPR 1-3).
    let step = 1.0 / dp;
    let left = (rect.left() * dp).round() * step;
    let top = (rect.top() * dp).round() * step;
    let size = (rect.width() * dp).round() * step;
    let mut mesh = egui::Mesh::default();
    for pixel in raster.pixels(dp, size) {
        let channel = |under: u8, base: u8| -> u8 {
            let mixed = (u32::from(pixel.ring) * u32::from(base)
                + u32::from(pixel.inner) * u32::from(under)
                + 127)
                / 255;
            mixed.min(255) as u8
        };
        let color = Color32::from_rgba_premultiplied(
            channel(fill.r(), border.r()),
            channel(fill.g(), border.g()),
            channel(fill.b(), border.b()),
            (u16::from(pixel.ring) + u16::from(pixel.inner)).min(255) as u8,
        );
        let x0 = left + f32::from(pixel.dx) * step;
        let y0 = top + f32::from(pixel.dy) * step;
        let base = mesh.vertices.len() as u32;
        for (x, y) in [(x0, y0), (x0 + step, y0), (x0 + step, y0 + step), (x0, y0 + step)] {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: pos2(x, y),
                uv: egui::epaint::WHITE_UV,
                color,
            });
        }
        mesh.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    painter.add(egui::Shape::mesh(mesh));
}

impl Editor {
    fn draw_categories(
        &mut self,
        ui: &egui::Ui,
        outer: Rect,
        rect: Rect,
        state: &mut AppState,
        palette: Palette,
        theme: &Theme,
    ) {
        if !rect.is_positive() {
            return;
        }
        let compact = self
            .addon_settings
            .as_deref()
            .map_or(rw_addons::theme::CompactMetrics::NORMAL, |s| s.compact());
        let columns = self
            .addon_settings
            .as_deref()
            .is_some_and(|s| s.enabled("columns"));
        let cp = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
        let (cat_rects, extension) = self.category_rects(rect);
        cp.rect_filled(rect, 0.0, palette.get("toolbox"));
        let inner = cp.with_clip_rect(
            cp.clip_rect()
                .intersect(Rect::from_min_max(rect.min, extension.right_top())),
        );
        let selected = self.selected_category_index().unwrap_or(0);
        // hide-flyout "category click" deselects the category when it closes the palette
        // (`item.setSelected(false)`, scratch-gui/src/addons/addons/hide-flyout/
        // userscript.js:145, 149, 165, 195); `Blockly.Toolbox.Category.prototype.setSelected`
        // only swaps the `categorySelected` class (scratch-blocks/core/toolbox.js:740-742).
        let show_selected = !self.hide_flyout_active || self.flyout_category_selected;
        let pointer = ui.ctx().pointer_hover_pos();
        // While a block is being dragged the toolbox owns the cursor: scratch-blocks adds
        // `.blocklyToolboxDelete` (handdelete) or `.blocklyToolboxGrab` to `.blocklyToolboxDiv`
        // for the whole drag (`core/block_dragger.js:182-187`, `core/css.js:440-446`), so a
        // category row hover must not replace the delete cursor with `pointer`
        // (`core/css.js:1332`). `desired_cursor` already maps that state to NoDrop.
        let dragging = self.drag.is_some();
        let rtl = rw_i18n::is_rtl();
        let bubble = if compact.active {
            compact.toolbox_bubble_size
        } else {
            toolbox::CATEGORY_BUBBLE_SIZE
        };
        for (i, (category, row)) in self
            .flyout
            .categories
            .iter()
            .zip(cat_rects)
            .enumerate()
        {
            if !row.intersects(inner.clip_rect()) {
                continue;
            }
            let hover = pointer.is_some_and(|p| row.contains(p));
            if hover && !dragging {
                // scratch-blocks/core/css.js:1332 (.scratchCategoryMenuItem { cursor: pointer })
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if i == selected && show_selected {
                inner.rect_filled(
                    row,
                    if columns { input::COLUMNS_ITEM_RADIUS } else { 0.0 },
                    palette.get("toolboxSelected"),
                );
            }
            let colors = self
                .addon_settings
                .as_deref()
                .and_then(|settings| settings.block_colors(&category.id, None));
            let label_color = palette.get(if hover { "toolboxHover" } else { "toolboxText" });
            if columns {
                let inset = input::COLUMNS_ITEM_PADDING + bubble * 0.5;
                let center = if rtl {
                    pos2(row.right() - inset, row.center().y)
                } else {
                    pos2(row.left() + inset, row.center().y)
                };
                if let Some(icon_uri) = &category.icon_uri {
                    render::paint_media(
                        &inner,
                        icon_uri,
                        Rect::from_center_size(center, Vec2::splat(bubble)),
                    );
                } else {
                    // `.scratchCategoryItemBubble` (scratch-blocks/core/css.js:1344-1350):
                    // a 1.25rem border box with a 1px border and `border-radius: 100%`.
                    paint_category_bubble(
                        &inner,
                        &mut self.bubble_raster,
                        Rect::from_center_size(center, Vec2::splat(bubble)),
                        colors.map_or(category.color[0], |custom| custom.icon_background),
                        colors.map_or(category.color[1], |custom| custom.icon_border),
                    );
                    if let Some(icon) = self
                        .addon_settings
                        .as_deref()
                        .and_then(|settings| settings.palette_icon(&category.id))
                    {
                        // block-palette-icons/userstyle.css:5-14 covers the bubble inside its 1px border.
                        image(&inner, icon, Rect::from_center_size(center, Vec2::splat(bubble - 2.0)), false);
                    }
                }
                let label_offset =
                    input::COLUMNS_ITEM_PADDING + bubble + input::COLUMNS_BUBBLE_GAP;
                let max_w = (row.width() - label_offset - input::COLUMNS_ITEM_PADDING).max(8.0);
                // blocks/blocks.css:93 sets the label font size in both category layouts.
                let label_layout = rw_theme::text::layout(
                    ui.ctx(),
                    &category.name,
                    toolbox::category_label_style(),
                    rw_theme::text::Overflow::Ellipsis(max_w),
                );
                let label_x = if rtl {
                    row.right() - label_offset - label_layout.size.x
                } else {
                    row.left() + label_offset
                };
                label_layout.paint(
                    &inner,
                    pos2(label_x, row.center().y - label_layout.size.y * 0.5),
                    label_color,
                );
            } else {
                let center = pos2(
                    row.center().x,
                    row.top()
                        + if compact.active {
                            12.0
                        } else {
                            // scratch-blocks/core/css.js:1331,1345-1346 (6px top pad + 20px/2 = 16px)
                            toolbox::CATEGORY_ITEM_PADDING_Y + bubble * 0.5
                        },
                );
                if let Some(icon_uri) = &category.icon_uri {
                    render::paint_media(
                        &inner,
                        icon_uri,
                        Rect::from_center_size(center, Vec2::splat(bubble)),
                    );
                } else {
                    // `.scratchCategoryItemBubble` (scratch-blocks/core/css.js:1344-1350):
                    // a 1.25rem border box with a 1px border and `border-radius: 100%`.
                    paint_category_bubble(
                        &inner,
                        &mut self.bubble_raster,
                        Rect::from_center_size(center, Vec2::splat(bubble)),
                        colors.map_or(category.color[0], |custom| custom.icon_background),
                        colors.map_or(category.color[1], |custom| custom.icon_border),
                    );
                    if let Some(icon) = self
                        .addon_settings
                        .as_deref()
                        .and_then(|settings| settings.palette_icon(&category.id))
                    {
                        // block-palette-icons/userstyle.css:5-14 covers the bubble inside its 1px border.
                        image(&inner, icon, Rect::from_center_size(center, Vec2::splat(bubble - 2.0)), false);
                    }
                }
                let label_style = if compact.active {
                    TextStyle::gui(9.5)
                } else {
                    toolbox::category_label_style()
                };
                let label_layout = rw_theme::text::layout(
                    ui.ctx(),
                    &toolbox::category_label_text(&category.name),
                    label_style,
                    rw_theme::text::Overflow::WrapWord(toolbox::CATEGORY_WIDTH),
                );
                let label_y = if compact.active {
                    (row.top() + 26.0 - label_layout.size.y * 0.5).max(row.top() + 20.0)
                } else {
                    row.top() + toolbox::CATEGORY_LABEL_TOP_OFFSET
                };
                #[cfg(target_arch = "wasm32")]
                if !compact.active {
                    let rect = Rect::from_min_size(
                        pos2(row.left(), label_y),
                        vec2(row.width(), label_layout.size.y),
                    );
                    let background = palette.get(if i == selected {
                        "toolboxSelected"
                    } else {
                        "toolbox"
                    });
                    if browser_text::paint_opaque_label(
                        &inner,
                        rect,
                        &label_layout,
                        label_style,
                        label_color,
                        background,
                        egui::Align::Center,
                    )
                    .is_some()
                    {
                        continue;
                    }
                }
                toolbox::paint_centered_category_label(
                    &inner,
                    center.x,
                    label_y,
                    &label_layout,
                    label_style,
                    label_color,
                );
            }
        }
        if !self.options.show_extension_button {
            return;
        }
        let button = if columns {
            let button = input::columns_button_rect(rect, rtl);
            // blocks/blocks.css:43-61 uses a content box with a bottom border and an
            // inline-end border. The horizontal divider is included in the flyout y offset.
            let border = ui.painter().with_clip_rect(outer);
            let edge_x = if rtl {
                rect.left() - input::COLUMNS_BORDER
            } else {
                rect.right()
            };
            let edge = Rect::from_min_size(
                pos2(edge_x, rect.top()),
                vec2(input::COLUMNS_BORDER, rect.height()),
            );
            border.rect_filled(edge, 0.0, palette.get("toolbox"));
            border.rect_filled(edge, 0.0, theme.ui_black_transparent);
            cp.rect_filled(
                Rect::from_min_max(
                    pos2(rect.left(), rect.bottom() - input::COLUMNS_BORDER),
                    rect.max,
                ),
                0.0,
                theme.ui_black_transparent,
            );
            let hovered = pointer.is_some_and(|p| button.contains(p));
            if hovered {
                cp.rect_filled(button, 4.0, theme.editor_dark_mode.accent);
            }
            cp.rect_stroke(
                button,
                4.0,
                Stroke::new(1.0, theme.editor_dark_mode.border),
                StrokeKind::Inside,
            );
            // The button keeps the built-in borderless button's 2px block padding.
            let icon_center = if rtl { button.right() - 15.0 } else { button.left() + 15.0 };
            let icon_rect = Rect::from_center_size(pos2(icon_center, button.center().y), Vec2::splat(28.0));
            let icon_painter = cp.with_clip_rect(button.intersect(cp.clip_rect()));
            // columns/style.css uses brightness(0.4) on the white extension icon.
            let icon_tint = Color32::from_gray(102);
            let icon = egui::Image::new(rw_theme::gui_asset!("components/gui/icon--extensions.svg"));
            if let Ok(egui::load::TexturePoll::Ready { texture }) =
                icon.load_for_size(ui.ctx(), icon_rect.size())
            {
                icon_painter.image(
                    texture.id,
                    icon_rect,
                    Rect::from_min_max(pos2(if rtl { 1.0 } else { 0.0 }, 0.0), pos2(if rtl { 0.0 } else { 1.0 }, 1.0)),
                    icon_tint,
                );
            }
            let label = rw_i18n::t("gui.gui.addExtension", "Add Extension");
            let (x, align) = if rtl {
                (icon_rect.left(), Align2::RIGHT_CENTER)
            } else {
                (icon_rect.right(), Align2::LEFT_CENTER)
            };
            rw_theme::text::paint_aligned(
                &icon_painter,
                pos2(x, button.center().y),
                align,
                label,
                TextStyle::gui(toolbox::CATEGORY_LABEL_FONT_SIZE),
                // columns/style.css:82,87 and themes/global-styles.css:33-34.
                if hovered {
                    theme.editor_dark_mode.accent_text
                } else {
                    theme.editor_dark_mode.category_menu_text
                },
            );
            button
        } else {
            let (chrome, button, fade) = if compact.active {
                let fade = Rect::from_min_max(
                    extension.left_top() - vec2(0.0, EXTENSION_FADE_HEIGHT),
                    extension.right_top(),
                );
                (cp, extension, fade)
            } else {
                let (button, fade) = extension_button_rects(extension);
                (ui.painter().with_clip_rect(outer), button, fade)
            };
            chrome.rect_filled(button, 0.0, theme.looks_secondary);
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(fade.left_top(), Color32::TRANSPARENT);
            mesh.colored_vertex(fade.right_top(), Color32::TRANSPARENT);
            // scratch-gui/src/components/gui/gui.css:257 (rgba(0, 0, 0, 0.15)).
            mesh.colored_vertex(fade.right_bottom(), Color32::from_black_alpha(38));
            mesh.colored_vertex(fade.left_bottom(), Color32::from_black_alpha(38));
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            chrome.add(egui::Shape::mesh(mesh));
            let ext_icon = if compact.active { 22.0 } else { 28.0 };
            let mut icon_center = extension.center();
            if !compact.active {
                // Inline image baseline in the button's normal line box
                // (scratch-gui/src/components/gui/gui.jsx:405-413, gui.css:263-276).
                let line = rw_theme::text::layout(
                    ui.ctx(),
                    "X",
                    // scratch-gui/src/lib/normalize.css:2 (button inherits the body font).
                    TextStyle::gui(rw_theme::REM),
                    rw_theme::text::Overflow::Visible,
                );
                if let Some(line) = line.lines.first() {
                    icon_center.y -= (line.height - line.baseline) * 0.5;
                }
            }
            image(
                &chrome,
                rw_theme::gui_asset!("components/gui/icon--extensions.svg"),
                Rect::from_center_size(icon_center, Vec2::splat(ext_icon)),
                // scratch-gui/src/components/gui/gui.css:278-280 (scaleX(-1)).
                rtl,
            );
            button
        };
        if self.hide_flyout_active && !columns {
            // reference/scratch-gui/src/components/blocks/blocks.css:43–47, 58–61.
            // The vertical border lies outside the toolbox content and ends at the extension button.
            let x = if rtl { rect.left() - 1.0 } else { rect.right() };
            let band = Rect::from_min_max(pos2(x, rect.top()), pos2(x + 1.0, extension.top()));
            let border = ui.painter().with_clip_rect(outer);
            border.rect_filled(band, 0.0, palette.get("toolbox"));
            border.rect_filled(band, 0.0, theme.ui_black_transparent);
        }
        let hit = if columns { button } else { extension };
        if pointer.is_some_and(|p| hit.contains(p)) && self.drag.is_none() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if ui.input(|input| input.pointer.button_clicked(PointerButton::Primary))
                && ui.rect_contains_pointer(hit)
                && self.field.is_none()
                && self.drag.is_none()
            {
                state.modals.open_library(rw_core::LibraryKind::Extension);
            }
        }
    }

    fn draw_comments(&mut self, ui: &mut egui::Ui, painter: &Painter, view: View, rt: &mut dyn Runtime) {
        let jobs: Vec<(Id, Comment, View, Option<(Rect, Color32)>, bool)> = self
            .workspace
            .comments
            .iter()
            .map(|(id, comment)| {
                let anchor = Self::comment_anchor(comment, &self.layout);
                (id.clone(), comment.clone(), view, anchor, false)
            })
            .collect();
        self.paint_comments(ui, painter, rt, jobs);
    }

    /// Attached comments of a dragged stack ride along with it (scratch-blocks
    /// core/block_dragger.js:135-152,203-204,418-424: `dragIcons_` moves every icon of the dragged
    /// tree, and `ScratchBubble.moveDuringDrag` follows the icon). While a block drags its comments
    /// live in `drag.workspace` and only `drag.layout` is painted, so they are drawn separately —
    /// after the dragged stack, the way `.blocklyBubbleCanvas` sits above `.blocklyBlockCanvas`
    /// (core/workspace_svg.js:430-462).
    fn draw_drag_comments(&mut self, ui: &mut egui::Ui, painter: &Painter, view: View, rt: &mut dyn Runtime) {
        let Some(drag) = self.drag.as_ref() else {
            return;
        };
        // `drag.layout` places the dragged root at the origin while `drag.workspace` comments stay in
        // absolute workspace coordinates, so shift them by `origin_at` into the layout's space and
        // draw them through the same view the dragged stack uses (`render::draw` above passes
        // `view.point(drag.at)` as that view's origin).
        let drag_view = View {
            origin: view.point(drag.at),
            zoom: view.zoom,
        };
        let jobs: Vec<(Id, Comment, View, Option<(Rect, Color32)>, bool)> = drag
            .workspace
            .comments
            .iter()
            .map(|(id, comment)| {
                let mut comment = comment.clone();
                comment.at -= drag.origin_at.to_vec2();
                let anchor = Self::comment_anchor(&comment, &drag.layout);
                (id.clone(), comment, drag_view, anchor, true)
            })
            .collect();
        self.paint_comments(ui, painter, rt, jobs);
    }

    fn paint_comments(
        &mut self,
        ui: &mut egui::Ui,
        painter: &Painter,
        rt: &mut dyn Runtime,
        jobs: Vec<(Id, Comment, View, Option<(Rect, Color32)>, bool)>,
    ) {
        let field_colors = self
            .addon_settings
            .as_deref()
            .and_then(rw_addons::SettingsStore::field_colors);
        let paper = field_colors.map_or(Color32::from_rgb(254, 244, 156), |fc| fc.comment);
        // `.scratchWorkspaceCommentBorder { stroke: #bcA903 }` (scratch-blocks core/css.js:681-684).
        // Only a *workspace* comment uses this; an attached comment's bubble and connector take the
        // parent block's tertiary (`core/scratch_block_comment.js:286-294`).
        let detached_border =
            field_colors.map_or(Color32::from_rgb(188, 169, 3), |fc| fc.comment_border);
        let comment_fg = field_colors.map_or(Color32::BLACK, |fc| fc.comment_text);
        let rtl = rw_i18n::is_rtl();
        let mut commit_edit = false;
        for (id, mut comment, view, anchor, riding) in jobs {
            let pointer = painter.ctx().pointer_interact_pos();
            if !riding {
                match (&self.press, pointer) {
                    (Some(Press::Comment { id: moving, at, .. }), Some(pointer)) if moving == &id => {
                        comment.at += view.world(pointer) - *at;
                    }
                    (
                        Some(Press::ResizeComment {
                            id: resized,
                            at,
                            size,
                        }),
                        Some(pointer),
                    ) if resized == &id => {
                        comment.size = (*size + (view.world(pointer) - *at)).max(vec2(64.0, 54.0));
                    }
                    _ => {}
                }
            }
            let rect = view.rect(input::comment_rect(&comment));
            let header = view.rect(input::comment_header(&comment));
            if !rect.intersects(painter.clip_rect()) {
                continue;
            }
            // An attached comment strokes its bubble and connector with the block's tertiary
            // (`Blockly.ScratchBlockComment.prototype.updateColour`, core/scratch_block_comment.js:286-294
            // -> `ScratchBubble.setColour`, core/scratch_bubble.js:641-649). A free workspace comment
            // keeps the CSS `.scratchWorkspaceCommentBorder` colour.
            let border = anchor.map_or(detached_border, |(_, tertiary)| tertiary);
            if let Some((bounds, _)) = anchor {
                let (from, to) = if rtl {
                    (view.rect(bounds).left_center(), header.right_center())
                } else {
                    (view.rect(bounds).right_center(), header.left_center())
                };
                // `ScratchBubble.LINE_THICKNESS = 1` (core/scratch_bubble.js:124-129), stroked along
                // the bubble's top-bar centre to the icon anchor (core/scratch_bubble.js:610-638).
                painter.line_segment([from, to], Stroke::new(view.zoom, border));
            }
            painter.rect(
                rect,
                4.0 * view.zoom,
                paper,
                Stroke::new(view.zoom, border),
                StrokeKind::Inside,
            );
            painter.rect_filled(header.shrink(view.zoom), 1.0, Color32::from_black_alpha(26));
            let font_px = (16.0 * view.zoom).max(4.0);
            if comment.minimized {
                let label: String = comment
                    .text
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(20)
                    .collect();
                if !label.is_empty() {
                    let clip = header.shrink2(vec2(32.0, 0.0) * view.zoom);
                    let hp = painter.with_clip_rect(painter.clip_rect().intersect(clip));
                    let laid = rw_theme::text::layout(
                        ui.ctx(),
                        &label,
                        TextStyle::gui(font_px),
                        rw_theme::text::Overflow::Ellipsis(clip.width().max(1.0)),
                    );
                    let pos = pos2(
                        clip.center().x - laid.size.x * 0.5,
                        clip.center().y - laid.size.y * 0.5,
                    );
                    laid.paint(&hp, pos, comment_fg);
                }
            }
            let icon_size = Vec2::splat(32.0 * view.zoom);
            let (collapse_rect, delete_rect) = if rtl {
                (
                    Rect::from_min_size(header.right_top() - vec2(icon_size.x, 0.0), icon_size),
                    Rect::from_min_size(header.min, icon_size),
                )
            } else {
                (
                    Rect::from_min_size(header.min, icon_size),
                    Rect::from_min_size(header.right_top() - vec2(icon_size.x, 0.0), icon_size),
                )
            };
            render::paint_media(
                painter,
                if comment.minimized {
                    "comment-arrow-down.svg"
                } else {
                    "comment-arrow-up.svg"
                },
                collapse_rect,
            );
            render::paint_media(painter, "delete-x.svg", delete_rect);
            if !comment.minimized {
                let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max)
                    .shrink(12.0 * view.zoom);
                let is_editing =
                    !riding && self.editing_comment.as_deref() == Some(id.as_str());
                if is_editing
                    && body.is_positive()
                    && let Some(comment_mut) = self.workspace.comments.get_mut(&id)
                {
                    let input_id =
                        WidgetId::unique((&self.instance_key, "comment_inline", &id));
                    let rows = ((body.height() / (font_px * 1.25)).floor() as usize).max(1);
                    let hint = definitions::block_msg_or("COMMENT_TEXT", "Type comment here...")
                        .into_owned();
                    let resp = ui
                        .scope_builder(
                            egui::UiBuilder::new()
                                .max_rect(body)
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                            |ui| {
                                ui.set_clip_rect(painter.clip_rect().intersect(body));
                                ui.add(
                                    rw_theme::TextInput::unframed(
                                        &mut comment_mut.text,
                                        body,
                                        TextStyle::gui(font_px),
                                        comment_fg,
                                    )
                                    .id(input_id)
                                    .multiline_rows(rows)
                                    .hint_text(hint),
                                )
                            },
                        )
                        .inner;
                    if !resp.has_focus() && !ui.ctx().text_edit_focused() {
                        resp.request_focus();
                    }
                    if resp.lost_focus() {
                        commit_edit = true;
                    }
                } else {
                    let body_painter = painter.with_clip_rect(painter.clip_rect().intersect(body));
                    let placeholder =
                        definitions::block_msg_or("COMMENT_TEXT", "Type comment here...");
                    let (body_text, text_color) = if comment.text.is_empty() {
                        (placeholder.as_ref(), comment_fg.gamma_multiply(0.5))
                    } else {
                        (comment.text.as_str(), comment_fg)
                    };
                    let laid = rw_theme::text::layout(
                        ui.ctx(),
                        body_text,
                        TextStyle::gui(font_px),
                        rw_theme::text::Overflow::Wrap(body.width().max(1.0)),
                    );
                    let pos = if rtl {
                        pos2((body.right() - laid.size.x).max(body.left()), body.top())
                    } else {
                        body.min
                    };
                    laid.paint(&body_painter, pos, text_color);
                }
                let corner = rect.right_bottom() - Vec2::splat(2.0 * view.zoom);
                for offset in [5.0, 10.0] {
                    painter.line_segment(
                        [
                            corner - vec2(offset * view.zoom, 0.0),
                            corner - vec2(0.0, offset * view.zoom),
                        ],
                        Stroke::new(view.zoom, Color32::from_gray(136)),
                    );
                }
            }
        }
        if commit_edit {
            self.finish_editing_comment(rt);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn context_menu(
        &mut self,
        ui: &egui::Ui,
        response: &Response,
        workspace: Rect,
        flyout: Rect,
        state: &mut AppState,
        rt: &mut dyn Runtime,
        palette: Palette,
    ) {
        if self.dialog.is_some() || self.field.is_some() || self.drag.is_some() {
            return;
        }
        let rtl = rw_i18n::is_rtl();
        if response.secondary_clicked() {
            let Some(pointer) = ui.ctx().pointer_interact_pos() else {
                return;
            };
            // Scrollbar buttons consume right clicks without opening a menu.
            // scratch-blocks/core/scrollbar.js:704-709,746-751.
            if self.scrollbar_at(workspace, flyout, pointer).is_some() {
                return;
            }
            self.report = None;
            if self.options.show_flyout && self.visible_flyout(flyout).contains(pointer) {
                let world = self.flyout_view(flyout).world(pointer);
                let flyout_viewport = self.viewport(flyout, self.flyout_view(flyout));
                let hit_var = self
                    .flyout
                    .layout
                    .hit_in(world, flyout_viewport)
                    .and_then(|b| {
                        let block = self.flyout.workspace.blocks.get(&b.id)?;
                        (matches!(block.opcode.as_str(), "data_variable" | "data_listcontents")
                            || block.opcode.starts_with("ez_call_"))
                        .then(|| b.id.clone())
                    });
                if let Some(id) = hit_var {
                    self.context_at = world;
                    self.context_block = Some(id);
                    self.context_from_flyout = true;
                } else {
                    self.context_block = None;
                    self.context_from_flyout = false;
                    return;
                }
            } else if workspace.contains(pointer) {
                let world = self.view(workspace).world(pointer);
                let workspace_viewport = self.viewport(workspace, self.view(workspace));
                self.context_at = world;
                self.context_from_flyout = false;
                self.context_block = self
                    .layout
                    .hit_in(world, workspace_viewport)
                    .map(|b| b.id.clone());
                if let Some(id) = &mut self.context_block {
                    let parents = self.workspace.parents();
                    let mut visited = BTreeSet::new();
                    while let Some(block) = self.workspace.blocks.get(id.as_str())
                        && (block.shadow || block.opcode == "procedures_prototype")
                        && visited.insert(id.clone())
                        && let Some(parent) = parents.get(id.as_str())
                    {
                        *id = parent.parent().clone();
                    }
                }
            } else {
                return;
            }
        }
        if self.capture_context.is_none()
            && !response.secondary_clicked()
            && !response.context_menu_opened()
        {
            return;
        }
        let source_ws = if self.context_from_flyout {
            &self.flyout.workspace
        } else {
            &self.workspace
        };
        let block_view = self.context_block.as_ref().and_then(|id| {
            if self.context_from_flyout {
                let block = self.flyout.layout.block(id)?;
                let model_block = self.flyout.workspace.blocks.get(id)?;
                let local = self.context_at - block.at.to_vec2();
                let field = block
                    .measure
                    .fields
                    .iter()
                    .find(|field| field.rect.contains(local))
                    .map(|field| field.arg.name.clone());
                Some(BlockView {
                    id,
                    opcode: &model_block.opcode,
                    position: block.at,
                    screen_rect: self.flyout_view(flyout).rect(block.bounds),
                    field,
                })
            } else {
                let block = self.layout.block(id)?;
                let model_block = self.workspace.blocks.get(id)?;
                let local = self.context_at - block.at.to_vec2();
                let field = block
                    .measure
                    .fields
                    .iter()
                    .find(|field| field.rect.contains(local))
                    .map(|field| field.arg.name.clone());
                Some(BlockView {
                    id,
                    opcode: &model_block.opcode,
                    position: block.at,
                    screen_rect: self.view(workspace).rect(block.bounds),
                    field,
                })
            }
        });
        let mut items = Vec::new();
        if let Some(hooks) = &self.hooks {
            hooks.context_menu(block_view, &mut items);
        }
        use rw_addons::blocks::{BlockAction, Menu};
        let settings = self.addon_settings.clone();
        let block = self
            .context_block
            .as_deref()
            .and_then(|id| source_ws.blocks.get(id));
        let menu = if self.context_from_flyout {
            None
        } else {
            Some(block.map_or(
                Menu::Workspace {
                    has_clipboard: self.clipboard.is_some(),
                },
                |block| Menu::Block {
                    is_shadow: block.shadow,
                    at_root: self
                        .context_block
                        .as_ref()
                        .is_some_and(|id| self.workspace.roots.contains(id)),
                    is_reporter: block.shape(&self.definitions).reporter(),
                },
            ))
        };
        let mut popup = egui::Popup::context_menu(response);
        let menu_colors = (!self.context_from_flyout)
            .then(|| {
                settings
                    .as_deref()
                    .filter(|settings| settings.enabled("editor-colored-context-menus"))
                    .and_then(|s| {
                        let block = self.context_block.as_deref().and_then(|id| self.layout.block(id))?;
                        let text = s
                            .editor_theme3_uncolored_text()
                            .unwrap_or_else(|| palette.get("text"));
                        let hover = if block.measure.quaternary != block.measure.colors[0] {
                            block.measure.quaternary
                        } else {
                            palette.get("contextMenuActiveBackground")
                        };
                        Some((block.measure.colors[0], block.measure.colors[2], text, hover))
                    })
            })
            .flatten();
        if let Some((fill, border, _, _)) = menu_colors {
            popup = popup.frame(
                egui::Frame::popup(ui.style())
                    .fill(fill)
                    .stroke(Stroke::new(1.0, border)),
            );
        }
        let mut chosen = None;
        let mut popup = if let Some(point) = self.capture_context {
            popup.open(true).anchor(point)
        } else {
            popup
        };
        let mut entries: Vec<MenuEntry> = Vec::new();
        let mut next_separator = false;
        let mut push_entry = |enabled: bool, label: String, action: MenuAction, sep: &mut bool| {
            let separator_before = *sep && !entries.is_empty();
            *sep = false;
            entries.push(MenuEntry {
                enabled,
                label,
                action,
                separator_before,
            });
        };
        if let Some(id) = &self.context_block
            && let Some(block) = source_ws.blocks.get(id)
        {
            if !self.context_from_flyout
                && block.attrs.get("deletable").is_none_or(|v| v != "false")
                && block.attrs.get("movable").is_none_or(|v| v != "false")
            {
                let attached = self
                    .workspace
                    .comments
                    .values()
                    .any(|c| c.block.as_ref() == Some(id));
                if !matches!(
                    block.opcode.as_str(),
                    "procedures_prototype" | "procedures_definition"
                ) {
                    push_entry(
                        true,
                        definitions::block_msg_or("DUPLICATE", "Duplicate").into_owned(),
                        MenuAction::Duplicate(id.clone()),
                        &mut next_separator,
                    );
                }
                push_entry(
                    true,
                    if attached {
                        definitions::block_msg_or("REMOVE_COMMENT", "Remove Comment").into_owned()
                    } else {
                        definitions::block_msg_or("ADD_COMMENT", "Add Comment").into_owned()
                    },
                    MenuAction::ToggleComment(id.clone()),
                    &mut next_separator,
                );
                let is_proc_def = block.opcode == "procedures_definition";
                let heal = !is_proc_def;
                // Scratch counts the delete label with the next stack excluded, then overrides
                // the definition's callback to delete the whole stack
                // (core/contextmenu.js:231–248, blocks_vertical/vertical_extensions.js:161–192).
                let del_count = self.workspace.delete_count(id, true);
                let delete_label = if del_count == 1 {
                    definitions::block_msg_or("DELETE_BLOCK", "Delete Block").into_owned()
                } else {
                    definitions::block_msg_or("DELETE_X_BLOCKS", "Delete %1 Blocks")
                        .replace("%1", &del_count.to_string())
                };
                // Keep Delete enabled on `procedures_definition` so clicking shows the PROCEDURE_USED alert.
                let can_delete =
                    is_proc_def || self.can_delete_stack(&self.workspace, id, heal);
                push_entry(
                    can_delete,
                    delete_label,
                    MenuAction::Delete(id.clone()),
                    &mut next_separator,
                );
            }
            if matches!(block.opcode.as_str(), "data_variable" | "data_listcontents")
                && let Some(var_id) = block.fields.values().find_map(|f| f.id.clone())
            {
                let list = block.opcode == "data_listcontents";
                let actual_kind = self
                    .workspace
                    .variables
                    .get(&var_id)
                    .map(|var| var.kind.as_str())
                    .unwrap_or_default();
                let kind = if list {
                    if actual_kind.starts_with("array:") {
                        "array"
                    } else {
                        "list"
                    }
                } else {
                    ""
                };
                next_separator = true;
                if !self.context_from_flyout {
                    let mut vars: Vec<_> = self
                        .workspace
                        .variables
                        .iter()
                        .filter(|(vid, v)| {
                            toolbox::variable_kind_matches(&v.kind, kind) && *vid != &var_id
                        })
                        .collect();
                    vars.sort_by(|(_, a), (_, b)| {
                        toolbox::compare_var_names(a.cloud, &a.name, b.cloud, &b.name)
                    });
                    for (vid, v) in vars {
                        push_entry(
                            true,
                            v.name.clone(),
                            MenuAction::SwitchVariable(id.clone(), vid.clone(), v.name.clone()),
                            &mut next_separator,
                        );
                    }
                    next_separator = true;
                }
                let var_info = self.workspace.variables.get(&var_id);
                let var_name = var_info.map(|v| v.name.as_str()).unwrap_or_default();
                let swap_enabled = settings
                    .as_deref()
                    .is_some_and(|s| s.enabled("swap-local-global"));
                let is_stage = state.editing().is_some_and(|t| t.is_stage);
                let rename_label = if swap_enabled {
                    if list {
                        rw_i18n::addon_msg_or("swap-local-global/edit-list-header", "Edit list")
                            .to_owned()
                    } else {
                        rw_i18n::addon_msg_or(
                            "swap-local-global/edit-variable-header",
                            "Edit variable",
                        )
                        .to_owned()
                    }
                } else if list {
                    definitions::block_msg_or("RENAME_LIST", "Rename list").into_owned()
                } else {
                    definitions::block_msg_or("RENAME_VARIABLE", "Rename variable").into_owned()
                };
                let delete_label = if list {
                    definitions::block_msg_or("DELETE_LIST", "Delete the \"%1\" list")
                        .replace("%1", var_name)
                } else {
                    definitions::block_msg_or("DELETE_VARIABLE", "Delete the \"%1\" variable")
                        .replace("%1", var_name)
                };
                push_entry(
                    true,
                    rename_label,
                    MenuAction::Rename(var_id.clone()),
                    &mut next_separator,
                );
                if swap_enabled
                    && !is_stage
                    && let Some(var) = var_info
                    && !var.cloud
                {
                    let convert_label = if var.local {
                        rw_i18n::addon_msg_or(
                            "swap-local-global/to-global",
                            "Convert to \"For all sprites\"",
                        )
                        .to_owned()
                    } else {
                        rw_i18n::addon_msg_or(
                            "swap-local-global/to-local",
                            "Convert to \"For this sprite only\"",
                        )
                        .to_owned()
                    };
                    push_entry(
                        true,
                        convert_label,
                        MenuAction::ConvertVariable(var_id.clone()),
                        &mut next_separator,
                    );
                }
                push_entry(
                    true,
                    delete_label,
                    MenuAction::DeleteVariable(var_id),
                    &mut next_separator,
                );
            }
            if !self.context_from_flyout
                && matches!(
                    block.opcode.as_str(),
                    "procedures_definition" | "procedures_call"
                )
                // scratch-gui addons/api.js:521-523 sets `customContextMenu = null` on addon
                // blocks, so they get no Edit entry (and no procedure editor).
                && !(block.opcode == "procedures_call"
                    && rw_addons::debugger::addon_blocks_active(ui.ctx())
                    && block
                        .mutation
                        .as_ref()
                        .and_then(|m| m.attr("proccode"))
                        .is_some_and(rw_addons::debugger::is_addon_block))
            {
                push_entry(
                    true,
                    definitions::block_msg_or("EDIT_PROCEDURE", "Edit").into_owned(),
                    MenuAction::EditProcedure(id.clone()),
                    &mut next_separator,
                );
            }
            if !self.context_from_flyout
                && block.opcode == "procedures_call"
                && (state.procedure_returns_enabled
                    || block
                        .mutation
                        .as_ref()
                        .and_then(|m| m.attr("return"))
                        .is_some())
            {
                let is_reporter = block
                    .mutation
                    .as_ref()
                    .and_then(|m| m.attr("return"))
                    .is_some();
                let label = if is_reporter {
                    definitions::block_msg_or("PROCEDURES_TO_STATEMENT", "Change To Stacked Block")
                        .into_owned()
                } else {
                    definitions::block_msg_or("PROCEDURES_TO_REPORTER", "Change To Reporter")
                        .into_owned()
                };
                push_entry(
                    true,
                    label,
                    MenuAction::ToggleProcedureReturn(id.clone()),
                    &mut next_separator,
                );
            }
            if !self.context_from_flyout
                && block.opcode == "procedures_call"
                && settings
                    .as_deref()
                    .is_some_and(|s| s.enabled("jump-to-def"))
            {
                push_entry(
                    true,
                    "Jump to definition".into(),
                    MenuAction::JumpToDefinition(id.clone()),
                    &mut next_separator,
                );
            }
        } else {
            if !self.external_history {
                push_entry(
                    !self.history.undo.is_empty(),
                    definitions::block_msg_or("UNDO", "Undo").into_owned(),
                    MenuAction::Undo,
                    &mut next_separator,
                );
                push_entry(
                    !self.history.redo.is_empty(),
                    definitions::block_msg_or("REDO", "Redo").into_owned(),
                    MenuAction::Redo,
                    &mut next_separator,
                );
            }
            let use_clean_plus = settings.as_deref().is_some_and(|s| {
                s.enabled("editor-devtools")
                    && s.bool_setting("editor-devtools", "enableCleanUpPlus")
            });
            let clean_label = if use_clean_plus {
                // addons/editor-devtools/DevTools.js:51 (blockly.Msg.CLEAN_UP = this.m("clean-plus"))
                rw_i18n::addon_msg_or("editor-devtools/clean-plus", "Clean up Blocks +").to_owned()
            } else {
                definitions::block_msg_or("CLEAN_UP", "Clean up Blocks").into_owned()
            };
            let clean_action = if use_clean_plus {
                MenuAction::BlockAddon(BlockAction::CleanUpPlus)
            } else {
                MenuAction::Cleanup
            };
            push_entry(
                // scratch-blocks core/contextmenu.js:358-363: clean up needs more than one top
                // block (`numTopBlocks > 1`), not merely one block anywhere.
                self.workspace.roots.len() > 1,
                clean_label,
                clean_action,
                &mut next_separator,
            );
            push_entry(
                true,
                definitions::block_msg_or("ADD_COMMENT", "Add Comment").into_owned(),
                MenuAction::Comment,
                &mut next_separator,
            );
            let count = self.block_count();
            // scratch-blocks core/workspace_svg.js:1610: only one block is "Delete Block"; zero
            // blocks still reads "Delete 0 Blocks".
            let label = if count == 1 {
                definitions::block_msg_or("DELETE_BLOCK", "Delete Block").into_owned()
            } else {
                definitions::block_msg_or("DELETE_X_BLOCKS", "Delete %1 Blocks")
                    .replace("%1", &count.to_string())
            };
            push_entry(count > 0, label, MenuAction::DeleteAll, &mut next_separator);
        }
        if let (Some(settings), Some(menu)) = (settings.as_deref(), menu) {
            if let Some(block) = block.filter(|block| !block.shadow) {
                let mut switches: Vec<rw_addons::switches::BlockSwitch> = Vec::new();
                if matches!(
                    block.opcode.as_str(),
                    "argument_reporter_string_number" | "argument_reporter_boolean"
                ) {
                    let current = block
                        .fields
                        .get("VALUE")
                        .map(|f| f.text.as_str())
                        .unwrap_or_default();
                    let want_bool = block.opcode == "argument_reporter_boolean";
                    let def_only = settings.string_setting("block-switching", "customargsmode")
                        != "all";
                    let enclosing_def = if def_only {
                        self.context_block.as_deref().and_then(|start| {
                            let parents = self.workspace.parents();
                            let mut cur = start;
                            let mut seen = BTreeSet::new();
                            while seen.insert(cur) {
                                if self
                                    .workspace
                                    .blocks
                                    .get(cur)
                                    .is_some_and(|b| b.opcode == "procedures_definition")
                                {
                                    return Some(cur.to_owned());
                                }
                                let Some(parent) = parents.get(cur) else {
                                    break;
                                };
                                cur = parent.parent().as_str();
                            }
                            None
                        })
                    } else {
                        None
                    };
                    let mut arg_names: Vec<String> = Vec::new();
                    for (bid, b) in &self.workspace.blocks {
                        if b.opcode != "procedures_definition" {
                            continue;
                        }
                        if def_only && enclosing_def.as_deref() != Some(bid.as_str()) {
                            continue;
                        }
                        let Some(proto_id) = b.inputs.get("custom_block").and_then(|i| i.visible())
                        else {
                            continue;
                        };
                        let Some(proto) = self.workspace.blocks.get(proto_id) else {
                            continue;
                        };
                        let Some(mutation) = proto.mutation.as_ref() else {
                            continue;
                        };
                        let code = mutation.attr("proccode").unwrap_or_default();
                        let names: Vec<String> = mutation
                            .attr("argumentnames")
                            .and_then(|s| serde_json::from_str(s).ok())
                            .unwrap_or_default();
                        let mut name_iter = names.into_iter();
                        for part in model::parse_proccode(code) {
                            if let model::ProcPart::Arg(kind) = part
                                && let Some(name) = name_iter.next()
                                && (kind == 'b') == want_bool
                            {
                                arg_names.push(name);
                            }
                        }
                    }
                    let arg_refs: Vec<&str> = arg_names.iter().map(String::as_str).collect();
                    switches.extend(settings.argument_switches(current, arg_refs));
                } else {
                    let procedure = block
                        .mutation
                        .as_ref()
                        .and_then(|mutation| mutation.attr("proccode"));
                    switches.extend(settings.block_switches(&block.opcode, procedure).cloned());
                }
                if !switches.is_empty() {
                    next_separator = true;
                }
                for rule in switches {
                    let label = self.switch_label(&rule, &block.opcode);
                    push_entry(true, label, MenuAction::Switch(rule), &mut next_separator);
                }
            }
            let addon_actions: Vec<_> = settings
                .block_menu(menu)
                .into_iter()
                .filter(|action| !matches!(action, BlockAction::RenameMessage))
                .collect();
            if !addon_actions.is_empty() {
                next_separator = true;
            }
            for action in addon_actions {
                // `addons/api.js:589-595` draws `item.separator` as a border above the item.
                // Upstream separators: the first blocks2image export, editor-devtools' Make
                // Space / Paste and Copy All (`DevTools.js:88,95,103`).
                if matches!(
                    action,
                    BlockAction::ExportAllSvg
                        | BlockAction::ExportSelectedSvg
                        | BlockAction::MakeSpace
                        | BlockAction::Paste
                        | BlockAction::CopyAll
                ) {
                    next_separator = true;
                }
                let enabled = match action {
                    BlockAction::Paste => self.clipboard.is_some(),
                    BlockAction::ExportAllSvg | BlockAction::ExportAllPng => self.block_count() > 0,
                    _ => true,
                };
                push_entry(
                    enabled,
                    action.label().to_owned(),
                    MenuAction::BlockAddon(action),
                    &mut next_separator,
                );
            }
        }
        if !items.is_empty() {
            next_separator = true;
        }
        for item in items {
            push_entry(
                item.enabled,
                item.label,
                MenuAction::Addon(item.id),
                &mut next_separator,
            );
        }
        let text_style = TextStyle::gui(13.0);
        // scratch-blocks core/css.js:1097-1104: `.goog-menuitem` is
        // `padding: 4px 7em 4px 28px` around a `.goog-menuitem-content` line box
        // (core/css.js:1144-1148), so a row is 8px plus that line box. The box is the font's
        // `line-height: normal`, and a CJK fallback (Japanese etc.) is taller than Helvetica's
        // 15px at 13px, so TurboWarp's Japanese menu rows are spaced further apart than English.
        let layouts: Vec<_> = entries
            .iter()
            .map(|e| {
                rw_theme::text::layout(
                    ui.ctx(),
                    &e.label,
                    text_style,
                    rw_theme::text::Overflow::Visible,
                )
            })
            .collect();
        // The English row is exactly 23px (8px padding + Helvetica's 15px line box at 13px), the
        // pitch the canonical capture shows; keep that as a floor so measurement noise cannot move
        // it, while a taller CJK fallback line box grows the row the way the reference does.
        let row_heights: Vec<f32> = layouts
            .iter()
            .map(|l| (8.0 + l.size.y).max(23.0))
            .collect();
        let width = layouts
            .iter()
            .map(|l| l.size.x)
            .fold(0.0_f32, f32::max)
            + 28.0
            + 91.0;
        // scratch-blocks flips a menu that would leave the viewport to `anchor.top -
        // widgetSize.height` (scratch-blocks/core/widgetdiv.js:332-344), where Closure's
        // `getSize` measures the content box and therefore excludes the 1px border: the flipped
        // border box sits 2px lower than egui's border-box flip.
        let menu_height = 8.0
            + 2.0
            + row_heights
                .iter()
                .zip(&entries)
                .map(|(height, e)| height + if e.separator_before { 9.0 } else { 0.0 })
                .sum::<f32>();
        if !self.context_from_flyout
            && self.capture_context.is_none()
            && !entries.is_empty()
        {
            let anchor = self.view(workspace).point(self.context_at);
            let screen = ui.ctx().content_rect();
            if anchor.y + (menu_height - 2.0) >= screen.bottom() {
                // `widgetSize` is the content box, so the clamp uses `width - 2`.
                let content_width = width - 2.0;
                let left = if rtl {
                    (anchor.x - content_width)
                        .max(screen.left())
                        .min(screen.right() - content_width)
                } else {
                    anchor
                        .x
                        .min(screen.right() - content_width)
                        .max(screen.left())
                };
                popup = popup
                    .at_position(pos2(
                        left,
                        (anchor.y - (menu_height - 2.0)).max(screen.top()),
                    ))
                    .align(egui::RectAlign::BOTTOM_START)
                    .align_alternatives(&[]);
            }
        }
        let (menu_fill, menu_border, menu_hover) = menu_colors.map_or_else(
            || {
                (
                    palette.get("contextMenuBackground"),
                    palette.get("contextMenuBorder"),
                    palette.get("contextMenuActiveBackground"),
                )
            },
            |(fill, border, _, hover)| (fill, border, hover),
        );
        let frame = Frame::NONE
            .inner_margin(Margin::symmetric(0, 4))
            .fill(menu_fill)
            .corner_radius(4)
            .stroke(Stroke::new(1.0, menu_border));
        // The two canonical captures show Chromium giving the workspace menu LCD coverage but the
        // menu opened on a block plain grayscale coverage (the block sits on a composited
        // `.blocklyBlockCanvas` layer, `scratch-blocks/core/css.js:559-561`), so only the
        // workspace-background menu uses the browser's LCD tile painter below.
        #[cfg(target_arch = "wasm32")]
        let lcd_text = self.context_block.is_none();
        popup.frame(frame).width(width).show(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for (row_height, (item, text_layout)) in
                row_heights.into_iter().zip(entries.into_iter().zip(layouts))
            {
                if item.separator_before {
                    let (sep_rect, _) = ui.allocate_exact_size(vec2(width, 9.0), Sense::hover());
                    ui.painter().hline(
                        sep_rect.x_range(),
                        sep_rect.center().y,
                        Stroke::new(1.0, Color32::from_black_alpha(38)),
                    );
                }
                let (rect, response) = ui.allocate_exact_size(
                    vec2(width, row_height),
                    if item.enabled {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                );
                if item.enabled && (response.hovered() || response.has_focus()) {
                    ui.painter().rect_filled(rect, 0.0, menu_hover);
                }
                let text_color = if let Some((_, _, fg, _)) = menu_colors {
                    if item.enabled {
                        fg
                    } else {
                        fg.gamma_multiply(0.55)
                    }
                } else {
                    palette.get(if item.enabled {
                        "contextMenuForeground"
                    } else {
                        "contextMenuDisabledForeground"
                    })
                };
                // `.goog-menuitem` is HTML text (`scratch-blocks/core/css.js:1097-1104`), so Chromium
                // paints it with LCD coverage over the opaque `.goog-menu` background. Paint it on an
                // opaque tile so the browser rasterizer matches; the grayscale painter is the
                // fallback on native and on translucent addon themes.
                let text_left = if rtl {
                    rect.right() - 28.0 - text_layout.size.x
                } else {
                    rect.left() + 28.0
                };
                let text_rect = Rect::from_min_size(
                    pos2(text_left, rect.center().y - text_layout.size.y / 2.0),
                    text_layout.size,
                );
                #[cfg(target_arch = "wasm32")]
                let painted = {
                    if !lcd_text {
                        false
                    } else {
                        // Keep the anchor edge fixed and pad the far edge by one device pixel so a
                        // glyph with a negative side bearing is not clipped by the tile.
                        let tile_rect = if rtl {
                            Rect::from_min_max(
                                text_rect.min - vec2(1.0, 0.0),
                                text_rect.max + vec2(0.0, 1.0),
                            )
                        } else {
                            Rect::from_min_max(text_rect.min, text_rect.max + vec2(1.0, 1.0))
                        };
                        browser_text::paint_opaque_label(
                            ui.painter(),
                            tile_rect,
                            &text_layout,
                            text_style,
                            text_color,
                            if item.enabled && (response.hovered() || response.has_focus()) {
                                menu_hover
                            } else {
                                menu_fill
                            },
                            if rtl { egui::Align::Max } else { egui::Align::Min },
                        )
                        .is_some()
                    }
                };
                #[cfg(not(target_arch = "wasm32"))]
                let painted = false;
                if !painted {
                    text_layout.paint(ui.painter(), text_rect.min, text_color);
                }
                if response.clicked() {
                    chosen = Some(item.action);
                    ui.close();
                }
            }
        });
        match chosen {
            Some(MenuAction::Duplicate(id)) => {
                let touch = ui.input(|input| {
                    input.any_touches()
                        || input
                            .events
                            .iter()
                            .any(|event| matches!(event, egui::Event::Touch { .. }))
                });
                let is_stage = state.editing().is_some_and(|t| t.is_stage);
                if let Some(block_at) = self.layout.block(&id).map(|b| b.at) {
                    let source = self.workspace.duplicate_source(&id);
                    if touch {
                        // scratch-blocks core/scratch_blocks_utils.js:214–217
                        let offset = if rtl {
                            vec2(-100.0, 100.0)
                        } else {
                            vec2(100.0, 100.0)
                        };
                        self.paste_blocks(&source, &id, block_at + offset, true, is_stage, rt);
                    } else {
                        let mut floating = Workspace::default();
                        if let Some(root) =
                            floating.import(&source, &id, Pos2::ZERO, true, || self.new_id())
                        {
                            // Keep comments in absolute workspace coordinates, matching a stack
                            // stolen from the workspace, so `draw_comments` shifts both the same way.
                            for comment in floating.comments.values_mut() {
                                comment.at += block_at.to_vec2();
                            }
                            let drag_layout = Layout::build(
                                ui.ctx(),
                                &floating,
                                &self.definitions,
                                palette,
                                Some(rw_addons::theme::StackAppearance::Dragging),
                                |b, a| toolbox::menu_options(&self.workspace, state, b, a),
                            );
                            let pointer = ui
                                .ctx()
                                .pointer_interact_pos()
                                .unwrap_or_else(|| self.view(workspace).point(block_at));
                            let at = self.view(workspace).world(pointer) - vec2(12.0, 12.0);
                            self.field = None;
                            let before = self.workspace.clone();
                            let deletable = self.can_delete_stack(&before, &root, false);
                            let procedure_blocked =
                                self.is_procedure_blocked(&before, &root, false);
                            self.drag = Some(Drag {
                                root,
                                workspace: floating,
                                layout: drag_layout,
                                before: Some(before),
                                patch: None,
                                deletable,
                                procedure_blocked,
                                offset: vec2(12.0, 12.0),
                                at,
                                origin_at: block_at,
                                hidden_script: None,
                                click_to_drop: true,
                                snap: None,
                                preview: None,
                            });
                        }
                    }
                }
            }
            Some(MenuAction::Delete(id)) => {
                let heal = !self
                    .workspace
                    .blocks
                    .get(&id)
                    .is_some_and(|b| b.opcode == "procedures_definition");
                self.remove_block(&id, heal, rt);
            }
            Some(MenuAction::ToggleComment(id)) => {
                if let Some(existing) = self
                    .workspace
                    .comments
                    .iter()
                    .find(|(_, c)| c.block.as_ref() == Some(&id))
                    .map(|(id, _)| id.clone())
                {
                    let before = self.workspace.clone();
                    self.workspace.comments.remove(&existing);
                    self.finish(before, rt);
                } else {
                    let at = if rtl {
                        self.layout
                            .block(&id)
                            .map_or(self.context_at, |b| b.bounds.left_top())
                            - vec2(224.0, 0.0)
                    } else {
                        self.layout
                            .block(&id)
                            .map_or(self.context_at, |b| b.bounds.right_top())
                            + vec2(24.0, 0.0)
                    };
                    self.add_comment(at, Some(id), rt);
                }
            }
            Some(MenuAction::Comment) => self.add_comment(self.context_at, None, rt),
            Some(MenuAction::Cleanup) => {
                let old = self.workspace.clone();
                let mut roots: Vec<Id> = self
                    .workspace
                    .roots
                    .iter()
                    .filter(|id| old.blocks.contains_key(*id))
                    .cloned()
                    .collect();
                roots.sort_by(|a, b| {
                    let ay = old.blocks.get(a).map_or(0.0, |bl| bl.at.y);
                    let by = old.blocks.get(b).map_or(0.0, |bl| bl.at.y);
                    ay.total_cmp(&by)
                });
                let mut y = 0.0;
                for id in roots {
                    let Some(script) = self.layout.scripts.iter().find(|s| s.root == id) else {
                        continue;
                    };
                    let Some(block_at) = old.blocks.get(&id).map(|b| b.at) else {
                        continue;
                    };
                    let top_overshoot = (block_at.y - script.bounds.min.y).max(0.0);
                    let next_at = pos2(0.0, y + top_overshoot);
                    let delta = next_at - block_at;
                    let desc: BTreeSet<Id> = self
                        .workspace
                        .descendants(&id)
                        .into_iter()
                        .map(str::to_owned)
                        .collect();
                    for comment in self.workspace.comments.values_mut() {
                        if comment.block.as_deref().is_some_and(|bid| desc.contains(bid)) {
                            comment.at += delta;
                        }
                    }
                    if let Some(root_block) = self.workspace.blocks.get_mut(&id) {
                        root_block.at = next_at;
                    }
                    y += script.bounds.height() + 40.0;
                }
                self.finish(old, rt);
            }
            Some(MenuAction::Undo) => self.history(false, rt),
            Some(MenuAction::Redo) => self.history(true, rt),
            Some(MenuAction::DeleteAll) => {
                // scratch-blocks `core/workspace_svg.js:1610-1626`: fewer than two blocks deletes
                // immediately, two or more asks `Blockly.confirm` — which is the browser's own
                // `window.confirm()` (`core/blockly.js:383-385`).
                if self.block_count() < 2 {
                    self.submit_dialog(&Dialog::DeleteAll, state, rt);
                } else {
                    let message =
                        definitions::block_msg_or("DELETE_ALL_BLOCKS", "Delete all %1 blocks?")
                            .replace("%1", &self.block_count().to_string());
                    match rw_addons::blocks::confirm(&message) {
                        Some(true) => {
                            self.submit_dialog(&Dialog::DeleteAll, state, rt);
                        }
                        Some(false) => {}
                        None => self.dialog = Some(Dialog::DeleteAll),
                    }
                }
            }
            Some(MenuAction::Rename(id)) => self.rename_dialog(id),
            Some(MenuAction::ConvertVariable(id)) => {
                if let Some(var) = self.workspace.variables.get(&id).cloned() {
                    let next_local = !var.local;
                    let status = rw_addons::blocks::convert_variable_in_vm(
                        self.target.as_deref(),
                        &id,
                        &var.name,
                        &var.kind,
                        next_local,
                        var.cloud && !next_local,
                    );
                    match status.as_deref() {
                        Some("ok") | Some("noop") => {
                            if let Some(v) = self.workspace.variables.get_mut(&id) {
                                v.local = next_local;
                                if next_local {
                                    v.cloud = false;
                                }
                            }
                            self.flyout_dirty = true;
                            self.layout_dirty = true;
                        }
                        Some(rejected) => {
                            if let Some(message) =
                                rw_addons::blocks::convert_variable_error(rejected)
                            {
                                self.pending_alerts.push(message);
                            }
                        }
                        None => {}
                    }
                }
            }
            Some(MenuAction::DeleteVariable(id)) => {
                self.request_delete_variable(id, state, rt);
            }
            Some(MenuAction::SwitchVariable(block_id, var_id, var_name)) => {
                let before = self.workspace.clone();
                if let Some(block) = self.workspace.blocks.get_mut(&block_id) {
                    let field_key = if block.opcode == "data_listcontents" {
                        "LIST"
                    } else {
                        "VARIABLE"
                    };
                    if let Some(field) = block.fields.get_mut(field_key) {
                        field.id = Some(var_id);
                        field.text = var_name;
                    }
                }
                self.finish(before, rt);
            }
            Some(MenuAction::EditProcedure(id)) => {
                if let Some(block) = self.workspace.blocks.get(&id) {
                    let mutation = if block.opcode == "procedures_definition" {
                        block
                            .inputs
                            .get("custom_block")
                            .and_then(|i| i.visible())
                            .and_then(|pid| self.workspace.blocks.get(pid))
                            .and_then(|proto| proto.mutation.as_ref())
                    } else {
                        let code = block.mutation.as_ref().and_then(|m| m.attr("proccode"));
                        self.workspace
                            .blocks
                            .values()
                            .filter(|b| b.opcode == "procedures_prototype")
                            .filter_map(|b| b.mutation.as_ref())
                            .find(|m| m.attr("proccode") == code)
                    };
                    if let Some(mutation) = mutation {
                        self.dialog =
                            Some(Dialog::Procedure(Procedure::from_mutation(mutation)));
                    }
                }
            }
            Some(MenuAction::ToggleProcedureReturn(id)) => {
                let before = self.workspace.clone();
                let at = self
                    .layout
                    .block(&id)
                    .map_or(self.context_at, |b| b.at);
                let becoming_reporter = self
                    .workspace
                    .blocks
                    .get(&id)
                    .and_then(|b| b.mutation.as_ref())
                    .and_then(|m| m.attr("return"))
                    .is_none();
                if becoming_reporter {
                    if let Some(next) = self
                        .workspace
                        .blocks
                        .get(&id)
                        .and_then(|b| b.next.clone())
                    {
                        let next_at = self
                            .layout
                            .block(&next)
                            .map_or(at + vec2(0.0, 48.0), |b| b.at);
                        self.workspace.detach(&next, next_at);
                    }
                    if self.workspace.parent_of(&id).is_some() {
                        self.workspace.detach(&id, at);
                    }
                } else if self.workspace.parent_of(&id).is_some() {
                    self.workspace.detach(&id, at);
                }
                if let Some(block) = self.workspace.blocks.get_mut(&id) {
                    let mutation = block
                        .mutation
                        .get_or_insert_with(|| Xml::new("mutation"));
                    if becoming_reporter {
                        mutation.attrs.insert("return".into(), "1".into());
                    } else {
                        mutation.attrs.remove("return");
                    }
                }
                self.finish(before, rt);
            }
            Some(MenuAction::JumpToDefinition(id)) => {
                self.jump_to_definition_of(&id);
            }
            Some(MenuAction::BlockAddon(action)) => {
                match action {
                    BlockAction::Paste => {
                        if let Some((source, cid, orig, include_next)) = self.clipboard.take() {
                            let is_stage = state.editing().is_some_and(|t| t.is_stage);
                            let paste_at = self
                                .addon_settings
                                .as_deref()
                                .map_or(self.context_at, |s| s.snap_script(self.context_at));
                            self.paste_blocks(
                                &source,
                                &cid,
                                paste_at,
                                include_next,
                                is_stage,
                                rt,
                            );
                            self.clipboard = Some((source, cid, orig, include_next));
                        }
                    }
                    BlockAction::CleanUpPlus => self.cleanup_plus(None, rt),
                    BlockAction::MakeSpace => {
                        self.cleanup_plus(self.context_block.clone().as_deref(), rt)
                    }
                    BlockAction::CopyAll | BlockAction::CopyBlock | BlockAction::CutBlock => {
                        if let Some(id) = self.context_block.clone() {
                            let at = self
                                .layout
                                .block(&id)
                                .map_or(self.context_at, |block| block.at);
                            self.clipboard = Some((
                                self.workspace.clone(),
                                id.clone(),
                                at,
                                action == BlockAction::CopyAll,
                            ));
                            if action == BlockAction::CutBlock {
                                self.remove_block(&id, true, rt);
                            }
                        }
                    }
                    BlockAction::CopyReporter => {
                        if let Some(id) = self.context_block.clone() {
                            self.pending_copy_report = Some(id.clone());
                            send(
                                rt,
                                json!({"type":"ui","element":"stackclick","blockId":id}),
                            );
                        }
                    }
                    BlockAction::ExportAllSvg | BlockAction::ExportAllPng => {
                        let bold = self.layout.text.weight == Weight::Bold;
                        let shadow = self.layout.text.shadow;
                        let svg = export::workspace_svg(&self.layout, bold, shadow);
                        rw_addons::blocks::download_blocks_image(
                            &svg,
                            action == BlockAction::ExportAllPng,
                        );
                    }
                    BlockAction::ExportSelectedSvg | BlockAction::ExportSelectedPng => {
                        if let Some(id) = self.context_block.as_deref()
                            && let Some(idx) = self.layout.script_index_of(id)
                            && let Some(script) = self.layout.scripts.get(idx)
                        {
                            let bold = self.layout.text.weight == Weight::Bold;
                            let shadow = self.layout.text.shadow;
                            let svg = export::script_svg(script, bold, shadow);
                            rw_addons::blocks::download_blocks_image(
                                &svg,
                                action == BlockAction::ExportSelectedPng,
                            );
                        }
                    }
                    BlockAction::RenameMessage => {}
                }
            }
            Some(MenuAction::Switch(rule)) => {
                if let Some(id) = self.context_block.clone() {
                    self.switch_block(&id, &rule, rt);
                }
            }
            Some(MenuAction::Addon(id)) => self.addon_actions.push(AddonAction {
                id,
                block_id: self.context_block.clone(),
                position: self.context_at,
            }),
            None => {}
        }
    }

    /// `Blockly.VariableMap.deleteVariableById` (`scratch-blocks/core/variable_map.js:243-269`):
    /// more than one use asks `Blockly.confirm`, i.e. the browser's native `window.confirm()`;
    /// a single use deletes straight away.
    fn request_delete_variable(&mut self, id: Id, state: &AppState, rt: &mut dyn Runtime) {
        let uses = self.count_variable_uses(&id);
        if uses <= 1 {
            self.submit_dialog(&Dialog::DeleteVariable(id), state, rt);
            return;
        }
        // Lists share the variable message: upstream has no `DELETE_LIST_CONFIRMATION`.
        let name = self
            .workspace
            .variables
            .get(&id)
            .map_or_else(String::new, |v| v.name.clone());
        let message = definitions::block_msg_or(
            "DELETE_VARIABLE_CONFIRMATION",
            "Delete %1 uses of the \"%2\" variable?",
        )
        .replace("%1", &uses.to_string())
        .replace("%2", &name);
        match rw_addons::blocks::confirm(&message) {
            Some(true) => {
                self.submit_dialog(&Dialog::DeleteVariable(id), state, rt);
            }
            Some(false) => {}
            // Native has no `window.confirm()`: fall back to the in-page dialog.
            None => self.dialog = Some(Dialog::DeleteVariable(id)),
        }
    }

    /// Menu text for a block-switching option, matching `block-switching/userscript.js:1009`:
    /// the addon string when the rule names one, otherwise the target opcode's addon string, and
    /// only then the scratch-blocks definition text.
    fn switch_label(&self, rule: &rw_addons::switches::BlockSwitch, opcode: &str) -> String {
        if let Some(key) = rule.msg_key.as_deref() {
            return rw_i18n::addon_msg_or(key, rule.msg.as_deref().unwrap_or("")).to_owned();
        }
        if let Some(msg) = rule.msg.clone() {
            return msg;
        }
        let target_opcode = rule.opcode.as_deref().unwrap_or(opcode);
        let raw = definitions::definition(&self.definitions, target_opcode)
            .and_then(|definition| definition.rows.first())
            .map(|(row_msg, _, _)| definitions::message(row_msg).into_owned())
            .unwrap_or_else(|| target_opcode.replace('_', " "));
        let fallback = Self::clean_switch_label(&raw);
        let key = format!("block-switching/{target_opcode}");
        rw_i18n::addon_msg_or(&key, &fallback).to_owned()
    }

    /// Where an attached comment's connector line ends and which colour it strokes with.
    ///
    /// `ScratchBlockComment.updateColour` gives the bubble the parent block's
    /// `getColourTertiary()` (scratch-blocks core/scratch_block_comment.js:286-294,
    /// core/scratch_bubble.js:641-649), and the line runs from the bubble's top-bar centre to the
    /// comment icon on the block (core/scratch_bubble.js:610-638; core/scratch_block_comment.js:180-200
    /// puts that icon at the block's right edge, centred in its first row). A comment with no block,
    /// or whose block is not laid out, is a detached workspace comment: `None`.
    pub(super) fn comment_anchor(comment: &Comment, layout: &Layout) -> Option<(Rect, Color32)> {
        let block = comment.block.as_ref().and_then(|id| layout.block(id))?;
        Some((block.bounds, block.tertiary))
    }

    fn clean_switch_label(raw: &str) -> String {
        let mut out = String::with_capacity(raw.len());
        let bytes = raw.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%'
                && i + 1 < bytes.len()
                && bytes[i + 1].is_ascii_digit()
            {
                i += 2;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                continue;
            }
            if let Some(ch) = raw[i..].chars().next() {
                out.push(ch);
                i += ch.len_utf8();
            } else {
                break;
            }
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn count_variable_uses(&self, var_id: &str) -> usize {
        self.workspace
            .blocks
            .values()
            .filter(|b| {
                !b.shadow
                    && b.fields
                        .values()
                        .any(|f| f.id.as_deref() == Some(var_id))
            })
            .count()
    }

    fn add_comment(&mut self, at: Pos2, block: Option<Id>, rt: &mut dyn Runtime) {
        let before = self.workspace.clone();
        let id = self.new_id();
        self.workspace.comments.insert(
            id,
            Comment {
                block,
                text: String::new(),
                at,
                size: vec2(200.0, 200.0),
                minimized: false,
            },
        );
        self.finish(before, rt);
    }

    fn rename_dialog(&mut self, id: Id) {
        if let Some(var) = self.workspace.variables.get(&id) {
            self.dialog = Some(Dialog::Variable {
                request: None,
                kind: var.kind.clone(),
                id: Some(id),
                value: var.name.clone(),
                local: var.local,
                cloud: var.cloud,
                target_block: None,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn show_field(
        &mut self,
        ui: &egui::Ui,
        editor: Rect,
        workspace: Rect,
        flyout: Rect,
        state: &AppState,
        rt: &mut dyn Runtime,
        theme: &Theme,
        palette: Palette,
    ) {
        let Some(mut edit) = self.field.take() else {
            return;
        };
        if edit.eyedropper {
            if let Some(sample) = &self.stage_color {
                if sample.selected {
                    let [r, g, b, _] = sample.rgba;
                    let color = format!("#{r:02x}{g:02x}{b:02x}");
                    self.stage_color = None;
                    self.commit_field(ui.ctx(), state, palette, edit, color.clone(), color, rt);
                    return;
                }
                let texture = ui.ctx().load_texture(
                    "stage-eyedropper",
                    sample.image.clone(),
                    egui::TextureOptions::NEAREST,
                );
                let painter = ui.ctx().layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::unique("stage-eyedropper"),
                ));
                let rect =
                    Rect::from_center_size(sample.point + vec2(56.0, -56.0), vec2(80.0, 80.0));
                painter.image(
                    texture.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                painter.rect_stroke(
                    rect,
                    0.0,
                    Stroke::new(2.0, Color32::BLACK),
                    StrokeKind::Outside,
                );
                painter.rect_stroke(
                    Rect::from_center_size(rect.center(), vec2(6.0, 6.0)),
                    0.0,
                    Stroke::new(1.0, Color32::BLACK),
                    StrokeKind::Outside,
                );
                ui.ctx().data_mut(|data| {
                    data.insert_temp(egui::Id::unique("stage-eyedropper-texture"), texture)
                });
            }
            self.field = Some(edit);
            return;
        }
        let model = if edit.from_flyout {
            &self.flyout.workspace
        } else {
            &self.workspace
        };
        let Some(block) = model.blocks.get(&edit.block) else {
            return;
        };
        let block_opcode = block.opcode.clone();
        let arg = &edit.field.arg;
        let mut selected = None;
        let mut hex_commit = false;
        let mut close = false;
        let action = None;
        const NEW_BROADCAST: &str = "NEW_BROADCAST_MESSAGE_ID";
        const RENAME_BROADCAST: &str = "RENAME_BROADCAST_MESSAGE_ID";
        const CREATE_VARIABLE: &str = "EZ_CREATE_VARIABLE_ID";
        let mut pending_delete: Option<Id> = None;
        let menu = layout::is_menu(arg);
        let broadcast_menu = arg.kind == "field_variable"
            && toolbox::variable_kind(arg) == "broadcast_msg";
        let can_search_broadcast = matches!(
            block.opcode.as_str(),
            "event_broadcast_menu" | "event_whenbroadcastreceived"
        );
        let color = arg.kind == "field_colour_slider";
        let matrix = arg.kind == "field_matrix";
        let note = arg.kind == "field_note";
        let note_extension = note.then(|| {
            model
                .blocks
                .values()
                .find(|parent| parent.children().any(|child| child == &edit.block))
                .and_then(|parent| parent.opcode.split_once('_'))
                .map_or("music", |(extension, _)| extension)
                .to_owned()
        });
        let sound_menu = block.opcode == "sound_sounds_menu";
        let matrix_off = definitions::definition(&self.definitions, &block.opcode)
            .map(|definition| palette.block(definition)[2])
            .unwrap_or_else(|| palette.category("more")[2]);
        let numeric = matches!(
            arg.kind.as_str(),
            "field_number" | "field_numberdropdown" | "field_angle"
        );
        let settings = self.addon_settings.clone();
        // The addon only forces the touch editor on `FieldNumber.prototype.showEditor_`
        // (`number-pad/userscript.js:4-10`). `field_angle` and `field_numberdropdown` keep their
        // own editors, so the forced path must not swallow genuine touch handling in those.
        let number_pad = arg.kind == "field_number"
            && settings
                .as_deref()
                .is_some_and(|settings| settings.enabled("number-pad"));
        let touch = numeric && (edit.touch || number_pad);
        if menu && edit.cached_options.is_none() {
            let mut opts =
                toolbox::menu_options_with_runtime(&self.workspace, state, block, arg, Some(rt));
            if let Some(settings) = settings.as_deref() {
                settings.add_extra_keys(&block.opcode, &mut opts);
            }
            edit.cached_options = Some(opts);
        }
        let dropdown = menu || color || matrix || note || touch || arg.kind == "field_angle";
        let inline_text = !color && !matrix && (!menu || arg.kind == "field_numberdropdown");
        let active_layout = if edit.from_flyout {
            &self.flyout.layout
        } else {
            &self.layout
        };
        let active_view = if edit.from_flyout {
            self.flyout_view(flyout)
        } else {
            self.view(workspace)
        };
        let placed = active_layout.block(&edit.block);
        let base_inline_rect = if let Some(placed) = placed {
            if block.shadow {
                active_view.rect(placed.bounds)
            } else {
                active_view.rect(edit.field.rect.translate(placed.at.to_vec2()))
            }
        } else {
            edit.anchor
        };
        if inline_text {
            edit.anchor = base_inline_rect;
        }
        let bounds = ui.max_rect().intersect(ui.ctx().content_rect());
        let now = ui.input(|input| input.time);
        let opened_at = *edit.opened_at.get_or_insert(now);
        // `transition: transform 0.25s, opacity 0.25s` with the CSS default `ease` timing function
        // (scratch-blocks core/dropdowndiv.js:126-129,247-256). Only the Y translation animates:
        // `initialX = renderX` (`:329`) and the initial Y is the un-padded origin (`:331-338`).
        let animation = ((now - opened_at) / dropdown_ui::ANIMATION_TIME).clamp(0.0, 1.0) as f32;
        let progress = css_ease(animation);
        if dropdown && animation < 1.0 {
            ui.ctx().request_repaint();
        }
        let mut size = edit
            .popup_size
            .unwrap_or(vec2(170.0, if touch { 320.0 } else { 200.0 }));
        if touch && !menu && arg.kind == "field_number" {
            // The keypad's content box is fixed (`DROPDOWN_WIDTH = 168px`, 3x4/3x5 grid of 48px
            // buttons with 4px margins: scratch-blocks core/field_number.js:82, core/css.js:298-310),
            // so resolve it before the first frame instead of adopting the measured size on the
            // second one. Otherwise X changes on frame 2 and the whole pad slides sideways, which
            // TurboWarp never does (`initialX == finalX`, core/dropdowndiv.js:329-339).
            size = special_fields::keypad_size(arg) + Vec2::splat(dropdown_ui::FRAME_INSETS);
        } else if color {
            size.x = COLOUR_PICKER_WIDTH + dropdown_ui::FRAME_INSETS;
        }
        let padding_y = dropdown_ui::PADDING_Y;
        let sound_content_width = edit
            .cached_options
            .as_deref()
            .filter(|_| sound_menu)
            .map(|options| {
                if let Some(size) = edit.popup_size {
                    return size.x - dropdown_ui::FRAME_INSETS;
                }
                let widest = options
                    .iter()
                    .map(|(label, _)| {
                        rw_theme::text::measure_width(ui.ctx(), label, dropdown_ui::item_style())
                    })
                    .fold(0.0_f32, f32::max);
                dropdown_ui::sound_content_width(widest)
            });
        let (anchor, above, arrow_target_x) = if let Some(content_width) = sound_content_width {
            let field = placed
                .and_then(|block| {
                    dropdown_ui::sound_field_anchor(ui.ctx(), block, settings.as_deref())
                })
                .map_or(edit.anchor, |field| active_view.rect(field));
            size.x = content_width + dropdown_ui::FRAME_INSETS;
            if edit.popup_size.is_none() {
                let rows = edit.cached_options.as_ref().map_or(0, Vec::len);
                let search_h = if rows > 1
                    && (arg.kind == "field_dropdown_search"
                        || settings
                            .as_deref()
                            .is_some_and(|s| s.enabled("editor-searchable-dropdowns")))
                {
                    dropdown_ui::SEARCH_RESERVE_H
                } else {
                    0.0
                };
                size.y = (rows as f32 * dropdown_ui::ROW_H + search_h)
                    .min(dropdown_ui::CONTENT_MAX_H)
                    + dropdown_ui::FRAME_INSETS;
            }
            let (anchor, above) = dropdown_ui::position(field, size, editor, progress);
            (anchor, above, field.center().x)
        } else if dropdown {
            let above = edit.anchor.bottom() + padding_y + size.y > bounds.bottom()
                && edit.anchor.top() - padding_y - size.y >= bounds.top();
            let x = (edit.anchor.center().x - size.x / 2.0)
                .clamp(bounds.left(), (bounds.right() - size.x).max(bounds.left()));
            let y = if above {
                edit.anchor.top() - size.y - padding_y * progress
            } else {
                edit.anchor.bottom() + padding_y * progress
            };
            (pos2(x, y), above, edit.anchor.center().x)
        } else {
            (edit.anchor.left_top(), false, edit.anchor.center().x)
        };
        let [primary, secondary, tertiary] = definitions::definition(&self.definitions, &block.opcode)
            .map(|definition| palette.block(definition))
            .unwrap_or_else(|| palette.category("more"));
        // Only shadow blocks (e.g. sound_sounds_menu, math_number) inherit their parent input
        // block's color. Non-shadow blocks (e.g. event_whenkeypressed, or a block stacked under
        // an Events hat via `next`) must always use their own block color!
        let parent_placed = if block.shadow {
            model
                .parents()
                .get(edit.block.as_str())
                .and_then(|parent| active_layout.block(parent.parent()))
        } else {
            None
        };
        let keypad_colors = if block.shadow {
            parent_placed.map(|p| p.measure.colors).unwrap_or_else(|| {
                model
                    .parents()
                    .get(edit.block.as_str())
                    .and_then(|parent| model.blocks.get(parent.parent()))
                    .and_then(|parent| definitions::definition(&self.definitions, &parent.opcode))
                    .map_or([primary, secondary, tertiary], |definition| {
                        palette.block(definition)
                    })
            })
        } else {
            placed
                .map(|p| p.measure.colors)
                .unwrap_or([primary, secondary, tertiary])
        };
        let active_zoom = active_view.zoom;
        let is_shadow = block.shadow;
        let inline_is_round = placed.map_or(is_shadow, |p| {
            p.measure.outline.shape == definitions::Shape::Round
        });
        let inline_border_color = if block.shadow {
            parent_placed
                .map(|parent| parent.measure.colors[2])
                .unwrap_or(keypad_colors[2])
        } else {
            placed.map(|p| p.measure.colors[2]).unwrap_or(tertiary)
        };
        // Open dropdown trigger pill highlight (`scratch-blocks/core/field_dropdown.js:250-258`):
        // shadow dropdowns fill with `quaternary` (`setShadowColour`), and non-shadow boxed
        // dropdowns fill `box_` with `quaternary` while the menu is open (e.g. Dark blocks `#4C97FF`).
        if menu
            && arg.kind != "field_numberdropdown"
            && let Some(placed) = placed
        {
            // Scratch Blocks recolors the field or shadow inside the clipped flyout SVG
            // (core/field_dropdown.js:250-256 and core/flyout_vertical.js:162-174).
            let clip_rect = if edit.from_flyout {
                toolbox::flyout_clip(flyout)
            } else {
                workspace
            };
            let pill_painter = ui
                .painter()
                .with_clip_rect(ui.clip_rect().intersect(clip_rect));
            let open_fill = if block.shadow {
                parent_placed
                    .map(|p| p.measure.quaternary)
                    .unwrap_or(placed.measure.quaternary)
            } else {
                placed.measure.quaternary
            };
            let trigger_rect = if block.shadow {
                active_view.rect(placed.bounds)
            } else {
                active_view.rect(edit.field.rect.translate(placed.at.to_vec2()))
            };
            let radius = if block.shadow && placed.measure.outline.shape == definitions::Shape::Round {
                trigger_rect.height() * 0.5
            } else {
                geometry::CORNER * active_zoom
            };
            pill_painter.rect(
                trigger_rect,
                radius,
                open_fill,
                Stroke::new(1.0 * active_zoom, inline_border_color),
                StrokeKind::Middle,
            );
            let world_text_style =
                layout::block_text_style(settings.as_deref(), geometry::FIELD_TEXT_FONT_SIZE);
            let trigger_world = if block.shadow {
                placed.bounds
            } else {
                edit.field.rect.translate(placed.at.to_vec2())
            };
            for decoration in &placed.measure.decorations {
                match decoration {
                    layout::Visual::Text {
                        text,
                        at,
                        size,
                        color,
                        direction,
                    } => {
                        let world_pos = *at + placed.at.to_vec2();
                        if !text.is_empty() && trigger_world.expand(2.0).contains(world_pos) {
                            let screen_pos = active_view.point(world_pos);
                            let style = TextStyle {
                                size: (*size * active_zoom).max(1.0),
                                direction: Some(*direction),
                                ..world_text_style
                            };
                            render::paint_text(
                                &pill_painter,
                                screen_pos,
                                Align2::LEFT_CENTER,
                                text,
                                style,
                                *color,
                            );
                        }
                    }
                    layout::Visual::Image { source, rect, .. }
                        if source == "dropdown-arrow.svg" =>
                    {
                        let world_rect = rect.translate(placed.at.to_vec2());
                        if trigger_world.expand(2.0).intersects(world_rect) {
                            paint_dropdown_chevron(
                                &pill_painter,
                                active_view.rect(world_rect),
                                placed.measure.arrow_color,
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
        let (dd_fill, dd_border, dd_text) = if color {
            (
                palette.get("valueReportBackground"),
                palette.get("valueReportBorder"),
                palette.get("valueReportForeground"),
            )
        } else if touch && (!menu || arg.kind == "field_numberdropdown") {
            // scratch-blocks core/field_number.js:195-197 uses the field's
            // tertiary color for the popup and the parent's for its keys.
            let field_border = placed.map_or(tertiary, |p| p.measure.colors[2]);
            (keypad_colors[0], field_border, palette.get("text"))
        } else {
            (keypad_colors[0], keypad_colors[2], palette.get("text"))
        };
        let style = theme_frame(palette)
            .fill(dd_fill)
            .stroke(Stroke::new(1.0, dd_border));
        let ime_active = ui.input(|input| {
            input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Ime(egui::ImeEvent::Preedit { .. } | egui::ImeEvent::Commit(_))
                )
            })
        });
        let edit_id = WidgetId::unique((
            &self.instance_key,
            "rw_block_field_edit",
            &edit.block,
            &edit.field.arg.name,
        ));
        if !ime_active && ui.input(|input| input.key_pressed(Key::Escape)) {
            if color {
                ui.data_mut(|data| data.remove::<String>(edit_id.with("hex-color")));
            }
            ui.ctx().request_repaint();
            return;
        }
        // Consume Tab before egui focus navigation steals it while editing an inline text/number field.
        let tab_dir = if !ime_active && !color && (!menu || numeric || note) {
            ui.input_mut(|input| {
                if input.consume_key(egui::Modifiers::SHIFT, Key::Tab) {
                    Some(false)
                } else if input.consume_key(egui::Modifiers::NONE, Key::Tab) {
                    Some(true)
                } else {
                    None
                }
            })
        } else {
            None
        };
        if !dropdown {
            let inline_rect = show_inline_field_editor(
                ui,
                WidgetId::unique((&self.instance_key, "field_inline")),
                edit_id,
                &mut edit.value,
                &mut edit.selection,
                edit.fresh,
                arg,
                &block_opcode,
                base_inline_rect,
                active_zoom,
                is_shadow,
                inline_is_round,
                numeric,
                bounds,
                inline_border_color,
                palette,
                settings.as_deref(),
                false,
            );
            let (escape, enter, clicked_out, wheel_out) = ui.input(|input| {
                let pos = input.pointer.interact_pos();
                let outside_popup = pos.is_some_and(|p| !inline_rect.contains(p));
                let wheel_event = input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::MouseWheel { .. }));
                (
                    input.key_pressed(Key::Escape) && !ime_active,
                    input.key_pressed(Key::Enter) && !ime_active,
                    input.pointer.button_pressed(PointerButton::Primary)
                        && pos.is_some_and(|p| !inline_rect.contains(p) && !edit.anchor.contains(p)),
                    wheel_event && outside_popup,
                )
            });
            if escape {
                ui.ctx().request_repaint();
                return;
            }
            let commit_now = enter || clicked_out || wheel_out || tab_dir.is_some();
            let from_flyout = edit.from_flyout;
            let current_block = edit.block.clone();
            let current_field_name = edit.field.arg.name.clone();
            let touch_mode = edit.touch;
            if commit_now {
                let valid = if numeric {
                    normalize_number(&edit.value, arg)
                } else {
                    Some(edit.value.clone())
                };
                if let Some(value) = valid {
                    self.commit_field(ui.ctx(), state, palette, edit, value.clone(), value, rt);
                }
                ui.ctx().request_repaint();
            } else {
                edit.fresh = false;
                self.field = Some(edit);
            }
            if let Some(forward) = tab_dir {
                self.open_tab_neighbour(
                    ui.ctx(),
                    workspace,
                    flyout,
                    from_flyout,
                    &current_block,
                    &current_field_name,
                    forward,
                    touch_mode,
                    state,
                    palette,
                );
            }
            return;
        }
        // #4: a numpad button press mutates `edit.value` and keeps the caret in the
        // field (`scratch-blocks/core/field_number.js:239-277` edits one live
        // `<input>` for both), so the inline editor must not surrender focus for it.
        let mut keypad_interacted = false;
        let area = egui::Area::new(WidgetId::unique((&self.instance_key, "field")))
            .order(egui::Order::Foreground)
            .fixed_pos(anchor)
            .fade_in(false)
            .constrain(sound_content_width.is_none())
            .show(ui.ctx(), |ui| {
                let shadow_slot = dropdown.then(|| ui.painter().add(egui::Shape::Noop));
                if dropdown {
                    // DropDownDiv becomes visible at its initial position, then translates
                    // (scratch-blocks core/dropdowndiv.js:245–256).
                    ui.visuals_mut().override_text_color = Some(dd_text);
                }
                let frame_resp = style.show(ui, |ui| {
                    let mut enter_committed = false;
                    if menu {
                        let rtl = rw_i18n::is_rtl();
                        let item_style = dropdown_ui::item_style();
                        let hover_bg = {
                            let c = palette.get("menuHover");
                            if c.a() == 0 {
                                Color32::from_black_alpha(51)
                            } else {
                                c
                            }
                        };
                        let all_options = edit.cached_options.as_deref().unwrap_or(&[]);
                        let search_enabled = (arg.kind == "field_dropdown_search"
                            || arg.kind == "field_variable"
                            || settings
                                .as_deref()
                                .is_some_and(|s| s.enabled("editor-searchable-dropdowns")))
                            && (arg.kind == "field_variable"
                                || broadcast_menu
                                || all_options.len() > 1);

                        // Build localized variable/list action rows (hidden while searching,
                        // matching upstream editor-searchable-dropdowns SCRATCH_ITEMS_TO_HIDE).
                        enum VarAction {
                            RenameVariable(Id),
                            DeleteVariable(Id),
                        }
                        let mut var_actions: Vec<(String, VarAction)> = Vec::new();
                        if arg.kind == "field_variable" && edit.search.trim().is_empty() {
                            let kind = toolbox::variable_kind(arg);
                            if !broadcast_menu
                                && let Some(var) = self.workspace.variables.get(&edit.value)
                            {
                                let (rename_label, delete_label) = if kind == "list" {
                                    (
                                        definitions::block_msg_or("RENAME_LIST", "Rename list")
                                            .into_owned(),
                                        definitions::block_msg_or(
                                            "DELETE_LIST",
                                            "Delete the \"%1\" list",
                                        )
                                        .replace("%1", &var.name),
                                    )
                                } else {
                                    (
                                        definitions::block_msg_or(
                                            "RENAME_VARIABLE",
                                            "Rename variable",
                                        )
                                        .into_owned(),
                                        definitions::block_msg_or(
                                            "DELETE_VARIABLE",
                                            "Delete the \"%1\" variable",
                                        )
                                        .replace("%1", &var.name),
                                    )
                                };
                                var_actions.push((
                                    rename_label,
                                    VarAction::RenameVariable(edit.value.clone()),
                                ));
                                var_actions.push((
                                    delete_label,
                                    VarAction::DeleteVariable(edit.value.clone()),
                                ));
                            }
                        }
                        let new_message = definitions::block_msg_or(
                            "NEW_BROADCAST_MESSAGE",
                            "New message",
                        );
                        // rename-broadcasts/userscript.js:10–21 appends Rename after messages.
                        let rename_message = (broadcast_menu
                            && self.workspace.variables.contains_key(&edit.value)
                            && settings.as_deref().is_some_and(|s| s.enabled("rename-broadcasts")))
                        .then(|| {
                            rw_i18n::addon_msg_or(
                                "rename-broadcasts/RENAME_BROADCAST",
                                "Rename message",
                            )
                        });

                        // Compute menu width matching `.blocklyDropDownDiv .goog-menuitem`
                        // (`padding: 4px 7em 4px 28px`, bold 13px) so localized action items like
                        // `リスト「! List」を削除する` render in full without ellipsis truncation.
                        let min_menu_w = sound_content_width.unwrap_or_else(|| {
                            let max_label_w = all_options
                                .iter()
                                .take(64)
                                .map(|(label, _)| label.as_str())
                                .chain(broadcast_menu.then_some(new_message.as_ref()))
                                .chain(rename_message)
                                .chain(var_actions.iter().map(|(label, _)| label.as_str()))
                                .map(|label| {
                                    rw_theme::text::measure(ui.ctx(), label, item_style).x.ceil()
                                })
                                .fold(0.0_f32, f32::max);
                            let max_allowed_w = (bounds.width() - 16.0).clamp(150.0, 360.0);
                            if search_enabled {
                                // With the addon active the drop-down's content box is the
                                // search field's border box: `.u-dropdown-searchbar` is
                                // `width: 100%; box-sizing: border-box`
                                // (`editor-searchable-dropdowns/userscript.css:2-3`), and the
                                // addon locks `getComputedStyle(contentDiv).width` right after
                                // the drop-down opens (`userscript.js:78-86`), so the menu never
                                // widens for a long row — it clips it instead
                                // (`.blocklyDropDownDiv .goog-menu { overflow-x: hidden }`,
                                // `userscript.css:27-29`). `min_menu_w` is the drop-down's
                                // content width here (`theme_frame` adds the `padding: 4px` +
                                // `border: 1px` around it, `core/css.js:245-248`).
                                dropdown_ui::search_menu_content_w(ui.ctx())
                                    .clamp(150.0, max_allowed_w)
                            } else {
                                // Non-searchable menus keep the label-driven width, so the
                                // canonical pixeldiff scenario is unchanged.
                                edit.anchor
                                    .width()
                                    .max(
                                        max_label_w
                                            + dropdown_ui::ITEM_PAD_LEFT
                                            + dropdown_ui::MENU_RIGHT_PAD,
                                    )
                                    .clamp(150.0, max_allowed_w)
                            }
                        });
                        ui.set_width(min_menu_w);
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        if sound_menu && let Some(size) = edit.popup_size {
                            // The search addon locks the menu's dimensions before filtering
                            // (scratch-gui addons/editor-searchable-dropdowns/userscript.js:80–86).
                            ui.set_min_height(size.y - dropdown_ui::FRAME_INSETS);
                        }

                        // Consume ArrowDown / ArrowUp before TextEdit so search input never eats them.
                        let nav = ui.input_mut(|input| {
                            if input.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                                Some(1_isize)
                            } else if input.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                                Some(-1_isize)
                            } else {
                                None
                            }
                        });

                        let filtered: Option<Vec<(String, String)>> = if search_enabled {
                            let search_id = ui.make_persistent_id((
                                "rw_dropdown_search",
                                &edit.block,
                                &edit.field.arg.name,
                            ));
                            let search_focused = ui.memory(|m| m.has_focus(search_id))
                                || (edit.fresh && arg.kind != "field_numberdropdown");
                            let prev_hover_key = search_id.with("hovered");
                            let prev_hovered = ui
                                .ctx()
                                .data(|d| d.get_temp::<bool>(prev_hover_key))
                                .unwrap_or(false);
                            let (search_bg, search_fg, search_border) = dropdown_ui::search_colors(
                                dd_fill,
                                dd_text,
                                search_focused,
                                prev_hovered,
                            );
                            // userscript.css:2-3,5,7 uses `box-sizing: border-box`, `padding: 0.5rem`
                            // and `border: 1px`; the frame's inner margin models the padding and its
                            // stroke the border, so the frame rect is the field's border box. The
                            // menu itself has zero padding (`core/css.js:844-846`).
                            let search_frame = Frame::new()
                                .fill(search_bg)
                                .stroke(Stroke::new(1.0, search_border))
                                .corner_radius(4)
                                .inner_margin(Margin::same(dropdown_ui::SEARCH_PAD_H as i8));
                            let search_margin = search_frame.total_margin().sum();
                            let search_inner_w = (min_menu_w - search_margin.x).max(1.0);
                            let search_inner_h =
                                (dropdown_ui::SEARCH_RESERVE_H - search_margin.y).max(1.0);
                            let search_box = search_frame.show(ui, |ui| {
                                ui.set_width(search_inner_w);
                                ui.scope(|ui| {
                                    // CSS `line-height: normal` on a 13px input resolves to the
                                    // font's own line box (userscript.css:10); pin egui's row to
                                    // that height so the field's content box is exactly
                                    // `SEARCH_LINE_H` and the run sits on the box's centre line
                                    // the way a UA `<input>` centres a single-line value.
                                    let mut layouter =
                                        move |ui: &egui::Ui,
                                              text: &dyn egui::TextBuffer,
                                              _width: f32| {
                                            let mut job = egui::text::LayoutJob::simple_singleline(
                                                text.as_str().to_owned(),
                                                item_style.egui_id(),
                                                search_fg,
                                            );
                                            job.wrap.max_width = f32::INFINITY;
                                            for section in &mut job.sections {
                                                section.format.line_height =
                                                    Some(dropdown_ui::SEARCH_LINE_H);
                                                section.format.valign = egui::Align::Center;
                                            }
                                            ui.fonts_mut(|fonts| fonts.layout_job(job))
                                        };
                                    // egui's default `TextEditStyle::atom_layout.min_size` floors a
                                    // text edit at `spacing.interact_size.y` (18px). The reference
                                    // field's content box is the 16px line box of a 13px
                                    // `line-height: normal` run (`userscript.css:10`), so drop that
                                    // floor or the field ends up 36px tall instead of 34px.
                                    ui.spacing_mut().interact_size.y = 0.0;
                                    let visuals = ui.visuals_mut();
                                    visuals.override_text_color = None;
                                    visuals.text_edit_bg_color = Some(Color32::TRANSPARENT);
                                    visuals.extreme_bg_color = Color32::TRANSPARENT;
                                    visuals.selection.stroke = Stroke::NONE;
                                    visuals.selection.bg_fill =
                                        Color32::from_rgb(0x4C, 0x97, 0xFF).gamma_multiply(0.35);
                                    visuals.text_cursor.stroke = Stroke::new(1.5, search_fg);
                                    ui.add(
                                        egui::TextEdit::singleline(&mut edit.search)
                                            .id(search_id)
                                            .frame(Frame::NONE)
                                            .return_key(None)
                                            .desired_width(search_inner_w)
                                            .clip_text(false)
                                            // userscript.css:7-12: reserve the reference field's
                                            // content line box independently of egui's own atom
                                            // height, and centre the run in it the way the UA's
                                            // `<input>` does.
                                            .min_size(vec2(search_inner_w, search_inner_h))
                                            .align(egui::Align2::LEFT_CENTER)
                                            .layouter(&mut layouter)
                                            .font(item_style.egui_id())
                                            .text_color(search_fg),
                                    )
                                })
                                .inner
                            });
                            let search_resp = search_box.inner;
                            let hovered_now = ui.rect_contains_pointer(search_box.response.rect);
                            if hovered_now != prev_hovered {
                                ui.ctx()
                                    .data_mut(|d| d.insert_temp(prev_hover_key, hovered_now));
                            }
                            if hovered_now
                                && ui.input(|i| i.pointer.button_pressed(PointerButton::Primary))
                            {
                                search_resp.request_focus();
                            }
                            if edit.fresh && arg.kind != "field_numberdropdown" {
                                search_resp.request_focus();
                            }
                            if search_resp.changed() {
                                edit.highlighted = (!broadcast_menu).then_some(0);
                            }
                            let trimmed = edit.search.trim();
                            if trimmed.is_empty() {
                                None
                            } else {
                                let query = trimmed.to_lowercase();
                                let mut matched: Vec<(String, String)> = all_options
                                    .iter()
                                    .filter(|(label, _)| label.to_lowercase().contains(&query))
                                    .cloned()
                                    .collect();
                                matched.sort_by_key(|(label, _)| {
                                    let l = label.to_lowercase();
                                    if l == query {
                                        0_u8
                                    } else if l.starts_with(&query) {
                                        1_u8
                                    } else {
                                        2_u8
                                    }
                                });
                                // userscript.js:38–40, 119–120, 167–206. Creation follows
                                // existing matches and is offered only for an unused name.
                                if broadcast_menu
                                    && can_search_broadcast
                                    && !self.workspace.variables.values().any(|var| {
                                        var.kind == "broadcast_msg" && var.name == trimmed
                                    })
                                {
                                    let label = rw_i18n::addon_msg_or(
                                        "editor-searchable-dropdowns/createBroadcast",
                                        "Create message \"{name}\"",
                                    )
                                    .replace("{name}", trimmed);
                                    matched.push((label, NEW_BROADCAST.to_owned()));
                                } else if !broadcast_menu
                                    && arg.kind == "field_variable"
                                    && !self
                                        .workspace
                                        .variables
                                        .values()
                                        .any(|var| var.name == trimmed)
                                {
                                    matched.push((
                                        format!("Create \"{trimmed}\""),
                                        CREATE_VARIABLE.to_owned(),
                                    ));
                                }
                                Some(matched)
                            }
                        } else {
                            None
                        }
                        .or_else(|| {
                            // scratch-blocks core/field_variable.js:313–314 puts New message first.
                            broadcast_menu.then(|| {
                                std::iter::once((
                                    new_message.into_owned(),
                                    NEW_BROADCAST.to_owned(),
                                ))
                                    .chain(all_options.iter().cloned())
                                    .chain(rename_message.map(|label| {
                                        (label.to_owned(), RENAME_BROADCAST.to_owned())
                                    }))
                                    .collect()
                            })
                        });

                        if !edit.search.trim().is_empty() {
                            var_actions.clear();
                        }
                        let visible_options = filtered.as_deref().unwrap_or(all_options);
                        if visible_options.is_empty() {
                            edit.highlighted = None;
                        } else if let Some(idx) = edit.highlighted
                            && idx >= visible_options.len()
                        {
                            edit.highlighted = Some(visible_options.len() - 1);
                        }

                        // Keyboard navigation (ArrowDown / ArrowUp / Enter) across dropdown options.
                        let mut scroll_to_highlighted = false;
                        if !visible_options.is_empty() {
                            if let Some(dir) = nav {
                                let len = visible_options.len() as isize;
                                let start = edit.highlighted.or_else(|| {
                                    visible_options
                                        .iter()
                                        .position(|(_, value)| *value == edit.value)
                                });
                                let next = match start {
                                    Some(cur) => (cur as isize + dir).rem_euclid(len) as usize,
                                    None if dir > 0 => 0,
                                    None => (len - 1) as usize,
                                };
                                edit.highlighted = Some(next);
                                scroll_to_highlighted = true;
                            }
                            if arg.kind != "field_numberdropdown"
                                && ui.input(|input| input.key_pressed(Key::Enter))
                            {
                                let pick_idx = edit.highlighted.or_else(|| {
                                    (!edit.search.trim().is_empty()).then(|| {
                                        visible_options
                                            .iter()
                                            .position(|(_, value)| *value == CREATE_VARIABLE)
                                            .unwrap_or(0)
                                    })
                                });
                                if let Some((label, value)) =
                                    pick_idx.and_then(|i| visible_options.get(i))
                                {
                                    let record = sound_menu
                                        && value == definitions::CALLBACK_OPTION_VALUE;
                                    if record {
                                        raw(rt, "recordSound", json!([]));
                                        close = true;
                                    } else {
                                        selected = Some((label.clone(), value.clone()));
                                    }
                                    enter_committed = true;
                                }
                            }
                        }

                        let total_rows = visible_options.len() + var_actions.len();
                        let available_content_h = (bounds.height() - 48.0)
                            .clamp(dropdown_ui::ROW_H, dropdown_ui::CONTENT_MAX_H);
                        let max_items_h = if search_enabled {
                            (available_content_h - dropdown_ui::SEARCH_RESERVE_H)
                                .max(dropdown_ui::ROW_H)
                        } else {
                            available_content_h
                        };
                        let (viewport_h, needs_scroll) =
                            dropdown_ui::viewport_height(total_rows, max_items_h);
                        let check_color = dropdown_ui::checkmark_color(dd_fill, dd_text);

                        let mut pending_var_action: Option<VarAction> = None;
                        let mut hovered_var_action = false;
                        let mut render_option =
                            |ui: &mut egui::Ui,
                             idx: usize,
                             label: &str,
                             value: &str,
                             close: &mut bool| {
                                let record = sound_menu
                                    && value == definitions::CALLBACK_OPTION_VALUE;
                                let is_active = !record && edit.value == value;
                                let is_highlighted = edit.highlighted == Some(idx);
                                let (rect, resp) = ui.allocate_exact_size(
                                    vec2(min_menu_w, dropdown_ui::ROW_H),
                                    Sense::click(),
                                );
                                if scroll_to_highlighted && is_highlighted {
                                    resp.scroll_to_me(Some(egui::Align::Center));
                                }
                                if resp.hovered() {
                                    edit.highlighted = Some(idx);
                                }
                                if resp.hovered() || is_highlighted {
                                    ui.painter().rect_filled(rect, 0.0, hover_bg);
                                }
                                if is_active {
                                    dropdown_ui::paint_checkmark(
                                        ui.painter(),
                                        rect,
                                        rtl,
                                        check_color,
                                    );
                                }
                                dropdown_ui::paint_item_label(
                                    ui,
                                    rect,
                                    label,
                                    item_style,
                                    rtl,
                                    dd_text,
                                );
                                if resp.clicked() {
                                    if record {
                                        raw(rt, "recordSound", json!([]));
                                        *close = true;
                                    } else {
                                        selected = Some((label.to_owned(), value.to_owned()));
                                    }
                                }
                            };
                        let mut render_var_row =
                            |ui: &mut egui::Ui, label: &str, kind_action: &VarAction| {
                                let (rect, resp) = ui.allocate_exact_size(
                                    vec2(min_menu_w, dropdown_ui::ROW_H),
                                    Sense::click(),
                                );
                                if resp.hovered() {
                                    hovered_var_action = true;
                                    ui.painter().rect_filled(rect, 0.0, hover_bg);
                                }
                                dropdown_ui::paint_item_label(
                                    ui,
                                    rect,
                                    label,
                                    item_style,
                                    rtl,
                                    dd_text,
                                );
                                if resp.clicked() {
                                    pending_var_action = Some(match kind_action {
                                        VarAction::RenameVariable(id) => {
                                            VarAction::RenameVariable(id.clone())
                                        }
                                        VarAction::DeleteVariable(id) => {
                                            VarAction::DeleteVariable(id.clone())
                                        }
                                    });
                                }
                            };

                        if total_rows > 0 {
                            if !needs_scroll {
                                for (idx, (label, value)) in visible_options.iter().enumerate() {
                                    render_option(ui, idx, label, value, &mut close);
                                }
                                for (label, var_act) in &var_actions {
                                    render_var_row(ui, label, var_act);
                                }
                            } else {
                                ui.scope(|ui| {
                                    ui.spacing_mut().scroll = egui::style::ScrollStyle::floating();
                                    let scroll = egui::ScrollArea::vertical()
                                        .id_salt((
                                            "rw_dropdown_scroll",
                                            &edit.block,
                                            &edit.field.arg.name,
                                        ))
                                        .min_scrolled_height(viewport_h)
                                        .max_height(viewport_h)
                                        .auto_shrink([false, false]);
                                    if total_rows > 64 && !scroll_to_highlighted {
                                        scroll.show_rows(
                                            ui,
                                            dropdown_ui::ROW_H,
                                            total_rows,
                                            |ui, range| {
                                                ui.set_min_width(min_menu_w);
                                                ui.spacing_mut().item_spacing = Vec2::ZERO;
                                                for row_idx in range {
                                                    if let Some((label, value)) =
                                                        visible_options.get(row_idx)
                                                    {
                                                        render_option(
                                                            ui,
                                                            row_idx,
                                                            label,
                                                            value,
                                                            &mut close,
                                                        );
                                                    } else if let Some((label, var_act)) =
                                                        var_actions
                                                            .get(row_idx - visible_options.len())
                                                    {
                                                        render_var_row(ui, label, var_act);
                                                    }
                                                }
                                            },
                                        );
                                    } else {
                                        scroll.show(ui, |ui| {
                                            ui.set_min_width(min_menu_w);
                                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                                            for (idx, (label, value)) in
                                                visible_options.iter().enumerate()
                                            {
                                                render_option(ui, idx, label, value, &mut close);
                                            }
                                            for (label, var_act) in &var_actions {
                                                render_var_row(ui, label, var_act);
                                            }
                                        });
                                    }
                                });
                            }
                        }
                        if hovered_var_action {
                            edit.highlighted = None;
                        }

                        if let Some(var_act) = pending_var_action {
                            match var_act {
                                VarAction::RenameVariable(id) => {
                                    self.rename_dialog(id);
                                    close = true;
                                }
                                VarAction::DeleteVariable(id) => {
                                    pending_delete = Some(id);
                                    close = true;
                                }
                            }
                        }
                    }
                    let _ = enter_committed;
                    if matrix {
                        crate::special_fields::edit_matrix(
                            ui,
                            &mut edit.value,
                            &mut edit.matrix_painting,
                            matrix_off,
                        );
                    } else if note {
                        if let Some(pitch) = crate::special_fields::edit_note(
                            ui,
                            &mut edit.value,
                            &mut edit.displayed_octave,
                            &mut edit.last_glissando,
                        ) {
                            raw(rt, "playNote", json!([pitch, note_extension]));
                        }
                    } else if color {
                        ui.set_width(COLOUR_PICKER_WIDTH);
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        // 透明度を掛けた後のRGBからは、透明な色の明るさを復元できない。
                        let rgba = definitions::parse_color(&edit.value).unwrap_or(Color32::RED);
                        let mut rgb = edit
                            .value
                            .get(..7)
                            .and_then(definitions::parse_color)
                            .unwrap_or(rgba);
                        let mut hsv = edit.hsv.unwrap_or_else(|| {
                            let mut hsv = egui::ecolor::Hsva::from_rgb(
                                [rgb.r(), rgb.g(), rgb.b()].map(|v| f32::from(v) / 255.0),
                            );
                            hsv.a = f32::from(rgba.a()) / 255.0;
                            hsv
                        });
                        if color_sliders(ui, &mut hsv, palette, edit.value.len() == 9) {
                            let [r, g, b, _] = hsv
                                .to_rgba_unmultiplied()
                                .map(|v| (v * 255.0).round() as u8);
                            rgb = Color32::from_rgb(r, g, b);
                            let alpha = if edit.value.len() == 9 {
                                format!("{:02x}", (hsv.a * 255.0).round() as u8)
                            } else {
                                String::new()
                            };
                            edit.value = format!("#{r:02x}{g:02x}{b:02x}{alpha}");
                            edit.hsv = Some(hsv);
                        }
                        if let Some(color) = settings.as_deref().and_then(|settings| {
                            rw_addons::blocks::hex_color_input(
                                ui, settings, edit_id.with("hex-color"), rgb, theme,
                            )
                        }) && color != rgb
                        {
                            let alpha = if edit.value.len() == 9 {
                                edit.value[7..9].to_owned()
                            } else {
                                String::new()
                            };
                            edit.value = format!(
                                "#{:02x}{:02x}{:02x}{alpha}",
                                color.r(),
                                color.g(),
                                color.b()
                            );
                            edit.hsv = None;
                            hex_commit = true;
                        }
                        // core/css.js:991-999 and media/eyedropper.svg:2.
                        const ICON_SIZE: f32 = 24.0;
                        let (btn_rect, btn) = ui.allocate_exact_size(
                            vec2(COLOUR_PICKER_WIDTH, ICON_SIZE + 6.0),
                            Sense::click(),
                        );
                        ui.painter().hline(
                            btn_rect.x_range(),
                            btn_rect.top() + 0.5,
                            Stroke::new(1.0, dd_border),
                        );
                        let icon_rect = Rect::from_center_size(
                            btn_rect.center() + vec2(0.0, 3.0),
                            Vec2::splat(ICON_SIZE),
                        );
                        render::paint_media(ui.painter(), "eyedropper.svg", icon_rect);
                        if btn.on_hover_text("Pick color from stage").clicked() {
                            edit.eyedropper = true;
                            raw(rt, "stageEyedropper.start", json!([]));
                        }
                    } else if !menu || arg.kind == "field_numberdropdown" {
                        if arg.kind == "field_angle" {
                            crate::special_fields::edit_angle(ui, &mut edit.value, keypad_colors);
                        }
                        if touch {
                            // #4: the keypad writes the same selection the inline field uses
                            // (`scratch-blocks/core/field_number.js:239-277`), so any change to the
                            // value or the selection is a keypad press. Also catch the press frame
                            // itself, where egui has already surrendered the field's focus but the
                            // value has not changed yet (`clicked()` needs the release).
                            let keypad_top = ui.cursor().min.y;
                            let before = (edit.value.clone(), edit.selection);
                            crate::special_fields::edit_keypad(
                                ui,
                                &mut edit.value,
                                edit_id,
                                &mut edit.selection,
                                arg,
                                keypad_colors,
                                palette.get("numPadText"),
                            );
                            keypad_interacted = before != (edit.value.clone(), edit.selection)
                                || (ui.input(|input| input.pointer.primary_pressed())
                                    && ui
                                        .ctx()
                                        .pointer_interact_pos()
                                        .is_some_and(|p| p.y >= keypad_top - 1.0));
                        }
                    }
                });
                if dropdown {
                    let box_rect = frame_resp.response.rect;
                    if let Some(slot) = shadow_slot {
                        ui.painter().set(
                            slot,
                            dropdown_ui::shadow_shape(
                                box_rect,
                                palette.get("dropDownShadow"),
                                1.0,
                            ),
                        );
                    }
                    dropdown_ui::paint_arrow(
                        ui.painter(),
                        box_rect,
                        arrow_target_x,
                        above,
                        dd_fill,
                        dd_border,
                    );
                }
            });
        edit.popup_size = Some(area.response.rect.size());
        let dropdown_rect = Some(area.response.rect);
        let inline_rect = if inline_text {
            Some(show_inline_field_editor(
                ui,
                WidgetId::unique((&self.instance_key, "field_inline")),
                edit_id,
                &mut edit.value,
                &mut edit.selection,
                edit.fresh,
                arg,
                &block_opcode,
                base_inline_rect,
                active_zoom,
                is_shadow,
                inline_is_round,
                numeric,
                bounds,
                inline_border_color,
                palette,
                settings.as_deref(),
                keypad_interacted,
            ))
        } else {
            None
        };
        let (escape, enter, clicked_out, wheel_out) = ui.input(|input| {
            let pos = input.pointer.interact_pos();
            let inside_popup = |p: Pos2| {
                inline_rect.is_some_and(|r| r.contains(p))
                    || dropdown_rect.is_some_and(|r| r.contains(p))
            };
            let outside_popup = pos.is_some_and(|p| !inside_popup(p));
            let wheel_event = input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::MouseWheel { .. }));
            (
                input.key_pressed(Key::Escape) && !ime_active,
                input.key_pressed(Key::Enter) && !ime_active,
                input.pointer.button_pressed(PointerButton::Primary)
                    && pos.is_some_and(|p| !inside_popup(p) && !edit.anchor.contains(p)),
                wheel_event && outside_popup,
            )
        });
        if let Some(action) = action {
            self.dialog = Some(action);
            return;
        }
        if let Some(id) = pending_delete {
            self.request_delete_variable(id, state, rt);
            return;
        }
        if escape || close {
            return;
        }
        let commit_now = enter || clicked_out || wheel_out || tab_dir.is_some();
        if hex_commit && !commit_now {
            let value = edit.value.clone();
            self.commit_field(ui.ctx(), state, palette, edit.clone(), value.clone(), value, rt);
        }
        if color && commit_now {
            ui.ctx().data_mut(|data| data.remove::<String>(edit_id.with("hex-color")));
        }
        if selected.is_none() && commit_now && (!menu || numeric) {
            let valid = if numeric {
                normalize_number(&edit.value, arg)
            } else if note {
                let trimmed = edit.value.trim();
                trimmed
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(|value| {
                        let clamped = value.clamp(0.0, 130.0);
                        if (clamped - value).abs() < 1e-9 && !trimmed.is_empty() {
                            trimmed.to_owned()
                        } else if clamped.fract() == 0.0 {
                            (clamped as i32).to_string()
                        } else {
                            clamped.to_string()
                        }
                    })
            } else if color {
                definitions::parse_color(&edit.value).map(|_| edit.value.clone())
            } else {
                Some(edit.value.clone())
            };
            if let Some(value) = valid {
                selected = Some((value.clone(), value));
            }
        }
        let from_flyout = edit.from_flyout;
        let current_block = edit.block.clone();
        let current_field_name = edit.field.arg.name.clone();
        let touch_mode = edit.touch;
        if let Some((label, value)) = selected {
            if !broadcast_menu && value == CREATE_VARIABLE {
                let name = edit.search.trim();
                let kind = self.variable_creation_kind(&edit);
                let dialog = Dialog::Variable {
                    request: None,
                    kind,
                    id: None,
                    value: name.to_owned(),
                    cloud: false,
                    local: false,
                    target_block: (!from_flyout)
                        .then(|| (current_block.clone(), current_field_name.clone())),
                };
                if name.is_empty() {
                    self.dialog = Some(dialog);
                } else if self.submit_dialog(&dialog, state, rt)
                    && from_flyout
                    && let Some((id, var)) = self.workspace.variables.iter().find(|(_, var)| {
                        var.name == name && var.kind != "broadcast_msg"
                    })
                {
                    let (label, value) = (var.name.clone(), id.clone());
                    self.commit_field(ui.ctx(), state, palette, edit, label, value, rt);
                }
                return;
            }
            if broadcast_menu && value == RENAME_BROADCAST {
                self.rename_dialog(edit.value);
                return;
            }
            if broadcast_menu && value == NEW_BROADCAST {
                let name = edit.search.trim();
                let dialog = Dialog::Variable {
                    request: None,
                    kind: "broadcast_msg".into(),
                    id: None,
                    value: name.to_owned(),
                    cloud: false,
                    local: false,
                    target_block: (!from_flyout)
                        .then(|| (current_block.clone(), current_field_name.clone())),
                };
                // userscript.js:128–144 creates and selects the typed name in one action.
                if name.is_empty() {
                    self.dialog = Some(dialog);
                } else if self.submit_dialog(&dialog, state, rt)
                    && from_flyout
                    && let Some((id, var)) = self.workspace.variables.iter().find(|(_, var)| {
                        var.kind == "broadcast_msg" && var.name.eq_ignore_ascii_case(name)
                    })
                {
                    let (label, value) = (var.name.clone(), id.clone());
                    self.commit_field(ui.ctx(), state, palette, edit, label, value, rt);
                }
                return;
            }
            self.commit_field(ui.ctx(), state, palette, edit, label, value, rt);
        } else if !commit_now {
            edit.fresh = false;
            self.field = Some(edit);
        }
        if let Some(forward) = tab_dir {
            self.open_tab_neighbour(
                ui.ctx(),
                workspace,
                flyout,
                from_flyout,
                &current_block,
                &current_field_name,
                forward,
                touch_mode,
                state,
                palette,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn open_tab_neighbour(
        &mut self,
        ctx: &Context,
        workspace: Rect,
        flyout: Rect,
        from_flyout: bool,
        block_id: &str,
        field_name: &str,
        forward: bool,
        touch: bool,
        state: &AppState,
        palette: Palette,
    ) {
        if !from_flyout && self.layout_dirty {
            self.rebuild_layout(ctx, state, palette);
        }
        let (model, layout, view) = if from_flyout {
            (
                &self.flyout.workspace,
                &self.flyout.layout,
                self.flyout_view(flyout),
            )
        } else {
            (&self.workspace, &self.layout, self.view(workspace))
        };
        let Some(script) = layout
            .scripts
            .iter()
            .find(|s| s.blocks.iter().any(|b| b.id == block_id))
        else {
            return;
        };
        let list = tab_fields(model, layout, &script.root);
        let Some(idx) = list
            .iter()
            .position(|(id, hit)| id == block_id && hit.arg.name == field_name)
        else {
            return;
        };
        let next_idx = if forward {
            idx.checked_add(1).filter(|&i| i < list.len())
        } else {
            idx.checked_sub(1)
        };
        let Some((next_block_id, next_field)) = next_idx.map(|i| list[i].clone()) else {
            return;
        };
        let Some(placed) = layout.block(&next_block_id) else {
            return;
        };
        let value = model
            .blocks
            .get(&next_block_id)
            .and_then(|b| b.fields.get(&next_field.arg.name))
            .map(|f| f.id.as_ref().unwrap_or(&f.text).clone())
            .unwrap_or_else(|| next_field.arg.default_value());
        self.field = Some(FieldEdit {
            block: next_block_id,
            from_flyout,
            field: next_field.clone(),
            value,
            search: String::new(),
            highlighted: None,
            anchor: view.rect(next_field.rect.translate(placed.at.to_vec2())),
            fresh: true,
            touch,
            popup_size: None,
            opened_at: None,
            hsv: None,
            eyedropper: false,
            matrix_painting: None,
            cached_options: None,
            displayed_octave: None,
            last_glissando: None,
            selection: None,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_field(
        &mut self,
        ctx: &Context,
        state: &AppState,
        palette: Palette,
        edit: FieldEdit,
        label: String,
        value: String,
        rt: &mut dyn Runtime,
    ) {
        let name = edit.field.arg.name;
        let variable = edit.field.arg.kind == "field_variable";
        let committed_text = if variable { label.clone() } else { value.clone() };
        let field = Field {
            text: if variable { label } else { value.clone() },
            id: variable.then(|| value.clone()),
            variable_type: variable.then(|| {
                self.workspace
                    .variables
                    .get(&value)
                    .map(|var| var.kind.clone())
                    .unwrap_or_default()
            }),
        };
        if edit.from_flyout {
            self.flyout_fields.insert((edit.block, name), field);
            self.flyout_dirty = true;
            return;
        }
        let local = self.local_edit.is_some() && !variable
            && self.workspace.blocks.get(&edit.block).is_some_and(|b| b.opcode != "control_stop");
        if local && self.workspace.blocks[&edit.block].fields.get(&name) == Some(&field) {
            return;
        }
        let previous = (!local).then(|| self.workspace.clone());
        let previous_text = self
            .workspace
            .blocks
            .get(&edit.block)
            .and_then(|block| block.fields.get(&name))
            .map(|field| field.text.clone());
        if name == "F_shape"
            && let Some(block) = self.workspace.blocks.get(&edit.block)
            && block.opcode.starts_with("ez_builtin_shockwave_")
            && let Some(id) = block
                .inputs
                .get("P_grid")
                .and_then(|input| input.visible())
                .cloned()
            && let Some(width) = self.workspace.blocks.get_mut(&id)
            && width.opcode == "math_number"
            && let Some(field) = width.fields.get_mut("NUM")
        {
            // 形を変えても grid 幅の式は捨てない。
            if value.starts_with("grid:") && field.text.parse::<f64>() == Ok(0.0) {
                field.text = "10".into();
            }
        }
        if let Some(block) = self.workspace.blocks.get_mut(&edit.block) {
            if block.opcode == "control_stop" && name == "STOP_OPTION" {
                let has_next = value.starts_with("other scripts");
                let mut mutation = Xml::new("mutation");
                mutation
                    .attrs
                    .insert("hasnext".into(), has_next.to_string());
                block.mutation = Some(mutation);
                if !has_next && let Some(next) = block.next.clone() {
                    let at =
                        self.layout.block(&next).map_or(Pos2::ZERO, |b| b.at) + vec2(48.0, 0.0);
                    self.workspace.detach(&next, at);
                }
            }
            self.workspace
                .blocks
                .get_mut(&edit.block)
                .expect("edited block exists")
                .fields
                .insert(name, field);
        }
        if previous_text.as_deref() != Some(committed_text.as_str())
            && let Some(block) = self.workspace.blocks.get_mut(&edit.block)
            && block.attrs.remove("ez_none").is_some()
        {
            // 省略していた引数に値を入れた。入力欄のまま、明示した値として扱う。
            block.attrs.remove("ez_default");
        }
        let mut layout = self.layout_after_edit(ctx, state, palette, [Some(&edit.block), None]);
        if !self.addon_settings.as_deref().is_some_and(|s| s.enabled("no-script-bumping"))
            && let Some(index) = layout.script_index_of(&edit.block)
        {
            let bumps = connect::bump_neighbours(
                &mut self.workspace, &layout, &self.definitions, &layout.scripts[index].root,
            );
            if !bumps.is_empty() {
                for (index, delta) in bumps {
                    layout.translate_script(index, delta);
                }
                layout.rebuild_spatial_index();
            }
        }
        if let Some(previous) = previous {
            self.finish(previous, rt);
        } else {
            self.local_edit = Some(true);
            self.binary_hash = None;
        }
        self.adopt_layout(layout);
    }

    pub(super) fn show_dialog(
        &mut self,
        ui: &egui::Ui,
        state: &mut AppState,
        rt: &mut dyn Runtime,
        theme: &Theme,
    ) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        if matches!(dialog, Dialog::Variable { .. }) {
            self.show_variable_dialog(dialog, state, rt);
            return;
        }
        // Make a Block and the delete confirms are local egui::Modals, not
        // `state.modals`, so they never set `#stage-overlays.modal-blocked`.
        // The backdrop covers the viewport; registering it drops list and
        // variable monitors behind the dialog (`popup-over-stage`).
        rw_theme::register_foreground_popup(ui.ctx(), ui.ctx().content_rect());
        if let Dialog::Procedure(procedure) = &mut dialog {
            procedure.outputs_enabled |= self.procedure_outputs_enabled;
            let (accepted, cancelled) = self.show_procedure_dialog(ui, theme, procedure);
            if !cancelled && (!accepted || !self.submit_dialog(&dialog, state, rt)) {
                self.dialog = Some(dialog);
            }
            return;
        }
        let mut accepted = false;
        let mut cancel = false;
        let title = match &dialog {
            Dialog::Variable { .. } | Dialog::Procedure(_) => return,
            Dialog::DeleteVariable(id) => {
                let is_list = self
                    .workspace
                    .variables
                    .get(id)
                    .is_some_and(|v| v.kind == "list");
                let name = self
                    .workspace
                    .variables
                    .get(id)
                    .map_or_else(String::new, |var| var.name.clone());
                // Native-only fallback header; the web build asks `window.confirm()` before this
                // ever opens. These are the real scratch-blocks menu strings
                // (`core/field_variable.js:320-323`), not invented title ids.
                if is_list {
                    definitions::block_msg_or("DELETE_LIST", "Delete the \"%1\" list")
                        .replace("%1", &name)
                } else {
                    definitions::block_msg_or("DELETE_VARIABLE", "Delete the \"%1\" variable")
                        .replace("%1", &name)
                }
            }
            Dialog::DeleteAll => {
                // Native-only fallback header (the web build asks `window.confirm()`); the
                // scratch-blocks prompt has no title, so keep the short label the dialog used.
                "Delete Blocks".to_owned()
            }
            Dialog::CleanUp(_) => {
                rw_i18n::addon_msg_or("editor-devtools/clean-plus", "Clean up Blocks +").to_owned()
            }
        };
        if matches!(
            dialog,
            Dialog::DeleteAll | Dialog::DeleteVariable(_) | Dialog::CleanUp(_)
        ) && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Enter))
        {
            accepted = true;
        }
        let popup_id = WidgetId::unique((&self.instance_key, "dialog"));
        let result = egui::Modal::new(popup_id)
            .backdrop_color(theme.ui_modal_overlay)
            .frame(
                Frame::NONE
                    .fill(theme.ui_modal_background)
                    .corner_radius(8)
                    .stroke(Stroke::new(4.0, theme.ui_white_transparent)),
            )
            .show(ui.ctx(), |ui| {
                let modal_w = ui.ctx().content_rect().width().min(360.0) - 24.0;
                ui.set_width(modal_w);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                // TurboWarp accent header bar
                let (hdr, _) = ui.allocate_exact_size(vec2(modal_w, 44.0), Sense::hover());
                ui.painter().rect_filled(
                    hdr,
                    egui::CornerRadius {
                        nw: 8,
                        ne: 8,
                        sw: 0,
                        se: 0,
                    },
                    theme.looks_secondary,
                );
                render::paint_text(
                    ui.painter(),
                    hdr.center(),
                    Align2::CENTER_CENTER,
                    &title,
                    TextStyle::gui(15.0).bold(),
                    Color32::WHITE,
                );
                Frame::NONE.inner_margin(Margin::same(18)).show(ui, |ui| {
                    ui.set_width((modal_w - 36.0).max(120.0));
                    match &mut dialog {
                        Dialog::Variable { .. } | Dialog::Procedure(_) => {}
                        Dialog::DeleteVariable(id) => {
                            let name = self
                                .workspace
                                .variables
                                .get(id)
                                .map_or_else(String::new, |var| var.name.clone());
                            let uses = self.count_variable_uses(id);
                            // Lists share the variable message: upstream only has
                            // `DELETE_VARIABLE_CONFIRMATION`
                            // (`scratch-blocks/core/variable_map.js:261`).
                            let msg = definitions::block_msg_or(
                                "DELETE_VARIABLE_CONFIRMATION",
                                "Delete %1 uses of the \"%2\" variable?",
                            )
                            .replace("%1", &uses.to_string())
                            .replace("%2", &name);
                            ui.label(
                                egui::RichText::new(msg)
                                    .size(13.0)
                                    .color(theme.text_primary),
                            );
                        }
                        Dialog::DeleteAll => {
                            let msg = definitions::block_msg_or(
                                "DELETE_ALL_BLOCKS",
                                "Delete all %1 blocks?",
                            )
                            .replace("%1", &self.block_count().to_string());
                            ui.label(
                                egui::RichText::new(msg)
                                    .size(13.0)
                                    .color(theme.text_primary),
                            );
                        }
                        Dialog::CleanUp(run) => {
                            // Ask one question per page, in upstream order (`DevTools.js:194-283`),
                            // so the orphan and unused-variable/list prompts never overwrite each
                            // other and the whole run shares a single undo entry.
                            let msg = match run.pages.get(run.page) {
                                Some(CleanUpPage::Orphans(count)) => {
                                    orphaned_reporters_message(*count)
                                }
                                Some(CleanUpPage::Locals { kind, names }) => {
                                    unused_locals_message_for(kind, names)
                                }
                                None => String::new(),
                            };
                            ui.label(
                                egui::RichText::new(msg)
                                    .size(13.0)
                                    .color(theme.text_primary),
                            );
                        }
                    }
                    ui.add_space(16.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let ok_btn = ui.add(
                            egui::Button::new(
                                egui::RichText::new("OK")
                                    .size(13.0)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(theme.looks_secondary)
                            .stroke(Stroke::new(1.0, theme.looks_secondary))
                            .corner_radius(4.0)
                            .min_size(vec2(68.0, 32.0)),
                        );
                        accepted |= ok_btn.clicked();
                        let cancel_btn = ui.add(
                            egui::Button::new(
                                egui::RichText::new("Cancel")
                                    .size(13.0)
                                    .strong()
                                    .color(theme.text_primary),
                            )
                            .fill(theme.ui_white)
                            .stroke(Stroke::new(1.0, theme.ui_black_transparent))
                            .corner_radius(4.0)
                            .min_size(vec2(68.0, 32.0)),
                        );
                        cancel |= cancel_btn.clicked();
                    });
                });
            });
        // "Clean up Blocks +" answers one queued question per page, like upstream's independent
        // `confirm()` calls (`DevTools.js:203-283`), then applies the run as one undo entry.
        if let Dialog::CleanUp(mut run) = dialog {
            let cancelled = cancel || result.should_close();
            if accepted || cancelled {
                run.answers.push(accepted && !cancelled);
                run.page += 1;
            }
            if run.page < run.pages.len() {
                self.dialog = Some(Dialog::CleanUp(run));
            } else {
                self.finish_clean_up(&run, rt);
            }
            return;
        }
        if result.should_close() || cancel {
            return;
        }
        if accepted {
            if !self.submit_dialog(&dialog, state, rt) {
                self.dialog = Some(dialog);
            }
        } else {
            self.dialog = Some(dialog);
        }
    }

    fn show_variable_dialog(
        &mut self,
        mut dialog: Dialog,
        state: &mut AppState,
        rt: &mut dyn Runtime,
    ) {
        use rw_core::{PromptKind, PromptRequest, VariableScope};

        let Dialog::Variable {
            request,
            kind,
            id,
            value,
            local,
            cloud,
            ..
        } = &mut dialog
        else {
            return;
        };
        let swap_enabled = self
            .addon_settings
            .as_deref()
            .is_some_and(|s| s.enabled("swap-local-global"));
        if let Some(request_id) = *request {
            if let Some(outcome) = state.modals.take_prompt_result_matching(request_id) {
                *request = None;
                *value = outcome.value;
                if id.is_none() || (swap_enabled && kind != "broadcast_msg") {
                    *local = outcome.scope == VariableScope::Local;
                    *cloud = outcome.is_cloud;
                }
                // scratch-gui containers/blocks.jsx:620-625 closes variable and list
                // prompts after the callback, even when scratch-blocks rejects the name.
                let keep_on_error = kind == "broadcast_msg";
                if !self.submit_dialog(&dialog, state, rt) && keep_on_error {
                    self.dialog = Some(dialog);
                }
            } else if state
                .modals
                .prompt
                .as_ref()
                .is_some_and(|prompt| prompt.id == request_id)
            {
                self.dialog = Some(dialog);
            }
            return;
        }

        let var_name = id
            .as_ref()
            .and_then(|id| self.workspace.variables.get(id))
            .map(|variable| variable.name.clone())
            .unwrap_or_default();
        let (title, label) =
            variable_dialog_title(kind.as_str(), id.is_some(), swap_enabled, &var_name);
        let options = (id.is_none() || swap_enabled) && kind != "broadcast_msg";
        let disable_cloud = self
            .addon_settings
            .as_deref()
            .is_some_and(|s| s.enabled("tw-disable-cloud-variables"));
        let prompt = if options {
            let mut prompt = PromptRequest::variable(0, title, label);
            prompt.value.clone_from(value);
            prompt.default_value.clone_from(value);
            prompt.global_selected = !*local;
            prompt.cloud_selected = *cloud;
            let cloud_count = self
                .workspace
                .variables
                .values()
                .filter(|variable| variable.cloud)
                .count();
            prompt.kind = PromptKind::Variable {
                show_variable_options: true,
                is_stage: state.editing().is_some_and(|target| target.is_stage),
                show_list_message: kind == "list",
                show_cloud_option: kind.is_empty(),
                can_add_cloud_variable: !disable_cloud,
                // scratch-gui lib/tw-cloud-limits.js:5
                is_adding_cloud_variable_scratch_safe: cloud_count < 10,
            };
            prompt
        } else {
            PromptRequest::text(0, title, label, value.clone())
        };
        *request = Some(state.modals.request_prompt(prompt));
        self.dialog = Some(dialog);
    }

    fn variable_creation_kind(&self, edit: &FieldEdit) -> String {
        let wanted = toolbox::variable_kind(&edit.field.arg);
        if wanted == "list" {
            return wanted.to_owned();
        }
        let workspace = if edit.from_flyout {
            &self.flyout.workspace
        } else {
            &self.workspace
        };
        let Some(block) = workspace.blocks.get(&edit.block) else {
            return wanted.to_owned();
        };
        let field = edit.field.arg.name.as_str();
        let index_input = if field == "VAR" {
            Some("INDEX".to_owned())
        } else {
            field
                .strip_prefix("OUT")
                .filter(|index| !index.is_empty() && index.chars().all(|c| c.is_ascii_digit()))
                .map(|index| format!("OUTINDEX{index}"))
        };
        let Some(index_input) = index_input else {
            return wanted.to_owned();
        };
        let Some(input) = block.inputs.get(&index_input) else {
            return wanted.to_owned();
        };
        let len = input
            .active
            .as_ref()
            .or(input.shadow.as_ref())
            .and_then(|id| workspace.blocks.get(id))
            .and_then(|block| block.fields.get("NUM"))
            .and_then(|field| field.text.parse::<f64>().ok())
            .filter(|value| value.is_finite())
            .map_or(1, |value| value.ceil().max(1.0) as usize);
        format!("array:{len}")
    }

    fn submit_dialog(&mut self, dialog: &Dialog, state: &AppState, rt: &mut dyn Runtime) -> bool {
        let before = self.workspace.clone();
        let mut auto_show_monitor: Option<(Id, String, String)> = None;
        match dialog {
            Dialog::Variable {
                kind,
                id,
                value,
                local,
                cloud,
                target_block,
                ..
            } => {
                let raw_name = value.trim();
                if raw_name.is_empty() {
                    return false;
                }
                if kind == "broadcast_msg"
                    && let Some(id) = id.as_deref()
                    && let Some(token) = self
                        .addon_settings
                        .as_deref()
                        .and_then(|settings| settings.rename_broadcast_in_vm(id, raw_name))
                {
                    let limit = (80_000 / self.workspace.blocks.len().max(1)).clamp(4, 64);
                    if !self.external_history {
                        self.history.push_undo(UndoEntry::Broadcast(token), limit);
                    }
                    return true;
                }
                // §6.5: Creating a "New message" with an existing broadcast name selects that
                // existing broadcast with no error.
                if kind == "broadcast_msg"
                    && id.is_none()
                    && let Some((existing_id, existing_var)) =
                        self.workspace.variables.iter().find(|(_, var)| {
                            var.kind == "broadcast_msg" && var.name.eq_ignore_ascii_case(raw_name)
                        })
                {
                    let existing_id = existing_id.clone();
                    let existing_name = existing_var.name.clone();
                    if let Some((block, field)) = target_block
                        && let Some(block) = self.workspace.blocks.get_mut(block)
                    {
                        block.fields.insert(
                            field.clone(),
                            Field {
                                text: existing_name,
                                id: Some(existing_id),
                                variable_type: Some(kind.clone()),
                            },
                        );
                    }
                    self.finish(before, rt);
                    return true;
                }
                // §6.1: Prepend cloud prefix BEFORE uniqueness check!
                // New cloud names always get the prefix (scratch-blocks core/variables.js:451-452).
                let name = if *cloud && (id.is_none() || !raw_name.starts_with('☁')) {
                    format!("☁ {raw_name}")
                } else {
                    raw_name.to_owned()
                };
                let is_local = *local && !state.editing().is_some_and(|t| t.is_stage);
                let duplicate = if kind == "broadcast_msg" {
                    self.workspace.variables.iter().any(|(other, var)| {
                        Some(other) != id.as_ref()
                            && var.kind == *kind
                            && var.name.eq_ignore_ascii_case(&name)
                    })
                } else {
                    // Variables & lists are exact case-sensitive. Global checks ALL targets;
                    // local checks current target + stage (i.e. `self.workspace.variables`).
                    let local_conflict = self.workspace.variables.iter().any(|(other, var)| {
                        Some(other) != id.as_ref() && var.kind == *kind && var.name == name
                    });
                    let cross_target_conflict = !is_local
                        && state.targets.iter().any(|t| {
                            t.variables.iter().any(|v| {
                                Some(&v.id) != id.as_ref() && v.kind == *kind && v.name == name
                            })
                        });
                    local_conflict || cross_target_conflict
                };
                if duplicate {
                    if kind == "list" {
                        self.pending_alerts.push(
                            definitions::block_msg_or(
                                "LIST_ALREADY_EXISTS",
                                "A list named \"%1\" already exists.",
                            )
                            .replace("%1", &name),
                        );
                    } else if kind.is_empty() {
                        self.pending_alerts.push(
                            definitions::block_msg_or(
                                "VARIABLE_ALREADY_EXISTS",
                                "A variable named \"%1\" already exists.",
                            )
                            .replace("%1", &name),
                        );
                    }
                    return false;
                }
                let var_id = if let Some(id) = id {
                    let prev_scope = self
                        .workspace
                        .variables
                        .get(id)
                        .map(|v| (v.local, v.cloud));
                    if let Some(var) = self.workspace.variables.get_mut(id) {
                        var.name.clone_from(&name);
                        var.local = is_local;
                        var.cloud = *cloud && !is_local;
                    }
                    if let Some((old_local, old_cloud)) = prev_scope
                        && (old_local != is_local || old_cloud != (*cloud && !is_local))
                    {
                        let status = rw_addons::blocks::convert_variable_in_vm(
                            self.target.as_deref(),
                            id,
                            &name,
                            kind,
                            is_local,
                            *cloud && !is_local,
                        );
                        // A rejected `swap-local-global` scope change keeps the old scope
                        // (`userscript.js:127-191` alerts and returns without converting).
                        if let Some(rejected) = status.as_deref()
                            && !matches!(rejected, "ok" | "noop" | "error")
                        {
                            if let Some(var) = self.workspace.variables.get_mut(id) {
                                var.local = old_local;
                                var.cloud = old_cloud;
                            }
                            if let Some(message) =
                                rw_addons::blocks::convert_variable_error(rejected)
                            {
                                self.pending_alerts.push(message);
                            }
                        }
                    }
                    for field in self
                        .workspace
                        .blocks
                        .values_mut()
                        .flat_map(|block| block.fields.values_mut())
                    {
                        if field.id.as_ref() == Some(id) {
                            field.text.clone_from(&name);
                        }
                    }
                    id.clone()
                } else {
                    let new_id = self.new_id();
                    self.workspace.variables.insert(
                        new_id.clone(),
                        Variable {
                            name: name.clone(),
                            kind: kind.clone(),
                            local: is_local,
                            cloud: *cloud,
                        },
                    );
                    if kind != "broadcast_msg"
                        && !self
                            .addon_settings
                            .as_deref()
                            .is_some_and(|s| s.enabled("hide-new-variables"))
                    {
                        auto_show_monitor = Some((new_id.clone(), name.clone(), kind.clone()));
                    }
                    new_id
                };
                if let Some((block, field)) = target_block
                    && let Some(block) = self.workspace.blocks.get_mut(block)
                {
                    block.fields.insert(
                        field.clone(),
                        Field {
                            text: name,
                            id: Some(var_id),
                            variable_type: Some(kind.clone()),
                        },
                    );
                }
            }
            Dialog::DeleteVariable(id) => {
                let affected: Vec<_> = before
                    .blocks
                    .iter()
                    .filter(|(_, block)| {
                        block
                            .fields
                            .values()
                            .any(|field| field.id.as_ref() == Some(id))
                    })
                    .map(|(id, _)| id.clone())
                    .collect();
                for block in affected {
                    if self.workspace.blocks.get(&block).is_some_and(|b| !b.shadow) {
                        let at = self.layout.block(&block).map_or(Pos2::ZERO, |b| b.at);
                        let parent = self.workspace.parents().get(block.as_str()).cloned();
                        if let Some(next) = self
                            .workspace
                            .blocks
                            .get(&block)
                            .and_then(|b| b.next.clone())
                        {
                            self.workspace.detach(&next, at);
                            if let Some(parent) = parent {
                                self.workspace.connect(&next, &parent, true, at);
                            }
                        }
                        self.workspace.remove_tree(&block);
                    }
                }
                self.workspace.variables.remove(id);
            }
            Dialog::Procedure(procedure) => {
                let mutation = procedure.mutation();
                let code = mutation.attr("proccode").unwrap_or_default();
                if !procedure
                    .parts
                    .iter()
                    .any(|part| matches!(part, Part::Label(text) if !text.trim().is_empty()))
                    || self
                        .workspace
                        .blocks
                        .values()
                        .filter(|b| b.opcode == "procedures_prototype")
                        .any(|b| {
                            let old = b.mutation.as_ref().and_then(|m| m.attr("proccode"));
                            old == Some(code) && old != procedure.editing.as_deref()
                        })
                {
                    return false;
                }
                self.save_procedure(procedure, mutation);
            }
            Dialog::DeleteAll => {
                self.workspace.roots.clear();
                self.workspace.blocks.clear();
                self.workspace
                    .comments
                    .retain(|_, comment| comment.block.is_none());
            }
            Dialog::CleanUp(_) => {
                // Handled before `submit_dialog` is reached: see `answer_clean_up`.
            }
        }
        self.finish(before, rt);
        // §6.3: Auto-show stage monitor for newly created variable/list (unless hide-new-variables).
        if let Some((var_id, var_name, kind)) = auto_show_monitor {
            let (opcode, field_name) = if kind == "list" {
                ("data_listcontents", "LIST")
            } else {
                ("data_variable", "VARIABLE")
            };
            let mut id_esc = String::new();
            model::escape(&mut id_esc, &var_id);
            let mut name_esc = String::new();
            model::escape(&mut name_esc, &var_name);
            let mut kind_esc = String::new();
            model::escape(&mut kind_esc, &kind);
            let xml = format!(
                "<block type=\"{opcode}\" id=\"{id_esc}\"><field name=\"{field_name}\" id=\"{id_esc}\" variabletype=\"{kind_esc}\">{name_esc}</field></block>"
            );
            send(
                rt,
                json!({
                    "type": "create",
                    "listener": "flyout",
                    "blockId": var_id,
                    "ids": [var_id],
                    "xml": xml,
                }),
            );
            send(
                rt,
                json!({
                    "type": "change",
                    "listener": "flyout",
                    "blockId": var_id,
                    "element": "field",
                    "name": field_name,
                    "newValue": var_id,
                }),
            );
            send(
                rt,
                json!({
                    "type": "change",
                    "listener": "flyout",
                    "blockId": var_id,
                    "element": "checkbox",
                    "newValue": true,
                }),
            );
            self.monitor_specs.insert(var_id.clone(), xml);
            self.monitors.insert(var_id);
        }
        true
    }

    fn save_procedure(&mut self, procedure: &Procedure, mutation: Xml) {
        let inputs: Vec<_> = procedure
            .parts
            .iter()
            .filter_map(|part| match part {
                Part::Input { kind, name, id } => Some((*kind, name.clone(), id.clone())),
                _ => None,
            })
            .collect();
        let mut prototypes = Vec::new();
        // §5.2: Record `(def_id, [(old_name, new_name)])` BEFORE mutating prototypes so we can
        // two-phase rename argument reporters inside the definition body without swap collisions.
        let mut body_renames: Vec<(Id, Vec<(String, String)>)> = Vec::new();
        if let Some(old) = procedure.editing.as_deref() {
            let parents = self.workspace.parents();
            for (id, block) in &self.workspace.blocks {
                if matches!(
                    block.opcode.as_str(),
                    "procedures_prototype" | "procedures_call"
                ) && block.mutation.as_ref().and_then(|m| m.attr("proccode")) == Some(old)
                {
                    prototypes.push(id.clone());
                    if block.opcode == "procedures_prototype"
                        && let Some(def_id) = parents.get(id.as_str()).map(|s| s.parent().clone())
                        && let Some(old_mut) = block.mutation.as_ref()
                    {
                        let old_ids: Vec<String> = old_mut
                            .attr("argumentids")
                            .and_then(|s| serde_json::from_str(s).ok())
                            .unwrap_or_default();
                        let old_names: Vec<String> = old_mut
                            .attr("argumentnames")
                            .and_then(|s| serde_json::from_str(s).ok())
                            .unwrap_or_default();
                        let mut renames = Vec::new();
                        for (arg_id, old_name) in old_ids.into_iter().zip(old_names) {
                            if let Some((_, new_name, _)) =
                                inputs.iter().find(|(_, _, aid)| *aid == arg_id)
                                && *new_name != old_name
                            {
                                renames.push((old_name, new_name.clone()));
                            }
                        }
                        if !renames.is_empty() {
                            body_renames.push((def_id, renames));
                        }
                    }
                }
            }
        } else {
            let def_id = self.new_id();
            let proto_id = self.new_id();
            let at = self.layout.bounds.map_or(pos2(24.0, 24.0), |rect| {
                pos2(rect.left(), rect.bottom() + 48.0)
            });
            self.workspace.roots.push(def_id.clone());
            self.workspace.blocks.insert(
                def_id,
                Block {
                    opcode: "procedures_definition".into(),
                    at,
                    inputs: BTreeMap::from([(
                        "custom_block".into(),
                        Input {
                            statement: true,
                            shadow: Some(proto_id.clone()),
                            ..Input::default()
                        },
                    )]),
                    ..Block::default()
                },
            );
            self.workspace.blocks.insert(
                proto_id.clone(),
                Block {
                    opcode: "procedures_prototype".into(),
                    shadow: true,
                    ..Block::default()
                },
            );
            prototypes.push(proto_id);
        }
        for id in prototypes {
            let Some((prototype, old_inputs)) = self.workspace.blocks.get(&id).map(|block| {
                let prototype = block.opcode == "procedures_prototype";
                let old_inputs: Vec<_> = block
                    .inputs
                    .iter()
                    .filter(|(name, _)| !inputs.iter().any(|(_, _, arg_id)| arg_id == *name))
                    .map(|(name, input)| (name.clone(), input.clone()))
                    .collect();
                (prototype, old_inputs)
            }) else {
                continue;
            };
            let mut next = mutation.clone();
            if !prototype {
                next.attrs.remove("argumentnames");
                next.attrs.remove("argumentdefaults");
            }
            for (name, input) in old_inputs {
                if let Some(active) = input.active {
                    let at = self.layout.block(&id).map_or(Pos2::ZERO, |b| b.at) + vec2(48.0, 48.0);
                    self.workspace.detach(&active, at);
                }
                if let Some(shadow) = input.shadow {
                    self.workspace.blocks.remove(&shadow);
                }
                if let Some(block) = self.workspace.blocks.get_mut(&id) {
                    block.inputs.remove(&name);
                }
            }
            for (kind, name, arg) in &inputs {
                let existing = self
                    .workspace
                    .blocks
                    .get(&id)
                    .and_then(|block| block.inputs.get(arg))
                    .and_then(|i| i.shadow.clone());
                if let Some(existing) = existing {
                    if prototype
                        && let Some(field) = self
                            .workspace
                            .blocks
                            .get_mut(&existing)
                            .and_then(|b| b.fields.get_mut("VALUE"))
                    {
                        field.text.clone_from(name);
                    }
                } else if prototype || *kind != 'b' {
                    let sid = self.new_id();
                    let (opcode, field, text) = if prototype {
                        (
                            if *kind == 'b' {
                                "argument_reporter_boolean"
                            } else {
                                "argument_reporter_string_number"
                            },
                            "VALUE",
                            name.as_str(),
                        )
                    } else if *kind == 'n' {
                        ("math_number", "NUM", "1")
                    } else {
                        ("text", "TEXT", "")
                    };
                    self.workspace.blocks.insert(
                        sid.clone(),
                        Block {
                            opcode: opcode.into(),
                            shadow: true,
                            fields: BTreeMap::from([(
                                field.into(),
                                Field {
                                    text: text.to_owned(),
                                    ..Field::default()
                                },
                            )]),
                            ..Block::default()
                        },
                    );
                    if let Some(block) = self.workspace.blocks.get_mut(&id) {
                        block.inputs.entry(arg.clone()).or_default().shadow = Some(sid);
                    }
                }
            }
            if let Some(block) = self.workspace.blocks.get_mut(&id) {
                block.mutation = Some(next);
            }
        }
        // §5.2 Two-phase rename of non-shadow argument reporters inside the definition stack.
        for (def_id, renames) in body_renames {
            let desc: Vec<Id> = self
                .workspace
                .descendants(&def_id)
                .into_iter()
                .map(str::to_owned)
                .collect();
            let mut updates: Vec<(Id, String)> = Vec::new();
            for bid in desc {
                if let Some(block) = self.workspace.blocks.get(&bid)
                    && !block.shadow
                    && matches!(
                        block.opcode.as_str(),
                        "argument_reporter_string_number" | "argument_reporter_boolean"
                    )
                    && let Some(cur) = block.fields.get("VALUE").map(|f| f.text.as_str())
                    && let Some((_, new_name)) = renames.iter().find(|(old_name, _)| old_name == cur)
                {
                    updates.push((bid, new_name.clone()));
                }
            }
            for (bid, new_name) in updates {
                if let Some(field) = self
                    .workspace
                    .blocks
                    .get_mut(&bid)
                    .and_then(|b| b.fields.get_mut("VALUE"))
                {
                    field.text = new_name;
                }
            }
        }
    }
}

const EXTENSION_FADE_HEIGHT: f32 = 15.0; // scratch-gui/src/components/gui/gui.css:250

fn extension_button_rects(extension: Rect) -> (Rect, Rect) {
    // The absolute container has a 1px content-box border, and ::before starts
    // at its outer left/top edges (scratch-gui/src/components/gui/gui.css:236-259).
    let button = extension.expand2(vec2(1.0, 0.0));
    let fade = Rect::from_min_size(
        button.left_top() - vec2(0.0, EXTENSION_FADE_HEIGHT),
        vec2(extension.width() + 0.5, EXTENSION_FADE_HEIGHT),
    );
    (button, fade)
}

// scratch-blocks core/css.js:969-976 (150px track with 8px margins).
const COLOUR_PICKER_WIDTH: f32 = 166.0;

fn color_sliders(
    ui: &mut egui::Ui,
    hsv: &mut egui::ecolor::Hsva,
    palette: Palette,
    alpha: bool,
) -> bool {
    let original = *hsv;
    let labels = [
        definitions::block_msg_or("COLOUR_HUE_LABEL", "Color"),
        definitions::block_msg_or("COLOUR_SATURATION_LABEL", "Saturation"),
        definitions::block_msg_or("COLOUR_BRIGHTNESS_LABEL", "Brightness"),
        "Transparency".into(),
    ];
    let labels = &labels[..if alpha { 4 } else { 3 }];
    for (index, label) in labels.iter().enumerate() {
        let current = if index == 3 {
            1.0 - hsv.a
        } else {
            [hsv.h, hsv.s, hsv.v][index]
        };
        let color = palette.get("valueReportForeground");
        // scratch-blocks core/css.js:1002-1014 (8px margins, 0.65rem, 10px gap).
        let readout_style =
            TextStyle::custom_family("\"Helvetica Neue\", Helvetica, sans-serif", 10.4);
        let label_style = readout_style.bold();
        let label_layout = rw_theme::text::layout(
            ui.ctx(),
            label,
            label_style,
            rw_theme::text::Overflow::Visible,
        );
        let readout = format!("{}", (current * 100.0).floor());
        let readout_layout = rw_theme::text::layout(
            ui.ctx(),
            &readout,
            readout_style,
            rw_theme::text::Overflow::Visible,
        );
        let baseline = label_layout.baseline.max(readout_layout.baseline);
        let descent = (label_layout.size.y - label_layout.baseline)
            .max(readout_layout.size.y - readout_layout.baseline);
        ui.add_space(8.0);
        let (header, _) = ui.allocate_exact_size(
            vec2(COLOUR_PICKER_WIDTH, baseline + descent),
            Sense::hover(),
        );
        for (layout, x) in [
            (&label_layout, 8.0),
            (&readout_layout, 18.0 + label_layout.size.x),
        ] {
            let at = header.min + vec2(x, baseline - layout.baseline);
            // These inline spans share the label baseline (field_colour_slider.js:95-121).
            #[cfg(target_arch = "wasm32")]
            if rw_theme::text::paint_opaque(
                ui.ctx(),
                ui.painter(),
                Rect::from_min_size(at, layout.size),
                layout,
                color,
                palette.get("valueReportBackground"),
            )
            .is_some()
            {
                continue;
            }
            layout.paint(ui.painter(), at, color);
        }
        // scratch-blocks core/css.js:969-989 (150x22 track, 8px horizontal
        // margins, 11px radius, and a 26px thumb with a 4px shadow).
        ui.add_space(8.0);
        let (row, _) = ui.allocate_exact_size(vec2(COLOUR_PICKER_WIDTH, 22.0), Sense::hover());
        let track = row.shrink2(vec2(8.0, 0.0));
        let response = ui.interact(
            track,
            ui.make_persistent_id(("colour-slider", index)),
            Sense::click_and_drag(),
        );
        let radius = 11.0_f32;
        let thumb_radius = 13.0;
        let sample_color = |fraction: f32| {
            let mut sample = *hsv;
            match index {
                0 => sample.h = fraction,
                1 => sample.s = fraction,
                2 => sample.v = fraction,
                _ => sample.a = 1.0 - fraction,
            }
            let [r, g, b, _] = sample
                .to_rgba_unmultiplied()
                .map(|v| (v * 255.0).round() as u8);
            let blend =
                |channel: u8| egui::lerp(255.0..=f32::from(channel), sample.a).round() as u8;
            if index == 3 {
                Color32::from_rgb(blend(r), blend(g), blend(b))
            } else {
                Color32::from_rgb(r, g, b)
            }
        };
        // field_colour_slider.js:130-167 puts 19 evenly spaced color stops
        // across the entire track. Add vertices in the caps to round the mesh.
        const SEGMENTS: u32 = 18;
        let mut fractions: Vec<_> = (0..=SEGMENTS)
            .map(|step| step as f32 / SEGMENTS as f32)
            .collect();
        for step in 1..=12 {
            let angle = std::f32::consts::FRAC_PI_2 * step as f32 / 12.0;
            let offset = radius * (1.0 - angle.cos()) / track.width();
            fractions.extend([offset, 1.0 - offset]);
        }
        fractions.sort_by(f32::total_cmp);
        let mut mesh = egui::Mesh::default();
        for (step, fraction) in fractions.into_iter().enumerate() {
            let x = egui::lerp(track.x_range(), fraction);
            let dx = (radius - (x - track.left()).min(track.right() - x)).max(0.0);
            let inset = radius - (radius * radius - dx * dx).max(0.0).sqrt();
            let position = fraction * SEGMENTS as f32;
            let stop = (position.floor() as u32).min(SEGMENTS - 1);
            let a = sample_color(stop as f32 / SEGMENTS as f32);
            let b = sample_color((stop + 1) as f32 / SEGMENTS as f32);
            let mix = |a: u8, b: u8| {
                egui::lerp(f32::from(a)..=f32::from(b), position - stop as f32).round() as u8
            };
            let color = Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()));
            mesh.colored_vertex(pos2(x, track.top() + inset), color);
            mesh.colored_vertex(pos2(x, track.bottom() - inset), color);
            if step > 0 {
                let v = 2 * step as u32;
                mesh.add_triangle(v - 2, v, v + 1);
                mesh.add_triangle(v - 2, v + 1, v - 1);
            }
        }
        ui.painter().add(egui::Shape::mesh(mesh));
        let thumb_x = egui::lerp(
            track.left() + thumb_radius..=track.right() - thumb_radius,
            current,
        );
        // CSS top:-1px places the center 12px below the track top.
        let thumb = pos2(thumb_x, track.top() + thumb_radius - 1.0);
        ui.painter()
            .circle_filled(thumb, thumb_radius + 4.0, Color32::from_black_alpha(38));
        ui.painter()
            .circle_filled(thumb, thumb_radius, Color32::WHITE);
        if let Some(pointer) = response
            .interact_pointer_pos()
            .filter(|_| response.dragged() || response.clicked())
        {
            let value = ((pointer.x - track.left() - thumb_radius)
                / (track.width() - 2.0 * thumb_radius))
                .clamp(0.0, 1.0);
            match index {
                0 => hsv.h = value,
                1 => hsv.s = value,
                2 => hsv.v = value,
                _ => hsv.a = 1.0 - value,
            }
        }
        // The next label's 8px margin collapses into this 20px margin.
        ui.add_space(if index == labels.len() - 1 {
            20.0
        } else {
            12.0
        });
    }
    *hsv != original
}

pub(crate) fn normalize_number(value: &str, arg: &definitions::Arg) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() && arg.min.is_none() && arg.kind != "field_angle" {
        return Some(String::new());
    }
    let parsed = trimmed.parse::<f64>().ok().filter(|n| n.is_finite())?;
    let mut number = parsed;
    if arg.kind == "field_angle" {
        number = (number + 180.0).rem_euclid(360.0) - 180.0;
        if number == -180.0 {
            number = 180.0;
        }
        return Some(if number == 0.0 {
            "0".to_owned()
        } else {
            number.to_string()
        });
    }
    let in_bounds = arg.min.is_none_or(|min| parsed >= min)
        && arg.max.is_none_or(|max| parsed <= max)
        && arg
            .precision
            .filter(|p| *p > 0.0)
            .is_none_or(|p| ((parsed / p).round() * p - parsed).abs() < 1e-9);
    if in_bounds {
        return Some(trimmed.to_owned());
    }
    if let Some(min) = arg.min {
        number = number.max(min);
    }
    if let Some(max) = arg.max {
        number = number.min(max);
    }
    if let Some(precision) = arg.precision.filter(|p| *p > 0.0) {
        number = (number / precision).round() * precision;
    }
    Some(if number == 0.0 {
        "0".to_owned()
    } else {
        number.to_string()
    })
}

pub(crate) fn restrict_number_input(value: &mut String, arg: &definitions::Arg) {
    let negative = arg.min.is_none_or(|min| min < 0.0);
    let decimal = arg.precision.is_none_or(|precision| precision < 1.0);
    let mut out = String::with_capacity(value.len());
    let mut seen_decimal = false;
    let mut seen_exp = false;
    for ch in value.chars() {
        let ch = if ch == ',' && decimal { '.' } else { ch };
        match ch {
            '0'..='9' => out.push(ch),
            '-' if negative => {
                if out.is_empty() || out.ends_with(['e', 'E']) {
                    out.push(ch);
                }
            }
            '+' if decimal && out.ends_with(['e', 'E']) => out.push(ch),
            '.' if decimal && !seen_decimal && !seen_exp => {
                seen_decimal = true;
                out.push(ch);
            }
            'e' | 'E' if decimal && !seen_exp && !out.is_empty() => {
                seen_exp = true;
                out.push(ch);
            }
            _ => {}
        }
    }
    *value = out;
}

fn is_tab_field(arg: &definitions::Arg) -> bool {
    matches!(
        arg.kind.as_str(),
        "field_input" | "field_number" | "field_numberdropdown" | "field_angle" | "field_note"
    )
}

pub(crate) fn tab_fields(
    workspace: &Workspace,
    layout: &Layout,
    root_id: &str,
) -> Vec<(Id, layout::FieldHit)> {
    fn visit<'a>(
        workspace: &'a Workspace,
        layout: &Layout,
        id: &'a str,
        visited: &mut rustc_hash::FxHashSet<&'a str>,
        out: &mut Vec<(Id, layout::FieldHit)>,
    ) {
        if !visited.insert(id) {
            return;
        }
        let Some(placed) = layout.block(id) else {
            return;
        };
        let Some(block) = workspace.blocks.get(id) else {
            return;
        };
        // Collect this block's inline text/number fields and value-input children sorted left-to-right.
        let mut items: Vec<(f32, Result<layout::FieldHit, &'a str>)> = Vec::new();
        for field in &placed.measure.fields {
            if is_tab_field(&field.arg) {
                items.push((field.rect.left(), Ok(field.clone())));
            }
        }
        for port in &placed.measure.ports {
            if !port.statement
                && let model::Socket::Input(_, name) = &port.socket
                && let Some(child) = block.inputs.get(name).and_then(Input::visible)
            {
                items.push((port.at.x, Err(child.as_str())));
            }
        }
        items.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, item) in items {
            match item {
                Ok(hit) => out.push((id.to_owned(), hit)),
                Err(child) => visit(workspace, layout, child, visited, out),
            }
        }
        for port in &placed.measure.ports {
            if port.statement
                && let model::Socket::Input(_, name) = &port.socket
                && let Some(child) = block.inputs.get(name).and_then(Input::visible)
            {
                visit(workspace, layout, child.as_str(), visited, out);
            }
        }
        if let Some(next) = block.next.as_deref() {
            visit(workspace, layout, next, visited, out);
        }
    }
    let mut out = Vec::new();
    let mut visited = rustc_hash::FxHashSet::default();
    visit(workspace, layout, root_id, &mut visited, &mut out);
    out
}

fn image(painter: &Painter, asset: egui::ImageSource<'static>, rect: Rect, flip_x: bool) {
    let uv = if flip_x {
        Rect::from_min_max(pos2(1.0, 0.0), pos2(0.0, 1.0))
    } else {
        Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))
    };
    if let Ok(egui::load::TexturePoll::Ready { texture }) =
        egui::Image::new(asset).load_for_size(painter.ctx(), rect.size())
    {
        painter.image(texture.id, rect, uv, Color32::WHITE);
    }
}

fn inline_corner_radius(height: f32, zoom: f32, is_round: bool) -> f32 {
    let base = if is_round {
        height * 0.5
    } else {
        // Scratch Blocks `TEXT_FIELD_CORNER_RADIUS = 1 * GRID_UNIT = 4wu` (block_render_svg_vertical.js:390).
        geometry::TEXT_FIELD_CORNER_RADIUS * zoom
    };
    // 本家は SVG と CSS の境界の差を埋める 0.5px を足す
    // (scratch-blocks/core/field_textinput.js:518-520)。
    base + 0.5 * zoom
}

fn inline_selection_colors(bg: Color32, fg: Color32) -> (Color32, Color32) {
    let luminance_sum = u16::from(bg.r()) + u16::from(bg.g()) + u16::from(bg.b());
    if luminance_sum > 384 {
        // Light field background (Three / HighContrast): classic light-blue selection highlight.
        (Color32::from_rgb(0xB3, 0xD7, 0xFF), fg)
    } else {
        // Dark field background (Dark blocks theme): high-contrast dark-mode blue highlight.
        (Color32::from_rgb(0x33, 0x67, 0xD1), Color32::WHITE)
    }
}

fn inline_field_colors(
    palette: Palette,
    settings: Option<&rw_addons::SettingsStore>,
) -> (Color32, Color32, Color32) {
    let custom = settings.and_then(rw_addons::SettingsStore::field_colors);
    let bg = custom.map_or_else(|| palette.get("textField"), |colors| colors.input);
    let fg = custom.map_or_else(|| palette.get("textFieldText"), |colors| colors.input_text);
    let shadow = match palette.get("fieldShadow") {
        Color32::TRANSPARENT => Color32::from_rgba_unmultiplied(255, 255, 255, 77),
        color => color,
    };
    (bg, fg, shadow)
}

/// Paint the `dropdown-arrow.svg` chevron with `egui::Painter`, for the places that draw in
/// screen space outside the block solid batch (`scratch-blocks/media/dropdown-arrow.svg`,
/// `dropdown-arrow-dark.svg`, `high-contrast-media/blocks-media/dropdown-arrow.svg`).
///
/// The block solid batch bakes the same two outlines in `geometry::push_dropdown_arrow`; here the
/// analytic AA fringe vertex encoding would be meaningless, so the polygons are filled directly
/// with egui's own concave-capable fan and the shadow's 10% alpha is preserved.
fn paint_dropdown_chevron(painter: &Painter, rect: Rect, color: Color32) {
    // `<g opacity="0.1" fill="#231f20">` then the tinted inner path. The chevron is drawn in
    // screen pixels, so its authored arcs flatten for the current device scale.
    let flatten = geometry::Flatten::new(1.0, painter.pixels_per_point());
    let shadow = geometry::dropdown_arrow_path(rect, true, flatten);
    fill_polygon(
        painter,
        &shadow,
        Color32::from_rgba_unmultiplied(0x23, 0x1f, 0x20, 26),
    );
    let arrow = geometry::dropdown_arrow_path(rect, false, flatten);
    fill_polygon(painter, &arrow, color);
}

/// Triangle-fan fill of a star-shaped polygon around its centroid.
fn fill_polygon(painter: &Painter, polygon: &[Pos2], color: Color32) {
    if polygon.len() < 3 {
        return;
    }
    let center = polygon
        .iter()
        .fold(Vec2::ZERO, |sum, p| sum + p.to_vec2())
        / polygon.len() as f32;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center.to_pos2(), color);
    for point in polygon {
        mesh.colored_vertex(*point, color);
    }
    for index in 0..polygon.len() as u32 {
        let next = (index + 1) % polygon.len() as u32;
        mesh.add_triangle(0, 1 + index, 1 + next);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Compute the screen-space rect for an inline text/number field editor matching
/// `scratch-blocks`'s `FieldTextInput.resizeEditor_` (`field_textinput.js:495-530`)
/// and RustWarp's `layout.rs` pill metrics.
#[allow(clippy::too_many_arguments)]
pub(crate) fn inline_pill_rect(
    base_rect: Rect,
    text_width: f32,
    zoom: f32,
    bounds: Rect,
    rtl: bool,
    is_shadow: bool,
    has_arrow: bool,
    shape_scale: rw_addons::theme::ShapeScale,
) -> Rect {
    let zoom = zoom.max(0.05);
    let metrics = geometry::BlockMetrics::from(shape_scale);
    // 本家は入力するたびにブロックを再配置し、編集欄をそのブロック幅に合わせる
    // (scratch-blocks/core/field.js:664-689, core/field_textinput.js:475-508)。
    let text_world = text_width / zoom;
    let arrow_world = if has_arrow {
        metrics.dropdown_arrow_padding + geometry::FIELD_DROPDOWN_ARROW_SIZE
    } else {
        0.0
    };
    let base_world = text_world + metrics.editable_field_padding + arrow_world;
    let (natural_width, width_world) = if is_shadow {
        let natural = base_world + 2.0 * metrics.padding;
        (natural, natural.max(metrics.shadow_width))
    } else {
        // 影でない文字欄には箱があり、両側に BOX_FIELD_PADDING が入る
        // (scratch-blocks/core/field_textinput.js:120-139, core/field.js:478-497)。
        let natural = base_world + 2.0 * metrics.box_field_padding;
        (natural, natural.max(metrics.field_width_min_edit))
    };
    let measured_w = width_world * zoom;

    // Never shrink narrower than `base_rect` so the opaque pill always completely covers the
    // underlying static block text (zero double-drawn ghost text underneath while backspacing).
    let desired_w = measured_w.max(base_rect.width());
    let max_w = if bounds.is_positive() && bounds.width() > 16.0 {
        (bounds.width() - 8.0).max(base_rect.width())
    } else {
        desired_w
    };
    let width = desired_w.min(max_w);

    // 最小幅へ広がるときは元の欄の中心から左右へ広げる。文字に合わせて広がるときは、
    // 本家が下のブロックをその場で組み直すので欄の端に付いたままになる
    // (scratch-blocks/core/field_textinput.js:515)。
    let center_expansion = if natural_width < width_world {
        ((width - base_rect.width()) / 2.0).max(0.0)
    } else {
        0.0
    };

    let min_x = if rtl {
        let mut left = base_rect.right() - width + center_expansion;
        if bounds.is_positive() && left < bounds.left() + 4.0 {
            left = (bounds.left() + 4.0).min(base_rect.left());
        }
        left
    } else {
        let mut left = base_rect.left() - center_expansion;
        if bounds.is_positive() && left + width > bounds.right() - 4.0 {
            left = (bounds.right() - 4.0 - width).max(bounds.left() + 4.0);
        }
        left
    };

    // scratch-blocks/core/field_textinput.js:505 (FIELD_HEIGHT_MAX_EDIT = 32wu)
    let height = base_rect.height().min(geometry::FIELD_HEIGHT_MAX_EDIT * zoom);
    Rect::from_min_size(pos2(min_x, base_rect.top()), vec2(width, height))
}

#[allow(clippy::too_many_arguments)]
fn show_inline_field_editor(
    ui: &egui::Ui,
    area_id: WidgetId,
    edit_id: WidgetId,
    value: &mut String,
    selection: &mut Option<(usize, usize)>,
    fresh: bool,
    arg: &definitions::Arg,
    opcode: &str,
    base_rect: Rect,
    zoom: f32,
    is_shadow: bool,
    is_round: bool,
    numeric: bool,
    bounds: Rect,
    border_color: Color32,
    palette: Palette,
    settings: Option<&rw_addons::SettingsStore>,
    keypad_interacted: bool,
) -> Rect {
    // #4: a keypad press is a press on the field, never a click-outside, so the editor must keep
    // its caret and stay in the focused paint path for that frame.
    let had_focus = ui.memory(|m| m.has_focus(edit_id)) || keypad_interacted;
    if (had_focus || fresh)
        && let Some(settings) = settings
        && settings.step_number(ui, value)
    {
        if numeric {
            restrict_number_input(value, arg);
        }
        if let Some(mut edit_state) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
            let len = value.chars().count();
            edit_state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(len),
                )));
            egui::TextEdit::store_state(ui.ctx(), edit_id, edit_state);
        }
        let len = value.chars().count();
        *selection = Some((len, len));
    }

    let (field_bg, field_fg, field_shadow) = inline_field_colors(palette, settings);
    let (selection_bg, selection_fg) = inline_selection_colors(field_bg, field_fg);
    // The editor replaces the field's own text, so it shapes with that field's direction: a
    // `math_number` value stays LTR even in an RTL locale (scratch-blocks/core/field.js:641-648).
    let world_text_style = layout::block_text_style(settings, geometry::FIELD_TEXT_FONT_SIZE)
        .direction(layout::block_field_direction(opcode, rw_i18n::is_rtl()));
    let screen_text_style = TextStyle {
        size: (world_text_style.size * zoom).max(1.0),
        ..world_text_style
    };
    let display_value = layout::block_field_display_text(value);
    let text_w = rw_theme::text::measure_width(ui.ctx(), &display_value, screen_text_style);
    let rtl = rw_i18n::is_rtl();
    let has_arrow = arg.kind == "field_numberdropdown";
    let shape_scale = settings.map_or(
        rw_addons::theme::ShapeScale::DEFAULT,
        rw_addons::SettingsStore::shape_scale,
    );
    let pill_rect = inline_pill_rect(
        base_rect, text_w, zoom, bounds, rtl, is_shadow, has_arrow, shape_scale,
    );
    let corner_radius = inline_corner_radius(pill_rect.height(), zoom, is_round);
    // scratch-blocks/core/css.js:750 (`box-shadow: 0px 0px 0px 4px $colour_fieldShadow`)
    let glow_spread = geometry::GRID_UNIT * zoom;
    // Scale 1wu border proportionally with zoom (`scratch-blocks/core/field_textinput.js:509`).
    let border_width = 1.0 * zoom;

    if fresh {
        let len = value.chars().count();
        ui.memory_mut(|m| m.request_focus(edit_id));
        let mut edit_state = egui::TextEdit::load_state(ui.ctx(), edit_id).unwrap_or_default();
        edit_state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(len),
            )));
        egui::TextEdit::store_state(ui.ctx(), edit_id, edit_state);
        *selection = Some((0, len));
    }

    let max_pad = ((pill_rect.width() * 0.25).floor() as i32).clamp(1, 64);
    let side_pad = ((geometry::EDITABLE_FIELD_PADDING * zoom).round() as i32).clamp(2, max_pad) as i8;
    let arrow_pad = if has_arrow {
        (((geometry::DROPDOWN_ARROW_PADDING + geometry::FIELD_DROPDOWN_ARROW_SIZE) * zoom).round()
            as i32)
            .clamp(8, max_pad.max(8)) as i8
    } else {
        side_pad
    };
    let inner_margin = if rtl {
        Margin {
            left: arrow_pad,
            right: side_pad,
            top: 0,
            bottom: 0,
        }
    } else {
        Margin {
            left: side_pad,
            right: arrow_pad,
            top: 0,
            bottom: 0,
        }
    };

    let response = egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .fixed_pos(pill_rect.min)
        .fade_in(false)
        .constrain(false)
        .show(ui.ctx(), |ui| {
            ui.set_min_size(pill_rect.size());
            ui.set_max_size(pill_rect.size());
            ui.set_clip_rect(pill_rect.expand(glow_spread + border_width + 2.0));
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.spacing_mut().interact_size = Vec2::ZERO;

            // 1. Outer focus glow matching `.blocklyWidgetDiv.fieldTextInput`
            //    `box-shadow: 0px 0px 0px 4px $colour_fieldShadow` (scaled by zoom).
            ui.painter().rect_filled(
                pill_rect.expand(glow_spread),
                (corner_radius + glow_spread).min(255.0),
                field_shadow,
            );
            // 2. Opaque field pill background covering the static block field text underneath.
            ui.painter()
                .rect_filled(pill_rect, corner_radius.min(255.0), field_bg);
            // 3. 1wu (scaled) stroke matching the shadow block's tertiary outline.
            ui.painter().rect_stroke(
                pill_rect,
                corner_radius.min(255.0),
                Stroke::new(border_width, border_color),
                StrokeKind::Middle,
            );

            let visuals = ui.visuals_mut();
            visuals.override_text_color = Some(field_fg);
            visuals.extreme_bg_color = Color32::TRANSPARENT;
            visuals.text_edit_bg_color = Some(Color32::TRANSPARENT);
            visuals.selection = egui::style::Selection {
                bg_fill: selection_bg,
                stroke: Stroke::new(1.0, selection_fg),
            };
            visuals.text_cursor.stroke = Stroke::new((1.25 * zoom).clamp(1.0, 2.5), field_fg);
            visuals.ime_composition.active_underline_stroke =
                Stroke::new((2.0 * zoom).clamp(1.0, 3.0), field_fg);
            visuals.ime_composition.inactive_underline_stroke =
                Stroke::new((1.0 * zoom).clamp(1.0, 2.0), field_fg.gamma_multiply(0.7));

            // scratch-blocks core/css.js:468-473,721-734 uses weight 500 for
            // both the SVG label and HTML input. Use the workspace style and
            // transparent glyph coverage over both the pill and the selection.
            let resp = ui.add(
                rw_theme::TextInput::unframed(value, pill_rect, screen_text_style, field_fg)
                    .id(edit_id)
                    .margin(inner_margin)
                    // #4: `.blocklyHtmlInput` sets no `text-overflow`, so the field never elides
                    // its value to `…` (scratch-blocks core/css.js:721-735).
                    .clip_overflow()
                    .centered(true),
            );
            if has_arrow {
                // scratch-blocks/core/field_textdropdown.js:99, field_dropdown.js:125,129
                let arrow_size = geometry::FIELD_DROPDOWN_ARROW_SIZE * zoom;
                // 編集欄の矢印はブロック上の位置計算ではなく、右端から 11px の決め打ち
                // (scratch-blocks/core/field_textinput.js:256-260)。
                let arrow_pad_edge = 11.0 * zoom;
                let arrow_x = if rtl {
                    pill_rect.left() + arrow_pad_edge
                } else {
                    pill_rect.right() - arrow_pad_edge - arrow_size
                };
                let arrow_y = pill_rect.top() + geometry::FIELD_DROPDOWN_ARROW_Y * zoom;
                paint_dropdown_chevron(
                    ui.painter(),
                    Rect::from_min_size(pos2(arrow_x, arrow_y), Vec2::splat(arrow_size)),
                    field_fg,
                );
            }
            resp
        })
        .inner;

    if numeric && response.changed() {
        restrict_number_input(value, arg);
    }
    if response.changed() {
        ui.ctx().request_repaint();
    }
    if fresh {
        let len = value.chars().count();
        response.request_focus();
        if let Some(mut edit_state) = egui::TextEdit::load_state(ui.ctx(), response.id) {
            edit_state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(len),
                )));
            egui::TextEdit::store_state(ui.ctx(), response.id, edit_state);
        }
        *selection = Some((0, len));
    } else if keypad_interacted {
        // #4: `edit_keypad` runs before this editor in `show`, so the press it handled looks like a
        // "click outside the pill rect" to `TextEdit` and egui surrenders focus mid-frame. Scratch
        // Blocks keeps one live `<input>` for both the keypad and the caret
        // (`core/field_number.js:239-277`), so reclaim focus after the widget has run and re-apply
        // the caret position the keypad stored.
        reclaim_inline_field_focus(ui.ctx(), edit_id, value, selection);
        ui.ctx().request_repaint();
    } else if response.has_focus()
        && let Some(edit_state) = egui::TextEdit::load_state(ui.ctx(), response.id)
        && let Some(range) = edit_state.cursor.char_range()
    {
        let a: usize = range.primary.index.min(range.secondary.index).into();
        let b: usize = range.primary.index.max(range.secondary.index).into();
        *selection = Some((a, b));
    }

    pill_rect
}

/// Re-focus the inline block field after a numpad press and re-apply the caret it stored.
///
/// `edit_keypad` runs before `show_inline_field_editor` in `Editor::show`, so the pointer press it
/// consumed arrives at egui as "a primary press outside the focused text edit" and egui surrenders
/// the field's focus on that frame (egui-0.37 `surrender_focus_on: Presses`, `context.rs:1845-1853`).
/// Scratch Blocks instead keeps a single live `<input>` shared by the keypad and the caret
/// (`scratch-blocks/core/field_number.js:239-277`), so the field must stay focused and the caret
/// must land after the digit the keypad wrote. Discord #4 showed the consequence of not doing
/// this: the pill lost its caret and fell through to the unfocused overflow branch.
fn reclaim_inline_field_focus(
    ctx: &egui::Context,
    edit_id: WidgetId,
    value: &str,
    selection: &mut Option<(usize, usize)>,
) {
    ctx.memory_mut(|memory| memory.request_focus(edit_id));
    // Prefer the caret `edit_keypad` stored; fall back to the tracked selection the caller keeps
    // when the editor has no state yet, so a one-digit entry always leaves a valid, in-range caret.
    let stored = egui::TextEdit::load_state(ctx, edit_id)
        .and_then(|state| state.cursor.char_range())
        .map_or(*selection, |range| {
            let a: usize = range.primary.index.min(range.secondary.index).into();
            let b: usize = range.primary.index.max(range.secondary.index).into();
            Some((a, b))
        });
    let len = value.chars().count();
    let (a, b) = stored.unwrap_or((len, len));
    *selection = Some((a.min(len), b.min(len)));
}

fn theme_frame(palette: Palette) -> Frame {
    Frame::new()
        .inner_margin(Margin::same(4))
        .corner_radius(4)
        .fill(palette.get("contextMenuBackground"))
        .stroke(Stroke::new(1.0, palette.get("contextMenuBorder")))
}

// ---------------------------------------------------------------------------
// `.blocklyDropDownDiv` / `.valueReportBox` geometry (scratch-blocks core/css.js:239-268,346-362).
// The visual-report bubble is the same drop-down element as a field menu, so it shares
// `dropdown_ui`'s frame, shadow and caret painters.
// ---------------------------------------------------------------------------

/// `padding: 4px` + `border: 1px solid` on each side (scratch-blocks core/css.js:245-248).
const VALUE_REPORT_INSETS: f32 = 2.0 * (1.0 + 4.0);
/// `.blocklyDropDownDiv { border-radius: 4px; }` (scratch-blocks core/css.js:247).
const VALUE_REPORT_RADIUS: f32 = 4.0;
/// `.valueReportBox { min-width: 50px; max-width: 300px; max-height: 200px; }`
/// (scratch-blocks core/css.js:346-362).
const VALUE_REPORT_MIN_W: f32 = 50.0;
const VALUE_REPORT_MAX_W: f32 = 300.0;
const VALUE_REPORT_MAX_H: f32 = 200.0;
/// `.valueReportBox { font-size: .8em; }` (scratch-blocks core/css.js:362) against the 16px
/// document font size — scratch-gui only sets `font-family` on `body` (src/css/typography.css:1-3).
const VALUE_REPORT_FONT_SIZE: f32 = 0.8 * 16.0;
/// `Blockly.DropDownDiv.ANIMATION_TIME = 0.25` and `transition: transform .25s, opacity .25s`
/// (scratch-blocks core/dropdowndiv.js:96,127-129).
const VALUE_REPORT_ANIMATION: f64 = 0.25;
/// `.blocklyDropDownArrow` tip: a 16px square rotated 45° reaches 16/√2 px past the box edge
/// (scratch-blocks core/dropdowndiv.js:68,326-327; core/css.js:258-268).
const VALUE_REPORT_CARET_LIFT: f32 = 16.0 * std::f32::consts::FRAC_1_SQRT_2;

/// CSS `ease` = `cubic-bezier(0.25, 0.1, 0.25, 1)`, the initial value of
/// `transition-timing-function` applied by the drop-down's `transition`
/// (scratch-blocks core/dropdowndiv.js:127-129; CSS Transitions Level 1 §2).
fn css_ease(t: f32) -> f32 {
    const X1: f32 = 0.25;
    const Y1: f32 = 0.1;
    const X2: f32 = 0.25;
    const Y2: f32 = 1.0;
    let sample = |a: f32, b: f32, u: f32| {
        let v = 1.0 - u;
        3.0 * v * v * u * a + 3.0 * v * u * u * b + u * u * u
    };
    let slope = |a: f32, b: f32, u: f32| {
        let v = 1.0 - u;
        3.0 * v * v * a + 6.0 * v * u * (b - a) + 3.0 * u * u * (1.0 - b)
    };
    let mut u = t;
    for _ in 0..8 {
        let error = sample(X1, X2, u) - t;
        if error.abs() < 1e-5 {
            break;
        }
        let derivative = slope(X1, X2, u);
        if derivative.abs() < 1e-6 {
            break;
        }
        u = (u - error / derivative).clamp(0.0, 1.0);
    }
    sample(Y1, Y2, u)
}

/// Paint a `white-space: pre-wrap` + `text-align: center` box (scratch-blocks core/css.js:349-361):
/// every wrapped line is centred inside `width`.
fn paint_centered_lines(
    painter: &Painter,
    layout: &rw_theme::text::TextLayout,
    left: f32,
    top: f32,
    width: f32,
    color: Color32,
) {
    let mut y = top;
    for line in &layout.lines {
        let x = left + (width - line.width) * 0.5;
        rw_theme::text::paint_baseline(
            painter,
            pos2(x, y + line.baseline),
            &line.text,
            layout.style,
            color,
        );
        y += line.height;
    }
}

fn blend_srgb(fg: Color32, alpha: f32, bg: Color32) -> Color32 {
    let mix = |a: u8, b: u8| -> u8 {
        (f32::from(a) * alpha + f32::from(b) * (1.0 - alpha))
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(mix(fg.r(), bg.r()), mix(fg.g(), bg.g()), mix(fg.b(), bg.b()))
}

/// Scratch-blocks `.blocklyDropDownDiv`, `.blocklyDropDownArrow`, `.goog-menuitem`, and
/// TurboWarp `editor-searchable-dropdowns` (`.u-dropdown-searchbar`) styling & geometry helpers.
mod dropdown_ui {
    use egui::Shape;

    use super::{
        Color32, Painter, Pos2, Rect, Stroke, TextStyle, Vec2, blend_srgb, geometry, layout, pos2,
        vec2,
    };

    const ITEM_FONT_SIZE: f32 = 13.0; // scratch-blocks core/css.js:1108–1109
    const ITEM_RIGHT_EM: f32 = 7.0; // scratch-blocks core/css.js:1113–1115
    // The drop-down border and padding are on each side (scratch-blocks core/css.js:245–248).
    pub(super) const FRAME_INSETS: f32 = 2.0 * (1.0 + 4.0);
    pub(super) const PADDING_Y: f32 = 20.0; // scratch-blocks core/dropdowndiv.js:89
    /// `Blockly.DropDownDiv.ANIMATION_TIME = 0.25` (`transition: transform .25s, opacity .25s`).
    pub(super) const ANIMATION_TIME: f64 = 0.25; // scratch-blocks core/dropdowndiv.js:96,126-129
    /// `.blocklyDropDownDiv .goog-menuitem`: `min-height: 24px` + `padding: 4px 0` (content-box).
    pub(super) const ROW_H: f32 = 32.0;
    /// `.blocklyDropDownContent`: `max-height: 300px`.
    pub(super) const CONTENT_MAX_H: f32 = 300.0;
    /// `.u-dropdown-searchbar` content line box.
    ///
    /// The reference search field's border box is 34 CSS px tall: 32px of white interior (content
    /// plus `padding: 0.5rem`) between the two 1px borders, captured at DPR 2 in
    /// `20_1578418530532069407_1.png`. That is `8px + 8px` padding (`userscript.css:7`) + `1px +
    /// 1px` border (`userscript.css:5`) around a 16px line box, which is what a 13px
    /// `line-height: normal` input resolves to (`userscript.css:10`).
    pub(super) const SEARCH_LINE_H: f32 = 16.0;
    /// `.u-dropdown-searchbar { padding: 0.5rem }` = 8px on every side (userscript.css:7).
    pub(super) const SEARCH_PAD_H: f32 = 8.0;
    /// `.u-dropdown-searchbar { border: 1px solid }` (userscript.css:5).
    pub(super) const SEARCH_BORDER_W: f32 = 1.0;
    /// The search field's border box: line box plus padding and border on each side
    /// (userscript.css:5-10) — the 34px the reference lays out.
    pub(super) const SEARCH_RESERVE_H: f32 =
        SEARCH_LINE_H + 2.0 * SEARCH_PAD_H + 2.0 * SEARCH_BORDER_W;
    /// The addon creates the search field as `<input type="text">` with no `size` attribute
    /// override, so the UA's default `size="20"` applies
    /// (`editor-searchable-dropdowns/userscript.js:55-65`).
    const SEARCH_SIZE_CHARS: f32 = 20.0;
    /// `.blocklyDropDownDiv .goog-menuitem` left padding (`28px` for checkmark column).
    pub(super) const ITEM_PAD_LEFT: f32 = 28.0;
    /// `.blocklyDropDownDiv .goog-menu-noaccel .goog-menuitem` minimum right padding (`20px`).
    pub(super) const ITEM_PAD_RIGHT: f32 = 20.0;
    /// Extra right padding for dropdown auto-sizing matching `.goog-menuitem` (`padding-right: 7em`)
    /// so localized rows like `リスト「! List」を削除する` fit comfortably without truncation.
    pub(super) const MENU_RIGHT_PAD: f32 = 56.0;
    /// `.blocklyDropDownDiv .goog-menuitem` top padding (`4px`).
    const ITEM_PAD_TOP: f32 = 4.0;
    /// `Blockly.DropDownDiv.ARROW_SIZE = 16`.
    const ARROW_SIZE: f32 = 16.0;
    /// `Blockly.DropDownDiv.ARROW_HORIZONTAL_PADDING = 12`.
    const ARROW_HORIZONTAL_PADDING: f32 = 12.0;
    /// `.arrowTop { border-top-left-radius: 4px; }` / `.arrowBottom { border-bottom-right-radius: 4px; }`.
    const ARROW_TIP_RADIUS: f32 = 4.0;

    pub(super) fn item_style() -> TextStyle {
        TextStyle::gui(ITEM_FONT_SIZE).bold()
    }

    /// Intrinsic border-box width of the addon's search `<input>`.
    ///
    /// The addon inserts a bare `<input type="text">` with only the `.u-dropdown-searchbar`
    /// class (`editor-searchable-dropdowns/userscript.js:55-65`), so the UA default `size="20"`
    /// applies. The HTML Standard defines that width as the advance of N "0" characters in the
    /// element's font, plus its padding and border (HTML Standard §4.10.5.3.4, "the input
    /// element's size concept"). The font is inherited from `.blocklyDropDownDiv`
    /// (`font-family: "Helvetica Neue", Helvetica, sans-serif`, `core/css.js:231-232`) at the
    /// addon's `font-size: 13px; font-weight: bold` (`userscript.css:10-11`).
    pub(super) fn search_field_intrinsic_w(ctx: &egui::Context) -> f32 {
        let style = item_style();
        let column = rw_theme::text::measure_width(ctx, "0", style);
        column * SEARCH_SIZE_CHARS + 2.0 * SEARCH_PAD_H + 2.0 * SEARCH_BORDER_W
    }

    /// Content-box width of a searchable drop-down.
    ///
    /// The addon's field is `width: 100%; box-sizing: border-box` inside
    /// `.blocklyDropdownMenu { padding: 0 }` (`editor-searchable-dropdowns/userscript.css:2-3`,
    /// `scratch-blocks/core/css.js:844-846`), so the field's border box is exactly the drop-down's
    /// content box — the value `min_menu_w` holds. `theme_frame` then adds the drop-down's own
    /// `padding: 4px` + `border: 1px` per side, matching the reference's
    /// field-plus-`FRAME_INSETS` body width.
    pub(super) fn search_menu_content_w(ctx: &egui::Context) -> f32 {
        search_field_intrinsic_w(ctx)
    }

    pub(super) fn sound_content_width(widest_label: f32) -> f32 {
        // Checkable entries retain both CSS paddings (scratch-blocks core/field_dropdown.js:200–204,
        // core/css.js:1112–1142).
        (widest_label + ITEM_PAD_LEFT + ITEM_RIGHT_EM * ITEM_FONT_SIZE).round()
    }

    pub(super) fn sound_field_anchor(
        ctx: &egui::Context,
        block: &layout::PlacedBlock,
        settings: Option<&rw_addons::SettingsStore>,
    ) -> Option<Rect> {
        // Shadow dropdowns have no field box. Use the text and arrow bounds of the field group,
        // then extend from its top left by the full field size (core/field_dropdown.js:139–154,232–241).
        let (anchor, label) = block.measure.decorations.iter().find_map(|visual| match visual {
            layout::Visual::Text { at, text, .. } => Some((*at, text.as_str())),
            _ => None,
        })?;
        let arrow = block.measure.decorations.iter().find_map(|visual| match visual {
            layout::Visual::Image { source, rect, .. } if source == "dropdown-arrow.svg" => {
                Some(*rect)
            }
            _ => None,
        })?;
        // The SVG text uses a middle baseline and substitutes NBSP for empty text
        // (scratch-blocks core/field.js:247–255,629–644).
        let label = if label.is_empty() { "\u{00a0}" } else { label };
        let style = layout::block_text_style(settings, geometry::FIELD_TEXT_FONT_SIZE);
        let size = rw_theme::text::measure(ctx, label, style);
        let label_rect = Rect::from_min_size(anchor - vec2(0.0, size.y / 2.0), size);
        let field_size = vec2(
            size.x + geometry::EDITABLE_FIELD_PADDING
                + geometry::DROPDOWN_ARROW_PADDING
                + geometry::FIELD_DROPDOWN_ARROW_SIZE,
            geometry::FIELD_HEIGHT,
        );
        Some(
            Rect::from_min_size(label_rect.union(arrow).min, field_size)
                .translate(block.at.to_vec2()),
        )
    }

    pub(super) fn position(field: Rect, size: Vec2, bounds: Rect, progress: f32) -> (Pos2, bool) {
        // scratch-blocks core/dropdowndiv.js:280–314,329–335
        let above = field.bottom() + size.y > bounds.bottom()
            && field.top() - size.y >= bounds.top();
        let x = (field.center().x - size.x / 2.0)
            .min(bounds.right() - size.x)
            .max(bounds.left());
        let gap = PADDING_Y * progress;
        let y = if above {
            field.top() - size.y - gap
        } else {
            field.bottom() + gap
        };
        (pos2(x, y), above)
    }

    fn fill_luma(c: Color32) -> f32 {
        0.2126 * f32::from(c.r()) + 0.7152 * f32::from(c.g()) + 0.0722 * f32::from(c.b())
    }

    /// Compute the exact items viewport height (never clipping the bottom-most visible row when
    /// scrolled to the top, and never collapsing to egui's 64px `min_scrolled_size`).
    pub(super) fn viewport_height(total_rows: usize, max_items_h: f32) -> (f32, bool) {
        if total_rows == 0 {
            return (0.0, false);
        }
        let content_h = total_rows as f32 * ROW_H;
        if content_h <= max_items_h {
            (content_h, false)
        } else {
            let visible_rows = (max_items_h / ROW_H).floor().max(1.0);
            (visible_rows * ROW_H, true)
        }
    }

    /// Resolve `.u-dropdown-searchbar` `(background, text, border)` colors matching
    /// TurboWarp's `editor-searchable-dropdowns/userscript.css` across Light/Dark GUI and
    /// Three/Dark/HighContrast/color-on-white block palettes.
    pub(super) fn search_colors(
        dd_fill: Color32,
        dd_text: Color32,
        focused: bool,
        hovered: bool,
    ) -> (Color32, Color32, Color32) {
        let luma = fill_luma(dd_fill);
        if luma > 220.0 {
            // Color-on-white / white dropdown surface (`color_on_white.css`)
            let fg = Color32::from_rgb(0x57, 0x5E, 0x75);
            let border = Color32::from_black_alpha(38);
            let bg = if focused {
                blend_srgb(Color32::BLACK, 0.08, dd_fill)
            } else if hovered {
                blend_srgb(Color32::BLACK, 0.05, dd_fill)
            } else {
                blend_srgb(Color32::BLACK, 0.03, dd_fill)
            };
            return (bg, fg, border);
        }
        let border = if luma < 60.0 {
            // Dark block palette (`color_on_black.css`: `rgba(255, 255, 255, 0.15)`)
            Color32::from_white_alpha(38)
        } else {
            // Standard `userscript.css`: `hsla(0, 0%, 0%, 0.15)`
            Color32::from_black_alpha(38)
        };
        if focused {
            // `.u-dropdown-searchbar:focus { background-color: white; color: black; }`
            (Color32::WHITE, Color32::BLACK, border)
        } else {
            let white_alpha = if hovered { 0.50 } else { 0.25 };
            let bg = blend_srgb(Color32::WHITE, white_alpha, dd_fill);
            let dark_text = dd_text.r() < 128 && dd_text.g() < 128 && dd_text.b() < 128;
            let fg = if dark_text { dd_text } else { Color32::WHITE };
            (bg, fg, border)
        }
    }

    /// Resolve `.goog-option-selected .goog-menuitem-checkbox` checkmark color:
    /// `scratch-blocks/media/sprites.png` (`-48px -16px`) renders a dark (`#000000`) checkmark on
    /// Three/HighContrast/colored dropdowns, while Dark blocks invert to light for legibility.
    pub(super) fn checkmark_color(dd_fill: Color32, dd_text: Color32) -> Color32 {
        if fill_luma(dd_fill) < 60.0 {
            dd_text
        } else {
            Color32::BLACK
        }
    }

    /// 3-pass soft drop shadow approximating `.blocklyDropDownDiv`'s
    /// `box-shadow: 0px 0px 8px 1px dropDownShadow` (`rgba(0, 0, 0, .3)`).
    pub(super) fn shadow_shape(box_rect: Rect, shadow_color: Color32, opacity: f32) -> Shape {
        let base_alpha = if shadow_color.a() > 0 {
            f32::from(shadow_color.a()) / 255.0
        } else {
            0.3
        };
        let rgb = Color32::from_rgb(shadow_color.r(), shadow_color.g(), shadow_color.b());
        let passes = [(6.5_f32, 0.16_f32), (3.5, 0.28), (1.5, 0.42)];
        let shapes = passes
            .into_iter()
            .map(|(expand, factor)| {
                let alpha = (base_alpha * factor * opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
                Shape::rect_filled(
                    box_rect.expand(expand),
                    4.0 + expand * 0.5,
                    Color32::from_rgba_unmultiplied(rgb.r(), rgb.g(), rgb.b(), alpha),
                )
            })
            .collect();
        Shape::Vec(shapes)
    }

    /// Compute the outer border polyline (from left foot around the 4px rounded tip to right foot)
    /// and the seamless interior-overlapping fill polygon for `.blocklyDropDownArrow`.
    ///
    /// Exact CSS box model (`scratch-blocks/core/css.js:239-267,332-344`,
    /// `core/dropdowndiv.js:303-328`):
    /// - `.blocklyDropDownDiv` has `border: 1px solid` (`BORDER_SIZE = 1`), so its padding box
    ///   (containing block for `position: absolute; left: 0; top: 0`) starts at
    ///   `(box_rect.left() + 1, box_rect.top() + 1)`.
    /// - `.blocklyDropDownArrow` is `width: 16px; height: 16px` (`box-sizing: content-box`) plus
    ///   1px borders on two adjacent sides (`.arrowTop` / `.arrowBottom`), giving a 17×17
    ///   border-box whose `transform-origin: 50% 50%` sits at `(8.5, 8.5)`.
    /// - `dropdowndiv.js:303-322` places `arrowX = clamp(target_x - box_rect.left() - 8, 12,
    ///   width - 28)` in the padding box, so the rotated arrow's center lands at
    ///   `box_rect.left() + 1 + arrowX + 8.5` (`target_x + 1.5` when unclamped; Discord #17).
    pub(super) fn arrow_geometry(
        box_rect: Rect,
        target_x: f32,
        above: bool,
    ) -> (Vec<Pos2>, Vec<Pos2>) {
        // 16px content + 1px border -> 17x17 border-box (`half = 8.5`); 1px stroke centerline at ±8.0.
        let half = (ARROW_SIZE + 1.0) * 0.5;
        let stroke_half = half - 0.5;
        let stroke_tip_radius = ARROW_TIP_RADIUS - 0.5;
        let half_diag = stroke_half * std::f32::consts::SQRT_2;
        let max_arrow_x = (box_rect.width() - ARROW_HORIZONTAL_PADDING - ARROW_SIZE)
            .max(ARROW_HORIZONTAL_PADDING);
        let arrow_x = (target_x - box_rect.left() - ARROW_SIZE * 0.5)
            .clamp(ARROW_HORIZONTAL_PADDING, max_arrow_x);
        let cx = box_rect.left() + 1.0 + arrow_x + half;
        let edge_y = if above {
            box_rect.bottom()
        } else {
            box_rect.top()
        };
        let dir = if above { 1.0_f32 } else { -1.0_f32 };
        // `arrowY = -9` (top) or `height - 10` (bottom) inside the padding box (`+1`), plus
        // `half = 8.5` -> `edge_y - dir * 0.5` (`dropdowndiv.js:326-327`).
        let base_y = edge_y - dir * 0.5;
        let inside_y = edge_y - dir * 2.0;

        // Rotate points of the stroke centerline `[-8, 8] x [-8, 8]` with a 3.5px centerline corner
        // radius (4px outer border-radius on a 1px border) by +45 degrees.
        let rotate = |lx: f32, ly: f32| -> Pos2 {
            let rx = (lx - ly) * std::f32::consts::FRAC_1_SQRT_2;
            let protrude = -(lx + ly) * std::f32::consts::FRAC_1_SQRT_2;
            pos2(cx + rx, base_y + dir * protrude)
        };

        let mut border_pts = Vec::with_capacity(9);
        border_pts.push(pos2(cx - half_diag, base_y));
        let arc_center = -stroke_half + stroke_tip_radius;
        const SEGMENTS: usize = 6;
        for step in 0..=SEGMENTS {
            let angle =
                std::f32::consts::PI + (std::f32::consts::FRAC_PI_2 * step as f32 / SEGMENTS as f32);
            let lx = arc_center + stroke_tip_radius * angle.cos();
            let ly = arc_center + stroke_tip_radius * angle.sin();
            border_pts.push(rotate(lx, ly));
        }
        border_pts.push(pos2(cx + half_diag, base_y));

        let mut fill_pts = Vec::with_capacity(border_pts.len() + 2);
        fill_pts.push(pos2(cx - half_diag, inside_y));
        fill_pts.extend_from_slice(&border_pts);
        fill_pts.push(pos2(cx + half_diag, inside_y));

        (fill_pts, border_pts)
    }

    /// Paint `.blocklyDropDownArrow` seamlessly over the dropdown's border edge.
    pub(super) fn paint_arrow(
        painter: &Painter,
        box_rect: Rect,
        target_x: f32,
        above: bool,
        fill: Color32,
        border: Color32,
    ) {
        let (fill_pts, border_pts) = arrow_geometry(box_rect, target_x, above);
        painter.add(Shape::convex_polygon(fill_pts, fill, Stroke::NONE));
        painter.add(Shape::line(border_pts, Stroke::new(1.0, border)));
    }

    /// Paint the crisp checkmark matching `scratch-blocks/media/sprites.png` (`-48px -16px`, 16x16 box)
    /// aligned to `padding-top: 4px` in the 28px leading gutter (`margin-left: -24px` -> `left: 4px`).
    pub(super) fn paint_checkmark(painter: &Painter, row_rect: Rect, rtl: bool, color: Color32) {
        let box_x = if rtl {
            row_rect.right() - 20.0
        } else {
            row_rect.left() + 4.0
        };
        let box_y = row_rect.top() + ITEM_PAD_TOP;
        let pts = vec![
            pos2(box_x + 4.0, box_y + 8.5),
            pos2(box_x + 6.5, box_y + 11.5),
            pos2(box_x + 12.0, box_y + 4.0),
        ];
        painter.add(Shape::line(pts, Stroke::new(1.75, color)));
    }

    /// Paint a `.blocklyDropDownDiv .goog-menuitem` label with exact `4px` top padding,
    /// `28px` / `20px` horizontal padding (mirrored in RTL), and ellipsis overflow.
    pub(super) fn paint_item_label(
        ui: &egui::Ui,
        row_rect: Rect,
        label: &str,
        style: TextStyle,
        rtl: bool,
        color: Color32,
    ) {
        let avail_w = (row_rect.width() - ITEM_PAD_LEFT - ITEM_PAD_RIGHT).max(1.0);
        let laid = rw_theme::text::layout(
            ui.ctx(),
            label,
            style,
            rw_theme::text::Overflow::Ellipsis(avail_w),
        );
        let x = if rtl {
            row_rect.right() - ITEM_PAD_LEFT - laid.size.x
        } else {
            row_rect.left() + ITEM_PAD_LEFT
        };
        let y = row_rect.top() + ITEM_PAD_TOP;
        laid.paint(ui.painter(), pos2(x, y), color);
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn sound_dropdown_uses_css_width_and_the_workspace_bounds() {
            // A 52px label, 28px checkmark gutter, 7em trailing padding at 13px, and the frame.
            let size = vec2(sound_content_width(52.0) + FRAME_INSETS, 108.0);
            assert_eq!(size.x, 181.0);

            let field = Rect::from_min_max(pos2(466.5, 278.0), pos2(498.5, 300.0));
            let bounds = Rect::from_min_max(pos2(0.0, 92.0), pos2(781.0, 685.0));
            assert_eq!(position(field, size, bounds, 1.0), (pos2(392.0, 320.0), false));

            let field = field.translate(vec2(290.0, 277.0));
            assert_eq!(position(field, size, bounds, 1.0), (pos2(600.0, 597.0), false));
            let field = field.translate(vec2(0.0, 8.0));
            assert_eq!(position(field, size, bounds, 1.0), (pos2(600.0, 435.0), true));
        }

        #[test]
        fn viewport_height_never_clips_or_collapses() {
            // 3 items: must show all 3 rows (96px), never collapse to egui's 64px default
            assert_eq!(viewport_height(3, 266.0), (96.0, false));
            // 0 items: no empty scroll area
            assert_eq!(viewport_height(0, 266.0), (0.0, false));
            // 20 items inside 266px: snaps to exact integer multiple (8 * 32 = 256px)
            let (h, scrollable) = viewport_height(20, 266.0);
            assert!(scrollable);
            assert_eq!(h, 256.0);
            assert_eq!(h % ROW_H, 0.0);
            // 20 items without search bar (300px): snaps to 9 * 32 = 288px
            let (h_no_search, scrollable_no_search) = viewport_height(20, CONTENT_MAX_H);
            assert!(scrollable_no_search);
            assert_eq!(h_no_search, 288.0);
        }

        #[test]
        fn search_and_checkmark_colors_match_turbowarp_palettes() {
            // Three (orange list block #FF661A, white text): focused is ALWAYS white bg + black text
            let orange = Color32::from_rgb(0xFF, 0x66, 0x1A);
            let (bg, fg, border) = search_colors(orange, Color32::WHITE, true, false);
            assert_eq!(bg, Color32::WHITE);
            assert_eq!(fg, Color32::BLACK);
            assert_eq!(border, Color32::from_black_alpha(38));
            // Checkmark on Three matches dark `sprites.png` checkmark
            assert_eq!(checkmark_color(orange, Color32::WHITE), Color32::BLACK);

            // Resting unfocused is 25% white over orange (never black!)
            let (bg_rest, fg_rest, _) = search_colors(orange, Color32::WHITE, false, false);
            assert!(bg_rest.r() == 255 && bg_rest.g() > orange.g() && bg_rest.b() > orange.b());
            assert_eq!(fg_rest, Color32::WHITE);

            // Hovered unfocused is 50% white over orange (lighter than resting)
            let (bg_hov, _, _) = search_colors(orange, Color32::WHITE, false, true);
            assert!(bg_hov.g() > bg_rest.g());

            // Dark blocks (#331405): focused is white bg + black text, light subtle border, light checkmark
            let dark_orange = Color32::from_rgb(0x33, 0x14, 0x05);
            let dark_text = Color32::from_rgba_unmultiplied(255, 255, 255, 179);
            let (bg_d, fg_d, border_d) = search_colors(dark_orange, dark_text, true, false);
            assert_eq!(bg_d, Color32::WHITE);
            assert_eq!(fg_d, Color32::BLACK);
            assert_eq!(border_d, Color32::from_white_alpha(38));
            assert_eq!(checkmark_color(dark_orange, dark_text), dark_text);

            // HighContrast (#FF9966, black text): resting preserves dark text + dark checkmark
            let hc_orange = Color32::from_rgb(0xFF, 0x99, 0x66);
            let (_, fg_hc, _) = search_colors(hc_orange, Color32::BLACK, false, false);
            assert_eq!(fg_hc, Color32::BLACK);
            assert_eq!(checkmark_color(hc_orange, Color32::BLACK), Color32::BLACK);

            // Color-on-white (#FFFFFF): dark #575E75 text on subtle tinted bg
            let (bg_w, fg_w, _) = search_colors(Color32::WHITE, Color32::BLACK, true, false);
            assert_eq!(fg_w, Color32::from_rgb(0x57, 0x5E, 0x75));
            assert!(bg_w.r() < 255);
        }

        #[test]
        fn arrow_geometry_protrudes_cleanly_and_covers_border() {
            let box_rect = Rect::from_min_size(pos2(100.0, 200.0), egui::vec2(180.0, 140.0));
            // Arrow at top (below block)
            let (fill_top, border_top) = arrow_geometry(box_rect, 190.0, false);
            let min_y = border_top
                .iter()
                .map(|p| p.y)
                .fold(f32::INFINITY, f32::min);
            // Rounded 4px tip protrudes ~9.66px above top border
            assert!(min_y < box_rect.top() - 8.5 && min_y > box_rect.top() - 11.5);
            // Fill overlaps inside box to erase horizontal border seam
            assert!(fill_top.first().unwrap().y > box_rect.top() + 1.0);
            assert!(fill_top.last().unwrap().y > box_rect.top() + 1.0);

            // Arrow at bottom (above block)
            let (fill_bot, border_bot) = arrow_geometry(box_rect, 190.0, true);
            let max_y = border_bot
                .iter()
                .map(|p| p.y)
                .fold(f32::NEG_INFINITY, f32::max);
            assert!(max_y > box_rect.bottom() + 8.5 && max_y < box_rect.bottom() + 11.5);
            assert!(fill_bot.first().unwrap().y < box_rect.bottom() - 1.0);
        }

        /// Discord #20: the addon's bare `<input type="text">` (UA `size="20"`) is what sizes a
        /// searchable drop-down.
        ///
        /// With `.u-dropdown-searchbar { width: 100%; box-sizing: border-box; padding: 0.5rem;
        /// border: 1px }` (`editor-searchable-dropdowns/userscript.css:2-7`) the field's border box
        /// is the drop-down's content box, and 20 columns of the 13px bold stack plus that padding
        /// and border give the ~161.5px the reference capture shows at DPR 2
        /// (`20_1578418530532069407_2.png`: white interior 323 device px), or ~173.5px for the
        /// drop-down body once its own `padding: 4px` + `border: 1px` are added.
        #[test]
        fn search_field_width_follows_the_ua_input_size_not_the_anchor() {
            let ctx = egui::Context::default();
            rw_theme::Theme::default().install(&ctx);
            ctx.run_ui(Default::default(), |ui| {
                let ctx = ui.ctx();
                let column = rw_theme::text::measure_width(ctx, "0", item_style());
                assert!(column > 0.0, "the 13px bold stack must measure a digit");

                let field = search_menu_content_w(ctx);
                // 20 columns + 2 * 8px padding + 2 * 1px border (userscript.css:5-7).
                let expected = column * 20.0 + 2.0 * SEARCH_PAD_H + 2.0 * SEARCH_BORDER_W;
                assert!(
                    (field - expected).abs() < 1e-4,
                    "field={field} expected={expected}"
                );
                // The old `anchor.width() + MENU_RIGHT_PAD` guess gave a 148px field and a 158px
                // body (13.5px narrower than the reference's ~171.5px body); the UA-sized field
                // must be substantially wider than that. The exact width follows the host's
                // Helvetica metrics, so assert the shape of the fix, not a platform-specific value.
                let old_field = 148.0;
                assert!(
                    field > old_field + 10.0,
                    "search field width {field} did not grow past the old {old_field}px"
                );
                // The reference field is 20 glyph columns plus 18px of chrome; a 20-column run of a
                // ~7px font is > 130px, so the field cannot be the old guessed width.
                assert!(field > 150.0 && field < 200.0, "implausible field width {field}");

                // The reference drop-down body is the field plus the drop-down's own
                // `padding: 4px` + `border: 1px` per side (scratch-blocks core/css.js:245-248).
                let body = field + FRAME_INSETS;
                assert!((body - (field + 10.0)).abs() < 1e-4);
                assert!(
                    body > 168.0,
                    "searchable drop-downs must be wider than the old 158px body"
                );
            })
            .drop_without_applying_deltas();
        }

        /// Discord #20: the search field is 34px tall, not egui's 36px default.
        #[test]
        fn search_input_height_is_the_css_border_box() {
            // `padding: 0.5rem` (8px) + `border: 1px` on both sides around a 16px line box
            // (userscript.css:5-10); the reference capture's white interior is 32px at DPR 2.
            assert_eq!(SEARCH_RESERVE_H, 34.0);
            assert_eq!(
                SEARCH_LINE_H + 2.0 * SEARCH_PAD_H + 2.0 * SEARCH_BORDER_W,
                SEARCH_RESERVE_H
            );
            // The input's content box is what the frame hands to `TextEdit::min_size`.
            let margin = 2.0 * (SEARCH_PAD_H + SEARCH_BORDER_W);
            assert_eq!(SEARCH_RESERVE_H - margin, SEARCH_LINE_H);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corner_masks_cover_only_the_square_outside_each_arc() {
        // The workspace fill is a square rect; `corner_mask_mesh` repaints the corner square minus
        // the inner arc, so every vertex stays inside the corner boxes, at or outside the arc, and
        // a square corner produces no mask at all.
        let rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 80.0));
        let corners = egui::CornerRadius { nw: 0, ne: 7, sw: 0, se: 7 };
        let mesh = corner_mask_mesh(rect, corners, 0.0, Color32::RED);
        assert!(!mesh.is_empty(), "rounded corners need a mask");
        for vertex in &mesh.vertices {
            let p = vertex.pos;
            let in_ne = p.x >= rect.right() - 7.0 && p.y <= rect.top() + 7.0;
            let in_se = p.x >= rect.right() - 7.0 && p.y >= rect.bottom() - 7.0;
            assert!(
                in_ne || in_se,
                "mask vertex {p:?} escaped the rounded corner boxes"
            );
            let centre = if in_ne {
                pos2(rect.right() - 7.0, rect.top() + 7.0)
            } else {
                pos2(rect.right() - 7.0, rect.bottom() - 7.0)
            };
            assert!(
                p.distance(centre) >= 7.0 - 1e-3,
                "mask vertex {p:?} lies inside the fill arc"
            );
        }
        // An inset (the 1px border) shrinks the masked arc's radius by the same amount.
        let inset_mesh = corner_mask_mesh(rect, corners, 1.0, Color32::RED);
        assert!(!inset_mesh.is_empty());
        for vertex in &inset_mesh.vertices {
            let p = vertex.pos;
            let centre = if p.y <= rect.center().y {
                pos2(rect.right() - 7.0, rect.top() + 7.0)
            } else {
                pos2(rect.right() - 7.0, rect.bottom() - 7.0)
            };
            assert!(p.distance(centre) >= 6.0 - 1e-3);
        }
        assert!(corner_mask_mesh(rect, egui::CornerRadius::ZERO, 0.0, Color32::RED).is_empty());
    }

    #[test]
    fn duplicate_variable_or_list_rename_closes_the_prompt() {
        use rw_core::{PromptOutcome, VariableScope};

        let _locale = rw_i18n::test_util::locale_guard("en");
        for (kind, expected) in [
            ("", "A variable named \"taken\" already exists."),
            ("list", "A list named \"taken\" already exists."),
        ] {
            let mut editor = Editor::new(None);
            let mut state = AppState::default();
            let mut rt = rw_bridge::NullRuntime::default();
            for (id, name) in [("original", "original"), ("other", "taken")] {
                editor.workspace.variables.insert(
                    id.into(),
                    Variable {
                        name: name.into(),
                        kind: kind.into(),
                        local: false,
                        cloud: false,
                    },
                );
            }
            editor.rename_dialog("original".into());
            let dialog = editor.dialog.take().unwrap();
            editor.show_variable_dialog(dialog, &mut state, &mut rt);

            // Activate OK each time a rename prompt is available.
            for _ in 0..3 {
                if let Some(prompt) = state.modals.prompt.take() {
                    state.modals.push_prompt_result(PromptOutcome {
                        id: prompt.id,
                        value: "taken".into(),
                        scope: VariableScope::Global,
                        is_cloud: false,
                    });
                    state.modals.close();
                }
                if let Some(dialog) = editor.dialog.take() {
                    editor.show_variable_dialog(dialog, &mut state, &mut rt);
                }
            }

            assert_eq!(editor.pending_alerts, [expected]);
            assert!(editor.dialog.is_none());
            assert!(state.modals.prompt.is_none());
            assert_eq!(editor.workspace.variables["original"].name, "original");
            assert_eq!(editor.workspace.variables["other"].name, "taken");
        }
    }

    #[test]
    fn variable_dialog_titles_relocalize_on_a_live_locale_switch() {
        let _locale = rw_i18n::test_util::locale_guard("en");

        // English baseline: the exact strings captured in the `modal-variable` /
        // `modal-list` reference layouts.
        assert_eq!(
            variable_dialog_title("", false, false, ""),
            ("New Variable".into(), "New variable name:".into())
        );
        assert_eq!(
            variable_dialog_title("list", false, false, ""),
            ("New List".into(), "New list name:".into())
        );
        assert_eq!(
            variable_dialog_title("broadcast_msg", false, false, ""),
            ("New Message".into(), "New message name:".into())
        );
        assert_eq!(
            variable_dialog_title("", true, false, "score"),
            (
                "Rename Variable".into(),
                "Rename all \"score\" variables to:".into(),
            )
        );
        assert_eq!(
            variable_dialog_title("list", true, false, "items"),
            (
                "Rename List".into(),
                "Rename all \"items\" lists to:".into(),
            )
        );

        // Live switch to Japanese: the same call now returns the ja strings, which is what
        // makes an open prompt follow Settings -> Language without a reload.
        assert!(rw_i18n::set_locale_code("ja"));
        assert_eq!(
            variable_dialog_title("", false, false, ""),
            ("新しい変数".into(), "新しい変数名:".into())
        );
        assert_eq!(
            variable_dialog_title("list", false, false, ""),
            ("新しいリスト".into(), "新しいリスト名:".into())
        );
        assert_eq!(
            variable_dialog_title("broadcast_msg", false, false, ""),
            ("新しいメッセージ".into(), "新しいメッセージ名:".into())
        );
        assert_eq!(
            variable_dialog_title("", true, false, "score"),
            (
                "変数名を変更".into(),
                "変数\"score\"をすべて以下の名前に変える:".into()
            )
        );
        assert_eq!(
            variable_dialog_title("list", true, false, "items"),
            (
                "リスト名を変更".into(),
                "リスト\"items\"をすべて以下の名前に変える:".into()
            )
        );

        // The swap-local-global addon overrides the modal header but keeps scratch-blocks'
        // `RENAME_*_TITLE` prompt text (core/variables.js:485-487).
        let (edit_list, edit_list_label) = variable_dialog_title("list", true, true, "items");
        let (edit_var, edit_var_label) = variable_dialog_title("", true, true, "score");
        assert_eq!(edit_list, "リストを編集");
        assert_eq!(edit_var, "変数を編集");
        assert_eq!(
            edit_list_label,
            "リスト\"items\"をすべて以下の名前に変える:"
        );
        assert_eq!(edit_var_label, "変数\"score\"をすべて以下の名前に変える:");
    }

    #[test]
    fn new_procedure_default_name_follows_the_active_locale() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let first_label = |procedure: &Procedure| -> String {
            match &procedure.parts[0] {
                Part::Label(text) => text.clone(),
                Part::Input { name, .. } => name.clone(),
            }
        };

        // `Blockly.Msg.PROCEDURE_DEFAULT_NAME` (scratch-blocks core/procedures.js:411-419).
        assert_eq!(first_label(&Procedure::default()), "block name");

        // Opening the dialog after a live switch uses the new locale.
        assert!(rw_i18n::set_locale_code("ja"));
        assert_eq!(first_label(&Procedure::default()), "ブロック名");
    }

    #[test]
    fn extension_chrome_paints_over_the_dividers_with_the_css_fade() {
        // scratch-gui/src/components/gui/gui.css:236-259.
        let extension = Rect::from_min_size(pos2(1.0, 15.0), vec2(60.0, 54.0));
        let (button, fade) = extension_button_rects(extension);
        assert_eq!(button, Rect::from_min_size(pos2(0.0, 15.0), vec2(62.0, 54.0)));
        assert_eq!(fade, Rect::from_min_size(Pos2::ZERO, vec2(60.5, 15.0)));
    }
    #[test]
    fn css_ease_matches_the_cubic_bezier() {
        // `cubic-bezier(0.25, 0.1, 0.25, 1)` progress at 25% / 50% / 75% of the duration.
        assert!(css_ease(0.0).abs() < 1e-6);
        assert!((css_ease(0.25) - 0.408511).abs() < 1e-3);
        assert!((css_ease(0.5) - 0.802403).abs() < 1e-3);
        assert!((css_ease(0.75) - 0.960459).abs() < 1e-3);
        assert!((css_ease(1.0) - 1.0).abs() < 1e-6);
    }

    use rw_bridge::NullRuntime;

    #[test]
    fn inline_corner_radius_matches_scratch_blocks() {
        // Round pill: radius = height / 2 = 16 * zoom (NUMBER_FIELD_CORNER_RADIUS).
        assert!((inline_corner_radius(32.0, 1.0, true) - 16.0).abs() < 1e-4);
        assert!((inline_corner_radius(64.0, 2.0, true) - 32.0).abs() < 1e-4);
        // Rectangular / square-input field: radius = 4 * zoom (TEXT_FIELD_CORNER_RADIUS).
        assert!((inline_corner_radius(32.0, 1.0, false) - 4.0).abs() < 1e-4);
        assert!((inline_corner_radius(64.0, 2.0, false) - 8.0).abs() < 1e-4);
    }

    #[test]
    fn dropdown_arrow_matches_css_padding_box_and_border_box_center() {
        // Discord #17: `.blocklyDropDownDiv` has `border: 1px solid` and `.blocklyDropDownArrow`
        // is a `content-box` 16x16 square with 1px borders on two adjacent sides (17x17 border-box,
        // `transform-origin: 50% 50%` at 8.5px), positioned inside the padding box (`+1px`) via
        // `arrowX = clamp(target_x - left - 8, 12, width - 28)` (`dropdowndiv.js:303-328`,
        // `css.js:239-267,332-344`).
        //
        // For a 60px-wide `.valueReportBox` centered at `target_x = 96.75` (193.5 dev px at DPR 2),
        // the caret apex lands at `96.75 + 1.5 = 98.25` (196.5 dev px), matching TurboWarp.
        let box_rect = Rect::from_min_size(pos2(67.0, 61.5), vec2(60.0, 25.0));
        let target_x = box_rect.center().x; // 97.0
        let (_, border_top) = dropdown_ui::arrow_geometry(box_rect, target_x, false);
        let apex = border_top
            .iter()
            .copied()
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .expect("apex point");
        assert!(
            (apex.x - (target_x + 1.5)).abs() < 1e-4,
            "caret apex x={} expected {}",
            apex.x,
            target_x + 1.5
        );
        // Outer edge of the 1px stroke sits 0.5px above the centerline:
        // `box_rect.top() + 0.5 - (4.5 * sqrt(2) + 3.5) - 0.5 = box_rect.top() - 9.864`.
        let expected_apex_y = box_rect.top() + 0.5 - (4.5 * std::f32::consts::SQRT_2 + 3.5);
        assert!(
            (apex.y - expected_apex_y).abs() < 1e-3,
            "caret apex y={} expected {}",
            apex.y,
            expected_apex_y
        );

        // Edge clamping matches `dropdowndiv.js:319-322` (`[12, width - 28]` inside the padding box).
        let (_, border_left) = dropdown_ui::arrow_geometry(box_rect, 0.0, false);
        let apex_left = border_left
            .iter()
            .copied()
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .expect("left-clamped apex");
        assert!((apex_left.x - (box_rect.left() + 1.0 + 12.0 + 8.5)).abs() < 1e-4);

        let (_, border_right) = dropdown_ui::arrow_geometry(box_rect, 500.0, false);
        let apex_right = border_right
            .iter()
            .copied()
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .expect("right-clamped apex");
        assert!((apex_right.x - (box_rect.left() + 1.0 + 32.0 + 8.5)).abs() < 1e-4);
    }

    #[test]
    fn inline_pill_rect_matches_base_and_expands_dynamically() {
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        let base = Rect::from_min_size(pos2(200.0, 150.0), vec2(40.0, 32.0));

        // Short / empty text never shrinks below base_rect (covers static field text cleanly).
        let empty_rect = inline_pill_rect(base, 0.0, 1.0, bounds, false, true, false, rw_addons::theme::ShapeScale::DEFAULT);
        assert_eq!(empty_rect.width(), geometry::SHADOW_WIDTH);
        assert_eq!(empty_rect.height(), geometry::SHADOW_HEIGHT);

        // Standalone non-shadow field uses FIELD_WIDTH_MIN_EDIT (32wu) minimum width.
        let standalone_base = Rect::from_min_size(pos2(200.0, 150.0), vec2(24.0, 32.0));
        let standalone = inline_pill_rect(standalone_base, 0.0, 1.0, bounds, false, false, false, rw_addons::theme::ShapeScale::DEFAULT);
        assert_eq!(standalone.width(), geometry::FIELD_WIDTH_MIN_EDIT);

        // 最小幅まで広がる短い欄は、本家の margin-left と同じく元の欄の中心から広がる。
        let narrow_base = Rect::from_min_size(pos2(200.0, 150.0), vec2(26.4453125, 32.0));
        let narrow = inline_pill_rect(narrow_base, 4.4453125, 1.0, bounds, false, false, false, rw_addons::theme::ShapeScale::DEFAULT);
        assert!((narrow.left() - (200.0 - (32.0 - 26.4453125) / 2.0)).abs() < 1e-3);

        // field_numberdropdown の矢印は 20wu だが、矢印なしの短い欄は最小幅に張り付くので、
        // 外側の差は 14wu になる。
        let with_arrow = inline_pill_rect(base, 12.0, 1.0, bounds, false, true, true, rw_addons::theme::ShapeScale::DEFAULT);
        let without_arrow = inline_pill_rect(base, 12.0, 1.0, bounds, false, true, false, rw_addons::theme::ShapeScale::DEFAULT);
        assert!(
            (with_arrow.width() - without_arrow.width() - 14.0).abs() < 1e-3,
            "with_arrow={} without_arrow={}",
            with_arrow.width(),
            without_arrow.width()
        );

        // 影でない文字欄は文字幅 + 6wu + 両側の箱 padding 16wu。
        let standalone_long = inline_pill_rect(
            standalone_base,
            12.0,
            1.0,
            bounds,
            false,
            false,
            false,
            rw_addons::theme::ShapeScale::DEFAULT,
        );
        assert!((standalone_long.width() - 34.0).abs() < 1e-3);

        // Longer typed text expands rightward in LTR while keeping exact top/bottom & left.
        let long_rect = inline_pill_rect(base, 120.0, 1.0, bounds, false, true, false, rw_addons::theme::ShapeScale::DEFAULT);
        assert_eq!(long_rect.left(), base.left());
        assert_eq!(long_rect.top(), base.top());
        assert_eq!(long_rect.height(), base.height());
        assert!(long_rect.width() > base.width());

        // In RTL mode, expanding keeps the right edge anchored.
        let rtl_rect = inline_pill_rect(base, 120.0, 1.0, bounds, true, true, false, rw_addons::theme::ShapeScale::DEFAULT);
        assert_eq!(rtl_rect.right(), base.right());
        assert!(rtl_rect.width() > base.width());

        // Scales proportionally across the full scratch-blocks zoom range (0.3 ..= 3.0).
        for zoom in [0.3_f32, 0.675, 1.0, 2.0, 3.0] {
            let base_z = Rect::from_min_size(pos2(200.0, 150.0), vec2(40.0 * zoom, 32.0 * zoom));
            let long_z = inline_pill_rect(base_z, 120.0 * zoom, zoom, bounds, false, true, false, rw_addons::theme::ShapeScale::DEFAULT);
            assert!(
                (long_z.width() - long_rect.width() * zoom).abs() < 1e-2,
                "zoom={zoom}: got {}, expected {}",
                long_z.width(),
                long_rect.width() * zoom
            );
            assert!((long_z.height() - 32.0 * zoom).abs() < 1e-3);
        }
    }

    /// Discord #4 (4A): clicking a numpad digit must keep the inline field focused.
    ///
    /// `edit_keypad` runs before `show_inline_field_editor`, so the press it handled looks like a
    /// click outside the pill to `TextEdit` and egui surrenders focus on that same frame. Without
    /// the reclaim the caret dies and the pill paints through the unfocused overflow branch, which
    /// is what made a one-digit entry invisible.
    #[test]
    fn keypad_interaction_reclaims_the_inline_field_focus_and_caret() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        rw_theme::Theme::default().install(&ctx);

        let edit_id = WidgetId::unique(("test", "inline_keypad_focus"));
        let value = String::from("4");
        let mut buf = value.clone();
        let mut selection = Some((1, 1));
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(40.0, 32.0));

        // Frame 1: draw the field so its id is a live widget (egui drops the focus of a widget that
        // never appears in the frame, `Memory::end_pass`, egui-0.37 `memory/mod.rs:642-650`), then
        // focus it and place the caret at 1 the way `edit_keypad` leaves it after typing "4".
        for _ in 0..2 {
            ctx.run_ui(Default::default(), |ui| {
                ui.memory_mut(|m| m.request_focus(edit_id));
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut buf)
                            .id(edit_id)
                            .frame(Frame::NONE)
                            .min_size(rect.size()),
                    );
                });
            })
            .drop_without_applying_deltas();
        }
        assert!(ctx.memory(|m| m.has_focus(edit_id)));

        let mut state = egui::TextEdit::load_state(&ctx, edit_id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(1),
            )));
        egui::TextEdit::store_state(&ctx, edit_id, state);

        // Frame 2: the numpad press arrives outside the pill, so egui surrenders the field's focus
        // on that frame (egui `surrender_focus_on: Presses`, `context.rs:1845-1853`).
        ctx.run_ui(Default::default(), |ui| {
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut buf)
                        .id(edit_id)
                        .frame(Frame::NONE)
                        .min_size(rect.size()),
                );
            });
            ui.memory_mut(|m| m.surrender_focus(edit_id));
        })
        .drop_without_applying_deltas();
        assert!(!ctx.memory(|m| m.has_focus(edit_id)), "precondition");

        // Frame 3: `show_inline_field_editor` runs `reclaim_inline_field_focus` after the widget, so
        // the field is focused again and the tracked selection follows the keypad's caret.
        ctx.run_ui(Default::default(), |ui| {
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut buf)
                        .id(edit_id)
                        .frame(Frame::NONE)
                        .min_size(rect.size()),
                );
            });
            reclaim_inline_field_focus(ui.ctx(), edit_id, &value, &mut selection);
        })
        .drop_without_applying_deltas();

        assert!(
            ctx.memory(|m| m.has_focus(edit_id)),
            "the keypad press must not surrender the inline field's focus"
        );
        assert_eq!(selection, Some((1, 1)));
        let range = egui::TextEdit::load_state(&ctx, edit_id)
            .and_then(|s| s.cursor.char_range())
            .expect("caret state");
        assert_eq!((range.primary.index.0, range.secondary.index.0), (1, 1));

        // A stale caret from the two-digit value ("12") is clamped back inside the one digit, so
        // the caret never points past the glyph the keypad just inserted.
        let mut stale_state = egui::TextEdit::load_state(&ctx, edit_id).unwrap_or_default();
        stale_state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(2),
            )));
        egui::TextEdit::store_state(&ctx, edit_id, stale_state);
        let mut stale = Some((2, 2));
        reclaim_inline_field_focus(&ctx, edit_id, &value, &mut stale);
        assert_eq!(stale, Some((1, 1)));
    }

    /// Discord #4 (4B): a single-digit value must produce centred, visible geometry at every zoom.
    ///
    /// The bug also hid the glyph when a two-digit value shrank to one: the unfocused branch elided
    /// the value to `…` (and to an empty line when even `…` did not fit). With
    /// `TextInput::clip_overflow` the block field keeps its glyph under the painter's clip.
    #[test]
    fn single_digit_inline_pill_stays_centred_and_visible_at_every_zoom() {
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        let ctx = Context::default();
        rw_theme::Theme::default().install(&ctx);
        ctx.run_ui(Default::default(), |ui| {
            for zoom in [0.675_f32, 1.0, 2.0] {
                // Shadow `math_number` pill: base rect is the shadow bounds scaled by zoom.
                let base = Rect::from_min_size(pos2(200.0, 150.0), vec2(40.0 * zoom, 32.0 * zoom));
                let style = TextStyle::gui(geometry::FIELD_TEXT_FONT_SIZE * zoom);
                for value in ["4", "0", "-", "."] {
                    let text_w = rw_theme::text::measure_width(ui.ctx(), value, style);
                    let pill = inline_pill_rect(base, text_w, zoom, bounds, false, true, false, rw_addons::theme::ShapeScale::DEFAULT);
                    // A one-digit value never shrinks below the shadow minimum, and the pill still
                    // covers the static field text underneath.
                    assert!(pill.width() >= base.width() - 1e-3, "zoom {zoom} {value}");
                    assert!((pill.height() - base.height()).abs() < 1e-3);
                    assert_eq!(pill.left(), base.left());
                    // The text is centred inside the pill's content box (both side margins equal),
                    // so the glyph lands inside `pill`, never outside it.
                    let max_pad = ((pill.width() * 0.25).floor() as i32).clamp(1, 64);
                    let side_pad = ((geometry::EDITABLE_FIELD_PADDING * zoom).round() as i32)
                        .clamp(2, max_pad) as f32;
                    let text_left = pill.center().x - text_w / 2.0;
                    assert!(text_left >= pill.left() + side_pad - 0.5);
                    assert!(
                        text_left + text_w <= pill.right() - side_pad + 0.5,
                        "zoom {zoom} {value}: text overflows the pill content box"
                    );
                    // The glyph stays inside the clipped draw rect the overlay uses.
                    let clip = pill;
                    assert!(
                        text_left >= clip.left() && text_left + text_w <= clip.right(),
                        "zoom {zoom} {value}: glyph escapes the clip rect"
                    );
                }
            }
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn inline_field_colors_match_all_themes_including_dark_gui_with_three_blocks() {
        // Light GUI + Three blocks: white pill, #575E75 text.
        let light_three = Theme::default();
        let p_lt = Palette::new(&light_three, false, false);
        let (bg, fg, shadow) = inline_field_colors(p_lt, None);
        assert_eq!(bg, Color32::from_rgb(0xFF, 0xFF, 0xFF));
        assert_eq!(fg, Color32::from_rgb(0x57, 0x5E, 0x75));
        assert_ne!(shadow, Color32::TRANSPARENT);

        // Dark GUI + Three blocks (exact user screenshot combo!): STILL white pill, #575E75 text!
        let dark_gui = Theme {
            mode: rw_theme::Mode::Dark,
            ..Theme::default()
        };
        let p_dt = Palette::new(&dark_gui, false, false);
        let (bg, fg, _) = inline_field_colors(p_dt, None);
        assert_eq!(bg, Color32::from_rgb(0xFF, 0xFF, 0xFF));
        assert_eq!(fg, Color32::from_rgb(0x57, 0x5E, 0x75));

        // Dark blocks theme: #4C4C4C pill, #E5E5E5 text.
        let p_db = Palette::new(&dark_gui, true, false);
        let (bg, fg, _) = inline_field_colors(p_db, None);
        assert_eq!(bg, Color32::from_rgb(0x4C, 0x4C, 0x4C));
        assert_eq!(fg, Color32::from_rgb(0xE5, 0xE5, 0xE5));
        let (sel_bg, sel_fg) = inline_selection_colors(bg, fg);
        assert_eq!(sel_fg, Color32::WHITE);
        assert_ne!(sel_bg, bg);

        // HighContrast blocks: white pill, #000000 text.
        let p_hc = Palette::new(&light_three, false, true);
        let (bg, fg, _) = inline_field_colors(p_hc, None);
        assert_eq!(bg, Color32::from_rgb(0xFF, 0xFF, 0xFF));
        assert_eq!(fg, Color32::from_rgb(0x00, 0x00, 0x00));
    }

    #[test]
    fn inline_field_editing_commit_escape_tab_and_cjk_ime() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme {
            mode: rw_theme::Mode::Dark,
            ..Theme::default()
        };
        theme.install(&ctx);

        let mut editor = Editor::new(None);
        let mut rt = NullRuntime::default();
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                name: "Sprite1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        editor.on_event(&Event::ProjectLoaded);
        editor.on_event(&Event::WorkspaceUpdate {
            target: "sprite".into(),
            xml: r#"<xml>
                <block id="go" type="motion_gotoxy" x="40" y="40">
                    <value name="X"><shadow id="sx" type="math_number"><field name="NUM">100</field></shadow></value>
                    <value name="Y"><shadow id="sy" type="math_number"><field name="NUM">20</field></shadow></value>
                    <next>
                        <block id="say" type="looks_say">
                            <value name="MESSAGE"><shadow id="sm" type="text"><field name="TEXT">hello</field></shadow></value>
                        </block>
                    </next>
                </block>
            </xml>"#
                .into(),
        });

        let screen = Rect::from_min_size(Pos2::ZERO, vec2(960.0, 640.0));
        let mut run = |editor: &mut Editor, rt: &mut NullRuntime, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                editor.show(ui, &mut state, rt, &theme);
            })
            .drop_without_applying_deltas();
        };

        // Initial layout frame.
        run(&mut editor, &mut rt, vec![]);

        // Click on the `sx` ("100") number pill.
        let view = editor.view(editor.workspace_rect);
        let sx_pill = view.rect(editor.layout.block("sx").unwrap().bounds);
        let click_pos = sx_pill.center();
        run(
            &mut editor,
            &mut rt,
            vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run(
            &mut editor,
            &mut rt,
            vec![egui::Event::PointerButton {
                pos: click_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(editor.field.as_ref().map(|f| f.block.as_str()), Some("sx"));

        // First render frame of inline editor aligns anchor to the exact shadow pill bounds!
        run(&mut editor, &mut rt, vec![]);
        let anchor = editor.field.as_ref().unwrap().anchor;
        assert!((anchor.left() - sx_pill.left()).abs() < 0.5);
        assert!((anchor.top() - sx_pill.top()).abs() < 0.5);
        assert!((anchor.width() - sx_pill.width()).abs() < 0.5);
        assert!((anchor.height() - sx_pill.height()).abs() < 0.5);

        // Escape cancels without mutating the workspace value.
        editor.field.as_mut().unwrap().value = "999".into();
        run(
            &mut editor,
            &mut rt,
            vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(editor.field.is_none());
        assert_eq!(editor.workspace.blocks["sx"].fields["NUM"].text, "100");

        // Re-open `sx`, edit to "250", press Tab -> commits "250" and advances to `sy`!
        run(
            &mut editor,
            &mut rt,
            vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run(
            &mut editor,
            &mut rt,
            vec![egui::Event::PointerButton {
                pos: click_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        run(&mut editor, &mut rt, vec![]);
        editor.field.as_mut().unwrap().value = "250".into();
        run(
            &mut editor,
            &mut rt,
            vec![egui::Event::Key {
                key: Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(editor.workspace.blocks["sx"].fields["NUM"].text, "250");
        assert_eq!(editor.field.as_ref().map(|f| f.block.as_str()), Some("sy"));

        // Press Tab again to advance to `sm` (text field), then Shift+Tab back to `sy`, then Tab to `sm`.
        run(
            &mut editor,
            &mut rt,
            vec![egui::Event::Key {
                key: Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(editor.field.as_ref().map(|f| f.block.as_str()), Some("sm"));
        run(
            &mut editor,
            &mut rt,
            vec![egui::Event::Key {
                key: Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::SHIFT,
            }],
        );
        assert_eq!(editor.field.as_ref().map(|f| f.block.as_str()), Some("sy"));
        run(
            &mut editor,
            &mut rt,
            vec![egui::Event::Key {
                key: Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(editor.field.as_ref().map(|f| f.block.as_str()), Some("sm"));

        // Render `sm` once so focus is active, then simulate Japanese IME commit + Enter on same frame:
        // must NOT close the inline editor prematurely!
        run(&mut editor, &mut rt, vec![]);
        run(
            &mut editor,
            &mut rt,
            vec![
                egui::Event::Ime(egui::ImeEvent::Commit("こんにちは".into())),
                egui::Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(editor.field.as_ref().map(|f| f.block.as_str()), Some("sm"));

        // Plain Enter (no IME event) commits Japanese text cleanly and closes the editor!
        editor.field.as_mut().unwrap().value = "こんにちは".into();
        run(
            &mut editor,
            &mut rt,
            vec![egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(editor.field.is_none());
        assert_eq!(editor.workspace.blocks["sm"].fields["TEXT"].text, "こんにちは");
    }

    /// A "Switch to if / else" entry is labelled from scratch-gui's addon l10n
    /// (`block-switching/control_if_else` → `もし... でなければ`), not from the scratch-blocks
    /// row text (`もし なら`), matching `block-switching/userscript.js:1009`.
    #[test]
    fn block_switch_labels_use_the_addon_l10n_strings() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let editor = Editor::new(None);

        // `control_if` -> `control_if_else` is the rule the report shows.
        let rule = rw_addons::switches::BlockSwitch {
            is_noop: false,
            opcode: Some("control_if_else".into()),
            msg: None,
            msg_key: None,
            field_value: None,
            split_inputs: Vec::new(),
            remap_input_name: Default::default(),
            remap_shadow_type: Default::default(),
            map_field_values: Default::default(),
            mutate: Default::default(),
            create_inputs: Default::default(),
        };

        assert!(rw_i18n::set_locale_code("ja"));
        assert_eq!(
            editor.switch_label(&rule, "control_if"),
            "もし... でなければ"
        );
        assert!(rw_i18n::set_locale_code("en"));
        assert_eq!(editor.switch_label(&rule, "control_if"), "if... else");

        // The debugger's log/warn/error rules carry an explicit addon message key.
        let debug = rw_addons::switches::BlockSwitch {
            is_noop: false,
            opcode: None,
            msg: Some("warn".into()),
            msg_key: Some("block-switching/debugger_warn".into()),
            field_value: None,
            split_inputs: Vec::new(),
            remap_input_name: Default::default(),
            remap_shadow_type: Default::default(),
            map_field_values: Default::default(),
            mutate: Default::default(),
            create_inputs: Default::default(),
        };
        assert!(rw_i18n::set_locale_code("ja"));
        assert_eq!(editor.switch_label(&debug, "log"), "警告");
    }

    #[derive(Default)]
    struct BlockEvents {
        events: Vec<serde_json::Value>,
    }

    impl Runtime for BlockEvents {
        fn send(&mut self, cmd: Command) {
            if let Command::BlockEvent { json } = cmd
                && let Ok(event) = serde_json::from_str(&json)
            {
                self.events.push(event);
            }
        }

        fn poll(&mut self) -> Vec<Event> {
            Vec::new()
        }

        fn set_stage_rect(&mut self, _rect: Option<[f32; 4]>) {}
    }

    #[test]
    fn variable_creation_and_selection_share_one_undo_step() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let mut editor = Editor::new(None);
        editor.workspace = Workspace::parse(
            r#"<xml><block type="data_setvariableto" id="b"><field name="VAR"></field></block></xml>"#,
        )
        .expect("workspace xml");
        let mut state = AppState::default();
        let mut rt = BlockEvents::default();
        let dialog = Dialog::Variable {
            request: None,
            kind: String::new(),
            id: None,
            value: "score".into(),
            cloud: false,
            local: false,
            target_block: Some(("b".into(), "VAR".into())),
        };

        assert!(editor.submit_dialog(&dialog, &mut state, &mut rt));
        let (id, variable) = editor
            .workspace
            .variables
            .iter()
            .find(|(_, variable)| variable.name == "score")
            .expect("created variable");
        assert_eq!(variable.kind, "");
        let field = &editor.workspace.blocks["b"].fields["VAR"];
        assert_eq!(field.text, "score");
        assert_eq!(field.id.as_deref(), Some(id.as_str()));
        assert_eq!(editor.history.undo.len(), 1, "作成と選択は1回で戻る");

        let kinds: Vec<_> = rt
            .events
            .iter()
            .filter_map(|event| event.get("type").and_then(|kind| kind.as_str()))
            .collect();
        assert!(kinds.contains(&"var_create"), "events: {kinds:?}");
        assert!(kinds.contains(&"change"), "events: {kinds:?}");
        let groups: std::collections::BTreeSet<_> = rt
            .events
            .iter()
            .filter_map(|event| event.get("group").and_then(|group| group.as_str()))
            .collect();
        assert_eq!(groups.len(), 1, "イベントが同じundoグループに入る");

        editor.history(false, &mut rt);
        assert!(editor.workspace.variables.is_empty());
        let field = &editor.workspace.blocks["b"].fields["VAR"];
        assert!(field.id.is_none());
        assert!(field.text.is_empty());
    }

    fn variable_field_edit(block: &str, name: &str, variable_type: &str) -> FieldEdit {
        FieldEdit {
            block: block.into(),
            from_flyout: false,
            field: FieldHit {
                arg: definitions::Arg {
                    kind: "field_variable".into(),
                    name: name.into(),
                    variable_types: if variable_type.is_empty() {
                        Vec::new()
                    } else {
                        vec![serde_json::json!(variable_type)]
                    },
                    ..definitions::Arg::default()
                },
                rect: Rect::NOTHING,
            },
            value: String::new(),
            search: String::new(),
            highlighted: None,
            anchor: Rect::NOTHING,
            fresh: false,
            touch: false,
            popup_size: None,
            opened_at: None,
            hsv: None,
            eyedropper: false,
            matrix_painting: None,
            cached_options: None,
            displayed_octave: None,
            last_glissando: None,
            selection: None,
        }
    }

    #[test]
    fn variable_creation_kind_uses_the_indexed_output_length() {
        let mut editor = Editor::new(None);
        editor.workspace = Workspace::parse(
            r#"<xml><block type="ez_call" id="b"><value name="OUTINDEX0"><shadow type="math_number" id="n"><field name="NUM">3</field></shadow></value></block></xml>"#,
        )
        .expect("workspace xml");
        let output = variable_field_edit("b", "OUT0", "");
        assert_eq!(editor.variable_creation_kind(&output), "array:3");

        editor.workspace = Workspace::parse(
            r#"<xml><block type="data_setvariableto" id="b"></block></xml>"#,
        )
        .expect("workspace xml");
        let scalar = variable_field_edit("b", "VAR", "");
        assert_eq!(editor.variable_creation_kind(&scalar), "");
        let list = variable_field_edit("b", "LIST", "list");
        assert_eq!(editor.variable_creation_kind(&list), "list");
    }

}
