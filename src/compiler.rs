//! Turns IR into native code in memory with Cranelift, and runs it.
//!
//! The program becomes one function, roughly:
//!
//! ```text
//! fn program(context, tape) -> status
//! ```
//!
//! The Brainfuck pointer is an index into the tape, kept in a register. Before
//! a cell is used, the index is compared with the tape length, unless an
//! earlier instruction already proved it is in range. A failed check returns a
//! status saying which instruction failed.
//!
//! Input and output go through two Rust functions, called once per byte.
//!
//! This module holds all of the compiler's `unsafe` code: calling the generated
//! function, and the pointers it passes back to the two I/O functions.

use std::ffi::c_void;
use std::fmt;
use std::io::{Read, Write};

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{
    AbiParam, BlockArg, FuncRef, InstBuilder, MemFlagsData, Type, Value, types,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{FuncId, Linkage, Module, default_libcall_names};

use crate::ast::Position;
use crate::interpreter::{RuntimeError, TAPE_LEN, read_byte};
use crate::ir::{Block, Inst, Op, Target};

/// Cranelift could not compile the program, for example because this machine
/// is not supported or the program is too large.
#[derive(Debug)]
pub struct CompileError(String);

impl CompileError {
    fn new(error: impl fmt::Display) -> Self {
        Self(error.to_string())
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "could not compile: {}", self.0)
    }
}

impl std::error::Error for CompileError {}

/// What the generated function returns: `FINISHED`, `IO_FAILED`, or
/// `OFF_TAPE + 2 * check + side`, where `check` numbers the bounds check that
/// failed and `side` is 0 for left and 1 for right.
type Status = usize;
const FINISHED: Status = 0;
const IO_FAILED: Status = 1;
const OFF_TAPE: Status = 2;

/// How many bytes of output to collect before writing them.
const OUTPUT_BUFFER: usize = 8 * 1024;

type Entry = unsafe extern "C" fn(context: *mut c_void, tape: *mut u8) -> Status;

/// A program compiled to native code.
pub struct Program {
    /// Owns the memory that `entry` points into. Only `None` during drop.
    module: Option<JITModule>,
    entry: Entry,
    /// The source position to blame for each bounds check.
    checks: Vec<Position>,
}

/// Compiles a program for the machine this is running on.
pub fn compile(program: &Block) -> Result<Program, CompileError> {
    let mut module = new_module()?;
    let pointer_type = module.target_config().pointer_type();

    let mut signature = module.make_signature();
    signature.params.push(AbiParam::new(pointer_type));
    signature.params.push(AbiParam::new(types::I32));
    let write = import(&mut module, "regret_write", &signature)?;

    let mut signature = module.make_signature();
    signature.params.push(AbiParam::new(pointer_type));
    signature.params.push(AbiParam::new(pointer_type));
    let read = import(&mut module, "regret_read", &signature)?;

    let mut context = module.make_context();
    context.func.signature = signature;
    let returns = &mut context.func.signature.returns;
    *returns = vec![AbiParam::new(pointer_type)];
    let entry = module
        .declare_function("program", Linkage::Local, &context.func.signature)
        .map_err(CompileError::new)?;

    let write = module.declare_func_in_func(write, &mut context.func);
    let read = module.declare_func_in_func(read, &mut context.func);
    let mut builder_context = FunctionBuilderContext::new();
    let builder = FunctionBuilder::new(&mut context.func, &mut builder_context);
    let mut generator = Generator::new(builder, pointer_type, write, read);
    generator.program(program);
    let checks = generator.checks;
    generator.builder.finalize(module.target_config());

    module
        .define_function(entry, &mut context)
        .map_err(|error| CompileError(format!("{error:?}")))?;
    module.finalize_definitions().map_err(CompileError::new)?;

    let code = module.get_finalized_function(entry);
    // SAFETY: `code` is the function just compiled, whose signature matches
    // `Entry`. It stays valid until `Program` frees the module.
    let entry = unsafe { std::mem::transmute::<*const u8, Entry>(code) };
    Ok(Program {
        module: Some(module),
        entry,
        checks,
    })
}

