//! 作者のSVGが枠で見切れないように、viewBox と回転の中心を調整する。

use std::sync::Arc;

use resvg::usvg;

/// 大きくしすぎない上限。Scratch の大きさ制限より十分大きい値にする。
const MAX_SIDE: f64 = 4096.0;

fn svg_num(value: f64) -> String {
    if value == value.trunc() {
        format!("{}", value as i64)
    } else {
        let text = format!("{value:.6}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn parse_viewbox(text: &str) -> Option<[f64; 4]> {
    let values: Vec<f64> = text
        .split([',', ' ', '\t', '\n', '\r'])
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<f64>().ok())
        .collect();
    if values.len() == 4 {
        Some([values[0], values[1], values[2], values[3]])
    } else {
        None
    }
}

#[derive(Clone, Debug)]
struct AttrSpan {
    name: String,
    start: usize,
    end: usize,
}

fn attrs_in_tag(tag: &str) -> Vec<AttrSpan> {
    let bytes = tag.as_bytes();
    let mut i = 0usize;
    while i < bytes.len()
        && bytes[i] != b' '
        && bytes[i] != b'\t'
        && bytes[i] != b'\n'
        && bytes[i] != b'\r'
        && bytes[i] != b'>'
        && bytes[i] != b'/'
    {
        i += 1;
    }
    let mut out = Vec::new();
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'>' || bytes[i] == b'/' {
            break;
        }
        let start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'>'
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let name_end = i;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || (bytes[i] != b'"' && bytes[i] != b'\'') {
            continue;
        }
        let quote = bytes[i];
        i += 1;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        if i < bytes.len() {
            i += 1;
        }
        if start < name_end {
            out.push(AttrSpan {
                name: tag[start..name_end].to_owned(),
                start,
                end: i,
            });
        }
    }
    out
}

fn set_attr(tag: &mut String, name: &str, value: &str) {
    let spans = attrs_in_tag(tag);
    let replacement = format!(" {}=\"{}\"", name, xml_escape(value));
    if let Some(span) = spans.iter().find(|a| a.name == name) {
        tag.replace_range(span.start..span.end, replacement.trim_start());
        // 直前の空白は残っているため、置き換えた部分の先頭には空白を入れない。
    } else {
        let insert_at = tag
            .find('>')
            .map(|i| if tag[..i].ends_with('/') { i - 1 } else { i })
            .unwrap_or(tag.len());
        tag.insert_str(insert_at, &replacement);
    }
}

