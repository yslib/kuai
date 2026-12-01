//! Bind program declarations to host implementations once, before execution.
use crate::runtime::Runtime;
use kuai_ir::Value;
use kuai_ir::function::{ExternalFunction, ValueType};

type NativeFn = fn(&mut Runtime<'_>, &[Value]) -> Result<Value, String>;

pub(crate) struct BoundFunction<'a> {
    declaration: &'a ExternalFunction,
    target: NativeFn,
}

pub(crate) fn bind(declaration: &ExternalFunction) -> Result<BoundFunction<'_>, String> {
    let target: NativeFn = match declaration.symbol.as_str() {
        "sys_print" => {
            if declaration.parameters != [ValueType::Any] || declaration.result != ValueType::Unit {
                return Err("external signature mismatch: sys_print expects (Any) -> Unit".into());
            }
            print
        }
        symbol => return Err(format!("unknown external symbol '{symbol}'")),
    };
    Ok(BoundFunction {
        declaration,
        target,
    })
}

impl BoundFunction<'_> {
    pub(crate) fn call(&self, runtime: &mut Runtime<'_>, args: &[Value]) -> Result<Value, String> {
        if args.len() != self.declaration.parameters.len()
            || !self
                .declaration
                .parameters
                .iter()
                .zip(args)
                .all(|(ty, value)| ty.accepts(value))
        {
            return Err(format!(
                "arguments do not match external function '{}'",
                self.declaration.symbol
            ));
        }
        let result = (self.target)(runtime, args)?;
        if !self.declaration.result.accepts(&result) {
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
        .write_all(runtime.stdout(), text.as_bytes())
        .map_err(|cause| format!("output failed: {cause}"))?;
    Ok(Value::Unit)
}
