use egui::{Align2, Key, PointerButton, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use rw_theme::{Theme, text as rw_text};

const CONTROL_HEIGHT: f32 = 24.0;
const INPUT_HEIGHT: f32 = 22.0;
const CONTROL_GAP: f32 = 4.0;
const GRAPH_MIN_HEIGHT: f32 = 20.0;
const MODE_BUTTON_WIDTH: f32 = 54.0;
const ENDPOINT_HIT_RADIUS: f32 = 10.0;
const CURVE_HIT_DISTANCE: f32 = 9.0;
const MIN_LENGTH: f64 = 1.0 / 64.0;

/// `Easing` の種類。名前は `ez-core::builtin::EASING_KINDS` と同じ。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EasingKind {
    In,
    Out,
    #[default]
    InOut,
    CircIn,
    CircOut,
    Elastic,
}

impl EasingKind {
    pub const ALL: [Self; 6] = [
        Self::In,
        Self::Out,
        Self::InOut,
        Self::CircIn,
        Self::CircOut,
        Self::Elastic,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::In => "In",
            Self::Out => "Out",
            Self::InOut => "InOut",
            Self::CircIn => "CircIn",
            Self::CircOut => "CircOut",
            Self::Elastic => "Elastic",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kind| kind.as_str() == name)
    }
}

impl From<EasingKind> for ez_curve::CurveKind {
    fn from(kind: EasingKind) -> Self {
        match kind {
            EasingKind::In => Self::In,
            EasingKind::Out => Self::Out,
            EasingKind::InOut => Self::InOut,
            EasingKind::CircIn => Self::CircIn,
            EasingKind::CircOut => Self::CircOut,
            EasingKind::Elastic => Self::Elastic,
        }
    }
}

impl From<ez_curve::CurveKind> for EasingKind {
    fn from(kind: ez_curve::CurveKind) -> Self {
        match kind {
            ez_curve::CurveKind::In => Self::In,
            ez_curve::CurveKind::Out => Self::Out,
            ez_curve::CurveKind::InOut => Self::InOut,
            ez_curve::CurveKind::CircIn => Self::CircIn,
            ez_curve::CurveKind::CircOut => Self::CircOut,
            ez_curve::CurveKind::Elastic => Self::Elastic,
        }
    }
}

/// `Easing` ブロックの引数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EasingArgs {
    pub kind: EasingKind,
    pub start: f64,
    pub length: f64,
    pub from: f64,
    pub to: f64,
    pub offset: f64,
    pub power: f64,
    pub speed: f64,
}

impl Default for EasingArgs {
    fn default() -> Self {
        Self {
            kind: EasingKind::InOut,
            start: 0.0,
            length: 1.0,
            from: 0.0,
            to: 1.0,
            offset: 0.0,
            power: 3.0,
            speed: 1.0,
        }
    }
}

impl From<EasingArgs> for ez_curve::Curve {
    fn from(args: EasingArgs) -> Self {
        Self {
            kind: args.kind.into(),
            start: args.start,
            length: args.length,
            from: args.from,
            to: args.to,
            offset: args.offset,
            power: args.power,
            speed: args.speed,
        }
    }
}

impl From<ez_curve::Curve> for EasingArgs {
    fn from(curve: ez_curve::Curve) -> Self {
        Self {
            kind: curve.kind.into(),
            start: curve.start,
            length: curve.length,
            from: curve.from,
            to: curve.to,
            offset: curve.offset,
            power: curve.power,
            speed: curve.speed,
        }
    }
}

/// 曲線の計算。`ez-curve` 側が実装し、このウィジェットは式を持たない。
///
/// `position` は `from` から `to` の単位、`velocity` は拍あたりの変化量。
pub trait CurveMath {
    fn position(&self, args: &EasingArgs, beat: f64) -> f64;
    fn velocity(&self, args: &EasingArgs, beat: f64) -> f64;

    /// 点 `(beat, value)` を通る強さ。逆算できる曲線だけ実装する。
    fn fit_power(&self, _args: &EasingArgs, _beat: f64, _value: f64) -> Option<f64> {
        None
    }
}

/// `ez-curve` の計算を使う `CurveMath`。
#[derive(Clone, Copy, Debug, Default)]
pub struct EzCurveMath;

impl CurveMath for EzCurveMath {
    fn position(&self, args: &EasingArgs, beat: f64) -> f64 {
        ez_curve::Curve::from(*args).value(beat)
    }

    fn velocity(&self, args: &EasingArgs, beat: f64) -> f64 {
        ez_curve::Curve::from(*args).velocity(beat)
    }

