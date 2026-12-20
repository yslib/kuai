//! Bind external declarations to host functions or vendor builtins before execution.
use crate::Value;
use crate::runtime::Runtime;
use crate::vendor::{Builtins, Unary};
use kuai_ir::function::{ExternalFunction, FunctionKind, ValueType};
use kurt::KuInstance;

type NativeFn = fn(&mut Runtime<'_>, &[Value]) -> Result<Value, String>;

pub(crate) struct BoundFunction<'a> {
    declaration: &'a ExternalFunction,
    target: Target<'a>,
}

enum Target<'a> {
    Host(NativeFn),
    Vendor(Unary<'a>),
}

// @extern is reserved for host-provided symbols. It must never fall back to
// a built-in operation, even when the names and signatures match.
fn intrinsic_id(declaration: &ExternalFunction) -> Result<&str, String> {
    match declaration.kind {
        FunctionKind::Intrinsic => Ok(&declaration.symbol),
        FunctionKind::Extern => Err(format!("unknown external symbol '{}'", declaration.symbol)),
    }
}

/// Check every signature before acquiring the vendor's single live instance.
/// Returns whether any declaration needs that instance.
pub(crate) fn validate<'a>(
    runtime: &Runtime<'_>,
    declarations: impl Iterator<Item = &'a ExternalFunction>,
) -> Result<bool, String> {
    let mut needs_vendor = false;
    for declaration in declarations {
        if !runtime.allows_external(&declaration.symbol) {
            let kind = match declaration.kind {
                FunctionKind::Intrinsic => "intrinsic",
                FunctionKind::Extern => "external symbol",
            };
            return Err(format!("{kind} '{}' is not allowed", declaration.symbol));
        }
        let name = intrinsic_id(declaration)?;
        let (result, label) = match name {
            "print" => (ValueType::Unit, "Unit"),
            _ => {
                needs_vendor = true;
                Unary::signature(name)?
            }
        };
        if declaration.parameters != [ValueType::Any] || declaration.result != result {
            return Err(format!(
                "intrinsic signature mismatch: {name} expects (Any) -> {label}"
            ));
        }
    }
    Ok(needs_vendor)
}

pub(crate) fn bind<'a>(
    declaration: &'a ExternalFunction,
    instance: Option<&'a KuInstance>,
) -> Result<BoundFunction<'a>, String> {
    let target = match intrinsic_id(declaration)? {
        "print" => Target::Host(print),
        name => Target::Vendor(Unary::bind(name, instance)?),
    };
    Ok(BoundFunction {
        declaration,
        target,
    })
}

impl BoundFunction<'_> {
    pub(crate) fn call(
        &self,
        runtime: &mut Runtime<'_>,
        args: &[Value],
        builtins: Option<&mut Builtins<'_>>,
    ) -> Result<Value, String> {
        if args.len() != self.declaration.parameters.len()
            || !self
                .declaration
                .parameters
                .iter()
                .zip(args)
                .all(|(ty, value)| value.matches_type(*ty))
        {
            return Err(format!(
                "arguments do not match intrinsic '{}'",
                self.declaration.symbol
            ));
        }
        let result = match &self.target {
            Target::Host(function) => function(runtime, args)?,
            Target::Vendor(function) => {
                let builtins = builtins.ok_or("missing vendor context")?;
                builtins.call_unary(function, self.declaration, &args[0])?
            }
        };
        if !result.matches_type(self.declaration.result) {
            return Err(format!(
                "result does not match intrinsic '{}'",
                self.declaration.symbol
            ));
        }
        Ok(result)
    }
}

fn print(runtime: &mut Runtime<'_>, args: &[Value]) -> Result<Value, String> {
    let text = format!("{}\n", args[0]);
    runtime
        .write_all(&runtime.stdout(), text.as_bytes())
        .map_err(|cause| format!("output failed: {cause}"))?;
    Ok(Value::Unit)
}
