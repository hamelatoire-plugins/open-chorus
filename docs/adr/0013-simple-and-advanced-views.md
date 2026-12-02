---
status: accepted (built)
---

# Simple and advanced views

The window has two views, picked with SIMPLE and ADVANCED at the top:

- **Simple** (the default) shows Rate, Depth and Voices under Modulation, and Width and Mix under Output. Those are what most people reach for on a chorus: how fast, how deep, how thick, how wide and how much. The rest of the row says what the advanced view adds.
- **Advanced** adds the Hz/Sync switch, Spread, Delay, Feedback, Low cut and Output: the same three sections of knobs as before this change.

Both views keep the header's Mode buttons (Classic, Ensemble, Lush) and the Preset menu, since the mode is the biggest choice about the sound and a preset is the quickest way to a good one. The graphs and meters are the same in both views, and the window keeps its size.

While Sync is on, the simple view's Rate knob sets the note length, as in the advanced view, so a synced preset can still be sped up or slowed down without leaving the simple view. Turning Sync on or off is advanced only.

The view only changes what's drawn. Every parameter stays the same in both views: hidden ones keep their values, keep shaping the sound, and stay automatable. Switching views never changes the audio.

When a control the simple view hides is away from its default, the simple view says so in orange ("Also set in Advanced: Sync, Feedback, Low cut"). Clicking that line opens the advanced view. `ChorusParams::hidden_changes` decides what counts: Sync, Spread, Delay, Feedback, Low cut and Output. The note length isn't in the list because the simple view shows it while it matters, and the Hz rate does nothing while Sync is on.

The view is saved with the session in a `#[persist = "advanced_view"]` field, not a parameter, so hosts don't list it among the automatable parameters.

This follows Open Compressor's ADR 0012.

## Considered Options

- **Delay in the simple view:** it sets where the voices sit, but Depth and the mode change the sound more audibly, and most presets leave it near the default.
- **Feedback in the simple view:** it pushes a chorus towards a flanger, which is a step past what the simple view is for.
- **Hide the advanced controls behind a collapsible panel that grows the window:** hosts handle a plugin resizing itself unevenly, and the window size is the user's choice.
- **Reset the hidden controls when switching to simple:** switching views would change the sound, and switching back would lose settings.
- **A parameter for the view:** it would show up in the host's automation list, and automating a view makes no sense.

## Consequences

- `advanced_view` is a saved identity like the parameter IDs: renaming it resets every saved session to the simple view.
- Sessions saved before this change open in the simple view, with any changed advanced controls named in orange.
- Most factory presets set some advanced controls, so picking one in the simple view shows the orange line. That's intended: it tells the user where the rest of the preset's sound comes from.
- A new control has to be put in one view or the other. If it goes in the advanced view only, add it to `hidden_changes`.
- `simple_view_flags_hidden_controls_that_shape_the_sound` and `the_view_is_saved_with_the_session` cover the warning and the saving. How the views look still needs checking in a host or the standalone.
