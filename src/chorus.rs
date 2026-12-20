//! The chorus engine: one delay line per channel read by one to four voices, each at a delay
//! swept by the LFO, with feedback through a high-cut, a low cut and width on the wet signal,
//! then the dry/wet mix and output gain (ADRs 0004 to 0006). The Bucket brigade character
//! gives each voice a bucket-brigade delay instead, a steeper low cut and offset left and
//! right centres (ADR 0020).

use crate::analogue::BucketBrigade;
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
/// How long a change of character crossfades between the two delays.
const CHARACTER_FADE_MS: f32 = 30.0;
/// The Bucket brigade character's left and right centres: the delay times `1 - offset` on the
/// left and `1 + offset` on the right, as the pedalboard's 12 and 16 ms around 14 (ADR 0020).
pub const CENTRE_OFFSET: f32 = 1.0 / 7.0;

/// What carries the delayed voices (ADR 0020).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Character {
    /// The clean delay line with Hermite interpolation (ADR 0003), as every version before.
    #[default]
    Clean,
    /// A bucket-brigade delay per voice, a 24 dB/octave low cut and offset left and right centres.
    BucketBrigade,
}

impl Character {
    /// The base delay of a channel's voices, in ms: offset on the two sides of a stereo signal
    /// for the bucket brigade, and as set otherwise.
    pub fn channel_delay_ms(self, delay_ms: f32, channel: usize, channels: usize) -> f32 {
        match (self, channels) {
            (Character::BucketBrigade, 2) => delay_ms * if channel == 0 { 1.0 - CENTRE_OFFSET } else { 1.0 + CENTRE_OFFSET },
            _ => delay_ms,
        }
    }
}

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
    pub character: Character,
}

