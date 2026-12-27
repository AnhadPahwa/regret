//! Checks the optimiser against the interpreter, without involving the code
//! generator, by running optimised IR in a small evaluator.

mod common;

use common::{evaluate, for_random_programs, interpret, sample_programs};
use regret::interpreter::TAPE_LEN;
use regret::ir::lower;
use regret::optimiser::optimise;
use regret::parser::parse;

fn compare_random_programs(seed: u64, count: usize, prefix: &str) {
    for_random_programs(seed, count, prefix, |source, program, expected| {
        let optimised = optimise(program);
        let actual = evaluate(&optimised, 200_000);
        assert!(
            *expected == actual,
            "optimising changed: {source}\nexpected {expected:?}\nactual {actual:?}\n{optimised}"
        );
    });
}

#[test]
fn matches_the_interpreter_near_the_left_end() {
    compare_random_programs(1, 10_000, "");
}

#[test]
fn matches_the_interpreter_near_the_right_end() {
    compare_random_programs(2, 300, &">".repeat(TAPE_LEN - 2));
}

#[test]
fn matches_the_interpreter_on_the_sample_programs() {
    for (name, source) in sample_programs() {
        let program = optimise(lower(&parse(source.as_bytes()).unwrap()));
        assert_eq!(evaluate(&program, 1_000_000), interpret(&source), "{name}");
    }
}
