//! Bind external declarations to host functions or vendor builtins before execution.
use crate::Value;
use crate::runtime::Runtime;
use crate::vendor::{Builtins, Unary};
use kuai_ir::function::{ExternalFunction, ValueType};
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

/// Check every signature before acquiring the vendor's single live instance.
/// Returns whether any declaration needs that instance.
pub(crate) fn validate<'a>(
    runtime: &Runtime<'_>,
    declarations: impl Iterator<Item = &'a ExternalFunction>,
) -> Result<bool, String> {
    let mut needs_vendor = false;
    for declaration in declarations {
        let name = declaration.symbol.as_str();
        if !runtime.allows_external(name) {
            return Err(format!("external symbol '{name}' is not allowed"));
        }
        let (result, label) = match name {
            "sys_print" => (ValueType::Unit, "Unit"),
            _ => {
                needs_vendor = true;
                Unary::signature(name)?
            }
        };
        if declaration.parameters != [ValueType::Any] || declaration.result != result {
            return Err(format!(
                "external signature mismatch: {name} expects (Any) -> {label}"
            ));
        }
    }
    Ok(needs_vendor)
}

pub(crate) fn bind<'a>(
    declaration: &'a ExternalFunction,
    instance: Option<&'a KuInstance>,
) -> Result<BoundFunction<'a>, String> {
    let target = match declaration.symbol.as_str() {
        "sys_print" => Target::Host(print),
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
                "arguments do not match external function '{}'",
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
                "result does not match external function '{}'",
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
