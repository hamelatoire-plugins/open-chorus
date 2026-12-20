# Host tests and validators

Following Open Bass Pedalboard's ADRs 0069 and 0078.

## Block size

The pedalboard's output depended on the host's block size because an order change waited for the end of a chunk. This engine has no such step: smoothing, fades and LFO all advance per sample, and a synced LFO is relocked to the song position at each block. `src/host_tests.rs` checks it: blocks of 1 to 4096 frames give the same output as one block, for every mode and character, mono and stereo, at 44.1 to 192 kHz. No fix was needed.

## Latency

The plugin reports zero latency, only from `activate()`, as CLAP 1.2 requires. No parameter changes it: the dry path is never delayed (ADR 0004) and the bucket brigade's delay is the effect itself.

## Validators

A `validate` job in `build.yml` runs `clap-validator` 0.4.1 on the CLAP (Windows and Linux) and `pluginval` 1.0.4 at strictness 5 on the VST3 (Windows). It has `continue-on-error` and is not in the ruleset, so a failure shows on a pull request without blocking it. `auval` still runs in the macOS job.
