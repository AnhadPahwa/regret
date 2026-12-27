//! A deliberately naive interpreter for plain Brainfuck.
//!
//! This is the reference the compiler is tested against and the baseline it is
//! benchmarked against, so it favours being obviously correct over being fast.
//!
//! Semantics:
//! - 30,000 cells of 8 bits, which wrap on overflow.
//! - Reading at end of input leaves the cell unchanged.
//! - Using a cell off either end of the tape is an error. `+ - . ,` and loop
//!   tests use the cell; moving the pointer does not.

use std::fmt;
use std::io::{self, Read, Write};

use crate::ast::{Block, Node, NodeKind, Position};

pub const TAPE_LEN: usize = 30_000;

#[derive(Debug)]
pub enum RuntimeError {
    /// Used a cell before the first one.
    OffLeftEnd(Position),
    /// Used a cell after the last one.
    OffRightEnd(Position),
    /// Input failed. End of input is not a failure.
    Input(io::Error),
    Output(io::Error),
}

impl RuntimeError {
    /// The instruction responsible, or `None` for I/O failures.
    pub fn position(&self) -> Option<Position> {
        match self {
            Self::OffLeftEnd(position) | Self::OffRightEnd(position) => Some(*position),
            Self::Input(_) | Self::Output(_) => None,
        }
    }
}

/// The message leaves out the position, so callers can put it where they like.
impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OffLeftEnd(_) => write!(f, "used a cell off the left end of the tape"),
            Self::OffRightEnd(_) => write!(
                f,
                "used a cell off the right end of the tape ({TAPE_LEN} cells)"
            ),
            Self::Input(error) => write!(f, "could not read input: {error}"),
            Self::Output(error) => write!(f, "could not write output: {error}"),
        }
    }
}

impl std::error::Error for RuntimeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Input(error) | Self::Output(error) => Some(error),
            Self::OffLeftEnd(_) | Self::OffRightEnd(_) => None,
        }
    }
}

/// Runs a program on a fresh tape.
///
/// `output` is flushed before each read, so prompts appear, and when the
/// program stops for any reason, so output before an error is not lost.
pub fn run(
    program: &Block,
    input: &mut impl Read,
    output: &mut impl Write,
) -> Result<(), RuntimeError> {
    let result = execute(program, input, output);
    let flushed = output.flush().map_err(RuntimeError::Output);
    result.and(flushed)
}

fn execute(
    program: &Block,
    input: &mut impl Read,
    output: &mut impl Write,
) -> Result<(), RuntimeError> {
    let mut tape = vec![0u8; TAPE_LEN];
    // Signed because the pointer may leave the tape, as long as no cell is
    // used while it is out there.
    let mut pointer: isize = 0;

    let mut current = program.0.iter();
    // For each running loop: where to resume after it, its body, and the
    // position of its `[`. Explicit for the same reason as in the parser:
    // nesting must not use up the stack.
    let mut running_loops: Vec<(std::slice::Iter<Node>, &Block, Position)> = Vec::new();

    loop {
        let Some(node) = current.next() else {
            // End of a block: either the program or a loop body.
            let Some((resume, body, position)) = running_loops.pop() else {
                return Ok(());
            };
            if *cell(&mut tape, pointer, position)? == 0 {
                current = resume;
            } else {
                current = body.0.iter();
                running_loops.push((resume, body, position));
            }
            continue;
        };

        match &node.kind {
            NodeKind::Right => pointer += 1,
            NodeKind::Left => pointer -= 1,
            NodeKind::Increment => {
                let cell = cell(&mut tape, pointer, node.position)?;
                *cell = cell.wrapping_add(1);
            }
            NodeKind::Decrement => {
                let cell = cell(&mut tape, pointer, node.position)?;
                *cell = cell.wrapping_sub(1);
            }
            NodeKind::Output => {
                let byte = *cell(&mut tape, pointer, node.position)?;
                output.write_all(&[byte]).map_err(RuntimeError::Output)?;
            }
            NodeKind::Input => {
                // Checked first, so an off-tape read does not consume input.
                let cell = cell(&mut tape, pointer, node.position)?;
                output.flush().map_err(RuntimeError::Output)?;
                if let Some(byte) = read_byte(input).map_err(RuntimeError::Input)? {
                    *cell = byte;
                }
            }
            NodeKind::Extra(extra) => match *extra {},
            NodeKind::Loop(body) => {
                if *cell(&mut tape, pointer, node.position)? != 0 {
                    let resume = std::mem::replace(&mut current, body.0.iter());
                    running_loops.push((resume, body, node.position));
                }
            }
        }
    }
}

/// The cell under the pointer, or an error blaming the instruction at
/// `position` if the pointer is off the tape.
fn cell(tape: &mut [u8], pointer: isize, position: Position) -> Result<&mut u8, RuntimeError> {
    let index = usize::try_from(pointer).map_err(|_| RuntimeError::OffLeftEnd(position))?;
    tape.get_mut(index)
        .ok_or(RuntimeError::OffRightEnd(position))
}

