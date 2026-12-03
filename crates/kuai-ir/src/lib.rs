//! Data shared by lowering stages and the scalar bytecode executor.

pub mod expr;
pub mod expr_abi;
pub mod function;
pub mod hir;
pub mod lir;
pub mod mir;
pub mod opcode;
pub mod storage;
pub mod tensor;
use function::FunctionId;
use tensor::TensorPayloadId;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Unit,
    Int(i64),
    Float(f64),
    Bool(bool),
    String(String),
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unit => write!(f, "()"),
            Self::Int(value) => value.fmt(f),
            Self::Float(value) => value.fmt(f),
            Self::Bool(value) => value.fmt(f),
            Self::String(value) => value.fmt(f),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinaryOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

/// Non-control instructions shared by MIR, LIR and opcode.
#[derive(Clone, Debug, PartialEq)]
pub enum Operation<Register> {
    Constant {
        dst: Register,
        value: Value,
    },
    LoadTensor {
        dst: Register,
        payload: TensorPayloadId,
    },
    Copy {
        dst: Register,
        src: Register,
    },
    Binary {
        dst: Register,
        op: BinaryOp,
        left: Register,
        right: Register,
    },
    Negate {
        dst: Register,
        src: Register,
    },
    Call {
        dst: Register,
        function: FunctionId,
        args: Vec<Register>,
    },
    /// Require integer range operands and a nonzero step, even for an empty range.
    CheckRange {
        start: Register,
        end: Register,
        step: Register,
    },
}

impl<R: Copy> Operation<R> {
    /// Preserve the operation while remapping register identities between stages.
    pub fn map_registers<S>(&self, mut map: impl FnMut(R) -> S) -> Operation<S> {
        match self {
            Self::Constant { dst, value } => Operation::Constant {
                dst: map(*dst),
                value: value.clone(),
            },
            Self::LoadTensor { dst, payload } => Operation::LoadTensor {
                dst: map(*dst),
                payload: *payload,
            },
            Self::Copy { dst, src } => Operation::Copy {
                dst: map(*dst),
                src: map(*src),
            },
            Self::Binary {
                dst,
                op,
                left,
                right,
            } => Operation::Binary {
                dst: map(*dst),
                op: *op,
                left: map(*left),
                right: map(*right),
            },
            Self::Negate { dst, src } => Operation::Negate {
                dst: map(*dst),
                src: map(*src),
            },
            Self::Call {
                dst,
                function,
                args,
            } => Operation::Call {
                dst: map(*dst),
                function: *function,
                args: args.iter().copied().map(&mut map).collect(),
            },
            Self::CheckRange { start, end, step } => Operation::CheckRange {
                start: map(*start),
                end: map(*end),
                step: map(*step),
            },
        }
    }
}
