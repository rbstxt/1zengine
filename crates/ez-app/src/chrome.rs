//! TurboWarp の見た目に合わせた、エディター外枠の小さな部品。
//! 寸法は rw-gui と scratch-gui の CSS に合わせる。

use egui::emath::GuiRounding;
use egui::{Align2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use rw_theme::Theme;

use crate::text;

/// `$space` = 0.5rem = 8px（scratch-gui css/units.css:4）。
pub const SPACE: f32 = rw_theme::metrics::SPACE;
/// `$menu-bar-height` = 3rem = 48px（scratch-gui css/units.css:8）。
pub const MENU_HEIGHT: f32 = rw_theme::metrics::MENU_BAR_HEIGHT;
/// `$stage-menu-height` = 2.75rem = 44px（scratch-gui css/units.css:10）。
pub const STAGE_HEADER_HEIGHT: f32 = rw_theme::metrics::STAGE_MENU_HEIGHT;
/// `.file-group .menu-bar-item { padding: 0 0.5rem }`。
pub const BAR_ITEM_PAD_X: f32 = 0.5 * rw_theme::REM;
/// メニューバーのアイコンは 20px（scratch-gui components/menu-bar/menu-bar.jsx）。
pub const BAR_ICON_SIZE: f32 = 20.0;
/// `.collapsible-label` の横マージンは 0.25rem。
pub const BAR_LABEL_MARGIN_X: f32 = 0.25 * rw_theme::REM;
/// ドロップダウンの caret は 8×5px。
pub const CARET_WIDTH: f32 = 8.0;
pub const CARET_HEIGHT: f32 = 5.0;
/// `.divider` は高さ 34px、幅 1px。
pub const DIVIDER_HEIGHT: f32 = 34.0;
/// `.menu` の最小幅は 186px、行の高さは 34px。
const MENU_MIN_WIDTH: f32 = 186.0;
const MENU_ITEM_HEIGHT: f32 = 34.0;
const MENU_PAD_X: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EditorMenu {
    Settings,
    File,
    Edit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    Open,
    OpenSample,
    Save,
    Export,
    Undo,
    Redo,
    GoStart,
    ToggleTheme,
    Version,
}

pub struct MenuRow {
    pub label: String,
    pub action: MenuAction,
    pub enabled: bool,
    pub section: bool,
}

impl MenuRow {
    pub fn new(label: impl Into<String>, action: MenuAction, enabled: bool) -> Self {
        Self {
            label: label.into(),
            action,
            enabled,
            section: false,
        }
    }

    pub fn section(mut self) -> Self {
        self.section = true;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarIcon {
    Settings,
    File,
    Edit,
}

pub fn paint_bar_icon(ui: &Ui, icon: BarIcon, rect: Rect) {
    match icon {
        BarIcon::Settings => egui::Image::new(rw_theme::gui_asset!(
            "components/menu-bar/icon--settings.svg"
        )),
        BarIcon::File => {
            egui::Image::new(rw_theme::gui_asset!("components/menu-bar/icon--file.svg"))
        }
        BarIcon::Edit => {
            egui::Image::new(rw_theme::gui_asset!("components/menu-bar/icon--edit.svg"))
        }
    }
    .paint_at(ui, rect);
}

pub fn paint_caret(ui: &Ui, rect: Rect) {
    egui::Image::new(rw_theme::gui_asset!(
        "components/menu-bar/dropdown-caret.svg"
    ))
    .paint_at(ui, rect);
}

pub fn bar_item_width(ctx: &egui::Context, label: &str) -> f32 {
    BAR_ITEM_PAD_X * 2.0
        + BAR_ICON_SIZE
        + BAR_LABEL_MARGIN_X * 2.0
        + text::width(ctx, label, text::NORMAL, true)
        + CARET_WIDTH
}

/// メニューバーの1項目。高さはバーいっぱいで、ホバーと開放中は透明な黒を重ねる。
pub fn paint_bar_item(
    ui: &Ui,
    response: &egui::Response,
    rect: Rect,
    icon: BarIcon,
    label: &str,
    open: bool,
    theme: &Theme,
) {
    if response.hovered() || open {
        ui.painter()
            .rect_filled(rect, 0.0, theme.ui_black_transparent);
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let mut x = rect.left() + BAR_ITEM_PAD_X;
    let y = rect.center().y;
    paint_bar_icon(
        ui,
        icon,
        Rect::from_center_size(
            Pos2::new(x + BAR_ICON_SIZE * 0.5, y),
            Vec2::splat(BAR_ICON_SIZE),
        ),
    );
    x += BAR_ICON_SIZE + BAR_LABEL_MARGIN_X;
    text::paint(
        ui.painter(),
        Pos2::new(x, y),
        Align2::LEFT_CENTER,
        label,
        text::NORMAL,
        true,
        theme.menu_bar_foreground,
    );
    x += text::width(ui.ctx(), label, text::NORMAL, true) + BAR_LABEL_MARGIN_X;
    paint_caret(
        ui,
        Rect::from_min_size(
            Pos2::new(x, y - CARET_HEIGHT * 0.5),
            Vec2::new(CARET_WIDTH, CARET_HEIGHT),
        ),
    );
}

/// ブラウザーの `title` にあたる説明。eguiの `on_hover_text` はWebで別のフォントになる。
pub fn tooltip(response: egui::Response, label: &str) -> egui::Response {
    response.on_hover_ui(|ui| {
        ui.add(rw_theme::text::Label::new(label));
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageIcon {
    GreenFlag,
    StopAll,
    Pause,
    Play,
}

fn bytes_icon(uri: &'static str, bytes: &'static [u8]) -> egui::ImageSource<'static> {
    egui::ImageSource::Bytes {
        uri: uri.into(),
        bytes: egui::load::Bytes::Static(bytes),
    }
}

pub fn paint_stage_icon(ui: &Ui, icon: StageIcon, rect: Rect, tint: Option<Color32>) {
    let mut image = match icon {
        StageIcon::GreenFlag => egui::Image::new(rw_theme::gui_asset!(
            "components/green-flag/icon--green-flag.svg"
        )),
        StageIcon::StopAll => egui::Image::new(rw_theme::gui_asset!(
            "components/stop-all/icon--stop-all.svg"
        )),
        StageIcon::Pause => egui::Image::new(bytes_icon(
            "bytes://ez/stage/pause.svg",
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../rw-addons/assets/stage/pause.svg"
            )),
        )),
        StageIcon::Play => egui::Image::new(bytes_icon(
            "bytes://ez/stage/play.svg",
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../rw-addons/assets/stage/play.svg"
            )),
        )),
    };
    if let Some(tint) = tint {
        image = image.tint(tint);
    }
    image.paint_at(ui, rect);
}

/// Blink の1px dashed borderに合わせた角丸の破線。3px塗りと2px空きを周長へ合わせる。
pub(crate) fn dashed_rounded_rect(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    color: Color32,
) {
    use std::f32::consts::{FRAC_PI_2, PI};

    let rect = rect.round_to_pixels(painter.pixels_per_point());
    let radius = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    const DASH_LENGTH: f32 = 3.0;
    const PREFERRED_GAP: f32 = 2.0;
    const ARC_SEGMENTS: u32 = 8;

    let arc = |points: &mut Vec<Pos2>, center: Pos2, from: f32, to: f32| {
        for step in 1..=ARC_SEGMENTS {
            let angle = from + (to - from) * (step as f32 / ARC_SEGMENTS as f32);
            points.push(Pos2::new(
                center.x + radius * angle.cos(),
                center.y + radius * angle.sin(),
            ));
        }
    };
    let mut points = Vec::with_capacity(4 * (ARC_SEGMENTS as usize + 2));
    points.push(Pos2::new(rect.left() + radius, rect.top()));
    points.push(Pos2::new(rect.right() - radius, rect.top()));
    arc(
        &mut points,
        Pos2::new(rect.right() - radius, rect.top() + radius),
        -FRAC_PI_2,
        0.0,
    );
    points.push(Pos2::new(rect.right(), rect.bottom() - radius));
    arc(
        &mut points,
        Pos2::new(rect.right() - radius, rect.bottom() - radius),
        0.0,
        FRAC_PI_2,
    );
    points.push(Pos2::new(rect.left() + radius, rect.bottom()));
    arc(
        &mut points,
        Pos2::new(rect.left() + radius, rect.bottom() - radius),
        FRAC_PI_2,
        PI,
    );
    points.push(Pos2::new(rect.left(), rect.top() + radius));
    arc(
        &mut points,
        Pos2::new(rect.left() + radius, rect.top() + radius),
        PI,
        PI + FRAC_PI_2,
    );

    let perimeter = 2.0 * (rect.width() + rect.height() - 4.0 * radius) + 2.0 * PI * radius;
    let fewer = (perimeter / (DASH_LENGTH + PREFERRED_GAP)).floor();
    let more = fewer + 1.0;
    let wider = (perimeter - fewer * DASH_LENGTH) / fewer;
    let narrower = (perimeter - more * DASH_LENGTH) / more;
    let gap = if narrower <= 0.0 || (wider - PREFERRED_GAP).abs() < (narrower - PREFERRED_GAP).abs()
    {
        wider
    } else {
        narrower
    };

    let corner_centers = rect.shrink(radius);
    let inset = |point: Pos2| point + (corner_centers.clamp(point) - point).normalized();
    let mut quads = Vec::new();
    for shape in egui::Shape::dashed_line(&points, Stroke::new(1.0, color), DASH_LENGTH, gap) {
        let egui::Shape::LineSegment { points: [a, b], .. } = shape else {
            continue;
        };
        quads.push(egui::Shape::convex_polygon(
            vec![a, b, inset(b), inset(a)],
            color,
            Stroke::NONE,
        ));
    }
    painter.extend(quads);
}

pub struct DropdownResult {
    pub clicked: Option<MenuAction>,
    pub rect: Rect,
}

fn row_width(ctx: &egui::Context, row: &MenuRow) -> f32 {
    MENU_PAD_X * 2.0 + text::width(ctx, &row.label, text::NORMAL, true)
}

/// 純正の赤/青いドロップダウン。`menu.css` の 186px、34px、10px、8px角丸を使う。
pub fn show_dropdown(
    ctx: &egui::Context,
    menu: EditorMenu,
    anchor: Rect,
    rows: &[MenuRow],
    theme: &Theme,
) -> DropdownResult {
    let width = rows
        .iter()
        .map(|row| row_width(ctx, row))
        .fold(MENU_MIN_WIDTH, f32::max)
        + 2.0;
    let height = rows.iter().fold(2.0, |height, row| {
        height + MENU_ITEM_HEIGHT + if row.section { 1.0 } else { 0.0 }
    });
    let rect = Rect::from_min_size(
        Pos2::new(anchor.left(), anchor.bottom()),
        Vec2::new(width, height),
    );
    let id = egui::Id::unique(("ez_editor_menu", menu));
    let clicked = egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .constrain(false)
        .fade_in(false)
        .show(ctx, |ui| {
            let (_, response) = ui.allocate_exact_size(rect.size(), Sense::click());
            let corner = egui::CornerRadius {
                nw: 0,
                ne: 0,
                sw: 8,
                se: 8,
            };
            // menu.css:12 の `box-shadow: 0 8px 8px 0 $shadow`。
            ui.painter().add(
                rw_theme::shadows::DROPDOWN
                    .egui(theme.shadow)
                    .as_shape(rect, corner),
            );
            ui.painter()
                .rect_filled(rect, corner, theme.menu_bar_background);
            ui.painter().rect_stroke(
                rect,
                corner,
                Stroke::new(1.0, theme.ui_black_transparent),
                StrokeKind::Inside,
            );

            let inner = rect.shrink(1.0);
            let pointer = ctx.input(|input| input.pointer.hover_pos());
            let mut y = inner.top();
            let mut hovered = None;
            for (index, row) in rows.iter().enumerate() {
                if row.section {
                    let band = Rect::from_min_max(
                        Pos2::new(inner.left(), y),
                        Pos2::new(inner.right(), y + 1.0),
                    );
                    ui.painter()
                        .rect_filled(band, 0.0, theme.ui_black_transparent);
                    y += 1.0;
                }
                let item = Rect::from_min_size(
                    Pos2::new(inner.left(), y),
                    Vec2::new(inner.width(), MENU_ITEM_HEIGHT),
                );
                y += MENU_ITEM_HEIGHT;
                if pointer.is_some_and(|pos| item.contains(pos)) {
                    hovered = Some(index);
                    if row.enabled {
                        ui.painter()
                            .rect_filled(item, 0.0, theme.ui_black_transparent);
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                    }
                }
                let alpha = if row.enabled { 255 } else { 128 };
                let color = Color32::from_rgba_unmultiplied(
                    theme.menu_bar_foreground.r(),
                    theme.menu_bar_foreground.g(),
                    theme.menu_bar_foreground.b(),
                    alpha,
                );
                text::paint(
                    ui.painter(),
                    Pos2::new(item.left() + MENU_PAD_X, item.center().y),
                    Align2::LEFT_CENTER,
                    &row.label,
                    text::NORMAL,
                    true,
                    color,
                );
            }

            if response.clicked()
                && let Some(index) = hovered.filter(|index| rows[*index].enabled)
            {
                return Some(rows[index].action);
            }
            None
        })
        .inner;
    DropdownResult { clicked, rect }
}
