//! Times the interpreter against compiled code. Run with `cargo bench`.
//!
//! Each figure is the median of several runs. Every run's output is compared
//! with the interpreter's, so a wrong answer cannot count as a fast one.

use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use regret::ast;
use regret::compiler::{Program, compile};
use regret::interpreter;
use regret::ir::lower;
use regret::optimiser::optimise;
use regret::parser::parse;

const RUNS: usize = 5;

fn main() {
    println!(
        "{:<10} {:>13} {:>13} {:>13} {:>13} {:>9}",
        "program", "interpreter", "unoptimised", "optimised", "compile time", "speedup"
    );

    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("benches/programs");
    let mut paths: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();

    for path in paths {
        let name = path.file_stem().unwrap().to_string_lossy();
        let program = parse(&std::fs::read(&path).unwrap()).unwrap();
        let expected = interpret(&program);

        let interpreter = median(|| assert!(interpret(&program) == expected));

        let unoptimised = compile(&lower(&program)).unwrap();
        let unoptimised = median(|| assert!(run(&unoptimised) == expected));

        let mut compiled = None;
        let compiling = median(|| compiled = Some(compile(&optimise(lower(&program))).unwrap()));
        let compiled = compiled.unwrap();
        let optimised = median(|| assert!(run(&compiled) == expected));

        // Compiling happens on every run of the command, so it counts.
        let speedup = interpreter.as_secs_f64() / (compiling + optimised).as_secs_f64();
        println!(
            "{name:<10} {:>13} {:>13} {:>13} {:>13} {speedup:>8.1}x",
            milliseconds(interpreter),
            milliseconds(unoptimised),
            milliseconds(optimised),
            milliseconds(compiling),
        );
    }
    println!("\nspeedup = interpreter / (compile time + optimised)");
}

fn interpret(program: &ast::Block) -> Vec<u8> {
    let mut output = Vec::new();
    interpreter::run(program, &mut io::empty(), &mut output).unwrap();
    output
}

fn run(program: &Program) -> Vec<u8> {
    let mut output = Vec::new();
    program.run(&mut io::empty(), &mut output).unwrap();
    output
}

fn median(mut action: impl FnMut()) -> Duration {
    let mut times: Vec<_> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            action();
            start.elapsed()
        })
        .collect();
    times.sort();
    times[RUNS / 2]
}

fn milliseconds(time: Duration) -> String {
    format!("{:.2} ms", time.as_secs_f64() * 1000.0)
}
