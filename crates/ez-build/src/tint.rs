//! HSVA で描くコスチュームを赤くする。
//!
//! Scratch の色の効果は、白や灰色の絵に色を付けられない。HSVA は #ff0000 の絵を前提に
//! 効果の値を決めるので、ほかの色で描かれた SVG は書き出すときに赤へ置き換える。

const PROPERTIES: [&str; 5] = ["stop-color", "flood-color", "stroke", "fill", "color"];

fn is_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

/// 色の値を赤にする。透明度は残す。色でない値は `None`。
fn red(value: &str) -> Option<String> {
    let lower = value.trim().to_ascii_lowercase();
    if lower.is_empty()
        || lower.starts_with("url(")
        || lower.starts_with("var(")
        || matches!(
            lower.as_str(),
            "none" | "transparent" | "inherit" | "initial" | "unset" | "currentcolor"
        )
    {
        return None;
    }
    if let Some(hex) = lower.strip_prefix('#') {
        return Some(match hex.len() {
            4 => format!("#f00{}", &hex[3..]),
            8 => format!("#ff0000{}", &hex[6..]),
            _ => "#ff0000".to_owned(),
        });
    }
    if (lower.starts_with("rgba(") || lower.starts_with("hsla("))
        && let Some((_, alpha)) = lower.trim_end_matches(')').rsplit_once([',', '/'])
    {
        return Some(format!("rgba(255,0,0,{})", alpha.trim()));
    }
    Some("#ff0000".to_owned())
}

/// `at` から始まる `名前="値"` か `名前: 値` の、値の範囲。
fn value_range(svg: &str, at: usize, name: &str) -> Option<(usize, usize)> {
    let bytes = svg.as_bytes();
    if at > 0 && is_name(bytes[at - 1]) {
        return None;
    }
    let mut i = at + name.len();
    while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
        i += 1;
    }
    let separator = *bytes.get(i)?;
    i += 1;
    while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
        i += 1;
    }
    let end = match separator {
        b'=' => {
            let quote = *bytes.get(i)?;
            if quote != b'"' && quote != b'\'' {
                return None;
            }
            i += 1;
            i + svg[i..].find(quote as char)?
        }
        b':' => i + svg[i..].find([';', '}', '"', '\'', '<', '!'])?,
        _ => return None,
    };
    Some((i, end))
}

fn recolor(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut copied = 0;
    let mut i = 0;
    while i < svg.len() {
        let found = svg.is_char_boundary(i).then(|| {
            PROPERTIES
                .iter()
                .filter(|name| svg[i..].starts_with(**name))
                .find_map(|name| value_range(svg, i, name))
        });
        if let Some(Some((start, end))) = found {
            if let Some(color) = red(&svg[start..end]) {
                out.push_str(&svg[copied..start]);
                out.push_str(&color);
                copied = end;
            }
            i = end;
        }
        i += 1;
    }
    out.push_str(&svg[copied..]);
    out
}

/// 色がすべて赤いか。
pub(crate) fn is_red(svg: &[u8]) -> bool {
    std::str::from_utf8(svg).is_ok_and(|svg| {
        let plain = svg.to_ascii_lowercase();
        recolor(&plain) == plain
    })
}

pub(crate) fn tint_red(svg: &[u8]) -> Option<Vec<u8>> {
    let svg = std::str::from_utf8(svg).ok()?;
    let mut out = recolor(svg);
    // 塗りを書いていない図形は黒になるので、根元にも赤を置く。
    let root = out.find("<svg")?;
    let end = root + out[root..].find('>')?;
    if !out[root..end].contains("fill") {
        out.insert_str(root + 4, " fill=\"#ff0000\"");
    }
    (out != svg).then(|| out.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tint(svg: &str) -> String {
        tint_red(svg.as_bytes()).map_or_else(|| svg.to_owned(), |v| String::from_utf8(v).unwrap())
    }

    #[test]
    fn colors_become_red_and_other_values_stay() {
        assert_eq!(
            tint(
                r##"<svg width="9"><g fill="none" stroke='#12345680' stroke-width="2"><path style="fill:rgba(1, 2, 3, .5);fill-rule:evenodd;stroke: white"/><path fill="url(#a)" fill-opacity="0.3"/></g><stop stop-color="blue"/></svg>"##
            ),
            r##"<svg fill="#ff0000" width="9"><g fill="none" stroke='#ff000080' stroke-width="2"><path style="fill:rgba(255,0,0,.5);fill-rule:evenodd;stroke: #ff0000"/><path fill="url(#a)" fill-opacity="0.3"/></g><stop stop-color="#ff0000"/></svg>"##
        );
        assert_eq!(
            tint("<svg><style>.a{fill:#fff}</style><text>色</text></svg>"),
            "<svg fill=\"#ff0000\"><style>.a{fill:#ff0000}</style><text>色</text></svg>"
        );
        assert!(is_red(b"<svg><path fill=\"#FF0000\"/></svg>"));
        assert!(!is_red(b"<svg><path fill=\"#fff\"/></svg>"));
    }
}
