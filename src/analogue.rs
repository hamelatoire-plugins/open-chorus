//! The bucket-brigade delay behind the Bucket brigade character (ADR 0020), after Open Bass
//! Pedalboard's `analogue.rs` (its ADRs 0025 and 0041).
//!
//! A bucket-brigade chip (BBD) is a chain of capacitors that pass a sampled voltage along, one
//! bucket per clock tick, so its delay is set by its clock: a fixed number of buckets, clocked
//! faster for a shorter delay. A chorus moves the delay by moving the clock, so the brigade's
//! own sample rate moves with the sweep. The input is low-passed first so the sampling doesn't
//! alias (the anti-alias filter), and the held steps at the output are smoothed by a second
//! low-pass (the reconstruction filter). Those two filters are the BBD chorus's darker top end.

use crate::delay::flush;

/// Buckets in the brigade: a 2048-stage chip on two clock phases, as in the longer chorus and
/// flanger chips. The pedalboard's 512 suits its 12 to 16 ms; this chorus reaches about 70 ms,
/// where 512 buckets would clock at 7 kHz and alias from 3.5 kHz. With 1024 the clock stays
/// above 14 kHz across the whole range. A power of two, so the ring wraps with a mask.
pub const BBD_BUCKETS: usize = 1024;
/// The anti-alias filter before the brigade, in Hz.
pub const BBD_AA_HZ: f32 = 9_000.0;
/// The reconstruction filter after the brigade, in Hz: the BBD tone (the pedalboard's ADR 0025
/// rolled its chorus off at 6.5 kHz; its ADR 0041 moved that job into these two filters).
pub const BBD_RECON_HZ: f32 = 7_000.0;

/// A 12 dB/octave Butterworth low-pass (RBJ biquad, transposed direct form II).
#[derive(Clone, Copy, Debug, Default)]
pub struct LowPass {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    s1: f32,
    s2: f32,
}

impl LowPass {
    pub fn new(cutoff_hz: f32, sample_rate: f32) -> Self {
        let cutoff = cutoff_hz.clamp(10.0, sample_rate * 0.45);
        let w = std::f32::consts::TAU * cutoff / sample_rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        let b1 = (1.0 - cos) / a0;
        Self { b0: 0.5 * b1, b1, b2: 0.5 * b1, a1: -2.0 * cos / a0, a2: (1.0 - alpha) / a0, s1: 0.0, s2: 0.0 }
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.s1;
        self.s1 = flush(self.b1 * x - self.a1 * y + self.s2);
        self.s2 = flush(self.b2 * x - self.a2 * y);
        y
    }

    pub fn reset(&mut self) {
        self.s1 = 0.0;
        self.s2 = 0.0;
    }
}

/// A bucket-brigade delay line: the input is anti-aliased, sampled into a bucket at each tick
/// of the brigade's clock, and the output is the oldest bucket, reconstructed. The clock puts
/// `BBD_BUCKETS` ticks across the delay. The ring is allocated once in `new`, so `process`
/// never allocates.
///
/// When the clock runs faster than the host's sample rate (delays under about 21 ms at 48 kHz),
/// several ticks fall inside one host sample. Each takes the input interpolated to the moment it
/// falls on, so the delay moves smoothly instead of in whole host samples.
#[derive(Clone, Debug)]
pub struct BucketBrigade {
    sample_rate: f32,
    ring: Vec<f32>,
    /// The next bucket to fill, which is also the oldest one.
    write: usize,
    /// The clock's phase, in ticks.
    acc: f32,
    /// The previous anti-aliased input, for the ticks between two host samples.
    prev: f32,
    aa: LowPass,
    recon: LowPass,
}

