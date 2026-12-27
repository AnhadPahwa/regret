//! The syntax tree: exactly what the source says, with nothing optimised.
//!
//! There is one node per instruction and each keeps its source position, so
//! runtime errors can point at the instruction that caused them.
//!
//! Both dialects share this tree. `X` is the type of a dialect's extra
//! instructions. Plain Brainfuck uses `Infallible`, a type with no values, so
//! the compiler guarantees that `--production` instructions never reach normal
//! mode.

use std::convert::Infallible;
use std::fmt;

/// A 1-based line and column in the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.column)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Node<X = Infallible> {
    pub kind: NodeKind<X>,
    /// For a loop, the position of its `[`.
    pub position: Position,
}

#[derive(Debug, PartialEq, Eq)]
pub enum NodeKind<X = Infallible> {
    /// `>`
    Right,
    /// `<`
    Left,
    /// `+`
    Increment,
    /// `-`
    Decrement,
    /// `.`
    Output,
    /// `,`
    Input,
    /// `[...]`
    Loop(Block<X>),
    /// An instruction that only this dialect has.
    Extra(X),
}

/// A sequence of instructions: a whole program or a loop body.
#[derive(Debug, PartialEq, Eq)]
pub struct Block<X = Infallible>(pub Vec<Node<X>>);

// Not derived, because that would needlessly require `X: Default`.
impl<X> Default for Block<X> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

/// The compiler-generated drop recurses once per nesting level, which would
/// overflow the stack on very deeply nested programs. This flattens the tree
/// into a work list instead.
impl<X> Drop for Block<X> {
    fn drop(&mut self) {
        let mut pending = std::mem::take(&mut self.0);
        while let Some(node) = pending.pop() {
            if let NodeKind::Loop(mut body) = node.kind {
                pending.append(&mut body.0);
            }
        }
    }
}
