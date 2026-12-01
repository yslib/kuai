//! Bind vendor scalar operations and adapt them to the script's value rules.
use kuai_ir::{BinaryOp, Value};
use kurt::{
    KuArc, KuCCall, KuFrameContext, KuInstance, KuObject, KuScalar, PrimitiveType, ScalarValue,
};
use std::collections::{HashMap, hash_map::Entry};

pub(crate) struct Builtins<'i> {
    functions: HashMap<BinaryOp, KuCCall<'i>>,
    context: KuFrameContext<'i>,
}

impl<'i> Builtins<'i> {
    pub(crate) fn bind(
        instance: &'i KuInstance,
        operations: impl Iterator<Item = BinaryOp>,
    ) -> Result<Self, String> {
        let mut functions = HashMap::new();
        for op in operations {
            if let Entry::Vacant(slot) = functions.entry(op) {
                let name = symbol(op);
                slot.insert(
                    instance.builtin(name).map_err(|cause| {
                        format!("could not bind binary builtin '{name}': {cause}")
                    })?,
                );
            }
        }
        let context = instance
            .default_device()
            .frame_context()
            .map_err(|cause| format!("could not create binary builtin context: {cause}"))?;
        Ok(Self { functions, context })
    }

    fn call(
        &mut self,
        op: BinaryOp,
        left: ScalarValue,
        right: ScalarValue,
    ) -> Result<ScalarValue, String> {
        let mut invoke = || -> kurt::Result<ScalarValue> {
            let left: KuArc<KuObject<'_>> = KuArc::<KuScalar>::new(left)?.into();
            let right: KuArc<KuObject<'_>> = KuArc::<KuScalar>::new(right)?.into();
            // SAFETY: the bound symbol matches a built-in scalar binary operation. Both
            // arguments are initialized same-kind scalars, and checks in execute exclude
            // integer overflow and invalid division. These builtins read their inputs
            // synchronously and return a newly allocated scalar from the same instance.
            let outputs = unsafe {
                self.functions[&op].call_unchecked(
                    &mut self.context,
                    &[Some(&left), Some(&right)],
                    &[],
                )
            }?;
            let [Some(output)] =
                <[_; 1]>::try_from(outputs).map_err(|_| kurt::Error::TypeMismatch)?
            else {
                return Err(kurt::Error::TypeMismatch);
            };
            Ok(KuArc::<KuScalar>::try_from(output)?.value())
        };
        invoke().map_err(|cause| format!("binary builtin '{}' failed: {cause}", symbol(op)))
    }
}

fn symbol(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "add",
        BinaryOp::Subtract => "sub",
        BinaryOp::Multiply => "mul",
        BinaryOp::Divide => "div",
        BinaryOp::Equal => "eq",
        BinaryOp::NotEqual => "ne",
        BinaryOp::Less => "lt",
        BinaryOp::LessEqual => "le",
        BinaryOp::Greater => "gt",
        BinaryOp::GreaterEqual => "ge",
    }
}

pub(crate) fn execute(
    op: BinaryOp,
    left: &Value,
    right: &Value,
    builtins: Option<&mut Builtins<'_>>,
) -> Result<Value, String> {
    let equality = matches!(op, BinaryOp::Equal | BinaryOp::NotEqual);
    let arithmetic = matches!(
        op,
        BinaryOp::Add | BinaryOp::Subtract | BinaryOp::Multiply | BinaryOp::Divide
    );
    if std::mem::discriminant(left) != std::mem::discriminant(right) {
        return Err(type_error(equality));
    }
    match (left, right) {
        (Value::Int(left), Value::Int(right)) => {
            // Integer preflight protects the native operations from signed overflow.
            let checked = if arithmetic {
                Some(checked_integer(op, *left, *right)?)
            } else {
                None
            };
            // Kurt uses the lowest value of each numeric type as a null sentinel.
            if let Some(builtins) = builtins
                && *left != i64::MIN
                && *right != i64::MIN
            {
                let mut result = builtins.call(op, (*left).into(), (*right).into())?;
                if let ScalarValue::I64(quotient) = result
                    && op == BinaryOp::Divide
                {
                    // Vendor division floors, whereas script division truncates toward zero.
                    let correction = (*left < 0) != (*right < 0) && left % right != 0;
                    result = ScalarValue::I64(quotient + i64::from(correction));
                }
                let expected = if arithmetic {
                    PrimitiveType::I64
                } else {
                    PrimitiveType::Boolean
                };
                return decode(op, result, expected);
            }
            if let Some(value) = checked {
                Ok(Value::Int(value))
            } else {
                Ok(Value::Bool(compare(op, *left, *right)))
            }
        }
        (Value::Float(left), Value::Float(right)) => {
            if op == BinaryOp::Divide && *right == 0.0 {
                return Err("division by zero".into());
            }
            // Ordered NaN comparisons use the script's IEEE comparison rules.
            if let Some(builtins) = builtins
                && *left != f64::MIN
                && *right != f64::MIN
                && (arithmetic || (!left.is_nan() && !right.is_nan()))
            {
                let result = builtins.call(op, (*left).into(), (*right).into())?;
                let expected = if arithmetic {
                    PrimitiveType::F64
                } else {
                    PrimitiveType::Boolean
                };
                return decode(op, result, expected);
            }
            Ok(match op {
                BinaryOp::Add => Value::Float(left + right),
                BinaryOp::Subtract => Value::Float(left - right),
                BinaryOp::Multiply => Value::Float(left * right),
                BinaryOp::Divide => Value::Float(left / right),
                _ => Value::Bool(compare(op, *left, *right)),
            })
        }
        (Value::Bool(left), Value::Bool(right)) if equality => {
            if let Some(builtins) = builtins {
                let result = builtins.call(op, (*left).into(), (*right).into())?;
                decode(op, result, PrimitiveType::Boolean)
            } else {
                Ok(Value::Bool(compare(op, *left, *right)))
            }
        }
        _ if equality => Ok(Value::Bool((left == right) == (op == BinaryOp::Equal))),
        _ => Err(type_error(equality)),
    }
}

fn decode(op: BinaryOp, value: ScalarValue, expected: PrimitiveType) -> Result<Value, String> {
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
    Err(format!(
        "binary builtin '{}' returned an unexpected scalar",
        symbol(op)
    ))
}

fn checked_integer(op: BinaryOp, left: i64, right: i64) -> Result<i64, String> {
    match op {
        BinaryOp::Add => left.checked_add(right),
        BinaryOp::Subtract => left.checked_sub(right),
        BinaryOp::Multiply => left.checked_mul(right),
        BinaryOp::Divide if right == 0 => return Err("division by zero".into()),
        BinaryOp::Divide => left.checked_div(right),
        _ => unreachable!("expected an arithmetic operation"),
    }
    .ok_or_else(|| "integer arithmetic overflow".into())
}

fn compare<T: PartialOrd>(op: BinaryOp, left: T, right: T) -> bool {
    match op {
        BinaryOp::Equal => left == right,
        BinaryOp::NotEqual => left != right,
        BinaryOp::Less => left < right,
        BinaryOp::LessEqual => left <= right,
        BinaryOp::Greater => left > right,
        BinaryOp::GreaterEqual => left >= right,
        _ => unreachable!("expected a comparison"),
    }
}

fn type_error(equality: bool) -> String {
    if equality {
        "type error: equality requires operands of the same kind".into()
    } else {
        "type error: operation requires numbers of the same kind".into()
    }
}
