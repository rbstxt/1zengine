//! 配置の結果を、本物の Scratch Blocks と突き合わせるために書き出す。
//!
//! `tools/block-parity` がこの JSON から同じブロックを Scratch Blocks に組ませ、外形、欄、
//! 文字、色を比べる。寸法はワークスペース単位で、拡大率を掛ける前の値。

use egui::{Color32, Context, Pos2, Rect, vec2};
use rw_theme::Theme;
use serde_json::{Value, json};

use crate::{
    definitions::{Definitions, Palette, Shape, definition, load_extensions},
    layout::{
        Layout, Token, Visual, block_field_display_text, block_text_style, ez_checkbox_input,
        is_menu, permits_boolean_only, resolve_menu_label, rows, text_width,
    },
    model::Workspace,
    widgets::inline_pill_rect,
};

fn hex(color: Color32) -> String {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    if a == u8::MAX {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

fn rect_json(rect: Rect) -> Value {
    json!([rect.min.x, rect.min.y, rect.width(), rect.height()])
}

/// ワークスペースの XML を実際の描画と同じ手順で配置し、ブロックごとの寸法を返す。
#[doc(hidden)]
pub fn layout_report(
    ctx: &Context,
    theme: &Theme,
    workspace_xml: &str,
    definitions_json: &str,
) -> Result<Value, String> {
    let workspace = Workspace::parse(workspace_xml).map_err(|error| format!("{error:?}"))?;
    let definitions: Definitions =
        load_extensions(definitions_json).ok_or("ブロック定義を読めません")?;
    let palette = Palette::new(theme, false, false);
    let layout = Layout::build(ctx, &workspace, &definitions, palette, None, |_, _| {
        Vec::new()
    });
    let font = block_text_style(None, crate::geometry::FIELD_TEXT_FONT_SIZE);
    let mut blocks = Vec::new();
    let mut widths = serde_json::Map::new();
    for placed in layout.scripts.iter().flat_map(|script| &script.blocks) {
        let block = &workspace.blocks[&placed.id];
        let Some(def) = definition(&definitions, &block.opcode) else {
            return Err(format!("{} の定義がありません", block.opcode));
        };
        let measure = &placed.measure;
        let mut tokens = Vec::new();
        for row in rows(block, def, &workspace, false) {
            if let Some(name) = row.statement {
                tokens.push(json!({"statement": name}));
                continue;
            }
            let inline: Vec<Value> = row
                .inline
                .iter()
                .map(|token| match token {
                    Token::Label(text) => json!({"kind": "label", "text": text}),
                    Token::Arg(arg) if arg.kind == "input_value" => {
                        let input = block.inputs.get(&arg.name);
                        json!({
                            "kind": "input",
                            "name": arg.name,
                            "boolean": permits_boolean_only(&arg.check),
                            "checkbox": ez_checkbox_input(block, arg, &workspace)
                                && input.is_none_or(|input| input.active.is_none()),
                        })
                    }
                    Token::Arg(arg) => {
                        let field = block.fields.get(&arg.name);
                        let value = field
                            .map(|field| field.id.as_ref().unwrap_or(&field.text).clone())
                            .unwrap_or_else(|| arg.default_value());
                        let text = if is_menu(arg) {
                            resolve_menu_label(&workspace, block, arg, field, &value, &|_, _| {
                                Vec::new()
                            })
                        } else {
                            field.map_or(value, |field| field.text.clone())
                        };
                        json!({"kind": arg.kind, "name": arg.name, "text": text})
                    }
                })
                .collect();
            tokens.push(json!({"inline": inline}));
        }
        let mut texts = Vec::new();
        let mut boxes = Vec::new();
        let mut swatches = Vec::new();
        let mut checkboxes = Vec::new();
        let mut images = Vec::new();
        for visual in &measure.decorations {
            match visual {
                Visual::Text {
                    text,
                    at,
                    size,
                    color,
                    ..
                } => {
                    let width = text_width(ctx, text, *size);
                    widths.insert(text.clone(), json!(width));
                    texts.push(json!({
                        "text": text,
                        "center": [at.x + width / 2.0, at.y],
                        "size": size,
                        "color": hex(*color),
                    }));
                }
                Visual::DropdownBox { rect, fill, border } => boxes.push(json!({
                    "rect": rect_json(*rect), "fill": hex(*fill), "stroke": hex(*border),
                })),
                Visual::Separator { rect, color } => {
                    boxes.push(json!({"rect": rect_json(*rect), "fill": hex(*color)}));
                }
                Visual::ColorSwatch {
                    rect,
                    color,
                    border,
                } => swatches.push(json!({
                    "rect": rect_json(*rect), "fill": hex(*color), "stroke": hex(*border),
                })),
                Visual::Checkbox { rect, .. } => checkboxes.push(rect_json(*rect)),
                Visual::Image { source, rect, .. } => {
                    images.push(json!({"source": source, "rect": rect_json(*rect)}));
                }
                Visual::Matrix { .. } => {}
            }
        }
        let editors = measure
            .fields
            .iter()
            .filter(|hit| {
                matches!(
                    hit.arg.kind.as_str(),
                    "field_input" | "field_number" | "field_numberdropdown"
                )
            })
            .map(|hit| {
                let value = block
                    .fields
                    .get(&hit.arg.name)
                    .map(|field| field.text.clone())
                    .unwrap_or_else(|| hit.arg.default_value());
                let display = block_field_display_text(&value);
                let width = text_width(
                    ctx,
                    &display,
                    crate::geometry::FIELD_TEXT_FONT_SIZE,
                );
                let base = if block.shadow {
                    measure.outline.bounds()
                } else {
                    hit.rect
                };
                let rect = inline_pill_rect(
                    base,
                    width,
                    1.0,
                    Rect::from_min_size(Pos2::ZERO, vec2(10_000.0, 10_000.0)),
                    false,
                    block.shadow,
                    hit.arg.kind == "field_numberdropdown",
                    rw_addons::theme::ShapeScale::DEFAULT,
                );
                json!({"name": hit.arg.name, "rect": rect_json(rect)})
            })
            .collect::<Vec<_>>();
        let next = block
            .next
            .as_ref()
            .filter(|id| workspace.blocks.contains_key(*id));
        // Scratch Blocks の height は下のノッチ分 8 を含む (block_render_svg_vertical.js:1425-1444)。
        let notch_height = if measure.outline.shape.next() {
            crate::geometry::NOTCH_HEIGHT * measure.outline.scale.notch
        } else {
            0.0
        };
        let inputs: serde_json::Map<String, Value> = block
            .inputs
            .iter()
            .filter_map(|(name, input)| Some((name.clone(), json!(input.visible()?))))
            .collect();
        blocks.push(json!({
            "id": placed.id,
            "opcode": block.opcode,
            "category": def.category,
            "shadow": block.shadow,
            "shape": match measure.outline.shape {
                Shape::Stack => "stack",
                Shape::Hat => "hat",
                Shape::Cap => "cap",
                Shape::Round => "round",
                Shape::Boolean => "boolean",
                Shape::Square => "square",
            },
            "mutation": block.mutation.as_ref().map(|mutation| &mutation.attrs),
            "fields": block.fields.iter().map(|(name, field)| (name.clone(), json!(field.text)))
                .collect::<serde_json::Map<_, _>>(),
            "rows": tokens,
            "inputs": inputs,
            "next": next,
            "at": [placed.at.x, placed.at.y],
            "size": [measure.outline.size.x, measure.outline.size.y + notch_height],
            "fill": hex(measure.colors[0]),
            "stroke": hex(measure.colors[2]),
            "texts": texts,
            "boxes": boxes,
            "swatches": swatches,
            "checkboxes": checkboxes,
            "images": images,
            "editors": editors,
            "empty": measure.empty.iter().map(|(outline, at)| json!({
                "rect": rect_json(Rect::from_min_size(Pos2::ZERO + *at, outline.size)),
                "fill": hex(measure.empty_color),
            })).collect::<Vec<_>>(),
        }));
    }
    Ok(json!({
        "font": {"size": font.size},
        "roots": workspace.roots,
        "palette": palette.json(),
        "widths": widths,
        "blocks": blocks,
    }))
}
