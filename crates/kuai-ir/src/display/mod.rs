//! Textual IR follows program table order. Keep stage-local IDs and omit
//! source paths, addresses and other host-specific details.
mod code;
mod hir;

use crate::function::{ExternalFunction, FunctionId, FunctionKind, ValueType};
use crate::global::{GlobalId, Import};
use crate::storage::{Idx, IndexVec};
use crate::tensor::{TensorData, TensorPayload, TensorPayloadId};
use crate::{BinaryOp, Constant};
use std::fmt::{self, Display, Formatter};

impl Display for Constant {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unit => f.write_str("()"),
            Self::Bool(value) => write!(f, "{value}"),
            Self::Int(value) => write!(f, "{value}"),
            // Preserve 1.0 vs 1 and keep embedded newlines inside the literal.
            Self::Float(value) => write!(f, "{value:?}"),
            Self::String(value) => write!(f, "{value:?}"),
        }
    }
}

impl Display for BinaryOp {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Add => "add",
            Self::Subtract => "sub",
            Self::Multiply => "mul",
            Self::Divide => "div",
            Self::Remainder => "mod",
            Self::Power => "pow",
            Self::And => "and",
            Self::Or => "or",
            Self::Equal => "eq",
            Self::NotEqual => "ne",
            Self::Less => "lt",
            Self::LessEqual => "le",
            Self::Greater => "gt",
            Self::GreaterEqual => "ge",
        })
    }
}

impl Display for ValueType {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Any => "Any",
            Self::Unit => "Unit",
            Self::Int => "i64",
            Self::Float => "f64",
            Self::Bool => "bool",
            Self::String => "String",
        })
    }
}

fn arguments<T: Display>(f: &mut Formatter<'_>, prefix: &str, args: &[T]) -> fmt::Result {
    f.write_str("(")?;
    for (i, arg) in args.iter().enumerate() {
        if i != 0 {
            f.write_str(", ")?;
        }
        write!(f, "{prefix}{arg}")?;
    }
    f.write_str(")")
}

fn tables(
    f: &mut Formatter<'_>,
    functions: &IndexVec<FunctionId, ExternalFunction>,
    tensors: &IndexVec<TensorPayloadId, TensorPayload>,
    globals: &IndexVec<GlobalId, String>,
    imports: &[Import],
    declarations: &[(String, FunctionId)],
) -> fmt::Result {
    for (id, function) in functions.iter_enumerated() {
        let kind = match function.kind {
            FunctionKind::Intrinsic => "intrinsic",
            FunctionKind::Extern => "extern",
        };
        write!(f, "{kind} @{} = {:?}", id.index(), function.symbol)?;
        arguments(f, "", &function.parameters)?;
        writeln!(f, " -> {}", function.result)?;
    }
    for (id, payload) in tensors.iter_enumerated() {
        write!(f, "tensor #{} = ", id.index())?;
        let shape = &payload.shape;
        match &payload.data {
            TensorData::I64(data) => writeln!(f, "i64{shape:?} column_major {data:?}")?,
            TensorData::F64(data) => writeln!(f, "f64{shape:?} column_major {data:?}")?,
            TensorData::Bool(data) => writeln!(f, "bool{shape:?} column_major {data:?}")?,
        }
    }
    for (id, name) in globals.iter_enumerated() {
        writeln!(f, "global ${} = {name:?}", id.index())?;
    }
    for import in imports {
        match import {
            Import::Variable(id) => writeln!(f, "import ${}", id.index())?,
            Import::External { name, function } => {
                writeln!(f, "import {name:?} = @{}", function.index())?
            }
        }
    }
    for (name, function) in declarations {
        writeln!(f, "declare {name:?} = @{}", function.index())?;
    }
    Ok(())
}
