//! `components/connection-modal/` + `containers/connection-modal.jsx` parity.
//!
//! Hardware / BLE peripheral connection modal for `microbit`, `ev3`, `boost`,
//! `wedo2`, and `gdxfor` (Copyright Scratch Foundation and TurboWarp contributors, GPL-3.0).

use std::f32::consts::TAU;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Id, ImageSource, Rect, Sense, Stroke, Ui, Vec2,
    pos2, vec2,
};
use rw_bridge::Runtime;
use rw_core::{AppState, Command, ConnectionPhase, PeripheralInfo};
use rw_theme::{
    Theme,
    text::{self, Overflow, TextStyle},
};

use super::frame::{self, BORDER, HEADER_HEIGHT, Palette, SPACE};

// scratch-gui components/connection-modal/connection-modal.css:5 (.modal-content width: 480px)
const MODAL_WIDTH: f32 = 480.0;
// scratch-gui components/connection-modal/connection-modal.css:223 (.activityArea height: 165px)
const ACTIVITY_HEIGHT: f32 = 165.0;
// scratch-gui components/modal/modal.css:33 (margin: 100px auto)
const TOP_MARGIN_DEFAULT: f32 = 100.0;
// scratch-gui components/tw-settings-modal/settings-modal.css:18-21 (compact-screen margin-top: 50px)
const TOP_MARGIN_COMPACT: f32 = 50.0;
// scratch-gui components/connection-modal/connection-modal.css:45 (.peripheral-tile height: 55px)
const PERIPHERAL_TILE_HEIGHT: f32 = 55.0;
// scratch-gui components/connection-modal/connection-modal.css:81 (.peripheral-tile button border-radius: 0.25rem)
const PERIPHERAL_BTN_RADIUS: u8 = 4;
// scratch-gui components/connection-modal/connection-modal.css:304 (.connection-button border-radius: 0.5rem)
const CONNECTION_BTN_RADIUS: u8 = 8;
// scratch-gui components/connection-modal/connection-modal.css:82-83,307-308 (font-weight: 600; font-size: 0.85rem)
const BTN_FONT_SIZE: f32 = 13.6;
// scratch-gui components/connection-modal/connection-modal.css:107-109 (.signal-bar width: 4px; border-radius: 4px; background: #DBDBDB)
const SIGNAL_BAR_RADIUS: u8 = 4;
const SIGNAL_BAR_INACTIVE: Color32 = Color32::from_rgb(0xDB, 0xDB, 0xDB);

#[derive(Clone)]
pub struct HardwareExtensionInfo {
    #[allow(dead_code)]
    pub extension_id: &'static str,
    pub name: &'static str,
    pub use_auto_scan: bool,
    pub connecting_msg_key: &'static str,
    pub connecting_msg_default: &'static str,
    pub help_link: &'static str,
    pub illustration: ImageSource<'static>,
    pub small_icon: ImageSource<'static>,
    pub tip_icon: Option<ImageSource<'static>>,
}

pub fn hardware_extension_info(ext_id: &str) -> Option<HardwareExtensionInfo> {
    match ext_id {
        "microbit" => Some(HardwareExtensionInfo {
            extension_id: "microbit",
            name: "micro:bit",
            use_auto_scan: false,
            connecting_msg_key: "gui.extension.microbit.connectingMessage",
            connecting_msg_default: "Connecting",
            help_link: "https://scratch.mit.edu/microbit",
            illustration: rw_theme::gui_asset!(
                "lib/libraries/extensions/microbit/microbit-illustration.svg"
            ),
            small_icon: rw_theme::gui_asset!(
                "lib/libraries/extensions/microbit/microbit-small.svg"
            ),
            tip_icon: None,
        }),
        "ev3" => Some(HardwareExtensionInfo {
            extension_id: "ev3",
            name: "LEGO MINDSTORMS EV3",
            use_auto_scan: false,
            connecting_msg_key: "gui.extension.ev3.connectingMessage",
            connecting_msg_default: "Connecting. Make sure the pin on your EV3 is set to 1234.",
            help_link: "https://scratch.mit.edu/ev3",
            illustration: rw_theme::gui_asset!(
                "lib/libraries/extensions/ev3/ev3-hub-illustration.svg"
            ),
            small_icon: rw_theme::gui_asset!("lib/libraries/extensions/ev3/ev3-small.svg"),
            tip_icon: None,
        }),
        "boost" => Some(HardwareExtensionInfo {
            extension_id: "boost",
            name: "LEGO BOOST",
            use_auto_scan: true,
            connecting_msg_key: "gui.extension.boost.connectingMessage",
            connecting_msg_default: "Connecting",
            help_link: "https://scratch.mit.edu/boost",
            illustration: rw_theme::gui_asset!(
                "lib/libraries/extensions/boost/boost-illustration.svg"
            ),
            small_icon: rw_theme::gui_asset!("lib/libraries/extensions/boost/boost-small.svg"),
            tip_icon: Some(rw_theme::gui_asset!(
                "lib/libraries/extensions/boost/boost-button-illustration.svg"
            )),
        }),
        "wedo2" => Some(HardwareExtensionInfo {
            extension_id: "wedo2",
            name: "LEGO Education WeDo 2.0",
            use_auto_scan: true,
            connecting_msg_key: "gui.extension.wedo2.connectingMessage",
            connecting_msg_default: "Connecting",
            help_link: "https://scratch.mit.edu/wedo",
            illustration: rw_theme::gui_asset!(
                "lib/libraries/extensions/wedo2/wedo-illustration.svg"
            ),
            small_icon: rw_theme::gui_asset!("lib/libraries/extensions/wedo2/wedo-small.svg"),
            tip_icon: Some(rw_theme::gui_asset!(
                "lib/libraries/extensions/wedo2/wedo-button-illustration.svg"
            )),
        }),
        "gdxfor" => Some(HardwareExtensionInfo {
            extension_id: "gdxfor",
            name: "Go Direct Force & Acceleration",
            use_auto_scan: false,
            connecting_msg_key: "gui.extension.gdxfor.connectingMessage",
            connecting_msg_default: "Connecting",
            help_link: "https://scratch.mit.edu/vernier",
            illustration: rw_theme::gui_asset!(
                "lib/libraries/extensions/gdxfor/gdxfor-illustration.svg"
            ),
            small_icon: rw_theme::gui_asset!("lib/libraries/extensions/gdxfor/gdxfor-small.svg"),
            tip_icon: None,
        }),
        _ => None,
    }
}

pub fn is_hardware_extension(ext_id: &str) -> bool {
    hardware_extension_info(ext_id).is_some()
}