    fn fit_power(&self, args: &EasingArgs, beat: f64, value: f64) -> Option<f64> {
        ez_curve::Curve::from(*args).fit_power(beat, value)
    }
}

/// グラフに出すもの。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GraphMode {
    #[default]
    Position,
    Velocity,
    Both,
}

/// 数値の引数名。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveField {
    Start,
    Length,
    From,
    To,
    Offset,
    Power,
    Speed,
}

/// 曲線エディタの操作。`ValueDragged` はドラッグ途中、`ValueCommitted` は元に戻す単位。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CurveEvent {
    KindChanged {
        kind: EasingKind,
    },
    ValueDragged {
        field: CurveField,
        value: f64,
    },
    ValueCommitted {
        field: CurveField,
        value: f64,
    },
    /// Esc で取り消したドラッグ。`value` はドラッグ前の値。
    ValueCancelled {
        field: CurveField,
        value: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CurveDragTarget {
    StartPoint,
    EndPoint,
    Power,
}

#[derive(Clone, Copy, Debug)]
struct CurveDrag {
    target: CurveDragTarget,
    press: Pos2,
    original: EasingArgs,
    current: EasingArgs,
    domain: (f64, f64),
    position_range: (f64, f64),
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

/// グラフの表示方法とドラッグを保持する状態。
pub struct CurveEditorState {
    mode: GraphMode,
    drag: Option<CurveDrag>,
}

impl Default for CurveEditorState {
    fn default() -> Self {
        Self {
            mode: GraphMode::Position,
            drag: None,
        }
    }
}

impl CurveEditorState {
    pub fn mode(&self) -> GraphMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: GraphMode) {
        self.mode = mode;
    }
}

#[derive(Clone, Copy, Debug)]
struct CurveScale {
    rect: Rect,
    domain: (f64, f64),
    position_range: (f64, f64),
    velocity_range: (f64, f64),
}

impl CurveScale {
    fn x(self, beat: f64) -> f32 {
        let (start, end) = self.domain;
        let t = (beat - start) / (end - start).max(1e-12);
        self.rect.left() + t as f32 * self.rect.width()
    }

    fn beat(self, x: f32) -> f64 {
        let (start, end) = self.domain;
        let t =
            (f64::from(x) - f64::from(self.rect.left())) / f64::from(self.rect.width().max(1.0));
        start + t * (end - start)
    }

    fn y(self, value: f64, velocity: bool) -> f32 {
        let (low, high) = if velocity {
            self.velocity_range
        } else {
            self.position_range
        };
        let t = (value - low) / (high - low).max(1e-12);
        self.rect.bottom() - t as f32 * self.rect.height()
    }

    fn position_y(self, value: f64) -> f32 {
        self.y(value, false)
    }

    fn velocity_y(self, value: f64) -> f32 {
        self.y(value, true)
    }
}

/// 曲線の編集ウィジェット。
pub struct CurveEditor<'a> {
    args: EasingArgs,
    math: &'a dyn CurveMath,
    theme: &'a Theme,
    playback_beat: Option<f64>,
    height: Option<f32>,
}

impl<'a> CurveEditor<'a> {
    pub fn new(args: EasingArgs, math: &'a dyn CurveMath, theme: &'a Theme) -> Self {
        Self {
            args,
            math,
            theme,
            playback_beat: None,
            height: None,
        }
    }

    pub fn playback_beat(mut self, beat: f64) -> Self {
        self.playback_beat = Some(beat);
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    pub fn show(self, ui: &mut Ui, state: &mut CurveEditorState) -> Vec<CurveEvent> {
        let mut events = Vec::new();
        let width = ui.available_width().max(1.0);
        let height = self.height.unwrap_or(270.0).min(ui.available_height());
        let mode_width = MODE_BUTTON_WIDTH * 3.0 + 6.0;
        let kind_width = ((width - mode_width - 24.0) / 6.0 - 3.0).clamp(22.0, 44.0);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for kind in EasingKind::ALL {
                if kind_button(
                    ui,
                    kind,
                    self.args.kind == kind,
                    self.theme,
                    kind_width,
                    CONTROL_HEIGHT,
                ) {
                    events.push(CurveEvent::KindChanged { kind });
                }
            }
            ui.add_space(5.0);
            for (mode, label) in [
                (GraphMode::Position, "Position"),
                (GraphMode::Velocity, "Velocity"),
                (GraphMode::Both, "Both"),
            ] {
                if mode_button(ui, label, state.mode == mode, self.theme) {
                    state.mode = mode;
                }
            }
        });
        ui.add_space(CONTROL_GAP);

