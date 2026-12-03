//! Typed, straight-line scalar expression IR, separate from the host VM.
//! Build with explicit type rules, then lower to a planned device bytecode.
mod bytecode;
mod ir;
mod lower;
mod types;

pub use crate::expr_abi::{Opcode, TypeCode};
pub use bytecode::Bytecode;
pub use ir::{Builder, Node, Operation, ParameterId, Program, Tensor, TensorId, ValueId};
pub use lower::lower;
pub use types::{
    BinaryRule, Conversion, PrecisionPolicy, PrimitiveRules, StorageClass, TypeRegistry, TypeRules,
    UnaryRule,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    UnknownType(TypeCode),
    DuplicateType(TypeCode),
    ReservedType(TypeCode),
    InvalidLayout,
    BadValue(ValueId),
    BadTensor(TensorId),
    UnsupportedOperation(Opcode, TypeCode, Option<TypeCode>),
    UnsupportedConversion(TypeCode, TypeCode),
    LossyImplicitConversion(TypeCode, TypeCode),
    TypeMismatch {
        expected: TypeCode,
        actual: TypeCode,
    },
    WrongRank {
        expected: u32,
        actual: usize,
    },
    WrongWordCount {
        expected: u32,
        actual: usize,
    },
    Limit,
    InvalidBytecode {
        pc: usize,
        reason: &'static str,
    },
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}
