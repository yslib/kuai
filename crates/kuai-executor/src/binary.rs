//! Adapt binary operations to the script's value rules.
use crate::Value;
use crate::vendor::{Builtins, decode, symbol};
use kuai_ir::BinaryOp;
use kurt::{PrimitiveType, ScalarValue};

pub(crate) fn execute(
    op: BinaryOp,
    left: &Value,
    right: &Value,
    builtins: Option<&mut Builtins<'_>>,
) -> Result<Value, String> {
    if op == BinaryOp::Power {
        return power(left, right, builtins);
    }
    if op == BinaryOp::Remainder && !matches!((left, right), (Value::Int(_), Value::Int(_))) {
        return Err("type error: '%' requires integers".into());
    }
    let logical = matches!(op, BinaryOp::And | BinaryOp::Or);
    if logical && !matches!((left, right), (Value::Bool(_), Value::Bool(_))) {
        return Err("type error: logical operation requires booleans".into());
    }
    let equality = matches!(op, BinaryOp::Equal | BinaryOp::NotEqual);
    let arithmetic = matches!(
        op,
        BinaryOp::Add
            | BinaryOp::Subtract
            | BinaryOp::Multiply
            | BinaryOp::Divide
            | BinaryOp::Remainder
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
                let mut result = builtins.call_binary(op, (*left).into(), (*right).into())?;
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
                return decode(symbol(op), result, expected);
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
                let result = builtins.call_binary(op, (*left).into(), (*right).into())?;
                let expected = if arithmetic {
                    PrimitiveType::F64
                } else {
                    PrimitiveType::Boolean
                };
                return decode(symbol(op), result, expected);
            }
            Ok(match op {
                BinaryOp::Add => Value::Float(left + right),
                BinaryOp::Subtract => Value::Float(left - right),
                BinaryOp::Multiply => Value::Float(left * right),
                BinaryOp::Divide => Value::Float(left / right),
                _ => Value::Bool(compare(op, *left, *right)),
            })
        }
        (Value::Bool(left), Value::Bool(right)) if equality || logical => {
            if let Some(builtins) = builtins {
                let result = builtins.call_binary(op, (*left).into(), (*right).into())?;
                decode(symbol(op), result, PrimitiveType::Boolean)
            } else {
                Ok(Value::Bool(match op {
                    BinaryOp::And => *left && *right,
                    BinaryOp::Or => *left || *right,
                    _ => compare(op, *left, *right),
                }))
            }
        }
        _ if equality => Ok(Value::Bool((left == right) == (op == BinaryOp::Equal))),
        _ => Err(type_error(equality)),
    }
}

fn power(
    left: &Value,
    right: &Value,
    builtins: Option<&mut Builtins<'_>>,
) -> Result<Value, String> {
    // Kurt's pow returns f64 even for integral inputs, including nested powers.
    let number = |value: &Value| match value {
        Value::Int(n) => Ok(*n as f64),
        Value::Float(n) => Ok(*n),
        _ => Err("type error: '**' requires numbers"),
    };
    let (left, right) = (number(left)?, number(right)?);
    if let Some(builtins) = builtins
        && left != f64::MIN
        && right != f64::MIN
    {
        let result = builtins.call_binary(BinaryOp::Power, left.into(), right.into())?;
        return decode(symbol(BinaryOp::Power), result, PrimitiveType::F64);
    }
    Ok(Value::Float(left.powf(right)))
}

fn checked_integer(op: BinaryOp, left: i64, right: i64) -> Result<i64, String> {
    match op {
        BinaryOp::Add => left.checked_add(right),
        BinaryOp::Subtract => left.checked_sub(right),
        BinaryOp::Multiply => left.checked_mul(right),
        BinaryOp::Divide if right == 0 => return Err("division by zero".into()),
        BinaryOp::Divide => left.checked_div(right),
        BinaryOp::Remainder if right == 0 => return Err("remainder by zero".into()),
        BinaryOp::Remainder => left.checked_rem(right),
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
