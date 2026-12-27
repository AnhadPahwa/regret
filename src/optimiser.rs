//! Rewrites IR into faster IR that behaves identically.
//!
//! "Identically" includes failures: a pass must not add, remove or move an
//! off-tape error. That rule explains most of the less obvious code here.
//!
//! Each pass is a function from program to program, so passes can be read,
//! tested and reordered on their own.

use crate::ir::{Block, Inst, Op, Target};

/// Runs every pass.
pub fn optimise(program: Block) -> Block {
    // Merging comes first because the loop passes match on short, tidy bodies.
    let program = merge_runs(program);
    let program = remove_redundant_checks(program);
    let program = clear_loops(program);
    let program = scan_loops(program);
    let program = multiply_loops(program);
    // The loop passes produce `set`, which can absorb its neighbours.
    merge_runs(program)
}

/// Combines neighbouring instructions: `+++` becomes `add 3`, `>><` becomes
/// `move 1`, and `set 0` then `add 3` becomes `set 3`.
///
/// Moves that cancel out disappear, because moving never fails. Adds that
/// cancel out stay as `add 0`, because they still use the cell.
pub fn merge_runs(program: Block) -> Block {
    rewrite_blocks(program, |insts| {
        let mut merged: Vec<Inst> = Vec::new();
        for inst in insts {
            let combined = merged
                .last()
                .and_then(|previous| combine(&previous.op, &inst.op));
            match (combined, merged.last_mut()) {
                (Some(Op::Move(0)), _) => {
                    merged.pop();
                }
                // Assigning only `op` keeps the earlier position.
                (Some(op), Some(previous)) => previous.op = op,
                _ => merged.push(inst),
            }
        }
        merged
    })
}

/// One instruction equivalent to `first` then `second`, if there is one.
fn combine(first: &Op, second: &Op) -> Option<Op> {
    match (first, second) {
        (Op::Move(a), Op::Move(b)) => Some(Op::Move(a + b)),
        (
            Op::Add { offset, value: a },
            Op::Add {
                offset: other,
                value: b,
            },
        ) if offset == other => Some(Op::Add {
            offset: *offset,
            value: a.wrapping_add(*b),
        }),
        (
            Op::Set { offset, value: a },
            Op::Add {
                offset: other,
                value: b,
            },
        ) if offset == other => Some(Op::Set {
            offset: *offset,
            value: a.wrapping_add(*b),
        }),
        // Whatever the first instruction wrote is overwritten.
        (
            Op::Add { offset, .. } | Op::Set { offset, .. },
            Op::Set {
                offset: other,
                value,
            },
        ) if offset == other => Some(Op::Set {
            offset: *offset,
            value: *value,
        }),
        _ => None,
    }
}

/// Removes `add 0` where the current cell is already known to be on the tape.
///
/// It is known at the start of the program, at the start of a loop body
/// (entering the loop tested the cell), and after any instruction that used
/// it. Only moving the pointer makes it unknown again.
pub fn remove_redundant_checks(program: Block) -> Block {
    rewrite_blocks(program, |mut insts| {
        let mut on_tape = true;
        insts.retain(|inst| match &inst.op {
            Op::Move(_) => {
                on_tape = false;
                true
            }
            Op::Add {
                offset: 0,
                value: 0,
            } => !std::mem::replace(&mut on_tape, true),
            Op::Add { offset, .. }
            | Op::Set { offset, .. }
            | Op::Output { offset }
            | Op::Input { offset } => {
                on_tape |= *offset == 0;
                true
            }
            // These all end by testing or reading the current cell.
            Op::Loop(_) | Op::Scan(_) | Op::Multiply(_) => {
                on_tape = true;
                true
            }
        });
        insts
    })
}

/// Turns `[-]` into `set 0`.
///
/// Any odd step works, because it reaches zero from every starting value. An
/// even step such as `[--]` never stops on an odd cell, so it stays a loop.
pub fn clear_loops(program: Block) -> Block {
    replace_loops(program, |body| match body {
        [
            Inst {
                op: Op::Add { offset: 0, value },
                ..
            },
        ] if value % 2 == 1 => Some(vec![Op::Set {
            offset: 0,
            value: 0,
        }]),
        _ => None,
    })
}

/// Turns `[>]` into `scan 1`, and likewise for any other distance.
pub fn scan_loops(program: Block) -> Block {
    replace_loops(program, |body| match body {
        [
            Inst {
                op: Op::Move(step), ..
            },
        ] => Some(vec![Op::Scan(*step)]),
        _ => None,
    })
}