        let graph_height = (height - CONTROL_HEIGHT - INPUT_HEIGHT - CONTROL_GAP * 2.0)
            .max(GRAPH_MIN_HEIGHT.min(height));
        // ドラッグ部品の割り当てでEscが消費される前に読み切っておく。
        let escape = ui.input(|i| i.key_pressed(Key::Escape));
        let (graph_rect, response) =
            ui.allocate_exact_size(vec2(width, graph_height), Sense::click_and_drag());

        process_curve_input(
            ui,
            state,
            graph_rect,
            &response,
            escape,
            self.args,
            self.math,
            &mut events,
        );

        let displayed = state.drag.map_or(self.args, |drag| drag.current);
        let scale = if let Some(drag) = state.drag {
            CurveScale {
                rect: graph_rect,
                domain: drag.domain,
                position_range: drag.position_range,
                velocity_range: velocity_range(self.math, &displayed, drag.domain),
            }
        } else {
            make_scale(self.math, &displayed, graph_rect)
        };
        paint_curve_graph(
            ui,
            graph_rect,
            scale,
            &displayed,
            self.math,
            state.mode,
            self.playback_beat,
            self.theme,
        );

        ui.add_space(CONTROL_GAP);
        // 数字欄もグラフと同じ吸着にし、Alt のときは吸着せず丸める。
        let disable_snap = ui.input(|input| input.modifiers.alt);
        let mut fields = vec![
            ("Start", displayed.start, CurveField::Start),
            ("Length", displayed.length, CurveField::Length),
            ("From", displayed.from, CurveField::From),
            ("To", displayed.to, CurveField::To),
            ("Offset", displayed.offset, CurveField::Offset),
            ("Power", displayed.power, CurveField::Power),
        ];
        if displayed.kind == EasingKind::Elastic {
            fields.push(("Speed", displayed.speed, CurveField::Speed));
        }
        let input_width =
            ((width - 3.0 * (fields.len() as f32 - 1.0)) / fields.len() as f32).clamp(28.0, 72.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for (label, value, field) in fields {
                number_input(
                    ui,
                    label,
                    value,
                    field,
                    0.1,
                    input_width,
                    disable_snap,
                    &displayed,
                    &mut events,
                    self.theme,
                );
            }
        });
        events
    }
}

fn kind_button(
    ui: &mut Ui,
    kind: EasingKind,
    selected: bool,
    theme: &Theme,
    width: f32,
    height: f32,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let fill = if selected {
        theme.looks_transparent
    } else if response.hovered() {
        theme.ui_tertiary
    } else {
        theme.input_background
    };
    let stroke_color = if selected {
        theme.looks_secondary
    } else {
        theme.ui_black_transparent
    };
    ui.painter().rect(
        rect,
        4.0,
        fill,
        Stroke::new(if selected { 1.5 } else { 1.0 }, stroke_color),
        egui::StrokeKind::Inside,
    );
    let curve_rect = Rect::from_min_max(rect.min + vec2(4.0, 3.0), rect.max - vec2(4.0, 11.0));
    let mut points = Vec::new();
    for index in 0..=16 {
        let t = index as f64 / 16.0;
        let value = icon_value(kind, t).clamp(0.0, 1.0);
        points.push(pos2(
            curve_rect.left() + t as f32 * curve_rect.width(),
            curve_rect.bottom() - value as f32 * curve_rect.height(),
        ));
    }
    ui.painter()
        .line(points, Stroke::new(1.4, theme.looks_secondary));
    rw_text::paint_aligned(
        ui.painter(),
        pos2(rect.center().x, rect.bottom() - 5.0),
        Align2::CENTER_CENTER,
        kind.as_str(),
        rw_text::TextStyle::gui(8.0),
        theme.text_primary,
    );
    response.clicked()
}

fn mode_button(ui: &mut Ui, label: &str, selected: bool, theme: &Theme) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(vec2(MODE_BUTTON_WIDTH, CONTROL_HEIGHT), Sense::click());
    let fill = if selected {
        theme.looks_transparent
    } else if response.hovered() {
        theme.ui_tertiary
    } else {
        theme.input_background
    };
    ui.painter().rect(
        rect,
        4.0,
        fill,
        Stroke::new(
            if selected { 1.5 } else { 1.0 },
            if selected {
                theme.looks_secondary
            } else {
                theme.ui_black_transparent
            },
        ),
        egui::StrokeKind::Inside,
    );
    rw_text::paint_aligned(
        ui.painter(),
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        rw_text::TextStyle::gui(10.0),
        theme.text_primary,
    );
    response.clicked()
}

