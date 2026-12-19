use kuai_ir::{Constant, function::ValueType};
use std::fmt;

/// A runtime value held by a register, a session global, or the caller.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Unit,
    Int(i64),
    Float(f64),
    Bool(bool),
    String(String),
}

impl Value {
    pub(crate) fn from_constant(constant: &Constant) -> Self {
        match constant {
            Constant::Unit => Self::Unit,
            Constant::Int(value) => Self::Int(*value),
            Constant::Float(value) => Self::Float(*value),
            Constant::Bool(value) => Self::Bool(*value),
            Constant::String(value) => Self::String(value.clone()),
        }
    }

    pub(crate) fn matches_type(&self, ty: ValueType) -> bool {
        matches!(
            (ty, self),
            (ValueType::Any, _)
                | (ValueType::Unit, Self::Unit)
                | (ValueType::Int, Self::Int(_))
                | (ValueType::Float, Self::Float(_))
                | (ValueType::Bool, Self::Bool(_))
                | (ValueType::String, Self::String(_))
        )
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unit => write!(f, "()"),
            Self::Int(value) => value.fmt(f),
            Self::Float(value) => value.fmt(f),
            Self::Bool(value) => value.fmt(f),
            Self::String(value) => value.fmt(f),
        }
    }
}