fn new_module() -> Result<JITModule, CompileError> {
    let mut flags = settings::builder();
    let verify = if cfg!(debug_assertions) {
        "true"
    } else {
        "false"
    };
    for (name, value) in [("opt_level", "speed"), ("enable_verifier", verify)] {
        flags.set(name, value).map_err(CompileError::new)?;
    }
    let isa = cranelift_native::builder()
        .map_err(CompileError::new)?
        .finish(settings::Flags::new(flags))
        .map_err(CompileError::new)?;

    let mut builder = JITBuilder::with_isa(isa, default_libcall_names());
    builder.symbol("regret_write", write_from_program as *const u8);
    builder.symbol("regret_read", read_from_program as *const u8);
    Ok(JITModule::new(builder))
}

/// Declares one of the I/O functions, which all return an `i32`.
fn import(
    module: &mut JITModule,
    name: &str,
    signature: &cranelift_codegen::ir::Signature,
) -> Result<FuncId, CompileError> {
    let mut signature = signature.clone();
    signature.returns.push(AbiParam::new(types::I32));
    module
        .declare_function(name, Linkage::Import, &signature)
        .map_err(CompileError::new)
}

impl Program {
    /// Runs the program on a fresh tape. Behaves exactly like
    /// [`crate::interpreter::run`].
    pub fn run(&self, input: &mut dyn Read, output: &mut dyn Write) -> Result<(), RuntimeError> {
        let mut tape = vec![0u8; TAPE_LEN];
        let mut context = Context {
            input,
            output,
            pending: Vec::with_capacity(OUTPUT_BUFFER),
            error: None,
        };
        // SAFETY: the generated code only touches the tape after checking the
        // index against `TAPE_LEN`, and only passes `context` on to the I/O
        // functions. Both outlive the call.
        let status = unsafe { (self.entry)((&raw mut context).cast(), tape.as_mut_ptr()) };

        let result = match status {
            FINISHED => Ok(()),
            IO_FAILED => Err(context
                .error
                .take()
                .expect("a failed I/O call should store its error")),
            _ => {
                let position = self.checks[(status - OFF_TAPE) / 2];
                Err(if (status - OFF_TAPE).is_multiple_of(2) {
                    RuntimeError::OffLeftEnd(position)
                } else {
                    RuntimeError::OffRightEnd(position)
                })
            }
        };
        result.and(context.flush())
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        if let Some(module) = self.module.take() {
            // SAFETY: `entry` is private and only called while `self` is
            // borrowed, so nothing is running it or can run it again.
            unsafe { module.free_memory() }
        }
    }
}

/// What the I/O functions need. The generated code treats it as opaque.
struct Context<'a> {
    input: &'a mut dyn Read,
    output: &'a mut dyn Write,
    /// Bytes not yet passed to `output`. Collecting them here means the slow
    /// call through `dyn Write` happens once per buffer, not once per byte.
    pending: Vec<u8>,
    /// Why an I/O function failed, since it can only return a number.
    error: Option<RuntimeError>,
}

impl Context<'_> {
    fn write_pending(&mut self) -> Result<(), RuntimeError> {
        let result = self.output.write_all(&self.pending);
        // Cleared even on failure, so that nothing is written twice.
        self.pending.clear();
        result.map_err(RuntimeError::Output)
    }

    fn flush(&mut self) -> Result<(), RuntimeError> {
        self.write_pending()?;
        self.output.flush().map_err(RuntimeError::Output)
    }

    /// Stores any error and returns the number the generated code expects.
    fn finish(&mut self, result: Result<(), RuntimeError>) -> i32 {
        match result {
            Ok(()) => 0,
            Err(error) => {
                self.error = Some(error);
                1
            }
        }
    }
}

/// Called by generated code for `.`.
///
/// # Safety
///
/// `context` must point to the live `Context` given to the program.
unsafe extern "C" fn write_from_program(context: *mut c_void, byte: u32) -> i32 {
    // SAFETY: guaranteed by the caller.
    let context = unsafe { &mut *context.cast::<Context>() };
    context.pending.push(byte as u8);
    if context.pending.len() < OUTPUT_BUFFER {
        return 0;
    }
    let result = context.write_pending();
    context.finish(result)
}

