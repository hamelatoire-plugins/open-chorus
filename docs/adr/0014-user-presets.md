---
status: accepted (built)
---

# User presets are JSON files in a per-user folder, handled by a module every plugin copies

Besides the eight factory presets (ADR 0011), users can save the current settings as a preset of their own, load it later from the same header menu, and delete it. All of it is in `src/user_presets.rs`, which has nothing specific to Open Chorus: the plugin passes in its name, its CLAP ID, the parameters a preset leaves alone (`presets::KEPT`) and its factory presets. Every Hamelatoire plugin copies that file unchanged, since the plugins share no crate. The design is the one [Open Lo-fi's ADR 0016](https://github.com/hamelatoire-plugins/open-lofi/blob/main/docs/adr/0016-user-presets.md) describes; this ADR notes what is specific to the chorus.

## Where the files go

One file per preset, `<name>.json`, in:

| System  | Folder                                                    |
| ------- | --------------------------------------------------------- |
| Windows | `Documents\Hamelatoire\Open Chorus\Presets`               |
| Linux   | `~/Documents/Hamelatoire/Open Chorus/Presets` (the XDG documents folder, else `~/.local/share`) |
| macOS   | `~/Library/Audio/Presets/Hamelatoire/Open Chorus/Presets` |

The editor's Folder button opens the folder in the file manager.

## The file

```json
{
  "format": 1,
  "plugin": "com.hamelatoire.chorus",
  "name": "My Doubler",
  "values": { "mode": 0.0, "voices": 2.0, "rate": 0.8, "depth": 6.0, "mix": 0.5 }
}
```

- `values` has every parameter, by its `#[id]`, as a **plain** value: the units the knob shows, switches as 0 or 1, choices by their index, the voice count as a number. The factory presets use the same form.
- The file name is the preset's name in the menu. `name` only brings back characters a file name can't hold.
- `plugin` is the CLAP ID, so a file dropped in another plugin's folder is skipped.

## Behaviour

- Loading goes through the host (`GuiContext`), one gesture per parameter, like a factory preset, so it's undoable and automatable. **Output** is saved in the file but left where it is on loading, the same rule as the factory presets.
- The menu shows the selected user preset's name while every parameter matches it, then the factory preset that matches, then "Custom".
- The selected user preset's name is a `#[persist]` field (`user-preset`), so it survives closing the editor and reloading the project. It's only written from the GUI thread and by the host's state loading, never read by `process`.
- Save asks for a name and asks before replacing an existing file. Delete asks first and removes the file. All file access is on the GUI thread; the audio thread never touches it.
- Unknown parameter IDs in a file are ignored and missing ones go back to their default. A file that isn't valid JSON, has the wrong types, a newer `format` or another plugin's ID is skipped and counted, never a panic.

## Considered Options

- **The host's own preset system:** differs per host and format, and doesn't move between hosts (ADR 0011).
- **Normalized values in the file:** a range change would silently turn every saved preset into a different sound.
- **A shared crate:** the plugins are separate repositories; a copied file with its tests keeps each one building on its own.

## Consequences

- Renaming `Plugin::NAME` moves the presets folder, and renaming the `user-preset` persist key drops the saved name from older sessions. Neither should change.
- A fix to `user_presets.rs` has to be copied to every plugin.
