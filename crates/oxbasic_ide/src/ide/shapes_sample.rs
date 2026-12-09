//! The shapes sample runs: its project loads, Draw starts the timer, and the four
//! groups of shapes are added one per timer tick. The window's ticks don't run
//! in a headless session, so each tick is called here, in order, and the test
//! checks the picture holds all 58 shapes (10 of them circles) at the end. A
//! check, so it runs in the normal suite.

use super::debug_session::*;
use super::project_program::project_program;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The next form snapshot the session sends.
fn next_form(rx: &std::sync::mpsc::Receiver<DebugEvent>) -> oxbasic_ui::host::FormSnapshot {
    loop {
        match rx.recv_timeout(Duration::from_secs(20)).expect("an event") {
            DebugEvent::Form(snap) | DebugEvent::FormShown(snap) => return snap,
            DebugEvent::Failed(e) => panic!("{e}"),
            _ => {}
        }
    }
}

#[test]
fn the_shapes_sample_draws_in_four_timer_ticks() {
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
    next_form(&rx);
    // Draw: the timer starts and the button is disabled until the last group
    session.send(DebugCommand::Call(0, "cmdDraw_Click".into(), vec![]));
    let snap = next_form(&rx);
    let draw = snap.form.controls.iter().position(|c| c.name == "cmdDraw").unwrap();
    // the four groups, one per timer tick
    for _ in 0..4 {
        session.send(DebugCommand::Call(0, "tmrShapes_Timer".into(), vec![]));
        next_form(&rx);
    }
    let snap = next_form(&rx);
    let picture = snap
        .form
        .controls
        .iter()
        .position(|c| c.name == "picShapes")
        .and_then(|i| snap.state.get(i))
        .map(|s| s.canvas.shapes.clone())
        .unwrap_or_default();
    // 17 vertical and 13 horizontal grid lines, 16 rays, 2 boxes, and 10 circles
    assert_eq!(picture.len(), 58, "the shapes drawn");
    let circles = picture
        .iter()
        .filter(|s| matches!(s, oxbasic_ui::canvas::Shape::Ellipse { .. }))
        .count();
    assert_eq!(circles, 10, "the circles drawn");
    assert!(snap.form.controls[draw].enabled, "Draw is enabled again at the end");
    session.send(DebugCommand::Stop);
}

