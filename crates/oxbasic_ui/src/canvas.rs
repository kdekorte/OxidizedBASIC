//! What a PictureBox (or the form) has drawn on it by `Line`, `PSet`,
//! `Circle` and `Cls`, kept as a list of shapes in the drawing's own
//! pixels, in the order they were drawn, so the window can paint them over
//! the control's background and picture. No GUI is needed here.

use oxbasic_runtime::DrawCmd;

/// One thing drawn, its colour settled (`0xRRGGBB`).
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Line {
        from: (f32, f32),
        to: (f32, f32),
        color: u32,
        /// `DrawWidth`, in pixels.
        width: f32,
        /// `DrawStyle` 0..=6.
        style: u8,
    },
    /// A box, outlined or filled.
    Rect {
        from: (f32, f32),
        to: (f32, f32),
        color: u32,
        filled: bool,
        /// The fill colour (`FillColor`) when it differs from the outline's
        /// (`None`: fill with `color`).
        fill_color: Option<u32>,
        fill_style: u8,
        rounded: f32,
        width: f32,
        style: u8,
    },
    /// An ellipse (a circle for `aspect` 1) or an arc of one.
    Ellipse {
        center: (f32, f32),
        radius: f32,
        aspect: f32,
        color: u32,
        filled: bool,
        fill_color: Option<u32>,
        fill_style: u8,
        /// An arc, in radians from 3 o'clock, counter-clockwise (VB).
        arc: Option<(f32, f32)>,
        /// The radii to the arc's ends are drawn too (a negative start or
        /// end in VB).
        spokes: (bool, bool),
        width: f32,
        style: u8,
    },
    /// Text `Print` put at the drawing's current point.
    Text {
        at: (f32, f32),
        text: String,
        color: u32,
        /// The font size it is drawn at (the control's `Font.Size`).
        size: f32,
    },
}

/// The pixels `PSet` set, kept as a real bitmap: a picture drawn a pixel at
/// a time (a fractal) has hundreds of thousands of them, far too many to
/// keep as shapes. It is painted under the shapes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Raster {
    /// Names this bitmap for the window's image; stays the same for as
    /// long as the canvas lives (0 until the first pixel).
    pub id: u64,
    /// Counts the changes, so the window knows when to rebuild its image.
    pub rev: u64,
    pub width: usize,
    pub height: usize,
    /// Row by row; 0 where nothing was drawn, else `0xFF000000 | 0xRRGGBB`.
    pub pixels: std::sync::Arc<Vec<u32>>,
}

impl Raster {
    /// Make the bitmap at least `w` by `h` pixels, keeping what was drawn.
    fn ensure(&mut self, w: usize, h: usize) {
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        if self.id == 0 {
            self.id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let (w, h) = (w.max(self.width), h.max(self.height));
        if (w, h) == (self.width, self.height) {
            return;
        }
        let mut pixels = vec![0u32; w * h];
        let old = self.width;
        for row in 0..self.height {
            pixels[row * w..row * w + old]
                .copy_from_slice(&self.pixels[row * old..(row + 1) * old]);
        }
        self.pixels = std::sync::Arc::new(pixels);
        self.width = w;
        self.height = h;
        self.rev += 1;
    }

    /// Set the pixel under `at`; a point outside the bitmap is clipped, as
    /// in VB.
    fn set(&mut self, at: (f32, f32), color: u32) {
        let (x, y) = (at.0.floor(), at.1.floor());
        if x < 0.0 || y < 0.0 || x >= self.width as f32 || y >= self.height as f32 {
            return;
        }
        let i = y as usize * self.width + x as usize;
        let px = 0xFF00_0000 | (color & 0xFF_FFFF);
        if self.pixels[i] != px {
            std::sync::Arc::make_mut(&mut self.pixels)[i] = px;
            self.rev += 1;
        }
    }

    /// `SetPixels`: write `w` by `h` colours, row by row from the top-left,
    /// in one pass. The first `w * h` values of `colors` are used; a short
    /// list leaves the rest unchanged. Each colour is `0xRRGGBB`.
    pub(crate) fn set_block(&mut self, w: usize, h: usize, colors: &[u32]) {
        self.ensure(w, h);
        let mut changed = false;
        let pixels = std::sync::Arc::make_mut(&mut self.pixels);
        for row in 0..h.min(self.height) {
            for col in 0..w.min(self.width) {
                let Some(&color) = colors.get(row * w + col) else {
                    break;
                };
                let px = 0xFF00_0000 | (color & 0xFF_FFFF);
                let i = row * self.width + col;
                if pixels[i] != px {
                    pixels[i] = px;
                    changed = true;
                }
            }
        }
        if changed {
            self.rev += 1;
        }
    }

    /// The `0xRRGGBB` of the pixel at `(x, y)`, or `None` where nothing was
    /// drawn or a coordinate is negative.
    pub fn pixel_at(&self, x: i64, y: i64) -> Option<u32> {
        if x < 0 || y < 0 {
            return None;
        }
        self.pixel(x as usize, y as usize)
    }

    /// The `0xRRGGBB` of the pixel at `(x, y)`, or `None` where nothing was
    /// drawn.
    pub fn pixel(&self, x: usize, y: usize) -> Option<u32> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let p = self.pixels[y * self.width + x];
        (p != 0).then_some(p & 0xFF_FFFF)
    }

