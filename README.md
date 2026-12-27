# regret

An optimising Brainfuck compiler in Rust, plus a `--production` mode that runs a
worse language, slowly.

```sh
cargo run --release -- tests/programs/hello.bf
cargo run --release -- --production tests/production/hello.bf
```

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
prints a string whole, and a number as a character. `$` and `;` read from the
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
