# Shapes

A one-form sample that draws lines, boxes and circles on a PictureBox when
**Draw** is pressed. It is the companion to the [fractal sample](../fractal/),
which draws pixel by pixel: this one draws with the shape statements.

```
oxbasic ide examples/shapes/shapes.oxproj
```

Press **Run** (⌘R), then **Draw**. The picture is built in four groups, and it
is shown after each one.

| What | Where |
|---|---|
| `picShapes` | a 640 × 480 PictureBox, empty until Draw is pressed |
| `cmdDraw` | the **Draw** button; its `Click` runs `DrawShapes` |
| `lblStatus` | shows the group being drawn, then the finished size |

The code in `Form1.bas` draws, in order:

* a grid of lines, every 40 pixels;
* 16 rays from the centre, each a different colour;
* 10 concentric circles around the centre;
* a filled box in the top-left corner and an outlined box in the bottom-right.

The colours come from `Pal()`, the same rainbow ramp the fractal uses. The
statements used are `Line` (with a colour, and the `B` and `BF` box forms),
`Circle`, and `Cls`, as in `docs/controls.md`. `DoEvents` runs after each group,
so a draw shows its progress and Stop (or closing the window) ends it.

The sample is covered by a test, `the_shapes_sample_draws_and_finishes`, which
loads the project, presses Draw, and checks the picture holds the 58 shapes the
code draws, 10 of them circles.