    /// How many pixels were drawn.
    pub fn count(&self) -> usize {
        self.pixels.iter().filter(|p| **p != 0).count()
    }

    fn clear(&mut self) {
        if self.pixels.iter().any(|p| *p != 0) {
            std::sync::Arc::make_mut(&mut self.pixels).fill(0);
            self.rev += 1;
        }
    }
}

/// A drawing surface's shapes and its current point.
#[derive(Debug, Clone, PartialEq)]
pub struct Canvas {
    /// The pixels set with `PSet`.
    pub raster: Raster,
    /// The drawable area in pixels (the control's inside), which the bitmap
    /// is made to cover; set by the host from the control's size.
    pub extent: (usize, usize),
    pub shapes: Vec<Shape>,
    /// Where `Step` counts from and `Line -(x, y)` starts: the end of the
    /// last thing drawn (`CurrentX`, `CurrentY`).
    pub current: (f32, f32),
    /// `DrawWidth`: the pen's width in pixels (1 the default).
    pub draw_width: f32,
    /// `DrawStyle`: 0 solid (default), 1 dash, 2 dot, 3 dash-dot,
    /// 4 dash-dot-dot, 5 transparent, 6 inside solid.
    pub draw_style: u8,
    /// `FillColor` (`0xRRGGBB`), for the interior a `FillStyle` other than
    /// 1 (transparent) draws. VB's default is white.
    pub fill_color: u32,
    /// `FillStyle`: 1 transparent (the default) draws no interior; 0 solid
    /// and 2..=7 the hatch patterns.
    pub fill_style: u8,
    /// `ScaleMode`: 0 a custom scale (set by `ScaleLeft`/`ScaleTop`/
    /// `ScaleWidth`/`ScaleHeight`), 1 twips, 2 points, 3 pixels (the
    /// default), 4 characters, 5 millimeters, 6 centimeters, 7 inches.
    pub scale_mode: u8,
    /// `ScaleLeft`/`ScaleTop`: the scale coordinates of the surface's
    /// top-left corner (a custom scale).
    pub scale_left: f32,
    pub scale_top: f32,
    /// `ScaleWidth`/`ScaleHeight`: the surface's size in scale units, when
    /// the program set them (0: the mode's units).
    pub scale_width: f32,
    pub scale_height: f32,
}

/// The most shapes kept; the oldest go first (a program that draws every
/// frame can't grow without bound).
pub const MAX_SHAPES: usize = 20_000;

