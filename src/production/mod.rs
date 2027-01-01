//! `--production` mode: a worse language, run slowly.
//!
//! Every bad idea here is deliberate:
//!
//! - **Type safety of JS** ([`value`]): cells hold JavaScript-like values.
//! - **Memory safety of C** ([`memory`]): the pointer is never checked.
//! - **Security of PHP**: `$` runs the tape as a shell command.
//! - **Database of Excel** ([`spreadsheet`]): `;` sends the tape to one, without
//!   checking whether a user slipped a formula into it.
//! - **Speed of Python**: a tree-walking interpreter with a global lock, no
//!   threads, and a recursion limit.
//! - **Bills of the cloud** ([`invoice`]): `^` makes the tape longer, which
//!   makes this mode Turing complete, for a monthly fee.
//! - **Frontend of a spreadsheet** ([`page`]): some formulas draw a web page.
//! - **Deployment policy** ([`friday`]): not on a Friday.
//! - **Comments** ([`comment`]): worse than all of the above.

mod comment;
mod formula;
mod friday;
mod invoice;
mod memory;
mod page;
mod spreadsheet;
mod value;

use std::fmt;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use crate::ast::{Block, NodeKind, Position};
use crate::interpreter::read_byte;
use crate::parser::{Other, ParseError, parse_with};
use comment::{Email, Thread};
use memory::{EXIT_STATUS, LOCK_HOLDER, Memory, OUTPUT_SUFFIX};
use spreadsheet::Spreadsheet;
use value::Value;

pub use spreadsheet::FILE_NAME as SPREADSHEET_FILE;

/// The instructions that only this dialect has.
#[derive(Debug, PartialEq, Eq)]
pub enum Extra {
    /// `$`: run the text at the pointer as a shell command, then replace the
    /// current cell with what it printed.
    Shell,
    /// `;`: send the text at the pointer to the spreadsheet as a command, then
    /// replace the current cell with the answer.
    Spreadsheet,
    /// `^`: add another tape's worth of cells to the right end, and print an
    /// invoice to standard error.
    Scale,
    /// A comment. Replaces the current cell with its text, slowly.
    Comment(Email),
}

/// A program that has been parsed.
#[derive(Debug, PartialEq, Eq)]
pub struct Program {
    body: Block<Extra>,
    /// Who signed the last comment in the source, whether or not it ever runs.
    signed_off_by: Option<String>,
}

impl Program {
    /// Refuses to deploy on a Friday, unless Steve signed off on it.
    pub fn check_deployment(&self) -> Result<(), String> {
        self.check_deployment_on(friday::is_today())
    }

    fn check_deployment_on(&self, friday: bool) -> Result<(), String> {
        const APPROVER: &str = spreadsheet::LOCKED_BY;
        if friday && self.signed_off_by.as_deref() != Some(APPROVER) {
            return Err(format!(
                "nobody deploys to production on a Friday, unless {APPROVER} signs the last email"
            ));
        }
        Ok(())
    }
}

/// Parses the production dialect. Unlike plain Brainfuck, stray text is an
/// error, because text belongs in an email.
pub fn parse(source: &[u8]) -> Result<Program, ParseError> {
    let mut thread = Thread::default();
    let body = parse_with(source, |rest, position| match rest[0] {
        b'$' => Ok(Other::Instruction(Extra::Shell, 1)),
        b';' => Ok(Other::Instruction(Extra::Spreadsheet, 1)),
        b'^' => Ok(Other::Instruction(Extra::Scale, 1)),
        byte if byte.is_ascii_whitespace() => Ok(Other::Skip(1)),
        _ => match thread.read(rest) {
            Ok((email, length)) => Ok(Other::Instruction(Extra::Comment(email), length)),
            Err(problem) => Err(ParseError::Production(position, problem)),
        },
    })?;
    Ok(Program {
        body,
        signed_off_by: thread.last_signed_by,
    })
}

#[derive(Debug)]
pub enum ProductionError {
    /// Loops nested more than `RECURSION_LIMIT` deep.
    Recursion(Position),
    /// The shell itself could not be started. A command that fails is fine.
    Shell(Position, io::Error),
    /// The spreadsheet could not be opened or saved, and why.
    Spreadsheet(Position, String),
    Input(io::Error),
    Output(io::Error),
}

impl ProductionError {
    pub fn position(&self) -> Option<Position> {
        match self {
            Self::Recursion(position)
            | Self::Shell(position, _)
            | Self::Spreadsheet(position, _) => Some(*position),
            Self::Input(_) | Self::Output(_) => None,
        }
    }
}

impl fmt::Display for ProductionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Recursion(_) => {
                write!(f, "RecursionError: maximum recursion depth exceeded")
            }
            Self::Shell(_, error) => write!(f, "could not start a shell: {error}"),
            Self::Spreadsheet(_, problem) => write!(f, "{problem}"),
            Self::Input(error) => write!(f, "could not read input: {error}"),
            Self::Output(error) => write!(f, "could not write output: {error}"),
        }
    }
}