fn root_start_tag(text: &str, root: usvg::roxmltree::Node<'_, '_>) -> Option<(usize, usize)> {
    let start = root.range().start;
    let bytes = text.as_bytes();
    let mut i = start;
    let mut quote = 0u8;
    while i < bytes.len() {
        let c = bytes[i];
        if quote != 0 {
            if c == quote {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b'>' {
            return Some((start, i + 1));
        }
        i += 1;
    }
    None
}

/// preserveAspectRatio のうち、位置に効く部分だけを読む。
fn aspect_align(value: Option<&str>) -> (f64, f64, bool, bool) {
    let Some(value) = value else {
        return (0.5, 0.5, false, false);
    };
    let mut parts = value.split_whitespace();
    let mut align = parts.next().unwrap_or("xMidYMid");
    if align == "defer" {
        align = parts.next().unwrap_or("xMidYMid");
    }
    if align == "none" {
        return (0.0, 0.0, true, false);
    }
    let slice = value.split_whitespace().last() == Some("slice");
    let x = if align.starts_with("xMin") {
        0.0
    } else if align.starts_with("xMax") {
        1.0
    } else {
        0.5
    };
    let y = if align.contains("YMin") {
        0.0
    } else if align.contains("YMax") {
        1.0
    } else {
        0.5
    };
    (x, y, false, slice)
}

/// SVG の線幅を含む範囲を調べ、足りない分だけ viewBox を広げる。
/// 返り値は新しいSVGと、回転中心へ足すずれ（左上方向は負ではなく正）。
pub fn expand_viewbox(bytes: &[u8]) -> Option<(Vec<u8>, [f64; 2])> {
    let text = std::str::from_utf8(bytes).ok()?;
    let fonts = Arc::new(usvg::fontdb::Database::new());
    let options = usvg::Options {
        fontdb: Arc::clone(&fonts),
        resources_dir: None,
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            ..Default::default()
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(bytes, &options).ok()?;
    let size = tree.size();
    let width = f64::from(size.width());
    let height = f64::from(size.height());
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let bounds = tree.root().abs_stroke_bounding_box();
    let mut pad_left = (-f64::from(bounds.left())).max(0.0);
    let mut pad_top = (-f64::from(bounds.top())).max(0.0);
    let mut pad_right = (f64::from(bounds.right()) - width).max(0.0);
    let mut pad_bottom = (f64::from(bounds.bottom()) - height).max(0.0);
    if pad_left + pad_top + pad_right + pad_bottom < 0.01 {
        return None;
    }

    // 上限を超えるときは縮めて残る。完全に入らなくても、見切れは減る。
    let x_scale = if width + pad_left + pad_right > MAX_SIDE {
        ((MAX_SIDE - width) / (pad_left + pad_right)).max(0.0)
    } else {
        1.0
    };
    let y_scale = if height + pad_top + pad_bottom > MAX_SIDE {
        ((MAX_SIDE - height) / (pad_top + pad_bottom)).max(0.0)
    } else {
        1.0
    };
    pad_left *= x_scale;
    pad_right *= x_scale;
    pad_top *= y_scale;
    pad_bottom *= y_scale;
    if pad_left + pad_top + pad_right + pad_bottom < 0.01 {
        return None;
    }

    let doc = usvg::roxmltree::Document::parse(text).ok()?;
    let root = doc.root_element();
    if !root.has_tag_name("svg") {
        return None;
    }
    let viewbox = root
        .attribute("viewBox")
        .and_then(parse_viewbox)
        .unwrap_or([0.0, 0.0, width, height]);
    if viewbox[2] <= 0.0 || viewbox[3] <= 0.0 {
        return None;
    }
    let sx = width / viewbox[2];
    let sy = height / viewbox[3];
    if sx <= 0.0 || sy <= 0.0 || !sx.is_finite() || !sy.is_finite() {
        return None;
    }
    let new_width = width + pad_left + pad_right;
    let new_height = height + pad_top + pad_bottom;
    let (align_x, align_y, no_aspect, slice) = aspect_align(root.attribute("preserveAspectRatio"));
    let new_viewbox = if no_aspect {
        [
            viewbox[0] - pad_left / sx,
            viewbox[1] - pad_top / sy,
            viewbox[2] + (pad_left + pad_right) / sx,
            viewbox[3] + (pad_top + pad_bottom) / sy,
        ]
    } else {
        let scale = if slice { sx.max(sy) } else { sx.min(sy) };
        let offset_x = (width - viewbox[2] * scale) * align_x;
        let offset_y = (height - viewbox[3] * scale) * align_y;
        [
            viewbox[0] - (pad_left + offset_x) / scale,
            viewbox[1] - (pad_top + offset_y) / scale,
            new_width / scale,
            new_height / scale,
        ]
    };
    let (start, end) = root_start_tag(text, root)?;
    let mut tag = text[start..end].to_owned();
    set_attr(&mut tag, "width", &svg_num(new_width));
    set_attr(&mut tag, "height", &svg_num(new_height));
    set_attr(
        &mut tag,
        "viewBox",
        &format!(
            "{} {} {} {}",
            svg_num(new_viewbox[0]),
            svg_num(new_viewbox[1]),
            svg_num(new_viewbox[2]),
            svg_num(new_viewbox[3])
        ),
    );
    let mut out = String::with_capacity(text.len() + tag.len());
    out.push_str(&text[..start]);
    out.push_str(&tag);
    out.push_str(&text[end..]);
    Some((out.into_bytes(), [pad_left, pad_top]))
}

#[cfg(test)]
mod tests {
    use super::{attrs_in_tag, expand_viewbox};

    #[test]
    fn attrs_are_found() {
        let tag = "<svg width=\"100\" height='100' viewBox=\"0 0 100 100\">";
        let attrs = attrs_in_tag(tag);
        assert!(attrs.iter().any(|a| a.name == "width"));
        assert!(attrs.iter().any(|a| a.name == "height"));
        assert!(attrs.iter().any(|a| a.name == "viewBox"));
    }

    #[test]
    fn viewbox_expands_without_changing_scale() {
        let svg = br##"<svg width="100" height="100" viewBox="0 0 100 100" xmlns="http://www.w3.org/2000/svg"><rect x="0" y="0" width="100" height="100" fill="none" stroke="#f00" stroke-width="20"/></svg>"##;
        let (fixed, shift) = expand_viewbox(svg).unwrap();
        let text = String::from_utf8(fixed).unwrap();
        assert_eq!(shift, [10.0, 10.0]);
        assert!(text.contains("width=\"120\""), "{text}");
        assert!(text.contains("height=\"120\""), "{text}");
        assert!(text.contains("viewBox=\"-10 -10 120 120\""), "{text}");
    }

    #[test]
    fn aspect_ratio_margin_does_not_change_scale() {
        let svg = br##"<svg width="200" height="100" viewBox="0 0 100 100" xmlns="http://www.w3.org/2000/svg"><rect x="0" y="0" width="100" height="100" fill="none" stroke="#f00" stroke-width="20"/></svg>"##;
        let (fixed, shift) = expand_viewbox(svg).unwrap();
        let text = String::from_utf8(fixed).unwrap();
        assert_eq!(shift, [0.0, 10.0]);
        assert!(text.contains("width=\"200\""), "{text}");
        assert!(text.contains("height=\"120\""), "{text}");
        assert!(text.contains("viewBox=\"-50 -10 200 120\""), "{text}");
    }
}