impl Default for Canvas {
    /// VB's defaults: a 1-pixel solid pen, a white `FillColor` and a
    /// transparent `FillStyle`.
    fn default() -> Canvas {
        Canvas {
            raster: Raster::default(),
            extent: (0, 0),
            shapes: Vec::new(),
            current: (0.0, 0.0),
            draw_width: 1.0,
            draw_style: 0,
            fill_color: 0xFF_FFFF,
            fill_style: 1,
            scale_mode: 3,
            scale_left: 0.0,
            scale_top: 0.0,
            scale_width: 0.0,
            scale_height: 0.0,
        }
    }
}

impl Canvas {
    /// `Cls`: clear it, and the current point with it.
    pub fn clear(&mut self) {
        self.shapes.clear();
        self.raster.clear();
        self.current = (0.0, 0.0);
    }

    /// Pixels per scale unit of `mode`, x and y: a 96-dpi screen's units,
    /// as VB's defaults are (15 twips to the pixel, a character 8 by 16
    /// pixels).
    pub fn unit_factors(mode: u8) -> (f32, f32) {
        match mode {
            1 => (1.0 / 15.0, 1.0 / 15.0),        // twips
            2 => (96.0 / 72.0, 96.0 / 72.0),      // points
            4 => (8.0, 16.0),                     // characters
            5 => (96.0 / 25.4, 96.0 / 25.4),      // millimetres
            6 => (96.0 / 2.54, 96.0 / 2.54),      // centimetres
            7 => (96.0, 96.0),                    // inches
            _ => (1.0, 1.0),                      // pixels
        }
    }

    /// Pixels per scale unit now: the mode's, or the surface's size over
    /// the `ScaleWidth`/`ScaleHeight` the program set (whichever it set).
    pub fn scale_factors(&self) -> (f32, f32) {
        let (mut kx, mut ky) = Self::unit_factors(self.scale_mode);
        if self.scale_width > 0.0 && self.extent.0 > 0 {
            kx = self.extent.0 as f32 / self.scale_width;
        }
        if self.scale_height > 0.0 && self.extent.1 > 0 {
            ky = self.extent.1 as f32 / self.scale_height;
        }
        (kx, ky)
    }

    /// A point in scale units as pixels on the surface.
    pub fn to_pixels(&self, p: (f32, f32)) -> (f32, f32) {
        let (kx, ky) = self.scale_factors();
        (
            (p.0 - self.scale_left) * kx,
            (p.1 - self.scale_top) * ky,
        )
    }

    /// Pixels on the surface as a point in scale units (the inverse).
    pub fn from_pixels(&self, p: (f32, f32)) -> (f32, f32) {
        let (kx, ky) = self.scale_factors();
        (p.0 / kx + self.scale_left, p.1 / ky + self.scale_top)
    }

