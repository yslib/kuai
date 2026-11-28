//! Built-in compile-time handling of declaration-only host functions.
use crate::diagnostic::{Diagnostic, Severity};
use kuai_ir::function::{ExternalFunction, ValueType};
use std::collections::HashSet;
use syntax::{ast, name::Interner};

pub(crate) fn lower(
    function: &ast::FuncDecl,
    attributes: &[ast::Attribute],
    interner: &Interner,
) -> Result<ExternalFunction, Diagnostic> {
    let error = |message: &str| {
        Diagnostic::error(
            Severity::Error,
            function.proto.name.span.clone(),
            message.into(),
        )
    };
    let [attribute] = attributes else {
        return Err(error(
            "a function declaration requires exactly one @extern attribute",
        ));
    };
    if attribute.name != "extern" {
        return Err(error("unsupported function attribute; expected @extern"));
    }
    if function.body.is_some() {
        return Err(error(
            "an external function must have no body; end its declaration with ';'",
        ));
    }
    if !function.proto.generics.is_empty() {
        return Err(error(
            "external functions do not support generic parameters",
        ));
    }
    let literal = match attribute.args.as_slice() {
        [ast::Argument::Positional(value)] => value,
        [ast::Argument::Named { name, value }] if interner.resolve(&name.id) == "symbol" => value,
        _ => {
            return Err(error(
                "use @extern(\"symbol\") or @extern(symbol=\"symbol\"); ABI options are not supported yet",
            ));
        }
    };
    let ast::Expr::Literal(ast::Literal::String(raw)) = literal else {
        return Err(error("external symbol must be a string literal"));
    };
    let symbol = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .filter(|s| !s.is_empty() && !s.contains(['\\', '\0']))
        .ok_or_else(|| error("external symbol must be nonempty and contain no escapes or NUL"))?;
    let mut names = HashSet::new();
    let mut parameters = Vec::new();
    for parameter in &function.proto.params {
        if !names.insert(parameter.name.id) {
            return Err(error("duplicate external parameter name"));
        }
        if parameter.default_value.is_some() {
            return Err(error("external parameters do not support default values"));
        }
        parameters.push(
            value_type(&parameter.ty, interner)
                .ok_or_else(|| error("unsupported external parameter type"))?,
        );
    }
    let result = match &function.proto.return_type {
        None => ValueType::Unit,
        Some(ty) => {
            value_type(ty, interner).ok_or_else(|| error("unsupported external return type"))?
        }
    };
    Ok(ExternalFunction {
        symbol: symbol.into(),
        parameters,
        result,
    })
}

fn value_type(ty: &ast::TypeExpr, interner: &Interner) -> Option<ValueType> {
    match ty {
        ast::TypeExpr::Primitive(ast::PrimitiveType::Bool) => Some(ValueType::Bool),
        ast::TypeExpr::Primitive(ast::PrimitiveType::I64) => Some(ValueType::Int),
        ast::TypeExpr::Primitive(ast::PrimitiveType::F64) => Some(ValueType::Float),
        ast::TypeExpr::Named { name, generics } if generics.is_empty() => {
            match interner.resolve(&name.id) {
                "Any" => Some(ValueType::Any),
                "Unit" => Some(ValueType::Unit),
                "String" => Some(ValueType::String),
                _ => None,
            }
        }
        _ => None,
    }
}
