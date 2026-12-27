//! Checks compiled code against the interpreter, with and without optimising.

mod common;

use common::{Behaviour, for_random_programs, interpret, observe, sample_programs};
use regret::compiler::compile;
use regret::interpreter::TAPE_LEN;
use regret::ir::{Block, lower};
use regret::optimiser::optimise;
use regret::parser::parse;

fn run_compiled(program: &Block) -> Behaviour {
    let compiled = compile(program).unwrap();
    observe(|input, output| compiled.run(input, output))
}

fn compare_random_programs(seed: u64, count: usize, prefix: &str) {
    for_random_programs(seed, count, prefix, |source, program, expected| {
        let actual = run_compiled(&program);
        assert!(
            *expected == actual,
            "compiling changed: {source}\nexpected {expected:?}\nactual {actual:?}"
        );
        let optimised = optimise(program);
        let actual = run_compiled(&optimised);
        assert!(
            *expected == actual,
            "compiling optimised IR changed: {source}\nexpected {expected:?}\nactual {actual:?}\n{optimised}"
        );
    });
}

#[test]
fn matches_the_interpreter_near_the_left_end() {
    compare_random_programs(3, 1_000, "");
}

#[test]
fn matches_the_interpreter_near_the_right_end() {
    compare_random_programs(4, 50, &">".repeat(TAPE_LEN - 2));
}

#[test]
fn matches_the_interpreter_on_the_sample_programs() {
    for (name, source) in sample_programs() {
        let program = lower(&parse(source.as_bytes()).unwrap());
        let expected = interpret(&source);
        assert_eq!(run_compiled(&program), expected, "{name}");
        assert_eq!(run_compiled(&optimise(program)), expected, "{name}");
    }
}

#[test]
fn matches_the_interpreter_on_deep_nesting() {
    let depth = 2_000;
    let source = format!("+{}-{}.", "[".repeat(depth), "]".repeat(depth));
    let program = lower(&parse(source.as_bytes()).unwrap());
    assert_eq!(run_compiled(&program), interpret(&source));
}
