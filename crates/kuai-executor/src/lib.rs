//! Execution of scalar Kuai bytecode.

mod binary;
mod native;
pub mod runtime;
mod value;
mod vendor;

pub use value::Value;

use kuai_ir::global::GlobalId;
use kuai_ir::storage::{Idx, IndexVec};
use runtime::Runtime;
use std::collections::HashMap;
use std::fmt;

use kuai_ir::Operation;
use kuai_ir::opcode::{Instruction, Program, Register};

#[derive(Debug)]
pub struct RuntimeError {
    pub pc: usize,
    pub message: String,
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "runtime error at pc {}: {}", self.pc, self.message)
    }
}

impl std::error::Error for RuntimeError {}

/// Execute a standalone script with fresh registers. Explicit externals bind
/// before execution. Binary operations resolve vendor builtins on first use.
pub fn execute(program: &Program, runtime: &mut Runtime<'_>) -> Result<Value, RuntimeError> {
    execute_in(program, runtime, &mut HashMap::new(), || {})
}

struct GlobalView<'a> {
    names: &'a IndexVec<GlobalId, String>,
    values: &'a mut HashMap<String, Value>,
}

/// Publish the submission's declarations after successful binding, before
/// executing even the first instruction. A runtime error does not undo writes.
pub fn execute_in(
    program: &Program,
    runtime: &mut Runtime<'_>,
    values: &mut HashMap<String, Value>,
    on_bound: impl FnOnce(),
) -> Result<Value, RuntimeError> {
    // Explicit externals must bind before execution. A binary opcode alone
    // does not tell us whether the selected branch and operand types need Kurt.
    let compute = runtime.compute.clone();
    let needs_vendor =
        native::validate(runtime, program.functions.iter()).map_err(|cause| error(0, cause))?;
    let instance = if needs_vendor {
        compute
            .as_ref()
            .map(runtime::Compute::instance)
            .transpose()
            .map_err(|cause| error(0, cause))?
    } else {
        None
    };
    let functions = program
        .functions
        .iter()
        .map(|declaration| native::bind(declaration, instance))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|cause| error(0, cause))?;
    let mut builtins = compute.as_ref().map(vendor::Builtins::new);
    on_bound();
    let mut globals = GlobalView {
        names: &program.globals,
        values,
    };
    let mut registers = vec![None; program.register_count];
    let mut pc = 0;
    loop {
        let instruction = program
            .instructions
            .get(pc)
            .ok_or_else(|| error(pc, "instruction pointer is outside the program"))?;
        match instruction {
            Instruction::Operation(operation) => {
                execute_operation(
                    operation,
                    &mut registers,
                    &mut globals,
                    pc,
                    runtime,
                    &functions,
                    builtins.as_mut(),
                )?;
                pc += 1;
            }
            Instruction::Jump(target) => {
                check_jump(program, *target, pc)?;
                pc = *target;
            }
            Instruction::Branch {
                condition,
                then_pc,
                else_pc,
            } => {
                let Value::Bool(condition) = read(&registers, *condition, pc)? else {
                    return Err(error(pc, "branch condition must be boolean"));
                };
                check_jump(program, *then_pc, pc)?;
                check_jump(program, *else_pc, pc)?;
                pc = if *condition { *then_pc } else { *else_pc };
            }
            Instruction::Return(value) => {
                return match value {
                    Some(register) => Ok(read(&registers, *register, pc)?.clone()),
                    None => Ok(Value::Unit),
                };
            }
        }
    }
}

