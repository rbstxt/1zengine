//! `components/alerts/` + `lib/alerts/index.jsx` の再現。
//! 標準/拡張アラートを画面上部（メニューバーの下）に積み、期限切れを自動消去する。
//! インラインアラート（`AlertType::Inline`）は `menu_bar` 側で描画する。

use std::time::Duration;

use egui::{Color32, CornerRadius, CursorIcon, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use rw_bridge::Runtime;
use rw_core::{Alert, AlertIcon, AlertLevel, AlertType, AppState, Command};
use rw_theme::{
    Theme,
    text::{self, Overflow, TextStyle},
};

use super::frame::{self, Palette};

#[derive(Clone, Debug)]
enum AlertButtonKind {
    SaveNow,
    Download,
    Reconnect(String),
    Custom(Option<Command>),
}

struct ButtonSpec {
    label: String,
    kind: AlertButtonKind,
}

/// アラート 1 件の翻訳済みメッセージ（`lib/alerts/index.jsx`）。
pub fn localized_message(alert: &Alert) -> String {
    if alert.alert_type == AlertType::Extension {
        let ext_name = match alert.extension_id.as_deref() {
            Some("microbit") => "micro:bit",
            Some("ev3") => "LEGO MINDSTORMS EV3",
            Some("boost") => "LEGO BOOST",
            Some("wedo2") => "LEGO Education WeDo 2.0",
            Some("gdxfor") => "Go Direct Force & Acceleration",
            Some(other) => other,
            None => return alert.message.clone(),
        };
        return rw_i18n::t_args(
            "tw.alerts.lostPeripheralConnection",
            "Lost connection to {extensionName}.",
            &[("extensionName", ext_name)],
        );
    }
    match alert.alert_id.as_deref() {
        Some("createSuccess") => {
            rw_i18n::t("gui.alerts.createsuccess", "New project created.")
        }
        Some("createCopySuccess") => {
            rw_i18n::t("gui.alerts.createcopysuccess", "Project saved as a copy.")
        }
        Some("createRemixSuccess") => {
            rw_i18n::t("gui.alerts.createremixsuccess", "Project saved as a remix.")
        }
        Some("creating") => rw_i18n::t("gui.alerts.creating", "Creating new…"),
        Some("creatingCopy") => rw_i18n::t("gui.alerts.creatingCopy", "Copying project…"),
        Some("creatingRemix") => rw_i18n::t("gui.alerts.creatingRemix", "Remixing project…"),
        Some("creatingError") => rw_i18n::t(
            "gui.alerts.creatingError",
            "Could not create the project. Please try again!",
        ),
        Some("savingError") => rw_i18n::t("gui.alerts.savingError", "Project could not save."),
        Some("saveSuccess") => rw_i18n::t("gui.alerts.savesuccess", "Project saved."),
        Some("twSaveToDiskSuccess") => {
            rw_i18n::t("tw.alerts.savedToDisk", "Saved to your computer.")
        }
        Some("saving") => rw_i18n::t("gui.alerts.saving", "Saving project…"),
        Some("twCreatingRestorePoint") => {
            rw_i18n::t("tw.alerts.creatingRestorePoint", "Creating restore point…")
        }
        Some("twRestorePointSuccess") => rw_i18n::t(
            "tw.alerts.restorePointSuccess",
            "Access restore points in \"File\"",
        ),
        Some("twRestorePointError") => rw_i18n::t(
            "tw.alerts.restorePointError",
            "Could not create restore point",
        ),
        Some("cloudInfo") => rw_i18n::t_args(
            "gui.alerts.cloudInfo",
            "Please note, cloud variables only support numbers, not letters or symbols. {learnMoreLink}",
            &[("learnMoreLink", "")],
        )
        .trim_end()
        .to_owned(),
        Some("importingAsset") => rw_i18n::t("gui.alerts.importing", "Importing…"),
        _ => alert.message.clone(),
    }
}

fn localized_link_label(alert: &Alert) -> Option<String> {
    if alert.alert_id.as_deref() == Some("cloudInfo") {
        Some(rw_i18n::t("gui.alerts.cloudInfoLearnMore", "Learn more."))
    } else {
        alert.link_label.clone()
    }
}

fn buttons_for(alert: &Alert) -> Vec<ButtonSpec> {
    let mut buttons = Vec::new();
    if alert.show_save_now {
        buttons.push(ButtonSpec {
            label: rw_i18n::t("gui.alerts.tryAgain", "Try Again"),
            kind: AlertButtonKind::SaveNow,
        });
    }
    if alert.show_download {
        buttons.push(ButtonSpec {
            label: rw_i18n::t("gui.alerts.download", "Download"),
            kind: AlertButtonKind::Download,
        });
    }
    if alert.show_reconnect {
        buttons.push(ButtonSpec {
            label: rw_i18n::t("gui.connection.reconnect", "Reconnect"),
            kind: AlertButtonKind::Reconnect(alert.extension_id.clone().unwrap_or_default()),
        });
    }
    if let Some(action) = &alert.action {
        buttons.push(ButtonSpec {
            label: action.label.clone(),
            kind: AlertButtonKind::Custom(action.command.clone()),
        });
    }
    buttons
}

// scratch-gui components/alerts/alert.css:74-98 (.alert-connection-button)
const ACTION_BUTTON_MIN_WIDTH: f32 = 104.0; // alert.css:76 (width: 6.5rem = 104px)
const ACTION_BUTTON_MIN_HEIGHT: f32 = 32.0; // alert.css:75 (min-height: 2rem = 32px)
const ACTION_BUTTON_PAD_X: f32 = 14.4; // alert.css:77 (padding: 0.55rem 0.9rem -> 0.9rem = 14.4px)
const ACTION_BUTTON_PAD_Y: f32 = 8.8; // alert.css:77 (0.55rem = 8.8px)
const ACTION_BUTTON_GAP: f32 = 13.0; // alert.css:93,97 (margin-right/left: 13px)
const ACTION_BUTTON_RADIUS: u8 = 6; // alert.css:78 (border-radius: 0.35rem = 5.6px ≈ 6px)
const ACTION_BUTTON_STYLE: TextStyle = TextStyle::gui(12.32).bold(); // alert.css:81-82 (font-weight: 700; font-size: 0.77rem = 12.32px)
const ALERT_TOP_OFFSET: f32 = 53.0; // scratch-gui components/gui/gui.css:315 (margin-top: 53px)
// scratch-gui components/alerts/alerts.css:3-5 (`.alerts-inner-container { min-width: 200px;
// max-width: 548px }`). `.alert` is `width: 100%` with `box-sizing: content-box`
// (alert.css:15 `padding: 0 1rem`, alert.css:17/23/29 `border: 1px`), so the card Blink paints is
// the inner container width plus 2 * (16 + 1) = 34px.
const ALERTS_INNER_MIN_WIDTH: f32 = 200.0; // alerts.css:3
const ALERTS_INNER_MAX_WIDTH: f32 = 548.0; // alerts.css:4
const ALERT_BOX_EXTRA_WIDTH: f32 = 34.0; // alert.css:14-17 (2 * (1rem padding + 1px border))
const ALERT_MARGIN_BOTTOM: f32 = 7.0; // scratch-gui components/alerts/alert.css:16 (margin-bottom: 7px)
const ALERT_RADIUS: u8 = 8; // scratch-gui components/alerts/alert.css:11 (border-radius: $space = 8px)
// alert.css:11-16 (`.alert { padding-top/bottom: .875rem; padding-left/right: 1rem;
// border: 1px; min-height: 1.5rem }` — the default `content-box` sizing applies).
const ALERT_PAD_Y: f32 = 14.0; // alert.css:12-13 (.875rem = 14px)
const ALERT_PAD_X: f32 = 16.0; // alert.css:14-15 (1rem = 16px)
const ALERT_BORDER_WIDTH: f32 = 1.0; // alert.css:17,23,29 (border: 1px solid)
const ALERT_MIN_CONTENT_HEIGHT: f32 = 24.0; // alert.css:16 (min-height: 1.5rem = 24px)
/// `padding + border` on one side, i.e. where the content box starts inside the card.
const ALERT_SIDE_INSET: f32 = ALERT_PAD_X + ALERT_BORDER_WIDTH; // 17px
const ALERT_MSG_FONT_SIZE: f32 = 13.0; // scratch-gui components/alerts/alert.css:51 (font-size: .8125rem = 13px)
const ALERT_MSG_LINE_HEIGHT: f32 = 14.0; // scratch-gui components/alerts/alert.css:52 (line-height: .875rem = 14px)
const ALERT_MSG_PAD_RIGHT: f32 = 8.0; // scratch-gui components/alerts/alert.css:53 (padding-right: .5rem)
const ALERT_MSG_COLOR: Color32 = Color32::from_rgb(0x55, 0x55, 0x55); // scratch-gui components/alerts/alert.css:49 (color: #555)
const ALERT_WARN_BG: Color32 = Color32::from_rgb(0xFF, 0xF0, 0xDF); // scratch-gui components/alerts/alert.css:22 (#FFF0DF)
const ALERT_WARN_BORDER: Color32 = Color32::from_rgb(0xFF, 0x8C, 0x1A); // scratch-gui components/alerts/alert.css:23,79 (#FF8C1A)
const CLOSE_CONTAINER_SIZE: f32 = 30.0; // scratch-gui components/alerts/alert.css:69-70 (30px x 30px)
const CLOSE_CIRCLE_RADIUS: f32 = 14.0; // scratch-gui components/close-button/close-button.css:36-37 (1.75rem = 28px -> r = 14px)
const CLOSE_RING_WIDTH: f32 = 2.0; // scratch-gui components/close-button/close-button.css:38,43 (box-shadow: 0 0 0 2px)
const CLOSE_HOVER_RING_WIDTH: f32 = 4.0; // scratch-gui components/close-button/close-button.css:27,29 (hover box-shadow: 0 0 0 4px)
const CLOSE_HOVER_SCALE: f32 = 1.1; // scratch-gui components/close-button/close-button.css:26,28 (hover transform: scale(1.1))
const CLOSE_ICON_SIZE: f32 = 12.0; // scratch-gui components/close-button/close-button.css:60-63 (.large .close-icon: 0.75rem = 12px)
const CLOSE_ICON_ORANGE_SCALE: f32 = 1.4; // scratch-gui components/close-button/close-button.css:47-50 (.close-icon.orange: transform: scale(1.4))
const SPINNER_OUTER_SIZE: f32 = 26.0; // scratch-gui components/spinner/spinner.css:3-8 (1.25rem + 2 * .1875rem border)

// scratch-gui components/alerts/alert.css:24 (rgba(255, 140, 26, 0.25))
fn alert_warn_shadow() -> Color32 {
    Color32::from_rgba_unmultiplied(255, 140, 26, 64)
}

// scratch-gui components/close-button/close-button.css:42-43 (hsla(29, 100%, 54%, 0.2) = rgba(255, 134, 20, 0.2))
fn close_orange_bg() -> Color32 {
    Color32::from_rgba_unmultiplied(255, 134, 20, 51)
}

struct LaidOutButton {
    width: f32,
    height: f32,
    layout: text::TextLayout,
}

fn icon_slot_width(alert: &Alert) -> f32 {
    match alert.icon {
        Some(AlertIcon::Spinner) => 42.0,
        Some(AlertIcon::Success) | Some(AlertIcon::Extension(_)) => 36.0,
        None => 0.0,
    }
}

/// Height of the `.icon-section` row (`alert.css:35-38`): `min-height: 1.25rem` plus whatever the
/// icon itself needs. The spinner is a `content-box` 1.25rem square with a `.1875rem` border on
/// every side (`spinner.css:3-8`), so it is 26px tall; the success/extension images are 24px.
fn icon_slot_height(alert: &Alert) -> f32 {
    match alert.icon {
        Some(AlertIcon::Spinner) => SPINNER_OUTER_SIZE,
        Some(AlertIcon::Success) | Some(AlertIcon::Extension(_)) => 24.0,
        None => 0.0,
    }
}

fn measure_button_width(ctx: &egui::Context, label: &str) -> f32 {
    let text_w = text::measure(ctx, label, ACTION_BUTTON_STYLE).x;
    (text_w + ACTION_BUTTON_PAD_X * 2.0)
        .ceil()
        .max(ACTION_BUTTON_MIN_WIDTH)
}

/// Width of `.alert-message`'s inline content, i.e. the run's max-content advance.
///
/// At devicePixelRatio 1 Blink lays HTML text out with hinted, whole-pixel glyph advances, so
/// `max-content` of a run is an integer number of CSS px. Canvas2D (which `text::measure` uses)
/// positions glyphs with the unhinted fractional advances instead, and its total comes out up to
/// a pixel short: the reference's "Project could not save." is 143px, "New project created."
/// 128px and "Importing…" 116px, matching the `.alert` border boxes of 366/240/234px. Rounding
/// the advance up restores the integer flex basis Blink uses.
fn alert_message_advance(ctx: &egui::Context, text: &str) -> f32 {
    let style = TextStyle::gui(ALERT_MSG_FONT_SIZE).bold();
    text::measure(ctx, text, style).x.ceil()
}

fn buttons_total_width(widths: &[f32], has_close: bool) -> f32 {
    let mut w = 0.0;
    let count = widths.len();
    for (i, &btn_w) in widths.iter().enumerate() {
        w += btn_w;
        if i + 1 < count || has_close {
            w += ACTION_BUTTON_GAP;
        }
    }
    if has_close {
        w += 30.0;
    }
    w
}

fn layout_buttons(
    ctx: &egui::Context,
    buttons: &[ButtonSpec],
    has_close: bool,
    card_width: f32,
    icon_w: f32,
) -> Vec<LaidOutButton> {
    if buttons.is_empty() {
        return Vec::new();
    }
    let desired: Vec<f32> = buttons
        .iter()
        .map(|spec| measure_button_width(ctx, &spec.label))
        .collect();
    let count = buttons.len();
    let close_w = if has_close { 30.0 } else { 0.0 };
    let gaps_count = count.saturating_sub(1) + usize::from(has_close);
    let gaps_w = gaps_count as f32 * ACTION_BUTTON_GAP;
    let min_msg_w = 80.0_f32.min((card_width - 34.0 - icon_w).max(40.0));
    let max_btns_w = (card_width - 34.0 - icon_w - close_w - gaps_w - 8.0 - min_msg_w)
        .max(40.0 * count as f32);
    let total_desired: f32 = desired.iter().sum();
    let scale = if total_desired > max_btns_w && total_desired > 0.0 {
        max_btns_w / total_desired
    } else {
        1.0
    };

    buttons
        .iter()
        .zip(desired)
        .map(|(spec, w)| {
            let width = if scale < 1.0 {
                (w * scale).floor().max(40.0)
            } else {
                w
            };
            let wrap_w = (width - ACTION_BUTTON_PAD_X * 2.0).max(16.0);
            let layout = text::layout(
                ctx,
                &spec.label,
                ACTION_BUTTON_STYLE,
                Overflow::Wrap(wrap_w),
            );
            // `.alert-connection-button { min-height: 2rem; padding: 0.55rem 0.9rem }`
            // (alert.css:75-77) and `align-self: stretch` (alert.css:84): one line box plus the
            // vertical padding, never below the 32px min-height. The DOM measures 32.59375px for
            // one 12.32px line, and Blink paints the button snapped down to 32 rows.
            let height = (layout.size.y + ACTION_BUTTON_PAD_Y * 2.0).max(ACTION_BUTTON_MIN_HEIGHT);
            LaidOutButton {
                width,
                height,
                layout,
            }
        })
        .collect()
}

fn clamped_alerts_x(screen: Rect, width: f32, rtl: bool) -> f32 {
    let center_x = screen.center().x + if rtl { -17.0 } else { 17.0 };
    let max_x = (screen.right() - width).max(screen.left());
    (center_x - width / 2.0).clamp(screen.left(), max_x)
}

/// アラートを描く。モーダルより先に呼ぶこと。
pub fn show(ctx: &egui::Context, state: &mut AppState, rt: &mut dyn Runtime, theme: &Theme) {
    let now = ctx.input(|i| i.time);
    if let Some(wait) = state.modals.tick_alerts(now) {
        ctx.request_repaint_after(Duration::from_secs_f64(wait.max(0.05)));
    }

    let popup_indices: Vec<usize> = state
        .modals
        .alerts
        .iter()
        .enumerate()
        .filter(|(_, a)| a.alert_type != AlertType::Inline)
        .map(|(i, _)| i)
        .collect();
    if popup_indices.is_empty() {
        return;
    }

    let rtl = rw_i18n::is_rtl();
    let pal = frame::palette(theme);
    let screen = ctx.content_rect();

    let width = popup_indices
        .iter()
        .map(|&idx| {
            let alert = &state.modals.alerts[idx];
            let msg = localized_message(alert);
            let link = localized_link_label(alert);
            let full_msg = match &link {
                Some(l) => format!("{msg} {l}"),
                None => msg,
            };
            let msg_w = alert_message_advance(ctx, &full_msg);
            let icon_w = icon_slot_width(alert);
            let btns = buttons_for(alert);
            let btn_widths: Vec<f32> = btns
                .iter()
                .map(|b| measure_button_width(ctx, &b.label))
                .collect();
            let trailing_w = buttons_total_width(&btn_widths, alert.close_button);
            let content_w = msg_w + icon_w + trailing_w + ALERT_MSG_PAD_RIGHT;
            // `.alerts-inner-container` is a shrink-to-fit flex item, so its content width is the
            // alert's max-content *border box* (content + 34), clamped to 200..548px
            // (alerts.css:3-4). `.alert { width: 100% }` then fills that content box and adds its
            // own 16px padding + 1px border again (alert.css:14-17), hence +34 twice.
            let inner_w = (content_w + ALERT_BOX_EXTRA_WIDTH)
                .clamp(ALERTS_INNER_MIN_WIDTH, ALERTS_INNER_MAX_WIDTH);
            inner_w + ALERT_BOX_EXTRA_WIDTH
        })
        .fold(
            ALERTS_INNER_MIN_WIDTH + ALERT_BOX_EXTRA_WIDTH,
            f32::max,
        )
        .min(screen.width());
    let pos = pos2(clamped_alerts_x(screen, width, rtl), ALERT_TOP_OFFSET);

    let mut close_index: Option<usize> = None;
    let mut triggered_button: Option<(usize, AlertButtonKind)> = None;
    let mut open_url: Option<String> = None;

    egui::Area::new(egui::Id::unique("alerts-bar"))
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            for &index in &popup_indices {
                let alert = &state.modals.alerts[index];
                let msg = localized_message(alert);
                let link_label = localized_link_label(alert);
                let buttons = buttons_for(alert);
                let icon_w = icon_slot_width(alert);
                let laid_out_buttons =
                    layout_buttons(ui.ctx(), &buttons, alert.close_button, width, icon_w);
                let full_msg = match &link_label {
                    Some(l) => format!("{msg} {l}"),
                    None => msg.clone(),
                };
                let msg_style = TextStyle::gui(ALERT_MSG_FONT_SIZE)
                    .bold()
                    .line_height(ALERT_MSG_LINE_HEIGHT);
                let msg_width =
                    alert_message_width(width, icon_w, alert.close_button, &laid_out_buttons);
                let msg_layout =
                    text::layout(ui.ctx(), &full_msg, msg_style, Overflow::Wrap(msg_width));
                let content_h = alert_content_height(alert, &msg_layout, &laid_out_buttons);
                // Blink paints the border box snapped down to the device pixel grid: the DOM's
                // 62.59375px warn card shows its 1px bottom border in row 114 (top 53), while the
                // "Importing…" card is exactly 56px and its border sits in row 108.
                let card_h =
                    (content_h + 2.0 * ALERT_PAD_Y + 2.0 * ALERT_BORDER_WIDTH).floor();
                let (rect, _) = ui.allocate_exact_size(
                    vec2(width, card_h + ALERT_MARGIN_BOTTOM),
                    Sense::hover(),
                );
                let card = Rect::from_min_size(rect.min, vec2(width, card_h));
                alert_card(
                    ui,
                    card,
                    content_h,
                    alert,
                    &msg_layout,
                    link_label.as_deref(),
                    &buttons,
                    &laid_out_buttons,
                    msg_width,
                    index,
                    rtl,
                    &pal,
                    &mut close_index,
                    &mut triggered_button,
                    &mut open_url,
                );
            }
        });

    if let Some(url) = open_url {
        rt.send(Command::Raw {
            method: "openURL".into(),
            args_json: serde_json::json!([url]).to_string(),
        });
    }
    if let Some((index, kind)) = triggered_button {
        match kind {
            AlertButtonKind::SaveNow => {
                state.modals.show_standard_alert("saving");
                rt.send(Command::SaveProject);
            }
            AlertButtonKind::Download => {
                rt.send(Command::SaveProject);
            }
            AlertButtonKind::Reconnect(ext_id) => {
                if !ext_id.is_empty() {
                    super::connection::open_for_extension(state, rt, &ext_id);
                }
                close_index = Some(index);
            }
            AlertButtonKind::Custom(cmd) => {
                if let Some(command) = cmd {
                    rt.send(command);
                }
            }
        }
    }
    if let Some(index) = close_index
        && index < state.modals.alerts.len()
    {
        state.modals.alerts.remove(index);
    }
}

