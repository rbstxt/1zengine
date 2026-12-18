//! Full SVG serializer for `blocks2image` (Export all / selected blocks as SVG or PNG).

use std::fmt::Write;

use egui::{Color32, Pos2, Rect};

use crate::layout::{Layout, PlacedBlock, Script, Visual};
use crate::model::escape;

pub(crate) fn script_svg(script: &Script, bold: bool, shadow: bool) -> String {
    let blocks: Vec<&PlacedBlock> = script.blocks.iter().collect();
    blocks_svg(&blocks, script.bounds, bold, shadow)
}

pub(crate) fn workspace_svg(layout: &Layout, bold: bool, shadow: bool) -> String {
    let Some(bounds) = layout.bounds else {
        return r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"></svg>"#.to_owned();
    };
    let blocks: Vec<&PlacedBlock> = layout
        .scripts
        .iter()
        .flat_map(|script| script.blocks.iter())
        .collect();
    blocks_svg(&blocks, bounds, bold, shadow)
}

pub(crate) fn blocks_svg(
    blocks: &[&PlacedBlock],
    bounds: Rect,
    bold: bool,
    shadow: bool,
) -> String {
    let bounds = bounds.expand(4.0);
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="{x} {y} {w} {h}">"#,
        x = bounds.min.x,
        y = bounds.min.y,
        w = bounds.width().max(1.0),
        h = bounds.height().max(1.0),
    );
    if shadow {
        svg.push_str(
            r##"<defs><filter id="rw-text-shadow"><feDropShadow dx="0" dy="1" stdDeviation="0.5" flood-color="#000" flood-opacity="0.35"/></filter></defs>"##,
        );
    }
    let font_weight = if bold { "700" } else { "500" };
    let text_filter = if shadow {
        r#" filter="url(#rw-text-shadow)""#
    } else {
        ""
    };

    for block in blocks {
        let [fill, _, stroke] = block.measure.colors;
        write_polygon(
            &mut svg,
            &block.measure.outline.points(),
            block.at,
            fill,
            Some(stroke),
        );

        for (empty_outline, offset) in &block.measure.empty {
            write_polygon(
                &mut svg,
                &empty_outline.points(),
                block.at + *offset,
                block.measure.empty_color,
                None,
            );
        }

        for decoration in &block.measure.decorations {
            match decoration {
                Visual::Separator { rect, color: col } => {
                    let r = rect.translate(block.at.to_vec2());
                    let _ = write!(
                        svg,
                        r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{}"/>"#,
                        r.min.x,
                        r.min.y,
                        r.width(),
                        r.height(),
                        color(*col),
                    );
                }
                Visual::DropdownBox { rect, fill, border } => {
                    let r = rect.translate(block.at.to_vec2());
                    let _ = write!(
                        svg,
                        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="4" ry="4" fill="{}" stroke="{}" stroke-width="1"/>"#,
                        r.min.x,
                        r.min.y,
                        r.width(),
                        r.height(),
                        color(*fill),
                        color(*border),
                    );
                }
                Visual::ColorSwatch {
                    rect,
                    color: fill,
                    border,
                }
                | Visual::Checkbox { rect, fill, border } => {
                    let radius = if matches!(decoration, Visual::ColorSwatch { .. }) {
                        rect.height() * 0.5
                    } else {
                        2.0
                    };
                    let r = rect.translate(block.at.to_vec2());
                    let _ = write!(
                        svg,
                        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{radius}" ry="{radius}" fill="{}" stroke="{}" stroke-width="1"/>"#,
                        r.min.x,
                        r.min.y,
                        r.width(),
                        r.height(),
                        color(*fill),
                        color(*border),
                    );
                }
                Visual::Matrix { at, cells, off } => {
                    let origin = *at + block.at.to_vec2();
                    for (idx, &lit) in cells.iter().enumerate() {
                        let col = (idx % 5) as f32;
                        let row = (idx / 5) as f32;
                        let cx = origin.x + 1.0 + col * 5.0;
                        let cy = origin.y + 1.0 + row * 5.0;
                        let _ = write!(
                            svg,
                            r#"<rect x="{cx}" y="{cy}" width="4" height="4" rx="1" fill="{}"/>"#,
                            if lit {
                                "#ffffff".to_owned()
                            } else {
                                color(*off)
                            },
                        );
                    }
                }
                Visual::Image {
                    source,
                    rect,
                    flip_x,
                } => {
                    let r = rect.translate(block.at.to_vec2());
                    if source == "dropdown-arrow.svg" {
                        let arrow_fill = color(block.measure.arrow_color);
                        let cx = r.center().x;
                        let cy = r.center().y;
                        let _ = write!(
                            svg,
                            r#"<path d="M {},{} L {},{} L {},{} Z" fill="{arrow_fill}"/>"#,
                            cx - 4.5,
                            cy - 2.0,
                            cx + 4.5,
                            cy - 2.0,
                            cx,
                            cy + 3.5,
                        );
                    } else if let Some(uri) = embedded_media_uri(source) {
                        if *flip_x {
                            let tx = r.min.x + r.max.x;
                            let _ = write!(
                                svg,
                                r#"<image href="{uri}" x="{}" y="{}" width="{}" height="{}" transform="translate({tx},0) scale(-1,1)"/>"#,
                                r.min.x,
                                r.min.y,
                                r.width(),
                                r.height(),
                            );
                        } else {
                            let _ = write!(
                                svg,
                                r#"<image href="{uri}" x="{}" y="{}" width="{}" height="{}"/>"#,
                                r.min.x,
                                r.min.y,
                                r.width(),
                                r.height(),
                            );
                        }
                    }
                }
                Visual::Text {
                    text,
                    at,
                    size,
                    color: foreground,
                    ..
                } => {
                    if text.is_empty() {
                        continue;
                    }
                    let at = *at + block.at.to_vec2();
                    let _ = write!(
                        svg,
                        r#"<text x="{}" y="{}" dominant-baseline="central" font-family="Helvetica Neue, Helvetica, Arial, sans-serif" font-weight="{font_weight}" font-size="{size}" fill="{}"{text_filter}>"#,
                        at.x,
                        at.y,
                        color(*foreground),
                    );
                    escape(&mut svg, text);
                    svg.push_str("</text>");
                }
            }
        }
    }
    svg.push_str("</svg>");
    svg
}

