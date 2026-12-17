//! 再生位置。時計は外から渡すので、音があれば音の位置を正にできる。

use ez_core::Timeline;

/// [`Transport::tick`] に渡す時計。
pub trait Clock {
    /// 単調に増える時刻（秒）。
    fn now(&self) -> f64;

    /// 曲が鳴っているときの再生位置（秒）。値があれば、壁時計より優先する。
    fn audio_position(&self) -> Option<f64> {
        None
    }
}

pub const MIN_SPEED: f64 = 0.1;
pub const MAX_SPEED: f64 = 4.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Transport {
    seconds: f64,
    playing: bool,
    speed: f64,
    /// 秒。`start < end`。
    loop_range: Option<(f64, f64)>,
    last_now: Option<f64>,
    /// 音の側に伝える、飛んだ先。
    seek_request: Option<f64>,
}

impl Default for Transport {
    fn default() -> Self {
        Self {
            seconds: 0.0,
            playing: false,
            speed: 1.0,
            loop_range: None,
            last_now: None,
            seek_request: None,
        }
    }
}

impl Transport {
    pub fn seconds(&self) -> f64 {
        self.seconds
    }

    pub fn beat(&self, timeline: &Timeline) -> f64 {
        timeline.seconds_to_beat(self.seconds)
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    pub fn loop_range(&self) -> Option<(f64, f64)> {
        self.loop_range
    }

    pub fn play(&mut self) {
        self.playing = true;
        self.last_now = None;
    }

    pub fn pause(&mut self) {
        self.playing = false;
        self.last_now = None;
    }

    /// その場で止める。先頭へ戻すかどうかは呼び出し側が決める。
    pub fn stop(&mut self) {
        self.pause();
    }

    /// 再生中なら止め、止まっていれば再生する。終わりの位置なら先頭から始める。
    pub fn toggle(&mut self, end_seconds: f64) {
        if self.playing {
            self.pause();
        } else {
            if self.seconds >= end_seconds {
                self.seek(0.0);
            }
            self.play();
        }
    }

    pub fn seek(&mut self, seconds: f64) {
        let seconds = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };
        self.seconds = seconds;
        self.seek_request = Some(seconds);
    }

    pub fn set_speed(&mut self, speed: f64) {
        if speed.is_finite() {
            self.speed = speed.clamp(MIN_SPEED, MAX_SPEED);
        }
    }

    /// `start < end` でなければ解除する。
    pub fn set_loop_range(&mut self, range: Option<(f64, f64)>) {
        self.loop_range = range.filter(|&(start, end)| {
            start.is_finite() && end.is_finite() && (0.0..end).contains(&start)
        });
    }

    /// 音を動かす側が、シークの要求を受け取る。
    pub fn take_seek_request(&mut self) -> Option<f64> {
        self.seek_request.take()
    }

    /// 時計を進める。`end_seconds` に着いたら止まる。ループ範囲があればその中で繰り返す。
    pub fn tick(&mut self, clock: &dyn Clock, end_seconds: f64) {
        if !self.playing {
            self.last_now = None;
            return;
        }
        let now = clock.now();
        let elapsed = self.last_now.map_or(0.0, |last| (now - last).max(0.0));
        self.last_now = Some(now);

        self.seconds = match clock.audio_position() {
            Some(audio) => audio.max(0.0),
            None => self.seconds + elapsed * self.speed,
        };

        if let Some((start, end)) = self.loop_range
            && self.seconds >= end
        {
            self.seconds = start + (self.seconds - start) % (end - start);
            self.seek_request = Some(self.seconds);
        } else if self.seconds >= end_seconds {
            self.seconds = end_seconds;
            self.pause();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    struct Fake {
        now: Cell<f64>,
        audio: Cell<Option<f64>>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                now: Cell::new(100.0),
                audio: Cell::new(None),
            }
        }

        fn advance(&self, seconds: f64) {
            self.now.set(self.now.get() + seconds);
        }
    }

    impl Clock for Fake {
        fn now(&self) -> f64 {
            self.now.get()
        }

