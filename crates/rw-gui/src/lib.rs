//! エディタの外枠の UI。各モジュールは担当者ごとに分かれている（docs/ownership.md）。

pub mod asset_list;
pub mod backpack;
mod border;
pub mod drop_zones;
pub mod menu_bar;
pub mod modals;
mod perf;
pub use perf::scroll_span;
pub mod stage_header;
pub mod target_pane;

const PIXEL_STATE: &str = "rw_gui_pixel_state";

/// Select deterministic UI state for the browser capture driver.
pub fn test_state(ctx: &egui::Context, name: &str) {
    ctx.data_mut(|data| {
        data.insert_temp(egui::Id::unique(PIXEL_STATE), name.to_owned());
        data.insert_temp(egui::Id::unique((PIXEL_STATE, "pending")), name.to_owned());
    });
    menu_bar::test_menu(ctx, name);
    egui::Popup::close_all(ctx);
    if let Some(id) = ctx.memory(|memory| memory.focused()) {
        ctx.memory_mut(|memory| memory.surrender_focus(id));
    }
}

pub(crate) fn is_pixel_state(ctx: &egui::Context, name: &str) -> bool {
    ctx.data(|data| data.get_temp::<String>(egui::Id::unique(PIXEL_STATE)))
        .is_some_and(|state| state == name)
}

/// Thumbnails the wasm loader still has queued or decoding.
///
/// `rw-app`'s pixel-test driver polls this (it is not part of [`egui::Context::has_pending_images`])
/// so a canonical library capture never screenshots an empty grid; `tools/pixeldiff/common.mjs`
/// `settle()` reads the same number through `window.rustwarpTest.thumbnailsPending()`.
pub fn pending_thumbnail_count(ctx: &egui::Context) -> usize {
    target_pane::thumbnails::pending_count(ctx)
}

pub(crate) fn take_pixel_action(ctx: &egui::Context, name: &str) -> bool {
    let id = egui::Id::unique((PIXEL_STATE, "pending"));
    ctx.data_mut(|data| {
        let matched = data
            .get_temp::<String>(id)
            .is_some_and(|state| state == name);
        if matched {
            data.remove::<String>(id);
        }
        matched
    })
}