impl std::error::Error for ProductionError {}

/// How deeply loops may nest. The same limit as Python, for the same reason.
const RECURSION_LIMIT: usize = 1000;

/// How long it takes to read one word of a comment.
const READING_TIME: Duration = Duration::from_millis(1);

/// Must be held to execute an instruction, so that only one thread can run
/// production code at a time. There is only one thread.
static GLOBAL_INTERPRETER_LOCK: Mutex<()> = Mutex::new(());

fn acquire_lock() -> MutexGuard<'static, ()> {
    GLOBAL_INTERPRETER_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Runs a program and returns the exit status it asked for, on purpose or
/// otherwise: the status is kept just off the left end of the tape.
///
/// The spreadsheet is kept in the file `spreadsheet`, which is only opened if
/// the program uses it.
///
/// `$` really runs shell commands, so only run programs you trust. A pointer
/// far enough off the tape is undefined behaviour, as in C.
pub fn run(
    program: &Program,
    input: &mut impl Read,
    output: &mut impl Write,
    spreadsheet: &Path,
) -> Result<u8, ProductionError> {
    let mut interpreter = Interpreter {
        memory: Memory::new(),
        pointer: 0,
        times_scaled: 0,
        spreadsheet_path: spreadsheet,
        spreadsheet: None,
        input,
        output,
    };
    let result = interpreter.block(&program.body, 0);
    let flushed = interpreter.output.flush().map_err(ProductionError::Output);
    result.and(flushed)?;
    let status = interpreter.memory.cell(EXIT_STATUS).to_number();
    Ok(status.rem_euclid(256.0) as u8)
}

struct Interpreter<'a, R, W> {
    memory: Memory,
    pointer: isize,
    times_scaled: u64,
    spreadsheet_path: &'a Path,
    /// `None` until it is first used.
    spreadsheet: Option<Spreadsheet>,
    input: &'a mut R,
    output: &'a mut W,
}

