//! Where the fractal example spends its time: the real `examples/fractal/Form1.bas`
//! run against a picture box, with the JIT on and off, and the same loops with the
//! drawing taken out. Run with `cargo test -p oxbasic_ui --release --test
//! fractal_timing -- --ignored --nocapture`.

use oxbasic_runtime::{Interpreter, Output};
use oxbasic_ui::host::FormHost;
use oxbasic_ui::Rect;
use oxbasic_ui::{ControlKind, ControlSpec, FormSpec};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

struct Buf(String);
impl Output for Buf {
    fn write(&mut self, s: &str) {
        self.0.push_str(s);
    }
}

fn form() -> Rc<RefCell<FormHost>> {
    let mut f = FormSpec::new("Form1", "Fractal", 700.0, 560.0);
    f.control(ControlSpec::new(
        "picFractal",
        ControlKind::PictureBox,
        Rect::new(10.0, 10.0, 640.0, 480.0),
    ));
    f.control(ControlSpec::new(
        "lblStatus",
        ControlKind::Label,
        Rect::new(10.0, 500.0, 400.0, 20.0),
    ));
    f.control(ControlSpec::new(
        "cmdDraw",
        ControlKind::CommandButton,
        Rect::new(500.0, 500.0, 100.0, 30.0),
    ));
    Rc::new(RefCell::new(FormHost::new(f)))
}

/// Run `src` against a fresh form; returns the seconds it took and how many
/// loops ran as compiled code.
fn timed(src: &str, jit: bool) -> (f64, usize) {
    let prog = oxbasic_parser::parse(src).expect("parses");
    let mut out = Buf(String::new());
    let host = form();
    let start = Instant::now();
    let mut rt = Interpreter::new(&prog, &mut out);
    rt.set_jit(jit);
    rt.set_object_host(host);
    rt.run().unwrap_or_else(|e| panic!("{e}"));
    (start.elapsed().as_secs_f64(), rt.jit_loops_run())
}

fn example() -> String {
    let path = format!(
        "{}/../../examples/fractal/Form1.bas",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(path).expect("the example")
}

/// The example with its `PSet` removed: the same maths and `Pal` calls, no drawing.
fn without_drawing(src: &str) -> String {
    src.replace("picFractal.PSet (x, y), Pal(n)", "total = total + Pal(n)")
        .replace(
            "Dim zr As Double,",
            "Dim total As Long\n    Dim zr As Double,",
        )
}

#[test]
#[ignore = "a timing report, not a check"]
fn where_the_time_goes() {
    let full = format!("{}\nDrawFractal 640, 480\n", example());
    let nodraw = format!("{}\nDrawFractal 640, 480\n", without_drawing(&example()));
    for jit in [false, true] {
        let (t, runs) = timed(&full, jit);
        let (t2, _) = timed(&nodraw, jit);
        println!(
            "640x480, JIT {:3}: with PSet {:6.2}s, without {:6.2}s (drawing {:5.2}s), compiled loops {}",
            if jit { "on" } else { "off" },
            t,
            t2,
            t - t2,
            runs
        );
    }
}