impl BucketBrigade {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            ring: vec![0.0; BBD_BUCKETS],
            write: 0,
            acc: 0.0,
            prev: 0.0,
            aa: LowPass::new(BBD_AA_HZ, sample_rate),
            recon: LowPass::new(BBD_RECON_HZ, sample_rate),
        }
    }

    /// The brigade's clock for a delay, in Hz.
    pub fn clock_hz(delay_ms: f32) -> f32 {
        BBD_BUCKETS as f32 / (delay_ms.max(0.1) * 0.001)
    }

    /// One sample in, the delayed sample out, with the delay in ms.
    #[inline]
    pub fn process(&mut self, x: f32, delay_ms: f32) -> f32 {
        let sampled = self.aa.process(x);
        let ticks = Self::clock_hz(delay_ms) / self.sample_rate;
        self.acc += ticks;
        while self.acc >= 1.0 {
            self.acc -= 1.0;
            // This tick fell `acc / ticks` of a host sample before now.
            let back = (self.acc / ticks).min(1.0);
            self.ring[self.write] = sampled + (self.prev - sampled) * back;
            self.write = (self.write + 1) & (BBD_BUCKETS - 1);
        }
        self.prev = sampled;
        self.recon.process(self.ring[self.write])
    }

    /// Fills the buckets with the recent past, so a brigade that starts mid-signal plays at
    /// once instead of staying silent for a whole delay. `past` gives the input `ms` ago.
    pub fn prime(&mut self, delay_ms: f32, past: impl Fn(f32) -> f32) {
        self.reset();
        // Bucket 0 is the oldest; the last one is the newest.
        for (j, bucket) in self.ring.iter_mut().enumerate() {
            *bucket = past(delay_ms * (BBD_BUCKETS - 1 - j) as f32 / BBD_BUCKETS as f32);
        }
        self.prev = past(0.0);
    }

    pub fn reset(&mut self) {
        self.ring.fill(0.0);
        self.write = 0;
        self.acc = 0.0;
        self.prev = 0.0;
        self.aa.reset();
        self.recon.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const SR: f32 = 48_000.0;

    /// The amplitude of one exact frequency in `x`, by a single DFT bin.
    fn bin_amp(x: &[f32], hz: f64) -> f64 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let p = TAU * hz * i as f64 / SR as f64;
            re += v as f64 * p.cos();
            im -= v as f64 * p.sin();
        }
        2.0 * (re * re + im * im).sqrt() / x.len() as f64
    }

    /// Where an impulse comes out, as the centre of its energy, in samples.
    fn impulse_centre(delay_ms: f32) -> f32 {
        let mut bbd = BucketBrigade::new(SR);
        let n = (delay_ms * 0.001 * SR) as usize * 2 + 200;
        let out: Vec<f32> = (0..n).map(|i| bbd.process(if i == 0 { 1.0 } else { 0.0 }, delay_ms)).collect();
        let energy: f32 = out.iter().map(|y| y * y).sum();
        out.iter().enumerate().map(|(i, y)| i as f32 * y * y).sum::<f32>() / energy
    }

    #[test]
    fn the_clock_sets_the_delay() {
        // The two filters add about two samples of group delay; the rest is the brigade.
        for delay_ms in [1.0f32, 5.0, 12.0, 30.0, 60.0] {
            let expected = delay_ms * 0.001 * SR;
            let got = impulse_centre(delay_ms);
            assert!((got - expected).abs() < 4.0, "{delay_ms} ms: {got} samples, expected {expected}");
        }
        assert!((BucketBrigade::clock_hz(10.0) - 102_400.0).abs() < 1.0);
    }

    #[test]
    fn the_top_end_rolls_off_and_the_mids_pass() {
        let mut bbd = BucketBrigade::new(SR);
        let tone = |bbd: &mut BucketBrigade, hz: f64| {
            bbd.reset();
            let x: Vec<f32> = (0..SR as usize).map(|i| (TAU * hz * i as f64 / SR as f64).sin() as f32).collect();
            let y: Vec<f32> = x.iter().map(|&v| bbd.process(v, 10.0)).collect();
            bin_amp(&y[SR as usize / 2..], hz)
        };
        let mid = tone(&mut bbd, 500.0);
        let top = tone(&mut bbd, 10_000.0);
        assert!((mid - 1.0).abs() < 0.02, "500 Hz at {mid}");
        let drop_db = 20.0 * (top / mid).log10();
        assert!(drop_db < -9.0, "10 kHz only {drop_db:.1} dB down");
    }

    #[test]
    fn a_moving_clock_bends_the_pitch_without_clicks() {
        // A sweeping delay is a pitch change, as on the hardware; the output stays smooth.
        let mut bbd = BucketBrigade::new(SR);
        let mut last = 0.0f32;
        let mut biggest_step = 0.0f32;
        for i in 0..SR as usize {
            let t = i as f64 / SR as f64;
            let delay = 8.0 + 4.0 * (TAU * 0.7 * t).sin() as f32;
            let y = bbd.process((TAU * 300.0 * t).sin() as f32, delay);
            if i > 2_000 {
                biggest_step = biggest_step.max((y - last).abs());
            }
            last = y;
        }
        // A 300 Hz sine at full scale moves by at most 0.04 a sample; the bend adds a little.
        assert!(biggest_step < 0.06, "{biggest_step}");
    }

    #[test]
    fn silence_stays_silent_and_flushes() {
        let mut bbd = BucketBrigade::new(SR);
        bbd.process(1.0, 5.0);
        for _ in 0..2_000_000 {
            bbd.process(0.0, 5.0);
        }
        let y = bbd.process(0.0, 5.0);
        assert_eq!(y, 0.0);
    }
}
