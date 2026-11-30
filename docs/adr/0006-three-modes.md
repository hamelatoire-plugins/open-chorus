---
status: accepted (built)
---

# Three modes for the classic chorus flavours

Choruses people reach for tend to fall into a few flavours, so the Mode switch picks one, with generic names and no product names:

- **Classic:** a sine LFO, every voice around the same delay. The plain one- or two-voice chorus.
- **Ensemble:** a triangle LFO with a faster, shallower sine (7× the rate, 15% of the depth) on top, and the wet signal through an 8 kHz high-cut. The subtle, wide, slightly dark "ensemble" sound of the old bucket-brigade units, best with Spread at 180°.
- **Lush:** a sine LFO with each voice's delay staggered, the last voice's 60% longer than the first's, so the voices don't sit on top of each other. Thick multi-voice pads and strings.

The mode only changes the shape, the stagger, the shimmer and the wet high-cut (`Mode` in `src/chorus.rs`); every knob keeps its meaning in all three.

## Considered Options

- **A knob for each of those (shape, stagger, shimmer, tone):** more flexible, but four more knobs that mostly make sense in a few combinations.
- **Presets instead of modes:** hosts handle presets differently, and a mode is one automatable switch.

## Consequences

- The mode's `#[id]`s (`classic`, `ensemble`, `lush`) are saved by hosts. Add new modes beside them rather than renaming.
- Ensemble at depth 0 is still a pure delay, just darker; Lush at depth 0 is several delays.
