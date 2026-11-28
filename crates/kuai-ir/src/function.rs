//! Program-owned external declarations, shared unchanged by the lowering stages.
use crate::Value;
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

impl ValueType {
    pub fn accepts(self, value: &Value) -> bool {
        matches!(
            (self, value),
            (Self::Any, _)
                | (Self::Unit, Value::Unit)
                | (Self::Int, Value::Int(_))
                | (Self::Float, Value::Float(_))
                | (Self::Bool, Value::Bool(_))
                | (Self::String, Value::String(_))
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExternalFunction {
    pub symbol: String,
    pub parameters: Vec<ValueType>,
    pub result: ValueType,
}
