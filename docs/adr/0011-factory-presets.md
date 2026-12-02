---
status: accepted (built)
---

# Factory presets set every parameter but the output, through the host

A blank chorus asks a lot of someone who just wants a doubled guitar or a wide pad, so the editor's header has a **Preset** menu with eight factory presets covering all three modes (ADR 0006): Subtle Doubler, Clean 80s Guitar, String Ensemble, Wide Vocal, Lush Pad, Tempo Swirl, Bass Chorus and Seasick Vibrato. They live in `src/presets.rs` as lists of parameter values by ID, in plain units, and follow the same design as the other plugins in the family:

- **A preset sets every parameter except the kept ones.** One it doesn't list goes back to its default, so a preset always lands on the same sound whatever came before. The only kept parameter is **Output**: the level after the mix is about the track, not the sound. Unlike most effects, a chorus's **Mix** is part of its sound (fully wet is vibrato, a third wet is a doubler), so presets set it.
- **Presets go through the host.** Applying one begins, sets and ends a gesture on each parameter through the `GuiContext`, exactly like turning the knobs, so the host records it for undo and automation and saves it with the session.
- **The menu shows the matching preset or "Custom".** It compares every non-kept parameter with each preset on every frame. Once a knob moves away from the preset, the menu reads "Custom". Nothing is stored about which preset was picked, so there's no state to get out of step with the knobs.

## Considered Options

- **The host's own preset system (VST3 programs, CLAP preset discovery):** each host handles these differently, and some not at all. A menu in the editor works the same everywhere.
- **Keeping Mix as well as Output:** what the other plugins do, but a vibrato preset would then need the user to turn Mix up by hand.
- **Setting the parameters directly without the host:** not undoable, and the host wouldn't know the parameters changed.

## Consequences

- A preset names parameters by `#[id]`, so a renamed ID breaks it; `presets_name_real_parameters_in_range` catches that, along with values out of range and duplicate names.
- Applying a preset is one undo step per parameter in hosts that don't group gestures.
- New presets go at the end of `PRESETS`; their order is the menu's order.
- User presets (ADR 0014) share the menu. They're saved as files, not in `PRESETS`, and follow the same rules: they set every parameter but Output, and they go through the host.
