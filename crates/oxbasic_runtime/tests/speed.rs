//! How fast the interpreter runs a tight numeric loop: the Mandelbrot
//! sample's own loop, at a small size. Run it with
//! `cargo test --release -p oxbasic_runtime --test speed -- --ignored --nocapture`;
//! it prints the time with and without a debugger attached (as in the IDE).

use oxbasic_runtime::{DebugAction, Interpreter, Output};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Instant;

static SPEED_ENV_LOCK: Mutex<()> = Mutex::new(());

struct RestoreJitEnv(Option<std::ffi::OsString>);

impl Drop for RestoreJitEnv {
    fn drop(&mut self) {
        unsafe {
            match self.0.take() {
                Some(value) => std::env::set_var("OXB_JIT", value),
                None => std::env::remove_var("OXB_JIT"),
            }
        }
    }
}

struct Quiet;
impl Output for Quiet {
    fn write(&mut self, _s: &str) {}
}

fn mandelbrot(w: u32, h: u32) -> String {
    format!(
        "Dim maxiter As Long, x As Long, y As Long, k As Long, n As Long, z As Long\n\
         Dim cr As Double, ci As Double, zr As Double, zi As Double, zr2 As Double, zi2 As Double\n\
         maxiter = 128\n\
         For y = 0 To {h1}\n\
           ci = -1.05 + y * (2.1 / {h})\n\
           For x = 0 To {w1}\n\
             cr = -2.0 + x * (2.8 / {w})\n\
             zr = 0.0: zi = 0.0: zr2 = 0.0: zi2 = 0.0\n\
             k = 0\n\
             While (zr2 + zi2 <= 4.0) And (k < maxiter)\n\
               zi = 2.0 * zr * zi + ci\n\
               zr = zr2 - zi2 + cr\n\
               zr2 = zr * zr\n\
               zi2 = zi * zi\n\
               k = k + 1\n\
             Wend\n\
             If k = maxiter Then n = 0 Else n = (k * 3 + 16) Mod 256\n\
             z = z + n\n\
           Next x\n\
         Next y\n",
        w = w,
        h = h,
        w1 = w - 1,
        h1 = h - 1
    )
}

fn time(src: &str, debugger: bool) -> f64 {
    let _guard = SPEED_ENV_LOCK.lock().unwrap();
    let prog = oxbasic_parser::parse(src).unwrap();
    let mut out = Quiet;
    let mut rt = Interpreter::new(&prog, &mut out);
    if debugger {
        // what the IDE installs: breakpoints (none set) and a hook
        rt.set_breakpoints(Arc::new(Mutex::new(HashSet::new())));
        rt.set_debug_hook(Box::new(move |_| DebugAction::Continue));
    }
    let t = Instant::now();
    rt.run().unwrap();
    t.elapsed().as_secs_f64()
}

fn time_jit_mode(src: &str, jit: bool) -> f64 {
    let _guard = SPEED_ENV_LOCK.lock().unwrap();
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    let prog = oxbasic_parser::parse(src).unwrap();
    unsafe {
        if jit {
            std::env::set_var("OXB_JIT", "1");
        } else {
            std::env::set_var("OXB_JIT", "0");
        }
    }
    let mut out = Quiet;
    let mut rt = Interpreter::new(&prog, &mut out);
    let t = Instant::now();
    rt.run().unwrap();
    t.elapsed().as_secs_f64()
}

fn time_for_each_mode(
    src: &str,
    jit: bool,
    expected_native: usize,
    expected_callbacks: usize,
) -> f64 {
    let _guard = SPEED_ENV_LOCK.lock().unwrap();
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    let prog = oxbasic_parser::parse(src).unwrap();
    unsafe {
        std::env::set_var("OXB_JIT", if jit { "1" } else { "0" });
    }
    let mut out = Quiet;
    let mut rt = Interpreter::new(&prog, &mut out);
    let t = Instant::now();
    rt.run().unwrap();
    let elapsed = t.elapsed().as_secs_f64();
    assert_eq!(
        rt.native_loop_run_count(),
        expected_native,
        "unexpected native loop dispatch"
    );
    assert_eq!(
        rt.callback_loop_run_count(),
        expected_callbacks,
        "unexpected callback loop dispatch"
    );
    elapsed
}

#[test]
#[ignore = "a timing, not a check; run in release"]
fn mandelbrot_loop_speed() {
    let src = mandelbrot(320, 240);
    let plain = time(&src, false);
    let debug = time(&src, true);
    println!(
        "320x240 Mandelbrot: {:.2} s plain, {:.2} s with a debugger",
        plain, debug
    );
}

