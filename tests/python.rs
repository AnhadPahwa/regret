//! Checks that python/regret.py does the same as `--production`, so that timing
//! one against the other means something. Skipped if there is no `python3`.

use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use regret::production;

fn run_python(name: &str, source: &str, input: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.bf"));
    std::fs::write(&path, source).unwrap();
    let mut child = Command::new("python3")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/python/regret.py"))
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    match child.stdin.take().unwrap().write_all(input.as_bytes()) {
        // The program may finish without reading its input.
        Err(error) if error.kind() == ErrorKind::BrokenPipe => {}
        result => result.unwrap(),
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{name}");
    output.stdout
}

#[test]
fn python_version_matches_production() {
    if Command::new("python3").arg("--version").output().is_err() {
        eprintln!("skipped: python3 is not installed");
        return;
    }

    let hello = include_str!("programs/hello.bf");
    let hello: String = hello.chars().filter(|c| "+-<>.,[]".contains(*c)).collect();
    let lambda = "+".repeat(955) + ".";
    let surrogate = "+".repeat(0xD800) + ".";
    let conversions = "9\n nine \n0x1F\n-1.5e2\n1_0\ninf\nInfinity\n\u{e9}\r\n1px\n.5\n5.\n";
    for (name, source, input) in [
        ("hello", hello.as_str(), ""),
        ("nested", "++[>+++[>++++[>+<-]<-]<-]>>>.", ""),
        ("join", ",+.-.", "9"),
        ("cat", ",[.,]", "one\r\ntwo\n"),
        ("zero_is_true", ",[.>]", "0"),
        ("undefined", ",.+.[.]", ""),
        ("lambda", &lambda, ""),
        ("surrogate", &surrogate, ""),
        ("negative", "-.", ""),
        // Prints each line, then 65 more than the number it converts to.
        (
            "conversions",
            &format!(",[.-{}.,]", "+".repeat(66)),
            conversions,
        ),
    ] {
        let program = production::parse(source.as_bytes()).unwrap();
        let mut expected = Vec::new();
        // None of the programs use the spreadsheet.
        let unused = Path::new("");
        production::run(&program, &mut input.as_bytes(), &mut expected, unused).unwrap();
        let actual = run_python(name, source, input);
        assert_eq!(
            String::from_utf8_lossy(&actual),
            String::from_utf8_lossy(&expected),
            "{name}"
        );
    }
}
