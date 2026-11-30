---
status: accepted (built)
---

# A synced LFO follows the song position

`src/lfo.rs` comes from Open Auto Filter. When the rate is synced and the host is playing, each block sets the LFO's phase from the host's position in beats divided by the cycle's length in beats, so the chorus sweeps the same way at the same place in the song on every playback, and survives tempo changes and loops. Free-running (in Hz, or synced with the transport stopped) the phase just advances, and it restarts when the transport starts. All voices and both channels take their phase from this one LFO plus a fixed offset (`voice / voices` of a cycle, and Spread for the right channel), so they stay in step with each other.

## Considered Options

- **Only setting the rate from the tempo:** simple, but the sweep's position would depend on where playback started.
- **A separate LFO per voice:** slightly different rates sound richer, but synced voices would drift off the beat.

## Consequences

- Without a host tempo (the standalone), a synced LFO runs at 120 BPM.
- Ensemble's faster shimmer runs at a whole multiple (7×) of the LFO's phase, so it stays locked to the beat too.
