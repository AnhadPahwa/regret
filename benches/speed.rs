//! Times normal mode against `--production`, and what normal mode is made of.
//!
//! ```sh
//! cargo bench                              # print a table
//! cargo bench -- --chart docs/speed.svg    # also draw the chart
//! cargo bench -- --python                  # also time python/regret.py (slow)
//! ```
//!
//! Each figure is the median of several runs. Every run's output is compared
//! with the interpreter's, so a wrong answer cannot count as a fast one.
//!
//! Production mode gets the programs without their comments: plain comments
//! are errors there, and its own comments are slow on purpose, which would rig
//! the result. The programs also avoid relying on cells wrapping at 256,
//! because production numbers do not.

use std::fmt::Write as _;
use std::io;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use regret::compiler::compile;
use regret::ir::lower;
use regret::optimiser::optimise;
use regret::parser::parse;
use regret::{interpreter, production};

const RUNS: usize = 5;

/// Shortest first, so the chart reads from where compiling hurts to where it
/// helps.
const PROGRAMS: [&str; 5] = [
    "tests/programs/hello.bf",
    "benches/programs/printing.bf",
    "benches/programs/scanning.bf",
    "benches/programs/copying.bf",
    "benches/programs/counting.bf",
];

struct Timing {
    name: String,
    interpreter: Duration,
    /// Running code compiled without the optimiser.
    unoptimised: Duration,
    /// Optimising and compiling.
    compiling: Duration,
    /// Running the optimised code.
    running: Duration,
    production: Duration,
    /// The same interpreter as production, written in Python. Only with
    /// `--python`.
    python: Option<Duration>,
}

impl Timing {
    /// Normal mode compiles on every run, so that counts.
    fn normal(&self) -> Duration {
        self.compiling + self.running
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let python = args.iter().any(|arg| arg == "--python");
    let timings = PROGRAMS.map(|path| measure(Path::new(path), python));
    print_table(&timings);

    if let Some(flag) = args.iter().position(|arg| arg == "--chart") {
        let path = args.get(flag + 1).expect("--chart needs a path");
        std::fs::write(path, chart(&timings)).unwrap();
    }
}

fn measure(path: &Path, python: bool) -> Timing {
    let source = std::fs::read(path).unwrap();
    let program = parse(&source).unwrap();
    let interpret = || {
        output_of(|output| {
            interpreter::run(&program, &mut io::empty(), output).unwrap();
        })
    };
    let expected = interpret();

    let instructions: Vec<u8> = source
        .into_iter()
        .filter(|byte| b"+-<>.,[]".contains(byte))
        .collect();
    // None of the programs use the spreadsheet.
    let unused = Path::new("");
    let production_program = production::parse(&instructions).unwrap();

    let unoptimised = compile(&lower(&program)).unwrap();
    let mut optimised = None;
    let compiling = median(|| optimised = Some(compile(&optimise(lower(&program))).unwrap()));
    let optimised = optimised.unwrap();

    Timing {
        name: path.file_stem().unwrap().to_string_lossy().into_owned(),
        interpreter: median(|| assert!(interpret() == expected)),
        unoptimised: median(|| {
            let run = |output: &mut Vec<u8>| unoptimised.run(&mut io::empty(), output).unwrap();
            assert!(output_of(run) == expected);
        }),
        compiling,
        running: median(|| {
            let run = |output: &mut Vec<u8>| optimised.run(&mut io::empty(), output).unwrap();
            assert!(output_of(run) == expected);
        }),
        production: median(|| {
            let run = |output: &mut Vec<u8>| {
                production::run(&production_program, &mut io::empty(), output, unused).unwrap();
            };
            assert!(output_of(run) == expected);
        }),
        python: python.then(|| time_python(&instructions, &expected)),
    }
}

/// Python times itself, so that starting it and parsing do not count.
fn time_python(instructions: &[u8], expected: &[u8]) -> Duration {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("benchmark.bf");
    std::fs::write(&path, instructions).unwrap();
    let mut times: Vec<f64> = (0..RUNS)
        .map(|_| {
            let output = Command::new("python3")
                .args(["python/regret.py", "--time"])
                .arg(&path)
                .output()
                .expect("--python needs python3");
            assert!(output.stdout == expected);
            let seconds = String::from_utf8(output.stderr).unwrap();
            seconds.trim().parse().expect("python should print a time")
        })
        .collect();
    times.sort_by(f64::total_cmp);
    Duration::from_secs_f64(times[RUNS / 2])
}

fn output_of(run: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut output = Vec::new();
    run(&mut output);
    output
}

fn median(mut action: impl FnMut()) -> Duration {
    let mut times: Vec<_> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            action();
            start.elapsed()
        })
        .collect();
    times.sort();
    times[RUNS / 2]
}

/// Prints Markdown, so it can go straight into the README.
fn print_table(timings: &[Timing]) {
    println!("| Program | Normal | Production | Production is |");
    println!("|---|--:|--:|--:|");
    for timing in timings {
        let ratio = timing.production.as_secs_f64() / timing.normal().as_secs_f64();
        let verdict = if ratio >= 1.0 {
            format!("{} slower", times(ratio))
        } else {
            format!("{} **faster**", times(1.0 / ratio))
        };
        println!(
            "| {} | {} | {} | {verdict} |",
            timing.name,
            show(timing.normal()),
            show(timing.production),
        );
    }

    if timings.iter().any(|timing| timing.python.is_some()) {
        println!("\n| Program | Production | Python | Python is |");
        println!("|---|--:|--:|--:|");
        for timing in timings {
            let python = timing.python.unwrap();
            let ratio = python.as_secs_f64() / timing.production.as_secs_f64();
            println!(
                "| {} | {} | {} | {} slower |",
                timing.name,
                show(timing.production),
                show(python),
                times(ratio),
            );
        }
    }

    println!("\n| Program | Interpreter | Unoptimised | Optimised | Compile time |");
    println!("|---|--:|--:|--:|--:|");
    for timing in timings {
        println!(
            "| {} | {} | {} | {} | {} |",
            timing.name,
            show(timing.interpreter),
            show(timing.unoptimised),
            show(timing.running),
            show(timing.compiling),
        );
    }
}

