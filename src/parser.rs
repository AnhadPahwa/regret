//! Turns source into a syntax tree. Both dialects use this parser; they differ
//! only in what they do with text that is not one of the eight instructions.

use std::fmt;

use crate::ast::{Block, Node, NodeKind, Position};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// A `[` with no matching `]`.
    UnmatchedOpen(Position),
    /// A `]` with no matching `[`.
    UnmatchedClose(Position),
    /// Something only `--production` objects to, and why.
    Production(Position, String),
}

impl ParseError {
    pub fn position(&self) -> Position {
        match self {
            Self::UnmatchedOpen(position)
            | Self::UnmatchedClose(position)
            | Self::Production(position, _) => *position,
        }
    }
}

/// The message leaves out the position, so callers can put it where they like.
impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnmatchedOpen(_) => write!(f, "unmatched `[`: this loop is never closed"),
            Self::UnmatchedClose(_) => write!(f, "unmatched `]`: there is no open loop to close"),
            Self::Production(_, problem) => write!(f, "{problem}"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Parses plain Brainfuck, ignoring every byte that is not an instruction.
///
/// Takes bytes rather than `&str` because comments may be in any encoding.
/// Columns count UTF-8 characters, not bytes. If several loops are left open,
/// the error points at the innermost one.
pub fn parse(source: &[u8]) -> Result<Block, ParseError> {
    parse_with(source, |_, _| Ok(Other::Skip(1)))
}

/// What a dialect makes of text that is not one of the eight instructions.
/// Each variant holds how many bytes it covers, which must not be 0.
pub(crate) enum Other<X> {
    Skip(usize),
    Instruction(X, usize),
}

/// Parses a program, calling `other` with the rest of the source whenever it
/// does not start with one of the eight instructions.
///
/// Open loops live on an explicit stack rather than the call stack, so nesting
/// depth is limited only by memory.
pub(crate) fn parse_with<X>(
    source: &[u8],
    mut other: impl FnMut(&[u8], Position) -> Result<Other<X>, ParseError>,
) -> Result<Block<X>, ParseError> {
    let mut current = Block::default();
    // For each open loop: where its `[` is, and the block that contains it.
    let mut open_loops: Vec<(Position, Block<X>)> = Vec::new();
    let mut rest = source;
    let mut position = Position { line: 1, column: 1 };

    while let Some(&byte) = rest.first() {
        let mut length = 1;
        let kind = match byte {
            b'>' => Some(NodeKind::Right),
            b'<' => Some(NodeKind::Left),
            b'+' => Some(NodeKind::Increment),
            b'-' => Some(NodeKind::Decrement),
            b'.' => Some(NodeKind::Output),
            b',' => Some(NodeKind::Input),
            b'[' => {
                open_loops.push((position, std::mem::take(&mut current)));
                None
            }
            b']' => {
                let (start, parent) = open_loops
                    .pop()
                    .ok_or(ParseError::UnmatchedClose(position))?;
                let body = std::mem::replace(&mut current, parent);
                current.0.push(Node {
                    kind: NodeKind::Loop(body),
                    position: start,
                });
                None
            }
            _ => match other(rest, position)? {
                Other::Skip(skipped) => {
                    length = skipped;
                    None
                }
                Other::Instruction(extra, used) => {
                    length = used;
                    Some(NodeKind::Extra(extra))
                }
            },
        };
        if let Some(kind) = kind {
            current.0.push(Node { kind, position });
        }

        let (consumed, remaining) = rest.split_at(length);
        advance(&mut position, consumed);
        rest = remaining;
    }

    match open_loops.pop() {
        Some((position, _)) => Err(ParseError::UnmatchedOpen(position)),
        None => Ok(current),
    }
}

/// Moves `position` past some source text.
fn advance(position: &mut Position, text: &[u8]) {
    for &byte in text {
        if byte == b'\n' {
            position.line += 1;
            position.column = 1;
        } else if byte & 0b1100_0000 != 0b1000_0000 {
            // Other bytes continue a UTF-8 character that was already counted.
            position.column += 1;
        }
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
                NodeKind::Extra(extra) => match *extra {},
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
