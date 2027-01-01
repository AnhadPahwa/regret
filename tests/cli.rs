//! Runs the built `regret` binary on real files.

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn program(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/programs")
        .join(name)
}

fn regret(args: &[&Path], input: &[u8]) -> Output {
    regret_in(Path::new(env!("CARGO_TARGET_TMPDIR")), args, input)
}

/// Runs `regret` from `directory`, which is where any spreadsheet ends up.
fn regret_in(directory: &Path, args: &[&Path], input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_regret"))
        .current_dir(directory)
        // Or production tests would fail every Friday.
        .env("REGRET_DAY", "monday")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    match child.stdin.take().unwrap().write_all(input) {
        // The program may finish without reading its input.
        Err(error) if error.kind() == ErrorKind::BrokenPipe => {}
        result => result.unwrap(),
    }
    child.wait_with_output().unwrap()
}

/// Writes `source` to a temporary file and runs it. `name` must be unique.
fn regret_source(name: &str, source: &str) -> (PathBuf, Output) {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, source).unwrap();
    let output = regret(&[&path], b"");
    (path, output)
}

/// Checks both compiled and interpreted runs.
#[track_caller]
fn assert_prints(name: &str, input: &[u8], expected: &str) {
    let path = program(name);
    for args in [&[path.as_path()][..], &[Path::new("--interpret"), &path]] {
        let output = regret(args, input);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
        assert!(output.stderr.is_empty(), "{output:?}");
    }
}

#[test]
fn hello() {
    assert_prints("hello.bf", b"", "Hello World!\n");
}

#[test]
fn cat() {
    assert_prints("cat.bf", b"some input\n", "some input\n");
    assert_prints("cat.bf", b"", "");
}

#[test]
fn triangle() {
    assert_prints("triangle.bf", b"", "*\n**\n***\n****\n*****\n");
}

#[test]
fn ir_flag_prints_the_optimised_ir_without_running() {
    let output = regret(&[Path::new("--ir"), &program("cat.bf")], b"input");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "input\nloop\n  output\n  set 0\n  input\n"
    );
}

#[test]
fn unmatched_bracket_reports_file_line_and_column() {
    let (path, output) = regret_source("unmatched.bf", "+.\n  [-");
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty(), "nothing runs if parsing fails");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!(
            "{}:2:3: error: unmatched `[`: this loop is never closed\n",
            path.display()
        )
    );
}

#[test]
fn using_a_cell_off_the_tape_reports_position_and_keeps_earlier_output() {
    let (path, output) = regret_source("off_tape.bf", "+.\n<+");
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, [1]);
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!(
            "{}:2:2: error: used a cell off the left end of the tape\n",
            path.display()
        )
    );
}

#[test]
fn missing_file_is_an_error() {
    let output = regret(&[&program("does_not_exist.bf")], b"");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("does_not_exist.bf: error:"));
}

#[test]
fn wrong_arguments_print_usage() {
    let output = regret(&[], b"");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("usage:"));
}

/// An empty directory just for one test.
fn empty_directory(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("directories")
        .join(name);
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

/// Runs a program from `tests/production` and checks its output and status.
#[track_caller]
fn assert_production(name: &str, input: &[u8], expected: &str, status: i32) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/production")
        .join(name);
    let output = regret_in(
        &empty_directory(name),
        &[Path::new("--production"), &path],
        input,
    );
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(errors.starts_with("WARNING:"), "{errors}");
}

#[test]
fn production_programs() {
    assert_production("hello.bf", b"", "Hello, production!\n", 0);
    assert_production("coercion.bf", b"9\n", "91\nZ\n", 0);
    assert_production("injection.bf", b"Robert\n", "Robert", 0);
    assert_production("injection.bf", b"=B1\n", "hunter2", 0);
    assert_production("shop.bf", b"", "", 0);
    assert_production("steve.bf", b"", "urgent fix", 0);
    assert_production("shell.bf", b"", "a real shell said this", 0);
    assert_production("underflow.bf", b"", "", 3);
    assert_production("autoscaling.bf", b"", "It was one user.", 0);
}

