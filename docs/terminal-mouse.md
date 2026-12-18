# Mouse input in a terminal

If a remote program enables mouse tracking, Rusterm forwards clicks and scrolling to that program. Hold Shift while dragging to select text locally. Press Ctrl+Shift+C to copy it.

The program chooses how the terminal sends coordinates. On a wide screen, the choice affects where clicks work.

| Mode | Last addressable row or column |
| --- | --- |
| Legacy mouse reports | 223 |
| UTF-8 coordinates, mode 1005 | 2015 |
| SGR coordinates, mode 1006 | The edge of the terminal grid |

Rusterm ignores a click outside the active mode's range. For a wide terminal, use SGR mouse reporting if the remote program supports it.

See the [xterm mouse protocol](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html) for the wire format.
