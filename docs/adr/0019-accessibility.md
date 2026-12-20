# Keyboard control, contrast and colour vision in the editor

Following Open Bass Pedalboard's ADR 0068, which audits an egui editor that paints its own controls.

## Decision

- **Keyboard:** knobs take focus with Tab and show a ring. Arrow keys step 1%, Page Up and Down 10%, a tenth as far with Shift. A choice or whole-number knob (Voices, the note length) moves at least one step per press. Buttons already click with Space and Enter.
- **Names:** each knob gives egui a `WidgetInfo` with its name and value.
- **Contrast:** secondary text goes from grey 80 (2.0:1 on the panels) to grey 136, the smallest neutral grey with 4.5:1 on every panel. Controls that do nothing on a mono track keep grey 80 and read as off. Tests hold the palette to 4.5:1.
- **Colour vision:** the four voice colours stay at least CIE76 10 apart under simulated protanopia, deuteranopia and tritanopia, so they are unchanged, and a test holds that. The closest pair is cyan and green for a tritanope (10.3).

## Not done

Screen readers still see nothing: egui-baseview does not pass egui's AccessKit tree to the OS, so it needs a per-OS bridge, a piece of work of its own. Text sizes are unchanged.

## Layout

The header was already wider than the window before this work: the Delete and folder buttons and the meters were clipped. The "PRESET" label is gone, the gaps are tighter and the tempo moved to the LFO panel, so everything fits at the 960 × 580 minimum.
