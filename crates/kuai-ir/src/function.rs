//! Program-owned external declarations, shared unchanged by the lowering stages.
use crate::storage::Idx;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FunctionId(u32);

impl Idx for FunctionId {
    fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("FunctionId index exceeds u32::MAX"))
    }
    fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueType {
    Any,
    Unit,
    Int,
    Float,
    Bool,
    String,
}

/// An intrinsic ID and a host symbol can have the same spelling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FunctionKind {
    Intrinsic,
    Extern,
}

/// A function whose implementation lives outside the Kuai program.
#[derive(Clone, Debug, PartialEq)]
pub struct ExternalFunction {
    pub kind: FunctionKind,
    pub symbol: String,
    pub parameters: Vec<ValueType>,
    pub result: ValueType,
}