/// Called by generated code for `,`.
///
/// # Safety
///
/// As for `write_from_program`, and `cell` must point into the tape.
unsafe extern "C" fn read_from_program(context: *mut c_void, cell: *mut u8) -> i32 {
    // SAFETY: guaranteed by the caller.
    let (context, cell) = unsafe { (&mut *context.cast::<Context>(), &mut *cell) };
    let result = context
        .flush()
        .and_then(|()| read_byte(&mut context.input).map_err(RuntimeError::Input))
        .map(|byte| {
            if let Some(byte) = byte {
                *cell = byte;
            }
        });
    context.finish(result)
}

/// Cranelift calls its basic blocks "blocks" too; these are those.
type CodeBlock = cranelift_codegen::ir::Block;

/// Generates the body of the program function.
struct Generator<'a> {
    builder: FunctionBuilder<'a>,
    pointer_type: Type,
    write: FuncRef,
    read: FuncRef,

    context: Value,
    tape: Value,
    /// The Brainfuck pointer, as an index into the tape. It may be out of
    /// range, or negative, as long as it is not used.
    index: Variable,
    /// Whether the current cell is known to be on the tape at this point.
    on_tape: bool,

    /// Shared failure exits. Every bounds check and I/O call jumps to one.
    off_tape: CodeBlock,
    io_failed: CodeBlock,
    checks: Vec<Position>,
}

/// The code around a loop body: `start` begins the body, `end` follows it.
struct Loop {
    start: CodeBlock,
    end: CodeBlock,
    position: Position,
}

impl<'a> Generator<'a> {
    fn new(
        mut builder: FunctionBuilder<'a>,
        pointer_type: Type,
        write: FuncRef,
        read: FuncRef,
    ) -> Self {
        let entry = builder.create_block();
        builder.append_block_params_for_function_params(entry);
        builder.switch_to_block(entry);
        builder.seal_block(entry);
        let &[context, tape] = builder.block_params(entry) else {
            unreachable!("the program function has two parameters");
        };
        let index = builder.declare_var(pointer_type);
        let zero = builder.ins().iconst(pointer_type, 0);
        builder.def_var(index, zero);

        let off_tape = builder.create_block();
        let io_failed = builder.create_block();
        builder.set_cold_block(off_tape);
        builder.set_cold_block(io_failed);

        Self {
            builder,
            pointer_type,
            write,
            read,
            context,
            tape,
            index,
            on_tape: true,
            off_tape,
            io_failed,
            checks: Vec::new(),
        }
    }

    fn program(&mut self, program: &Block) {
        let mut remaining = program.0.iter();
        // For each enclosing block: what is left of it, and the loop we are in.
        // Explicit, as elsewhere, so that nesting cannot overflow the stack.
        let mut enclosing: Vec<(std::slice::Iter<Inst>, Loop)> = Vec::new();

        loop {
            if let Some(inst) = remaining.next() {
                if let Op::Loop(body) = &inst.op {
                    let started = self.start_loop(inst.position);
                    enclosing.push((std::mem::replace(&mut remaining, body.0.iter()), started));
                } else {
                    self.inst(inst);
                }
            } else if let Some((rest, started)) = enclosing.pop() {
                self.end_loop(&started);
                remaining = rest;
            } else {
                break;
            }
        }

        self.return_status(FINISHED);
        self.failure_exits();
    }

    fn inst(&mut self, inst: &Inst) {
        let position = inst.position;
        match &inst.op {
            Op::Move(distance) => self.move_by(*distance),
            Op::Add { offset, value } => {
                let cell = self.checked_cell(*offset, position);
                if *value != 0 {
                    let old = self.load(cell);
                    let new = self.builder.ins().iadd_imm_u(old, i64::from(*value));
                    self.store(cell, new);
                }
            }
            Op::Set { offset, value } => {
                let cell = self.checked_cell(*offset, position);
                let value = self.builder.ins().iconst(types::I8, i64::from(*value));
                self.store(cell, value);
            }
            Op::Output { offset } => {
                let cell = self.checked_cell(*offset, position);
                let byte = self.load(cell);
                let byte = self.builder.ins().uextend(types::I32, byte);
                self.call_io(self.write, byte);
            }
            Op::Input { offset } => {
                let cell = self.checked_cell(*offset, position);
                self.call_io(self.read, cell);
            }
            Op::Loop(_) => unreachable!("`program` handles loops"),
            Op::Scan(step) => {
                let started = self.start_loop(position);
                self.move_by(*step);
                self.end_loop(&started);
            }
            Op::Multiply(targets) => self.multiply(targets, position),
        }
    }

