//! The chorus engine: one delay line per channel read by one to four voices, each at a delay
//! swept by the LFO, with feedback through a high-cut, a low cut and width on the wet signal,
//! then the dry/wet mix and output gain (ADRs 0004 to 0006).

use crate::delay::{flush, DelayLine, HighPass, OnePoleLowPass};
use crate::lfo::{shape_value, Lfo, Rate, Shape, Transport};

pub const MAX_CHANNELS: usize = 2;
pub const MAX_VOICES: usize = 4;
pub const MIN_DELAY_MS: f32 = 1.0;
pub const MAX_DELAY_MS: f32 = 30.0;
pub const MAX_DEPTH_MS: f32 = 10.0;
pub const MAX_FEEDBACK: f32 = 0.7;
/// The low cut's lowest setting turns it off.
pub const LOW_CUT_OFF_HZ: f32 = 20.0;
/// The high-cut inside the feedback loop.
const FEEDBACK_HIGH_CUT_HZ: f32 = 6_000.0;
/// The Ensemble mode's darker wet signal.
const ENSEMBLE_HIGH_CUT_HZ: f32 = 8_000.0;
/// How fast a voice fades in or out when the voice count changes.
const VOICE_FADE_MS: f32 = 20.0;
/// How fast a voice's place in the cycle moves to its new spacing.
const VOICE_SPACING_MS: f32 = 150.0;

/// The chorus's flavour (ADR 0006).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// A sine LFO, every voice around the same delay.
    Classic,
    /// A triangle LFO with a faster shimmer on top, and a darker wet signal: a subtle,
    /// wide ensemble.
    Ensemble,
    /// A sine LFO with each voice at a longer delay than the one before: thick and lush.
    Lush,
}

impl Mode {
    pub fn shape(self) -> Shape {
        match self {
            Mode::Ensemble => Shape::Triangle,
            _ => Shape::Sine,
        }
    }

    /// How much longer the last voice's delay is than the first's, as a fraction of the delay.
    pub fn stagger(self) -> f32 {
        match self {
            Mode::Lush => 0.6,
            _ => 0.0,
        }
    }

    /// The faster shimmer's speed, a whole multiple of the LFO's so it stays locked to it, and
    /// its depth as a fraction of the depth.
    pub fn shimmer(self) -> Option<(f64, f32)> {
        match self {
            Mode::Ensemble => Some((7.0, 0.15)),
            _ => None,
        }
    }
}

/// The longest delay any voice can reach, in ms.
pub fn longest_delay_ms() -> f32 {
    MAX_DELAY_MS * (1.0 + Mode::Lush.stagger()) + MAX_DEPTH_MS * 1.2
}

/// A voice's delay in ms, for an LFO value of -1 to 1 (and the shimmer's, when there is one).
/// The sweep goes up from the delay, never below it, so the depth can't reach zero delay.
pub fn voice_delay_ms(mode: Mode, voice: usize, voices: usize, delay_ms: f32, depth_ms: f32, lfo: f32, shimmer: f32) -> f32 {
    let stagger = if voices > 1 { mode.stagger() * voice as f32 / (voices - 1) as f32 } else { 0.0 };
    let shimmer_depth = mode.shimmer().map_or(0.0, |(_, amount)| amount * depth_ms);
    delay_ms * (1.0 + stagger) + depth_ms * 0.5 * (lfo + 1.0) + shimmer_depth * 0.5 * (shimmer + 1.0)
}

/// The settings that change only between blocks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockSettings {
    pub mode: Mode,
    /// 1 to 4.
    pub voices: usize,
    pub rate: Rate,
    /// How far ahead the right channel's LFO runs of the left's, 0 to 0.5 of a cycle.
    pub spread: f32,
}

impl Default for BlockSettings {
    fn default() -> Self {
        Self { mode: Mode::Classic, voices: 1, rate: Rate::Hz(1.0), spread: 0.0 }
    }
}

/// The settings that are smoothed, so they can change every sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SampleSettings {
    pub delay_ms: f32,
    /// How far the LFO sweeps the delay, in ms.
    pub depth_ms: f32,
    /// -0.7 to 0.7.
    pub feedback: f32,
    /// The wet signal's low cut; at or below `LOW_CUT_OFF_HZ` it's off.
    pub low_cut_hz: f32,
    /// The wet signal's stereo width: 0 is mono, 1 as is, 2 twice as wide.
    pub width: f32,
    /// 0 is dry, 1 is wet.
    pub mix: f32,
    /// Linear.
    pub output_gain: f32,
}

