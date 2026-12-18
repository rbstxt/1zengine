//! `components/tw-security-manager-modal/` implementation (GPL-3.0).

use std::time::Duration;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use rw_bridge::Runtime;
use rw_core::{AppState, Command, SecurityPromptKind};
use rw_theme::{
    Theme,
    text::{self, Overflow, TextStyle},
};

use super::frame::{self, Palette};

// scratch-gui components/tw-security-manager-modal/security-manager-modal.css:4 (.modal-content width: 440px)
const WIDTH: f32 = 440.0;
// scratch-gui components/tw-security-manager-modal/security-manager-modal.css:5 (.modal-content margin-top: 25px)
const TOP_MARGIN: f32 = 25.0;
// scratch-gui components/tw-security-manager-modal/security-manager-modal.css:10 (.body padding: 1rem 1.5rem)
const PADDING_X: f32 = 24.0;
const PADDING_Y: f32 = 16.0;
// scratch-gui components/tw-security-manager-modal/security-manager-modal.css:14 (.body p margin: 8px 0)
// scratch-gui components/tw-security-manager-modal/load-extension.css:7 (margin: 8px 0)
const SECTION_GAP: f32 = 8.0;
// scratch-gui css/typography.css:11 (body base font-size: 16px)
const BODY_FONT_SIZE: f32 = 16.0;
// scratch-gui components/tw-security-manager-modal/security-manager-modal.jsx:104 (BUTTON_DELAY = 750)
const BUTTON_DELAY_SECS: f64 = 0.75;
// scratch-gui components/tw-security-manager-modal/security-manager-modal.css:21,28-31,34-40
const BTN_DISABLED_OPACITY: f32 = 0.8;
const BTN_RADIUS: u8 = 4; // 0.25rem
const BTN_FONT_SIZE: f32 = 13.6; // 0.85rem
const BTN_GAP: f32 = 8.0; // margin-right: 8px
const BTN_HEIGHT: f32 = 42.0; // padding: 0.75rem (12px * 2) + 0.85rem line + 2px border
const DENY_BG: Color32 = Color32::from_rgb(255, 92, 92); // rgb(255, 92, 92)
const ALLOW_BG: Color32 = Color32::from_rgb(0x24, 0xCD, 0x11); // #24cd11
// scratch-gui components/tw-security-manager-modal/load-extension.css:18-21 (.unsandboxed-warning)
const DANGER_PAD: f32 = 8.0; // 0.5rem
const DANGER_RADIUS: u8 = 4; // 0.25rem
const DANGER_BORDER: Color32 = Color32::from_rgb(255, 0, 0); // red

fn danger_bg() -> Color32 {
    Color32::from_rgba_unmultiplied(255, 81, 81, 64) // rgba(255, 81, 81, 0.25)
}

const DEFINITELY_EXECUTABLE: &[&str] = &[
    "exe",
    "msi",
    "msix",
    "msixbundle",
    "com",
    "scf",
    "scr",
    "sct",
    "dll",
    "appx",
    "appxbundle",
    "reg",
    "iso",
    "drv",
    "sys",
    "app",
    "dmg",
    "pkg",
    "so",
    "a",
    "run",
    "appimage",
    "deb",
    "rpm",
    "snap",
    "flatpakref",
    "jar",
    "crx",
    "xpi",
    "url",
    "webloc",
    "inetloc",
    "lnk",
    "shortcut",
    "bat",
    "cmd",
    "ps1",
    "psm1",
    "asp",
    "vbs",
    "vbe",
    "ws",
    "wsf",
    "wsc",
    "ahk",
    "docm",
    "dotm",
    "xlm",
    "xlsm",
    "xltm",
    "xla",
    "xlam",
    "pptm",
    "potm",
    "ppsm",
    "sldm",
    "sh",
    "js",
    "jse",
    "wsh",
    "py",
    "apk",
    "hta",
    "dylib",
];