fn icon_value(kind: EasingKind, t: f64) -> f64 {
    match kind {
        EasingKind::In => t.powi(3),
        EasingKind::Out => 1.0 - (1.0 - t).powi(3),
        EasingKind::InOut => {
            if t < 0.5 {
                4.0 * t.powi(3)
            } else {
                1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
            }
        }
        EasingKind::CircIn => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
        EasingKind::CircOut => (1.0 - (1.0 - t).powi(2)).max(0.0).sqrt(),
        EasingKind::Elastic => 1.0 - (t * 5.0 * std::f64::consts::PI).cos() * (1.0 - t),
    }
}

/// 拍はタイムラインの帯と同じ吸着。吸着を外したときは小数3桁に丸める。
fn snap_or_round_beat(beat: f64, disable_snap: bool) -> f64 {
    if disable_snap {
        (beat * 1000.0).round() / 1000.0
    } else {
        crate::timeline::snap_beat(beat)
    }
}

/// 縦の値などは画面の細かさに合わせて小数2桁に丸める。
fn round_value(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// 数字欄の入力を、欄の種類に応じた丸めと吸着に通す。
/// 拍の欄は表示上の拍（`start + offset` 起点）で吸着する。
fn numeric_value(field: CurveField, edited: f64, args: &EasingArgs, disable_snap: bool) -> f64 {
    match field {
        CurveField::Start => snap_or_round_beat(edited + args.offset, disable_snap) - args.offset,
        CurveField::Length => {
            let base = args.start + args.offset;
            (snap_or_round_beat(base + edited, disable_snap) - base).max(MIN_LENGTH)
        }
        CurveField::Offset => snap_or_round_beat(args.start + edited, disable_snap) - args.start,
        CurveField::From | CurveField::To | CurveField::Power | CurveField::Speed => {
            round_value(edited)
        }
    }
}

fn field_decimals(field: CurveField) -> usize {
    match field {
        CurveField::Start | CurveField::Length | CurveField::Offset => 3,
        CurveField::From | CurveField::To | CurveField::Power | CurveField::Speed => 2,
    }
}

#[allow(clippy::too_many_arguments)]
fn number_input(
    ui: &mut Ui,
    label: &'static str,
    value: f64,
    field: CurveField,
    speed: f64,
    width: f32,
    disable_snap: bool,
    args: &EasingArgs,
    events: &mut Vec<CurveEvent>,
    theme: &Theme,
) {
    let mut edited = value;
    // `DragValue` の文字はWebで別のフォントになる。入力中のほかは透明にし、上から描く。
    let editing_id = egui::Id::unique(("curve-number", label));
    let editing = ui.data(|data| data.get_temp::<bool>(editing_id) == Some(true));
    let frame = ui.painter().add(egui::Shape::Noop);
    let response = ui
        .scope(|ui| {
            if !editing {
                ui.visuals_mut().override_text_color = Some(egui::Color32::TRANSPARENT);
            }
            ui.add_sized(
                vec2(width, INPUT_HEIGHT),
                egui::DragValue::new(&mut edited)
                    .speed(speed)
                    .max_decimals(field_decimals(field)),
            )
        })
        .inner;
    let focused = response.has_focus();
    ui.data_mut(|data| data.insert_temp(editing_id, focused));
    let rect = response.rect;
    ui.painter().set(
        frame,
        egui::Shape::Rect(egui::epaint::RectShape::new(
            rect,
            4.0,
            theme.input_background,
            Stroke::new(
                1.0,
                if focused || response.hovered() {
                    theme.looks_secondary
                } else {
                    theme.ui_black_transparent
                },
            ),
            egui::StrokeKind::Inside,
        )),
    );
    if !editing {
        let shown = format!("{:.*}", field_decimals(field), edited);
        let shown = if shown.contains('.') {
            shown.trim_end_matches('0').trim_end_matches('.')
        } else {
            &shown
        };
        rw_text::paint_aligned(
            ui.painter(),
            rect.center(),
            Align2::CENTER_CENTER,
            format!("{label} {shown}"),
            rw_text::TextStyle::gui(10.0),
            theme.text_primary,
        );
    }
    let edited = numeric_value(field, edited, args, disable_snap);
    if response.changed() {
        if response.dragged() {
            events.push(CurveEvent::ValueDragged {
                field,
                value: edited,
            });
        } else if !response.drag_stopped() {
            events.push(CurveEvent::ValueCommitted {
                field,
                value: edited,
            });
        }
    }
    if response.drag_stopped() {
        events.push(CurveEvent::ValueCommitted {
            field,
            value: edited,
        });
    }
}

#[expect(clippy::too_many_arguments)]
fn process_curve_input(
    ui: &Ui,
    state: &mut CurveEditorState,
    rect: Rect,
    response: &egui::Response,
    escape: bool,
    args: EasingArgs,
    math: &dyn CurveMath,
    events: &mut Vec<CurveEvent>,
) {
    let (pointer, pressed, released, down) = ui.input(|i| {
        (
            i.pointer.interact_pos(),
            i.pointer.button_pressed(PointerButton::Primary),
            i.pointer.button_released(PointerButton::Primary),
            i.pointer.button_down(PointerButton::Primary),
        )
    });

    // Escはeguiのドラッグ取り消しとして消費されることがある。押下の消失やドラッグの停止で気づく。
    // ドラッグIDの不一致は、eguiのドラッグ開始前にも起きるため取り消しにはしない。
    let drag_cancelled = state.drag.is_some() && !released && (!down || response.drag_stopped());
    if (escape || drag_cancelled)
        && let Some(drag) = state.drag.take()
    {
        for field in drag_fields(drag.target) {
            let before = field_value(&drag.original, *field);
            let now = field_value(&drag.current, *field);
            if different(before, now) {
                events.push(CurveEvent::ValueCancelled {
                    field: *field,
                    value: before,
                });
            }
        }
    }

    // 自分が押されたときだけ始める。外へ出たドラッグは state.drag が続ける。
    let own_press = pressed
        && (ui.ctx().dragged_id() == Some(response.id)
            || response.drag_started()
            || response.is_pointer_button_down_on());
    if own_press
        && state.drag.is_none()
        && let Some(pos) = pointer
        && rect.contains(pos)
    {
        let scale = make_scale(math, &args, rect);
        if let Some(target) = hit_curve(pos, &args, scale, math, state.mode) {
            state.drag = Some(CurveDrag {
                target,
                press: pos,
                original: args,
                current: args,
                domain: scale.domain,
                position_range: scale.position_range,
                left: rect.left(),
                top: rect.top(),
                width: rect.width().max(1.0),
                height: rect.height().max(1.0),
            });
        }
    }

    if down && let Some(pos) = pointer {
        let disable_snap = ui.input(|input| input.modifiers.alt);
        update_curve_drag(state, pos, math, disable_snap, events);
    }

    if released && let Some(drag) = state.drag.take() {
        for field in drag_fields(drag.target) {
            let before = field_value(&drag.original, *field);
            let now = field_value(&drag.current, *field);
            if different(before, now) {
                events.push(CurveEvent::ValueCommitted {
                    field: *field,
                    value: now,
                });
            }
        }
    }
}

fn different(a: f64, b: f64) -> bool {
    (a - b).abs() > 1e-9
}

fn drag_fields(target: CurveDragTarget) -> &'static [CurveField] {
    match target {
        CurveDragTarget::StartPoint => &[CurveField::Start, CurveField::From],
        CurveDragTarget::EndPoint => &[CurveField::Length, CurveField::To],
        CurveDragTarget::Power => &[CurveField::Power],
    }
}