/// Turns loops such as `[->+++>+<<]` into `multiply [1]*3 [2]*1` then `set 0`.
///
/// The body may only add and move, must end where it began, and must change the
/// current cell by one each time round. The loop then runs a number of times
/// that depends only on that cell, so its effect is a multiplication.
pub fn multiply_loops(program: Block) -> Block {
    replace_loops(program, |body| {
        let mut pointer = 0;
        let mut step = 0u8;
        // In order of first use, because that decides which one fails first.
        let mut targets: Vec<Target> = Vec::new();

        for inst in body {
            match inst.op {
                Op::Move(distance) => pointer += distance,
                Op::Add { offset, value } => {
                    let offset = pointer + offset;
                    if offset == 0 {
                        step = step.wrapping_add(value);
                    } else if let Some(target) = targets.iter_mut().find(|t| t.offset == offset) {
                        target.factor = target.factor.wrapping_add(value);
                    } else {
                        targets.push(Target {
                            offset,
                            factor: value,
                            position: inst.position,
                        });
                    }
                }
                _ => return None,
            }
        }

        if pointer != 0 {
            return None;
        }
        match step {
            // Counting down from n takes n rounds.
            255 => {}
            // Counting up from n takes 256 - n rounds, which wraps to -n.
            1 => {
                for target in &mut targets {
                    target.factor = target.factor.wrapping_neg();
                }
            }
            _ => return None,
        }
        Some(vec![
            Op::Multiply(targets),
            Op::Set {
                offset: 0,
                value: 0,
            },
        ])
    })
}

/// Offers each loop body to `replace`, innermost first, and swaps the loop for
/// whatever it returns. Replacements take the loop's position.
fn replace_loops(program: Block, replace: impl Fn(&[Inst]) -> Option<Vec<Op>>) -> Block {
    rewrite_blocks(program, |insts| {
        let mut result = Vec::with_capacity(insts.len());
        for inst in insts {
            let replacement = match &inst.op {
                Op::Loop(body) => replace(&body.0),
                _ => None,
            };
            match replacement {
                Some(ops) => result.extend(ops.into_iter().map(|op| Inst {
                    op,
                    position: inst.position,
                })),
                None => result.push(inst),
            }
        }
        result
    })
}

