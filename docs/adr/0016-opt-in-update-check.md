# An opt-in check for a newer version

The plugin ships through GitHub releases and nothing told a user that a newer one existed. This follows Open Bass Pedalboard's ADR 0051, which compares the version sources and HTTP crates; `src/update_check.rs` is a port of it pointed at this repository.

## Decision

- **Off by default.** The plugin made no network calls before, so the user turns the check on, in the menu under the plugin's name in the header. The menu says what is sent: the IP address and a `User-Agent` of `OpenChorus/<version>`. No identifiers, and nothing is downloaded or installed.
- **Source:** `releases/latest/download/latest.json`, which the release job now writes, with the GitHub REST API only as a fallback when that file is missing. A release URL outside this repository is refused.
- **When:** at most once a day, on a background thread started when the editor opens, with a 5-second timeout and a 64 KiB limit. Every failure is silent. `process` never touches it.
- **State:** `update.json` in the per-user data folder (`open-chorus/`), shared by every instance. It is not a parameter and not saved in sessions.
- **The notice:** the title in the header turns orange and reads NEW, and the menu offers the release page, Skip this version and Dismiss.
- **Crate:** `ureq` 3 (MIT OR Apache-2.0), with its default rustls TLS.

## Consequences

- Releases made before this one carry no `latest.json`, so the first notice appears for the release after the first one that does.
- The plugin's binary grows by the HTTP and TLS code. The size was not measured separately.
- The redirect to `latest.json` has not been checked against a real release yet. A missing file falls back to the REST API.