        fn audio_position(&self) -> Option<f64> {
            self.audio.get()
        }
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    fn timeline(bpm: f64, offset: f64) -> Timeline {
        Timeline {
            bpm,
            offset,
            end: 16.0,
            music: None,
            sync: Vec::new(),
            sections: Vec::new(),
            lyrics: Vec::new(),
        }
    }

    #[test]
    fn advances_with_the_wall_clock_and_speed() {
        let clock = Fake::new();
        let mut transport = Transport::default();
        transport.play();
        transport.tick(&clock, 60.0);
        assert_close(transport.seconds(), 0.0);

        clock.advance(1.5);
        transport.tick(&clock, 60.0);
        assert_close(transport.seconds(), 1.5);

        transport.set_speed(2.0);
        clock.advance(1.0);
        transport.tick(&clock, 60.0);
        assert_close(transport.seconds(), 3.5);
    }

    #[test]
    fn paused_transport_does_not_move_and_resumes_without_a_jump() {
        let clock = Fake::new();
        let mut transport = Transport::default();
        transport.play();
        transport.tick(&clock, 60.0);
        clock.advance(1.0);
        transport.tick(&clock, 60.0);
        transport.pause();

        clock.advance(30.0);
        transport.tick(&clock, 60.0);
        assert_close(transport.seconds(), 1.0);

        transport.play();
        transport.tick(&clock, 60.0);
        clock.advance(0.5);
        transport.tick(&clock, 60.0);
        assert_close(transport.seconds(), 1.5);
    }

    #[test]
    fn audio_position_wins_over_the_wall_clock() {
        let clock = Fake::new();
        let mut transport = Transport::default();
        transport.play();
        transport.tick(&clock, 60.0);
        clock.advance(1.0);
        clock.audio.set(Some(0.8));
        transport.tick(&clock, 60.0);
        assert_close(transport.seconds(), 0.8);
    }

    #[test]
    fn stops_at_the_end() {
        let clock = Fake::new();
        let mut transport = Transport::default();
        transport.play();
        transport.tick(&clock, 2.0);
        clock.advance(5.0);
        transport.tick(&clock, 2.0);
        assert_close(transport.seconds(), 2.0);
        assert!(!transport.is_playing());

        transport.toggle(2.0);
        assert!(transport.is_playing());
        assert_close(transport.seconds(), 0.0);
    }

    #[test]
    fn stop_stays_at_the_current_position() {
        let mut transport = Transport::default();
        transport.seek(3.0);
        transport.take_seek_request();
        transport.play();
        transport.stop();
        assert!(!transport.is_playing());
        assert_close(transport.seconds(), 3.0);
    }

    #[test]
    fn loops_inside_the_range_and_asks_the_audio_to_seek() {
        let clock = Fake::new();
        let mut transport = Transport::default();
        transport.set_loop_range(Some((2.0, 4.0)));
        transport.seek(3.5);
        transport.take_seek_request();
        transport.play();
        transport.tick(&clock, 60.0);
        clock.advance(1.0);
        transport.tick(&clock, 60.0);
        assert_close(transport.seconds(), 2.5);
        assert_close(transport.take_seek_request().unwrap(), 2.5);
        assert!(transport.is_playing());
    }

    #[test]
    fn invalid_loop_range_is_dropped() {
        let mut transport = Transport::default();
        transport.set_loop_range(Some((4.0, 2.0)));
        assert!(transport.loop_range().is_none());
        transport.set_loop_range(Some((1.0, 2.0)));
        let range = transport.loop_range().unwrap();
        assert_close(range.0, 1.0);
        assert_close(range.1, 2.0);
    }

    #[test]
    fn seek_clamps_and_reports_beats() {
        let mut transport = Transport::default();
        transport.seek(-3.0);
        assert_close(transport.seconds(), 0.0);

        transport.seek(1.5);
        assert_close(transport.take_seek_request().unwrap(), 1.5);
        assert!(transport.take_seek_request().is_none());
        // 0.5秒から始まる120BPMでは、1.5秒は2拍目。
        assert_close(transport.beat(&timeline(120.0, 0.5)), 2.0);
    }
}