#[test]
fn scaling_prints_an_invoice_each_time() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/production/autoscaling.bf");
    let output = regret(&[Path::new("--production"), &path], b"");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(errors.matches("INVOICE #").count(), 3, "{errors}");
    assert!(errors.contains("now costs $2,400/month"), "{errors}");
}

#[test]
fn plain_programs_without_comments_run_in_production() {
    let hello = "++++++++[>++++[>++>+++>+++>+<<<<-]>+>+>->>+[<]<-]
        >>.>---.+++++++..+++.>>.<-.<.+++.------.--------.>>+.>++.";
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("plain_hello.bf");
    std::fs::write(&path, hello).unwrap();
    let output = regret(&[Path::new("--production"), &path], b"");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "Hello World!\n");
}

#[test]
fn production_instructions_are_only_comments_in_normal_mode() {
    let (_, output) = regret_source("shell_in_plain.bf", "+$;^.");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, [1]);
    assert!(output.stderr.is_empty(), "no warning in normal mode");
}

#[test]
fn the_spreadsheet_is_kept_between_runs() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/production/visits.bf");
    let directory = empty_directory("visits");
    for expected in ["1", "2", "3"] {
        let output = regret_in(&directory, &[Path::new("--production"), &path], b"");
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    }
    assert!(directory.join("database_FINAL_v2.csv").exists());
}

#[test]
fn somebody_elses_spreadsheet_is_left_alone() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/production/visits.bf");
    let directory = empty_directory("somebody_else");
    let file = directory.join("database_FINAL_v2.csv");
    std::fs::write(&file, "real,data\n").unwrap();
    let output = regret_in(&directory, &[Path::new("--production"), &path], b"");
    assert_eq!(output.status.code(), Some(1));
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(
        errors.contains("visits.bf:6:1: error: will not use"),
        "{errors}"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "real,data\n");
}

/// The file size limit stands in for a full disk.
#[cfg(unix)]
#[test]
fn a_failed_save_leaves_the_old_spreadsheet_alone() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/production/visits.bf");
    let directory = empty_directory("failed_save");
    let file = directory.join("database_FINAL_v2.csv");
    let big = "x".repeat(10_000);
    let before = format!(",,{big}\n\nMade by Regret. Do not delete this row.\n");
    std::fs::write(&file, &before).unwrap();
    let run = |limit: &str| {
        Command::new("sh")
            .current_dir(&directory)
            .env("REGRET_DAY", "monday")
            // Without the trap, going over the limit kills the process.
            .args(["-c", &format!("trap '' XFSZ; {limit} exec \"$0\" \"$@\"")])
            .args([env!("CARGO_BIN_EXE_regret"), "--production"])
            .arg(&path)
            .output()
            .unwrap()
    };

    let failed = run("ulimit -f 1;");
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    let errors = String::from_utf8_lossy(&failed.stderr);
    assert!(errors.contains("could not save"), "{errors}");
    assert!(std::fs::read_to_string(&file).unwrap() == before, "changed");
    assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);

    assert!(run("").status.success(), "it works without the limit");
    assert!(std::fs::read_to_string(&file).unwrap() != before);
}

#[test]
fn production_does_not_run_on_fridays() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/production");
    let deploy = |name: &str| {
        Command::new(env!("CARGO_BIN_EXE_regret"))
            .current_dir(empty_directory(&format!("friday_{name}")))
            .env("REGRET_DAY", "Friday")
            .arg("--production")
            .arg(directory.join(name))
            .output()
            .unwrap()
    };
    let refused = deploy("hello.bf");
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty(), "nothing runs");
    let errors = String::from_utf8_lossy(&refused.stderr);
    assert!(errors.contains("on a Friday, unless STEVE"), "{errors}");
    assert!(deploy("shop.bf").status.success(), "Steve signed this one");
}
