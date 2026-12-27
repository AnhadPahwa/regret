#!/usr/bin/env python3
"""`regret --production`, written in Python to see which one is slower.

usage: regret.py [--time] <file.bf>

This follows src/production step by step so that the comparison is fair: it
walks a tree, takes a lock for every instruction, and has the same cells. It
only has Brainfuck's eight instructions. `$`, `;`, `^` and comments are
missing, because the benchmarks do not use them.

It reads in three parts: values (what cells do), the parser (text to tree), and
the interpreter (walking the tree).
"""

import math
import re
import sys
import threading
import time

TAPE_LEN = 30_000

# --- Values -----------------------------------------------------------------
#
# A cell holds a float, a str, or None for `undefined`. Python will not add 1 to
# a string, so JavaScript's rules have to be spelled out.

DECIMAL = re.compile(r"[+-]?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?", re.ASCII)
PREFIXED = re.compile(r"0([xX][0-9a-fA-F]+|[oO][0-7]+|[bB][01]+)")


def to_number(value):
    """JavaScript's `Number(value)`."""
    if isinstance(value, float):
        return value
    if value is None:
        return math.nan
    text = value.strip()
    if text == "":
        return 0.0
    if text in ("Infinity", "+Infinity", "-Infinity"):
        return float(text)
    if DECIMAL.fullmatch(text):
        return float(text)
    if PREFIXED.fullmatch(text):
        return float(int(text, 0))
    return math.nan


def increment(value):
    """`value + 1`, which joins if it is a string."""
    if isinstance(value, str):
        return value + "1"
    return to_number(value) + 1.0


def decrement(value):
    """`value - 1`, which is always arithmetic."""
    return to_number(value) - 1.0


def is_truthy(value):
    """Python agrees with JavaScript, except that it thinks NaN is true."""
    return bool(value) and value == value


def to_output(value):
    """What `.` prints: strings whole, and numbers as characters."""
    if value is None:
        return "undefined"
    if isinstance(value, str):
        return value
    if math.isnan(value):
        return "NaN"
    if math.isinf(value):
        return "Infinity" if value > 0 else "-Infinity"
    code = math.trunc(value) % 65536
    # Half of a surrogate pair is not a character on its own.
    return "\N{REPLACEMENT CHARACTER}" if 0xD800 <= code < 0xE000 else chr(code)


# --- Parser -----------------------------------------------------------------


class Node:
    """One instruction. `body` is a list of nodes for a loop, or else None."""

    __slots__ = ("kind", "body")

    def __init__(self, kind, body=None):
        self.kind = kind
        self.body = body


def parse(source):
    """Turns source text into a list of nodes."""
    current = []
    # The unfinished block around each open loop. `[` starts a new block, and
    # `]` wraps it in a node and goes back to the one around it.
    enclosing = []
    for character in source:
        if character == "[":
            enclosing.append(current)
            current = []
        elif character == "]":
            if not enclosing:
                raise SyntaxError("unmatched `]`")
            body = current
            current = enclosing.pop()
            current.append(Node("[", body))
        elif character in "><+-.,":
            current.append(Node(character))
        elif not character.isspace():
            raise SyntaxError(f"unexpected {character!r}")
    if enclosing:
        raise SyntaxError("unmatched `[`")
    return current


# --- Interpreter ------------------------------------------------------------

# Python already has a global interpreter lock. This is a second one.
GLOBAL_INTERPRETER_LOCK = threading.Lock()


class Interpreter:
    def __init__(self, stdin, stdout):
        self.tape = [0.0] * TAPE_LEN
        self.pointer = 0
        self.stdin = stdin
        self.stdout = stdout

    def run(self, block):
        """Runs a block, calling itself for loops. That is all "tree-walking"
        means: the shape of the Python calls follows the shape of the tree."""
        for node in block:
            with GLOBAL_INTERPRETER_LOCK:
                kind = node.kind
                if kind == ">":
                    self.pointer += 1
                    continue
                if kind == "<":
                    self.pointer -= 1
                    continue
                if kind == "+":
                    self.tape[self.pointer] = increment(self.tape[self.pointer])
                    continue
                if kind == "-":
                    self.tape[self.pointer] = decrement(self.tape[self.pointer])
                    continue
                if kind == ".":
                    text = to_output(self.tape[self.pointer])
                    self.stdout.write(text.encode())
                    continue
                if kind == ",":
                    self.tape[self.pointer] = self.read_line()
                    continue
            # Only loops get here. The lock is free again, because the body
            # needs it.
            while is_truthy(self.tape[self.pointer]):
                self.run(node.body)

    def read_line(self):
        """Reads a line, or `undefined` at the end of the input."""
        self.stdout.flush()
        line = self.stdin.readline()
        if not line:
            return None
        return line.removesuffix(b"\n").removesuffix(b"\r").decode(errors="replace")


def main():
    arguments = sys.argv[1:]
    show_time = arguments[:1] == ["--time"]
    if show_time:
        arguments = arguments[1:]
    if len(arguments) != 1:
        sys.exit("usage: regret.py [--time] <file.bf>")

    with open(arguments[0], encoding="utf-8") as file:
        program = parse(file.read())

    # Not sys.stdout, which PYTHONUNBUFFERED can make write one byte at a time.
    stdout = open(sys.stdout.fileno(), "wb", closefd=False)
    interpreter = Interpreter(sys.stdin.buffer, stdout)
    start = time.perf_counter()
    interpreter.run(program)
    stdout.flush()
    if show_time:
        # Leaves out starting Python and parsing, as the Rust benchmark does.
        print(time.perf_counter() - start, file=sys.stderr)


if __name__ == "__main__":
    main()
