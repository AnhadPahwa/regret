use std::ffi::{OsStr, OsString};
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::process::ExitCode;

use regret::interpreter::RuntimeError;
use regret::{compiler, interpreter, ir, optimiser, parser};

const USAGE: &str = "\
usage: regret [--interpret | --ir] <file.bf>

  --interpret    run with the slow reference interpreter instead of compiling
  --ir           print the optimised IR instead of running the program";

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    let result = match args.as_slice() {
        [flag] if *flag == "--help" || *flag == "-h" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        [flag, path] if *flag == "--ir" => print_ir(Path::new(path)),
        [flag, path] if *flag == "--interpret" => interpret(Path::new(path)),
        [path] if !path.as_encoded_bytes().starts_with(b"--") => compile_and_run(Path::new(path)),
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

/// Parses a file and optimises it.
fn build_ir(path: &Path) -> Result<ir::Block, String> {
    Ok(optimiser::optimise(ir::lower(&parse_file(path)?)))
}

fn print_ir(path: &Path) -> Result<(), String> {
    let program = build_ir(path)?;
    let mut output = BufWriter::new(io::stdout().lock());
    write!(output, "{program}")
        .and_then(|()| output.flush())
        .map_err(|error| format!("error: could not write output: {error}"))
}

fn compile_and_run(path: &Path) -> Result<(), String> {
    let program = compiler::compile(&build_ir(path)?)
        .map_err(|error| format!("{}: error: {error}", path.display()))?;
    let mut output = BufWriter::new(io::stdout().lock());
    program
        .run(&mut io::stdin().lock(), &mut output)
        .map_err(|error| describe(path, &error))
}

fn interpret(path: &Path) -> Result<(), String> {
    let program = parse_file(path)?;
    let mut output = BufWriter::new(io::stdout().lock());
    interpreter::run(&program, &mut io::stdin().lock(), &mut output)
        .map_err(|error| describe(path, &error))
}

fn describe(path: &Path, error: &RuntimeError) -> String {
    let name = path.display();
    match error.position() {
        Some(position) => format!("{name}:{position}: error: {error}"),
        None => format!("{name}: error: {error}"),
    }
}