fn is_definitely_executable(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    let lower = ext.to_ascii_lowercase();
    DEFINITELY_EXECUTABLE.contains(&lower.as_str())
}

pub fn show(ctx: &egui::Context, state: &mut AppState, rt: &mut dyn Runtime, theme: &Theme) {
    let Some(prompt_id) = state.modals.security_manager.as_ref().map(|s| s.id) else {
        state.modals.close();
        return;
    };

    let now = ctx.input(|i| i.time);
    let enabled = {
        let sm = state
            .modals
            .security_manager
            .as_mut()
            .expect("security_manager");
        let opened_at = *sm.opened_at.get_or_insert(now);
        let elapsed = (now - opened_at).max(0.0);
        if elapsed < BUTTON_DELAY_SECS {
            ctx.request_repaint_after(Duration::from_secs_f64(
                (BUTTON_DELAY_SECS - elapsed).max(0.02),
            ));
            false
        } else {
            true
        }
    };

    let pal = frame::palette(theme);
    let spec = frame::ModalSpec::new(rw_i18n::t("tw.securityManager.title", "Extension Security"))
        .width(WIDTH)
        .top(TOP_MARGIN)
        .close_on_escape(enabled);

    let mut decision: Option<(bool, bool)> = None;
    {
        let sm = state
            .modals
            .security_manager
            .as_mut()
            .expect("security_manager");
        let frame_res = frame::modal(ctx, theme, "security-manager-modal", &spec, |ui, body| {
            let content = Rect::from_min_size(
                pos2(body.left() + PADDING_X, body.top() + PADDING_Y),
                vec2(
                    (body.width() - PADDING_X * 2.0).max(120.0),
                    body.height() - PADDING_Y,
                ),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
                ui.set_width(content.width());
                let mut y = content.top();

                match sm.kind {
                    SecurityPromptKind::LoadExtension => {
                        let is_data = sm.url.starts_with("data:");
                        let heading = if is_data {
                            rw_i18n::t(
                                "tw.loadExtension.embedded",
                                "The project wants to load a custom extension with the code:",
                            )
                        } else {
                            rw_i18n::t(
                                "tw.loadExtension.url",
                                "The project wants to load a custom extension from the URL:",
                            )
                        };
                        y += paragraph(ui, content, y, &heading, &pal);
                        y += url_box(ui, content, y, &sm.url, &pal);

                        if sm.can_change_unsandboxed {
                            let check = Rect::from_min_size(pos2(content.left(), y + 2.0), vec2(18.0, 18.0));
                            let label = rw_i18n::t("tw.loadExtension.unsandboxed", "Run without sandbox");
                            let label_w =
                                text::measure(ui.ctx(), &label, TextStyle::gui(BODY_FONT_SIZE)).x;
                            // scratch-gui components/tw-security-manager-modal/load-extension.css:15 (.unsandboxed-checkbox margin-right: 8px)
                            let hit = Rect::from_min_size(
                                pos2(check.left(), y),
                                vec2((18.0 + 8.0 + label_w).min(content.width()), 24.0),
                            );
                            let hit_resp = ui
                                .interact(hit, ui.scope_id().with("sm-unsandboxed-row"), Sense::click())
                                .on_hover_cursor(CursorIcon::PointingHand);
                            let chk = frame::checkbox(ui, check, sm.unsandboxed, &pal, "sm-unsandboxed");
                            if hit_resp.clicked() || chk {
                                sm.unsandboxed = !sm.unsandboxed;
                            }
                            text::paint_aligned(
                                ui.painter(),
                                pos2(check.right() + 8.0, check.center().y),
                                Align2::LEFT_CENTER,
                                &label,
                                TextStyle::gui(BODY_FONT_SIZE),
                                pal.text_primary,
                            );
                            y += 24.0 + SECTION_GAP;
                            if sm.unsandboxed {
                                let warn = rw_i18n::t_args(
                                    "tw.loadExtension.unsandboxedWarning",
                                    "Loading extensions without the sandbox is dangerous. It will be able to corrupt your project, delete your settings, phish for passwords, and other bad things. The {APP_NAME} developers are not responsible for any resulting issues.",
                                    &[("APP_NAME", "RustWarp")],
                                );
                                y += danger_box(ui, content, y, &warn, &pal);
                            }
                        }
                        if !sm.unsandboxed {
                            let info = rw_i18n::t(
                                "tw.loadExtension.sandboxed",
                                "While the code will be sandboxed, it will still have access to information about your device such as your IP and general location. Make sure you trust the author of this extension before continuing.",
                            );
                            y += paragraph(ui, content, y, &info, &pal);
                        }
                    }
                    SecurityPromptKind::Fetch => {
                        y += paragraph(
                            ui,
                            content,
                            y,
                            &rw_i18n::t("tw.fetch.title", "The project wants to connect to the website:"),
                            &pal,
                        );
                        y += url_box(ui, content, y, &sm.url, &pal);
                        y += paragraph(
                            ui,
                            content,
                            y,
                            &rw_i18n::t(
                                "tw.securityManager.why",
                                "This could be used to download images or sounds, implement multiplayer, access an API, or for malicious purposes. This will share your IP address, general location, and possibly other data with the website.",
                            ),
                            &pal,
                        );
                        y += paragraph(
                            ui,
                            content,
                            y,
                            &rw_i18n::t(
                                "tw.securityManager.trust",
                                "If allowed, further requests to the same website will be automatically allowed.",
                            ),
                            &pal,
                        );
                    }
                    SecurityPromptKind::OpenWindow => {
                        y += paragraph(
                            ui,
                            content,
                            y,
                            &rw_i18n::t("tw.openWindow.title", "The project wants to open a new window or tab with the URL:"),
                            &pal,
                        );
                        y += url_box(ui, content, y, &sm.url, &pal);
                        y += paragraph(
                            ui,
                            content,
                            y,
                            &rw_i18n::t_args(
                                "tw.openWindow.dangerous",
                                "This website has not been reviewed by the {APP_NAME} developers. It may contain dangerous or malicious content.",
                                &[("APP_NAME", "RustWarp")],
                            ),
                            &pal,
                        );
                    }
                    SecurityPromptKind::Redirect => {
                        y += paragraph(
                            ui,
                            content,
                            y,
                            &rw_i18n::t("tw.redirect.title", "The project wants to navigate this tab to the URL:"),
                            &pal,
                        );
                        y += url_box(ui, content, y, &sm.url, &pal);
                        y += paragraph(
                            ui,
                            content,
                            y,
                            &rw_i18n::t_args(
                                "tw.redirect.dangerous",
                                "This website has not been reviewed by the {APP_NAME} developers. It may contain dangerous or malicious content.",
                                &[("APP_NAME", "RustWarp")],
                            ),
                            &pal,
                        );
                    }
                    SecurityPromptKind::Download => {
                        let msg = rw_i18n::t_args(
                            "tw.download.file",
                            "The project wants to download a file to your computer. It will be saved as {name} in your downloads folder.",
                            &[("name", &sm.name)],
                        );
                        y += paragraph(ui, content, y, &msg, &pal);
                        if !sm.url.is_empty() {
                            y += url_box(ui, content, y, &sm.url, &pal);
                        }
                        y += paragraph(
                            ui,
                            content,
                            y,
                            &rw_i18n::t_args(
                                "tw.download.danger",
                                "This file has not been reviewed by the {APP_NAME} developers.",
                                &[("APP_NAME", "RustWarp")],
                            ),
                            &pal,
                        );
                        if is_definitely_executable(&sm.name) {
                            let exec_warn = rw_i18n::t(
                                "tw.download.executable",
                                "This is an executable file format that may contain malicious code if you run it.",
                            );
                            y += danger_box(ui, content, y, &exec_warn, &pal);
                        }
                    }
                    SecurityPromptKind::RecordAudio => {
                        y += paragraph(
                            ui,
                            content,
                            y,
                            &rw_i18n::t(
                                "tw.recordAudio.title",
                                "The project wants to record audio from your microphone.",
                            ),
                            &pal,
                        );
                    }
                    SecurityPromptKind::RecordVideo => {
                        y += paragraph(
                            ui,
                            content,
                            y,
                            &rw_i18n::t(
                                "tw.recordVideo.title",
                                "The project wants to record video from your camera.",
                            ),
                            &pal,
                        );
                    }
                    SecurityPromptKind::ReadClipboard => {
                        y += paragraph(
                            ui,
                            content,
                            y,
                            &rw_i18n::t(
                                "tw.readClipboard.title",
                                "The project wants to read your clipboard.",
                            ),
                            &pal,
                        );
                    }
                    SecurityPromptKind::Notify => {
                        y += paragraph(
                            ui,
                            content,
                            y,
                            &rw_i18n::t(
                                "tw.notify.title",
                                "The project wants to display notifications.",
                            ),
                            &pal,
                        );
                    }
                    SecurityPromptKind::Geolocate => {
                        y += paragraph(
                            ui,
                            content,
                            y,
                            &rw_i18n::t(
                                "tw.geolocate.title",
                                "The project wants to know your precise location.",
                            ),
                            &pal,
                        );
                    }
                    SecurityPromptKind::Embed => {
                        y += paragraph(
                            ui,
                            content,
                            y,
                            &rw_i18n::t("tw.embed.title", "The project wants to embed a frame with the URL:"),
                            &pal,
                        );
                        y += url_box(ui, content, y, &sm.url, &pal);
                    }
                }

                // Deny & Allow buttons (scratch-gui components/tw-security-manager-modal/security-manager-modal.css:17-41)
                let deny_label = rw_i18n::t("tw.securityManager.deny", "Deny");
                let allow_label = rw_i18n::t("tw.securityManager.allow", "Allow");
                let btn_style = TextStyle::gui(BTN_FONT_SIZE).weight(text::Weight::SemiBold);
                // flex-grow: 1 with margin-right: 8px on .deny-button
                let btn_w = ((content.width() - BTN_GAP) * 0.5).max(88.0);
                let btn_y = y + 4.0;
                let rtl = rw_i18n::is_rtl();
                let (deny_rect, allow_rect) = if rtl {
                    let allow = Rect::from_min_size(pos2(content.left(), btn_y), vec2(btn_w, BTN_HEIGHT));
                    let deny = Rect::from_min_size(pos2(allow.right() + BTN_GAP, btn_y), vec2(btn_w, BTN_HEIGHT));
                    (deny, allow)
                } else {
                    let deny = Rect::from_min_size(pos2(content.left(), btn_y), vec2(btn_w, BTN_HEIGHT));
                    let allow = Rect::from_min_size(pos2(deny.right() + BTN_GAP, btn_y), vec2(btn_w, BTN_HEIGHT));
                    (deny, allow)
                };

                let alpha = if enabled { 1.0 } else { BTN_DISABLED_OPACITY };
                let sense = if enabled { Sense::click() } else { Sense::hover() };
                let deny_resp = ui
                    .interact(deny_rect, ui.scope_id().with("sm-deny"), sense)
                    .on_hover_cursor(if enabled { CursorIcon::PointingHand } else { CursorIcon::Default });
                ui.painter().rect(
                    deny_rect,
                    CornerRadius::same(BTN_RADIUS),
                    DENY_BG.gamma_multiply(alpha),
                    Stroke::new(1.0, pal.ui_black_transparent),
                    StrokeKind::Inside,
                );
                text::paint_aligned(
                    ui.painter(),
                    deny_rect.center(),
                    Align2::CENTER_CENTER,
                    &deny_label,
                    btn_style,
                    Color32::WHITE.gamma_multiply(alpha),
                );

                let allow_resp = ui
                    .interact(allow_rect, ui.scope_id().with("sm-allow"), sense)
                    .on_hover_cursor(if enabled { CursorIcon::PointingHand } else { CursorIcon::Default });
                ui.painter().rect(
                    allow_rect,
                    CornerRadius::same(BTN_RADIUS),
                    ALLOW_BG.gamma_multiply(alpha),
                    Stroke::new(1.0, pal.ui_black_transparent),
                    StrokeKind::Inside,
                );
                text::paint_aligned(
                    ui.painter(),
                    allow_rect.center(),
                    Align2::CENTER_CENTER,
                    &allow_label,
                    btn_style,
                    Color32::BLACK.gamma_multiply(alpha),
                );

                if enabled {
                    if deny_resp.clicked() {
                        decision = Some((false, false));
                    } else if allow_resp.clicked() {
                        decision = Some((true, sm.unsandboxed));
                    }
                }

                ui.allocate_rect(
                    Rect::from_min_size(
                        content.min,
                        vec2(content.width(), btn_y + BTN_HEIGHT + PADDING_Y - content.top()),
                    ),
                    Sense::hover(),
                );
            });
        });

        if frame_res.close && enabled && decision.is_none() {
            decision = Some((false, false));
        }
    }

    if let Some((allowed, unsandboxed)) = decision {
        rt.send(Command::Raw {
            method: "tw.securityManagerResponse".into(),
            args_json: format!("[{prompt_id},{allowed},{unsandboxed}]"),
        });
        state.modals.close_security_manager(prompt_id);
    }
}