impl Default for BlockSettings {
    fn default() -> Self {
        Self { mode: Mode::Classic, voices: 1, rate: Rate::Hz(1.0), spread: 0.0, character: Character::Clean }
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
    /// Set by `reset`: the next block jumps straight to its voice count and character instead
    /// of fading.
    settle: bool,
    /// Each voice's bucket brigade on each channel (ADR 0020).
    brigades: [[BucketBrigade; MAX_CHANNELS]; MAX_VOICES],
    /// Whether each voice's brigades have run without a gap. A brigade that stopped holds old
    /// sound, so it's primed from the clean line before it runs again.
    brigade_live: [bool; MAX_VOICES],
    /// The bucket brigade's second low-cut stage, for its 24 dB/octave slope.
    low_cut_steep: [HighPass; MAX_CHANNELS],
    steep_live: bool,
    /// How far the character has faded to the bucket brigade, 0 to 1.
    brigade_mix: f32,
    character_step: f32,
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
            brigades: std::array::from_fn(|_| std::array::from_fn(|_| BucketBrigade::new(sample_rate))),
            brigade_live: [false; MAX_VOICES],
            low_cut_steep: [HighPass::default(); MAX_CHANNELS],
            steep_live: false,
            brigade_mix: 0.0,
            character_step: 1.0 / (CHARACTER_FADE_MS * 0.001 * sample_rate),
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
            self.brigade_mix = self.brigade_target();
        }
    }

    fn brigade_target(&self) -> f32 {
        match self.block.character {
            Character::Clean => 0.0,
            Character::BucketBrigade => 1.0,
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
            self.low_cut_steep[c].reset();
        }
        for voice in &mut self.brigades {
            for brigade in voice {
                brigade.reset();
            }
        }
        self.brigade_live = [false; MAX_VOICES];
        self.steep_live = false;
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

        // Fade between the characters. Each delay runs only while it's heard.
        let target = self.brigade_target();
        self.brigade_mix = if self.brigade_mix < target {
            (self.brigade_mix + self.character_step).min(target)
        } else {
            (self.brigade_mix - self.character_step).max(target)
        };
        let brigade_mix = self.brigade_mix;
        let (run_clean, run_brigade) = (brigade_mix < 1.0, brigade_mix > 0.0);
        if !run_brigade {
            self.brigade_live = [false; MAX_VOICES];
            self.steep_live = false;
        }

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
            let into_delay = flush(x + feedback * self.feedback[c]);
            // The clean line is always written, so it has the recent past when it fades back in.
            self.lines[c].push(into_delay);
            let channel_offset = c as f64 * block.spread as f64;
            let brigade_delay_ms = Character::BucketBrigade.channel_delay_ms(delay_ms, c, channels);
            let (mut clean_sum, mut brigade_sum) = (0.0, 0.0);
            for v in 0..MAX_VOICES {
                let gain = self.voice_gain[v];
                if gain == 0.0 {
                    self.brigade_live[v] = false;
                    continue;
                }
                let p = phase + self.voice_offset[v] as f64 + channel_offset;
                let lfo = shape_value(shape, p);
                let fast = shimmer.map_or(0.0, |(ratio, _)| shape_value(Shape::Sine, p * ratio + 0.25 * v as f64));
                if c == 0 {
                    frame.phase[v] = p.rem_euclid(1.0) as f32;
                }
                if run_clean {
                    let ms = voice_delay_ms(block.mode, v, block.voices, delay_ms, depth_ms, lfo, fast);
                    frame.delay_ms[v][c] = ms;
                    clean_sum += gain * self.lines[c].read(ms * self.sample_rate / 1000.0);
                }
                if run_brigade {
                    let ms = voice_delay_ms(block.mode, v, block.voices, brigade_delay_ms, depth_ms, lfo, fast);
                    if brigade_mix >= 0.5 {
                        frame.delay_ms[v][c] = ms;
                    }
                    let brigade = &mut self.brigades[v][c];
                    if !self.brigade_live[v] {
                        // Start from what the clean line heard, so it plays from the first sample.
                        let line = &self.lines[c];
                        let sr = self.sample_rate;
                        brigade.prime(ms, |ago_ms| line.read(ago_ms * sr / 1000.0));
                    }
                    brigade_sum += gain * brigade.process(into_delay, ms);
                }
            }
            if run_brigade && c + 1 == channels {
                for v in 0..MAX_VOICES {
                    self.brigade_live[v] = self.voice_gain[v] > 0.0;
                }
            }
            let sum = if !run_brigade {
                clean_sum
            } else if !run_clean {
                brigade_sum
            } else {
                clean_sum + brigade_mix * (brigade_sum - clean_sum)
            };
            self.feedback[c] = self.feedback_filter[c].process(sum / total_gain);
            let mut w = sum * wet_scale;
            if shimmer.is_some() {
                w = self.ensemble_filter[c].process(w);
            }
            if low_cut {
                self.low_cut[c].set(s.low_cut_hz, self.sample_rate);
                w = self.low_cut[c].process(w);
                if run_brigade {
                    // A second stage at the same corner: 24 dB/octave, so the lows stay dry
                    // and mono under the brigade's chorus (ADR 0020).
                    if !self.steep_live {
                        self.low_cut_steep[c].reset();
                    }
                    self.low_cut_steep[c].set(s.low_cut_hz, self.sample_rate);
                    let steep = self.low_cut_steep[c].process(w);
                    w += brigade_mix * (steep - w);
                }
            }
            wet[c] = w;
        }
        self.steep_live = run_brigade && low_cut;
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

    fn modes_and_characters() -> impl Iterator<Item = (Mode, Character)> {
        modes().into_iter().flat_map(|m| [(m, Character::Clean), (m, Character::BucketBrigade)])
    }

    #[test]
    fn mix_zero_is_bit_transparent() {
        let mut input = noise(20_000, 3);
        input[5] = -0.0;
        input[6] = 1e-40;
        input[7] = 30.0;
        for (mode, character) in modes_and_characters() {
            let mut c = chorus(BlockSettings { mode, voices: 4, rate: Rate::Hz(3.0), spread: 0.5, character });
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
            let mut c = chorus(BlockSettings { mode, voices: 1, rate: Rate::Hz(2.0), spread: 0.25, ..Default::default() });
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
        let mut c = chorus(BlockSettings { mode: Mode::Classic, voices: 1, rate: Rate::Hz(4.0), spread: 0.0, ..Default::default() });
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
        let mut c = chorus(BlockSettings { mode: Mode::Classic, voices: 4, rate: Rate::Hz(1.0), spread: 0.5, ..Default::default() });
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
        for (mode, character) in modes_and_characters() {
            for &(delay_ms, depth_ms, feedback, low_cut_hz, width) in &[
                (MIN_DELAY_MS, MAX_DEPTH_MS, MAX_FEEDBACK, 1_000.0, 2.0),
                (MAX_DELAY_MS, MAX_DEPTH_MS, -MAX_FEEDBACK, LOW_CUT_OFF_HZ, 0.0),
                (MIN_DELAY_MS, 0.0, MAX_FEEDBACK, 1_000.0, 1.0),
                (f32::NAN, f32::INFINITY, f32::NAN, 500.0, 1.0),
            ] {
                let mut c = chorus(BlockSettings { mode, voices: 4, rate: Rate::Hz(10.0), spread: 0.5, character });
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
                assert!(l[l.len() - 1000..].iter().all(|y| y.abs() < 1e-6), "{mode:?} {character:?} {s:?}");
            }
        }
    }

    #[test]
    fn stable_at_max_feedback() {
        for (mode, character) in modes_and_characters() {
            for feedback in [MAX_FEEDBACK, -MAX_FEEDBACK] {
                for voices in [1, 4] {
                    let mut c = chorus(BlockSettings { mode, voices, rate: Rate::Hz(0.3), spread: 0.25, character });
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
        let mut c = chorus(BlockSettings { mode: Mode::Lush, voices: 3, rate: Rate::Hz(1.0), spread: 0.5, ..Default::default() });
        let s = SampleSettings { depth_ms: 5.0, width: 0.0, ..Default::default() };
        let (l, r) = run(&mut c, &s, &left, Some(&right));
        assert!(l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn mono_works() {
        let mut c = chorus(BlockSettings { mode: Mode::Classic, voices: 2, rate: Rate::Hz(1.0), spread: 0.5, ..Default::default() });
        let s = SampleSettings { depth_ms: 3.0, mix: 0.5, ..Default::default() };
        let mut out = [0.0];
        for x in noise(2_000, 4) {
            c.process(&s, &[x], &mut out);
            assert!(out[0].is_finite());
        }
    }

    #[test]
    fn changing_the_voice_count_fades_instead_of_clicking() {
        let mut c = chorus(BlockSettings { mode: Mode::Classic, voices: 1, rate: Rate::Hz(0.5), spread: 0.0, ..Default::default() });
        let s = SampleSettings { depth_ms: 3.0, ..Default::default() };
        let dc = vec![0.5; 4_800];
        run(&mut c, &s, &dc, None);
        c.set_block(&BlockSettings { mode: Mode::Classic, voices: 4, rate: Rate::Hz(0.5), spread: 0.0, ..Default::default() }, &Transport::default());
        let (l, _) = run(&mut c, &s, &dc, None);
        let biggest_step = l.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
        assert!(biggest_step < 0.01, "{biggest_step}");
    }

    /// The wet signal's level at one frequency, as a single DFT bin over the second half.
    fn level_at(y: &[f32], hz: f32) -> f32 {
        let half = &y[y.len() / 2..];
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in half.iter().enumerate() {
            let p = std::f64::consts::TAU * hz as f64 * i as f64 / SR as f64;
            re += v as f64 * p.cos();
            im -= v as f64 * p.sin();
        }
        (2.0 * (re * re + im * im).sqrt() / half.len() as f64) as f32
    }

    fn sine(hz: f32, len: usize) -> Vec<f32> {
        (0..len).map(|i| (std::f32::consts::TAU * hz * i as f32 / SR).sin()).collect()
    }

    #[test]
    fn the_brigade_offsets_the_left_and_right_centres() {
        let mut c = chorus(BlockSettings { character: Character::BucketBrigade, spread: 0.0, ..Default::default() });
        let s = SampleSettings { delay_ms: 14.0, depth_ms: 0.0, ..Default::default() };
        let f = c.process(&s, &[0.0, 0.0], &mut [0.0; 2]);
        assert!((f.delay_ms[0][0] - 12.0).abs() < 1e-4 && (f.delay_ms[0][1] - 16.0).abs() < 1e-4, "{:?}", f.delay_ms[0]);
        // Mono has one centre, the delay as set.
        let f = c.process(&s, &[0.0], &mut [0.0]);
        assert!((f.delay_ms[0][0] - 14.0).abs() < 1e-4);
        // The clean character keeps both sides on the delay.
        let mut c = chorus(BlockSettings::default());
        let f = c.process(&s, &[0.0, 0.0], &mut [0.0; 2]);
        assert_eq!(f.delay_ms[0], [14.0, 14.0]);
    }

    #[test]
    fn the_brigade_delays_each_side_by_its_centre() {
        // An impulse comes out of the left at 12 ms and the right at 16 ms (576 and 768 samples).
        let mut c = chorus(BlockSettings { character: Character::BucketBrigade, ..Default::default() });
        let s = SampleSettings { delay_ms: 14.0, ..Default::default() };
        let mut input = vec![0.0; 2_000];
        input[0] = 1.0;
        let (l, r) = run(&mut c, &s, &input, None);
        let centre = |y: &[f32]| {
            let e: f32 = y.iter().map(|v| v * v).sum();
            y.iter().enumerate().map(|(i, v)| i as f32 * v * v).sum::<f32>() / e
        };
        assert!((centre(&l) - 576.0).abs() < 4.0, "{}", centre(&l));
        assert!((centre(&r) - 768.0).abs() < 4.0, "{}", centre(&r));
    }

    #[test]
    fn the_brigade_darkens_the_top() {
        let wet_at = |character, hz| {
            let mut c = chorus(BlockSettings { character, ..Default::default() });
            let s = SampleSettings { delay_ms: 8.0, ..Default::default() };
            let (l, _) = run(&mut c, &s, &sine(hz, 24_000), None);
            level_at(&l, hz)
        };
        for character in [Character::Clean, Character::BucketBrigade] {
            assert!((wet_at(character, 500.0) - 1.0).abs() < 0.02, "{character:?}");
        }
        assert!((wet_at(Character::Clean, 10_000.0) - 1.0).abs() < 0.02);
        let drop = 20.0 * wet_at(Character::BucketBrigade, 10_000.0).log10();
        assert!(drop < -9.0, "{drop:.1} dB at 10 kHz");
    }

    #[test]
    fn the_brigade_low_cut_is_steeper() {
        // Two octaves under a 200 Hz corner: 12 dB/octave gives about -24 dB, 24 dB/octave -48.
        let wet_at = |character| {
            let mut c = chorus(BlockSettings { character, ..Default::default() });
            let s = SampleSettings { delay_ms: 8.0, low_cut_hz: 200.0, ..Default::default() };
            let (l, _) = run(&mut c, &s, &sine(50.0, 48_000), None);
            20.0 * level_at(&l, 50.0).log10()
        };
        let (clean, brigade) = (wet_at(Character::Clean), wet_at(Character::BucketBrigade));
        assert!((clean + 24.0).abs() < 2.0, "clean {clean:.1} dB");
        assert!((brigade + 48.0).abs() < 3.0, "brigade {brigade:.1} dB");
    }

    #[test]
    fn changing_the_character_crossfades_without_a_click() {
        let input = sine(220.0, 24_000);
        let s = SampleSettings { depth_ms: 3.0, mix: 1.0, ..Default::default() };
        for (from, to) in [(Character::Clean, Character::BucketBrigade), (Character::BucketBrigade, Character::Clean)] {
            let mut c = chorus(BlockSettings { voices: 3, character: from, ..Default::default() });
            run(&mut c, &s, &input, None);
            c.set_block(&BlockSettings { voices: 3, character: to, ..Default::default() }, &Transport::default());
            let (l, _) = run(&mut c, &s, &input[..4_800], None);
            // A 220 Hz sine at this level moves by under 0.04 a sample.
            let biggest_step = l.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
            assert!(biggest_step < 0.05, "{from:?} to {to:?}: {biggest_step}");
        }
    }

    #[test]
    fn a_voice_coming_back_doesnt_replay_old_sound() {
        // Voice 2 stops, the input changes, and the voice comes back: it must carry the new
        // input, not what its brigade held when it stopped.
        let mut c = chorus(BlockSettings { voices: 2, character: Character::BucketBrigade, ..Default::default() });
        let s = SampleSettings { delay_ms: 10.0, mix: 1.0, ..Default::default() };
        run(&mut c, &s, &vec![0.8; 9_600], None);
        c.set_block(&BlockSettings { voices: 1, character: Character::BucketBrigade, ..Default::default() }, &Transport::default());
        run(&mut c, &s, &vec![0.0; 9_600], None);
        c.set_block(&BlockSettings { voices: 2, character: Character::BucketBrigade, ..Default::default() }, &Transport::default());
        let (l, _) = run(&mut c, &s, &vec![0.0; 4_800], None);
        assert!(l.iter().all(|y| y.abs() < 1e-3), "{}", l.iter().fold(0.0f32, |m, y| m.max(y.abs())));
    }

    #[test]
    fn processing_never_allocates() {
        let mut c = Chorus::new(96_000.0);
        nice_assert_no_alloc::assert_no_alloc(|| {
            for i in 0..20_000 {
                if i % 512 == 0 {
                    let character = if (i / 2048) % 2 == 0 { Character::Clean } else { Character::BucketBrigade };
                    let block = BlockSettings { mode: Mode::Ensemble, voices: 1 + (i / 512) % 4, rate: Rate::Sync(Division::Half), spread: 0.3, character };
                    c.set_block(&block, &Transport { playing: true, tempo: Some(128.0), pos_beats: Some(i as f64 / 1000.0) });
                }
                let s = SampleSettings { depth_ms: 4.0, feedback: 0.4, low_cut_hz: 150.0, width: 1.5, mix: 0.5, ..Default::default() };
                let x = (i as f32 * 0.01).sin();
                c.process(&s, &[x, x], &mut [0.0; 2]);
            }
        });
    }
}