fn times(ratio: f64) -> String {
    if ratio < 10.0 {
        format!("{ratio:.1}x")
    } else {
        format!("{ratio:.0}x")
    }
}

/// Three significant figures, in whichever unit suits.
fn show(time: Duration) -> String {
    let seconds = time.as_secs_f64();
    let (value, unit) = if seconds >= 1.0 {
        (seconds, "s")
    } else if seconds >= 1e-3 {
        (seconds * 1e3, "ms")
    } else {
        (seconds * 1e6, "µs")
    };
    let decimals = match value {
        100.0.. => 0,
        10.0.. => 1,
        _ => 2,
    };
    format!("{value:.decimals$} {unit}")
}

/// Draws a dot for each mode on a log scale, joined by a line. Dots rather than
/// bars, because a bar's length means nothing without a zero to start from.
fn chart(timings: &[Timing]) -> String {
    const WIDTH: f64 = 760.0;
    const LEFT: f64 = 110.0;
    const RIGHT: f64 = 700.0;
    const TOP: f64 = 112.0;
    const ROW: f64 = 56.0;
    const INK: &str = "#191919";
    const MUTED: &str = "#666666";
    const NORMAL: &str = "#257de0";
    const PRODUCTION: &str = "#f47230";
    const PYTHON: &str = "#00b894";

    let logs = || {
        timings
            .iter()
            .flat_map(|t| [Some(t.normal()), Some(t.production), t.python])
            .flatten()
            .map(|time| time.as_secs_f64().log10())
    };
    let first = logs().fold(f64::INFINITY, f64::min).floor() as i32;
    let last = logs().fold(f64::NEG_INFINITY, f64::max).ceil() as i32;
    let x_of_log =
        |log: f64| LEFT + (log - f64::from(first)) / f64::from(last - first) * (RIGHT - LEFT);
    let x = |time: Duration| x_of_log(time.as_secs_f64().log10());

    let bottom = TOP + ROW * timings.len() as f64;
    let height = bottom + 62.0;
    let mut svg = String::new();
    let mut add = |element: String| writeln!(svg, "{element}").unwrap();

    add(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {WIDTH} {height}" width="{WIDTH}" height="{height}" role="img" aria-labelledby="title" font-family="system-ui, -apple-system, 'Segoe UI', sans-serif" font-size="13">
<title id="title">Time to run each program in normal and production mode</title>
<rect width="100%" height="100%" fill="#ffffff"/>
<text x="24" y="34" font-size="18" font-weight="600" fill="{INK}">Time to run each program</text>
<text x="24" y="56" fill="{MUTED}">Log scale: each gridline is ten times slower. Normal mode includes compiling.</text>"##
    ));
    let mut legend = vec![
        (29.0, NORMAL, "Normal"),
        (109.0, PRODUCTION, "--production"),
    ];
    if timings.iter().any(|timing| timing.python.is_some()) {
        legend.push((222.0, PYTHON, "--production, written in Python"));
    }
    for (x, color, label) in legend {
        add(format!(
            r#"<circle cx="{x}" cy="80" r="5" fill="{color}"/><text x="{}" y="84.5" fill="{MUTED}">{label}</text>"#,
            x + 11.0
        ));
    }

    for power in first..=last {
        let x = x_of_log(f64::from(power));
        let label = match power {
            0.. => format!("{} s", 10_i64.pow(power as u32)),
            -3..0 => format!("{} ms", 10_i64.pow((power + 3) as u32)),
            _ => format!("{} µs", 10_f64.powi(power + 6)),
        };
        add(format!(
            r##"<line x1="{x:.1}" y1="{TOP}" x2="{x:.1}" y2="{bottom}" stroke="#e7e7e7"/><text x="{x:.1}" y="{}" text-anchor="middle" fill="{MUTED}">{label}</text>"##,
            bottom + 22.0
        ));
    }

    for (index, timing) in timings.iter().enumerate() {
        let y = TOP + ROW * (index as f64 + 0.5);
        // Each mode's time, color, and how far below the dot its label goes.
        // Python's is on the other side, because it can be close to normal's.
        let mut dots = vec![
            (timing.normal(), NORMAL, -12.0),
            (timing.production, PRODUCTION, -12.0),
        ];
        dots.extend(timing.python.map(|time| (time, PYTHON, 23.0)));
        let start = dots
            .iter()
            .map(|dot| x(dot.0))
            .fold(f64::INFINITY, f64::min);
        let end = dots.iter().map(|dot| x(dot.0)).fold(0.0, f64::max);
        add(format!(
            r##"<text x="24" y="{:.1}" fill="{INK}">{}</text><line x1="{start:.1}" y1="{y:.1}" x2="{end:.1}" y2="{y:.1}" stroke="#c2c2c2" stroke-width="2"/>"##,
            y + 4.5,
            timing.name
        ));
        for (time, color, label) in dots {
            add(format!(
                r##"<circle cx="{x:.1}" cy="{y:.1}" r="6" fill="{color}" stroke="#ffffff" stroke-width="2"/><text x="{x:.1}" y="{:.1}" text-anchor="middle" fill="{INK}">{}</text>"##,
                y + label,
                show(time),
                x = x(time),
            ));
        }
    }
    add("</svg>".to_string());
    svg
}