/// Width available to the message block: the card minus both insets, the icon section, the
/// trailing buttons and `.alert-message { padding-right: .5rem }` (alert.css:53).
fn alert_message_width(
    width: f32,
    icon_w: f32,
    has_close: bool,
    buttons: &[LaidOutButton],
) -> f32 {
    let btn_widths: Vec<f32> = buttons.iter().map(|b| b.width).collect();
    let trailing_w = buttons_total_width(&btn_widths, has_close);
    (width - 2.0 * ALERT_SIDE_INSET - icon_w - trailing_w - ALERT_MSG_PAD_RIGHT).max(60.0)
}

/// CSS content-box height of one alert (`alert.css:11-16`): `.alert` is a flex row, so its content
/// box is as tall as the tallest child — the icon section, the message line box, the button row —
/// and never shorter than `min-height: 1.5rem`.
fn alert_content_height(
    alert: &Alert,
    msg: &text::TextLayout,
    buttons: &[LaidOutButton],
) -> f32 {
    let mut height = ALERT_MIN_CONTENT_HEIGHT.max(icon_slot_height(alert)).max(msg.size.y);
    // `.alert-close-button-container { width: 30px; height: 30px }` (alert.css:69-70) is a
    // flex item of `.alert-buttons`, so it lifts the alert's content box to 30px when it is the
    // tallest child.
    if alert.close_button {
        height = height.max(CLOSE_CONTAINER_SIZE);
    }
    for button in buttons {
        height = height.max(button.height);
    }
    height
}

