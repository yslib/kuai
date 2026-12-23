//! Scalar calls on the selected Kurt vendor, sharing one frame per execution.
//! Each call owns its temporary KuArc arguments and decodes the result before
//! returning. Registers and session globals keep ordinary script values.
use crate::Value;
use crate::runtime::Compute;
use kuai_ir::BinaryOp;
use kuai_ir::function::{ExternalFunction, ValueType};
use kurt::{
    KuArc, KuCCall, KuFrameContext, KuInstance, KuObject, KuScalar, PrimitiveType, ScalarValue,
};
use std::collections::{HashMap, hash_map::Entry};

pub(crate) struct Builtins<'i> {
    compute: &'i Compute,
    binary: HashMap<BinaryOp, KuCCall<'i>>,
    context: Option<KuFrameContext<'i>>,
}

impl<'i> Builtins<'i> {
    pub(crate) fn new(compute: &'i Compute) -> Self {
        Self {
            compute,
            binary: HashMap::new(),
            context: None,
        }
    }

    fn frame(&mut self) -> Result<&mut KuFrameContext<'i>, String> {
        if let Some(ref mut context) = self.context {
            return Ok(context);
        }
        let context = self
            .compute
            .instance()?
            .default_device()
            .frame_context()
            .map_err(|cause| format!("could not create builtin context: {cause}"))?;
        Ok(self.context.insert(context))
    }

    pub(crate) fn call_binary(
        &mut self,
        op: BinaryOp,
        left: ScalarValue,
        right: ScalarValue,
    ) -> Result<ScalarValue, String> {
        let function = match self.binary.entry(op) {
            Entry::Occupied(slot) => slot.into_mut(),
            Entry::Vacant(slot) => {
                let name = symbol(op);
                let function =
                    self.compute.instance()?.builtin(name).map_err(|cause| {
                        format!("could not bind binary builtin '{name}': {cause}")
                    })?;
                slot.insert(function)
            }
        }
        .clone();
        let context = self.frame()?;
        let mut invoke = || -> kurt::Result<ScalarValue> {
            let left: KuArc<KuObject<'_>> = KuArc::<KuScalar>::new(left)?.into();
            let right: KuArc<KuObject<'_>> = KuArc::<KuScalar>::new(right)?.into();
            call_scalar(&function, context, &[Some(&left), Some(&right)])
        };
        invoke().map_err(|cause| format!("binary builtin '{}' failed: {cause}", symbol(op)))
    }

    pub(crate) fn call_unary(
        &mut self,
        function: &Unary<'_>,
        declaration: &ExternalFunction,
        input: &Value,
    ) -> Result<Value, String> {
        let name = declaration.symbol.as_str();
        let scalar = match input {
            Value::Int(value) => ScalarValue::from(*value),
            Value::Float(value) => ScalarValue::from(*value),
            Value::Bool(value) if !matches!(name, "abs" | "neg") => ScalarValue::from(*value),
            _ => return Err(format!("invalid argument for '{name}'")),
        };
        let expected = if declaration.result == ValueType::Any {
            scalar.primitive_type()
        } else {
            PrimitiveType::F64
        };
        let context = self.frame()?;
        let mut invoke = || -> kurt::Result<ScalarValue> {
            let input: KuArc<KuObject<'_>> = KuArc::<KuScalar>::new(scalar)?.into();
            call_scalar(&function.0, context, &[Some(&input)])
        };
        let result = invoke().map_err(|cause| format!("unary builtin '{name}' failed: {cause}"))?;
        decode(name, result, expected)
    }
}

fn call_scalar(
    function: &KuCCall<'_>,
    context: &mut KuFrameContext<'_>,
    args: &[Option<&KuObject<'_>>],
) -> kurt::Result<ScalarValue> {
    // SAFETY: only the scalar builtins bound in this module reach this call.
    // Unary calls supply one supported scalar. Binary calls supply two same-kind
    // scalars after the arithmetic checks in binary::execute. The builtins read
    // their inputs synchronously and return one newly owned scalar.
    let outputs = unsafe { function.call_unchecked(context, args, &[]) }?;
    let [Some(output)] = <[_; 1]>::try_from(outputs).map_err(|_| kurt::Error::TypeMismatch)? else {
        return Err(kurt::Error::TypeMismatch);
    };
    Ok(KuArc::<KuScalar>::try_from(output)?.value())
}

pub(crate) struct Unary<'i>(KuCCall<'i>);

impl<'i> Unary<'i> {
    pub(crate) fn signature(name: &str) -> Result<(ValueType, &'static str), String> {
        match name {
            "abs" | "neg" | "not" => Ok((ValueType::Any, "Any")),
            "reciprocal" | "sqrt" | "cbrt" | "exp" | "log" | "sin" | "cos" | "tan" | "asin"
            | "acos" | "atan" | "sinh" | "cosh" | "tanh" | "asinh" | "acosh" | "atanh" => {
                Ok((ValueType::Float, "f64"))
            }
            _ => Err(format!("unknown intrinsic '{name}'")),
        }
    }

    pub(crate) fn bind(name: &str, instance: Option<&'i KuInstance>) -> Result<Self, String> {
        // Keep the allowlist at the FFI boundary even when the caller preflights declarations.
        Self::signature(name)?;
        let instance = instance.ok_or_else(|| format!("'{name}' requires a vendor"))?;
        instance
            .builtin(name)
            .map(Self)
            .map_err(|cause| format!("could not bind unary builtin '{name}': {cause}"))
    }
}

pub(crate) fn symbol(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "add",
        BinaryOp::Subtract => "sub",
        BinaryOp::Multiply => "mul",
        BinaryOp::Divide => "div",
        BinaryOp::Remainder => "mod",
        BinaryOp::Power => "pow",
        BinaryOp::And => "and",
        BinaryOp::Or => "or",
        BinaryOp::Equal => "eq",
        BinaryOp::NotEqual => "ne",
        BinaryOp::Less => "lt",
        BinaryOp::LessEqual => "le",
        BinaryOp::Greater => "gt",
        BinaryOp::GreaterEqual => "ge",
    }
}

pub(crate) fn decode(
    name: &str,
    value: ScalarValue,
    expected: PrimitiveType,
) -> Result<Value, String> {
    match (value, expected) {
        (ScalarValue::I64(value), PrimitiveType::I64) => return Ok(Value::Int(value)),
        (ScalarValue::F64(value), PrimitiveType::F64) => return Ok(Value::Float(value)),
        (ScalarValue::Boolean(value), PrimitiveType::Boolean) => {
            if let Some(value) = value.value() {
                return Ok(Value::Bool(value));
            }
        }
        _ => {}
    }
    Err(format!("builtin '{name}' returned an unexpected scalar"))
}
