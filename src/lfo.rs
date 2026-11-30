//! The LFO: its shape, its rate in Hz or locked to the host's tempo, and the phase it runs at
//! (ADR 0005). Adapted from Open Auto Filter.
//!
//! The phase goes from 0 to 1 over one cycle. Each shape is -1 to 1, starting at its middle
//! and rising.

use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Sine,
    Triangle,
}

/// The shape's value at `phase` (0 to 1): 0 at the start, 1 at a quarter, -1 at three quarters.
pub fn shape_value(shape: Shape, phase: f64) -> f32 {
    let p = phase.rem_euclid(1.0);
    match shape {
        Shape::Sine => (TAU * p).sin() as f32,
        Shape::Triangle => {
            let t = (p + 0.25).rem_euclid(1.0);
            (if t < 0.5 { 4.0 * t - 1.0 } else { 3.0 - 4.0 * t }) as f32
        }
    }
}

/// A note length the LFO cycle can be locked to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Division {
    Bars8,
    Bars4,
    Bars2,
    Bar1,
    HalfDotted,
    Half,
    HalfTriplet,
    QuarterDotted,
    Quarter,
    QuarterTriplet,
    EighthDotted,
    Eighth,
    EighthTriplet,
    SixteenthDotted,
    Sixteenth,
    SixteenthTriplet,
    ThirtySecondDotted,
    ThirtySecond,
    ThirtySecondTriplet,
}

impl Division {
    /// The cycle's length in beats (quarter notes). A bar is four beats, a bar of 4/4.
    pub fn beats(self) -> f64 {
        use Division::*;
        let (note, factor) = match self {
            Bars8 => (32.0, 1.0),
            Bars4 => (16.0, 1.0),
            Bars2 => (8.0, 1.0),
            Bar1 => (4.0, 1.0),
            HalfDotted => (2.0, 1.5),
            Half => (2.0, 1.0),
            HalfTriplet => (2.0, 2.0 / 3.0),
            QuarterDotted => (1.0, 1.5),
            Quarter => (1.0, 1.0),
            QuarterTriplet => (1.0, 2.0 / 3.0),
            EighthDotted => (0.5, 1.5),
            Eighth => (0.5, 1.0),
            EighthTriplet => (0.5, 2.0 / 3.0),
            SixteenthDotted => (0.25, 1.5),
            Sixteenth => (0.25, 1.0),
            SixteenthTriplet => (0.25, 2.0 / 3.0),
            ThirtySecondDotted => (0.125, 1.5),
            ThirtySecond => (0.125, 1.0),
            ThirtySecondTriplet => (0.125, 2.0 / 3.0),
        };
        note * factor
    }

    /// The LFO's rate in Hz at a tempo in beats per minute.
    pub fn hz(self, tempo: f64) -> f64 {
        tempo / 60.0 / self.beats()
    }
}

/// The tempo to use when the host doesn't give one.
pub const DEFAULT_TEMPO: f64 = 120.0;

/// How fast the LFO runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rate {
    Hz(f32),
    Sync(Division),
}

/// What the host's transport says at the start of a block.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transport {
    pub playing: bool,
    pub tempo: Option<f64>,
    pub pos_beats: Option<f64>,
}

impl Transport {
    pub fn tempo(&self) -> f64 {
        self.tempo.filter(|t| t.is_finite() && *t > 0.0).unwrap_or(DEFAULT_TEMPO)
    }
}

/// The LFO's running phase, shared by both channels; each channel adds its own offset.
#[derive(Clone, Debug)]
pub struct Lfo {
    /// 0 to 1.
    phase: f64,
    /// The phase step per sample, set at the start of each block.
    step: f64,
    was_playing: bool,
}

impl Default for Lfo {
    fn default() -> Self {
        Self { phase: 0.0, step: 0.0, was_playing: false }
    }
}

impl Lfo {
    /// Sets the rate for the block and, when the rate is synced and the host is playing with a
    /// known position, locks the phase to the song position, so the LFO lands on the same
    /// part of its cycle at the same place in the song on every playback. With `retrigger`,
    /// the phase also restarts at 0 when the transport starts.
    pub fn begin_block(&mut self, rate: Rate, transport: &Transport, retrigger: bool, sample_rate: f32) {
        let started = transport.playing && !self.was_playing;
        self.was_playing = transport.playing;
        let hz = match rate {
            Rate::Hz(hz) => hz as f64,
            Rate::Sync(division) => division.hz(transport.tempo()),
        };
        self.step = hz / sample_rate as f64;
        match (rate, transport.playing, transport.pos_beats) {
            (Rate::Sync(division), true, Some(pos)) if pos.is_finite() => {
                self.phase = (pos / division.beats()).rem_euclid(1.0);
            }
            _ if started && retrigger => self.phase = 0.0,
            _ => {}
        }
    }

    /// The phase for this sample, then advances by one sample.
    #[inline]
    pub fn advance(&mut self) -> f64 {
        let phase = self.phase;
        self.phase = (self.phase + self.step).rem_euclid(1.0);
        phase
    }

