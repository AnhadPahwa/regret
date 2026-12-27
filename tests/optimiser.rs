//! Checks the optimiser against the interpreter on random programs.
//!
//! There is no code generator yet, so a small IR evaluator stands in for it.

use regret::ast::Position;
use regret::interpreter::{self, RuntimeError, TAPE_LEN};
use regret::ir::{Block, Op, lower};
use regret::optimiser::optimise;
use regret::parser::parse;

const INPUT: &[u8] = b"\x03\x00\xffab";

#[derive(Debug, PartialEq, Eq)]
enum End {
    Finished,
    OffLeft(Position),
    OffRight(Position),
    /// Ran for too long; probably an infinite loop.
    OutOfFuel,
}

/// Everything a program does that can be seen from outside.
#[derive(Debug, PartialEq, Eq)]
struct Behaviour {
    output: Vec<u8>,
    unread: Vec<u8>,
    end: End,
}

fn interpret(source: &str) -> Behaviour {
    let program = parse(source.as_bytes()).unwrap();
    let mut input = INPUT;
    let mut output = Vec::new();
    let end = match interpreter::run(&program, &mut input, &mut output) {
        Ok(()) => End::Finished,
        Err(RuntimeError::OffLeftEnd(position)) => End::OffLeft(position),
        Err(RuntimeError::OffRightEnd(position)) => End::OffRight(position),
        Err(error) => panic!("{error}"),
    };
    Behaviour {
        output,
        unread: input.to_vec(),
        end,
    }
}

struct Machine {
    tape: Vec<u8>,
    pointer: isize,
    input: &'static [u8],
    output: Vec<u8>,
    fuel: u32,
}

impl Machine {
    fn cell(&mut self, offset: isize, position: Position) -> Result<&mut u8, End> {
        let index = usize::try_from(self.pointer + offset).map_err(|_| End::OffLeft(position))?;
        self.tape.get_mut(index).ok_or(End::OffRight(position))
    }

    fn burn(&mut self) -> Result<(), End> {
        self.fuel = self.fuel.checked_sub(1).ok_or(End::OutOfFuel)?;
        Ok(())
    }

    fn run(&mut self, block: &Block) -> Result<(), End> {
        for inst in &block.0 {
            self.burn()?;
            let position = inst.position;
            match &inst.op {
                Op::Move(distance) => self.pointer += distance,
                Op::Add { offset, value } => {
                    let cell = self.cell(*offset, position)?;
                    *cell = cell.wrapping_add(*value);
                }
                Op::Set { offset, value } => *self.cell(*offset, position)? = *value,
                Op::Output { offset } => {
                    let byte = *self.cell(*offset, position)?;
                    self.output.push(byte);
                }
                Op::Input { offset } => {
                    self.cell(*offset, position)?;
                    if let Some((byte, rest)) = self.input.split_first() {
                        self.input = rest;
                        *self.cell(*offset, position)? = *byte;
                    }
                }
                Op::Loop(body) => {
                    while *self.cell(0, position)? != 0 {
                        self.burn()?;
                        self.run(body)?;
                    }
                }
                Op::Scan(step) => {
                    while *self.cell(0, position)? != 0 {
                        self.pointer += step;
                    }
                }
                Op::Multiply(targets) => {
                    let current = *self.cell(0, position)?;
                    if current != 0 {
                        for target in targets {
                            let cell = self.cell(target.offset, target.position)?;
                            *cell = cell.wrapping_add(current.wrapping_mul(target.factor));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn evaluate(program: &Block, fuel: u32) -> Behaviour {
    let mut machine = Machine {
        tape: vec![0; TAPE_LEN],
        pointer: 0,
        input: INPUT,
        output: Vec::new(),
        fuel,
    };
    let end = machine.run(program).err().unwrap_or(End::Finished);
    Behaviour {
        output: machine.output,
        unread: machine.input.to_vec(),
        end,
    }
}

/// A small xorshift generator, so failures are repeatable.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) as usize % limit
    }

    /// Appends up to `length` random pieces, favouring loops the optimiser
    /// recognises and near misses.
    fn program(&mut self, length: usize, depth: usize, source: &mut String) {
        const PIECES: &[&str] = &[
            "+",
            "+",
            "-",
            "-",
            ">",
            ">",
            "<",
            "<",
            ".",
            ".",
            ",",
            "+-",
            "<>",
            "[-]",
            "[+]",
            "[--]",
            "[>]",
            "[<]",
            "[>>]",
            "[->+<]",
            "[-<+>]",
            "[->++>-<<]",
            "[+>+<]",
            "[<+->-]",
            "[->+-<]",
            "[->+>]",
        ];
        for _ in 0..self.below(length + 1) {
            if depth > 0 && self.below(5) == 0 {
                source.push('[');
                self.program(length / 2, depth - 1, source);
                source.push(']');
            } else {
                source.push_str(PIECES[self.below(PIECES.len())]);
            }
        }
    }
}

/// Compares `count` random programs, each run after `prefix`.
fn compare_random_programs(seed: u64, count: usize, prefix: &str) {
    let mut random = Random(seed);
    let (mut finished, mut failed) = (0, 0);

    for _ in 0..count {
        let mut suffix = String::new();
        random.program(16, 3, &mut suffix);
        let source = format!("{prefix}{suffix}.");

        let unoptimised = lower(&parse(source.as_bytes()).unwrap());
        let expected = evaluate(&unoptimised, 100_000);
        match expected.end {
            // The interpreter has no limit, so do not give it this program.
            End::OutOfFuel => continue,
            End::Finished => finished += 1,
            End::OffLeft(_) | End::OffRight(_) => failed += 1,
        }
        assert!(expected == interpret(&source), "lowering changed: {suffix}");

        let optimised = optimise(unoptimised);
        let actual = evaluate(&optimised, 200_000);
        assert!(
            expected == actual,
            "optimising changed: {suffix}\nexpected {expected:?}\nactual {actual:?}\n{optimised}"
        );
    }

    // Guard against the generator drifting until this test proves nothing.
    assert!(finished > count / 10, "only {finished} of {count} finished");
    assert!(
        failed > count / 10,
        "only {failed} of {count} left the tape"
    );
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
    for name in ["hello", "cat", "triangle"] {
        let path = format!("{}/tests/programs/{name}.bf", env!("CARGO_MANIFEST_DIR"));
        let source = std::fs::read_to_string(path).unwrap();
        let program = optimise(lower(&parse(source.as_bytes()).unwrap()));
        assert_eq!(evaluate(&program, 1_000_000), interpret(&source), "{name}");
    }
}