#[test]
#[ignore = "a timing, not a check; run in release"]
fn callback_while_string_loop_speed() {
    let src = "Dim text As String, n As Long\ntext = \"\"\nn = 0\nWhile n < 100000\n  text = UCase$(Right$(text & \"x\", 8))\n  n = n + 1\nWend\n";
    let mut on = Vec::new();
    let mut off = Vec::new();
    for _ in 0..5 {
        on.push(time_jit_mode(src, true));
        off.push(time_jit_mode(src, false));
    }
    on.sort_by(f64::total_cmp);
    off.sort_by(f64::total_cmp);
    let on_median = on[on.len() / 2];
    let off_median = off[off.len() / 2];
    println!(
        "100k callback While with UCase$/Right$: {:.4} s JIT controller, {:.4} s interpreter ({:.2}x)",
        on_median,
        off_median,
        off_median / on_median
    );
}

#[test]
#[ignore = "a timing, not a check; run in release"]
fn sub_loops_example_jit_speed() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/sub_loops.bas");
    let src = std::fs::read_to_string(path).expect("read sub_loops.bas");
    let mut on = Vec::new();
    let mut off = Vec::new();
    for _ in 0..5 {
        on.push(time_jit_mode(&src, true));
        off.push(time_jit_mode(&src, false));
    }
    on.sort_by(f64::total_cmp);
    off.sort_by(f64::total_cmp);
    let on_median = on[on.len() / 2];
    let off_median = off[off.len() / 2];
    println!(
        "sub_loops.bas: {:.4} s JIT, {:.4} s interpreter ({:.2}x)",
        on_median,
        off_median,
        off_median / on_median
    );
}

#[test]
#[ignore = "a timing, not a check; run in release"]
fn compiled_numeric_procedure_call_speed() {
    let sub_src = "Option Explicit\nDim i As Long, total As Long\nSub AddTo(n As Long)\n  total = total + n\n  total = total + 1\nEnd Sub\ntotal = 0\nAddTo 0\nFor i = 1 To 200000\n  AddTo i\nNext i\nPrint total\n";
    let function_src = "Option Explicit\nDim i As Long, total As Long\nFunction Scale(n As Long) As Long\n  Scale = n * 3 + 1\nEnd Function\ntotal = 0\nPrint Scale(0)\nFor i = 1 To 100000\n  total = total + Scale(i)\nNext i\nPrint total\n";

    fn medians(src: &str) -> (f64, f64) {
        let mut on = Vec::new();
        let mut off = Vec::new();
        for _ in 0..5 {
            on.push(time_jit_mode(src, true));
            off.push(time_jit_mode(src, false));
        }
        on.sort_by(f64::total_cmp);
        off.sort_by(f64::total_cmp);
        (on[on.len() / 2], off[off.len() / 2])
    }

    for (label, src) in [
        ("Sub AddTo", sub_src),
        ("Function Scale expression", function_src),
    ] {
        let (on, off) = medians(src);
        println!(
            "procedure warmup + {label} loop: {:.4} s JIT, {:.4} s interpreter ({:.2}x)",
            on,
            off,
            off / on
        );
    }
}

#[test]
#[ignore = "a timing, not a check; run in release"]
fn native_for_each_long_array_speed() {
    // The array starts zeroed so setup is cheap and identical in both modes;
    // most of each timed run is the For Each traversal and accumulation.
    fn medians(src: &str, native: bool) -> (f64, f64) {
        let mut on = Vec::new();
        let mut off = Vec::new();
        for _ in 0..7 {
            on.push(time_for_each_mode(
                src,
                true,
                usize::from(native),
                usize::from(!native),
            ));
            off.push(time_for_each_mode(src, false, 0, 0));
        }
        on.sort_by(f64::total_cmp);
        off.sort_by(f64::total_cmp);
        (on[on.len() / 2], off[off.len() / 2])
    }

    let native_src = "Dim values(100000) As Long, value As Long, total As Long\ntotal = 0\nFor Each value In values\n  total = total + value\nNext value\n";
    let callback_src = "Dim values(100000) As Long, value As Variant, total As Long\ntotal = 0\nFor Each value In values\n  total = total + value\nNext value\n";
    let (native_on, native_off) = medians(native_src, true);
    let (callback_on, callback_off) = medians(callback_src, false);
    println!(
        "For Each over 100001 declared Long elements (median of 7): native JIT {:.4} s, native case interpreter {:.4} s ({:.2}x); callback JIT {:.4} s, interpreter {:.4} s ({:.2}x); native/callback JIT {:.2}x",
        native_on,
        native_off,
        native_off / native_on,
        callback_on,
        callback_off,
        callback_off / callback_on,
        callback_on / native_on,
    );
}
