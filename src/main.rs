use std::ffi::{OsStr, OsString};
use std::fmt::Display;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::process::ExitCode;

use regret::ast::Position;
use regret::{compiler, interpreter, ir, optimiser, parser, production};

const USAGE: &str = "\
usage: regret [--interpret | --ir | --production] <file.bf>

  --interpret    run with the slow reference interpreter instead of compiling
  --ir           print the optimised IR instead of running the program
  --production   run the production dialect, which can run shell commands";

const PRODUCTION_WARNING: &str = "\
WARNING: --production programs can run any shell command as you, and have no
memory safety. Only run programs you trust.";

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    let result = match args.as_slice() {
        [flag, path] if *flag == "--production" => run_production(Path::new(path)),
        [flag] if *flag == "--help" || *flag == "-h" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        [flag, path] if *flag == "--ir" => print_ir(Path::new(path)).map(|()| ExitCode::SUCCESS),
        [flag, path] if *flag == "--interpret" => {
            interpret(Path::new(path)).map(|()| ExitCode::SUCCESS)
        }
        [path] if !path.as_encoded_bytes().starts_with(b"--") => {
            compile_and_run(Path::new(path)).map(|()| ExitCode::SUCCESS)
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };

    result.unwrap_or_else(|message| {
        eprintln!("{message}");
        ExitCode::FAILURE
    })
}

/// Reads and parses a file, turning any failure into a printable message.
fn parse_file<T>(
    path: &Path,
    parse: impl Fn(&[u8]) -> Result<T, parser::ParseError>,
) -> Result<T, String> {
    let name = path.display();
    let source = std::fs::read(path).map_err(|error| format!("{name}: error: {error}"))?;
    parse(&source).map_err(|error| describe(path, Some(error.position()), &error))
}

/// Parses a file and optimises it.
fn build_ir(path: &Path) -> Result<ir::Block, String> {
    Ok(optimiser::optimise(ir::lower(&parse_file(
        path,
        parser::parse,
    )?)))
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
        .map_err(|error| describe(path, error.position(), &error))
}

fn interpret(path: &Path) -> Result<(), String> {
    let program = parse_file(path, parser::parse)?;
    let mut output = BufWriter::new(io::stdout().lock());
    interpreter::run(&program, &mut io::stdin().lock(), &mut output)
        .map_err(|error| describe(path, error.position(), &error))
}

/// The program chooses the exit status, whether or not it meant to.
fn run_production(path: &Path) -> Result<ExitCode, String> {
    let program = parse_file(path, production::parse)?;
    program
        .check_deployment()
        .map_err(|problem| format!("{}: error: {problem}", path.display()))?;
    eprintln!("{PRODUCTION_WARNING}");
    let mut output = BufWriter::new(io::stdout().lock());
    let spreadsheet = Path::new(production::SPREADSHEET_FILE);
    production::run(&program, &mut io::stdin().lock(), &mut output, spreadsheet)
        .map(ExitCode::from)
        .map_err(|error| describe(path, error.position(), &error))
}

fn describe(path: &Path, position: Option<Position>, error: &impl Display) -> String {
    let name = path.display();
    match position {
        Some(position) => format!("{name}:{position}: error: {error}"),
        None => format!("{name}: error: {error}"),
    }
}
