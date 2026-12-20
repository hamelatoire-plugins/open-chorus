# Open Chorus

A stereo chorus plugin (VST3 and CLAP, plus an Audio Unit on macOS) in Rust, built with nice-plug and egui: one to four voices reading a delay line at delays swept by a tempo-synced LFO, with feedback, low cut, width and a dry/wet mix. `README.md` covers the features, how to build it and the release process. `docs/adr/` records why things are the way they are: read the ADR before changing what it covers. An ADR marked `proposed` isn't built on `main`.

## Commands

```sh
cargo test --lib                              # delay line, filters, LFO and engine tests
cargo xtask bundle chorus --release           # target/bundled/OpenChorus.vst3 and .clap
cargo run --release --bin chorus-standalone -- --input-device ""
```

Check changes to the editor in a host or the standalone, since the tests only cover the processing. Listen to changes to the delay, the modulation or the modes on real material too (guitar, keys, pads, vocals): the tests check delays, rates and stability, not how it sounds.

## Where things are

- `src/delay.rs`: the delay line with Hermite interpolation (ADR 0003), the one-pole high-cut and the low-cut high-pass.
- `src/analogue.rs`: the bucket-brigade delay of the Bucket brigade character (ADR 0020).
- `src/host_tests.rs`: block size, sample rates, missing tempo and latency (ADR 0017).
- `src/update_check.rs`: the opt-in check for a newer release (ADR 0016). `src/accessibility.rs`: keyboard steps and contrast maths (ADR 0019).
- `au/`: the AUv2 (ADR 0010) and AUv3 (ADR 0018) wrappers.
- `src/lfo.rs`: the shapes, the synced note lengths, and the phase locked to the song position (ADR 0005).
- `src/chorus.rs`: the engine: voice delays (ADR 0004), the modes (ADR 0006), voice fades and spacing, feedback, width, mix and output gain.
- `src/presets.rs`: the factory presets and the menu's matching (ADR 0011). A preset sets every parameter but Output; add new ones at the end.
- `src/user_presets.rs`: user presets as JSON files in the Documents folder (ADR 0014). It is copied unchanged from Open Lo-fi (its ADR 0016); a fix goes to every plugin, so don't edit it here.
- `src/lib.rs`: parameters, the host transport and what the editor reads. `src/editor.rs`: the window, with its simple and advanced views (ADR 0013). A new control goes in one view or the other; an advanced-only one also goes in `ChorusParams::hidden_changes`.
- `installer/`: the Windows wizard (`windows/`, ADR 0009), the macOS package (`macos/`, ADR 0012) and the Linux packages (`linux/build.sh`: .deb, .rpm and Arch, system-wide, ADR 0015).

## Rules the code depends on

- **Real-time safe `process`:** allocate nothing in `process` and never lock on the audio thread. `assert_process_allocs` fails debug builds that allocate in `process`, and `processing_never_allocates` makes the same check in the tests; keep it passing.
- **Mix 0 is bit-transparent and there's no latency:** the dry path is never delayed or filtered (`mix_zero_is_bit_transparent`, ADR 0004).
- **No NaNs or denormals out:** non-finite input is treated as silence, states and the feedback path are flushed, and feedback is capped at ±70% (`no_nans_or_denormals_at_extreme_settings`, `stable_at_max_feedback`).
- **Saved identities are permanent:** hosts save the parameter `#[id]`s, the enum variant `#[id]`s, the `advanced_view` persist key (ADR 0013), the `user-preset` persist key (ADR 0014), `CLAP_ID`, `VST3_CLASS_ID`, the AU's manufacturer and subtype codes in `au/CMakeLists.txt` (ADR 0010) and the AUv3's subtype and bundle identifiers there (ADR 0018), the installer's `AppId` (ADR 0009), the macOS package identifiers (ADR 0012) and the Linux package names (ADR 0015). Renaming one breaks every saved session or install, so add new ones beside the old ones.
- **GPL-3.0-or-later:** the project's licence (ADR 0002). A new dependency needs a GPL-compatible licence.

## Pull requests

- `main` only accepts pull requests, and a ruleset requires the checks `Build windows`, `Build linux` and `Build macos-universal` by name. Renaming the build job in `.github/workflows/build.yml` means updating the ruleset. Auto-merge is on, so a pull request can be set to merge once those checks pass.
- A merged pull request publishes a release only when it has a `release:patch`, `release:minor` or `release:major` label (ADR 0008). Leave the label to the user unless they name one.
- Commit with the GitHub noreply address. The repository is public, so personal email addresses, local paths and credentials stay out of commits.
- Stage files by exact path.
- Show visible changes with screenshots in the pull request description. For changes with nothing visible, say so instead.
- After a release, `/update-website` brings `site/` up to date with it.
