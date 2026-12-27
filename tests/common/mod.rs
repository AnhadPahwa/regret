//! Shared by the tests that compare each stage with the interpreter.

use regret::ast::Position;
use regret::interpreter::{self, RuntimeError, TAPE_LEN};
use regret::ir::{Block, Op, lower};
use regret::parser::parse;

pub const INPUT: &[u8] = b"\x03\x00\xffab";

#[derive(Debug, PartialEq, Eq)]
pub enum End {
    Finished,
    OffLeft(Position),
    OffRight(Position),
    /// Ran for too long; probably an infinite loop.
    OutOfFuel,
}

/// Everything a program does that can be seen from outside.
#[derive(Debug, PartialEq, Eq)]
pub struct Behaviour {
    pub output: Vec<u8>,
    pub unread: Vec<u8>,
    pub end: End,
}

pub fn interpret(source: &str) -> Behaviour {
    let program = parse(source.as_bytes()).unwrap();
    observe(|input, output| interpreter::run(&program, input, output))
}

/// Records what `run` does with the standard input.
pub fn observe(
    run: impl FnOnce(&mut &'static [u8], &mut Vec<u8>) -> Result<(), RuntimeError>,
) -> Behaviour {
    let mut input = INPUT;
    let mut output = Vec::new();
    let end = match run(&mut input, &mut output) {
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

pub fn evaluate(program: &Block, fuel: u32) -> Behaviour {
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

/// Calls `check` with `count` random programs, each starting with `prefix`: the
/// source, its unoptimised IR, and what the interpreter does with it. Programs
/// that do not finish are skipped.
pub fn for_random_programs(
    seed: u64,
    count: usize,
    prefix: &str,
    check: impl Fn(&str, Block, &Behaviour),
) {
    let mut random = Random(seed);
    let (mut finished, mut failed) = (0, 0);

    for _ in 0..count {
        let mut suffix = String::new();
        random.program(16, 3, &mut suffix);
        let source = format!("{prefix}{suffix}.");

        let program = lower(&parse(source.as_bytes()).unwrap());
        let evaluated = evaluate(&program, 100_000);
        match evaluated.end {
            // The interpreter has no limit, so do not give it this program.
            End::OutOfFuel => continue,
            End::Finished => finished += 1,
            End::OffLeft(_) | End::OffRight(_) => failed += 1,
        }
        let expected = interpret(&source);
        assert!(evaluated == expected, "lowering changed: {suffix}");
        check(&suffix, program, &expected);
    }

    // Guard against the generator drifting until these tests prove nothing.
    assert!(finished > count / 10, "only {finished} of {count} finished");
    assert!(
        failed > count / 10,
        "only {failed} of {count} left the tape"
    );
}

/// The source of every program in `tests/programs`, by name.
pub fn sample_programs() -> Vec<(String, String)> {
    let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/programs");
    let programs: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let source = std::fs::read_to_string(&path).unwrap();
            (path.display().to_string(), source)
        })
        .collect();
    assert!(!programs.is_empty());
    programs
}
