//! The intermediate representation that the optimiser rewrites and the code
//! generator will consume.
//!
//! It is a tree, like the syntax tree, but its instructions can say things the
//! source cannot, such as "add 5" or "set to zero".
//!
//! An instruction "uses" a cell when it reads or writes it, and using a cell
//! off the tape is an error at that instruction's position. When several source
//! instructions become one, it keeps the position of the first, because that is
//! the one the interpreter would blame.

use std::fmt;

use crate::ast::{self, NodeKind, Position};

#[derive(Debug, PartialEq, Eq)]
pub struct Inst {
    pub op: Op,
    pub position: Position,
}

/// Offsets are relative to the pointer. Arithmetic on cells wraps.
#[derive(Debug, PartialEq, Eq)]
pub enum Op {
    /// Move the pointer. This never uses a cell, so it cannot fail.
    Move(isize),
    /// Add to a cell. Adding 0 still uses the cell, so it acts as a pure
    /// bounds check.
    Add { offset: isize, value: u8 },
    /// Overwrite a cell.
    Set { offset: isize, value: u8 },
    /// Write a cell to the output.
    Output { offset: isize },
    /// Read a byte into a cell, leaving it unchanged at end of input.
    Input { offset: isize },
    /// Repeat the body while the current cell is not zero.
    Loop(Block),
    /// While the current cell is not zero, move by this many cells.
    Scan(isize),
    /// If the current cell is not zero, add a multiple of it to each target,
    /// in order. If it is zero, the targets are not used at all, so they may
    /// be off the tape. The current cell itself is left alone.
    Multiply(Vec<Target>),
}

/// One destination of an [`Op::Multiply`].
#[derive(Debug, PartialEq, Eq)]
pub struct Target {
    /// Never 0.
    pub offset: isize,
    /// May be 0, in which case the target is only bounds checked.
    pub factor: u8,
    pub position: Position,
}

/// A sequence of instructions: a whole program or a loop body.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Block(pub Vec<Inst>);

/// Not recursive, for the same reason as [`ast::Block`].
impl Drop for Block {
    fn drop(&mut self) {
        let mut pending = std::mem::take(&mut self.0);
        while let Some(inst) = pending.pop() {
            if let Op::Loop(mut body) = inst.op {
                pending.append(&mut body.0);
            }
        }
    }
}

/// Translates a syntax tree into IR, one instruction per node, without
/// optimising anything.
pub fn lower(program: &ast::Block) -> Block {
    let mut current = Block::default();
    let mut remaining = program.0.iter();
    // For each enclosing block: what is left of it, what it has become so far,
    // and the position of the loop we are inside.
    let mut enclosing = Vec::new();

    loop {
        let Some(node) = remaining.next() else {
            let Some((rest, parent, position)) = enclosing.pop() else {
                return current;
            };
            let body = std::mem::replace(&mut current, parent);
            current.0.push(Inst {
                op: Op::Loop(body),
                position,
            });
            remaining = rest;
            continue;
        };
        let op = match &node.kind {
            NodeKind::Right => Op::Move(1),
            NodeKind::Left => Op::Move(-1),
            NodeKind::Increment => Op::Add {
                offset: 0,
                value: 1,
            },
            NodeKind::Decrement => Op::Add {
                offset: 0,
                value: 1u8.wrapping_neg(),
            },
            NodeKind::Output => Op::Output { offset: 0 },
            NodeKind::Input => Op::Input { offset: 0 },
            NodeKind::Extra(extra) => match *extra {},
            NodeKind::Loop(body) => {
                let rest = std::mem::replace(&mut remaining, body.0.iter());
                enclosing.push((rest, std::mem::take(&mut current), node.position));
                continue;
            }
        };
        current.0.push(Inst {
            op,
            position: node.position,
        });
    }
}

/// One instruction per line, with loop bodies indented. Added values and
/// factors are shown as signed, so `-` reads as `add -1` rather than `add 255`.
impl fmt::Display for Block {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut blocks = vec![self.0.iter()];
        while let Some(block) = blocks.last_mut() {
            let Some(inst) = block.next() else {
                blocks.pop();
                continue;
            };
            let indent = 2 * (blocks.len() - 1);
            write!(f, "{:indent$}", "")?;
            match &inst.op {
                Op::Move(distance) => write!(f, "move {distance}")?,
                Op::Add { offset, value } => {
                    write!(f, "add{} {}", At(*offset), value.cast_signed())?;
                }
                Op::Set { offset, value } => write!(f, "set{} {value}", At(*offset))?,
                Op::Output { offset } => write!(f, "output{}", At(*offset))?,
                Op::Input { offset } => write!(f, "input{}", At(*offset))?,
                Op::Loop(body) => {
                    write!(f, "loop")?;
                    blocks.push(body.0.iter());
                }
                Op::Scan(step) => write!(f, "scan {step}")?,
                Op::Multiply(targets) => {
                    write!(f, "multiply")?;
                    for target in targets {
                        write!(f, " [{}]*{}", target.offset, target.factor.cast_signed())?;
                    }
                }
            }
            writeln!(f)?;
        }
        Ok(())
    }
}

/// Shows an offset as `[n]`, or as nothing if it is 0.
struct At(isize);

impl fmt::Display for At {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            0 => Ok(()),
            offset => write!(f, "[{offset}]"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;

    #[test]
    fn lowering_keeps_every_instruction() {
        let ir = lower(&parse(b"+-><[.[,]]+").unwrap());
        assert_eq!(
            ir.to_string(),
            "add 1\nadd -1\nmove 1\nmove -1\nloop\n  output\n  loop\n    input\nadd 1\n"
        );
    }

    #[test]
    fn lowering_keeps_positions() {
        let ir = lower(&parse(b"+\n [-]").unwrap());
        assert_eq!(ir.0[1].position, Position { line: 2, column: 2 });
        let Op::Loop(body) = &ir.0[1].op else {
            panic!("expected a loop");
        };
        assert_eq!(body.0[0].position, Position { line: 2, column: 3 });
    }
}