    /// Draw `cmd`, a colour of `None` being `fore` (the control's
    /// `ForeColor`, `0xRRGGBB`). `resolve` turns the program's VB colour
    /// `Long` into `0xRRGGBB` (system colours included), or says it's
    /// invalid.
    pub fn draw<E>(
        &mut self,
        cmd: DrawCmd,
        fore: u32,
        resolve: impl Fn(u32) -> Result<u32, E>,
    ) -> Result<(), E> {
        let pick = |c: Option<u32>| -> Result<u32, E> {
            match c {
                Some(vb) => resolve(vb),
                None => Ok(fore),
            }
        };
        match cmd {
            DrawCmd::Line {
                from,
                to,
                color,
                boxed,
            } => {
                let color = pick(color)?;
                let (w, st) = (self.draw_width, self.draw_style);
                // the scale turned into pixels; the current point stays in
                // scale units, as the program gave it
                let (a, b) = (self.to_pixels(from), self.to_pixels(to));
                self.push(match boxed {
                    0 => Shape::Line {
                        from: a,
                        to: b,
                        color,
                        width: w,
                        style: st,
                    },
                    // `B`: the outline in the pen's colour, the interior
                    // per `FillColor`/`FillStyle`; `BF`: solid in the pen's
                    // colour, as in VB
                    n => {
                        let filled = n == 2 || self.fill_style == 0;
                        Shape::Rect {
                            from: a,
                            to: b,
                            color,
                            filled,
                            fill_color: (n == 1).then_some(self.fill_color),
                            fill_style: if n == 2 { 0 } else { self.fill_style },
                            rounded: 0.0,
                            width: w,
                            style: st,
                        }
                    }
                });
                self.current = to;
            }
            DrawCmd::PSet { at, color } => {
                let color = pick(color)?;
                let (w, h) = self.extent;
                self.raster.ensure(w, h);
                let px = self.to_pixels(at);
                self.raster.set(px, color);
                // a pen wider than a pixel draws a dot of its width
                if self.draw_width > 1.0 {
                    let r = self.draw_width / 2.0;
                    self.push(Shape::Rect {
                        from: (px.0 - r + 0.5, px.1 - r + 0.5),
                        to: (px.0 + r + 0.5, px.1 + r + 0.5),
                        color,
                        filled: true,
                        fill_color: None,
                        fill_style: 0,
                        rounded: 0.0,
                        width: 1.0,
                        style: 0,
                    });
                }
                self.current = at;
            }
            DrawCmd::Circle {
                center,
                radius,
                color,
                start,
                end,
                aspect,
            } => {
                let color = pick(color)?;
                // a negative start or end also draws the radius to it, and
                // counts as its absolute value
                let spoke = |v: Option<f32>| v.is_some_and(|v| v < 0.0);
                let arc = match (start, end) {
                    (None, None) => None,
                    (s, e) => Some((
                        s.map_or(0.0, f32::abs),
                        e.map_or(std::f32::consts::TAU, f32::abs),
                    )),
                };
                // a closed figure is filled per `FillColor`/`FillStyle`, an
                // arc never is, as in VB
                let whole = arc.is_none() || {
                    let (a0, a1) = arc.unwrap();
                    (a1 - a0).abs() >= std::f32::consts::TAU - 1e-4
                };
                // the centre and the radius (in x's units) scale to pixels
                let (kx, _) = self.scale_factors();
                self.push(Shape::Ellipse {
                    center: self.to_pixels(center),
                    radius: radius.abs() * kx,
                    aspect: if aspect > 0.0 { aspect } else { 1.0 },
                    color,
                    filled: whole && self.fill_style == 0,
                    fill_color: whole.then_some(self.fill_color),
                    fill_style: if whole { self.fill_style } else { 1 },
                    arc,
                    spokes: (spoke(start), spoke(end)),
                    width: self.draw_width,
                    style: self.draw_style,
                });
                self.current = center;
            }
        }
        Ok(())
    }

    fn push(&mut self, s: Shape) {
        if self.shapes.len() >= MAX_SHAPES {
            self.shapes.remove(0);
        }
        self.shapes.push(s);
    }

    /// `Print` onto this surface: each item's text at the current point,
    /// advanced by an estimate of its width (the window measures the real
    /// glyphs when it paints); `,` moves to the next 14-column zone and an
    /// item without a separator ends the line. `fore` is the text colour,
    /// `size` the font size the control's `Font.Size` gives. The text is
    /// placed and sized in pixels; `CurrentX`/`CurrentY` stay in scale
    /// units.
    pub fn print(&mut self, items: &[oxbasic_runtime::PrintText], fore: u32, size: f32) {
        // a character cell's share of the font size, and a line's height
        let char_w = size * 0.55;
        let line_h = size * 1.3;
        let (mut x, mut y) = self.to_pixels(self.current);
        for item in items {
            if !item.text.is_empty() {
                self.push(Shape::Text {
                    at: (x, y),
                    text: item.text.clone(),
                    color: fore,
                    size,
                });
                x += item.text.chars().count() as f32 * char_w;
            }
            match item.sep {
                // the next 14-column print zone
                Some(',') => {
                    let zone = 14.0 * char_w;
                    x = ((x / zone).floor() + 1.0) * zone;
                }
                Some(';') => {}
                None => {
                    x = 0.0;
                    y += line_h;
                }
                _ => {}
            }
        }
        self.current = self.from_pixels((x, y));
    }
}

