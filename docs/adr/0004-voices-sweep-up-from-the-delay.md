---
status: accepted (built)
---

# Voices sweep up from the Delay knob, the dry path is untouched, and feedback is capped

Each voice's delay is `Delay + Depth × (LFO + 1) / 2`: the LFO sweeps it from the Delay knob up by the Depth, never below. That keeps every setting meaningful (the shortest delay is what the knob says, so Depth can't drive a voice into zero delay and a flanger-like comb at the bottom of its sweep) and makes Depth 0 a plain delayed copy.

The dry signal never passes through anything but the output gain, so the plugin reports no latency (`set_latency_samples(0)` in `activate`), and at Mix 0 the dry signal comes out bit for bit, since 0 dB is exactly a gain of 1. The voices are summed and scaled by 1/√(voices), so adding voices keeps the loudness about the same.

Feedback takes the voices' average, not their sum, through a one-pole 6 kHz high-cut, and is limited to ±70%. With every path in the loop at a gain of 1 or less, the loop gain stays below 0.7 at every frequency, so it can't run away, and the high-cut makes repeats darken the way analogue delay lines do. Larger amounts turn a chorus into a flanger, which is a plugin of its own.

## Considered Options

- **Sweeping around the delay (± Depth / 2):** the usual textbook form, but the shortest delay then depends on two knobs, and a large depth with a short delay reaches zero.
- **Feedback from the summed voices:** with four voices in phase, the loop gain reaches 4 × feedback and goes unstable.

## Consequences

- `stable_at_max_feedback` checks the bound at ±70% with one and four voices in every mode, and `no_nans_or_denormals_at_extreme_settings` that tails decay to exact zero (states below 1e-20 are flushed).
- The low cut and width act on the wet signal only, so the dry low end stays as it was.
