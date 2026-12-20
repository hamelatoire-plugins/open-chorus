# Open Chorus

A stereo chorus in VST3 and CLAP formats (plus Audio Unit on macOS), written in Rust with
[nice-plug](https://codeberg.org/RustAudio/nice-plug) and egui: one to four delayed copies of
the signal, each swept by an LFO, locked to your song's tempo if you like, blended back with
the dry sound.

<img src="docs/screenshots/plugin.png" alt="Open Chorus's simple view in Classic mode with two voices: the delay of each voice over time as cyan and purple waves, the LFO's sine with a dot for each voice, input and output meters with a dry/wet bar, and one row of knobs: rate, depth, voices, width and mix" width="760">

- **Simple and advanced views.** The simple view shows Rate, Depth, Voices, Width and Mix,
  with the mode and preset in the header. The advanced view adds tempo sync, Spread, Delay,
  Feedback, Low cut and Output. Hidden controls keep working, and the simple view names any
  that are changed (click the orange line to open the advanced view), so nothing shapes the
  sound out of sight. The view is saved with the session
  ([ADR 0013](docs/adr/0013-simple-and-advanced-views.md)).

<img src="docs/screenshots/simple-with-hidden-settings.png" alt="Open Chorus's simple view with the Tempo Swirl preset: three voices in Lush mode synced to 2 bars, and an orange line reading Also set in Advanced: Sync, Feedback, Low cut" width="760">

<img src="docs/screenshots/advanced.png" alt="Open Chorus's advanced view: the modulation knobs with spread and the Hz/Sync switch, the delay, feedback and low cut knobs, and the width, mix and output knobs" width="760">

- **Three modes**: **Classic** (a sine LFO, every voice around the same delay), **Ensemble**
  (subtle and wide: a triangle LFO with a faster shimmer on top and a darker wet sound) and
  **Lush** (each voice at a longer delay than the one before, for a thick sound).
- **Eight factory presets** in the header's Preset menu, in both views, across all three modes: Subtle
  Doubler, Clean 80s Guitar, String Ensemble, Wide Vocal, Lush Pad, Tempo Swirl, Bass Chorus
  and Seasick Vibrato. A preset sets every knob except Output, goes through the host so it can
  be undone, and the menu reads "Custom" once a knob moves
  ([ADR 0011](docs/adr/0011-factory-presets.md)).
- **User presets** in the same menu: save the current settings under a name, load them later and
  delete them. Each is a JSON file in `Documents\Hamelatoire\Open Chorus\Presets` (on macOS,
  `~/Library/Audio/Presets/Hamelatoire/Open Chorus/Presets`), so it can be copied or shared. The
  Folder button opens that folder ([ADR 0014](docs/adr/0014-user-presets.md)).
- **Two characters**: **Clean**, an interpolated delay line, or **BBD**, a bucket-brigade delay
  like an analogue chorus pedal, with a darker top, a steeper low cut and the left and right
  voices a little apart ([ADR 0020](docs/adr/0020-bucket-brigade-character.md)).
- **1 to 4 voices**, spread evenly through the LFO's cycle. Changing the count fades voices in
  and out instead of clicking.
- **Rate** from 0.02 to 10 Hz, or **synced** to the host's tempo from 8 bars to 1/32
  (straight, dotted or triplet). Synced, the LFO follows the song position, so it moves the
  same way on every playback.
- **Depth** (0 to 10 ms of sweep) and **Delay** (1 to 30 ms), the shortest delay the voices
  sweep up from. At 0 depth the chorus is a plain delayed copy.
- **Spread**: how far ahead the right channel's LFO runs of the left's, up to 180°.
- **Feedback** from -70% to +70%, through a high-cut in the loop, for a more metallic, flanged
  colour.
- **Low cut** on the chorused sound only, so the low end stays tight and mono.
- **Width** of the chorused sound from mono to twice as wide, **Mix** with the dry sound (at
  0% the dry signal comes through bit for bit) and **Output** gain.
- The **delay of each voice over time** for both channels, the **LFO's shape** with where each
  voice is in it, the mix, and **input and output meters**.
- Mono or stereo, with no latency. Drag the corner to resize the window. Drag a knob up or down
  to turn it, hold Shift for fine steps, and double-click to reset it. From the keyboard, Tab
  moves between controls and the arrows and Page Up and Down turn a knob
  ([ADR 0019](docs/adr/0019-accessibility.md)).
- **Update notice**, off by default: turn it on in the menu under the plugin's name and it asks
  GitHub once a day whether a newer release is out. It only links to the release page
  ([ADR 0016](docs/adr/0016-opt-in-update-check.md)).

## How it works

Each channel writes into its own delay line. Every voice reads it at a delay that the LFO
moves up from the Delay knob by up to the Depth, using 4-point Hermite interpolation between
samples, so the delay can glide smoothly without zipper noise. The voices are summed (scaled so
adding voices doesn't make it much louder), part of their average is fed back into the delay
line through a one-pole high-cut, and the sum goes through the low cut and width before the
mix. [`src/delay.rs`](src/delay.rs) and [`src/lfo.rs`](src/lfo.rs) are the building blocks,
each with its own tests; [`src/chorus.rs`](src/chorus.rs) wires them together. Nothing is
allocated on the audio thread.

Decisions behind the design, and the alternatives that were turned down, are recorded in
[`docs/adr/`](docs/adr). Check there before changing how something works. An ADR marked
`proposed` isn't built on `main` yet.

## Building

```sh
cargo xtask bundle chorus --release
```

This writes `target/bundled/OpenChorus.vst3` and `OpenChorus.clap`. On Windows, copy them to
`C:\Program Files\Common Files\VST3` and `C:\Program Files\Common Files\CLAP`, or use the
installer below.

Every push to `main` and every pull request is built for Windows, Linux and macOS (universal:
Apple Silicon and Intel) by `.github/workflows/build.yml`. The bundles are attached to each run
as artifacts. A pull request that only changes the website or documentation (`site/`, `docs/`,
`.claude/`, `.github/workflows/pages.yml` or any `.md` file) skips the build steps, so its
required checks pass at once.

The macOS build also has `OpenChorus.component`, an Audio Unit for Logic, GarageBand and other
hosts that only load Audio Units. It's the CLAP wrapped with
[clap-wrapper](https://github.com/free-audio/clap-wrapper), with the CLAP inside it, so it works
on its own. To build it on a Mac, run `./au/build.sh` after
`cargo xtask bundle-universal chorus --release`. CI checks it with Apple's `auval`.

`OpenChorus AUv3.app` carries the same plugin as an AUv3 extension, for hosts that load only
AUv3. Copy it to `/Applications` and open it once so macOS lists the extension. To build it, run
`./au/build-auv3.sh` (needs Xcode).

The macOS builds aren't signed, so macOS blocks them at first. After copying them to
`~/Library/Audio/Plug-Ins/VST3`, `~/Library/Audio/Plug-Ins/CLAP` and
`~/Library/Audio/Plug-Ins/Components`, clear the quarantine flag with
`xattr -dr com.apple.quarantine` on each bundle.

There's also a standalone app:

```sh
cargo run --release --bin chorus-standalone -- --input-device ""
```

An empty `--input-device` lists the available inputs. Pass one of the names to process it. If
WASAPI complains about the buffer size, pass `--sample-rate` and `--period-size` to match the
interface, such as `--sample-rate 44100 --period-size 1024`. The standalone has no transport,
so a synced LFO runs at 120 BPM.

### Installing on Windows with the wizard

Download `open-chorus-<version>-windows-setup.exe` from the
[latest release](https://github.com/hamelatoire-plugins/open-chorus/releases/latest) and run
it. It asks for administrator rights, then has a checkbox for each format: VST3 goes to
`C:\Program Files\Common Files\VST3` and CLAP to `C:\Program Files\Common Files\CLAP`. Run it
again to update. The installer isn't signed, so SmartScreen may warn about it. Choose
"More info", then "Run anyway".

To build the installer yourself, install [Inno Setup](https://jrsoftware.org/isinfo.php) 6,
bundle the plugin, then run `installer/windows/build.ps1`:

```powershell
cargo xtask bundle chorus --release
./installer/windows/build.ps1
```

It writes the installer to `target/installer/`.

### Installing on macOS with the installer

Download `open-chorus-<version>-macos.pkg` from the
[latest release](https://github.com/hamelatoire-plugins/open-chorus/releases/latest) and open it.
Choose **Customize** to untick formats. The plugin (universal: Apple Silicon and Intel) goes to
`/Library/Audio/Plug-Ins/VST3`, `.../CLAP` and `.../Components` (the Audio Unit), and the
AUv3's app to `/Applications` (open it once), so the installer asks for an administrator password. Open a newer one to update.

The package isn't signed or notarized yet, so macOS refuses to open it at first:

- **macOS 15 Sequoia and later:** click **Done**, open **System Settings → Privacy & Security**,
  scroll down to the message about the package and click **Open Anyway**, then confirm with your
  password.
- **macOS 14 and earlier:** Control-click (or right-click) the package in Finder, choose
  **Open**, then **Open** again in the dialog.

Plugins installed by the package aren't quarantined, so they load without the `xattr` step the
zip needs. If you copied the plugin to `~/Library/Audio/Plug-Ins` before, delete that copy so
your host doesn't list it twice. macOS has no uninstaller for packages: to remove the plugin,
delete its bundles from the folders above, then forget its receipts:

```sh
pkgutil --pkgs | grep com.hamelatoire.open-chorus
sudo pkgutil --forget com.hamelatoire.open-chorus.vst3   # and .clap, .au, .auv3
```

To build the package yourself on a Mac, bundle the plugin and the Audio Units as above, then run
`./installer/macos/build.sh`. It writes the package to `target/installer/`. See
[ADR 0012](docs/adr/0012-macos-installer-with-pkgbuild.md).

### Installing on Linux with a package

Each release has a package for each distribution family, from the
[latest release](https://github.com/hamelatoire-plugins/open-chorus/releases/latest):

- Debian and Ubuntu: `open-chorus-<version>-linux-amd64.deb`, with `sudo apt install ./<file>`
- Fedora: `open-chorus-<version>-linux-x86_64.rpm`, with `sudo dnf install ./<file>`
- Arch: `open-chorus-<version>-linux-x86_64.pkg.tar.zst`, with `sudo pacman -U ./<file>`

The plugins go to `/usr/lib/vst3/OpenChorus.vst3` and `/usr/lib/clap/OpenChorus.clap`, where hosts
look by default. Installing needs root. Remove the plugin with the same package manager:
`sudo apt remove open-chorus`, `sudo dnf remove open-chorus` or `sudo pacman -R open-chorus`.

Without root, copy the bundles into `~/.vst3` and `~/.clap` from the zip instead. Then your host
may list the plugin twice if the package is installed too.

To build the packages yourself, bundle the plugin, then run `./installer/linux/build.sh`. It
builds whichever of `dpkg-deb`, `rpmbuild` and `makepkg` is installed, and writes to
`target/installer/`. Run `makepkg` as a normal user. See
[ADR 0015](docs/adr/0015-linux-packages.md).

## Tests

```sh
cargo test --lib
```

The tests check that mix 0 passes the input through bit for bit (negative zero, denormals and
loud peaks included) in every mode, that depth 0 is a pure delayed copy (exact at a whole
number of samples, and a correctly shifted sine at a fractional delay), that Hermite
interpolation is exact on whole delays and straight lines, that the LFO sweeps the delay from
the Delay knob up by the Depth, that voices are spread through the cycle and Spread offsets the
right channel, Lush's staggered delays, that nothing produces NaNs or denormals at extreme
settings or from NaN and infinite input and the tail decays to silence, that it stays stable
and bounded at maximum positive and negative feedback, the synced rates and the phase locked to
the song position, that width 0 makes the wet signal mono, mono input, that changing the voice
count doesn't click, the low cut, that processing never allocates, and that every factory
preset names real parameters within their ranges, stays free of NaNs and is recognised by the
menu until a knob moves. The user preset tests check that a saved preset loads back to the same
values, that unknown and missing parameters are handled, that bad files are skipped, and that
names are made safe for file names. The host tests check that the output doesn't depend on the
host's block size, at every common sample rate and without a tempo, and the Bucket brigade's
delay, roll-off, low cut and crossfade have their own.

## Releases

To publish a [release](https://github.com/hamelatoire-plugins/open-chorus/releases), add a
label to the pull request before merging it:

| Label           | Example         |
| --------------- | --------------- |
| `release:patch` | 0.1.4 → 0.1.5   |
| `release:minor` | 0.1.4 → 0.2.0   |
| `release:major` | 0.1.4 → 1.0.0   |

A merge without one of these labels publishes nothing. The release has the VST3 and CLAP
bundles for Windows, Linux and macOS attached, the Audio Units in the macOS zip, the Windows and macOS installers, and the Linux
packages. To publish a specific version, push a tag such as `v0.2.0`. See
[ADR 0008](docs/adr/0008-release-label-on-the-pull-request.md).

After a release, run `/update-website` in Claude Code. The skill in
`.claude/skills/update-website/` compares the site in `site/` with what the release contains,
then opens a pull request for whatever is out of date.

## Licence

GPL-3.0-or-later; see `COPYING`.
