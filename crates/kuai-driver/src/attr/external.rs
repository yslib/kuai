//! Built-in compile-time handling of declaration-only host functions.
use crate::diagnostic::{CompileResult, Diagnostic, Severity};
use kuai_ir::function::{ExternalFunction, ValueType};
use std::collections::HashMap;
use syntax::{ast, name::Interner};

pub(crate) fn lower(
    function: &ast::FuncDecl,
    attributes: &[ast::Attribute],
    interner: &Interner,
) -> CompileResult<ExternalFunction> {
    let mut diagnostics = Vec::new();
    let symbol = match symbol(attributes, &function.proto.name.span, interner) {
        Ok(symbol) => Some(symbol),
        Err(error) => {
            diagnostics.push(error);
            None
        }
    };
    if let Some(body) = &function.body {
        diagnostics.push(Diagnostic::error(
            Severity::Error,
            body.span.clone(),
            "an external function must have no body; end its declaration with ';'".into(),
        ));
    }
    if !function.proto.generics.is_empty() {
        diagnostics.push(Diagnostic::error(
            Severity::Error,
            function.proto.span.clone(),
            "external functions do not support generic parameters".into(),
        ));
    }
    let mut names: HashMap<_, ast::Span> = HashMap::new();
    let mut parameters = Vec::new();
    for parameter in &function.proto.params {
        let name = &parameter.name;
        if let Some(previous) = names.get(&name.id) {
            diagnostics.push(
                Diagnostic::error(
                    Severity::Error,
                    name.span.clone(),
                    "duplicate external parameter name".into(),
                )
                .with_related(previous.clone(), "first declared here"),
            );
        } else {
            names.insert(name.id, name.span.clone());
        }
        if parameter.default_value.is_some() {
            diagnostics.push(Diagnostic::error(
                Severity::Error,
                parameter.span.clone(),
                "external parameters do not support default values".into(),
            ));
        }
        match value_type(&parameter.ty, interner) {
            Some(ty) => parameters.push(ty),
            None => diagnostics.push(Diagnostic::error(
                Severity::Error,
                parameter.span.clone(),
                "unsupported external parameter type".into(),
            )),
        }
    }
    let result = match &function.proto.return_type {
        None => Some(ValueType::Unit),
        Some(ty) => value_type(ty, interner),
    };
    if result.is_none() {
        diagnostics.push(Diagnostic::error(
            Severity::Error,
            function.proto.span.clone(),
            "unsupported external return type".into(),
        ));
    }
    match (symbol, result) {
        (Some(symbol), Some(result)) if diagnostics.is_empty() => {
            CompileResult::ok(ExternalFunction {
                symbol,
                parameters,
                result,
            })
        }
        _ => CompileResult::err(diagnostics),
    }
}

fn symbol(
    attributes: &[ast::Attribute],
    name_span: &ast::Span,
    interner: &Interner,
) -> Result<String, Diagnostic> {
    let [attribute] = attributes else {
        return Err(Diagnostic::error(
            Severity::Error,
            name_span.clone(),
            "a function declaration requires exactly one @extern attribute".into(),
        ));
    };
    let error =
        |message: &str| Diagnostic::error(Severity::Error, attribute.span.clone(), message.into());
    if attribute.name != "extern" {
        return Err(error("unsupported function attribute; expected @extern"));
    }
    let [arg] = attribute.args.as_slice() else {
        return Err(error(
            "use @extern(\"symbol\") or @extern(symbol=\"symbol\"); ABI options are not supported yet",
        ));
    };
    if let Some(name) = &arg.name
        && interner.resolve(&name.id) != "symbol"
    {
        return Err(error("expected 'symbol' as the @extern argument name"));
    }
    let ast::ArgumentValue::Expr(ast::Expr::Literal(ast::Literal::String(raw))) = &arg.value else {
        return Err(error("external symbol must be a string literal"));
    };
    raw.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .filter(|s| !s.is_empty() && !s.contains(['\\', '\0']))
        .map(str::to_owned)
        .ok_or_else(|| error("external symbol must be nonempty and contain no escapes or NUL"))
}

fn value_type(ty: &ast::TypeExpr, interner: &Interner) -> Option<ValueType> {
    match ty {
        ast::TypeExpr::Primitive(ast::PrimitiveType::Bool, _) => Some(ValueType::Bool),
        ast::TypeExpr::Primitive(ast::PrimitiveType::I64, _) => Some(ValueType::Int),
        ast::TypeExpr::Primitive(ast::PrimitiveType::F64, _) => Some(ValueType::Float),
        ast::TypeExpr::Named { name, generics, .. } if generics.is_empty() => {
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
