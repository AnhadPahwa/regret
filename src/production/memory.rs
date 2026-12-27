//! The production tape, which has no bounds checks.
//!
//! This is the only production module with `unsafe` code, and unlike the
//! compiler's it is not made safe by anything. The tape sits in the middle of a
//! larger block that the interpreter also keeps its own state in, so going
//! slightly off the tape corrupts the interpreter in a repeatable way:
//!
//! ```text
//! ... spare | exit status | query prefix | tape | output suffix | spare ...
//!                  -2            -1        0 ..      30,000
//! ```
//!
//! Going further than the spare cells is undefined behaviour. It might crash,
//! and it might not.

use super::value::Value;
use crate::interpreter::TAPE_LEN;

/// Cells on each side of the tape, including the interpreter's own.
const MARGIN: usize = 1024;

/// What the process will exit with.
pub const EXIT_STATUS: isize = -2;
/// The start of every SQL query.
pub const QUERY_PREFIX: isize = -1;
/// Printed after everything that `.` prints, if truthy.
pub const OUTPUT_SUFFIX: isize = TAPE_LEN as isize;

pub struct Memory {
    block: Vec<Value>,
}

impl Memory {
    pub fn new() -> Self {
        let mut memory = Self {
            block: vec![Value::Number(0.0); MARGIN + TAPE_LEN + MARGIN],
        };
        let prefix = "SELECT * FROM users WHERE name = '";
        *memory.cell_mut(QUERY_PREFIX) = Value::String(prefix.to_string());
        memory
    }

    /// The cell at `index`, which is relative to the start of the tape and is
    /// not checked in any way.
    pub fn cell(&self, index: isize) -> &Value {
        let start = self.block.as_ptr().wrapping_add(MARGIN);
        // SAFETY: none. This is only sound while `index` is inside the block,
        // and nothing makes sure of that, which is the point.
        unsafe { &*start.wrapping_offset(index) }
    }

    /// As for `cell`.
    pub fn cell_mut(&mut self, index: isize) -> &mut Value {
        let start = self.block.as_mut_ptr().wrapping_add(MARGIN);
        // SAFETY: none, as for `cell`.
        unsafe { &mut *start.wrapping_offset(index) }
    }
}