/// Open the ConnectionModal for a hardware extension and start scanning if manual-scan.
pub fn open_for_extension(state: &mut AppState, rt: &mut dyn Runtime, extension_id: &str) {
    let Some(info) = hardware_extension_info(extension_id) else {
        return;
    };
    let already_connected = state.connected_peripherals.contains(extension_id);
    state
        .modals
        .open_connection(extension_id, already_connected, info.use_auto_scan);
    if !already_connected && !info.use_auto_scan {
        send_peripheral_scan(rt, extension_id);
    }
}

fn send_peripheral_scan(rt: &mut dyn Runtime, ext_id: &str) {
    rt.send(Command::Raw {
        method: "peripheral.scan".into(),
        args_json: serde_json::json!([ext_id]).to_string(),
    });
}

fn send_peripheral_connect(rt: &mut dyn Runtime, ext_id: &str, peripheral_id: &str) {
    rt.send(Command::Raw {
        method: "peripheral.connect".into(),
        args_json: serde_json::json!([ext_id, peripheral_id]).to_string(),
    });
}

fn send_peripheral_disconnect(rt: &mut dyn Runtime, ext_id: &str) {
    rt.send(Command::Raw {
        method: "peripheral.disconnect".into(),
        args_json: serde_json::json!([ext_id]).to_string(),
    });
}

fn open_url(rt: &mut dyn Runtime, url: &str) {
    rt.send(Command::Raw {
        method: "openURL".into(),
        args_json: serde_json::json!([url]).to_string(),
    });
}

/// Number of lit signal bars (0..=4) for a BLE RSSI value (`peripheral-tile.jsx:44-63`).
pub(crate) fn rssi_bars(rssi: i32) -> usize {
    [-80, -60, -40, -20].iter().filter(|&&t| rssi > t).count()
}

enum ModalAction {
    Cancel,
    Help,
    Refresh,
    StartAutoScan,
    Connect(String),
    Disconnect,
    RetryScan,
}

