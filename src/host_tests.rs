//! Host compatibility checks (ADR 0017), after Open Bass Pedalboard's ADR 0069. Test-only:
//! nothing here is built into the plugin.
//!
//! Each run drives the engine the way `OpenChorus::process` does: per host block, the
//! transport and the block settings are set, then every sample is processed. A host may cut
//! the same audio into blocks of any size, and offline renders and playback use different
//! ones, so the output must not depend on where the blocks fall.

use crate::chorus::{BlockSettings, Character, Chorus, Mode, SampleSettings, MAX_CHANNELS};
use crate::lfo::{Division, Rate, Transport};

const SR: f32 = 48_000.0;
const TEMPO: f64 = 120.0;

/// The largest difference a block size may cause. The synced LFO is relocked to the song
/// position at each block, which can differ from the running phase in the last bits of an f64;
/// everything else is the same arithmetic in the same order.
const TOLERANCE: f32 = 1e-5;

type Frame = [f32; MAX_CHANNELS];

/// Two seconds of a plucked chord with a little noise, the right channel a little different
/// so the stereo paths aren't identical.
fn input(frames: usize, sr: f32) -> Vec<Frame> {
    use std::f32::consts::TAU;
    let mut state = 3u32;
    (0..frames)
        .map(|n| {
            let t = n as f32 / sr;
            let env = (-(t % 0.5) / 0.2).exp();
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let noise = (state >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
            let l = env * ((TAU * 196.0 * t).sin() + 0.5 * (TAU * 247.0 * t).sin()) + 0.05 * noise;
            let r = env * (0.8 * (TAU * 196.0 * t).sin() + 0.6 * (TAU * 294.0 * t + 0.3).sin()) - 0.05 * noise;
            [l * 0.4, r * 0.4]
        })
        .collect()
}

fn settings() -> SampleSettings {
    SampleSettings { delay_ms: 7.0, depth_ms: 4.0, feedback: 0.4, low_cut_hz: 150.0, width: 1.5, mix: 0.6, output_gain: 1.0 }
}

/// Runs `input` as a host would: `host_block` frames per call, each call giving the transport
/// at its first frame (playing from the song's start, or no tempo at all) and the settings.
fn run_as_host(input: &[Frame], channels: usize, host_block: usize, sr: f32, tempo: Option<f64>, block: &BlockSettings) -> Vec<Frame> {
    let mut chorus = Chorus::new(sr);
    let s = settings();
    let mut out = input.to_vec();
    let mut start = 0usize;
    for frames in out.chunks_mut(host_block) {
        let transport = Transport {
            playing: true,
            tempo,
            pos_beats: tempo.map(|t| start as f64 * t / 60.0 / sr as f64),
        };
        chorus.set_block(block, &transport);
        for frame in frames.iter_mut() {
            let mut y = [0.0; MAX_CHANNELS];
            chorus.process(&s, &frame[..channels], &mut y[..channels]);
            *frame = y;
        }
        start += frames.len();
    }
    out
}

fn max_diff(a: &[Frame], b: &[Frame]) -> f32 {
    a.iter().zip(b).flat_map(|(x, y)| (0..MAX_CHANNELS).map(move |c| (x[c] - y[c]).abs())).fold(0.0, f32::max)
}

fn blocks() -> impl Iterator<Item = BlockSettings> {
    let rates = [Rate::Hz(1.7), Rate::Sync(Division::QuarterTriplet)];
    [Mode::Classic, Mode::Ensemble, Mode::Lush].into_iter().flat_map(move |mode| {
        [Character::Clean, Character::BucketBrigade]
            .into_iter()
            .flat_map(move |character| rates.map(|rate| BlockSettings { mode, voices: 4, rate, spread: 0.25, character }))
    })
}

#[test]
fn block_size_does_not_change_the_output() {
    let input = input(SR as usize, SR);
    for block in blocks() {
        let reference = run_as_host(&input, 2, input.len(), SR, Some(TEMPO), &block);
        for host_block in [1usize, 7, 64, 100, 441, 480, 512, 1024, 4096] {
            let out = run_as_host(&input, 2, host_block, SR, Some(TEMPO), &block);
            let d = max_diff(&reference, &out);
            assert!(d < TOLERANCE, "{block:?}, host block {host_block}: max |diff| {d:e}");
        }
    }
}

#[test]
fn block_size_does_not_change_the_mono_output() {
    let input: Vec<Frame> = input(SR as usize, SR).into_iter().map(|f| [f[0], 0.0]).collect();
    for block in blocks() {
        let reference = run_as_host(&input, 1, input.len(), SR, Some(TEMPO), &block);
        for host_block in [1usize, 64, 480, 512] {
            let out = run_as_host(&input, 1, host_block, SR, Some(TEMPO), &block);
            let d = max_diff(&reference, &out);
            assert!(d < TOLERANCE, "mono {block:?}, host block {host_block}: max |diff| {d:e}");
        }
    }
}

/// Hosts run at 44.1, 48, 88.2, 96 and 192 kHz; each must give a finite, audible output that
/// doesn't depend on the block size either.
#[test]
fn every_common_sample_rate_is_finite_and_block_size_independent() {
    for sr in [44_100.0f32, 48_000.0, 88_200.0, 96_000.0, 192_000.0] {
        let input = input(sr as usize / 2, sr);
        for block in blocks().step_by(3) {
            let reference = run_as_host(&input, 2, input.len(), sr, Some(TEMPO), &block);
            let finite = reference.iter().all(|f| f.iter().all(|x| x.is_finite()));
            let rms = (reference.iter().map(|f| f[0] * f[0]).sum::<f32>() / reference.len() as f32).sqrt();
            assert!(finite && rms > 0.01, "{sr} Hz {block:?}: finite {finite}, rms {rms}");
            let out = run_as_host(&input, 2, 441, sr, Some(TEMPO), &block);
            let d = max_diff(&reference, &out);
            assert!(d < TOLERANCE, "{sr} Hz {block:?}: max |diff| {d:e}");
        }
    }
}

/// Some offline renders and stopped transports give no tempo. The synced rate then falls back
/// to 120 BPM, and the output stays finite and audible.
#[test]
fn a_host_without_tempo_still_gives_a_finite_signal() {
    let input = input(SR as usize, SR);
    for block in blocks() {
        let out = run_as_host(&input, 2, 512, SR, None, &block);
        assert!(out.iter().all(|f| f.iter().all(|x| x.is_finite())), "{block:?}");
        let peak = out.iter().flat_map(|f| f.iter()).fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak > 0.01, "{block:?}");
        let reference = run_as_host(&input, 2, input.len(), SR, None, &block);
        assert!(max_diff(&reference, &out) < TOLERANCE, "{block:?}");
    }
}

/// The plugin reports no latency, and no setting may need one (ADR 0017): at mix 0 the output
/// is the input on the same sample, bit for bit, in every mode and character.
#[test]
fn no_setting_needs_latency() {
    let input = input(SR as usize / 4, SR);
    for block in blocks() {
        let mut chorus = Chorus::new(SR);
        chorus.set_block(&block, &Transport { playing: true, tempo: Some(TEMPO), pos_beats: Some(0.0) });
        let s = SampleSettings { mix: 0.0, ..settings() };
        for frame in &input {
            let mut y = [0.0; MAX_CHANNELS];
            chorus.process(&s, frame, &mut y);
            assert_eq!(y.map(f32::to_bits), frame.map(f32::to_bits), "{block:?}");
        }
    }
}
