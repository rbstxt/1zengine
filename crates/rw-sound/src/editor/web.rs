//! Browser layout probe for the sound editor's name input width.
//!
//! The name field is a bare `<input type="text">`. Chromium sizes a text control that has no
//! `size` attribute from its intrinsic `kDefaultSize` of 20 characters, and the character width
//! comes from the primary font's OS/2 `xAvgCharWidth` — Helvetica Neue on macOS, Liberation Sans on
//! the Linux pixeldiff runner. That makes the input 139px on one and 160px on the other, and every
//! control after it in the row moves with it. Measuring the browser's own answer keeps both in the
//! reference's columns instead of hardcoding one platform's number.

use std::cell::RefCell;

use super::FONT_TINY;

thread_local! {
    static NAME_INPUT_WIDTH: RefCell<Option<f32>> = const { RefCell::new(None) };
}

/// Intrinsic width of the sound editor's name input, in CSS pixels.
///
/// An `<input>` with no `size` defaults to `size=20`, so recreating it with the reference's exact
/// styles and reading its border box reproduces the reference's own layout. Reference styles:
/// `components/sound-editor/sound-editor.css:55-57` (`.name-input`; `width: 100%` resolves to the
/// intrinsic width because the label's width is itself content-driven),
/// `components/forms/input.css:5-17` (`height: 2rem`, `padding: 0 0.75rem`, `font-size: 0.625rem`,
/// `font-weight: bold`, `border: 1px solid`, `border-radius: 2rem`),
/// `components/gui/gui.css:16-18` (`box-sizing: border-box`), `css/typography.css:2` (font stack).
pub(super) fn intrinsic_text_input_width() -> Option<f32> {
    if let Some(cached) = NAME_INPUT_WIDTH.with_borrow(|value| *value) {
        return Some(cached);
    }
    let width = measure()?;
    NAME_INPUT_WIDTH.with_borrow_mut(|value| *value = Some(width));
    Some(width)
}

fn measure() -> Option<f32> {
    use wasm_bindgen::JsCast as _;

    let document = web_sys::window()?.document()?;
    // `<input>` already defaults to `type=text`, which is what the reference renders.
    let input = document
        .create_element("input")
        .ok()?
        .dyn_into::<web_sys::HtmlElement>()
        .ok()?;
    // `all:initial` keeps the harness page from contributing an inherited font; every style the
    // reference input actually paints with is then declared explicitly below.
    input.style().set_css_text(&format!(
        "all:initial;position:absolute;left:-10000px;visibility:hidden;{}",
        probe_css()
    ));
    document.body()?.append_child(&input).ok()?;
    let width = input.get_bounding_client_rect().width() as f32;
    input.remove();
    (width.is_finite() && width > 0.0).then_some(width)
}

fn probe_css() -> String {
    format!(
        "box-sizing:border-box;height:2rem;padding:0 0.75rem;\
         font-family:{};font-size:{}px;font-weight:700;\
         border-width:1px;border-style:solid;border-radius:2rem;",
        FONT_TINY.font.css_family(),
        FONT_TINY.size,
    )
}