/// Reads one byte, or `None` at end of input.
pub(crate) fn read_byte(input: &mut impl Read) -> io::Result<Option<u8>> {
    let mut byte = [0];
    match input.read_exact(&mut byte) {
        Ok(()) => Ok(Some(byte[0])),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;

    /// Runs `source`, returning its output and how it ended.
    fn run_source(source: &str, input: &[u8]) -> (Vec<u8>, Result<(), RuntimeError>) {
        let program = parse(source.as_bytes()).expect("test program should parse");
        let mut output = Vec::new();
        let result = run(&program, &mut &input[..], &mut output);
        (output, result)
    }

    /// Runs a program that is expected to succeed.
    fn output_of(source: &str, input: &[u8]) -> Vec<u8> {
        let (output, result) = run_source(source, input);
        result.expect("test program should succeed");
        output
    }

    #[test]
    fn cells_start_at_zero() {
        assert_eq!(output_of(".>.", b""), [0, 0]);
    }

    #[test]
    fn cells_are_independent() {
        assert_eq!(output_of("+>++>+++.<.<.", b""), [3, 2, 1]);
    }

    #[test]
    fn decrementing_zero_wraps_to_255() {
        assert_eq!(output_of("-.", b""), [255]);
    }

    #[test]
    fn incrementing_255_wraps_to_zero() {
        assert_eq!(output_of("-.+.", b""), [255, 0]);
        assert_eq!(output_of(&("+".repeat(256) + "."), b""), [0]);
    }

    #[test]
    fn loop_is_skipped_when_the_cell_is_zero() {
        assert_eq!(output_of("[+.]>+.", b""), [1]);
    }

    #[test]
    fn loop_repeats_until_the_cell_is_zero() {
        assert_eq!(output_of("+++[.-].", b""), [3, 2, 1, 0]);
    }

    #[test]
    fn loop_tests_the_cell_under_the_pointer_at_its_end() {
        // Enters on cell 0, leaves on cell 1, which is zero.
        assert_eq!(output_of("+[>]<.", b""), [1]);
    }

    #[test]
    fn nested_loops_multiply() {
        // 2 * 3 * 4, using a scratch cell per level.
        assert_eq!(output_of("++[>+++[>++++[>+<-]<-]<-]>>>.", b""), [24]);
    }

    #[test]
    fn adjacent_loops_inside_a_loop_each_run() {
        assert_eq!(output_of("++[>++[-]+++[-]<.-]", b""), [2, 1]);
    }

    #[test]
    fn reads_input_a_byte_at_a_time() {
        assert_eq!(output_of(",.,.", b"\x00\xff"), [0, 255]);
    }

    #[test]
    fn reading_at_eof_leaves_the_cell_unchanged() {
        assert_eq!(output_of("+++,.", b""), [3]);
        assert_eq!(output_of(",.,.,.", b"A"), *b"AAA");
    }

    #[test]
    fn using_a_cell_left_of_the_tape_is_an_error() {
        let (output, result) = run_source("+.\n <+.", b"");
        assert_eq!(output, [1], "output before the error is kept");
        assert!(matches!(
            result,
            Err(RuntimeError::OffLeftEnd(Position { line: 2, column: 3 }))
        ));
    }

    #[test]
    fn last_cell_is_usable_but_the_next_is_off_the_tape() {
        let to_last_cell = ">".repeat(TAPE_LEN - 1);
        assert_eq!(output_of(&format!("{to_last_cell}+."), b""), [1]);

        let (_, result) = run_source(&format!("{to_last_cell}\n>+"), b"");
        assert!(matches!(
            result,
            Err(RuntimeError::OffRightEnd(Position { line: 2, column: 2 }))
        ));
    }

    #[test]
    fn leaving_the_tape_is_fine_if_no_cell_is_used_there() {
        assert_eq!(output_of("<>+.", b""), [1]);
        assert_eq!(output_of("+.<<<", b""), [1]);
        let past_the_end = ">".repeat(TAPE_LEN + 5);
        let back = "<".repeat(TAPE_LEN + 5);
        assert_eq!(output_of(&format!("{past_the_end}{back}+."), b""), [1]);
    }

    #[test]
    fn every_use_of_a_cell_off_the_tape_is_an_error() {
        for instruction in ["+", "-", ".", ",", "[]"] {
            let (_, result) = run_source(&format!("<{instruction}"), b"x");
            assert!(
                matches!(
                    result,
                    Err(RuntimeError::OffLeftEnd(Position { line: 1, column: 2 }))
                ),
                "{instruction}: {result:?}"
            );
        }
    }

    #[test]
    fn a_skipped_loop_does_not_use_the_cells_in_its_body() {
        assert_eq!(output_of("[-<+>].", b""), [0]);
    }

    #[test]
    fn loop_test_off_the_tape_blames_the_loop() {
        let (_, result) = run_source("+\n [<]", b"");
        assert!(matches!(
            result,
            Err(RuntimeError::OffLeftEnd(Position { line: 2, column: 2 }))
        ));
    }

    #[test]
    fn running_off_the_tape_inside_a_loop_is_an_error() {
        let (_, result) = run_source("+[>+]", b"");
        assert!(matches!(
            result,
            Err(RuntimeError::OffRightEnd(Position { line: 1, column: 4 }))
        ));
    }

    #[test]
    fn very_deep_nesting_does_not_overflow_the_stack() {
        let depth = 200_000;
        let source = format!("+{}-{}.", "[".repeat(depth), "]".repeat(depth));
        assert_eq!(output_of(&source, b""), [0]);
    }

    #[test]
    fn io_failures_are_reported() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("broken"))
            }
        }
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("broken"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let read = run(&parse(b",").unwrap(), &mut Broken, &mut Vec::new());
        assert!(matches!(read, Err(RuntimeError::Input(_))));
        let write = run(&parse(b".").unwrap(), &mut io::empty(), &mut Broken);
        assert!(matches!(write, Err(RuntimeError::Output(_))));
    }
}