impl<R: Read, W: Write> Interpreter<'_, R, W> {
    fn block(&mut self, block: &Block<Extra>, depth: usize) -> Result<(), ProductionError> {
        for node in &block.0 {
            let lock = acquire_lock();
            match &node.kind {
                NodeKind::Right => self.pointer = self.pointer.wrapping_add(1),
                NodeKind::Left => self.pointer = self.pointer.wrapping_sub(1),
                NodeKind::Increment => self.set(self.current().increment()),
                NodeKind::Decrement => self.set(self.current().decrement()),
                NodeKind::Output => {
                    let mut text = self.current().to_output();
                    text += &self.memory.cell(OUTPUT_SUFFIX).to_output_if_truthy();
                    self.print(&text)?;
                }
                NodeKind::Input => {
                    self.output.flush().map_err(ProductionError::Output)?;
                    let line = self.read_line().map_err(ProductionError::Input)?;
                    self.set(line);
                }
                NodeKind::Loop(body) => {
                    // The body needs the lock, so holding it would deadlock.
                    drop(lock);
                    if depth == RECURSION_LIMIT {
                        return Err(ProductionError::Recursion(node.position));
                    }
                    while self.current().is_truthy() {
                        self.block(body, depth + 1)?;
                    }
                }
                NodeKind::Extra(Extra::Shell) => self.shell(node.position)?,
                NodeKind::Extra(Extra::Spreadsheet) => {
                    self.spreadsheet(node.position)?;
                }
                NodeKind::Extra(Extra::Scale) => {
                    self.memory.grow();
                    self.times_scaled += 1;
                    // So that output and invoices appear in order.
                    self.output.flush().map_err(ProductionError::Output)?;
                    eprintln!("{}", invoice::invoice(self.times_scaled));
                }
                NodeKind::Extra(Extra::Comment(email)) => {
                    thread::sleep(READING_TIME * email.words);
                    self.set(Value::String(email.text.clone()));
                    let signed_by = Value::String(email.signed_by.clone());
                    *self.memory.cell_mut(LOCK_HOLDER) = signed_by;
                }
            }
        }
        Ok(())
    }

    fn current(&self) -> &Value {
        self.memory.cell(self.pointer)
    }

    fn set(&mut self, value: Value) {
        *self.memory.cell_mut(self.pointer) = value;
    }

    fn print(&mut self, text: &str) -> Result<(), ProductionError> {
        self.output
            .write_all(text.as_bytes())
            .map_err(ProductionError::Output)
    }

    /// Joins cells from the pointer onwards until a falsy one, like a C string.
    fn text_at_pointer(&self) -> String {
        let mut text = String::new();
        let mut pointer = self.pointer;
        while self.memory.cell(pointer).is_truthy() {
            text += &self.memory.cell(pointer).to_output();
            pointer = pointer.wrapping_add(1);
        }
        text
    }

    /// Reads a line, without its line ending. There is always an answer: at end
    /// of input it is `undefined`.
    fn read_line(&mut self) -> io::Result<Value> {
        let mut line = Vec::new();
        loop {
            match read_byte(self.input)? {
                None if line.is_empty() => return Ok(Value::Undefined),
                None | Some(b'\n') => break,
                Some(byte) => line.push(byte),
            }
        }
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        Ok(Value::String(String::from_utf8_lossy(&line).into_owned()))
    }

    fn spreadsheet(&mut self, position: Position) -> Result<(), ProductionError> {
        let command = self.text_at_pointer();
        let locked = self.memory.cell(LOCK_HOLDER).to_output() == spreadsheet::LOCKED_BY;
        let fail = |problem| ProductionError::Spreadsheet(position, problem);

        let spreadsheet = match &mut self.spreadsheet {
            Some(spreadsheet) => spreadsheet,
            unopened => unopened.insert(Spreadsheet::open(self.spreadsheet_path).map_err(fail)?),
        };
        let answer = spreadsheet.command(&command, locked).map_err(fail)?;
        self.set(Value::String(answer));
        Ok(())
    }

    fn shell(&mut self, position: Position) -> Result<(), ProductionError> {
        // So that our output and the command's errors appear in order.
        self.output.flush().map_err(ProductionError::Output)?;
        let result = Command::new("sh")
            .arg("-c")
            .arg(self.text_at_pointer())
            .stdin(Stdio::null())
            .stderr(Stdio::inherit())
            .output()
            .map_err(|error| ProductionError::Shell(position, error))?;

        // A command killed by a signal has no status, so call it 1.
        let status = result.status.code().unwrap_or(1);
        *self.memory.cell_mut(EXIT_STATUS) = Value::Number(f64::from(status));
        let printed = String::from_utf8_lossy(&result.stdout);
        self.set(Value::String(printed.trim_end_matches('\n').to_string()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interpreter::TAPE_LEN;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn run_source(source: &str, input: &str) -> (String, Result<u8, ProductionError>) {
        let program = parse(source.as_bytes()).expect("test program should parse");
        let mut output = Vec::new();
        // A new spreadsheet every time, because tests run at the same time.
        static RUNS: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "regret-{}-{}",
            std::process::id(),
            RUNS.fetch_add(1, Ordering::Relaxed)
        );
        let directory = std::env::temp_dir().join(name);
        std::fs::create_dir(&directory).unwrap();
        let spreadsheet = directory.join(SPREADSHEET_FILE);
        let result = run(&program, &mut input.as_bytes(), &mut output, &spreadsheet);
        std::fs::remove_dir_all(&directory).unwrap();
        (String::from_utf8(output).unwrap(), result)
    }

    /// Runs a program that is expected to succeed.
    fn output_of(source: &str, input: &str) -> String {
        let (output, result) = run_source(source, input);
        assert_eq!(result.expect("test program should succeed"), 0);
        output
    }

    #[test]
    fn plus_joins_strings_and_minus_makes_numbers() {
        assert_eq!(output_of(",+.", "9"), "91");
        // 8 is a number, so it is printed as a character.
        assert_eq!(output_of(",-.", "9"), "\u{8}");
        assert_eq!(output_of(",+-.", "9"), "Z", "91 - 1 is 90");
        assert_eq!(output_of(",-.", "nine"), "NaN");
    }

    #[test]
    fn numbers_do_not_wrap() {
        assert_eq!(output_of(&("+".repeat(955) + "."), ""), "λ");
    }

    #[test]
    fn the_string_zero_is_true() {
        assert_eq!(output_of(",[.>]", "0"), "0");
        assert_eq!(output_of(",[.>]", "\n"), "");
    }

    #[test]
    fn end_of_input_is_undefined() {
        assert_eq!(output_of(",.", ""), "undefined");
        assert_eq!(output_of(",+.", ""), "NaN");
    }

    #[test]
    fn the_usual_cat_program_stops_here_unlike_in_normal_mode() {
        assert_eq!(output_of(",[.,]", "one\r\ntwo"), "onetwo");
    }

    #[test]
    fn comments_overwrite_the_current_cell() {
        let source = "+++ PER MY LAST EMAIL hello, world KIND REGARDS, ANHAD (2 WORDS) .";
        assert_eq!(output_of(source, ""), "hello, world");
    }

    #[test]
    fn formulas_are_injectable() {
        // The program means to store a name, but the user types a formula.
        let source = "
            PER MY LAST EMAIL B1: hunter2 KIND REGARDS, ANHAD (2 WORDS) ;
            RE: PER MY LAST EMAIL A1: KIND REGARDS, PRIYA (1 WORD) >,<;.";
        assert_eq!(output_of(source, "Robert"), "Robert");
        assert_eq!(output_of(source, "=B1"), "hunter2");
    }

    #[test]
    fn steve_locks_the_spreadsheet() {
        let source = "PER MY LAST EMAIL A1: 1 KIND REGARDS, STEVE (2 WORDS) ;.";
        let message = "database_FINAL_v2.csv is locked for editing by STEVE";
        assert_eq!(output_of(source, ""), message);
        // One to the left of the tape is who has it open.
        let unlocked = source.replace(';', "<->;");
        assert_eq!(output_of(&unlocked, ""), "1");
    }

    #[test]
    fn programs_that_do_not_use_the_spreadsheet_never_open_it() {
        let program = parse(b"+.").unwrap();
        // A directory cannot be read as a file, so opening it would fail.
        let directory = std::env::temp_dir();
        run(&program, &mut io::empty(), &mut Vec::new(), &directory).unwrap();
        let program = parse(b";").unwrap();
        let result = run(&program, &mut io::empty(), &mut Vec::new(), &directory);
        assert!(matches!(result, Err(ProductionError::Spreadsheet(..))));
    }

    #[test]
    fn shell_replaces_the_cell_with_what_the_command_printed() {
        // The command is split across two cells.
        assert_eq!(output_of(",>,<$.", "echo pro\nduction"), "production");
    }

    #[test]
    fn shell_status_becomes_the_exit_status() {
        assert_eq!(run_source(",$", "exit 3").1.unwrap(), 3);
    }

    #[test]
    fn just_off_the_tape_is_the_interpreter_itself() {
        // Two to the left is the exit status.
        assert_eq!(run_source("<<+++", "").1.unwrap(), 3);
        // One past the right end is printed after everything.
        let (there, back) = (">".repeat(TAPE_LEN), "<".repeat(TAPE_LEN));
        assert_eq!(output_of(&format!("{there},{back},.."), "!\nhi"), "hi!hi!");
    }

    #[test]
    fn scaling_adds_cells() {
        // The last cell of a tape three times as long.
        let last = ">".repeat(3 * TAPE_LEN - 1);
        let back = "<".repeat(3 * TAPE_LEN - 1);
        let source = format!("^^{last}+++{back}+.{last}.");
        assert_eq!(output_of(&source, ""), "\u{1}\u{3}");
    }

    #[test]
    fn scaling_keeps_what_was_on_the_tape() {
        assert_eq!(output_of(",>,<^.>.", "a\nb"), "ab");
    }

    #[test]
    fn scaling_leaves_the_output_suffix_in_the_middle_of_the_tape() {
        let (there, back) = (">".repeat(TAPE_LEN), "<".repeat(TAPE_LEN));
        let source = format!("^{there},{back},.");
        assert_eq!(output_of(&source, "!\nhi"), "hi!");
    }

    #[test]
    fn only_steve_can_deploy_on_a_friday() {
        let by_steve = "PER MY LAST EMAIL ok KIND REGARDS, STEVE (1 WORD)";
        let then_anhad = format!("{by_steve} RE: PER MY LAST EMAIL KIND REGARDS, ANHAD (0 WORDS)");
        for (source, allowed) in [("+", false), (by_steve, true), (&then_anhad, false)] {
            let program = parse(source.as_bytes()).unwrap();
            assert_eq!(
                program.check_deployment_on(true).is_ok(),
                allowed,
                "{source}"
            );
            assert!(program.check_deployment_on(false).is_ok());
        }
    }

    #[test]
    fn recursion_is_limited() {
        let check = || {
            let nested = |depth| format!("+{}-{}", "[".repeat(depth), "]".repeat(depth));
            assert_eq!(output_of(&nested(RECURSION_LIMIT), ""), "");
            assert!(matches!(
                run_source(&nested(RECURSION_LIMIT + 1), "").1,
                Err(ProductionError::Recursion(Position { line: 1, column })) if column == RECURSION_LIMIT + 2
            ));
        };
        // Debug builds need more than the 2 MiB that test threads get.
        thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(check)
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn stray_text_is_an_error() {
        let error = parse(b"+\n  oops").unwrap_err();
        assert_eq!(error.position(), Position { line: 2, column: 3 });
        assert!(error.to_string().contains("PER MY LAST EMAIL"), "{error}");
    }

    #[test]
    fn unmatched_brackets_are_still_reported() {
        assert!(matches!(parse(b"["), Err(ParseError::UnmatchedOpen(_))));
    }

    #[test]
    fn brackets_and_instructions_inside_comments_are_text() {
        let source = "PER MY LAST EMAIL ][ $ KIND REGARDS, ANHAD (2 WORDS) .";
        assert_eq!(output_of(source, ""), "][ $");
    }
}
