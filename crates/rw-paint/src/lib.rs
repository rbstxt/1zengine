//! Rust costume editor for Scratch SVG and bitmap assets.

mod bitmap;
mod canvas;
mod editor;
mod fonts;
mod geometry;
mod onion;
mod standalone;
mod text_raster;
mod toolbar;
mod vector;

pub use editor::Editor;
pub use fonts::{install_paint_font, paint_font_bytes, paint_font_database, paint_svg_options};
pub use standalone::{PaintCostume, PaintEdit, PaintEditor, PaintHistory};
pub use toolbar::rtl_vector_editor_preferred_width;

// `#[doc(hidden)]` surface for the out-of-crate property tests in `tear/rust`. Not a public API;
// nothing outside `tear/rust` should use it.
#[doc(hidden)]
pub mod tear_support;

use kurbo::Rect;

// scratch-paint helper/view.js:29-32,39 (ART_BOARD_WIDTH = 480 * 2, ART_BOARD_HEIGHT = 360 * 2)
const ARTBOARD: Rect = Rect::new(0.0, 0.0, 960.0, 720.0);

#[cfg(test)]
mod default_costume {
    // scratch-gui lib/default-project/index.js:6 and project-data.js:68-69
    pub const DANGO: &str = include_str!("../../../assets/gui/lib/default-project/dango-cat.svg");
    pub const ROTATION_CENTER: kurbo::Point =
        kurbo::Point::new(30.74937882782359, 58.864768144346826);
}

fn workspace(board: Rect) -> Rect {
    // scratch-paint helper/view.js:33-37 (MAX_WORKSPACE_BOUNDS expands artboard by 1/4 on each side)
    board.inflate(board.width() / 4.0, board.height() / 4.0)
}
