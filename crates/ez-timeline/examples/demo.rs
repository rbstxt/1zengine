use ez_core::project::{BlockId, Lyric, Section};
use ez_timeline::{
    CurveEditor, CurveEditorState, CurveEvent, CurveField, EasingArgs, EzCurveMath, Timeline,
    TimelineEvent, TimelineInput, TimelineState, Track, TrackId,
};
use rw_theme::Theme;

struct Demo {
    theme: Theme,
    timeline_state: TimelineState,
    curve_state: CurveEditorState,
    tracks: Vec<Track>,
    args: EasingArgs,
    sections: Vec<Section>,
    lyrics: Vec<Lyric>,
    sync: Vec<f64>,
    wave_left: Vec<(f32, f32)>,
    wave_right: Vec<(f32, f32)>,
    playback: f64,
    playing: bool,
    pending: Option<TrackId>,
}

impl Default for Demo {
    fn default() -> Self {
        let mut wave_left = Vec::new();
        let mut wave_right = Vec::new();
        for index in 0..720 {
            let x = index as f32;
            let envelope = (x / 720.0 * std::f32::consts::PI).sin();
            let a = (x * 0.13).sin() * 0.55 * envelope;
            let b = (x * 0.041).cos() * 0.35 * envelope;
            wave_left.push(((a - b - 0.12).max(-1.0), (a + b + 0.12).min(1.0)));
            wave_right.push(((a * 0.7 - b - 0.1).max(-1.0), (a * 0.7 + b + 0.1).min(1.0)));
        }
        let id = TrackId {
            block: BlockId(1),
            param: 1,
        };
        Self {
            theme: Theme::default(),
            timeline_state: TimelineState::default(),
            curve_state: CurveEditorState::default(),
            tracks: vec![
                Track {
                    id,
                    label: "Easing start/length".into(),
                    group: None,
                    color: egui::Color32::from_rgb(255, 76, 76),
                    start: 4.0,
                    end: 8.0,
                    has_range: true,
                    expression_range: false,
                    editable: true,
                    selected: true,
                    faint: false,
                },
                Track {
                    id: TrackId {
                        block: BlockId(2),
                        param: 1,
                    },
                    label: "Another range".into(),
                    group: None,
                    color: egui::Color32::from_rgb(76, 151, 255),
                    start: 10.0,
                    end: 13.5,
                    has_range: true,
                    expression_range: false,
                    editable: true,
                    selected: false,
                    faint: true,
                },
            ],
            args: EasingArgs {
                start: 4.0,
                length: 4.0,
                ..Default::default()
            },
            sections: vec![
                Section {
                    name: "Aメロ".into(),
                    start: 0.0,
                    end: 8.0,
                    fps: Some(30.0),
                },
                Section {
                    name: "サビ".into(),
                    start: 8.0,
                    end: 16.0,
                    fps: Some(30.0),
                },
            ],
            lyrics: vec![
                Lyric {
                    beat: 4.0,
                    costume: "あ".into(),
                },
                Lyric {
                    beat: 8.0,
                    costume: "い".into(),
                },
            ],
            sync: vec![2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0],
            wave_left,
            wave_right,
            playback: 0.0,
            playing: false,
            pending: None,
        }
    }
}

impl Demo {
    fn apply_timeline_event(&mut self, event: TimelineEvent) {
        match event {
            TimelineEvent::Seek { beat } => self.playback = beat,
            TimelineEvent::TrackSelected { id } => {
                for track in &mut self.tracks {
                    track.selected = track.id == id;
                }
            }
            TimelineEvent::TrackDragged { id, start, end }
            | TimelineEvent::TrackCommitted { id, start, end }
            | TimelineEvent::TrackCancelled { id, start, end } => {
                if let Some(track) = self.tracks.iter_mut().find(|track| track.id == id) {
                    track.start = start;
                    track.end = end;
                }
                if id == self.tracks[0].id {
                    self.args.start = start;
                    self.args.length = (end - start).max(1.0 / 64.0);
                }
            }
            TimelineEvent::RangeCreated { id, start, end } => {
                self.tracks.push(Track {
                    id,
                    label: "New range".into(),
                    group: None,
                    color: egui::Color32::from_rgb(15, 189, 140),
                    start,
                    end,
                    has_range: true,
                    expression_range: false,
                    editable: true,
                    selected: true,
                    faint: false,
                });
                self.pending = None;
            }
        }
    }

    fn apply_curve_event(&mut self, event: CurveEvent) {
        match event {
            CurveEvent::KindChanged { kind } => self.args.kind = kind,
            CurveEvent::ValueDragged { field, value }
            | CurveEvent::ValueCommitted { field, value }
            | CurveEvent::ValueCancelled { field, value } => match field {
                CurveField::Start => self.args.start = value,
                CurveField::Length => self.args.length = value,
                CurveField::From => self.args.from = value,
                CurveField::To => self.args.to = value,
                CurveField::Offset => self.args.offset = value,
                CurveField::Power => self.args.power = value,
                CurveField::Speed => self.args.speed = value,
            },
        }
    }
}

impl eframe::App for Demo {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui.horizontal(|ui| {
            if ui
                .button(if self.playing { "Stop" } else { "Play" })
                .clicked()
            {
                self.playing = !self.playing;
            }
            if ui.button("Create range").clicked() {
                self.pending = Some(TrackId {
                    block: BlockId(100),
                    param: 1,
                });
            }
            ui.label(format!("{:.2} beats", self.playback));
        });
        ui.separator();

        let curve_math = EzCurveMath;
        let curve_events = CurveEditor::new(self.args, &curve_math, &self.theme)
            .playback_beat(self.playback)
            .height(250.0)
            .show(ui, &mut self.curve_state);
        for event in curve_events {
            self.apply_curve_event(event);
        }
        ui.separator();

        let channels = [self.wave_left.as_slice(), self.wave_right.as_slice()];
        let mut input = TimelineInput::new(16.0, &self.tracks);
        input.sections = &self.sections;
        input.lyrics = &self.lyrics;
        input.sync = &self.sync;
        input.waveform = &channels;
        input.playback_beat = self.playback;
        input.playing = self.playing;
        input.pending = self.pending;
        let height = ui.available_height();
        let timeline_events = Timeline::new(input, &self.theme)
            .height(height)
            .show(ui, &mut self.timeline_state);
        for event in timeline_events {
            self.apply_timeline_event(event);
        }

        if self.playing {
            self.playback += 4.0 / 60.0;
            if self.playback > 16.0 {
                self.playback = 0.0;
            }
            ui.ctx().request_repaint();
        }
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions::default();
    eframe::run_native(
        "ez-timeline demo",
        options,
        Box::new(|cc| {
            Theme::default().install(&cc.egui_ctx);
            Ok(Box::new(Demo::default()))
        }),
    )
}
