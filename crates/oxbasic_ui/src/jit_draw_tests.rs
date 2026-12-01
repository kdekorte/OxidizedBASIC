//! The fractal example draws the same picture whether its loops run compiled or
//! interpreted: every pixel of the picture box is compared.

use crate::form::{ControlKind, ControlSpec, FormSpec};
use crate::host::FormHost;
use crate::Rect;
use oxbasic_runtime::{Interpreter, Output};
use std::cell::RefCell;
use std::rc::Rc;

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

/// The pixels `src` leaves on the picture box, and how many loops ran compiled.
fn pixels(src: &str, jit: bool) -> (Vec<Option<u32>>, usize) {
    let prog = oxbasic_parser::parse(src).expect("parses");
    let mut out = Buf(String::new());
    let host = form();
    let mut rt = Interpreter::new(&prog, &mut out);
    rt.set_jit(jit);
    rt.set_object_host(host.clone());
    rt.run().unwrap_or_else(|e| panic!("{e}"));
    let runs = rt.jit_loops_run();
    let h = host.borrow();
    let canvas = &h.state[0].canvas;
    let (w, ht) = (canvas.raster.width, canvas.raster.height);
    let all = (0..ht)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| canvas.raster.pixel(x, y))
        .collect();
    (all, runs)
}

fn example() -> String {
    let path = format!(
        "{}/../../examples/fractal/Form1.bas",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(path).expect("the example")
}

#[test]
fn the_fractal_draws_the_same_picture_with_the_jit_on_and_off() {
    let src = format!("{}\nDrawFractal 120, 90\n", example());
    let (off, off_runs) = pixels(&src, false);
    let (on, on_runs) = pixels(&src, true);
    assert_eq!(off_runs, 0);
    assert!(on_runs > 0, "the JIT compiled a loop");
    assert!(off.iter().any(|p| p.is_some()), "something was drawn");
    assert_eq!(off.len(), on.len());
    assert_eq!(off, on, "every pixel is the same");
}

/// A program that draws must draw the same whether `PSet` is compiled or not,
/// including a colour the host refuses (error 380) part way through.
#[test]
fn pset_in_a_compiled_loop_draws_what_the_interpreter_draws() {
    let progs = [
        "Dim x As Long, y As Long\nFor y = 0 To 29\n  For x = 0 To 49\n    picFractal.PSet (x, y), RGB(x * 5, y * 8, 100)\n  Next x\nNext y\n",
        "Dim x As Long\nFor x = 0 To 4000\n  picFractal.PSet (x Mod 60, x \\ 60), x Mod 16777216\nNext x\n",
        "Dim i As Double\ni = 0\nWhile i < 2000\n  picFractal.PSet (i / 40, i / 50), 255\n  i = i + 1\nWend\n",
    ];
    for src in progs {
        let (off, _) = pixels(src, false);
        let (on, runs) = pixels(src, true);
        assert!(runs > 0, "compiled: {src}");
        assert_eq!(off, on, "{src}");
    }
}

/// A colour the host refuses part way through: the interpreter's error, and the
/// pixels drawn before it, are the same with the JIT on.
#[test]
fn a_refused_pset_gives_the_interpreters_error_and_pixels() {
    let src = "Dim x As Long\nFor x = 0 To 3000\n  picFractal.PSet (x Mod 60, x \\ 60), x * 9000\nNext x\n";
    let run = |jit: bool| {
        let prog = oxbasic_parser::parse(src).expect("parses");
        let mut out = Buf(String::new());
        let host = form();
        let mut rt = Interpreter::new(&prog, &mut out);
        rt.set_jit(jit);
        rt.set_object_host(host.clone());
        let err = rt.run().err().map(|e| e.to_string());
        let h = host.borrow();
        let c = &h.state[0].canvas;
        let drawn: Vec<Option<u32>> = (0..60)
            .flat_map(|y| (0..60).map(move |x| (x, y)))
            .map(|(x, y)| c.raster.pixel(x, y))
            .collect();
        (err, drawn)
    };
    let (e_off, p_off) = run(false);
    let (e_on, p_on) = run(true);
    assert!(
        e_off.as_deref().is_some_and(|e| e.contains("380")),
        "{e_off:?}"
    );
    assert_eq!(e_off, e_on);
    assert_eq!(p_off, p_on);
}
