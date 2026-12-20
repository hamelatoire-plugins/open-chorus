# A bucket-brigade character beside the clean delay

Open Bass Pedalboard's chorus research (its ADR 0041, with the tone helper of its ADR 0025) measured a bucket-brigade (BBD) delay, a 24 dB/octave low cut and offset left and right centres, and replaced its chorus with them. Here sessions already exist and the plugin is for any instrument, so it is a **choice**, not a replacement.

## Decision

A new parameter `character`: **Clean** (the default, `clean`) or **Bucket brigade** (`bbd`). A session or preset saved before it loads as Clean, and Clean's output is bit-identical to before (compared by hash across every mode).

Bucket brigade changes three things:

- **The delay:** each voice on each channel is its own brigade (`src/analogue.rs`): a 9 kHz anti-alias filter, sample and hold at a clock that sets the delay, and a 7 kHz reconstruction filter. **1024 buckets**, not the pedalboard's 512: this chorus reaches about 70 ms, where 512 buckets would clock near 7 kHz and alias. Ticks between two host samples interpolate the input, so the delay moves smoothly.
- **The low cut:** a second stage at the same corner, 24 dB/octave. The corner is still the Low cut knob, so "off" stays off. Its default stays 100 Hz, not a bass voicing.
- **Centres:** on a stereo signal the left voices sit at the delay × 6/7 and the right at × 8/7, the pedalboard's 12 and 16 ms around 14, scaled with the Delay knob.

Switching crossfades over 30 ms. A brigade that starts is filled from the clean line's recent past, so it neither dips nor replays old sound.

## Not ported

The pedalboard's ADR 0041 rejected or deferred the compander, hiss, a mono low band and an antiphase LFO, and so do we. Its tape, fuzz and drive parts of ADR 0025 belong to other plugins.

## Consequences

- About the same CPU as Clean with two voices, about a quarter more with four (release build, one machine).
- The brigade's clock never goes below about 14 kHz, so it has little of the aliasing grit of a real short-bucket chip at long delays.
- The factory presets are unchanged and all Clean.
- The sound has been checked by tests and measurements only. It still needs a listen on real material before release.