    fn move_by(&mut self, distance: isize) {
        let index = self.builder.use_var(self.index);
        let index = self.builder.ins().iadd_imm_s(index, distance as i64);
        self.builder.def_var(self.index, index);
        self.on_tape = false;
    }

    /// Starts a loop. The test is emitted twice, here to decide whether to
    /// enter and in `end_loop` to decide whether to repeat, so that each time
    /// round takes one branch rather than two.
    fn start_loop(&mut self, position: Position) -> Loop {
        let started = Loop {
            start: self.builder.create_block(),
            end: self.builder.create_block(),
            position,
        };
        self.branch_if_nonzero(&started);
        self.builder.switch_to_block(started.start);
        started
    }

    fn end_loop(&mut self, started: &Loop) {
        self.branch_if_nonzero(started);
        // Sealing promises that no more jumps to these blocks will be added.
        self.builder.seal_block(started.start);
        self.builder.seal_block(started.end);
        self.builder.switch_to_block(started.end);
    }

    /// Goes to the start of the loop if the current cell is not zero, and to
    /// the end if it is. Either way the cell was just used, so it is on the
    /// tape.
    fn branch_if_nonzero(&mut self, target: &Loop) {
        let cell = self.checked_cell(0, target.position);
        let value = self.load(cell);
        self.builder
            .ins()
            .brif(value, target.start, &[], target.end, &[]);
    }

    fn multiply(&mut self, targets: &[Target], position: Position) {
        let cell = self.checked_cell(0, position);
        let current = self.load(cell);
        let nonzero = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.ins().brif(current, nonzero, &[], done, &[]);

        self.builder.switch_to_block(nonzero);
        self.builder.seal_block(nonzero);
        for target in targets {
            let cell = self.checked_cell(target.offset, target.position);
            if target.factor != 0 {
                let factor = i64::from(target.factor.cast_signed());
                let product = self.builder.ins().imul_imm_s(current, factor);
                let old = self.load(cell);
                let new = self.builder.ins().iadd(old, product);
                self.store(cell, new);
            }
        }
        self.builder.ins().jump(done, &[]);

        self.builder.switch_to_block(done);
        self.builder.seal_block(done);
    }

    /// The address of a cell, after checking that it is on the tape.
    fn checked_cell(&mut self, offset: isize, position: Position) -> Value {
        let mut index = self.builder.use_var(self.index);
        if offset != 0 {
            index = self.builder.ins().iadd_imm_s(index, offset as i64);
        }
        if offset != 0 || !self.on_tape {
            let check = self.checks.len() as i64;
            self.checks.push(position);

            // Unsigned, so a negative index looks huge and fails too.
            let in_range =
                self.builder
                    .ins()
                    .icmp_imm_u(IntCC::UnsignedLessThan, index, TAPE_LEN as i64);
            let check = self.builder.ins().iconst(self.pointer_type, check);
            let next = self.builder.create_block();
            self.builder.ins().brif(
                in_range,
                next,
                &[],
                self.off_tape,
                &[BlockArg::Value(index), BlockArg::Value(check)],
            );
            self.builder.switch_to_block(next);
            self.builder.seal_block(next);
        }
        if offset == 0 {
            self.on_tape = true;
        }
        self.builder.ins().iadd(self.tape, index)
    }

    /// Only for addresses from `checked_cell`: the flags promise Cranelift that
    /// the access cannot fault.
    fn load(&mut self, cell: Value) -> Value {
        let flags = MemFlagsData::trusted();
        self.builder.ins().load(types::I8, flags, cell, 0)
    }

    /// As for `load`.
    fn store(&mut self, cell: Value, value: Value) {
        let flags = MemFlagsData::trusted();
        self.builder.ins().store(flags, value, cell, 0);
    }

