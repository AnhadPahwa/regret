# Regret

An optimising Brainfuck compiler in Rust, plus a deliberately cursed `--production` mode that runs a worse language, slowly.

## Structure

One parser, two backends:

- **Normal mode (default):** plain Brainfuck -> IR -> optimiser -> native code via Cranelift.
- **`--production`:** the cursed dialect, run by a tree-walking interpreter.

The interpreter must also be able to run plain Brainfuck semantics, so it can act as a test oracle for the compiler.

## Milestones, in order

Do not start milestone 5 until milestone 4 is met.

1. Parser with useful errors for unmatched brackets (line and column).
2. Naive interpreter for plain Brainfuck. This is the oracle and the benchmark baseline.
3. IR and optimisations: collapse runs of `+ -` and `> <`, turn `[-]` into set-to-zero, then multiply/copy loops and scan loops.
4. Cranelift backend that matches the interpreter's output on every test program and beats it on benchmarks.
5. `--production` mode.
6. Benchmark chart comparing the two modes, and the README.

## Plain Brainfuck semantics

Proposed defaults; confirm with Anhad before changing:

- 8-bit wrapping cells, 30,000-cell tape.
- Reading at EOF leaves the cell unchanged.
- Using a cell off the tape is a reported error, in the interpreter and in compiled code. `+ - . ,` and loop tests use a cell; moving the pointer does not, so `<>` at cell 0 is fine.
- Optimisations must not add or remove off-tape errors. `[->+<]` on a zero cell never uses its neighbour, and `<+->` does use an off-tape cell.

## IR design

- The IR is a tree: a loop is a node that contains its body.
- Instructions that use a cell carry an offset from the pointer. It stays 0 until there is an offset pass; write that pass only if benchmarks justify it or Anhad wants to.

## `--production` semantics

- **Type safety of JS:** cells coerce. `+` on `"9"` gives `"91"`; `-` on `"9"` gives `8`.
- **Memory safety of C:** no bounds check on the tape pointer. Needs `unsafe`; keep it confined to one module.
- **Security of PHP:** two extra instructions, one that runs the tape as a shell command and one that concatenates it into a SQL query.
- **Speed of Python:** tree-walking, with a global lock despite having no threads.

These never affect normal mode. The shell instruction really executes, so the README needs a clear warning to run only trusted programs. Tests must never run destructive commands.

## Testing

- Differential tests: run the same plain programs through both backends and compare output.
- Each optimisation gets a test showing the IR before and after.
- Report only measured benchmark numbers, never estimates.

## Conventions

- Git commit messages: one line only, no body.
- Commit as Anhad only (`Anhad Singh Pahwa <177719955+AnhadPahwa@users.noreply.github.com>`), as both author and committer. No AI co-author or attribution lines.
- `cargo fmt` and `cargo clippy` clean before each commit.
- This is a learning project. Explain design decisions and let Anhad make the IR and codegen choices.
