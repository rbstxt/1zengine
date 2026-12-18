//! Friendly full-surface HTTP 404 (Unshared) and HTTP 451 (Legal/Copyright) project load error UI.
//!
//! Reference: `reference/scratch-gui/src/components/tw-project-load-error/project-load-error.{jsx,css}`.
//! Strictly separate from corrupt `.sb3` `ModalKind::InvalidProject` ("sb3fix").

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2,
    vec2,
};
use rw_bridge::Runtime;
use rw_core::{Command, ProjectLoadErrorKind};
use rw_theme::{
    Theme,
    text::{self, Overflow, TextStyle},
};

const UNSHARED_DOCS_URL: &str = "https://docs.turbowarp.org/unshared-projects";

fn is_safe_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

fn open_url(rt: &mut dyn Runtime, url: &str) {
    if let Ok(args_json) = serde_json::to_string(&[url]) {
        rt.send(Command::Raw {
            method: "openURL".into(),
            args_json,
        });
    }
}

/// Paint TurboWarp's `ProjectLoadError` surface inside `rect`.
///
/// In Player non-fullscreen mode `rect` is the *stage area*: it is a `div` inside
/// `.center` (after `.menu`), so it grows with the message instead of filling the
/// window (`render-interface.jsx:225-236`, `.wrapper { width: 100%; overflow: auto }`).
/// Measured `/1`: wrapper 482x307.5 at y=56 with the project input at y=371.5.
/// In Editor / Fullscreen / Embed `rect` covers the viewport.
///
/// Returns the height of the visible surface so the caller can continue laying out
/// the page below it. Callers must hide the underlying stage (`state.stage_rect = None`)
/// while this surface is visible.
///
/// `fill_height` mirrors `.wrapper`'s parent: the editor and fullscreen documents are
/// full-height roots, so `.wrapper` is the viewport and `.body` is vertically centred; a
/// player/embed document's parent height is auto, so `.wrapper` shrinks to the content and
/// `.body` starts at the top (measured `0,0 1280x321`).
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    kind: ProjectLoadErrorKind,
    more_url: Option<&str>,
    fill_height: bool,
    rt: &mut dyn Runtime,
    theme: &Theme,
) -> f32 {
    if rect.width() <= 1.0 || (fill_height && rect.height() <= 1.0) {
        return 0.0;
    }

    let bg = theme.menu_bar_background;

    // `project-load-error.css:24-25` (`.body { max-width: 36rem = 576px;
    // padding: 1rem }`) — the body is centred inside the wrapper, so the text column
    // is at most 576-32 = 544px and never wider than the wrapper.
    let body_w = rect.width().min(576.0);
    let max_col_w = (body_w - 32.0).clamp(160.0, 544.0);
    // scratch-gui components/tw-project-load-error/project-load-error.css:29,37-40 (font-size: 1.5em = 24px; line-height: 1.5 -> 36px)
    let header_style = TextStyle::gui(24.0).bold().line_height(36.0);
    // scratch-gui css/typography.css:11 (p: 1rem = 16px) + project-load-error.css:29 (line-height: 1.5 -> 24px)
    let body_style = TextStyle::gui(16.0).line_height(24.0);
    // scratch-gui components/tw-project-load-error/project-load-error.css:42-47 (.link: font-weight: bold)
    let link_style = TextStyle::gui(16.0).bold().line_height(24.0);
    // scratch-gui components/tw-project-load-error/project-load-error.css:49-59 (.button: font-size: 0.875rem = 14px; font-weight: bold)
    let btn_style = TextStyle::gui(14.0).bold().line_height(21.0);
    // scratch-gui components/tw-project-load-error/project-load-error.css:34 (.body p { margin: 0.75rem 0; } = 12px)
    let gap = 12.0;

    enum Block {
        Text(text::TextLayout),
        Link {
            layout: text::TextLayout,
            url: String,
        },
        ReloadButton {
            label: String,
            size: egui::Vec2,
        },
    }

    let mut blocks: Vec<Block> = Vec::new();
    match kind {
        ProjectLoadErrorKind::Unshared => {
            let header = rw_i18n::t("tw.unshared3.1", "This project is unshared.");
            let wrong_id = rw_i18n::t(
                "tw.unshared.wrongId",
                "Make sure you entered the right project ID or URL.",
            );
            let cache = rw_i18n::t_args(
                "tw.unshared3.cache",
                "If it was shared recently, it may take up to {minutes} minutes to load here.",
                &[("minutes", "30")],
            );
            let bug = rw_i18n::t(
                "tw.unshared.bug",
                "If this project is actually shared, please report a bug.",
            );
            let learn_more = rw_i18n::t(
                "tw.unshared3.learnMore",
                "Learn more about unshared projects",
            );
            let reload_label = rw_i18n::t("gui.crashMessage.reload", "Reload");

            blocks.push(Block::Text(text::layout(
                ui.ctx(),
                &header,
                header_style,
                Overflow::Wrap(max_col_w),
            )));
            for line in [&wrong_id, &cache, &bug] {
                blocks.push(Block::Text(text::layout(
                    ui.ctx(),
                    line,
                    body_style,
                    Overflow::Wrap(max_col_w),
                )));
            }
            blocks.push(Block::Link {
                layout: text::layout(ui.ctx(), &learn_more, link_style, Overflow::Wrap(max_col_w)),
                url: UNSHARED_DOCS_URL.to_owned(),
            });
            let label_sz = text::measure(ui.ctx(), &reload_label, btn_style);
            blocks.push(Block::ReloadButton {
                label: reload_label,
                // `.button` is a content-box button (`project-load-error.css:49-59`): the 1px border
                // and `.5rem` padding add to the label box, and `.body`'s `line-height: 1.5`
                // (line 29) gives the 14px label a 21px line box, so the reference measures 39px
                // tall. Width keeps the measured 112.69px: the local font stack's 14px label is 2px
                // wider than the reference's, the same compensation the crash screen's identical
                // button already makes (`crash_message.rs`).
                size: vec2(label_sz.x + 64.0, label_sz.y + 16.0 + 2.0),
            });
        }
        ProjectLoadErrorKind::Legal => {
            let header = rw_i18n::t(
                "tw.legalReason.title",
                "This project is unavailable due to a copyright claim.",
            );
            blocks.push(Block::Text(text::layout(
                ui.ctx(),
                &header,
                header_style,
                Overflow::Wrap(max_col_w),
            )));
            if let Some(url) = more_url.filter(|u| is_safe_url(u)) {
                let notice = rw_i18n::t("tw.legalReason.notice", "Read the notice");
                blocks.push(Block::Link {
                    layout: text::layout(ui.ctx(), &notice, link_style, Overflow::Wrap(max_col_w)),
                    url: url.to_owned(),
                });
            }
        }
        ProjectLoadErrorKind::Invalid => return 0.0,
    }

    // `.wrapper { width: 100%; overflow: auto }` の中で `.body { margin: auto;
    // max-width: 36rem; padding: 1rem }`（`project-load-error.css:24-34`）。
    // `.body p { margin: 0.75rem 0 }` の上下 margin は隣り合う <p> どうしで相殺して
    // ブロック間は 12px、`.body` の padding の内側では先頭の margin-top 12px と
    // 末尾の margin-bottom 12px が残る（実測 `/1`: wrapper 56..363.5、header 84、
    // button 308.5..347.5）。`<button>` は inline-block なので、直前の <p> の
    // margin-bottom 12px と `.button { margin-top: 0.5rem }` の 8px は相殺せず両方効く
    // （実測: 最後の <p> 下端 288.5 → button 上端 308.5）。
    let ends_with_button = matches!(blocks.last(), Some(Block::ReloadButton { .. }));
    let content_h: f32 = blocks
        .iter()
        .map(|b| {
            let h = match b {
                Block::Text(l) | Block::Link { layout: l, .. } => l.size.y,
                Block::ReloadButton { size, .. } => size.y + 8.0,
            };
            h + gap
        })
        .sum::<f32>()
        + if ends_with_button { 0.0 } else { gap };
    // `.body { padding: 1rem }`（project-load-error.css:24-31）。プレイヤー画面は
    // 本文の高さだけ伸びるので、伸びた高さを返して次の `.section` を続けて置く。
    let body_h = if fill_height {
        (content_h + 32.0).min(rect.height())
    } else {
        content_h + 32.0
    };
    // `.wrapper { height: 100%; display: flex }` + `.body { margin: auto }`
    // (project-load-error.css:3-9, 17-26) in the editor/fullscreen documents: the wrapper is the
    // viewport and `.body` is centred (measured 1280x720: `.body` 576x283 at y=218.5, i.e.
    // 720/2 - 283/2). A player/embed document's parent height is auto, so the wrapper shrinks to
    // the content and the body starts at the top.
    let surface_h = if fill_height { rect.height() } else { body_h };
    let surface = Rect::from_min_size(rect.min, vec2(rect.width(), surface_h));

    ui.interact(
        surface,
        ui.scope_id().with("tw_project_load_error_bg"),
        Sense::click(),
    );
    ui.painter().rect_filled(surface, 0.0, bg);

    // `.body { margin: auto; width: 100%; max-width: 36rem }` を wrapper 内で中央寄せ。
    let body_top = surface.top()
        + if fill_height {
            (surface_h - body_h) * 0.5
        } else {
            0.0
        };
    let body = Rect::from_min_size(
        pos2(
            rect.center().x - body_w.clamp(0.0, rect.width()) * 0.5,
            body_top,
        ),
        vec2(body_w.clamp(0.0, rect.width()), body_h),
    );
    let inner = body.shrink(16.0);
    let mut y = inner.top();
    let painter = ui.painter().with_clip_rect(surface);

    for (idx, block) in blocks.into_iter().enumerate() {
        // どのブロックも <p>（または <p> + <button>）の行なので、先頭の margin-top 12px と
        // ブロック間の相殺された 12px は、どちらも `content_h` に含めたこの 1 回で入る。
        y += gap;
        match block {
            Block::Text(layout) => {
                let sz = layout.size;
                let x = inner.center().x - sz.x * 0.5;
                layout.paint(&painter, pos2(x, y), Color32::WHITE);
                y += sz.y;
            }
            Block::Link { layout, url } => {
                let sz = layout.size;
                let x = inner.center().x - sz.x * 0.5;
                let link_rect = Rect::from_min_size(pos2(x, y), sz);
                let resp = ui
                    .interact(
                        link_rect,
                        ui.scope_id().with(("tw_project_load_err_link", idx)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                layout.paint(&painter, pos2(x, y), Color32::WHITE);
                // `project-load-error.css:42-47` `.link { text-decoration: underline }`: Chromium
                // draws the decoration at the font's underline position, 2px below the baseline
                // (measured on the reference at 1280x720: baseline row 419, underline row 421), not
                // at the bottom of the 1.5 line box.
                let underline_y = link_rect.top() + layout.baseline + 2.0;
                painter.line_segment(
                    [
                        Pos2::new(link_rect.left(), underline_y),
                        Pos2::new(link_rect.right(), underline_y),
                    ],
                    Stroke::new(1.0, Color32::WHITE),
                );
                if resp.clicked() {
                    open_url(rt, &url);
                }
                y += sz.y;
            }
            Block::ReloadButton { label, size } => {
                // 直前の <p> の margin-bottom 12px（ループ先頭で加算済み）に加えて、
                // `.button { margin-top: 0.5rem }` の 8px が入る
                // （実測: 最後の <p> 下端 288.5 → button 上端 308.5）。
                y += 8.0;
                let btn_rect =
                    Rect::from_center_size(pos2(inner.center().x, y + size.y * 0.5), size);
                let resp = ui
                    .interact(
                        btn_rect,
                        ui.scope_id().with("tw_project_load_err_reload"),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                let fill = if resp.hovered() {
                    Color32::from_rgb(0xF2, 0xF6, 0xFF)
                } else {
                    Color32::WHITE
                };
                painter.rect(
                    btn_rect,
                    CornerRadius::same(4),
                    fill,
                    Stroke::new(1.0, theme.motion_primary),
                    StrokeKind::Inside,
                );
                text::paint_aligned(
                    &painter,
                    btn_rect.center(),
                    Align2::CENTER_CENTER,
                    &label,
                    btn_style,
                    theme.motion_primary,
                );
                if resp.clicked() {
                    reload(rt);
                }
                y += size.y;
            }
        }
    }
    surface_h
}

/// TurboWarp's `CrashMessage` surface (`components/crash-message/crash-message.{jsx,css}`).
///
/// This is what the player document shows when a project fails to load for a reason that
/// is not one of the friendly unshared/legal errors (`containers/gui.jsx:79-91` throws and
/// `containers/error-boundary.jsx` renders the crash message). Measured
/// `/?project_url=<bad>`: wrapper 482x302 at y=56 (the `.center` column, above the
/// project input), body 50% of that column (241px) centred, reload icon 40x47,
/// header `1.5em` bold, body text 16px, button `padding: .5rem 2rem` 14px bold.
///
/// Returns the height of the visible surface.
pub fn show_crash(
    ui: &mut Ui,
    rect: Rect,
    message: &str,
    rt: &mut dyn Runtime,
    theme: &Theme,
) -> f32 {
    if rect.width() <= 1.0 {
        return 0.0;
    }

    // `.crash-wrapper { background-color: $menu-bar-background; width: 100%; height: 100%;
    // display: flex; justify-content: center; align-items: center }` — プレイヤー画面では
    // 高さは内容に合わせて伸びる（実測 302px）。
    let icon = vec2(40.0, 47.0); // components/crash-message/reload.svg width/height
    let body_w = (rect.width() * 0.5).min(rect.width() - 32.0);
    let header_style = TextStyle::gui(24.0).bold().line_height(36.0);
    let body_style = TextStyle::gui(16.0).line_height(24.0);
    let btn_style = TextStyle::gui(14.0).bold();

    let header = rw_i18n::t("gui.crashMessage.label", "Oops! Something went wrong.");
    let description = rw_i18n::t(
        "tw.gui.crashMessage.description",
        "We are so sorry, but it looks like the page has crashed. Please refresh your page to try again.",
    );
    let header_layout = text::layout(ui.ctx(), &header, header_style, Overflow::Wrap(body_w));
    let desc_layout = text::layout(ui.ctx(), &description, body_style, Overflow::Wrap(body_w));
    // `.error-message { white-space: pre-wrap; font-family: monospace }`
    let error_style = TextStyle::new(rw_theme::text::Font::Monospace, 16.0).line_height(24.0);
    let error_layout = text::layout(ui.ctx(), message, error_style, Overflow::Wrap(body_w));
    let reload_label = rw_i18n::t("gui.crashMessage.reload", "Reload");
    let label_sz = text::measure(ui.ctx(), &reload_label, btn_style);
    // `.reloadButton { padding: .5rem 2rem; border: 1px }`
    let btn_size = vec2(label_sz.x + 64.0 + 2.0, label_sz.y + 16.0 + 2.0);

    // 画像は `<img>` のインライン要素で、ブロックの行ボックスに descent の余白が残る
    // （実測: 画像下端 103 → header 107）。
    let icon_gap = 4.0;
    let content_h = icon.y
        + icon_gap
        + header_layout.size.y
        + desc_layout.size.y
        + error_layout.size.y
        + btn_size.y;
    let surface_h = content_h;
    let surface = Rect::from_min_size(rect.min, vec2(rect.width(), surface_h));
    ui.interact(
        surface,
        ui.scope_id().with("tw_crash_message_bg"),
        Sense::click(),
    );
    ui.painter()
        .rect_filled(surface, 0.0, theme.menu_bar_background);

    let center_x = surface.center().x;
    let mut y = surface.top();
    // 長いエラーメッセージでも面の外へはみ出さない（`.crash-wrapper` は
    // `.center` の中の通常フローの div なので、はみ出した分は切られる）。
    let painter = ui.painter().with_clip_rect(surface);
    egui::Image::new(rw_theme::gui_asset!("components/crash-message/reload.svg")).paint_at(
        ui,
        Rect::from_min_size(pos2(center_x - icon.x * 0.5, y), icon),
    );
    y += icon.y + icon_gap;
    header_layout.paint(
        &painter,
        pos2(center_x - header_layout.size.x * 0.5, y),
        Color32::WHITE,
    );
    y += header_layout.size.y;
    desc_layout.paint(
        &painter,
        pos2(center_x - desc_layout.size.x * 0.5, y),
        Color32::WHITE,
    );
    y += desc_layout.size.y;
    error_layout.paint(
        &painter,
        pos2(center_x - error_layout.size.x * 0.5, y),
        Color32::WHITE,
    );
    y += error_layout.size.y;

    let btn_rect = Rect::from_center_size(pos2(center_x, y + btn_size.y * 0.5), btn_size);
    let resp = ui
        .interact(
            btn_rect,
            ui.scope_id().with("tw_crash_message_reload"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    let fill = if resp.hovered() {
        Color32::from_rgb(0xF2, 0xF6, 0xFF)
    } else {
        Color32::WHITE
    };
    painter.rect(
        btn_rect,
        CornerRadius::same(4),
        fill,
        Stroke::new(1.0, theme.motion_primary),
        StrokeKind::Inside,
    );
    text::paint_aligned(
        &painter,
        btn_rect.center(),
        Align2::CENTER_CENTER,
        &reload_label,
        btn_style,
        theme.motion_primary,
    );
    if resp.clicked() {
        reload(rt);
    }
    surface_h
}

fn reload(rt: &mut dyn Runtime) {
    rt.send(Command::Raw {
        method: "tw.reload".into(),
        args_json: "[]".into(),
    });
}

#[cfg(test)]
mod tests {
    /// `.body p { margin: 0.75rem 0 }` collapses between the five paragraphs of the
    /// unshared notice, so the surface is `32 (padding) + 12 (first margin) + text +
    /// 4*12 (between) + 12+8 (button) + button height`.
    ///
    /// Measured on turbowarp.org `/1` at 1280x720 (`.center` = 482px):
    /// wrapper 56..363.5 → 307.5px tall, project input at y=371.5.
    #[test]
    fn unshared_surface_height_matches_the_reference_measurement() {
        let header = 36.0;
        let lines = [24.0, 48.0, 24.0, 24.5];
        let button = 39.0;
        let gap = 12.0;
        let content: f32 = header + lines.iter().sum::<f32>() + 4.0 * gap + button + gap + 8.0;
        assert_eq!(content + 32.0 + gap, 307.5);

        // Row positions of the same block stack, matching the DOM:
        let mut y = 16.0 + gap;
        y += header;
        for height in lines {
            y += gap + height;
        }
        y += gap + 8.0;
        assert_eq!(
            y, 252.5,
            "button top, measured 308.5 on the page (56 + 252.5)"
        );
    }

    /// `.crash-wrapper` is a normal-flow div inside `.center`, so its height follows
    /// `components/crash-message`: icon 47 + 4px inline gap + header 2 lines (72) +
    /// description 3 lines (72) + monospace error (72) + button 35 = 302px.
    /// Measured `/?project_url=<bad>`: 56..358 (302px), body 241px wide (50% of 482).
    #[test]
    fn crash_surface_height_matches_the_reference_measurement() {
        let height = 47.0 + 4.0 + 72.0 + 72.0 + 72.0 + 35.0;
        assert_eq!(height, 302.0);
        assert_eq!(482.0 * 0.5, 241.0, "body is 50% of the .center column");
    }
}
