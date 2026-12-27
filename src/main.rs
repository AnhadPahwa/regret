use std::ffi::{OsStr, OsString};
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::process::ExitCode;

use regret::{interpreter, ir, optimiser, parser};

const USAGE: &str = "\
usage: regret [--ir] <file.bf>

  --ir    print the optimised IR instead of running the program";

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    let result = match args.as_slice() {
        [flag] if *flag == "--help" || *flag == "-h" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        [flag, path] if *flag == "--ir" => print_ir(Path::new(path)),
        [path] if *path != "--ir" => run_file(Path::new(path)),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// Parses a file, turning any failure into a printable message.
fn parse_file(path: &Path) -> Result<regret::ast::Block, String> {
    let name = path.display();
    let source = std::fs::read(path).map_err(|error| format!("{name}: error: {error}"))?;
    parser::parse(&source).map_err(|error| format!("{name}:{}: error: {error}", error.position()))
}

fn print_ir(path: &Path) -> Result<(), String> {
    let program = optimiser::optimise(ir::lower(&parse_file(path)?));
    let mut output = BufWriter::new(io::stdout().lock());
    write!(output, "{program}")
        .and_then(|()| output.flush())
        .map_err(|error| format!("error: could not write output: {error}"))
}

/// Runs a file with the interpreter; there is no code generator yet.
fn run_file(path: &Path) -> Result<(), String> {
    let name = path.display();
    let program = parse_file(path)?;

    let mut input = io::stdin().lock();
    let mut output = BufWriter::new(io::stdout().lock());
    interpreter::run(&program, &mut input, &mut output).map_err(|error| match error.position() {
        Some(position) => format!("{name}:{position}: error: {error}"),
        None => format!("{name}: error: {error}"),
    })
}