fn field_value(args: &EasingArgs, field: CurveField) -> f64 {
    match field {
        CurveField::Start => args.start,
        CurveField::Length => args.length,
        CurveField::From => args.from,
        CurveField::To => args.to,
        CurveField::Offset => args.offset,
        CurveField::Power => args.power,
        CurveField::Speed => args.speed,
    }
}

/// 端の点のドラッグ。拍は表示上の位置で吸着し、縦の値は丸める。
/// 押下位置からの差分で計算するため、丸めた値で点が震えない。
fn endpoint_dragged(
    original: &EasingArgs,
    target: CurveDragTarget,
    beat_delta: f64,
    value_delta: f64,
    disable_snap: bool,
) -> EasingArgs {
    let mut current = *original;
    let base = original.start + original.offset;
    match target {
        CurveDragTarget::StartPoint => {
            current.start = snap_or_round_beat(base + beat_delta, disable_snap) - original.offset;
            current.from = round_value(original.from + value_delta);
        }
        CurveDragTarget::EndPoint => {
            let end = snap_or_round_beat(base + original.length + beat_delta, disable_snap);
            current.length = (end - base).max(MIN_LENGTH);
            current.to = round_value(original.to + value_delta);
        }
        CurveDragTarget::Power => {}
    }
    current
}