fn paragraph(ui: &Ui, content: Rect, y: f32, value: &str, pal: &Palette) -> f32 {
    let galley = text::layout(
        ui.ctx(),
        value,
        TextStyle::gui(BODY_FONT_SIZE),
        Overflow::Wrap(content.width()),
    );
    let h = galley.size.y;
    galley.paint(ui.painter(), pos2(content.left(), y), pal.text_primary);
    h + SECTION_GAP
}

fn url_box(ui: &Ui, content: Rect, y: f32, url: &str, pal: &Palette) -> f32 {
    let display = if url.len() > 240 {
        let end = url.floor_char_boundary(240);
        format!("{}…", &url[..end])
    } else {
        url.to_owned()
    };
    let galley = text::layout(
        ui.ctx(),
        &display,
        TextStyle::new(text::Font::Monospace, 13.0),
        Overflow::Wrap((content.width() - 16.0).max(60.0)),
    );
    let h = (galley.size.y + 16.0).max(34.0);
    let rect = Rect::from_min_size(pos2(content.left(), y), vec2(content.width(), h));
    ui.painter().rect(
        rect,
        CornerRadius::same(BTN_RADIUS),
        pal.ui_secondary,
        Stroke::new(1.0, pal.ui_black_transparent),
        StrokeKind::Inside,
    );
    galley.paint(
        ui.painter(),
        pos2(rect.left() + 8.0, rect.top() + 8.0),
        pal.text_primary,
    );
    h + SECTION_GAP
}

fn danger_box(ui: &Ui, content: Rect, y: f32, value: &str, pal: &Palette) -> f32 {
    let galley = text::layout(
        ui.ctx(),
        value,
        TextStyle::gui(BODY_FONT_SIZE),
        Overflow::Wrap((content.width() - DANGER_PAD * 2.0).max(60.0)),
    );
    let h = galley.size.y + DANGER_PAD * 2.0;
    let rect = Rect::from_min_size(pos2(content.left(), y), vec2(content.width(), h));
    ui.painter().rect(
        rect,
        CornerRadius::same(DANGER_RADIUS),
        danger_bg(),
        Stroke::new(1.0, DANGER_BORDER),
        StrokeKind::Inside,
    );
    galley.paint(
        ui.painter(),
        pos2(rect.left() + DANGER_PAD, rect.top() + DANGER_PAD),
        pal.text_primary,
    );
    h + SECTION_GAP
}