pub fn show(ctx: &egui::Context, state: &mut AppState, rt: &mut dyn Runtime, theme: &Theme) {
    let ext_id = state.modals.connection.extension_id.clone();
    let Some(info) = hardware_extension_info(&ext_id) else {
        state.modals.close();
        return;
    };

    // Auto-scan mode: connect immediately to the first discovered peripheral.
    if state.modals.connection.phase == ConnectionPhase::AutoPressButton
        && let Some(peripheral_id) = state.modals.connection.pending_auto_connect_id.take()
    {
        state.modals.connection.phase = ConnectionPhase::Connecting;
        state.modals.connection.scanning = false;
        send_peripheral_connect(rt, &ext_id, &peripheral_id);
    }

    let pal = frame::palette(theme);
    let rtl = rw_i18n::is_rtl();
    let screen = ctx.content_rect();
    let width = (MODAL_WIDTH + BORDER * 2.0).min((screen.width() - BORDER * 2.0).max(260.0));
    let top = if screen.height() <= 600.0 {
        TOP_MARGIN_COMPACT
    } else {
        TOP_MARGIN_DEFAULT
    };

    let phase = state.modals.connection.phase;
    let scanning = state.modals.connection.scanning;
    let peripherals = state.modals.connection.peripherals.clone();

    let mut action: Option<ModalAction> = None;

    let response = egui::Modal::new(Id::unique("connection-modal"))
        .area(
            egui::Modal::default_area(Id::unique("connection-modal"))
                .anchor(Align2::CENTER_TOP, vec2(0.0, top)),
        )
        .frame(
            egui::Frame::NONE
                .fill(pal.modal_background)
                .stroke(Stroke::new(BORDER, pal.ui_white_transparent))
                .corner_radius(CornerRadius::same(SPACE as u8)),
        )
        .backdrop_color(pal.overlay)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(width);

            // Header (`connection-modal.css: .header { background-color: $pen-tertiary; }`)
            let header = ui
                .allocate_exact_size(vec2(ui.available_width(), HEADER_HEIGHT), Sense::hover())
                .0;
            ui.painter().rect_filled(
                header,
                CornerRadius {
                    nw: 4,
                    ne: 4,
                    sw: 0,
                    se: 0,
                },
                theme.pen_tertiary,
            );

            // Help button on leading side (`modal.jsx: onHelp`)
            let help_rect = if rtl {
                Rect::from_min_size(
                    pos2(header.right() - 12.0 - 76.0, header.center().y - 12.0),
                    vec2(76.0, 24.0),
                )
            } else {
                Rect::from_min_size(
                    pos2(header.left() + 12.0, header.center().y - 12.0),
                    vec2(76.0, 24.0),
                )
            };
            let help_resp = ui
                .interact(help_rect, ui.scope_id().with("conn-help"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if rtl {
                frame::image_fit(
                    ui,
                    Rect::from_center_size(
                        pos2(help_rect.right() - 12.0, help_rect.center().y),
                        vec2(24.0, 24.0),
                    ),
                    rw_theme::gui_asset!("lib/assets/icon--help.svg"),
                );
                text::paint_aligned(
                    ui.painter(),
                    pos2(help_rect.right() - 26.0, help_rect.center().y),
                    Align2::RIGHT_CENTER,
                    rw_i18n::t("gui.modal.help", "Help"),
                    TextStyle::gui(12.0),
                    Color32::WHITE,
                );
            } else {
                frame::image_fit(
                    ui,
                    Rect::from_center_size(
                        pos2(help_rect.left() + 12.0, help_rect.center().y),
                        vec2(24.0, 24.0),
                    ),
                    rw_theme::gui_asset!("lib/assets/icon--help.svg"),
                );
                text::paint_aligned(
                    ui.painter(),
                    pos2(help_rect.left() + 26.0, help_rect.center().y),
                    Align2::LEFT_CENTER,
                    rw_i18n::t("gui.modal.help", "Help"),
                    TextStyle::gui(12.0),
                    Color32::WHITE,
                );
            }
            if help_resp.clicked() {
                action = Some(ModalAction::Help);
            }

            // Centered small icon + extension name
            let title_style = TextStyle::gui(16.0).bold();
            let title_w = text::measure(ui.ctx(), info.name, title_style).x;
            let icon_size = 20.0;
            let gap = 8.0;
            let total_w = icon_size + gap + title_w;
            let start_x = header.center().x - total_w * 0.5;
            if rtl {
                let icon_rect = Rect::from_center_size(
                    pos2(start_x + total_w - icon_size * 0.5, header.center().y),
                    vec2(icon_size, icon_size),
                );
                frame::image_fit(ui, icon_rect, info.small_icon.clone());
                text::paint_aligned(
                    ui.painter(),
                    pos2(icon_rect.left() - gap, header.center().y),
                    Align2::RIGHT_CENTER,
                    info.name,
                    title_style,
                    Color32::WHITE,
                );
            } else {
                let icon_rect = Rect::from_center_size(
                    pos2(start_x + icon_size * 0.5, header.center().y),
                    vec2(icon_size, icon_size),
                );
                frame::image_fit(ui, icon_rect, info.small_icon.clone());
                text::paint_aligned(
                    ui.painter(),
                    pos2(icon_rect.right() + gap, header.center().y),
                    Align2::LEFT_CENTER,
                    info.name,
                    title_style,
                    Color32::WHITE,
                );
            }

            if frame::close_button(ui, &pal, header, "conn-close") {
                action = Some(ModalAction::Cancel);
            }

            // Activity Area (`height: 165px; background-color: $looks-light-transparent; padding: 8px;`)
            let (activity_rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), ACTIVITY_HEIGHT), Sense::hover());
            ui.painter()
                .rect_filled(activity_rect, 0, pal.looks_light_transparent);
            let inner_activity = activity_rect.shrink(8.0);
            paint_activity_area(
                ui,
                inner_activity,
                &info,
                phase,
                scanning,
                &peripherals,
                theme,
                &pal,
                rtl,
                &mut action,
            );

            // Bottom Area (`padding: 16px 12px 12px 12px`, centered stack with 16px gaps)
            paint_bottom_area(
                ui,
                &info,
                phase,
                scanning,
                &peripherals,
                theme,
                &pal,
                rtl,
                &mut action,
            );
        });

    if response.should_close() && action.is_none() {
        action = Some(ModalAction::Cancel);
    }

    if let Some(act) = action {
        match act {
            ModalAction::Cancel => {
                if !state.connected_peripherals.contains(&ext_id) {
                    send_peripheral_disconnect(rt, &ext_id);
                }
                state.modals.close();
            }
            ModalAction::Help => {
                open_url(rt, info.help_link);
            }
            ModalAction::Refresh => {
                state.modals.connection.peripherals.clear();
                state.modals.connection.pending_auto_connect_id = None;
                if info.use_auto_scan {
                    state.modals.connection.phase = ConnectionPhase::AutoPreScan;
                    state.modals.connection.scanning = false;
                    send_peripheral_disconnect(rt, &ext_id);
                } else {
                    state.modals.connection.phase = ConnectionPhase::Scanning;
                    state.modals.connection.scanning = true;
                    send_peripheral_scan(rt, &ext_id);
                }
            }
            ModalAction::StartAutoScan => {
                state.modals.connection.peripherals.clear();
                state.modals.connection.pending_auto_connect_id = None;
                state.modals.connection.phase = ConnectionPhase::AutoPressButton;
                state.modals.connection.scanning = true;
                send_peripheral_scan(rt, &ext_id);
            }
            ModalAction::Connect(peripheral_id) => {
                state.modals.connection.phase = ConnectionPhase::Connecting;
                state.modals.connection.scanning = false;
                send_peripheral_connect(rt, &ext_id, &peripheral_id);
            }
            ModalAction::Disconnect => {
                send_peripheral_disconnect(rt, &ext_id);
                state.connected_peripherals.remove(&ext_id);
                state.modals.close();
            }
            ModalAction::RetryScan => {
                state.modals.connection.peripherals.clear();
                state.modals.connection.pending_auto_connect_id = None;
                state.modals.connection.last_error = None;
                if info.use_auto_scan {
                    state.modals.connection.phase = ConnectionPhase::AutoPreScan;
                    state.modals.connection.scanning = false;
                } else {
                    state.modals.connection.phase = ConnectionPhase::Scanning;
                    state.modals.connection.scanning = true;
                    send_peripheral_scan(rt, &ext_id);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_activity_area(
    ui: &mut Ui,
    rect: Rect,
    info: &HardwareExtensionInfo,
    phase: ConnectionPhase,
    scanning: bool,
    peripherals: &[PeripheralInfo],
    theme: &Theme,
    pal: &Palette,
    rtl: bool,
    action: &mut Option<ModalAction>,
) {
    let time = ui.input(|i| i.time);
    match phase {
        ConnectionPhase::Scanning => {
            if scanning {
                if peripherals.is_empty() {
                    let msg = rw_i18n::t(
                        "gui.connection.scanning.lookingforperipherals",
                        "Looking for devices",
                    );
                    let style = TextStyle::gui(14.0);
                    let text_w = text::measure(ui.ctx(), &msg, style).x;
                    let total_w = 40.0 + 8.0 + text_w;
                    let start_x = rect.center().x - total_w * 0.5;
                    let (radar_rect, text_x, align) = if rtl {
                        (
                            Rect::from_center_size(
                                pos2(start_x + total_w - 20.0, rect.center().y),
                                vec2(40.0, 40.0),
                            ),
                            start_x + total_w - 48.0,
                            Align2::RIGHT_CENTER,
                        )
                    } else {
                        (
                            Rect::from_center_size(
                                pos2(start_x + 20.0, rect.center().y),
                                vec2(40.0, 40.0),
                            ),
                            start_x + 48.0,
                            Align2::LEFT_CENTER,
                        )
                    };
                    paint_radar(ui, radar_rect, true, time);
                    text::paint_aligned(
                        ui.painter(),
                        pos2(text_x, rect.center().y),
                        align,
                        &msg,
                        style,
                        pal.text_primary,
                    );
                } else {
                    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("conn-peripheral-list")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing = vec2(0.0, 8.0);
                                let w = rect.width();
                                for (idx, p) in peripherals.iter().enumerate() {
                                    paint_peripheral_tile(
                                        ui, w, idx, p, info, theme, pal, rtl, action,
                                    );
                                }
                            });
                    });
                }
            } else {
                paint_no_devices_found(
                    ui,
                    rect,
                    &rw_i18n::t(
                        "gui.connection.scanning.noPeripheralsFound",
                        "No devices found",
                    ),
                    pal,
                    rtl,
                );
            }
        }
        ConnectionPhase::AutoPreScan => {
            let radar = Rect::from_center_size(rect.center(), vec2(120.0, 120.0));
            paint_radar(ui, radar, false, time);
            paint_bluetooth_badge(
                ui,
                rect.center(),
                theme.looks_secondary,
                theme.looks_transparent,
                2.0,
                0.0,
            );
        }
        ConnectionPhase::AutoPressButton => {
            let radar = Rect::from_center_size(rect.center(), vec2(120.0, 120.0));
            paint_radar(ui, radar, true, time);
            if let Some(tip) = &info.tip_icon {
                let tip_rect = Rect::from_center_size(rect.center(), vec2(88.0, 88.0));
                paint_contained(ui, tip_rect, tip.clone());
            }
        }
        ConnectionPhase::AutoNotFound => {
            paint_no_devices_found(
                ui,
                rect,
                &rw_i18n::t(
                    "gui.connection.auto-scanning.noPeripheralsFound",
                    "No devices found",
                ),
                pal,
                rtl,
            );
        }
        ConnectionPhase::Connecting => {
            let ill_rect = Rect::from_center_size(rect.center(), vec2(120.0, 120.0));
            paint_contained(ui, ill_rect, info.illustration.clone());
            let wiggle_t = ((time * 2.0) % 1.0) as f32;
            let angle = (wiggle_t * TAU).sin() * 4.0_f32.to_radians();
            let badge_center = pos2(ill_rect.left() + 8.0, ill_rect.top() + 8.0);
            paint_bluetooth_badge(
                ui,
                badge_center,
                theme.looks_secondary,
                theme.looks_transparent,
                4.0,
                angle,
            );
            ui.ctx().request_repaint();
        }
        ConnectionPhase::Connected => {
            let ill_rect = Rect::from_center_size(rect.center(), vec2(120.0, 120.0));
            paint_contained(ui, ill_rect, info.illustration.clone());
            let badge_center = pos2(ill_rect.left() + 8.0, ill_rect.top() + 8.0);
            paint_bluetooth_badge(
                ui,
                badge_center,
                theme.pen_primary,
                theme.pen_transparent,
                4.0,
                0.0,
            );
        }
        ConnectionPhase::Error => {
            let ill_rect = Rect::from_center_size(rect.center(), vec2(120.0, 120.0));
            paint_contained(ui, ill_rect, info.illustration.clone());
        }
        ConnectionPhase::Unavailable => {
            let steps = [
                (
                    "1",
                    rw_theme::gui_asset!("components/connection-modal/icons/scratchlink.svg"),
                    rw_i18n::t(
                        "gui.connection.unavailable.installscratchlink",
                        "Make sure you have Scratch Link installed and running",
                    ),
                ),
                (
                    "2",
                    rw_theme::gui_asset!("components/connection-modal/icons/bluetooth.svg"),
                    rw_i18n::t(
                        "gui.connection.unavailable.enablebluetooth",
                        "Check that Bluetooth is enabled",
                    ),
                ),
            ];
            let row_h = rect.height() * 0.5;
            let margin_x = 40.0;
            for (idx, (num, icon, text_str)) in steps.into_iter().enumerate() {
                let row_cy = rect.top() + row_h * (idx as f32 + 0.5);
                if rtl {
                    let num_center = pos2(rect.right() - margin_x - 16.0, row_cy);
                    ui.painter()
                        .circle_filled(num_center, 16.0, theme.pen_tertiary);
                    text::paint_aligned(
                        ui.painter(),
                        num_center,
                        Align2::CENTER_CENTER,
                        num,
                        TextStyle::gui(14.0).bold(),
                        Color32::WHITE,
                    );
                    let icon_rect = Rect::from_center_size(
                        pos2(num_center.x - 16.0 - 8.0 - 20.0, row_cy),
                        vec2(40.0, 40.0),
                    );
                    paint_contained(ui, icon_rect, icon);
                    let text_right = icon_rect.left() - 8.0;
                    let wrap_w = (text_right - rect.left()).max(60.0);
                    let layout = text::layout(
                        ui.ctx(),
                        &text_str,
                        TextStyle::gui(14.0),
                        Overflow::Wrap(wrap_w),
                    );
                    layout.paint(
                        ui.painter(),
                        pos2(text_right - layout.size.x, row_cy - layout.size.y * 0.5),
                        pal.text_primary,
                    );
                } else {
                    let num_center = pos2(rect.left() + margin_x + 16.0, row_cy);
                    ui.painter()
                        .circle_filled(num_center, 16.0, theme.pen_tertiary);
                    text::paint_aligned(
                        ui.painter(),
                        num_center,
                        Align2::CENTER_CENTER,
                        num,
                        TextStyle::gui(14.0).bold(),
                        Color32::WHITE,
                    );
                    let icon_rect = Rect::from_center_size(
                        pos2(num_center.x + 16.0 + 8.0 + 20.0, row_cy),
                        vec2(40.0, 40.0),
                    );
                    paint_contained(ui, icon_rect, icon);
                    let text_left = icon_rect.right() + 8.0;
                    let wrap_w = (rect.right() - text_left).max(60.0);
                    let layout = text::layout(
                        ui.ctx(),
                        &text_str,
                        TextStyle::gui(14.0),
                        Overflow::Wrap(wrap_w),
                    );
                    layout.paint(
                        ui.painter(),
                        pos2(text_left, row_cy - layout.size.y * 0.5),
                        pal.text_primary,
                    );
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_peripheral_tile(
    ui: &mut Ui,
    width: f32,
    idx: usize,
    peripheral: &PeripheralInfo,
    info: &HardwareExtensionInfo,
    theme: &Theme,
    pal: &Palette,
    rtl: bool,
    action: &mut Option<ModalAction>,
) {
    let (tile, _) = ui.allocate_exact_size(vec2(width, PERIPHERAL_TILE_HEIGHT), Sense::hover());
    ui.painter().rect_filled(
        tile,
        CornerRadius::same(PERIPHERAL_BTN_RADIUS),
        pal.ui_white,
    );

    let connect_label = rw_i18n::t("gui.connection.connect", "Connect");
    // scratch-gui components/connection-modal/connection-modal.css:82-83 (font-weight: 600; font-size: 0.85rem)
    let btn_style = TextStyle::gui(BTN_FONT_SIZE).weight(text::Weight::SemiBold);
    let btn_w = (text::measure(ui.ctx(), &connect_label, btn_style).x + 24.0).max(72.0);
    let btn_h = 34.0;

    let device_label = rw_i18n::t("gui.connection.peripheral-name-label", "Device name");
    let lit_bars = rssi_bars(peripheral.rssi);

    if rtl {
        let btn_rect = Rect::from_min_size(
            pos2(tile.left() + 10.0, tile.center().y - btn_h * 0.5),
            vec2(btn_w, btn_h),
        );
        paint_action_button(
            ui,
            btn_rect,
            ("conn-connect", idx),
            &connect_label,
            pal.looks_secondary,
            PERIPHERAL_BTN_RADIUS,
            true,
            || {
                *action = Some(ModalAction::Connect(peripheral.peripheral_id.clone()));
            },
        );
        let meter_rect = Rect::from_min_size(
            pos2(btn_rect.right() + 16.0, tile.center().y - 8.0),
            vec2(22.0, 16.0),
        );
        paint_rssi_meter(ui, meter_rect, lit_bars, theme.pen_primary);

        let icon_rect = Rect::from_center_size(
            pos2(tile.right() - 10.0 - 16.0, tile.center().y),
            vec2(32.0, 32.0),
        );
        paint_contained(ui, icon_rect, info.small_icon.clone());
        let text_right = icon_rect.left() - 8.0;
        let max_w = (text_right - meter_rect.right() - 8.0).max(40.0);
        text::paint_aligned(
            ui.painter(),
            pos2(text_right, tile.center().y - 9.0),
            Align2::RIGHT_CENTER,
            &device_label,
            TextStyle::gui(10.0).bold(),
            pal.text_primary,
        );
        let name_layout = text::layout(
            ui.ctx(),
            &peripheral.name,
            TextStyle::gui(14.0),
            Overflow::Ellipsis(max_w),
        );
        name_layout.paint(
            ui.painter(),
            pos2(text_right - name_layout.size.x, tile.center().y + 1.0),
            pal.text_primary,
        );
    } else {
        let icon_rect = Rect::from_center_size(
            pos2(tile.left() + 10.0 + 16.0, tile.center().y),
            vec2(32.0, 32.0),
        );
        paint_contained(ui, icon_rect, info.small_icon.clone());

        let btn_rect = Rect::from_min_size(
            pos2(tile.right() - 10.0 - btn_w, tile.center().y - btn_h * 0.5),
            vec2(btn_w, btn_h),
        );
        paint_action_button(
            ui,
            btn_rect,
            ("conn-connect", idx),
            &connect_label,
            pal.looks_secondary,
            PERIPHERAL_BTN_RADIUS,
            true,
            || {
                *action = Some(ModalAction::Connect(peripheral.peripheral_id.clone()));
            },
        );
        let meter_rect = Rect::from_min_size(
            pos2(btn_rect.left() - 16.0 - 22.0, tile.center().y - 8.0),
            vec2(22.0, 16.0),
        );
        paint_rssi_meter(ui, meter_rect, lit_bars, theme.pen_primary);

        let text_left = icon_rect.right() + 8.0;
        let max_w = (meter_rect.left() - text_left - 8.0).max(40.0);
        text::paint_aligned(
            ui.painter(),
            pos2(text_left, tile.center().y - 9.0),
            Align2::LEFT_CENTER,
            &device_label,
            TextStyle::gui(10.0).bold(),
            pal.text_primary,
        );
        let name_layout = text::layout(
            ui.ctx(),
            &peripheral.name,
            TextStyle::gui(14.0),
            Overflow::Ellipsis(max_w),
        );
        name_layout.paint(
            ui.painter(),
            pos2(text_left, tile.center().y + 1.0),
            pal.text_primary,
        );
    }
}

fn paint_rssi_meter(ui: &Ui, rect: Rect, lit_bars: usize, active_color: Color32) {
    // scratch-gui components/connection-modal/connection-modal.css:106-119 (.signal-bar)
    let heights = [0.25_f32, 0.50, 0.75, 1.0];
    for (i, frac) in heights.into_iter().enumerate() {
        let bar_h = rect.height() * frac;
        let x = rect.left() + i as f32 * 6.0;
        let bar = Rect::from_min_size(pos2(x, rect.bottom() - bar_h), vec2(4.0, bar_h));
        let color = if i < lit_bars {
            active_color
        } else {
            SIGNAL_BAR_INACTIVE
        };
        ui.painter()
            .rect_filled(bar, CornerRadius::same(SIGNAL_BAR_RADIUS), color);
    }
}

fn paint_no_devices_found(ui: &Ui, rect: Rect, message: &str, pal: &Palette, rtl: bool) {
    let style = TextStyle::gui(14.0);
    let text_w = text::measure(ui.ctx(), message, style).x;
    let total_w = 40.0 + 8.0 + text_w;
    let start_x = rect.center().x - total_w * 0.5;
    let (icon_rect, text_x, align) = if rtl {
        (
            Rect::from_center_size(
                pos2(start_x + total_w - 20.0, rect.center().y),
                vec2(40.0, 40.0),
            ),
            start_x + total_w - 48.0,
            Align2::RIGHT_CENTER,
        )
    } else {
        (
            Rect::from_center_size(pos2(start_x + 20.0, rect.center().y), vec2(40.0, 40.0)),
            start_x + 48.0,
            Align2::LEFT_CENTER,
        )
    };
    paint_contained(
        ui,
        icon_rect,
        rw_theme::gui_asset!("components/connection-modal/icons/warning.svg"),
    );
    text::paint_aligned(
        ui.painter(),
        pos2(text_x, rect.center().y),
        align,
        message,
        style,
        pal.text_primary,
    );
}

fn paint_radar(ui: &Ui, rect: Rect, spin: bool, time: f64) {
    let source = rw_theme::gui_asset!("components/connection-modal/icons/searching.png");
    let mut img = egui::Image::new(source);
    if spin {
        let angle = ((time as f32) / 4.0 * TAU) % TAU;
        img = img.rotate(angle, Vec2::splat(0.5));
        ui.ctx().request_repaint();
    }
    img.paint_at(ui, rect);
}

fn paint_bluetooth_badge(
    ui: &Ui,
    center: egui::Pos2,
    fill: Color32,
    halo: Color32,
    halo_width: f32,
    angle: f32,
) {
    let radius = 16.0;
    ui.painter()
        .circle_filled(center, radius + halo_width, halo);
    ui.painter().circle_filled(center, radius, fill);
    let icon_rect = Rect::from_center_size(center, vec2(18.0, 18.0));
    let mut img = egui::Image::new(rw_theme::gui_asset!(
        "components/connection-modal/icons/bluetooth-white.svg"
    ));
    if angle.abs() > 1e-4 {
        img = img.rotate(angle, Vec2::splat(0.5));
    }
    img.paint_at(ui, icon_rect);
}

fn paint_contained(ui: &Ui, rect: Rect, source: ImageSource<'static>) {
    let image = egui::Image::new(source);
    match image.load_for_size(ui.ctx(), rect.size()) {
        Ok(egui::load::TexturePoll::Ready { texture }) => {
            if texture.size.x <= 0.0 || texture.size.y <= 0.0 {
                return;
            }
            let scale = (rect.width() / texture.size.x)
                .min(rect.height() / texture.size.y)
                .min(1.0);
            let dst = Rect::from_center_size(rect.center(), texture.size * scale);
            ui.painter().image(
                texture.id,
                dst,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        Ok(egui::load::TexturePoll::Pending { .. }) => {
            ui.ctx().request_repaint();
        }
        Err(_) => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_bottom_area(
    ui: &mut Ui,
    info: &HardwareExtensionInfo,
    phase: ConnectionPhase,
    scanning: bool,
    peripherals: &[PeripheralInfo],
    theme: &Theme,
    pal: &Palette,
    rtl: bool,
    action: &mut Option<ModalAction>,
) {
    let width = ui.available_width();
    let pad_x = 12.0;
    let content_w = (width - pad_x * 2.0).max(80.0);

    let instruction: Option<String> = match phase {
        ConnectionPhase::Scanning => (scanning || !peripherals.is_empty()).then(|| {
            rw_i18n::t(
                "gui.connection.scanning.instructions",
                "Select your device in the list above.",
            )
        }),
        ConnectionPhase::AutoPreScan => Some(rw_i18n::t(
            "gui.connection.auto-scanning.prescan",
            "Have your device nearby, then begin searching.",
        )),
        ConnectionPhase::AutoPressButton => Some(rw_i18n::t(
            "gui.connection.auto-scanning.pressbutton",
            "Press the button on your device.",
        )),
        ConnectionPhase::AutoNotFound => None,
        ConnectionPhase::Connecting => Some(rw_i18n::t(
            info.connecting_msg_key,
            info.connecting_msg_default,
        )),
        ConnectionPhase::Connected => Some(rw_i18n::t("gui.connection.connected", "Connected")),
        ConnectionPhase::Error => Some(rw_i18n::t(
            "gui.connection.error.errorMessage",
            "Oops, looks like something went wrong.",
        )),
        ConnectionPhase::Unavailable => None,
    };

    let inst_layout = instruction.as_deref().map(|msg| {
        text::layout(
            ui.ctx(),
            msg,
            TextStyle::gui(14.0),
            Overflow::Wrap(content_w),
        )
    });
    let inst_h = inst_layout.as_ref().map_or(0.0, |l| l.size.y + 16.0);
    let dots_h = 16.0;
    let buttons_h = 40.0;
    let total_h = 16.0 + inst_h + dots_h + 16.0 + buttons_h + 12.0;

    let (area, _) = ui.allocate_exact_size(vec2(width, total_h), Sense::hover());
    ui.painter().rect_filled(
        area,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 4,
            se: 4,
        },
        pal.modal_background,
    );

    let mut y = area.top() + 16.0;
    if let Some(layout) = inst_layout {
        let mut line_y = y;
        let style = TextStyle::gui(14.0);
        for line in &layout.lines {
            text::paint_baseline(
                ui.painter(),
                pos2(area.center().x - line.width * 0.5, line_y + line.baseline),
                &line.text,
                style,
                pal.text_primary,
            );
            line_y += line.height;
        }
        y += layout.size.y + 16.0;
    }

    // 3-Dot Progress Pill (`dots.jsx`, `connection-modal.css:387-430`)
    paint_dots(ui, pos2(area.center().x, y + dots_h * 0.5), phase, theme);
    y += dots_h + 16.0;

    let btn_y = y;
    let btn_h = 36.0;
    match phase {
        ConnectionPhase::Scanning => {
            let label = rw_i18n::t("gui.connection.search", "Refresh");
            let w = measure_icon_button(ui.ctx(), &label, true);
            let rect = Rect::from_min_size(pos2(area.center().x - w * 0.5, btn_y), vec2(w, btn_h));
            if paint_icon_button(
                ui,
                rect,
                "conn-refresh",
                &label,
                Some((
                    rw_theme::gui_asset!("components/connection-modal/icons/refresh.svg"),
                    false,
                    false,
                )),
                pal.looks_secondary,
                rtl,
            ) {
                *action = Some(ModalAction::Refresh);
            }
        }
        ConnectionPhase::AutoPreScan => {
            let label = rw_i18n::t(
                "gui.connection.auto-scanning.start-search",
                "Start Searching",
            );
            let w = measure_icon_button(ui.ctx(), &label, false);
            let rect = Rect::from_min_size(pos2(area.center().x - w * 0.5, btn_y), vec2(w, btn_h));
            paint_action_button(
                ui,
                rect,
                "conn-start-search",
                &label,
                pal.looks_secondary,
                CONNECTION_BTN_RADIUS,
                true,
                || *action = Some(ModalAction::StartAutoScan),
            );
        }
        ConnectionPhase::AutoPressButton => {
            let label = rw_i18n::t("gui.connection.connecting-searchbutton", "Searching...");
            if paint_segmented_abort_button(
                ui,
                area.center().x,
                btn_y,
                btn_h,
                &label,
                "conn-abort-scan",
                pal,
                rtl,
            ) {
                *action = Some(ModalAction::Refresh);
            }
        }
        ConnectionPhase::AutoNotFound => {
            let label = rw_i18n::t("gui.connection.auto-scanning.try-again", "Try again");
            let w = measure_icon_button(ui.ctx(), &label, true);
            let rect = Rect::from_min_size(pos2(area.center().x - w * 0.5, btn_y), vec2(w, btn_h));
            if paint_icon_button(
                ui,
                rect,
                "conn-auto-retry",
                &label,
                Some((
                    rw_theme::gui_asset!("components/connection-modal/icons/back.svg"),
                    true,
                    true,
                )),
                pal.looks_secondary,
                rtl,
            ) {
                *action = Some(ModalAction::Refresh);
            }
        }
        ConnectionPhase::Connecting => {
            let label = rw_i18n::t("gui.connection.connecting-cancelbutton", "Connecting...");
            if paint_segmented_abort_button(
                ui,
                area.center().x,
                btn_y,
                btn_h,
                &label,
                "conn-abort-connect",
                pal,
                rtl,
            ) {
                *action = Some(ModalAction::Disconnect);
            }
        }
        ConnectionPhase::Connected => {
            let disc_label = rw_i18n::t("gui.connection.disconnect", "Disconnect");
            let editor_label = rw_i18n::t("gui.connection.go-to-editor", "Go to Editor");
            let disc_w = measure_icon_button(ui.ctx(), &disc_label, false);
            let editor_w = measure_icon_button(ui.ctx(), &editor_label, false);
            let inset = 28.0;
            let (disc_rect, editor_rect) = if rtl {
                (
                    Rect::from_min_size(
                        pos2(area.right() - inset - disc_w, btn_y),
                        vec2(disc_w, btn_h),
                    ),
                    Rect::from_min_size(pos2(area.left() + inset, btn_y), vec2(editor_w, btn_h)),
                )
            } else {
                (
                    Rect::from_min_size(pos2(area.left() + inset, btn_y), vec2(disc_w, btn_h)),
                    Rect::from_min_size(
                        pos2(area.right() - inset - editor_w, btn_y),
                        vec2(editor_w, btn_h),
                    ),
                )
            };
            paint_action_button(
                ui,
                disc_rect,
                "conn-disconnect",
                &disc_label,
                theme.red_primary,
                CONNECTION_BTN_RADIUS,
                true,
                || *action = Some(ModalAction::Disconnect),
            );
            paint_action_button(
                ui,
                editor_rect,
                "conn-go-editor",
                &editor_label,
                pal.looks_secondary,
                CONNECTION_BTN_RADIUS,
                true,
                || *action = Some(ModalAction::Cancel),
            );
        }
        ConnectionPhase::Error | ConnectionPhase::Unavailable => {
            let (retry_key, help_key) = if phase == ConnectionPhase::Error {
                (
                    "gui.connection.error.tryagainbutton",
                    "gui.connection.error.helpbutton",
                )
            } else {
                (
                    "gui.connection.unavailable.tryagainbutton",
                    "gui.connection.unavailable.helpbutton",
                )
            };
            let retry_label = rw_i18n::t(retry_key, "Try again");
            let help_label = rw_i18n::t(help_key, "Help");
            let retry_w = measure_icon_button(ui.ctx(), &retry_label, true);
            let help_w = measure_icon_button(ui.ctx(), &help_label, true);
            let gap = 8.0;
            let total = retry_w + gap + help_w;
            let start_x = area.center().x - total * 0.5;
            let (retry_rect, help_rect) = if rtl {
                (
                    Rect::from_min_size(pos2(start_x + help_w + gap, btn_y), vec2(retry_w, btn_h)),
                    Rect::from_min_size(pos2(start_x, btn_y), vec2(help_w, btn_h)),
                )
            } else {
                (
                    Rect::from_min_size(pos2(start_x, btn_y), vec2(retry_w, btn_h)),
                    Rect::from_min_size(pos2(start_x + retry_w + gap, btn_y), vec2(help_w, btn_h)),
                )
            };
            if paint_icon_button(
                ui,
                retry_rect,
                "conn-retry",
                &retry_label,
                Some((
                    rw_theme::gui_asset!("components/connection-modal/icons/back.svg"),
                    true,
                    true,
                )),
                pal.looks_secondary,
                rtl,
            ) {
                *action = Some(ModalAction::RetryScan);
            }
            if paint_icon_button(
                ui,
                help_rect,
                "conn-error-help",
                &help_label,
                Some((
                    rw_theme::gui_asset!("components/connection-modal/icons/help.svg"),
                    true,
                    false,
                )),
                pal.looks_secondary,
                rtl,
            ) {
                *action = Some(ModalAction::Help);
            }
        }
    }
}

fn paint_dots(ui: &Ui, center: egui::Pos2, phase: ConnectionPhase, theme: &Theme) {
    // scratch-gui components/connection-modal/connection-modal.css:394-430
    // .dots-holder padding: 0.25rem 0.1rem; border-radius: 1rem (pill 56x16, r=8); .dot 0.5rem (8px, r=4) margin: 0 0.3rem (pitch 17.6px)
    let (pill_bg, active_idx, success, error) = match phase {
        ConnectionPhase::Scanning
        | ConnectionPhase::AutoPreScan
        | ConnectionPhase::AutoPressButton
        | ConnectionPhase::AutoNotFound => (theme.looks_light_transparent, Some(0), false, false),
        ConnectionPhase::Connecting => (theme.looks_light_transparent, Some(1), false, false),
        ConnectionPhase::Connected => (theme.pen_transparent, None, true, false),
        ConnectionPhase::Error | ConnectionPhase::Unavailable => {
            (theme.error_transparent, None, false, true)
        }
    };
    let pill = Rect::from_center_size(center, vec2(56.0, 16.0));
    ui.painter()
        .rect_filled(pill, CornerRadius::same(8), pill_bg);
    for i in 0..3 {
        let x = center.x + (i as f32 - 1.0) * 17.6;
        let color = if error {
            theme.error_primary
        } else if success {
            theme.pen_primary
        } else if active_idx == Some(i) {
            theme.looks_secondary
        } else {
            theme.looks_transparent
        };
        ui.painter().circle_filled(pos2(x, center.y), 4.0, color);
    }
}

fn measure_icon_button(ctx: &egui::Context, label: &str, has_icon: bool) -> f32 {
    // scratch-gui components/connection-modal/connection-modal.css:303,307-308 (padding: 0.6rem 0.75rem; font-weight: 600; font-size: 0.85rem)
    let text_w = text::measure(
        ctx,
        label,
        TextStyle::gui(BTN_FONT_SIZE).weight(text::Weight::SemiBold),
    )
    .x;
    let icon_w = if has_icon { 22.0 } else { 0.0 };
    (text_w + icon_w + 24.0).max(80.0)
}

#[allow(clippy::too_many_arguments)]
fn paint_action_button(
    ui: &mut Ui,
    rect: Rect,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    label: &str,
    fill: Color32,
    radius: u8,
    enabled: bool,
    on_click: impl FnOnce(),
) {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let mut resp = ui.interact(rect, ui.scope_id().with(id_salt), sense);
    if enabled {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    ui.painter()
        .rect_filled(rect, CornerRadius::same(radius), fill);
    text::paint_aligned(
        ui.painter(),
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        TextStyle::gui(BTN_FONT_SIZE).weight(text::Weight::SemiBold),
        Color32::WHITE,
    );
    if enabled && resp.clicked() {
        on_click();
    }
}

/// Paint button with optional icon `(source, icon_on_leading_side, flip_in_rtl)`.
#[allow(clippy::too_many_arguments)]
fn paint_icon_button(
    ui: &mut Ui,
    rect: Rect,
    id_salt: &str,
    label: &str,
    icon: Option<(ImageSource<'static>, bool, bool)>,
    fill: Color32,
    rtl: bool,
) -> bool {
    let resp = ui
        .interact(rect, ui.scope_id().with(id_salt), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(CONNECTION_BTN_RADIUS), fill);
    // scratch-gui components/connection-modal/connection-modal.css:307-308 (font-weight: 600; font-size: 0.85rem)
    let style = TextStyle::gui(BTN_FONT_SIZE).weight(text::Weight::SemiBold);
    if let Some((source, leading, flip_rtl)) = icon {
        let text_w = text::measure(ui.ctx(), label, style).x;
        let icon_s = 14.0;
        // scratch-gui components/connection-modal/connection-modal.css:337,344 (margin: 0.5rem = 8px)
        let gap = 8.0;
        let total = icon_s + gap + text_w;
        let start_x = rect.center().x - total * 0.5;
        let icon_on_left = leading ^ rtl;
        let (icon_rect, text_x, align) = if icon_on_left {
            (
                Rect::from_center_size(
                    pos2(start_x + icon_s * 0.5, rect.center().y),
                    vec2(icon_s, icon_s),
                ),
                start_x + icon_s + gap,
                Align2::LEFT_CENTER,
            )
        } else {
            (
                Rect::from_center_size(
                    pos2(start_x + total - icon_s * 0.5, rect.center().y),
                    vec2(icon_s, icon_s),
                ),
                start_x + total - icon_s - gap,
                Align2::RIGHT_CENTER,
            )
        };
        if rtl && flip_rtl {
            crate::stage_header::icons::paint_image_flipped(
                ui,
                egui::Image::new(source),
                icon_rect,
                Color32::WHITE,
            );
        } else {
            frame::image_fit(ui, icon_rect, source);
        }
        text::paint_aligned(
            ui.painter(),
            pos2(text_x, rect.center().y),
            align,
            label,
            style,
            Color32::WHITE,
        );
    } else {
        text::paint_aligned(
            ui.painter(),
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            style,
            Color32::WHITE,
        );
    }
    resp.clicked()
}

#[allow(clippy::too_many_arguments)]
fn paint_segmented_abort_button(
    ui: &mut Ui,
    center_x: f32,
    y: f32,
    height: f32,
    label: &str,
    id_salt: &str,
    pal: &Palette,
    rtl: bool,
) -> bool {
    // scratch-gui components/connection-modal/connection-modal.css:304,307-308,324-334
    let style = TextStyle::gui(BTN_FONT_SIZE).weight(text::Weight::SemiBold);
    let label_w = (text::measure(ui.ctx(), label, style).x + 24.0).max(110.0);
    let abort_w = 34.0;
    let total_w = label_w + 1.0 + abort_w;
    let start_x = center_x - total_w * 0.5;
    let (label_rect, abort_rect, label_radius, abort_radius) = if rtl {
        (
            Rect::from_min_size(pos2(start_x + abort_w + 1.0, y), vec2(label_w, height)),
            Rect::from_min_size(pos2(start_x, y), vec2(abort_w, height)),
            CornerRadius {
                nw: 0,
                ne: 8,
                sw: 0,
                se: 8,
            },
            CornerRadius {
                nw: 8,
                ne: 0,
                sw: 8,
                se: 0,
            },
        )
    } else {
        (
            Rect::from_min_size(pos2(start_x, y), vec2(label_w, height)),
            Rect::from_min_size(pos2(start_x + label_w + 1.0, y), vec2(abort_w, height)),
            CornerRadius {
                nw: 8,
                ne: 0,
                sw: 8,
                se: 0,
            },
            CornerRadius {
                nw: 0,
                ne: 8,
                sw: 0,
                se: 8,
            },
        )
    };
    ui.painter()
        .rect_filled(label_rect, label_radius, pal.looks_transparent);
    text::paint_aligned(
        ui.painter(),
        label_rect.center(),
        Align2::CENTER_CENTER,
        label,
        style,
        Color32::WHITE,
    );
    let resp = ui
        .interact(abort_rect, ui.scope_id().with(id_salt), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    ui.painter()
        .rect_filled(abort_rect, abort_radius, pal.looks_secondary);
    let c = abort_rect.center();
    let r = 4.5;
    let stroke = Stroke::new(2.0, Color32::WHITE);
    ui.painter()
        .line_segment([c + vec2(-r, -r), c + vec2(r, r)], stroke);
    ui.painter()
        .line_segment([c + vec2(r, -r), c + vec2(-r, r)], stroke);
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_bridge::NullRuntime;
    use rw_core::{Event, ModalKind};

    #[test]
    fn hardware_extension_table_covers_all_five_devices() {
        for (id, auto) in [
            ("microbit", false),
            ("ev3", false),
            ("boost", true),
            ("wedo2", true),
            ("gdxfor", false),
        ] {
            let info = hardware_extension_info(id).expect("hardware extension metadata");
            assert_eq!(info.use_auto_scan, auto);
            assert!(info.help_link.starts_with("https://scratch.mit.edu/"));
        }
        assert!(hardware_extension_info("pen").is_none());
    }

    #[test]
    fn rssi_thresholds_match_scratch_gui() {
        assert_eq!(rssi_bars(-90), 0);
        assert_eq!(rssi_bars(-80), 0);
        assert_eq!(rssi_bars(-79), 1);
        assert_eq!(rssi_bars(-60), 1);
        assert_eq!(rssi_bars(-59), 2);
        assert_eq!(rssi_bars(-40), 2);
        assert_eq!(rssi_bars(-39), 3);
        assert_eq!(rssi_bars(-20), 3);
        assert_eq!(rssi_bars(-19), 4);
    }

    #[test]
    fn peripheral_lifecycle_transitions_unavailable_and_connected() {
        let mut state = AppState::default();
        let mut rt = NullRuntime::default();
        open_for_extension(&mut state, &mut rt, "microbit");
        assert_eq!(state.modals.top(), Some(ModalKind::Connection));
        assert_eq!(state.modals.connection.phase, ConnectionPhase::Scanning);

        // Request error during scanning transitions to Unavailable (Scratch Link absent).
        state.apply(&Event::PeripheralRequestError {
            message: "Scratch Link unavailable".into(),
        });
        assert_eq!(state.modals.connection.phase, ConnectionPhase::Unavailable);

        // Connected event updates connected_peripherals and moves modal to Connected.
        state.apply(&Event::PeripheralConnected {
            connected_extensions: vec!["microbit".into()],
        });
        assert!(state.connected_peripherals.contains("microbit"));
        assert_eq!(state.modals.connection.phase, ConnectionPhase::Connected);

        // Reopening while already connected starts directly in Connected phase.
        state.modals.close();
        open_for_extension(&mut state, &mut rt, "microbit");
        assert_eq!(state.modals.connection.phase, ConnectionPhase::Connected);
    }
}
