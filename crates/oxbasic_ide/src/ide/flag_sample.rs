//! The flag sample runs: its project loads, Wave starts the timer, and one wave
//! tick draws the flag. The window's ticks don't run headless, so the tick is
//! called here and the test checks the picture holds shapes and Wave is disabled.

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
fn the_flag_sample_waves() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/flag/flag.oxproj");
    let (spec, _) = project_program(&file).expect("the shapes project loads");
    let (tx, rx) = channel();
    let session = DebugSession::start_program(
        spec,
        Arc::new(Mutex::new(std::collections::HashSet::new())),
        tx,
    );
    session.send(DebugCommand::Run);
    next_form(&rx);
    // Wave: the timer starts and the button is disabled while it runs
    session.send(DebugCommand::Call(0, "cmdWave_Click".into(), vec![]));
    let snap = next_form(&rx);
    let draw = snap.form.controls.iter().position(|c| c.name == "cmdWave").unwrap();
    // several wave ticks; a handler error arrives as program output, so collect it
    let mut output = String::new();
    let mut snap = None;
    let mut tick_ms = Vec::new();
    for tick in 1..=6 {
        let started = std::time::Instant::now();
        session.send(DebugCommand::Call(0, "tmrFlag_Timer".into(), vec![]));
        let s = loop {
            match rx.recv_timeout(Duration::from_secs(20)).expect("an event") {
                DebugEvent::Form(s) | DebugEvent::FormShown(s) => break s,
                DebugEvent::Output(s) => output.push_str(&s),
                DebugEvent::Failed(e) => panic!("{e}"),
                _ => {}
            }
        };
        tick_ms.push(started.elapsed().as_millis());
        assert!(output.is_empty(), "tick {tick} reported an error: {output}");
        snap = Some(s);
    }
    eprintln!("TICK_MS {:?}", tick_ms);
    let snap = snap.expect("six ticks ran");
    let picture = snap
        .form
        .controls
        .iter()
        .position(|c| c.name == "picFlag")
        .and_then(|i| snap.state.get(i))
        .map(|s| s.canvas.raster.pixels.iter().filter(|p| **p != 0).count())
        .unwrap_or(0);
    // the warp draws the pixels whose source lies inside the flag: a large part of
    // the area, but not all of it, since the wave pulls the edges outside
    assert!(picture > 100_000, "the flag drew a picture: {picture} pixels");
    // the flag is red and white: the picture must hold red pixels, not only stars
    let red = snap
        .form
        .controls
        .iter()
        .position(|c| c.name == "picFlag")
        .and_then(|i| snap.state.get(i))
        .map(|s| {
            s.canvas
                .raster
                .pixels
                .iter()
                .filter(|p| {
                    let p = **p as u32;
                    ((p >> 16) & 0xFF) > 150 && ((p >> 8) & 0xFF) < 80 && (p & 0xFF) < 80
                })
                .count()
        })
        .unwrap_or(0);
    assert!(red > 1_000, "the flag shows its red stripes: {red} red pixels");
    assert!(!snap.form.controls[draw].enabled, "Wave is disabled while the flag waves");
    session.send(DebugCommand::Stop);
}