impl Default for SampleSettings {
    fn default() -> Self {
        Self {
            delay_ms: 10.0,
            depth_ms: 0.0,
            feedback: 0.0,
            low_cut_hz: LOW_CUT_OFF_HZ,
            width: 1.0,
            mix: 1.0,
            output_gain: 1.0,
        }
    }
}

/// Where each voice is, for the editor.
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    /// Each voice's delay on each channel, in ms.
    pub delay_ms: [[f32; MAX_CHANNELS]; MAX_VOICES],
    /// How loud each voice is, 0 when it's off.
    pub gain: [f32; MAX_VOICES],
    /// Each voice's LFO phase on the left channel, 0 to 1.
    pub phase: [f32; MAX_VOICES],
}

pub struct Chorus {
    sample_rate: f32,
    block: BlockSettings,
    lfo: Lfo,
    lines: [DelayLine; MAX_CHANNELS],
    feedback: [f32; MAX_CHANNELS],
    feedback_filter: [OnePoleLowPass; MAX_CHANNELS],
    ensemble_filter: [OnePoleLowPass; MAX_CHANNELS],
    low_cut: [HighPass; MAX_CHANNELS],
    /// Each voice's fade, 0 to 1.
    voice_gain: [f32; MAX_VOICES],
    /// Each voice's place in the LFO's cycle, moving towards `voice / voices`.
    voice_offset: [f32; MAX_VOICES],
    fade_step: f32,
    spacing_coef: f32,
    /// Set by `reset`: the next block jumps straight to its voice count instead of fading.
    settle: bool,
}

