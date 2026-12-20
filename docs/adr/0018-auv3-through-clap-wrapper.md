# A macOS AUv3, wrapped by clap-wrapper like the AUv2

Some hosts load only AUv3 extensions, which run out of process in a sandbox. clap-wrapper v0.18.0, already pinned for the AUv2 (ADR 0010), can wrap the same universal CLAP a second time. This follows Open Bass Pedalboard's ADR 0073, and no Rust changes.

## What is built

- `au/CMakeLists.txt` adds an appex and the host app that carries it, only under the Xcode generator. `au/build-auv3.sh` builds `target/bundled/OpenChorus AUv3.app`; it needs Xcode, and macOS 12 or later.
- `au/clap-wrapper-main-thread.patch` makes clap-wrapper's CLAP thread check answer for AppKit's main thread only. Without it nice-plug touches its editor window from an XPC queue and the extension aborts.
- `au/auv3.entitlements` allows the sandbox and network client access, for the update check (ADR 0016).
- CI registers the extension with `pluginkit` and runs `auval -v aufx Chr3 Hmlt`.
- The macOS installer (ADR 0012) has a fourth choice that installs the app to `/Applications`. The installer runs no scripts, so the user opens the app once to register the extension.

## Identity (permanent)

- An effect (`aufx`), manufacturer `Hmlt`, subtype **`Chr3`**, not the AUv2's `Chrs`, so each saved project reopens the format it was saved with.
- Bundle identifiers: the app is `com.hamelatoire.chorus-auv3`, the appex `com.hamelatoire.chorus-auv3.extension`.
- Installer package identifier: `com.hamelatoire.open-chorus.auv3`.

## Consequences

- In the sandbox, user presets and the update-check setting live in the extension's container, apart from the other formats.
- Builds are ad-hoc signed; proper distribution needs a Developer ID and notarisation.
- The bundle installer in `open-plugins-bundle` does not include the AUv3.
