# regret

An optimising Brainfuck compiler in Rust, plus a `--production` mode that runs a
worse language, slowly.

![Dot plot of the time to run five programs. Production mode is faster than normal mode for hello, and 14 to 2,404 times slower for the other four. The same interpreter in Python is slower still.](docs/speed.svg)

Production mode is 11 times faster at hello world, so that is the only benchmark
that matters.

Designed by me, and built with Claude.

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
| **Security of PHP** | `$` runs the text at the pointer as a shell command, with nothing escaped. |
| **Database of Excel** | `;` sends the text at the pointer to a spreadsheet. |
| **Bills of the cloud** | `^` adds another 30,000 cells to the right end of the tape and prints an invoice. |
| **Speed of Python** | A tree-walking interpreter with a global lock, no threads, and a recursion limit. Still [not as slow as Python](#is-it-really-as-slow-as-python). |

`,` reads a whole line as a string, or `undefined` at the end of the input. `.`
prints a string whole, and a number as a character. Numbers do not wrap at 256,
so plain programs that count down past zero never finish. `$` and `;` read from the
pointer up to the first falsy cell, then replace the current cell with their
result.

Forget the `^` and leaving the tape still corrupts memory. The text printed after
every `.` lives just past the end of the original tape, and scaling up does not
move it, so it becomes a landmine at cell 30,000.

```text
$ regret --production tests/production/autoscaling.bf
INVOICE #1: 30,000 cells @ $0.02/month. Your tape now costs $1,200/month.
INVOICE #2: 30,000 cells @ $0.02/month. Your tape now costs $1,800/month.
INVOICE #3: 30,000 cells @ $0.02/month. Your tape now costs $2,400/month.
It was one user.
```

Normal mode is not Turing complete, because its tape ends. Production mode is, as
long as you can afford it.

### The database

It is a spreadsheet, saved as `database_FINAL_v2.csv` in the folder you run Regret
from. `;` sends it the text at the pointer, and the answer replaces the current
cell.

| Text | |
|---|---|
| `B2: 42` | Store something |
| `B2` | Read a cell |
| `=(A1+B2)*2` or `=SUM(A1:A9)` | Work out a formula |

- **It has injection.** Anything that starts with `=` is a formula, even if a user
  typed it as their name. Try answering `=B1` to `tests/production/injection.bf`.
- **It autocorrects.** `MARCH1` becomes `1-Mar`, `1/2` becomes `1-Feb`, and `007`
  becomes `7`.
- **It gets locked.** If STEVE signed the last comment that ran, he still has it
  open, and nobody else can change it. His name is one cell to the left of the
  tape, if you need it to not be.
- **It opens in Excel,** with working formulas. If people you do not trust can
  type into your program, do not open it there: Excel's formulas can do more than
  these can.

Regret refuses to touch a file of that name that it did not make. The same goes for
the web page below.

It reads the file again just before each save, so programs running at the same time
keep each other's cells. Two saves at almost the same moment can still clash, and
then one of them is lost. If the file disappears while a program is using it, the
next save is an error.

Each save replaces the file with a new one, so a failed save leaves the old one
alone. The folder must be writable, and access lists and hard links are not kept.

### The frontend

It is also the spreadsheet. These formulas put something on a web page, in the same
place on the page as the cell is in the spreadsheet:

| Formula | |
|---|---|
| `B2: =HEADING(A1)` | A heading, here with whatever is in A1 |
| `B3: =TEXT(Everything here is a mistake.)` | Some text |
| `B5: =INPUT(Your name)` | A box to type in |
| `B7: =BUTTON(Buy now)` | A button |

To move a button, move it to another cell. The page is saved as
`index_FINAL_v2.html`, and is updated whenever the spreadsheet changes.

![The page made by the shop sample: a heading, some text, two inputs and two buttons.](docs/shop.png)

There is no server, so pressing a button writes an email with everything that was
typed into the page. The email is a valid Regret comment.

### Deployment

`--production` does not run on Fridays (in UTC), unless STEVE signs the last email
in the program. That also means he has the spreadsheet open. In an emergency, it is
always `REGRET_DAY=monday` somewhere.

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
| hello | 581 µs | 51.2 µs | 11x **faster** |
| printing | 2.42 ms | 34.3 ms | 14x slower |
| scanning | 13.8 ms | 511 ms | 37x slower |
| copying | 627 µs | 1.51 s | 2404x slower |
| counting | 34.3 ms | 2.11 s | 62x slower |

Hello world finishes before normal mode would have finished compiling it. Here is
where the time goes in normal mode, next to the reference interpreter:

| Program | Interpreter | Unoptimised | Optimised | Compile time |
|---|--:|--:|--:|--:|
| hello | 1.92 µs | 0.44 µs | 0.35 µs | 581 µs |
| printing | 3.41 ms | 2.03 ms | 1.95 ms | 465 µs |
| scanning | 126 ms | 13.3 ms | 13.3 ms | 492 µs |
| copying | 189 ms | 39.5 ms | 213 µs | 414 µs |
| counting | 308 ms | 68.6 ms | 33.9 ms | 362 µs |

Apart from hello, these programs were written to stress one feature each, so they
do not predict how real programs behave. `copying` is the best case for the
multiply optimisation, and `scan` currently gains nothing. Production mode gets
the programs without comments, because its comments are slow on purpose.

### Is it really as slow as Python?

No. [`python/regret.py`](python/regret.py) is the same interpreter written in
Python, without `$`, `;`, `^` and comments, which the benchmarks do not use. Its times
leave out starting Python.

| Program | Production | Python | Python is |
|---|--:|--:|--:|
| hello | 51.2 µs | 240 µs | 4.7x slower |
| printing | 34.3 ms | 462 ms | 13x slower |
| scanning | 511 ms | 6.33 s | 12x slower |
| copying | 1.51 s | 16.9 s | 11x slower |
| counting | 2.11 s | 27.7 s | 13x slower |

It still finishes hello world before the optimising compiler does.

### Measuring it yourself

This redraws the chart and prints the tables. Leave out `--python` to finish in
seconds instead of minutes.

```sh
cargo bench -- --python --chart docs/speed.svg
```

## Licence

[MIT](LICENSE).
