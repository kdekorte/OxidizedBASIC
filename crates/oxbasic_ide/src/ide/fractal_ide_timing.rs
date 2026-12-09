//! Where the IDE's own run of the fractal project spends its time: the project
//! is run through a `DebugSession`, as the Run button does, and Draw is clicked.
//! A report, not a check: `cargo test -p oxbasic_ide --release -- --ignored
//! --nocapture fractal_in_the_ide`.

#[cfg(test)]
use super::debug_session::*;
#[cfg(test)]
use super::project_program::project_program;
#[cfg(test)]
use std::collections::HashSet;
#[cfg(test)]
use std::sync::mpsc::channel;
#[cfg(test)]
use std::sync::{Arc, Mutex};
#[cfg(test)]
use std::time::{Duration, Instant};

/// Run the fractal project, click Draw, and return the seconds until the draw
/// has finished (the Draw button is enabled again), and how many events (form
/// snapshots) reached the window meanwhile.
#[cfg(test)]
fn draw(breakpoints: HashSet<usize>) -> (f64, usize) {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/fractal/fractal.oxproj");
    let (spec, _) = project_program(&file).expect("the fractal project");
    let (tx, rx) = channel();
    let session = DebugSession::start_program(spec, Arc::new(Mutex::new(breakpoints)), tx);
    session.send(DebugCommand::Run);
    // wait for the start-up form, then press Draw
    loop {
        match rx.recv_timeout(Duration::from_secs(20)).expect("an event") {
            DebugEvent::Form(_) => break,
            DebugEvent::Failed(e) => panic!("{e}"),
            _ => {}
        }
    }
    let start = Instant::now();
    session.send(DebugCommand::Call(0, "cmdDraw_Click".into(), vec![]));
    let mut snapshots = 0;
    loop {
        match rx
            .recv_timeout(Duration::from_secs(120))
            .expect("the draw to finish")
        {
            DebugEvent::Form(snap) => {
                snapshots += 1;
                let draw_button = snap.form.controls.iter().find(|c| c.name == "cmdDraw");
                if draw_button.is_some_and(|c| c.enabled) && snapshots > 1 {
                    break;
                }
            }
            DebugEvent::Failed(e) => panic!("{e}"),
            _ => {}
        }
    }
    let t = start.elapsed().as_secs_f64();
    session.send(DebugCommand::Stop);
    (t, snapshots)
}

#[test]
#[ignore = "a timing report, not a check"]
fn fractal_in_the_ide() {
    let (t, snaps) = draw(HashSet::new());
    println!("IDE run, no breakpoints: {t:.2}s, {snaps} snapshots");
    let (t, snaps) = draw(HashSet::from([1000]));
    println!("IDE run, a breakpoint on a line that never runs: {t:.2}s, {snaps} snapshots");
}
