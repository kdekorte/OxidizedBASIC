//! What one repaint of a PictureBox costs: its `PSet` bitmap, and its shapes.
//! A report, not a check: `cargo test -p oxbasic_ide --release -- --ignored
//! --nocapture canvas_repaint`.

use super::*;
use oxbasic_runtime::DrawCmd;
use oxbasic_ui::gpui_controls::{paint_control, ControlLook};
use oxbasic_ui::host::ControlState;
use oxbasic_ui::{ControlKind, ControlSpec, Rect};
use std::time::Instant;
use gpui::point;

/// A test view that renders one PictureBox, so a frame runs the real paint.
struct PictureView {
    spec: ControlSpec,
    look: ControlLook,
}

impl gpui::Render for PictureView {
    fn render(&mut self, _win: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        let mut hook = |_part, el, _cx: &mut gpui::Context<Self>| el;
        paint_control(&self.spec, &self.look, &mut hook, cx)
    }
}

/// A PictureBox whose canvas has `cmds` drawn on it, painted `frames` times in
/// a headless window. Returns the mean seconds for one frame.
fn mean_frame_seconds(cmds: &[DrawCmd], frames: usize, cx: &mut gpui::TestAppContext) -> f64 {
    let spec = ControlSpec::new(
        "Picture1",
        ControlKind::PictureBox,
        Rect::new(0.0, 0.0, 640.0, 480.0),
    );
    let mut state = ControlState::default();
    // the host sets the canvas extent from the control's size; PSet needs it
    state.canvas.extent = (640, 480);
    for cmd in cmds {
        state
            .canvas
            .draw::<()>(cmd.clone(), 0x112233, Ok)
            .expect("the command draws");
    }
    let look = ControlLook::running(&state, (0.0, 0.0), false);
    let (view, cx) = cx.add_window_view(|_, _| PictureView { spec, look });
    cx.simulate_resize(size(px(800.0), px(600.0)));
    let start = Instant::now();
    for _ in 0..frames {
        // one full frame: layout, prepaint and paint of the picture box
        cx.draw(
            point(px(0.0), px(0.0)),
            size(
                gpui::AvailableSpace::Definite(px(800.0)),
                gpui::AvailableSpace::Definite(px(600.0)),
            ),
            |win, app| view.update(app, |v, cx| v.render(win, cx).into_any_element()),
        );
    }
    start.elapsed().as_secs_f64() / frames as f64
}

/// As `mean_frame_seconds`, but one more pixel is set before each frame, so
/// the bitmap's revision changes and its image is rebuilt on every repaint.
fn mean_frame_seconds_changing(
    cmds: &[DrawCmd],
    frames: usize,
    cx: &mut gpui::TestAppContext,
) -> f64 {
    let spec = ControlSpec::new(
        "Picture1",
        ControlKind::PictureBox,
        Rect::new(0.0, 0.0, 640.0, 480.0),
    );
    let mut state = ControlState::default();
    state.canvas.extent = (640, 480);
    for cmd in cmds {
        state
            .canvas
            .draw::<()>(cmd.clone(), 0x112233, Ok)
            .expect("the command draws");
    }
    let (view, cx) = cx.add_window_view(|_, _| PictureView {
        spec: spec.clone(),
        look: ControlLook::default(),
    });
    cx.simulate_resize(size(px(800.0), px(600.0)));
    let mut total = 0.0;
    for i in 0..frames {
        // change the bitmap, then time one frame that must rebuild its image
        let look = {
            state
                .canvas
                .draw::<()>(
                    DrawCmd::PSet {
                        at: ((i % 640) as f32, (i / 640) as f32),
                        color: Some(0x00ffff),
                    },
                    0x112233,
                    Ok,
                )
                .expect("the pixel draws");
            ControlLook::running(&state, (0.0, 0.0), false)
        };
        view.update(cx, |v, _| v.look = look);
        let start = Instant::now();
        cx.draw(
            point(px(0.0), px(0.0)),
            size(
                gpui::AvailableSpace::Definite(px(800.0)),
                gpui::AvailableSpace::Definite(px(600.0)),
            ),
            |win, app| view.update(app, |v, cx| v.render(win, cx).into_any_element()),
        );
        total += start.elapsed().as_secs_f64();
    }
    total / frames as f64
}

#[test]
#[ignore = "a timing report, not a check"]
fn canvas_repaint() {
    let mut cx = gpui::TestAppContext::single();
    // a fractal-sized bitmap: every pixel set once
    let mut pixels = Vec::new();
    for y in 0..480 {
        for x in 0..640 {
            pixels.push(DrawCmd::PSet {
                at: (x as f32, y as f32),
                color: Some(0x00ff00),
            });
        }
    }
    let raster = mean_frame_seconds(&pixels, 50, &mut cx);
    println!("PSet raster 640x480 (307200 pixels): {:.6}s per repaint", raster);
    let changing = mean_frame_seconds_changing(&pixels, 50, &mut cx);
    println!(
        "PSet raster, one pixel changed before each repaint: {:.6}s per repaint",
        changing
    );

    // a shape-heavy canvas: many lines, no pixels
    let lines: Vec<DrawCmd> = (0..2000)
        .map(|i| DrawCmd::Line {
            from: (0.0, i as f32 % 480.0),
            to: (640.0, (i as f32 * 7.0) % 480.0),
            color: None,
            boxed: 0,
        })
        .collect();
    let shapes = mean_frame_seconds(&lines, 50, &mut cx);
    println!("2000 lines: {:.6}s per repaint", shapes);
}