fn update_curve_drag(
    state: &mut CurveEditorState,
    pos: Pos2,
    math: &dyn CurveMath,
    disable_snap: bool,
    events: &mut Vec<CurveEvent>,
) {
    let Some(drag) = state.drag.as_mut() else {
        return;
    };
    let before = drag.current;
    let domain_len = (drag.domain.1 - drag.domain.0).max(1e-12);
    let beat_delta = f64::from(pos.x - drag.press.x) / f64::from(drag.width) * domain_len;
    let value_len = (drag.position_range.1 - drag.position_range.0).max(1e-12);
    let value_delta = -f64::from(pos.y - drag.press.y) / f64::from(drag.height) * value_len;
    match drag.target {
        CurveDragTarget::StartPoint | CurveDragTarget::EndPoint => {
            drag.current = endpoint_dragged(
                &drag.original,
                drag.target,
                beat_delta,
                value_delta,
                disable_snap,
            );
        }
        CurveDragTarget::Power => {
            let domain_len = (drag.domain.1 - drag.domain.0).max(1e-12);
            let beat =
                drag.domain.0 + f64::from(pos.x - drag.left) / f64::from(drag.width) * domain_len;
            let range_len = (drag.position_range.1 - drag.position_range.0).max(1e-12);
            let value = drag.position_range.1
                - f64::from(pos.y - drag.top) / f64::from(drag.height) * range_len;
            let args = drag.current;
            let fitted = math.fit_power(&args, beat, value);
            let fallback = (drag.original.power - f64::from(pos.y - drag.press.y) / 40.0).max(0.01);
            drag.current.power = round_value(fitted.unwrap_or(fallback));
        }
    }
    let target = drag.target;
    let current = drag.current;
    for field in drag_fields(target) {
        let old = field_value(&before, *field);
        let new = field_value(&current, *field);
        if different(old, new) {
            events.push(CurveEvent::ValueDragged {
                field: *field,
                value: new,
            });
        }
    }
}

fn hit_curve(
    pos: Pos2,
    args: &EasingArgs,
    scale: CurveScale,
    math: &dyn CurveMath,
    mode: GraphMode,
) -> Option<CurveDragTarget> {
    let start = args.start + args.offset;
    let end = start + args.length;
    let start_pos = pos2(scale.x(start), scale.position_y(args.from));
    let end_pos = pos2(scale.x(end), scale.position_y(args.to));
    if (pos - start_pos).length() <= ENDPOINT_HIT_RADIUS {
        return Some(CurveDragTarget::StartPoint);
    }
    if (pos - end_pos).length() <= ENDPOINT_HIT_RADIUS {
        return Some(CurveDragTarget::EndPoint);
    }

    let beat = scale.beat(pos.x);
    if mode != GraphMode::Velocity {
        let y = scale.position_y(math.position(args, beat));
        if (y - pos.y).abs() <= CURVE_HIT_DISTANCE {
            return Some(CurveDragTarget::Power);
        }
    }
    if mode != GraphMode::Position {
        let y = scale.velocity_y(math.velocity(args, beat));
        if (y - pos.y).abs() <= CURVE_HIT_DISTANCE {
            return Some(CurveDragTarget::Power);
        }
    }
    None
}

fn curve_domain(args: &EasingArgs) -> (f64, f64) {
    let start = args.start + args.offset;
    let end = start + args.length;
    let low = start.min(end);
    let high = start.max(end);
    let span = (high - low).max(1.0);
    (low - span * 0.18, high + span * 0.18)
}

fn make_scale(math: &dyn CurveMath, args: &EasingArgs, rect: Rect) -> CurveScale {
    let domain = curve_domain(args);
    CurveScale {
        rect,
        domain,
        position_range: position_range(math, args, domain),
        velocity_range: velocity_range(math, args, domain),
    }
}

fn position_range(math: &dyn CurveMath, args: &EasingArgs, domain: (f64, f64)) -> (f64, f64) {
    sampled_range(math, args, domain, false, &[args.from, args.to])
}

fn velocity_range(math: &dyn CurveMath, args: &EasingArgs, domain: (f64, f64)) -> (f64, f64) {
    sampled_range(math, args, domain, true, &[0.0])
}