    pub fn phase(&self) -> f64 {
        self.phase
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn synced_rates() {
        assert!(close(Division::Quarter.hz(120.0), 2.0));
        assert!(close(Division::Bar1.hz(120.0), 0.5));
        assert!(close(Division::Bars8.hz(120.0), 0.0625));
        assert!(close(Division::Eighth.hz(120.0), 4.0));
        assert!(close(Division::Sixteenth.hz(90.0), 6.0));
        // Dotted notes are 1.5 times as long, triplets two thirds.
        assert!(close(Division::QuarterDotted.hz(120.0), 2.0 / 1.5));
        assert!(close(Division::EighthTriplet.hz(120.0), 6.0));
        assert!(close(Division::ThirtySecondTriplet.hz(60.0), 12.0));
        assert!(close(Division::HalfDotted.beats(), 3.0));
    }

    #[test]
    fn each_note_is_dotted_then_straight_then_triplet() {
        use Division::*;
        let groups = [
            [HalfDotted, Half, HalfTriplet],
            [QuarterDotted, Quarter, QuarterTriplet],
            [EighthDotted, Eighth, EighthTriplet],
            [SixteenthDotted, Sixteenth, SixteenthTriplet],
            [ThirtySecondDotted, ThirtySecond, ThirtySecondTriplet],
        ];
        for group in groups {
            assert!(group[0].beats() > group[1].beats() && group[1].beats() > group[2].beats(), "{group:?}");
            assert!(close(group[0].beats(), group[1].beats() * 1.5));
            assert!(close(group[2].beats(), group[1].beats() * 2.0 / 3.0));
        }
        for pair in [Bars8, Bars4, Bars2, Bar1, Half].windows(2) {
            assert!(close(pair[0].beats(), pair[1].beats() * 2.0));
        }
    }

    #[test]
    fn shapes() {
        let v = shape_value;
        assert!(v(Shape::Sine, 0.0).abs() < 1e-6);
        assert!((v(Shape::Sine, 0.25) - 1.0).abs() < 1e-6);
        assert!(v(Shape::Triangle, 0.0).abs() < 1e-6);
        assert!((v(Shape::Triangle, 0.25) - 1.0).abs() < 1e-6);
        assert!((v(Shape::Triangle, 0.75) + 1.0).abs() < 1e-6);
        for shape in [Shape::Sine, Shape::Triangle] {
            for i in 0..1000 {
                let x = v(shape, i as f64 / 1000.0);
                assert!((-1.0..=1.0).contains(&x), "{shape:?}");
            }
        }
    }

    #[test]
    fn free_rate_advances_the_phase() {
        let mut lfo = Lfo::default();
        lfo.begin_block(Rate::Hz(2.0), &Transport::default(), true, 48_000.0);
        for _ in 0..6_000 {
            lfo.advance();
        }
        assert!(close(lfo.phase(), 0.25));
    }

    #[test]
    fn synced_phase_follows_the_song_position() {
        let mut lfo = Lfo::default();
        let transport = Transport { playing: true, tempo: Some(120.0), pos_beats: Some(5.5) };
        // A bar-long cycle at beat 5.5 is three eighths through its second cycle.
        lfo.begin_block(Rate::Sync(Division::Bar1), &transport, false, 48_000.0);
        assert!(close(lfo.phase(), 0.375));
        // One beat later (half a second at 120 BPM) it has moved a quarter.
        for _ in 0..24_000 {
            lfo.advance();
        }
        assert!((lfo.phase() - 0.625).abs() < 1e-6);
        // Stopped, it keeps running at the tempo's rate.
        let stopped = Transport { playing: false, ..transport };
        lfo.begin_block(Rate::Sync(Division::Bar1), &stopped, false, 48_000.0);
        assert!((lfo.phase() - 0.625).abs() < 1e-6);
    }

    #[test]
    fn retrigger_restarts_on_transport_start() {
        for retrigger in [true, false] {
            let mut lfo = Lfo::default();
            let stopped = Transport::default();
            lfo.begin_block(Rate::Hz(1.0), &stopped, retrigger, 48_000.0);
            for _ in 0..10_000 {
                lfo.advance();
            }
            let playing = Transport { playing: true, ..stopped };
            lfo.begin_block(Rate::Hz(1.0), &playing, retrigger, 48_000.0);
            assert_eq!(lfo.phase() == 0.0, retrigger);
            // Only the start retriggers, not every block while playing.
            lfo.advance();
            lfo.begin_block(Rate::Hz(1.0), &playing, retrigger, 48_000.0);
            assert!(lfo.phase() > 0.0);
        }
    }

    #[test]
    fn missing_tempo_falls_back_to_120() {
        assert_eq!(Transport::default().tempo(), DEFAULT_TEMPO);
        assert_eq!(Transport { tempo: Some(0.0), ..Default::default() }.tempo(), DEFAULT_TEMPO);
        assert_eq!(Transport { tempo: Some(f64::NAN), ..Default::default() }.tempo(), DEFAULT_TEMPO);
    }
}
