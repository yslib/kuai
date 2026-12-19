#![doc = include_str!("../README.md")]

mod globals;
mod session;

pub use driver::compiler::Compiler;
pub use driver::diagnostic::{CompileResult, Diagnostic, DiagnosticLabel, Severity};
pub use kuai_executor::{
    RuntimeError, Value,
    runtime::{Compute, Io, Vendor},
};
pub use kuai_ir::opcode::Program;
pub use session::{EvalError, Evaluation, Session};
