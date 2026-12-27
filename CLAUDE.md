# Regret

I'm building an optimising Brainfuck compiler in Rust, plus a deliberately cursed `--production` mode that runs a worse language, slowly.

## Structure

I want one parser and two backends:

- **Normal mode (default):** plain Brainfuck -> IR -> optimiser -> native code via Cranelift.
- **`--production`:** my cursed dialect, run by a tree-walking interpreter.

The interpreter must also be able to run plain Brainfuck semantics, so I can use it as a test oracle for the compiler.

## Milestones, in order

Don't start milestone 5 until milestone 4 is met.

1. Parser with useful errors for unmatched brackets (line and column).
2. Naive interpreter for plain Brainfuck. This is my oracle and benchmark baseline.
3. IR and optimisations: collapse runs of `+ -` and `> <`, turn `[-]` into set-to-zero, then multiply/copy loops and scan loops.
4. Cranelift backend that matches the interpreter's output on every test program and beats it on benchmarks.
5. `--production` mode.
6. Benchmark chart comparing the two modes, and the README.

## Plain Brainfuck semantics

These are my defaults. Check with me before changing them:

- 8-bit wrapping cells, 30,000-cell tape.
- Reading at EOF leaves the cell unchanged.
- Using a cell off the tape is a reported error, in the interpreter and in compiled code. `+ - . ,` and loop tests use a cell; moving the pointer does not, so `<>` at cell 0 is fine.
- Optimisations must not add or remove off-tape errors. `[->+<]` on a zero cell never uses its neighbour, and `<+->` does use an off-tape cell.

## IR design

- My IR is a tree: a loop is a node that contains its body.
- Instructions that use a cell carry an offset from the pointer. It stays 0 until there is an offset pass; only write that pass if benchmarks justify it or I ask for it.

## Code generation

- Compile in memory (JIT) and run straight away. No executables for now.
- Check bounds explicitly before using a cell, unless it's already known to be on the tape. A failed check reports the instruction's position.
- Input and output call a Rust function for each byte, and output is buffered.

## `--production` semantics

- **Type safety of JS:** cells coerce. `+` on `"9"` gives `"91"`; `-` on `"9"` gives `8`.
- **Memory safety of C:** no bounds check on the tape pointer. This needs `unsafe`; keep it confined to one module.
- **Security of PHP:** `$` runs the tape as a shell command.
- **Speed of Python:** tree-walking, with a global lock despite having no threads.
- **Coercion follows JS everywhere:** `"0"` is true, numbers don't wrap, and `,` reads a whole line, or `undefined` at EOF. `.` prints strings whole and numbers as characters.
- **The tape sits inside a larger block** that also holds the exit status, spreadsheet lock holder and output suffix, so small overruns corrupt those in a repeatable way. Going further is undefined behaviour, so don't test it.
- **`;` is the database, which is a spreadsheet.** Commands are `B2: 42`, `B2` and `=A1+B2`. Formulas only have `+ - * /`, brackets, cells and `SUM`. It autocorrects like Excel, user input starting with `=` runs as a formula, and it's locked when STEVE signed the last comment to run.
- **The spreadsheet is saved to `database_FINAL_v2.csv`** in the current folder, with formulas intact so Excel can open it. Never overwrite a file of that name that Regret didn't make.
- **The frontend is the spreadsheet too.** `=HEADING(...)`, `=TEXT(...)`, `=INPUT(...)` and `=BUTTON(...)` draw on `index_FINAL_v2.html`, placed by cell. No server: buttons write an email that's a valid comment. Always escape labels, because the page runs in a browser.
- **No deploying on Fridays** (UTC), unless STEVE signs the last email in the source. `REGRET_DAY` fakes the day; tests must set it.
- **Every run prints a warning first,** because of `$`.
- **`^` is autoscaling.** It adds 30,000 cells to the right end and prints an invoice to stderr. The tape never grows by itself, and the output suffix stays at cell 30,000. This is what makes production Turing complete.
- **Comments are an email thread.** The nth needs n-1 `RE:` prefixes, a correct word count and a different signer from the last one. Running one overwrites the current cell. Other stray text is an error.

These never affect normal mode. The shell instruction really executes, so I need a clear warning in the README to run only trusted programs. Tests must never run destructive commands.

## Testing

- Differential tests: run the same plain programs through both backends and compare output.
- Each optimisation gets a test showing the IR before and after.
- Only report benchmark numbers you've measured, never estimates.

## Conventions

- Git commit messages: one line only, no body.
- Commit only as me (`Anhad Singh Pahwa <177719955+AnhadPahwa@users.noreply.github.com>`), as both author and committer. Don't add AI co-author or attribution lines.
- `cargo fmt` and `cargo clippy` clean before each commit.
- This is a learning project for me. Explain design decisions and let me make the IR and codegen choices.
