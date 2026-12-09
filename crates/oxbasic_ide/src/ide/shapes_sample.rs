//! The shapes sample runs: its project loads, Draw is pressed, and the draw
//! finishes (the Draw button is enabled again) without an error. A check, so it
//! runs in the normal suite.

use super::debug_session::*;
use super::project_program::project_program;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[test]
fn the_shapes_sample_draws_and_finishes() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/shapes/shapes.oxproj");
    let (spec, _) = project_program(&file).expect("the shapes project loads");
    let (tx, rx) = channel();
    let session = DebugSession::start_program(
        spec,
        Arc::new(Mutex::new(std::collections::HashSet::new())),
        tx,
    );
    session.send(DebugCommand::Run);
    // wait for the start-up form, then press Draw
    loop {
        match rx.recv_timeout(Duration::from_secs(20)).expect("an event") {
            DebugEvent::Form(_) => break,
            DebugEvent::Failed(e) => panic!("{e}"),
            _ => {}
        }
    }
    session.send(DebugCommand::Call(0, "cmdDraw_Click".into(), vec![]));
    let mut snapshots = 0;
    loop {
        match rx
            .recv_timeout(Duration::from_secs(60))
            .expect("the draw to finish")
        {
            DebugEvent::Form(snap) => {
                snapshots += 1;
                let draw_button = snap.form.controls.iter().find(|c| c.name == "cmdDraw");
                if draw_button.is_some_and(|c| c.enabled) && snapshots > 1 {
                    let picture = snap
                        .form
                        .controls
                        .iter()
                        .position(|c| c.name == "picShapes")
                        .and_then(|i| snap.state.get(i))
                        .map(|s| s.canvas.shapes.clone())
                        .unwrap_or_default();
                    // 17 vertical and 13 horizontal grid lines, 16 rays,
                    // 2 boxes, and 10 circles (which are not Shape::Line)
                    assert_eq!(picture.len(), 58, "the shapes drawn");
                    let circles = picture
                        .iter()
                        .filter(|s| matches!(s, oxbasic_ui::canvas::Shape::Ellipse { .. }))
                        .count();
                    assert_eq!(circles, 10, "the circles drawn");
                    break;
                }
            }
            DebugEvent::Failed(e) => panic!("{e}"),
            _ => {}
        }
    }
    session.send(DebugCommand::Stop);
    assert!(snapshots > 1, "the picture showed its progress");
}