/// The shape a `Line` or `Shape` control draws, in its own pixels (the
/// control's `width` by `height`). A Line runs corner to corner, `diagonal`
/// picking the other diagonal. A Shape is a rectangle (`shape_type` 0), a
/// square (1, the shorter side), an oval (2), circle (3, the shorter side),
/// rounded rectangle (4) or rounded square (5). `fill_style` selects one of
/// the eight VB fill styles.
/// The size a Shape or Line is drawn at: its own size, clamped so its far edge
/// stays on the form. `left`/`top` are its origin on the form and
/// `form_w`/`form_h` the form's size, all in pixels.
pub fn clamped_size(
    width: f32,
    height: f32,
    left: f32,
    top: f32,
    form_w: f32,
    form_h: f32,
) -> (f32, f32) {
    let room_w = (form_w - left).max(0.0);
    let room_h = (form_h - top).max(0.0);
    (width.max(0.0).min(room_w), height.max(0.0).min(room_h))
}

pub fn control_shape(
    kind: crate::ControlKind,
    width: f32,
    height: f32,
    color: u32,
    shape_type: u8,
    fill_style: u8,
    diagonal: bool,
) -> Option<Shape> {
    use crate::ControlKind;
    let (w, h) = (width.max(0.0), height.max(0.0));
    match kind {
        ControlKind::Line => Some(if diagonal {
            Shape::Line {
                from: (0.0, h),
                to: (w, 0.0),
                color,
                width: 1.0,
                style: 0,
            }
        } else {
            Shape::Line {
                from: (0.0, 0.0),
                to: (w, h),
                color,
                width: 1.0,
                style: 0,
            }
        }),
        ControlKind::Shape => {
            let side = w.min(h);
            let square = matches!(shape_type, 1 | 3 | 5);
            let (rw, rh) = if square { (side, side) } else { (w, h) };
            let (cx, cy) = (w / 2.0, h / 2.0);
            match shape_type {
                2 | 3 => Some(Shape::Ellipse {
                    center: (cx, cy),
                    radius: rw.max(rh) / 2.0,
                    aspect: if rw == 0.0 { 1.0 } else { rh / rw },
                    color,
                    filled: fill_style == 0,
                    fill_color: None,
                    fill_style,
                    arc: None,
                    spokes: (false, false),
                    width: 1.0,
                    style: 0,
                }),
                _ => Some(Shape::Rect {
                    from: (cx - rw / 2.0, cy - rh / 2.0),
                    to: (cx + rw / 2.0, cy + rh / 2.0),
                    color,
                    filled: fill_style == 0,
                    fill_color: None,
                    fill_style,
                    rounded: if matches!(shape_type, 4 | 5) {
                        rh.min(rw) * 0.2
                    } else {
                        0.0
                    },
                    width: 1.0,
                    style: 0,
                }),
            }
        }
        _ => None,
    }
}

