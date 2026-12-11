//! Drawing on a PictureBox, a Frame, an Image or the form itself: `Line`,
//! `PSet`, `Circle`, `Print`, `Cls`, `CurrentX` / `CurrentY`, the draw
//! state, and the picture's own size for `AutoSize`.

use super::host::{err, FormHost, Target};
use crate::ControlKind;
use oxbasic_runtime::{DrawCmd, ExecResult, ObjectRef, Variant};

/// The pixel size of the image file at `path`, read from its header.
pub fn picture_size(path: &std::path::Path) -> Option<(f32, f32)> {
    let s = imagesize::size(path).ok()?;
    Some((s.width as f32, s.height as f32))
}

/// Where a drawing, printing or clearing statement lands: the form itself
/// (`None` is the form whose code runs, or `Form1` by name) or one of the
/// controls that can be drawn on.
enum Surface {
    Form,
    Control(usize),
}

impl FormHost {
    /// The surface a drawing statement targets: the named PictureBox, Frame
    /// or Image (`Picture1`, `Pic(2)`, or `Form2.Picture1` once the host has
    /// stripped the form), or the form itself.
    fn surface(&self, object: Option<&ObjectRef>) -> ExecResult<Surface> {
        let Some(o) = object else {
            return Ok(Surface::Form);
        };
        match self.target(o)? {
            Target::Form => Ok(Surface::Form),
            Target::Control(i) if self.form.controls[i].kind.can_draw() => {
                Ok(Surface::Control(i))
            }
            // drawing is only for a PictureBox, a Frame, an Image and the
            // form, as in VB
            Target::Control(_) => err(438, "object doesn't support this property or method"),
        }
    }

    /// The surface's `ForeColor`, drawing size and font size.
    fn surface_look(&self, surface: &Surface) -> (u32, (usize, usize), f32) {
        match surface {
            Surface::Form => {
                let fore = self.form.fore_color.unwrap_or(super::host::DEFAULT_FORE);
                let size = if self.form.font.size > 0.0 {
                    self.form.font.size
                } else {
                    crate::DEFAULT_FONT_SIZE
                };
                (
                    fore,
                    (
                        self.form.width.max(0.0) as usize,
                        self.form.height.max(0.0) as usize,
                    ),
                    size,
                )
            }
            Surface::Control(i) => {
                let c = &self.form.controls[*i];
                let size = if c.font.size > 0.0 {
                    c.font.size
                } else {
                    crate::DEFAULT_FONT_SIZE
                };
                (
                    c.fore_color.unwrap_or(super::host::DEFAULT_FORE),
                    (
                        c.rect.width.max(0.0) as usize,
                        c.rect.height.max(0.0) as usize,
                    ),
                    size,
                )
            }
        }
    }

    pub(crate) fn draw_on(&mut self, object: Option<&ObjectRef>, cmd: DrawCmd) -> ExecResult<()> {
        let surface = self.surface(object)?;
        let (fore, extent, _) = self.surface_look(&surface);
        let resolve = |vb: u32| super::host::from_vb_color(vb as i32 as i64);
        let canvas = match surface {
            Surface::Form => &mut self.form_canvas,
            Surface::Control(i) => {
                self.touched[i] = true;
                &mut self.state[i].canvas
            }
        };
        // the bitmap behind `PSet` covers the surface's inside
        canvas.extent = extent;
        canvas.draw(cmd, fore, resolve)?;
        self.changed = true;
        Ok(())
    }

    pub(crate) fn current_of(&self, object: Option<&ObjectRef>) -> (f32, f32) {
        match self.surface(object) {
            Ok(Surface::Form) => self.form_canvas.current,
            Ok(Surface::Control(i)) => self.state[i].canvas.current,
            _ => (0.0, 0.0),
        }
    }

    /// `Print` onto a PictureBox, Frame, Image or the form: each item's
    /// text at its current point, in its `ForeColor` and `Font.Size`.
    pub(crate) fn print_on(
        &mut self,
        object: Option<&ObjectRef>,
        items: &[oxbasic_runtime::PrintText],
    ) -> ExecResult<()> {
        let surface = self.surface(object)?;
        let (fore, _, size) = self.surface_look(&surface);
        let canvas = match surface {
            Surface::Form => &mut self.form_canvas,
            Surface::Control(i) => {
                self.touched[i] = true;
                &mut self.state[i].canvas
            }
        };
        canvas.print(items, fore, size);
        self.changed = true;
        Ok(())
    }

    /// `Cls`: clear what was drawn on the form itself.
    pub(crate) fn cls_form(&mut self) -> ExecResult<Variant> {
        self.form_canvas.clear();
        self.changed = true;
        Ok(Variant::Empty)
    }

    /// `Cls`: clear what was drawn on control `i`.
    pub(crate) fn cls(&mut self, i: usize) -> ExecResult<Variant> {
        self.state[i].canvas.clear();
        self.changed = true;
        self.touched[i] = true;
        Ok(Variant::Empty)
    }

    /// `Point(x, y)`: the colour PSet put on the surface at that scale
    /// coordinate, as a Long; -1 where no pixel is set or the point is
    /// outside.
    pub(crate) fn point_at(&self, object: Option<&ObjectRef>, x: i64, y: i64) -> Variant {
        let canvas = match self.surface(object) {
            Ok(Surface::Form) => &self.form_canvas,
            Ok(Surface::Control(i)) => &self.state[i].canvas,
            _ => return Variant::Long(-1),
        };
        let (px, py) = canvas.to_pixels((x as f32, y as f32));
        let value = canvas.raster.pixel_at(px.floor() as i64, py.floor() as i64);
        Variant::Long(value.map_or(-1, |rgb| i64::from(super::host::to_vb_color(rgb))))
    }

    /// `AutoSize`: a PictureBox takes its picture's size (plus its border).
    /// Called when the picture or the setting changes.
    pub(crate) fn auto_size_to_picture(&mut self, i: usize, base: Option<&std::path::Path>) {
        let c = &self.form.controls[i];
        if !(c.kind == ControlKind::PictureBox && c.auto_size) || c.picture.is_empty() {
            return;
        }
        let path = match base {
            Some(dir) => dir.join(&c.picture),
            None => std::path::PathBuf::from(&c.picture),
        };
        if let Some((w, h)) = picture_size(&path) {
            // VB's 2-pixel border on each side of the picture
            self.form.controls[i].rect.width = w + 4.0;
            self.form.controls[i].rect.height = h + 4.0;
        }
    }
}