fn write_polygon(
    svg: &mut String,
    points: &[Pos2],
    offset: Pos2,
    fill: Color32,
    stroke: Option<Color32>,
) {
    if points.is_empty() {
        return;
    }
    let _ = write!(svg, r#"<polygon fill="{}""#, color(fill));
    if let Some(stroke) = stroke {
        let _ = write!(svg, r#" stroke="{}" stroke-width="1""#, color(stroke));
    }
    svg.push_str(r#" points=""#);
    for point in points {
        let Pos2 { x, y } = *point + offset.to_vec2();
        let _ = write!(svg, "{x:.2},{y:.2} ");
    }
    svg.push_str(r#""/>"#);
}

fn embedded_media_uri(source: &str) -> Option<&'static str> {
    if source.ends_with("green-flag.svg") {
        Some(
            "data:image/svg+xml;utf8,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20viewBox%3D%220%200%2016.63%2017.5%22%3E%3Cpath%20d%3D%22M.75%202a6.44%206.44%200%20017.69%200h0a6.44%206.44%200%20007.69%200v10.4a6.44%206.44%200%2001-7.69%200h0a6.44%206.44%200%2000-7.69%200%22%20fill%3D%22%234cbf56%22%20stroke%3D%22%2345993d%22%20stroke-linecap%3D%22round%22%20stroke-linejoin%3D%22round%22%2F%3E%3Cpath%20stroke-width%3D%221.5%22%20fill%3D%22%234cbf56%22%20stroke%3D%22%2345993d%22%20stroke-linecap%3D%22round%22%20stroke-linejoin%3D%22round%22%20d%3D%22M.75%2016.75v-16%22%2F%3E%3C%2Fsvg%3E",
        )
    } else {
        None
    }
}

fn color(color: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b())
}