/// The points of an ellipse (or arc of it) as a polyline for the window to
/// stroke. Angles run counter-clockwise from 3 o'clock, as in VB. `aspect`
/// is height over width, as in VB: under 1 the ellipse is wider than tall,
/// over 1 taller than wide; `radius` is the longer half-axis.
pub fn ellipse_points(
    center: (f32, f32),
    radius: f32,
    aspect: f32,
    arc: Option<(f32, f32)>,
    spokes: (bool, bool),
) -> Vec<(f32, f32)> {
    let (rx, ry) = if aspect <= 1.0 {
        (radius, radius * aspect)
    } else {
        (radius / aspect, radius)
    };
    let (a0, a1) = arc.unwrap_or((0.0, std::f32::consts::TAU));
    // an arc whose end is before its start goes the long way round
    let a1 = if a1 <= a0 {
        a1 + std::f32::consts::TAU
    } else {
        a1
    };
    let steps = (((a1 - a0) / std::f32::consts::TAU * 96.0).ceil() as usize).max(2);
    let at = |a: f32| (center.0 + rx * a.cos(), center.1 - ry * a.sin());
    let mut pts = Vec::with_capacity(steps + 3);
    if spokes.0 {
        pts.push(center);
    }
    for i in 0..=steps {
        pts.push(at(a0 + (a1 - a0) * i as f32 / steps as f32));
    }
    if spokes.1 {
        pts.push(center);
    }
    pts
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORE: u32 = 0x112233;

    fn draw(cv: &mut Canvas, cmd: DrawCmd) {
        // the program's colours are VB Longs; this resolver keeps them
        cv.draw::<()>(cmd, FORE, Ok).unwrap();
    }

    #[test]
    fn shapes_are_kept_in_order_with_the_fore_colour_by_default() {
        let mut cv = Canvas {
            extent: (20, 20),
            ..Canvas::default()
        };
        draw(
            &mut cv,
            DrawCmd::Line {
                from: (0.0, 0.0),
                to: (10.0, 5.0),
                color: None,
                boxed: 0,
            },
        );
        draw(
            &mut cv,
            DrawCmd::Line {
                from: (1.0, 1.0),
                to: (4.0, 4.0),
                color: Some(0xABCDEF),
                boxed: 2,
            },
        );
        draw(
            &mut cv,
            DrawCmd::PSet {
                at: (7.0, 8.0),
                color: None,
            },
        );
        assert_eq!(
            cv.shapes,
            [
                Shape::Line {
                    from: (0.0, 0.0),
                    to: (10.0, 5.0),
                    color: FORE,
                    width: 1.0,
                    style: 0,
                },
                Shape::Rect {
                    from: (1.0, 1.0),
                    to: (4.0, 4.0),
                    color: 0xABCDEF,
                    filled: true,
                    fill_color: None,
                    fill_style: 0,
                    rounded: 0.0,
                    width: 1.0,
                    style: 0,
                },
            ]
        );
        assert_eq!(
            cv.raster.pixel(7, 8),
            Some(FORE),
            "PSet sets a bitmap pixel"
        );
        assert_eq!(cv.raster.count(), 1);
        assert_eq!(cv.current, (7.0, 8.0), "the last point drawn");
        cv.clear();
        assert!(cv.shapes.is_empty() && cv.current == (0.0, 0.0));
        assert_eq!(cv.raster.count(), 0, "Cls clears the pixels too");
    }

    #[test]
    fn a_circle_remembers_its_centre_and_an_arc_its_spokes() {
        let mut cv = Canvas::default();
        draw(
            &mut cv,
            DrawCmd::Circle {
                center: (50.0, 40.0),
                radius: 20.0,
                color: None,
                start: Some(-0.5),
                end: Some(1.5),
                aspect: 0.5,
            },
        );
        let Shape::Ellipse {
            arc,
            spokes,
            aspect,
            filled,
            fill_style,
            ..
        } = cv.shapes[0].clone()
        else {
            panic!()
        };
        assert_eq!(arc, Some((0.5, 1.5)), "a negative start is its magnitude");
        assert_eq!(spokes, (true, false), "and draws the radius to it");
        assert_eq!(aspect, 0.5);
        assert!(!filled);
        assert_eq!(fill_style, 1);
        assert_eq!(cv.current, (50.0, 40.0));
    }

    #[test]
    fn a_bad_colour_is_the_resolvers_error_and_draws_nothing() {
        let mut cv = Canvas::default();
        let r = cv.draw(
            DrawCmd::PSet {
                at: (1.0, 1.0),
                color: Some(99),
            },
            0,
            |_| Err("bad"),
        );
        assert_eq!(r, Err("bad"));
        assert!(cv.shapes.is_empty());
    }

    #[test]
    fn the_oldest_shapes_go_when_there_are_too_many() {
        let mut cv = Canvas::default();
        for i in 0..(MAX_SHAPES + 5) {
            draw(
                &mut cv,
                DrawCmd::Line {
                    from: (i as f32, 0.0),
                    to: (i as f32, 1.0),
                    color: None,
                    boxed: 0,
                },
            );
        }
        assert_eq!(cv.shapes.len(), MAX_SHAPES);
        assert_eq!(
            cv.shapes[0],
            Shape::Line {
                from: (5.0, 0.0),
                to: (5.0, 1.0),
                color: FORE,
                width: 1.0,
                style: 0,
            }
        );
    }

    #[test]
    fn pset_fills_a_bitmap_of_any_size_without_a_shape_limit() {
        // a whole 640 x 480 picture, a pixel at a time (the fractal sample)
        let mut cv = Canvas {
            extent: (640, 480),
            ..Canvas::default()
        };
        for y in 0..480 {
            for x in 0..640 {
                draw(
                    &mut cv,
                    DrawCmd::PSet {
                        at: (x as f32, y as f32),
                        color: Some((x * 7 + y) as u32 & 0xFF_FFFF),
                    },
                );
            }
        }
        assert!(cv.shapes.is_empty(), "pixels are not shapes");
        assert_eq!(cv.raster.count(), 640 * 480);
        assert_eq!(cv.raster.pixel(639, 479), Some(639 * 7 + 479));
        // outside the bitmap is clipped; setting the same colour again
        // isn't a change
        let rev = cv.raster.rev;
        draw(
            &mut cv,
            DrawCmd::PSet {
                at: (-1.0, 700.0),
                color: None,
            },
        );
        draw(
            &mut cv,
            DrawCmd::PSet {
                at: (0.0, 0.0),
                color: Some(0),
            },
        );
        assert_eq!(cv.raster.rev, rev);
        assert_eq!(cv.raster.count(), 640 * 480);
    }

    #[test]
    fn the_bitmap_grows_with_the_control_and_keeps_its_pixels() {
        let mut cv = Canvas {
            extent: (4, 4),
            ..Canvas::default()
        };
        draw(
            &mut cv,
            DrawCmd::PSet {
                at: (3.0, 3.0),
                color: Some(0xFF0000),
            },
        );
        let id = cv.raster.id;
        cv.extent = (10, 8);
        draw(
            &mut cv,
            DrawCmd::PSet {
                at: (9.5, 7.2),
                color: Some(0x00FF00),
            },
        );
        assert_eq!((cv.raster.width, cv.raster.height), (10, 8));
        assert_eq!(cv.raster.pixel(3, 3), Some(0xFF0000));
        assert_eq!(cv.raster.pixel(9, 7), Some(0x00FF00));
        assert_eq!(cv.raster.id, id, "the same bitmap, grown");
    }

    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
    }

    #[test]
    fn an_ellipse_is_a_closed_ring_and_an_arc_stops_where_it_ends() {
        let ring = ellipse_points((10.0, 10.0), 5.0, 1.0, None, (false, false));
        assert!(near(ring[0], (15.0, 10.0)), "starts at 3 o'clock");
        assert!(near(*ring.last().unwrap(), ring[0]), "and closes");
        // a quarter arc, counter-clockwise: 3 o'clock to 12 o'clock
        let quarter = Some((0.0, std::f32::consts::FRAC_PI_2));
        let arc = ellipse_points((10.0, 10.0), 5.0, 1.0, quarter, (false, false));
        assert!(near(*arc.last().unwrap(), (10.0, 5.0)));
        // the spokes add the centre at the ends
        let pie = ellipse_points((10.0, 10.0), 5.0, 1.0, Some((0.0, 1.0)), (true, true));
        assert_eq!((pie[0], *pie.last().unwrap()), ((10.0, 10.0), (10.0, 10.0)));
        // an aspect under 1 squashes the height, over 1 the width
        let flat = ellipse_points((0.0, 0.0), 10.0, 0.5, None, (false, false));
        let top = flat.iter().map(|p| p.1).fold(f32::MAX, f32::min);
        assert!((top + 5.0).abs() < 0.2, "{}", top);
        let tall = ellipse_points((0.0, 0.0), 10.0, 2.0, None, (false, false));
        let right = tall.iter().map(|p| p.0).fold(f32::MIN, f32::max);
        assert!((right - 5.0).abs() < 0.2, "{}", right);
    }

    #[test]
    fn a_line_runs_corner_to_corner_and_diagonal_the_other_way() {
        use crate::ControlKind;
        let plain = control_shape(ControlKind::Line, 100.0, 40.0, 0, 0, 1, false);
        assert_eq!(
            plain,
            Some(Shape::Line {
                from: (0.0, 0.0),
                to: (100.0, 40.0),
                color: 0,
                width: 1.0,
                style: 0,
            })
        );
        let slash = control_shape(ControlKind::Line, 100.0, 40.0, 0, 0, 1, true);
        assert_eq!(
            slash,
            Some(Shape::Line {
                from: (0.0, 40.0),
                to: (100.0, 0.0),
                color: 0,
                width: 1.0,
                style: 0,
            })
        );
    }

    #[test]
    fn a_shape_is_a_rectangle_square_oval_or_circle_filling_or_not() {
        use crate::ControlKind;
        // a rectangle filling 100 by 40, centred on (50, 20)
        let rect = control_shape(ControlKind::Shape, 100.0, 40.0, 7, 0, 0, false);
        assert_eq!(
            rect,
            Some(Shape::Rect {
                from: (0.0, 0.0),
                to: (100.0, 40.0),
                color: 7,
                filled: true,
                fill_color: None,
                fill_style: 0,
                rounded: 0.0,
                width: 1.0,
                style: 0,
            })
        );
        // a square takes the shorter side, and is outlined when FillStyle is 1
        let square = control_shape(ControlKind::Shape, 100.0, 40.0, 7, 1, 1, false);
        assert_eq!(
            square,
            Some(Shape::Rect {
                from: (30.0, 0.0),
                to: (70.0, 40.0),
                color: 7,
                filled: false,
                fill_color: None,
                fill_style: 1,
                rounded: 0.0,
                width: 1.0,
                style: 0,
            })
        );
        // an oval is an ellipse of the control's size: longer radius, aspect h/w
        match control_shape(ControlKind::Shape, 100.0, 40.0, 7, 2, 1, false) {
            Some(Shape::Ellipse {
                center,
                radius,
                aspect,
                filled,
                fill_style,
                ..
            }) => {
                assert_eq!(center, (50.0, 20.0));
                assert!((radius - 50.0).abs() < 1e-4, "{}", radius);
                assert!((aspect - 0.4).abs() < 1e-4, "{}", aspect);
                assert!(!filled);
                assert_eq!(fill_style, 1);
            }
            other => panic!("expected an oval, got {:?}", other),
        }
        // a circle is round, at the shorter side's size
        match control_shape(ControlKind::Shape, 100.0, 40.0, 7, 3, 1, false) {
            Some(Shape::Ellipse {
                radius,
                aspect,
                filled,
                ..
            }) => {
                assert!((radius - 20.0).abs() < 1e-4, "{}", radius);
                assert!((aspect - 1.0).abs() < 1e-4, "{}", aspect);
                assert!(!filled);
            }
            other => panic!("expected a circle, got {:?}", other),
        }
    }

    #[test]
    fn other_kinds_draw_no_figure() {
        use crate::ControlKind;
        assert_eq!(
            control_shape(ControlKind::Label, 10.0, 10.0, 0, 0, 1, false),
            None
        );
    }

    #[test]
    fn rounded_shapes_and_hatch_fill_styles_are_retained() {
        use crate::ControlKind;
        for shape_type in [4, 5] {
            let Some(Shape::Rect {
                from,
                to,
                rounded,
                fill_style,
                ..
            }) = control_shape(ControlKind::Shape, 100.0, 40.0, 7, shape_type, 6, false)
            else {
                panic!("expected rounded rectangle geometry");
            };
            assert!(rounded > 0.0);
            assert_eq!(fill_style, 6);
            if shape_type == 5 {
                assert_eq!(to.0 - from.0, 40.0, "rounded square uses short side");
            } else {
                assert_eq!(to.0 - from.0, 100.0);
            }
        }
        for fill_style in 0..=7 {
            let Some(Shape::Rect {
                fill_style: actual, ..
            }) = control_shape(ControlKind::Shape, 20.0, 20.0, 7, 0, fill_style, false)
            else {
                panic!("expected rectangle");
            };
            assert_eq!(actual, fill_style);
        }
    }
}
