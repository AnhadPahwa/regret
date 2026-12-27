//! Turns Brainfuck source into a syntax tree.

use std::fmt;

use crate::ast::{Block, Node, NodeKind, Position};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    /// A `[` with no matching `]`.
    UnmatchedOpen(Position),
    /// A `]` with no matching `[`.
    UnmatchedClose(Position),
}

impl ParseError {
    pub fn position(&self) -> Position {
        match self {
            Self::UnmatchedOpen(position) | Self::UnmatchedClose(position) => *position,
        }
    }
}

/// The message leaves out the position, so callers can put it where they like.
impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnmatchedOpen(_) => write!(f, "unmatched `[`: this loop is never closed"),
            Self::UnmatchedClose(_) => write!(f, "unmatched `]`: there is no open loop to close"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Parses a program, ignoring every byte that is not an instruction.
///
/// Takes bytes rather than `&str` because comments may be in any encoding.
/// Columns count UTF-8 characters, not bytes. If several loops are left open,
/// the error points at the innermost one.
///
/// Open loops live on an explicit stack rather than the call stack, so nesting
/// depth is limited only by memory.
pub fn parse(source: &[u8]) -> Result<Block, ParseError> {
    let mut current = Block::default();
    // For each open loop: where its `[` is, and the block that contains it.
    let mut open_loops: Vec<(Position, Block)> = Vec::new();
    let mut line = 1;
    let mut column = 0;

    for &byte in source {
        if byte == b'\n' {
            line += 1;
            column = 0;
            continue;
        }
        // UTF-8 continuation bytes belong to the character already counted.
        if byte & 0b1100_0000 != 0b1000_0000 {
            column += 1;
        }

        let position = Position { line, column };
        let kind = match byte {
            b'>' => NodeKind::Right,
            b'<' => NodeKind::Left,
            b'+' => NodeKind::Increment,
            b'-' => NodeKind::Decrement,
            b'.' => NodeKind::Output,
            b',' => NodeKind::Input,
            b'[' => {
                open_loops.push((position, std::mem::take(&mut current)));
                continue;
            }
            b']' => {
                let (position, parent) = open_loops
                    .pop()
                    .ok_or(ParseError::UnmatchedClose(position))?;
                let body = std::mem::replace(&mut current, parent);
                current.0.push(Node {
                    kind: NodeKind::Loop(body),
                    position,
                });
                continue;
            }
            _ => continue,
        };
        current.0.push(Node { kind, position });
    }

    match open_loops.pop() {
        Some((position, _)) => Err(ParseError::UnmatchedOpen(position)),
        None => Ok(current),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes a tree back out as source, to check structure concisely.
    fn unparse(block: &Block) -> String {
        block
            .0
            .iter()
            .map(|node| match &node.kind {
                NodeKind::Right => ">".to_string(),
                NodeKind::Left => "<".to_string(),
                NodeKind::Increment => "+".to_string(),
                NodeKind::Decrement => "-".to_string(),
                NodeKind::Output => ".".to_string(),
                NodeKind::Input => ",".to_string(),
                NodeKind::Loop(body) => format!("[{}]", unparse(body)),
            })
            .collect()
    }

    fn at(line: usize, column: usize) -> Position {
        Position { line, column }
    }

    #[test]
    fn empty_source_is_an_empty_program() {
        assert_eq!(parse(b""), Ok(Block::default()));
    }

    #[test]
    fn parses_every_instruction_and_ignores_comments() {
        let program = parse(b"right > left < add + sub -\nout . in , loop [ - ]").unwrap();
        assert_eq!(unparse(&program), "><+-.,[-]");
    }

    #[test]
    fn nested_loops_form_a_tree() {
        let program = parse(b"+[>[-]<[[]]]").unwrap();
        assert_eq!(unparse(&program), "+[>[-]<[[]]]");

        assert_eq!(program.0.len(), 2);
        let NodeKind::Loop(outer) = &program.0[1].kind else {
            panic!("expected a loop, got {:?}", program.0[1]);
        };
        assert_eq!(outer.0.len(), 4);
        assert!(matches!(outer.0[1].kind, NodeKind::Loop(_)));
        assert!(matches!(outer.0[3].kind, NodeKind::Loop(_)));
    }

    #[test]
    fn nodes_keep_their_source_positions() {
        let program = parse(b"+\n  [\n-]").unwrap();
        assert_eq!(program.0[0].position, at(1, 1));
        assert_eq!(program.0[1].position, at(2, 3));
        let NodeKind::Loop(body) = &program.0[1].kind else {
            panic!("expected a loop");
        };
        assert_eq!(body.0[0].position, at(3, 1));
    }

    #[test]
    fn reports_unmatched_close() {
        assert_eq!(parse(b"]"), Err(ParseError::UnmatchedClose(at(1, 1))));
        assert_eq!(
            parse(b"+[-]\n +]"),
            Err(ParseError::UnmatchedClose(at(2, 3)))
        );
    }

    #[test]
    fn reports_unmatched_open() {
        assert_eq!(parse(b"["), Err(ParseError::UnmatchedOpen(at(1, 1))));
        assert_eq!(
            parse(b"+\r\n  [ [-]\n"),
            Err(ParseError::UnmatchedOpen(at(2, 3)))
        );
    }

    #[test]
    fn reports_the_innermost_of_several_open_loops() {
        assert_eq!(parse(b"[\n["), Err(ParseError::UnmatchedOpen(at(2, 1))));
    }

    #[test]
    fn a_close_before_an_open_is_unmatched() {
        assert_eq!(parse(b"]["), Err(ParseError::UnmatchedClose(at(1, 1))));
    }

    #[test]
    fn columns_count_characters_not_bytes() {
        assert_eq!(
            parse("é→🦀]".as_bytes()),
            Err(ParseError::UnmatchedClose(at(1, 4)))
        );
    }

    #[test]
    fn accepts_comments_that_are_not_utf8() {
        assert_eq!(unparse(&parse(b"\xff+\xfe").unwrap()), "+");
    }

    #[test]
    fn very_deep_nesting_does_not_overflow_the_stack() {
        let depth = 200_000;
        let balanced = "[".repeat(depth) + &"]".repeat(depth);
        assert!(parse(balanced.as_bytes()).is_ok());
        // The failure path drops an equally deep tree.
        assert!(parse((balanced + "]").as_bytes()).is_err());
    }
}