fn sampled_range(
    math: &dyn CurveMath,
    args: &EasingArgs,
    domain: (f64, f64),
    velocity: bool,
    extra: &[f64],
) -> (f64, f64) {
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for value in extra {
        if value.is_finite() {
            low = low.min(*value);
            high = high.max(*value);
        }
    }
    for index in 0..=48 {
        let t = index as f64 / 48.0;
        let beat = domain.0 + (domain.1 - domain.0) * t;
        let value = if velocity {
            math.velocity(args, beat)
        } else {
            math.position(args, beat)
        };
        if value.is_finite() {
            low = low.min(value);
            high = high.max(value);
        }
    }
    if !low.is_finite() || !high.is_finite() {
        return (-1.0, 1.0);
    }
    let span = (high - low).max(1e-6);
    let padding = span * 0.12;
    (low - padding, high + padding)
}

#[expect(clippy::too_many_arguments)]
fn paint_curve_graph(
    ui: &Ui,
    rect: Rect,
    scale: CurveScale,
    args: &EasingArgs,
    math: &dyn CurveMath,
    mode: GraphMode,
    playback_beat: Option<f64>,
    theme: &Theme,
) {
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        4.0,
        theme.input_background,
        Stroke::new(1.0, theme.ui_black_transparent),
        egui::StrokeKind::Inside,
    );
    paint_grid(&painter, scale, theme);
    paint_small_ticks(&painter, scale, args, mode, theme);

    if mode != GraphMode::Velocity {
        let points = curve_points(math, args, scale, false);
        painter.line(points, Stroke::new(1.8, theme.looks_secondary));
    }
    if mode != GraphMode::Position {
        let points = curve_points(math, args, scale, true);
        painter.line(points, Stroke::new(1.4, theme.control_primary));
    }

    let start = args.start + args.offset;
    let end = start + args.length;
    for x in [scale.x(start), scale.x(end)] {
        painter.line_segment(
            [pos2(x, rect.top()), pos2(x, rect.bottom())],
            Stroke::new(1.0, theme.ui_black_transparent),
        );
    }
    for (x, value) in [(scale.x(start), args.from), (scale.x(end), args.to)] {
        painter.circle(
            pos2(x, scale.position_y(value)),
            5.0,
            theme.input_background,
            Stroke::new(2.0, theme.looks_secondary),
        );
    }

    if let Some(beat) = playback_beat {
        let x = scale.x(beat);
        if x >= rect.left() && x <= rect.right() {
            let velocity = mode == GraphMode::Velocity;
            let value = if velocity {
                math.velocity(args, beat)
            } else {
                math.position(args, beat)
            };
            let y = scale.y(value, velocity);
            painter.line_segment(
                [pos2(x, rect.top()), pos2(x, rect.bottom())],
                Stroke::new(1.0, theme.motion_primary.gamma_multiply(0.55)),
            );
            painter.circle_filled(pos2(x, y), 4.0, theme.motion_primary);
            rw_text::paint_aligned(
                &painter,
                pos2(
                    (x + 6.0).min(rect.right() - 34.0),
                    (y - 8.0).max(rect.top() + 8.0),
                ),
                Align2::LEFT_CENTER,
                format!("{value:.3}"),
                rw_text::TextStyle::gui(10.0),
                theme.text_primary,
            );
        }
    }
}

fn paint_small_ticks(
    painter: &egui::Painter,
    scale: CurveScale,
    args: &EasingArgs,
    mode: GraphMode,
    theme: &Theme,
) {
    let rect = scale.rect;
    let font = rw_text::TextStyle::gui(8.0);
    let color = theme.text_primary_transparent;
    let velocity = mode == GraphMode::Velocity;
    for (value, label) in [(0.0, "0"), (1.0, "1")] {
        let y = scale.y(value, velocity);
        if y < rect.top() + 3.0 || y > rect.bottom() - 3.0 {
            continue;
        }
        painter.line_segment(
            [pos2(rect.left(), y), pos2(rect.left() + 5.0, y)],
            Stroke::new(1.0, color),
        );
        rw_text::paint_aligned(
            painter,
            pos2(rect.left() + 7.0, y),
            Align2::LEFT_CENTER,
            label,
            font,
            color,
        );
    }

    let start = args.start + args.offset;
    let end = start + args.length;
    for (beat, align, x) in [
        (start, Align2::LEFT_BOTTOM, scale.x(start) + 3.0),
        (end, Align2::RIGHT_BOTTOM, scale.x(end) - 3.0),
    ] {
        painter.line_segment(
            [
                pos2(scale.x(beat), rect.bottom() - 5.0),
                pos2(scale.x(beat), rect.bottom()),
            ],
            Stroke::new(1.0, color),
        );
        rw_text::paint_aligned(
            painter,
            pos2(
                x.clamp(rect.left() + 3.0, rect.right() - 3.0),
                rect.bottom() - 2.0,
            ),
            align,
            compact_number(beat),
            font,
            color,
        );
    }
}