impl Chorus {
    pub fn new(sample_rate: f32) -> Self {
        let max_delay = (longest_delay_ms() * 0.001 * sample_rate).ceil() as usize + 4;
        let fb = OnePoleLowPass::new(FEEDBACK_HIGH_CUT_HZ, sample_rate);
        let ens = OnePoleLowPass::new(ENSEMBLE_HIGH_CUT_HZ, sample_rate);
        Self {
            sample_rate,
            block: BlockSettings::default(),
            lfo: Lfo::default(),
            lines: [DelayLine::new(max_delay), DelayLine::new(max_delay)],
            feedback: [0.0; MAX_CHANNELS],
            feedback_filter: [fb; MAX_CHANNELS],
            ensemble_filter: [ens; MAX_CHANNELS],
            low_cut: [HighPass::default(); MAX_CHANNELS],
            voice_gain: [0.0; MAX_VOICES],
            voice_offset: [0.0; MAX_VOICES],
            fade_step: 1.0 / (VOICE_FADE_MS * 0.001 * sample_rate),
            spacing_coef: 1.0 - (-1.0 / (VOICE_SPACING_MS * 0.001 * sample_rate)).exp(),
            settle: true,
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    pub fn set_block(&mut self, settings: &BlockSettings, transport: &Transport) {
        self.block = BlockSettings { voices: settings.voices.clamp(1, MAX_VOICES), spread: settings.spread.clamp(0.0, 0.5), ..*settings };
        self.lfo.begin_block(self.block.rate, transport, true, self.sample_rate);
        if self.settle {
            self.settle = false;
            for v in 0..MAX_VOICES {
                self.voice_gain[v] = if v < self.block.voices { 1.0 } else { 0.0 };
                self.voice_offset[v] = v as f32 / self.block.voices as f32;
            }
        }
    }

    pub fn reset(&mut self) {
        self.lfo.reset();
        for line in &mut self.lines {
            line.reset();
        }
        self.feedback = [0.0; MAX_CHANNELS];
        for c in 0..MAX_CHANNELS {
            self.feedback_filter[c].reset();
            self.ensemble_filter[c].reset();
            self.low_cut[c].reset();
        }
        self.settle = true;
    }

    /// The LFO's phase now, 0 to 1.
    pub fn lfo_phase(&self) -> f64 {
        self.lfo.phase()
    }

    /// Processes one sample frame: `input` and `output` have one value per channel (one or
    /// two). Non-finite input is treated as silence.
    pub fn process(&mut self, s: &SampleSettings, input: &[f32], output: &mut [f32]) -> Frame {
        let channels = input.len().min(output.len()).min(MAX_CHANNELS);
        let block = self.block;
        let phase = self.lfo.advance();
        let shape = block.mode.shape();
        let shimmer = block.mode.shimmer();
        let feedback = if s.feedback.is_finite() { s.feedback.clamp(-MAX_FEEDBACK, MAX_FEEDBACK) } else { 0.0 };
        let delay_ms = if s.delay_ms.is_finite() { s.delay_ms.clamp(MIN_DELAY_MS, MAX_DELAY_MS) } else { MIN_DELAY_MS };
        let depth_ms = if s.depth_ms.is_finite() { s.depth_ms.clamp(0.0, MAX_DEPTH_MS) } else { 0.0 };
        let low_cut = s.low_cut_hz > LOW_CUT_OFF_HZ;

        // Fade voices in and out, and move each towards its spacing.
        let mut total_gain = 0.0;
        for v in 0..MAX_VOICES {
            let active = v < block.voices;
            let target = v as f32 / block.voices as f32;
            if self.voice_gain[v] == 0.0 {
                self.voice_offset[v] = target;
            } else {
                self.voice_offset[v] += self.spacing_coef * (target - self.voice_offset[v]);
            }
            self.voice_gain[v] = if active {
                (self.voice_gain[v] + self.fade_step).min(1.0)
            } else {
                (self.voice_gain[v] - self.fade_step).max(0.0)
            };
            total_gain += self.voice_gain[v];
        }
        // Voice 0 is always on, so the total is never far below 1.
        let total_gain = total_gain.max(1e-3);
        let wet_scale = 1.0 / total_gain.sqrt();

        let mut frame = Frame { gain: self.voice_gain, ..Frame::default() };
        let mut wet = [0.0f32; MAX_CHANNELS];
        let mut dry = [0.0f32; MAX_CHANNELS];
        for c in 0..channels {
            let x = if input[c].is_finite() { input[c] } else { 0.0 };
            dry[c] = x;
            self.lines[c].push(flush(x + feedback * self.feedback[c]));
            let channel_offset = c as f64 * block.spread as f64;
            let mut sum = 0.0;
            for v in 0..MAX_VOICES {
                let gain = self.voice_gain[v];
                if gain == 0.0 {
                    continue;
                }
                let p = phase + self.voice_offset[v] as f64 + channel_offset;
                let lfo = shape_value(shape, p);
                let fast = shimmer.map_or(0.0, |(ratio, _)| shape_value(Shape::Sine, p * ratio + 0.25 * v as f64));
                let ms = voice_delay_ms(block.mode, v, block.voices, delay_ms, depth_ms, lfo, fast);
                frame.delay_ms[v][c] = ms;
                if c == 0 {
                    frame.phase[v] = p.rem_euclid(1.0) as f32;
                }
                sum += gain * self.lines[c].read(ms * self.sample_rate / 1000.0);
            }
            self.feedback[c] = self.feedback_filter[c].process(sum / total_gain);
            let mut w = sum * wet_scale;
            if shimmer.is_some() {
                w = self.ensemble_filter[c].process(w);
            }
            if low_cut {
                self.low_cut[c].set(s.low_cut_hz, self.sample_rate);
                w = self.low_cut[c].process(w);
            }
            wet[c] = w;
        }
        if channels == 2 && s.width != 1.0 {
            let mid = 0.5 * (wet[0] + wet[1]);
            let side = 0.5 * (wet[0] - wet[1]) * s.width.clamp(0.0, 2.0);
            wet = [mid + side, mid - side];
        }
        for c in 0..channels {
            // At mix 0 the dry signal goes through untouched, bit for bit.
            let mixed = if s.mix <= 0.0 { dry[c] } else { dry[c] + s.mix.min(1.0) * (wet[c] - dry[c]) };
            output[c] = mixed * s.output_gain;
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lfo::Division;

    const SR: f32 = 48_000.0;

    fn noise(len: usize, seed: u32) -> Vec<f32> {
        let mut state = seed.max(1);
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
            })
            .collect()
    }

    /// Runs a stereo signal (the same on both sides, or `right` when given) through.
    fn run(chorus: &mut Chorus, s: &SampleSettings, left: &[f32], right: Option<&[f32]>) -> (Vec<f32>, Vec<f32>) {
        let mut out = (Vec::with_capacity(left.len()), Vec::with_capacity(left.len()));
        for (i, &l) in left.iter().enumerate() {
            let r = right.map_or(l, |r| r[i]);
            let mut o = [0.0; 2];
            chorus.process(s, &[l, r], &mut o);
            out.0.push(o[0]);
            out.1.push(o[1]);
        }
        out
    }

    fn chorus(block: BlockSettings) -> Chorus {
        let mut c = Chorus::new(SR);
        c.set_block(&block, &Transport::default());
        c
    }

    fn modes() -> [Mode; 3] {
        [Mode::Classic, Mode::Ensemble, Mode::Lush]
    }

    #[test]
    fn mix_zero_is_bit_transparent() {
        let mut input = noise(20_000, 3);
        input[5] = -0.0;
        input[6] = 1e-40;
        input[7] = 30.0;
        for mode in modes() {
            let mut c = chorus(BlockSettings { mode, voices: 4, rate: Rate::Hz(3.0), spread: 0.5 });
            let s = SampleSettings { depth_ms: 8.0, feedback: 0.6, low_cut_hz: 300.0, width: 2.0, mix: 0.0, ..Default::default() };
            let (l, r) = run(&mut c, &s, &input, None);
            for i in 0..input.len() {
                assert_eq!(l[i].to_bits(), input[i].to_bits(), "{mode:?} {i}");
                assert_eq!(r[i].to_bits(), input[i].to_bits(), "{mode:?} {i}");
            }
        }
    }

    #[test]
    fn depth_zero_is_a_pure_delayed_copy() {
        let input = noise(10_000, 9);
        for mode in [Mode::Classic, Mode::Ensemble] {
            let mut c = chorus(BlockSettings { mode, voices: 1, rate: Rate::Hz(2.0), spread: 0.25 });
            // 10 ms at 48 kHz is 480 samples.
            let s = SampleSettings { delay_ms: 10.0, depth_ms: 0.0, ..Default::default() };
            let (l, r) = run(&mut c, &s, &input, None);
            for i in 0..input.len() {
                let expected = if i >= 480 { input[i - 480] } else { 0.0 };
                if mode == Mode::Classic {
                    assert_eq!(l[i], expected, "{i}");
                    assert_eq!(r[i], expected, "{i}");
                }
            }
            if mode == Mode::Ensemble {
                // Ensemble's darker wet signal is still the same delay, filtered: its
                // correlation with the delayed input is high.
                let dot: f32 = (480..input.len()).map(|i| l[i] * input[i - 480]).sum();
                let energy: f32 = (480..input.len()).map(|i| input[i - 480].powi(2)).sum();
                assert!(dot / energy > 0.6, "{}", dot / energy);
            }
        }
        // A fractional delay is a fractional copy: a slow sine comes out shifted by it.
        let mut c = chorus(BlockSettings::default());
        let freq = 200.0;
        let sine: Vec<f32> = (0..4_800).map(|i| (std::f32::consts::TAU * freq * i as f32 / SR).sin()).collect();
        let s = SampleSettings { delay_ms: 7.3, ..Default::default() };
        let (l, _) = run(&mut c, &s, &sine, None);
        let d = 7.3 * 48.0;
        for (i, y) in l.iter().enumerate().skip(1_000) {
            let expected = (std::f32::consts::TAU * freq * (i as f32 - d) / SR).sin();
            assert!((y - expected).abs() < 1e-3, "{i}");
        }
    }

    #[test]
    fn the_lfo_sweeps_the_delay_from_the_base_up_by_the_depth() {
        let mut c = chorus(BlockSettings { mode: Mode::Classic, voices: 1, rate: Rate::Hz(4.0), spread: 0.0 });
        let s = SampleSettings { delay_ms: 5.0, depth_ms: 4.0, ..Default::default() };
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for _ in 0..12_000 {
            let f = c.process(&s, &[0.0, 0.0], &mut [0.0; 2]);
            lo = lo.min(f.delay_ms[0][0]);
            hi = hi.max(f.delay_ms[0][0]);
        }
        assert!((lo - 5.0).abs() < 1e-3 && (hi - 9.0).abs() < 1e-3, "{lo} {hi}");
    }

    #[test]
    fn voices_are_spread_through_the_cycle_and_spread_offsets_the_right() {
        let mut c = chorus(BlockSettings { mode: Mode::Classic, voices: 4, rate: Rate::Hz(1.0), spread: 0.5 });
        let s = SampleSettings { depth_ms: 4.0, ..Default::default() };
        let f = c.process(&s, &[0.0, 0.0], &mut [0.0; 2]);
        for v in 0..4 {
            assert!((f.phase[v] - v as f32 / 4.0).abs() < 1e-4, "{:?}", f.phase);
            // Half a cycle apart, the right is as far above the middle as the left is below.
            let mid = 10.0 + 2.0;
            assert!(((f.delay_ms[v][0] - mid) + (f.delay_ms[v][1] - mid)).abs() < 1e-3);
        }
    }

    #[test]
    fn lush_staggers_the_voices_delays() {
        assert_eq!(voice_delay_ms(Mode::Lush, 0, 4, 10.0, 0.0, 0.0, 0.0), 10.0);
        assert!((voice_delay_ms(Mode::Lush, 3, 4, 10.0, 0.0, 0.0, 0.0) - 16.0).abs() < 1e-4);
        assert_eq!(voice_delay_ms(Mode::Classic, 3, 4, 10.0, 0.0, 0.0, 0.0), 10.0);
        assert!(voice_delay_ms(Mode::Lush, 3, 4, MAX_DELAY_MS, MAX_DEPTH_MS, 1.0, 1.0) <= longest_delay_ms());
        assert!(voice_delay_ms(Mode::Ensemble, 0, 1, MAX_DELAY_MS, MAX_DEPTH_MS, 1.0, 1.0) <= longest_delay_ms());
    }

    #[test]
    fn no_nans_or_denormals_at_extreme_settings() {
        for mode in modes() {
            for &(delay_ms, depth_ms, feedback, low_cut_hz, width) in &[
                (MIN_DELAY_MS, MAX_DEPTH_MS, MAX_FEEDBACK, 1_000.0, 2.0),
                (MAX_DELAY_MS, MAX_DEPTH_MS, -MAX_FEEDBACK, LOW_CUT_OFF_HZ, 0.0),
                (MIN_DELAY_MS, 0.0, MAX_FEEDBACK, 1_000.0, 1.0),
                (f32::NAN, f32::INFINITY, f32::NAN, 500.0, 1.0),
            ] {
                let mut c = chorus(BlockSettings { mode, voices: 4, rate: Rate::Hz(10.0), spread: 0.5 });
                let s = SampleSettings { delay_ms, depth_ms, feedback, low_cut_hz, width, mix: 1.0, output_gain: 1.0 };
                let mut input = noise(24_000, 5);
                input[100] = f32::NAN;
                input[200] = f32::INFINITY;
                input[300] = 1e30;
                input.extend(std::iter::repeat_n(0.0, SR as usize * 20));
                let (l, r) = run(&mut c, &s, &input, None);
                for y in l.iter().chain(&r) {
                    assert!(y.is_finite(), "{mode:?}");
                    assert!(*y == 0.0 || y.abs() >= f32::MIN_POSITIVE, "denormal {y:e} in {mode:?}");
                }
                // Long after the input stops, it's silent.
                assert!(l[l.len() - 1000..].iter().all(|y| y.abs() < 1e-6), "{mode:?} {s:?}");
            }
        }
    }

    #[test]
    fn stable_at_max_feedback() {
        for mode in modes() {
            for feedback in [MAX_FEEDBACK, -MAX_FEEDBACK] {
                for voices in [1, 4] {
                    let mut c = chorus(BlockSettings { mode, voices, rate: Rate::Hz(0.3), spread: 0.25 });
                    let s = SampleSettings { delay_ms: MIN_DELAY_MS, depth_ms: 2.0, feedback, ..Default::default() };
                    // A loud, sustained low tone is the worst case for a feedback loop.
                    let mut input: Vec<f32> = (0..SR as usize * 3).map(|i| (std::f32::consts::TAU * 60.0 * i as f32 / SR).sin()).collect();
                    input.extend(std::iter::repeat_n(0.0, SR as usize * 3));
                    let (l, r) = run(&mut c, &s, &input, None);
                    let peak = l.iter().chain(&r).fold(0.0f32, |m, y| m.max(y.abs()));
                    assert!(peak < (voices as f32).sqrt() / (1.0 - MAX_FEEDBACK) + 0.1, "{mode:?} {feedback} {voices}: {peak}");
                    let tail = &l[l.len() - 4_800..];
                    assert!(tail.iter().all(|y| y.abs() < 1e-4), "{mode:?} {feedback} {voices}");
                }
            }
        }
    }

    #[test]
    fn synced_rate_follows_the_tempo() {
        // A quarter note at 120 BPM is 2 Hz: the LFO's phase moves a quarter in 6000 samples.
        let mut c = Chorus::new(SR);
        let block = BlockSettings { rate: Rate::Sync(Division::Quarter), ..Default::default() };
        c.set_block(&block, &Transport { playing: false, tempo: Some(120.0), pos_beats: None });
        let start = c.lfo_phase();
        for _ in 0..6_000 {
            c.process(&SampleSettings::default(), &[0.0], &mut [0.0]);
        }
        assert!(((c.lfo_phase() - start).rem_euclid(1.0) - 0.25).abs() < 1e-6, "{}", c.lfo_phase());
        // Playing, it locks to the song position: beat 2.5 of a bar-long cycle is 5/8 through.
        let block = BlockSettings { rate: Rate::Sync(Division::Bar1), ..Default::default() };
        c.set_block(&block, &Transport { playing: true, tempo: Some(90.0), pos_beats: Some(6.5) });
        assert!((c.lfo_phase() - 0.625).abs() < 1e-9);
        // A dotted eighth at 100 BPM: 0.75 beats, 100/60/0.75 Hz.
        let hz = Division::EighthDotted.hz(100.0);
        assert!((hz - 100.0 / 60.0 / 0.75).abs() < 1e-12);
    }

    #[test]
    fn width_zero_makes_the_wet_signal_mono() {
        let left = noise(5_000, 1);
        let right = noise(5_000, 2);
        let mut c = chorus(BlockSettings { mode: Mode::Lush, voices: 3, rate: Rate::Hz(1.0), spread: 0.5 });
        let s = SampleSettings { depth_ms: 5.0, width: 0.0, ..Default::default() };
        let (l, r) = run(&mut c, &s, &left, Some(&right));
        assert!(l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn mono_works() {
        let mut c = chorus(BlockSettings { mode: Mode::Classic, voices: 2, rate: Rate::Hz(1.0), spread: 0.5 });
        let s = SampleSettings { depth_ms: 3.0, mix: 0.5, ..Default::default() };
        let mut out = [0.0];
        for x in noise(2_000, 4) {
            c.process(&s, &[x], &mut out);
            assert!(out[0].is_finite());
        }
    }

    #[test]
    fn changing_the_voice_count_fades_instead_of_clicking() {
        let mut c = chorus(BlockSettings { mode: Mode::Classic, voices: 1, rate: Rate::Hz(0.5), spread: 0.0 });
        let s = SampleSettings { depth_ms: 3.0, ..Default::default() };
        let dc = vec![0.5; 4_800];
        run(&mut c, &s, &dc, None);
        c.set_block(&BlockSettings { mode: Mode::Classic, voices: 4, rate: Rate::Hz(0.5), spread: 0.0 }, &Transport::default());
        let (l, _) = run(&mut c, &s, &dc, None);
        let biggest_step = l.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
        assert!(biggest_step < 0.01, "{biggest_step}");
    }

    #[test]
    fn processing_never_allocates() {
        let mut c = Chorus::new(96_000.0);
        nice_assert_no_alloc::assert_no_alloc(|| {
            for i in 0..20_000 {
                if i % 512 == 0 {
                    let block = BlockSettings { mode: Mode::Ensemble, voices: 1 + (i / 512) % 4, rate: Rate::Sync(Division::Half), spread: 0.3 };
                    c.set_block(&block, &Transport { playing: true, tempo: Some(128.0), pos_beats: Some(i as f64 / 1000.0) });
                }
                let s = SampleSettings { depth_ms: 4.0, feedback: 0.4, low_cut_hz: 150.0, width: 1.5, mix: 0.5, ..Default::default() };
                let x = (i as f32 * 0.01).sin();
                c.process(&s, &[x, x], &mut [0.0; 2]);
            }
        });
    }
}
