# regret

An optimising Brainfuck compiler in Rust, plus a `--production` mode that runs a
worse language, slowly.

![Dot plot of the time to run five programs. Production mode is faster for hello, and 14 to 2,361 times slower for the other four.](docs/speed.svg)

Production mode is 12 times faster at hello world, so that is the only benchmark
that matters.

## Usage

You need a recent stable [Rust](https://rustup.rs). The first build takes a minute
or two, because it includes a code generator.

```sh
cargo build --release
target/release/regret tests/programs/hello.bf
target/release/regret --production tests/production/hello.bf
```

| Option | |
|---|---|
| *(none)* | Optimise, compile to native code in memory, and run |
| `--ir` | Print the optimised program instead of running it |
| `--interpret` | Run with the slow reference interpreter |
| `--production` | Run the other language. Read the warning below first |

## Normal mode

Plain Brainfuck, with the choices that the language leaves open settled like this:

- There are 30,000 cells of 8 bits, which wrap.
- Reading at the end of the input leaves the cell unchanged. The common `,[.,]`
  therefore never stops; write `,[.[-],]` instead.
- Using a cell off either end of the tape is an error that names the line and
  column. Moving off the tape and back without using a cell is fine.

### How it works

Source is parsed into a tree, translated into a simple intermediate
representation (IR), optimised, and compiled with
[Cranelift](https://cranelift.dev).

| Source | Optimised IR |
|---|---|
| `+++` | `add 3` |
| `[-]++` | `set 2` |
| `[>]` | `scan 1` |
| `[->+++>+<<]` | `multiply [1]*3 [2]*1`, `set 0` |

Optimising must not change what a program does, and that includes how it fails.
`<+->` looks like it does nothing, but it uses a cell off the tape, so the bounds
check stays.

To test this, thousands of random programs run through the optimiser and the
compiler, and must match a deliberately simple interpreter exactly: the same
output, the same input read, and the same error in the same place.

## `--production`

> [!WARNING]
> **Only run `--production` programs you trust.** The `$` instruction really does
> run shell commands, as you, with no sandbox and no confirmation. Pointers are
> not checked either, so a program can also corrupt the interpreter's memory.
>
> Normal mode has neither problem.

| | |
|---|---|
| **Type safety of JS** | Cells hold numbers, strings or `undefined`. `+` on `"9"` gives `"91"`; `-` on `"9"` gives `8`. `"0"` is true. |
| **Memory safety of C** | Nothing stops you leaving the tape. The exit status is two cells to its left. |
| **Security of PHP** | `$` runs the text at the pointer as a shell command. `;` pastes it into a SQL query, unescaped. There is no database, so it only prints the query. |
| **Speed of Python** | A tree-walking interpreter with a global lock, no threads, and a recursion limit. |

`,` reads a whole line as a string, or `undefined` at the end of the input. `.`
prints a string whole, and a number as a character. Numbers do not wrap at 256,
so plain programs that count down past zero never finish. `$` and `;` read from the
pointer up to the first falsy cell, then replace the current cell with their
result.

### Comments

Comments are emails. Any other stray text is an error.

```text
PER MY LAST EMAIL this loop prints stars KIND REGARDS, ANHAD (4 WORDS)
RE: PER MY LAST EMAIL no it does not KIND REGARDS, STEVE (4 WORDS)
RE: RE: PER MY LAST EMAIL it does now KIND REGARDS, ANHAD (3 WORDS)
```

- **They are all one thread.** Each comment needs exactly one more `RE:` than the
  one before. To add a comment at the top, edit every other comment.
- **They count their own words.** If the count is wrong, the program does not
  run. `(1 WORDS)` is also wrong.
- **They need approval.** Nobody can sign two in a row.
- **They do something.** Running a comment replaces the current cell with its
  text, so commenting your code breaks it. This is also the only way to write a
  string.
- **They take time to read:** one millisecond per word, every time round the
  loop.

## Benchmarks

Medians of five runs on a cloud machine with a 2.3 GHz Intel Xeon. Normal mode
includes the time to compile.

| Program | Normal | Production | Production is |
|---|--:|--:|--:|
| hello | 592 µs | 51.2 µs | 12x **faster** |
| printing | 2.42 ms | 34.0 ms | 14x slower |
| scanning | 13.8 ms | 481 ms | 35x slower |
| copying | 632 µs | 1.49 s | 2361x slower |
| counting | 34.1 ms | 2.05 s | 60x slower |

Hello world finishes before normal mode would have finished compiling it. Here is
where the time goes in normal mode, next to the reference interpreter:

| Program | Interpreter | Unoptimised | Optimised | Compile time |
|---|--:|--:|--:|--:|
| hello | 2.00 µs | 0.41 µs | 0.30 µs | 592 µs |
| printing | 3.12 ms | 1.92 ms | 1.97 ms | 451 µs |
| scanning | 126 ms | 13.2 ms | 13.4 ms | 469 µs |
| copying | 206 ms | 39.1 ms | 213 µs | 419 µs |
| counting | 339 ms | 67.8 ms | 33.8 ms | 376 µs |

Apart from hello, these programs were written to stress one feature each, so they
do not predict how real programs behave. `copying` is the best case for the
multiply optimisation, and `scan` currently gains nothing. Production mode gets
the programs without comments, because its comments are slow on purpose.

To measure your own machine and redraw the chart:

```sh
cargo bench -- --chart docs/speed.svg
```
