use std::ffi::OsStr;
use std::io::{self, BufWriter};
use std::path::Path;
use std::process::ExitCode;

use regret::{interpreter, parser};

const USAGE: &str = "usage: regret <file.bf>";

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [path] = args.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if path == OsStr::new("--help") || path == OsStr::new("-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }

    match run_file(Path::new(path)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// Parses and runs one file, turning any failure into a printable message.
fn run_file(path: &Path) -> Result<(), String> {
    let name = path.display();
    let source = std::fs::read(path).map_err(|error| format!("{name}: error: {error}"))?;
    let program = parser::parse(&source)
        .map_err(|error| format!("{name}:{}: error: {error}", error.position()))?;

    let mut input = io::stdin().lock();
    let mut output = BufWriter::new(io::stdout().lock());
    interpreter::run(&program, &mut input, &mut output).map_err(|error| match error.position() {
        Some(position) => format!("{name}:{position}: error: {error}"),
        None => format!("{name}: error: {error}"),
    })
}