fn compact_number(value: f64) -> String {
    let mut text = format!("{value:.2}");
    while text.contains('.') && text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

fn paint_grid(painter: &egui::Painter, scale: CurveScale, theme: &Theme) {
    let rect = scale.rect;
    for index in 1..4 {
        let y = rect.top() + rect.height() * index as f32 / 4.0;
        painter.line_segment(
            [pos2(rect.left(), y), pos2(rect.right(), y)],
            Stroke::new(1.0, theme.ui_black_transparent.gamma_multiply(0.45)),
        );
    }
    let pixels_per_beat = f64::from(rect.width()) / (scale.domain.1 - scale.domain.0).max(1e-12);
    let mut step = 1.0;
    while step * pixels_per_beat < 28.0 {
        step *= 2.0;
    }
    let first = (scale.domain.0 / step).ceil() as i64;
    let last = (scale.domain.1 / step).floor() as i64;
    for index in first..=last {
        let x = scale.x(index as f64 * step);
        painter.line_segment(
            [pos2(x, rect.top()), pos2(x, rect.bottom())],
            Stroke::new(1.0, theme.ui_black_transparent.gamma_multiply(0.35)),
        );
    }
}

fn curve_points(
    math: &dyn CurveMath,
    args: &EasingArgs,
    scale: CurveScale,
    velocity: bool,
) -> Vec<Pos2> {
    let count = (scale.rect.width() as usize).clamp(32, 512);
    let mut points = Vec::with_capacity(count + 1);
    for index in 0..=count {
        let t = index as f64 / count as f64;
        let beat = scale.domain.0 + (scale.domain.1 - scale.domain.0) * t;
        let value = if velocity {
            math.velocity(args, beat)
        } else {
            math.position(args, beat)
        };
        if value.is_finite() {
            points.push(pos2(scale.x(beat), scale.y(value, velocity)));
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn beat_snaps_like_timeline_and_rounds_when_snap_is_off() {
        assert!(close(snap_or_round_beat(2.24, false), 2.25));
        assert!(close(snap_or_round_beat(2.34, false), 2.0 + 1.0 / 3.0));
        assert!(close(snap_or_round_beat(8.471_581_569_115_816, false), 8.5));
        assert!(close(
            snap_or_round_beat(8.471_581_569_115_816, true),
            8.472
        ));
        assert!(close(round_value(8.471_581_569_115_816), 8.47));
        assert!(close(round_value(-1.234), -1.23));
    }

    #[test]
    fn endpoint_drag_snaps_displayed_beat_and_rounds_value() {
        let original = EasingArgs {
            start: 1.0,
            length: 2.0,
            from: 0.0,
            to: 1.0,
            offset: 0.25,
            power: 3.0,
            speed: 1.0,
            ..Default::default()
        };
        // 表示上の開始は 1.25。+0.31 で 1.56 になり、吸着で 1.5 へ寄る。
        let moved = endpoint_dragged(&original, CurveDragTarget::StartPoint, 0.31, 0.456, false);
        assert!(close(moved.start, 1.25));
        assert!(close(moved.from, 0.46));
        // Alt では吸着せず小数3桁に丸める。
        let moved = endpoint_dragged(&original, CurveDragTarget::StartPoint, 0.3116, 0.454, true);
        assert!(close(moved.start, 1.312));
        assert!(close(moved.from, 0.45));
        // 終端は表示上の終端 3.25 を起点に吸着する。
        let moved = endpoint_dragged(&original, CurveDragTarget::EndPoint, 0.4, -0.006, false);
        assert!(close(moved.start + moved.offset + moved.length, 11.0 / 3.0));
        assert!(close(moved.to, 0.99));
    }

    #[test]
    fn numeric_fields_use_the_same_rounding_as_the_graph() {
        let args = EasingArgs {
            start: 1.0,
            offset: 0.25,
            length: 2.0,
            ..Default::default()
        };
        // Start は表示上の拍で吸着する。
        assert!(close(
            numeric_value(CurveField::Start, 1.31, &args, false),
            1.25
        ));
        assert!(close(
            numeric_value(CurveField::Start, 1.3116, &args, true),
            1.312
        ));
        // Length は終端の拍で吸着する。
        assert!(close(
            numeric_value(CurveField::Length, 2.4, &args, false),
            11.0 / 3.0 - 1.25
        ));
        assert!(close(
            numeric_value(CurveField::From, 8.471_581, &args, false),
            8.47
        ));
        assert!(close(
            numeric_value(CurveField::Power, 3.456, &args, false),
            3.46
        ));
    }
}