#[allow(clippy::too_many_arguments)]
fn alert_card(
    ui: &mut egui::Ui,
    rect: Rect,
    content_h: f32,
    alert: &Alert,
    msg_layout: &text::TextLayout,
    link_label: Option<&str>,
    buttons: &[ButtonSpec],
    laid_out_buttons: &[LaidOutButton],
    msg_width: f32,
    index: usize,
    rtl: bool,
    pal: &Palette,
    close_index: &mut Option<usize>,
    triggered_button: &mut Option<(usize, AlertButtonKind)>,
    open_url: &mut Option<String>,
) {
    let (bg, border, shadow) = match alert.level {
        AlertLevel::Warn => (ALERT_WARN_BG, ALERT_WARN_BORDER, alert_warn_shadow()),
        AlertLevel::Success => (
            pal.extensions_light,    // scratch-gui components/alerts/alert.css:28
            pal.extensions_tertiary, // scratch-gui components/alerts/alert.css:29
            pal.extensions_light,    // scratch-gui components/alerts/alert.css:30
        ),
        AlertLevel::Info => (pal.ui_white, pal.ui_tertiary, pal.ui_tertiary),
    };
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(ALERT_RADIUS),
        Stroke::new(2.0, shadow), // scratch-gui components/alerts/alert.css:24,30 (box-shadow: 0 0 0 2px)
        StrokeKind::Outside,
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(ALERT_RADIUS), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(ALERT_RADIUS),
        Stroke::new(1.0, border), // scratch-gui components/alerts/alert.css:23,29 (border: 1px solid)
        StrokeKind::Inside,
    );

    // `.alert` content box origin: `padding-top: .875rem` below the 1px border (alert.css:12,17).
    let content_top = rect.top() + ALERT_PAD_Y + ALERT_BORDER_WIDTH;

    let icon_w = icon_slot_width(alert);
    if let Some(icon) = alert.icon {
        let icon_rect = if rtl {
            Rect::from_min_size(
                pos2(rect.right() - ALERT_SIDE_INSET - 24.0, content_top),
                vec2(24.0, 24.0),
            )
        } else {
            Rect::from_min_size(
                pos2(rect.left() + ALERT_SIDE_INSET, content_top),
                vec2(24.0, 24.0),
            )
        };
        match icon {
            AlertIcon::Spinner => {
                // `.icon-section { min-width: 1.25rem; padding-right: 1rem }` (alert.css:35-38)
                // puts the 26px content-box spinner at x+17, flush with the content top.
                let center = if rtl {
                    pos2(
                        rect.right() - ALERT_SIDE_INSET - SPINNER_OUTER_SIZE / 2.0,
                        content_top + SPINNER_OUTER_SIZE / 2.0,
                    )
                } else {
                    pos2(
                        rect.left() + ALERT_SIDE_INSET + SPINNER_OUTER_SIZE / 2.0,
                        content_top + SPINNER_OUTER_SIZE / 2.0,
                    )
                };
                // `.spinner.success { border-color: $extensions-transparent }` and
                // `.spinner.success::after { border-top-color: $extensions-primary }`
                // (scratch-gui components/spinner/spinner.css:63-71).
                super::paint_spinner(
                    ui.painter(),
                    center,
                    SPINNER_OUTER_SIZE,
                    pal.extensions_transparent,
                    pal.extensions_primary,
                );
            }
            AlertIcon::Success => {
                frame::image_fit(
                    ui,
                    icon_rect,
                    rw_theme::gui_asset!("lib/assets/icon--success.svg"),
                );
            }
            AlertIcon::Extension(ext) => {
                if let Some(asset) = extension_alert_icon(ext) {
                    frame::image_fit(ui, icon_rect, asset);
                }
            }
        }
    }

    let btn_widths: Vec<f32> = laid_out_buttons.iter().map(|b| b.width).collect();
    let trailing_w = buttons_total_width(&btn_widths, alert.close_button);
    let (msg_left, msg_right) = if rtl {
        (
            rect.left()
                + ALERT_SIDE_INSET
                + trailing_w
                + if trailing_w > 0.0 {
                    ALERT_MSG_PAD_RIGHT
                } else {
                    0.0
                },
            rect.right() - ALERT_SIDE_INSET - icon_w,
        )
    } else {
        (
            rect.left() + ALERT_SIDE_INSET + icon_w,
            rect.right()
                - ALERT_SIDE_INSET
                - trailing_w
                - if trailing_w > 0.0 {
                    ALERT_MSG_PAD_RIGHT
                } else {
                    0.0
                },
        )
    };
    let msg_color = if alert.level == AlertLevel::Info {
        pal.text_primary
    } else {
        ALERT_MSG_COLOR
    };
    // `.alert-message { display: flex; align-items: center; line-height: .875rem }`
    // (alert.css:46-55): the line box is centred in the content box.
    let msg_top = content_top + (content_h - msg_layout.size.y) / 2.0;
    // `.alert-message` is a flex item: it takes its max-content width and shrinks to the space
    // left by the icon section and the buttons when the card hits `max-width` (alert.css:46,53).
    // The flex basis is the hinted whole-pixel run width (`alert_message_advance`), not the
    // fractional canvas advance, so the trailing buttons start on the column the reference uses.
    let message_w = if msg_layout.lines.len() > 1 {
        msg_width
    } else {
        alert_message_advance(ui.ctx(), &msg_layout.lines[0].text)
    };
    let msg_x = if rtl { msg_right - message_w } else { msg_left };
    // `.alert { overflow: hidden; border-radius: $space }` (alert.css:6-11) puts the text inside a
    // clipped rounded box, which is exactly the case where Blink disables LCD (subpixel) text: the
    // reference's glyph coverage is a plain alpha blend (`#555` over `#FFF0DF` gives
    // `rgb(210,199,187)` at 26% coverage), so keep the grayscale painter here.
    msg_layout.paint(ui.painter(), pos2(msg_x, msg_top), msg_color);

    if let (Some(label), Some(url)) = (link_label, alert.link_url.as_deref()) {
        let link_w = text::measure(ui.ctx(), label, msg_layout.style).x;
        let link_rect = Rect::from_min_size(
            pos2(
                if rtl {
                    msg_x
                } else {
                    msg_x + (message_w - link_w).max(0.0)
                },
                msg_top + msg_layout.size.y - 14.0,
            ),
            vec2(link_w, 15.0),
        );
        ui.painter().line_segment(
            [
                pos2(link_rect.left(), link_rect.bottom() - 1.0),
                pos2(link_rect.right(), link_rect.bottom() - 1.0),
            ],
            Stroke::new(1.0, msg_color),
        );
        let link_resp = ui
            .interact(
                link_rect,
                ui.scope_id().with(("alert-link", index)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        if link_resp.clicked() {
            *open_url = Some(url.to_owned());
        }
    }

    // `.alert { justify-content: flex-start }` + `.alert-message { padding-right: 0.5rem }`
    // Buttons follow the message directly rather than being flush to the far edge.
    let actual_msg_w = message_w;
    let mut cursor = if rtl {
        (msg_right - actual_msg_w - ALERT_MSG_PAD_RIGHT).min(rect.right() - ALERT_PAD_X)
    } else {
        (msg_left + actual_msg_w + ALERT_MSG_PAD_RIGHT).max(rect.left() + ALERT_PAD_X)
    };

    for (btn_idx, (spec, laid_out)) in buttons.iter().zip(laid_out_buttons).enumerate() {
        let btn_w = laid_out.width;
        // `align-self: stretch` (alert.css:84) plus `min-height`/padding (alert.css:75-77); the
        // fractional 32.59375px box is painted snapped down to whole rows like Blink.
        let btn_h = laid_out.height.floor();
        let btn_rect = if rtl {
            let r = Rect::from_min_size(
                pos2(cursor - btn_w, content_top),
                vec2(btn_w, btn_h),
            );
            cursor -= btn_w + ACTION_BUTTON_GAP;
            r
        } else {
            let r = Rect::from_min_size(pos2(cursor, content_top), vec2(btn_w, btn_h));
            cursor += btn_w + ACTION_BUTTON_GAP;
            r
        };
        let resp = ui
            .interact(
                btn_rect,
                ui.scope_id().with(("alert-action", index, btn_idx)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        ui.painter().rect_filled(
            btn_rect,
            CornerRadius::same(ACTION_BUTTON_RADIUS),
            ALERT_WARN_BORDER,
        );
        // `justify-content: center; align-items: center` (alert.css:83-84) centre the label in the
        // stretched button box, whose real height is the unstretched 32.59375px, not the painted one.
        // The label sits inside the same clipped, rounded `.alert` box, so Blink rasterizes it with
        // grayscale coverage too (white over `#FF8C1A` gives a flat `rgb(255,181,108)` blend).
        let label_center = pos2(btn_rect.center().x, content_top + laid_out.height / 2.0);
        let label_min = label_center - laid_out.layout.size / 2.0;
        laid_out
            .layout
            .paint(ui.painter(), label_min, Color32::WHITE);
        if resp.clicked() {
            *triggered_button = Some((index, spec.kind.clone()));
        }
    }

    if alert.close_button {
        let container_left = if rtl {
            cursor - CLOSE_CONTAINER_SIZE
        } else {
            cursor
        };
        // `.alert-close-button-container { width: 30px; height: 30px; align-self: center }`
        // (alert.css:68-71). The 1.75rem CloseButton is a plain block child of that box, so it
        // sits at the container's top-left corner rather than its centre: the circle's centre is
        // 14px in from both container edges.
        let container = Rect::from_min_size(
            pos2(
                container_left,
                content_top + (content_h - CLOSE_CONTAINER_SIZE) / 2.0,
            ),
            vec2(CLOSE_CONTAINER_SIZE, CLOSE_CONTAINER_SIZE),
        );
        let resp = ui
            .interact(
                container,
                ui.scope_id().with(("alert-close", index)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        // `.close-button { background-color: $ui-black-transparent }` (close-button.css:12) plus
        // `.large { box-shadow: 0 0 0 2px $ui-black-transparent }` (close-button.css:40);
        // `.large.orange` overrides both with `hsla(29, 100%, 54%, 0.2)` (close-button.css:41-44).
        let color = match alert.level {
            AlertLevel::Warn => close_orange_bg(),
            AlertLevel::Success | AlertLevel::Info => pal.ui_black_transparent,
        };
        let center = pos2(
            container.left() + CLOSE_CIRCLE_RADIUS,
            container.top() + CLOSE_CIRCLE_RADIUS,
        );
        // The box-shadow spread uses the same colour as the fill, so the two form a single
        // (1.75rem + 2 * 2px) disc. Drawing the ring as a separate stroke leaves a lighter seam
        // where the fill's antialiased edge and the stroke's inner edge meet.
        let (radius, icon_scale) = if resp.hovered() {
            // `.close-button.large:hover { transform: scale(1.1); box-shadow: 0 0 0 4px }`
            // (close-button.css:26-29): the 4px ring and the circle both scale with the transform.
            (
                (CLOSE_CIRCLE_RADIUS + CLOSE_HOVER_RING_WIDTH) * CLOSE_HOVER_SCALE,
                CLOSE_HOVER_SCALE,
            )
        } else {
            (CLOSE_CIRCLE_RADIUS + CLOSE_RING_WIDTH, 1.0)
        };
        ui.painter().circle_filled(center, radius, color);
        // `icon--close.svg` is a `+` that `.close-icon` rotates 45deg into `×`, but
        // `.close-icon.orange` overrides `transform` with `scale(1.4)` (close-button.css:41-50),
        // and `icon--close-orange.svg` already draws an `×`, so the orange icon is drawn
        // unrotated at 0.75rem * 1.4 = 16.8px.
        let (icon_size, rotate) = match alert.level {
            AlertLevel::Warn => (CLOSE_ICON_SIZE * CLOSE_ICON_ORANGE_SCALE, false),
            AlertLevel::Success | AlertLevel::Info => (CLOSE_ICON_SIZE, true),
        };
        let icon_rect =
            Rect::from_center_size(center, vec2(icon_size * icon_scale, icon_size * icon_scale));
        let close_icon = match alert.level {
            AlertLevel::Warn => {
                rw_theme::gui_asset!("components/close-button/icon--close-orange.svg")
            }
            AlertLevel::Success | AlertLevel::Info => {
                rw_theme::gui_asset!("components/close-button/icon--close.svg")
            }
        };
        let image = egui::Image::new(close_icon);
        if rotate {
            image
                .rotate(std::f32::consts::FRAC_PI_4, vec2(0.5, 0.5))
                .paint_at(ui, icon_rect);
        } else {
            image.paint_at(ui, icon_rect);
        }
        if resp.clicked() {
            *close_index = Some(index);
        }
    }
}

fn extension_alert_icon(ext: &str) -> Option<egui::ImageSource<'static>> {
    match ext {
        "microbit" => Some(rw_theme::gui_asset!(
            "lib/libraries/extensions/microbit/microbit-small.svg"
        )),
        "ev3" => Some(rw_theme::gui_asset!(
            "lib/libraries/extensions/ev3/ev3-small.svg"
        )),
        "boost" => Some(rw_theme::gui_asset!(
            "lib/libraries/extensions/boost/boost-small.svg"
        )),
        "wedo2" => Some(rw_theme::gui_asset!(
            "lib/libraries/extensions/wedo2/wedo-small.svg"
        )),
        "gdxfor" => Some(rw_theme::gui_asset!(
            "lib/libraries/extensions/gdxfor/gdxfor-small.svg"
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alerts_position_clamps_within_narrow_viewport_ltr_and_rtl() {
        let narrow = Rect::from_min_size(pos2(0.0, 0.0), vec2(482.0, 412.0));
        for rtl in [false, true] {
            for width in [482.0, 460.0, 300.0] {
                let x = clamped_alerts_x(narrow, width, rtl);
                assert!(
                    x >= narrow.left() && x + width <= narrow.right() + 0.01,
                    "rtl={rtl} width={width} produced x={x} outside {narrow:?}"
                );
            }
        }

        // Canonical 1280x720 preserves the +/-17px visual offset.
        let wide = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        assert_eq!(clamped_alerts_x(wide, 400.0, false), 640.0 + 17.0 - 200.0);
        assert_eq!(clamped_alerts_x(wide, 400.0, true), 640.0 - 17.0 - 200.0);
    }

    #[test]
    fn action_buttons_size_dynamically_for_localized_labels_and_wrap_on_narrow_cards() {
        let ctx = egui::Context::default();
        Theme::default().install(&ctx);
        ctx.run_ui(Default::default(), |ui| {
            let en = vec![
                ButtonSpec {
                    label: "Try Again".into(),
                    kind: AlertButtonKind::SaveNow,
                },
                ButtonSpec {
                    label: "Download".into(),
                    kind: AlertButtonKind::Download,
                },
            ];
            let laid_en = layout_buttons(ui.ctx(), &en, true, 548.0, 36.0);
            assert_eq!(laid_en[0].width, ACTION_BUTTON_MIN_WIDTH);
            // One 12.32px line box plus `padding: 0.55rem 0.9rem` is at least the 2rem
            // min-height, so the flex-stretched button is ~32.6px (alert.css:75-77,84).
            assert!(
                laid_en[0].height >= ACTION_BUTTON_MIN_HEIGHT
                    && laid_en[0].height < ACTION_BUTTON_MIN_HEIGHT + 1.0,
                "unexpected button height {}",
                laid_en[0].height
            );
            assert_eq!(laid_en[0].height.floor(), ACTION_BUTTON_MIN_HEIGHT);
            assert_eq!(laid_en[1].width, ACTION_BUTTON_MIN_WIDTH);
            assert_eq!(laid_en[1].height, laid_en[0].height);

            let ru = vec![ButtonSpec {
                label: "Повторить попытку".into(),
                kind: AlertButtonKind::SaveNow,
            }];
            let laid_ru = layout_buttons(ui.ctx(), &ru, true, 548.0, 36.0);
            assert!(
                laid_ru[0].width > ACTION_BUTTON_MIN_WIDTH,
                "Russian label should expand past 104px, got {}",
                laid_ru[0].width
            );

            // Two long Russian buttons on a 482px card should fit within card width without overflowing.
            let ru_pair = vec![
                ButtonSpec {
                    label: "Повторить попытку".into(),
                    kind: AlertButtonKind::SaveNow,
                },
                ButtonSpec {
                    label: "Переподключиться".into(),
                    kind: AlertButtonKind::Download,
                },
            ];
            let laid_narrow = layout_buttons(ui.ctx(), &ru_pair, true, 482.0, 36.0);
            let widths: Vec<f32> = laid_narrow.iter().map(|b| b.width).collect();
            let trailing = buttons_total_width(&widths, true);
            assert!(
                34.0 + 36.0 + 8.0 + trailing + 60.0 <= 482.01,
                "buttons trailing width {trailing} overflows 482px card"
            );
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn close_button_container_sets_the_minimum_content_height() {
        let ctx = egui::Context::default();
        Theme::default().install(&ctx);
        ctx.run_ui(Default::default(), |ui| {
            let mut alert = Alert::warn("x");
            alert.close_button = true;
            let msg = text::layout(
                ui.ctx(),
                "x",
                TextStyle::gui(ALERT_MSG_FONT_SIZE),
                Overflow::Visible,
            );
            // `.alert-close-button-container { height: 30px }` (alert.css:69-70) is the tallest
            // child of a short close-only alert, so the content box is 30px, not `min-height`.
            assert_eq!(
                alert_content_height(&alert, &msg, &[]),
                CLOSE_CONTAINER_SIZE
            );
        })
        .drop_without_applying_deltas();
    }
}