fn execute_operation(
    operation: &Operation<Register>,
    registers: &mut [Option<Value>],
    globals: &mut GlobalView<'_>,
    pc: usize,
    runtime: &mut Runtime<'_>,
    functions: &[native::BoundFunction<'_>],
    builtins: Option<&mut vendor::Builtins<'_>>,
) -> Result<(), RuntimeError> {
    match operation {
        Operation::Constant { dst, value } => {
            write(registers, *dst, Value::from_constant(value), pc)
        }
        Operation::LoadGlobal { dst, global } => {
            let name = globals
                .names
                .get(*global)
                .ok_or_else(|| error(pc, "invalid global index"))?;
            let value = globals
                .values
                .get(name)
                .ok_or_else(|| error(pc, format!("undefined variable '{name}'")))?;
            write(registers, *dst, value.clone(), pc)
        }
        Operation::StoreGlobal { global, src } => {
            let name = globals
                .names
                .get(*global)
                .ok_or_else(|| error(pc, "invalid global index"))?;
            globals
                .values
                .insert(name.clone(), read(registers, *src, pc)?.clone());
            Ok(())
        }
        Operation::LoadTensor { .. } => Err(error(pc, "tensor execution is not supported yet")),
        Operation::Copy { dst, src } => {
            let value = read(registers, *src, pc)?.clone();
            write(registers, *dst, value, pc)
        }
        Operation::Binary {
            dst,
            op,
            left,
            right,
        } => {
            let left = read(registers, *left, pc)?;
            let right = read(registers, *right, pc)?;
            let value =
                binary::execute(*op, left, right, builtins).map_err(|cause| error(pc, cause))?;
            write(registers, *dst, value, pc)
        }
        Operation::Not { dst, src } => {
            let Value::Bool(value) = read(registers, *src, pc)? else {
                return Err(error(pc, "type error: '!' requires a boolean"));
            };
            write(registers, *dst, Value::Bool(!value), pc)
        }
        Operation::Negate { dst, src } => {
            let value = match read(registers, *src, pc)? {
                Value::Int(value) => Value::Int(
                    value
                        .checked_neg()
                        .ok_or_else(|| error(pc, "integer overflow in negation"))?,
                ),
                Value::Float(value) => Value::Float(-value),
                _ => return Err(error(pc, "type error: negation requires a number")),
            };
            write(registers, *dst, value, pc)
        }
        Operation::Call {
            dst,
            function,
            args,
        } => {
            if *dst >= registers.len() {
                return Err(error(pc, "call destination register is out of bounds"));
            }
            let function = functions
                .get(function.index())
                .ok_or_else(|| error(pc, "call function is out of bounds"))?;
            let args = args
                .iter()
                .map(|arg| read(registers, *arg, pc).cloned())
                .collect::<Result<Vec<_>, _>>()?;
            let result = function
                .call(runtime, &args, builtins)
                .map_err(|cause| error(pc, cause))?;
            write(registers, *dst, result, pc)
        }
        Operation::CheckRange { start, end, step } => {
            let start = read(registers, *start, pc)?;
            let end = read(registers, *end, pc)?;
            let step = read(registers, *step, pc)?;
            match (start, end, step) {
                (Value::Int(_), Value::Int(_), Value::Int(0)) => {
                    Err(error(pc, "range step cannot be zero"))
                }
                (Value::Int(_), Value::Int(_), Value::Int(_)) => Ok(()),
                _ => Err(error(pc, "range bounds and step must be integers")),
            }
        }
    }
}

fn read(
    registers: &[Option<Value>],
    register: Register,
    pc: usize,
) -> Result<&Value, RuntimeError> {
    registers
        .get(register)
        .ok_or_else(|| error(pc, format!("register {register} is out of bounds")))?
        .as_ref()
        .ok_or_else(|| error(pc, format!("register {register} is uninitialized")))
}

fn write(
    registers: &mut [Option<Value>],
    register: Register,
    value: Value,
    pc: usize,
) -> Result<(), RuntimeError> {
    let slot = registers
        .get_mut(register)
        .ok_or_else(|| error(pc, format!("register {register} is out of bounds")))?;
    *slot = Some(value);
    Ok(())
}

fn check_jump(program: &Program, target: usize, pc: usize) -> Result<(), RuntimeError> {
    if target >= program.instructions.len() {
        Err(error(
            pc,
            format!("jump target {target} is outside the program"),
        ))
    } else {
        Ok(())
    }
}

fn error(pc: usize, message: impl Into<String>) -> RuntimeError {
    RuntimeError {
        pc,
        message: message.into(),
    }
}