    /// Calls an I/O function and leaves the program if it fails.
    fn call_io(&mut self, function: FuncRef, argument: Value) {
        let call = self.builder.ins().call(function, &[self.context, argument]);
        let failed = self.builder.inst_results(call)[0];
        let next = self.builder.create_block();
        self.builder
            .ins()
            .brif(failed, self.io_failed, &[], next, &[]);
        self.builder.switch_to_block(next);
        self.builder.seal_block(next);
    }

    fn return_status(&mut self, status: Status) {
        let status = self.builder.ins().iconst(self.pointer_type, status as i64);
        self.builder.ins().return_(&[status]);
    }

    /// Emitted last, once every jump to these blocks exists.
    fn failure_exits(&mut self) {
        self.builder.switch_to_block(self.io_failed);
        self.builder.seal_block(self.io_failed);
        self.return_status(IO_FAILED);

        let index = self
            .builder
            .append_block_param(self.off_tape, self.pointer_type);
        let check = self
            .builder
            .append_block_param(self.off_tape, self.pointer_type);
        self.builder.switch_to_block(self.off_tape);
        self.builder.seal_block(self.off_tape);
        let ins = self.builder.ins();
        let right = ins.icmp_imm_s(IntCC::SignedGreaterThanOrEqual, index, 0);
        let side = self.builder.ins().uextend(self.pointer_type, right);
        let doubled = self.builder.ins().iadd(check, check);
        let status = self.builder.ins().iadd(doubled, side);
        let status = self.builder.ins().iadd_imm_u(status, OFF_TAPE as i64);
        self.builder.ins().return_(&[status]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::lower;
    use crate::parser::parse;
    use std::io;

    fn compile_source(source: &str) -> Program {
        compile(&lower(&parse(source.as_bytes()).unwrap())).unwrap()
    }

    #[test]
    fn empty_program_finishes() {
        let mut output = Vec::new();
        compile_source("")
            .run(&mut io::empty(), &mut output)
            .unwrap();
        assert!(output.is_empty());
    }

    #[test]
    fn a_compiled_program_can_run_again_on_a_fresh_tape() {
        let program = compile_source("+.");
        for _ in 0..2 {
            let mut output = Vec::new();
            program.run(&mut io::empty(), &mut output).unwrap();
            assert_eq!(output, [1]);
        }
    }

    #[test]
    fn known_cells_are_not_checked_again() {
        assert_eq!(compile_source("+.-[-]").checks.len(), 0);
        assert_eq!(compile_source(">+.-").checks.len(), 1);
        assert_eq!(compile_source(">+<+").checks.len(), 2);
    }

    #[test]
    fn output_longer_than_the_buffer_is_complete_and_in_order() {
        // Counts up through every byte value, over and over.
        let count = OUTPUT_BUFFER * 2 + 100;
        let mut output = Vec::new();
        compile_source(&".+".repeat(count))
            .run(&mut io::empty(), &mut output)
            .unwrap();
        let expected: Vec<u8> = (0..count).map(|n| n as u8).collect();
        assert!(output == expected);
    }

    #[test]
    fn output_is_written_before_waiting_for_input() {
        use std::cell::RefCell;

        struct Screen<'a>(&'a RefCell<Vec<u8>>);
        impl Write for Screen<'_> {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0.borrow_mut().write(bytes)
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        struct User<'a>(&'a RefCell<Vec<u8>>);
        impl Read for User<'_> {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                assert_eq!(*self.0.borrow(), [1], "the prompt should be visible");
                Ok(0)
            }
        }

        let screen = RefCell::new(Vec::new());
        compile_source("+.,")
            .run(&mut User(&screen), &mut Screen(&screen))
            .unwrap();
    }

    #[test]
    fn io_failures_are_reported() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("broken"))
            }
        }
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("broken"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let read = compile_source(",").run(&mut Broken, &mut Vec::new());
        assert!(matches!(read, Err(RuntimeError::Input(_))));
        let write = compile_source(".").run(&mut io::empty(), &mut Broken);
        assert!(matches!(write, Err(RuntimeError::Output(_))));
    }
}
