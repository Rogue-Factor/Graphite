# Graphite Desktop for Linux

Issues are ignored, it's my fork for working on my work, no support, no fucks given. The Graphite team is an awesome group of people, but I needed some things to work on my Linux machine that I didn't want to wait for. They have a strict anti-AI policy, that's understandable, I'm not part of the team nor is anything I do here endorsed by them. If you use this fork, that's on you.

OpenAI Codex generated the experimental code and helped profile it.

[Upstream on GitHub](https://github.com/GraphiteEditor/Graphite)

---

## What I added to my fork

### Draw roads from a single centerline

I wanted to draw a street once, branch a narrower road off it, and change the width later without redrawing both edges. The **Road** tool keeps the centerline editable and generates the surface and border together.

| Hold Shift to preview a cut | Press Shift+Delete to repair both ends |
| --- | --- |
| ![A narrow red connector between two green roads. Each junction has its own repair radius.](desktop/experiments/images/road-preview.png) | ![The connector is gone and both remaining roads curve smoothly through the former junctions.](desktop/experiments/images/road-repaired.png) |

Click a stretch and hold **Shift**. Red shows what will disappear. Green shows the roads that will remain. Scroll near either junction to adjust that end independently. Release Shift to cancel, or press **Delete** while holding Shift to commit. **Ctrl+Z** restores the network in one step.

The repair keeps deliberate width and elevation changes. A four-way junction can become a T. Disconnected pieces can move and resize independently with Road, even when they share a layer. A second route around the block keeps the network connected.

| In the Road tool | Gesture |
| --- | --- |
| Draw a straight segment or curve | Click to place points, drag as you place one to shape the curve, then right-click to finish |
| Start a branch from an existing road | Right-click the road or Shift-click it |
| Move a network or reshape a junction | Drag the road or one of its points |
| Bend a stretch | Ctrl-drag |
| Insert or remove a point | Double-click the road, or select a point and press Delete |
| Resize to the nearest junctions or ends | Scroll over the selected road. The taper scales with it |
| Resize the connected network | Hold W and scroll |
| Raise or lower a section | Alt-scroll |
| Swap which road passes over the other | Hover a disconnected crossing and press X |

Open **Details** for exact widths, colors, border thickness, section levels, bends and independent corner bevels. **Width point** adds a local taper. **Avoid** checks the width of the road including its border.

New streets join compatible roads at the same elevation. Hold **Alt** while placing and finishing to bypass joins. Moving a road leaves crossings disconnected unless you hold **J** through release. A crossing flip preserves the upper road’s borders and leaves the layer stack in place. Separating the roads on release clears that crossing’s override.

Automatic merging across layers is limited to simple roads with compatible paint and transforms. Use Road to edit flipped crossings. Other tools can bypass the crossing updates.

### Measure a map to scale

With **Distance**, trace a known route or select an object and click a measurement. For example, click the width of a one-mile scale bar, enter **1**, choose **mi** and click **Calibrate**. The document remembers its scale. Road lengths follow the centerline, so the two edges never double the distance.

Trace routes, track object width, height and path length, or switch between miles, kilometers, meters, feet, inches, centimeters and millimeters.

### Select, inspect and recolor

- **Pick underneath** opens a list of overlapping objects from the right-click menu. In Select, cycle with **J** or **Shift+J**, or hold **U** and scroll to highlight a candidate. Release U to select it.
- The **Inspector** puts common properties first. **Advanced** shows the full node controls. **F4** opens floating properties near the pointer.
- **Boolean operations and combined paths** have a result fill. Change it without recoloring the top child. **Use inherited fill** restores the original behavior.
- The shared **eyedropper** previews the color, opacity and sampling mode beside the pointer. Sample the visible composite, use **Grab top object** to retain the source paint’s alpha, or choose **Ignore transparency** for opaque source color. The mode survives restarts. A failed sample leaves the picker open.

### Pen, Freehand and high-refresh Linux drawing

- **Pen (P)** looks up nearby anchors using a spatial index and keeps the latest hover position for each preview.
- **Freehand (N)** buffers samples on long strokes, previews the stroke with its caps and joins, and commits the vector edits together on release. Escape cancels. **Smooth** fits curves incrementally. Turn it off for a polyline.
- **Ultra Smooth** filters out more wiggles when you release the mouse. It can round corners and remove small details, so it starts off.
- **Road** resolves connectivity once per drag and processes the latest pointer position on a 240 Hz preview schedule. Responsive previews can simplify overlays during slow drags. Enable **Full quality road previews** in Preferences to retain those details.

On my RX 7800 XT, the longest application update gaps in visible road replays fell from 20–43 ms to 8–10 ms. Some viewport updates still took longer than a 240 Hz refresh. I haven’t verified a locked 240 FPS.

[Linux setup, optional AMD XWayland launcher and benchmark data](desktop/experiments/README.md)
