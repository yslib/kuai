//! Execution of scalar Kuai bytecode.

mod native;
pub mod runtime;

use kuai_ir::storage::Idx;
use runtime::Runtime;
use std::fmt;

use kuai_ir::opcode::{Instruction, Program, Register};
use kuai_ir::{BinaryOp, Operation, Value};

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

/// Bind externals, then execute with fresh registers and the caller's runtime.
/// Binding failures are reported at pc zero, before any instruction executes.
pub fn execute(program: &Program, runtime: &mut Runtime<'_>) -> Result<Value, RuntimeError> {
    let functions = program
        .functions
        .iter()
        .map(native::bind)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|cause| error(0, cause))?;
    let mut registers = vec![None; program.register_count];
    let mut pc = 0;
    loop {
        let instruction = program
            .instructions
            .get(pc)
            .ok_or_else(|| error(pc, "instruction pointer is outside the program"))?;
        match instruction {
            Instruction::Operation(operation) => {
                execute_operation(operation, &mut registers, pc, runtime, &functions)?;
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
    pc: usize,
    runtime: &mut Runtime<'_>,
    functions: &[native::BoundFunction<'_>],
) -> Result<(), RuntimeError> {
    match operation {
        Operation::Constant { dst, value } => write(registers, *dst, value.clone(), pc),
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
            let value = binary(*op, left, right, pc)?;
            write(registers, *dst, value, pc)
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
                .call(runtime, &args)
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

fn binary(op: BinaryOp, left: &Value, right: &Value, pc: usize) -> Result<Value, RuntimeError> {
    if matches!(op, BinaryOp::Equal | BinaryOp::NotEqual) {
        if std::mem::discriminant(left) != std::mem::discriminant(right) {
            return Err(error(
                pc,
                "type error: equality requires operands of the same kind",
            ));
        }
        return Ok(Value::Bool(if op == BinaryOp::Equal {
            left == right
        } else {
            left != right
        }));
    }
    match (left, right) {
        (Value::Int(left), Value::Int(right)) => {
            let value = match op {
                BinaryOp::Add => left.checked_add(*right),
                BinaryOp::Subtract => left.checked_sub(*right),
                BinaryOp::Multiply => left.checked_mul(*right),
                BinaryOp::Divide => {
                    if *right == 0 {
                        return Err(error(pc, "division by zero"));
                    }
                    left.checked_div(*right)
                }
                BinaryOp::Less => return Ok(Value::Bool(left < right)),
                BinaryOp::LessEqual => return Ok(Value::Bool(left <= right)),
                BinaryOp::Greater => return Ok(Value::Bool(left > right)),
                BinaryOp::GreaterEqual => return Ok(Value::Bool(left >= right)),
                BinaryOp::Equal | BinaryOp::NotEqual => unreachable!(),
            };
            value
                .map(Value::Int)
                .ok_or_else(|| error(pc, "integer arithmetic overflow"))
        }
        (Value::Float(left), Value::Float(right)) => Ok(match op {
            BinaryOp::Add => Value::Float(left + right),
            BinaryOp::Subtract => Value::Float(left - right),
            BinaryOp::Multiply => Value::Float(left * right),
            BinaryOp::Divide => {
                if *right == 0.0 {
                    return Err(error(pc, "division by zero"));
                }
                Value::Float(left / right)
            }
            BinaryOp::Less => Value::Bool(left < right),
            BinaryOp::LessEqual => Value::Bool(left <= right),
            BinaryOp::Greater => Value::Bool(left > right),
            BinaryOp::GreaterEqual => Value::Bool(left >= right),
            BinaryOp::Equal | BinaryOp::NotEqual => unreachable!(),
        }),
        _ => Err(error(
            pc,
            "type error: operation requires numbers of the same kind",
        )),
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