/// Applies `rewrite` to every block, innermost first, so that when it sees a
/// block any loops inside have already been rewritten.
///
/// This is the only place that walks the tree. Like the parser it avoids
/// recursion, so deep nesting cannot overflow the stack.
fn rewrite_blocks(mut program: Block, rewrite: impl Fn(Vec<Inst>) -> Vec<Inst>) -> Block {
    let mut remaining = std::mem::take(&mut program.0).into_iter();
    let mut done = Vec::new();
    // The same pair for each enclosing block, and the position of the loop we
    // are inside.
    let mut enclosing = Vec::new();

    loop {
        match remaining.next() {
            Some(Inst {
                op: Op::Loop(mut body),
                position,
            }) => {
                let inner = std::mem::take(&mut body.0).into_iter();
                enclosing.push((
                    std::mem::replace(&mut remaining, inner),
                    std::mem::take(&mut done),
                    position,
                ));
            }
            Some(inst) => done.push(inst),
            None => {
                let block = Block(rewrite(std::mem::take(&mut done)));
                let Some((rest, parent, position)) = enclosing.pop() else {
                    return block;
                };
                remaining = rest;
                done = parent;
                done.push(Inst {
                    op: Op::Loop(block),
                    position,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::lower;
    use crate::parser::parse;

    fn unoptimised(source: &str) -> Block {
        lower(&parse(source.as_bytes()).unwrap())
    }

    /// Checks the IR for `source` before and after `pass`. Instructions are
    /// separated by `; ` and loop bodies are in braces.
    #[track_caller]
    fn check(pass: fn(Block) -> Block, source: &str, before: &str, after: &str) {
        let program = unoptimised(source);
        assert_eq!(one_line(&program), before, "before");
        assert_eq!(one_line(&pass(program)), after, "after");
    }

    /// As `check`, but merges runs first, as the loop passes expect.
    #[track_caller]
    fn check_merged(pass: fn(Block) -> Block, source: &str, before: &str, after: &str) {
        let program = merge_runs(unoptimised(source));
        assert_eq!(one_line(&program), before, "before");
        assert_eq!(one_line(&pass(program)), after, "after");
    }

    fn one_line(block: &Block) -> String {
        let text = block.to_string();
        // Loop bodies are indented, so these lines match `block.0` one to one.
        let lines = text.lines().filter(|line| !line.starts_with(' '));
        let insts: Vec<_> = std::iter::zip(&block.0, lines)
            .map(|(inst, line)| match &inst.op {
                Op::Loop(body) => format!("{line} {{{}}}", one_line(body)),
                _ => line.to_string(),
            })
            .collect();
        insts.join("; ")
    }

    #[test]
    fn merges_adds() {
        check(merge_runs, "+++", "add 1; add 1; add 1", "add 3");
        check(merge_runs, "+--", "add 1; add -1; add -1", "add -1");
    }

    #[test]
    fn merges_moves() {
        check(merge_runs, ">><", "move 1; move 1; move -1", "move 1");
    }

    #[test]
    fn moves_that_cancel_disappear_and_their_neighbours_merge() {
        check(merge_runs, "+<>+", "add 1; move -1; move 1; add 1", "add 2");
    }

    #[test]
    fn adds_that_cancel_still_use_the_cell() {
        check(
            merge_runs,
            "<+->",
            "move -1; add 1; add -1; move 1",
            "move -1; add 0; move 1",
        );
        assert_eq!(
            one_line(&merge_runs(unoptimised(&"+".repeat(256)))),
            "add 0"
        );
    }

    #[test]
    fn does_not_merge_across_other_instructions() {
        check(
            merge_runs,
            "+.+",
            "add 1; output; add 1",
            "add 1; output; add 1",
        );
    }

    #[test]
    fn merged_instructions_keep_the_first_position() {
        let program = merge_runs(unoptimised("<\n+\n+"));
        assert_eq!(program.0[1].position.line, 2);
    }

    #[test]
    fn removes_checks_of_cells_known_to_be_on_the_tape() {
        let pass = remove_redundant_checks;
        check_merged(pass, "+-", "add 0", "");
        check_merged(pass, ">.+-", "move 1; output; add 0", "move 1; output");
        check_merged(pass, "[+-]", "loop {add 0}", "loop {}");
        check_merged(pass, "[>]+-", "loop {move 1}; add 0", "loop {move 1}");
    }

    #[test]
    fn keeps_checks_after_a_move() {
        let program = "move -1; add 0; move 1";
        check_merged(remove_redundant_checks, "<+->", program, program);
    }

    #[test]
    fn clears() {
        check_merged(clear_loops, "[-]", "loop {add -1}", "set 0");
        check_merged(clear_loops, "[+++]", "loop {add 3}", "set 0");
        check_merged(
            clear_loops,
            "[>[-]]",
            "loop {move 1; loop {add -1}}",
            "loop {move 1; set 0}",
        );
    }

    #[test]
    fn even_steps_are_not_clears() {
        check_merged(clear_loops, "[--]", "loop {add -2}", "loop {add -2}");
        check_merged(clear_loops, "[]", "loop {}", "loop {}");
    }

    #[test]
    fn scans() {
        check_merged(scan_loops, "[>]", "loop {move 1}", "scan 1");
        check_merged(scan_loops, "[<<]", "loop {move -2}", "scan -2");
    }

    #[test]
    fn multiplies() {
        check_merged(
            multiply_loops,
            "[->+++>+<<]",
            "loop {add -1; move 1; add 3; move 1; add 1; move -2}",
            "multiply [1]*3 [2]*1; set 0",
        );
        check_merged(
            multiply_loops,
            "[<->-]",
            "loop {move -1; add -1; move 1; add -1}",
            "multiply [-1]*-1; set 0",
        );
    }

    #[test]
    fn multiply_counting_up_negates_the_factors() {
        check_merged(
            multiply_loops,
            "[+>++<]",
            "loop {add 1; move 1; add 2; move -1}",
            "multiply [1]*-2; set 0",
        );
    }

    #[test]
    fn multiply_keeps_targets_that_are_only_checked() {
        check_merged(
            multiply_loops,
            "[-<+->]",
            "loop {add -1; move -1; add 0; move 1}",
            "multiply [-1]*0; set 0",
        );
    }

    #[test]
    fn other_loops_are_not_multiplies() {
        for (source, ir) in [
            ("[->+]", "loop {add -1; move 1; add 1}"),
            ("[-->+<]", "loop {add -2; move 1; add 1; move -1}"),
            ("[>+<]", "loop {move 1; add 1; move -1}"),
            ("[->.<]", "loop {add -1; move 1; output; move -1}"),
        ] {
            check_merged(multiply_loops, source, ir, ir);
        }
    }

    #[test]
    fn set_absorbs_its_neighbours() {
        check(
            optimise,
            "+[-]++",
            "add 1; loop {add -1}; add 1; add 1",
            "set 2",
        );
        check(
            optimise,
            "[->+<]+",
            "loop {add -1; move 1; add 1; move -1}; add 1",
            "multiply [1]*1; set 1",
        );
    }

    #[test]
    fn very_deep_nesting_does_not_overflow_the_stack() {
        let depth = 200_000;
        let source = format!("{}-{}", "[".repeat(depth), "]".repeat(depth));
        optimise(unoptimised(&source));
    }
}
