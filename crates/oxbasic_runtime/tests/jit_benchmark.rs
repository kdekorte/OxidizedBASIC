//! Paired JIT-on/off benchmark for the same deterministic BASIC workload.
//!
//! Run in release mode for meaningful timings:
//! `cargo test --release -p oxbasic_runtime --test jit_benchmark -- --ignored --nocapture`

use oxbasic_runtime::{Interpreter, Output};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Capture(String);
impl Output for Capture {
    fn write(&mut self, s: &str) {
        self.0.push_str(s);
    }
}

fn source() -> String {
    let path = format!(
        "{}/../../examples/jit_bench.bas",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn run(src: &str, jit: bool) -> (String, usize, Duration) {
    let program = oxbasic_parser::parse(src).expect("benchmark source parses");
    let mut out = Capture::default();
    let loops;
    let start = Instant::now();
    {
        let mut interpreter = Interpreter::new(&program, &mut out);
        interpreter.set_jit(jit);
        interpreter.run().expect("benchmark completes");
        loops = interpreter.jit_loops_run();
    }
    (out.0, loops, start.elapsed())
}

fn median(mut samples: Vec<Duration>) -> Duration {
    samples.sort_unstable();
    samples[samples.len() / 2]
}

#[test]
#[ignore = "timing benchmark; run in release with --ignored --nocapture"]
fn if_mod_workload_is_identical_and_jit_is_faster() {
    let src = source();
    let warm_off = run(&src, false);
    let warm_on = run(&src, true);
    assert_eq!(warm_off.0, " -5000000 \n 50005000 \n");
    assert_eq!(warm_on.0, warm_off.0, "same BASIC output");
    assert_eq!(warm_off.1, 0, "JIT-off run must not compile");
    if cfg!(feature = "jit") {
        // the If/Mod loop, and the loop calling AddToTotal (a Sub that writes a
        // global, which compiled code now calls)
        assert_eq!(warm_on.1, 2, "the If/Mod loop and the Sub-calling loop should compile");
    } else {
        assert_eq!(warm_on.1, 0);
    }

    // Alternate order to reduce systematic warm-cache and thermal bias.
    let (mut off, mut on) = (Vec::new(), Vec::new());
    for sample in 0..7 {
        let (a, b) = if sample % 2 == 0 {
            (run(&src, false), run(&src, true))
        } else {
            let b = run(&src, true);
            let a = run(&src, false);
            (a, b)
        };
        assert_eq!(a.0, b.0);
        assert_eq!(a.1, 0);
        if cfg!(feature = "jit") {
            assert_eq!(b.1, 2, "the If/Mod loop and the Sub-call loop compile");
        }
        off.push(a.2);
        on.push(b.2);
    }

    let off = median(off);
    let on = median(on);
    let speedup = off.as_secs_f64() / on.as_secs_f64();
    println!(
        "If/Mod + Sub-call benchmark: interpreter {:.4}s, JIT {:.4}s, {:.2}x faster ({warm_on_loops} compiled loop)",
        off.as_secs_f64(),
        on.as_secs_f64(),
        speedup,
        warm_on_loops = warm_on.1
    );

    if cfg!(feature = "jit") {
        assert!(
            on < off,
            "expected JIT median {on:?} below interpreter {off:?}"
        );
    }
}
