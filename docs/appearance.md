# Appearance

Open Appearance with the palette button in the title bar. Try Graphite, North, Pine or Plum for a dark workspace, or Day for a light one. The sample below the presets shows the tab and shell together.

Edit any of the six swatches by typing a hex value such as `#86C8FB`. You can change the window, panels, text and accent, plus the terminal background and foreground. The cursor uses the accent color.

Choose Save to apply the colors to current and future tabs. Programs that request explicit ANSI or RGB colors keep them. Press Esc or choose Cancel to discard the preview.

## Terminal font

Select Terminal font in the same window. Search the installed font families and pick a monospaced face. Use the controls to adjust size from 10 to 36 pixels, add up to 12 pixels between lines and choose a block, bar or underline cursor. The sample uses the terminal renderer. A color preset keeps your font and cursor. Reset font and cursor leaves the colors in place.

After saving, each terminal measures the new grid when it becomes visible. Moving between monitors updates the grid, mouse coordinates and text area reports for the new display scale. A terminal program can still set or hide its own cursor.

Rusterm saves colors and font settings together in `%LOCALAPPDATA%\Rusterm\palette.json`. If it cannot read the file at startup, it uses Graphite. To reset the colors, choose Graphite and save.
