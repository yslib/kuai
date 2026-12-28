//! Resolve script locals, collect semantic diagnostics, and build structured HIR.
use crate::diagnostic::{CompileResult, Diagnostic, Severity};
use crate::symbol::{Symbol, SymbolTable};
use kuai_ir::function::FunctionId;
use kuai_ir::global::{GlobalId, Import};
use kuai_ir::tensor::{TensorData, TensorPayload};
use kuai_ir::{BinaryOp, Constant, hir};
use std::collections::HashMap;
use syntax::ast;
use syntax::name::{Interner, NameId};

/// Semantic errors are collected in one pass; erroneous HIR never leaves this stage.
pub fn lower(module: &ast::Module, interner: &Interner) -> CompileResult<hir::Program> {
    lower_in(module, interner, None)
}

pub(crate) fn lower_in(
    module: &ast::Module,
    interner: &Interner,
    symbols: Option<&SymbolTable>,
) -> CompileResult<hir::Program> {
    let mut program = hir::Program::default();
    let body = program.body;
    let mut lowerer = Lowerer {
        builder: hir::Builder::new(&mut program),
        interner,
        symbols,
        imports: HashMap::new(),
        scopes: vec![Scope::new()],
        loop_depth: 0,
        diagnostics: Vec::new(),
    };
    if let Some(header) = &module.file_env {
        lowerer.error(&header.span, "file environments are not supported yet");
    }
    // Externals are visible throughout the script, including before their declaration.
    for stmt in &module.stmts {
        if let ast::StmtImpl::Function(function) = &stmt.stmt {
            let name = &function.proto.name;
            if function.body.is_some()
                && !stmt
                    .attributes
                    .iter()
                    .any(|attr| matches!(attr.name.as_str(), "extern" | "intrinsic"))
            {
                lowerer.error(&name.span, "user-defined functions are not supported yet");
                lowerer.declare(name, DeclarationKind::Invalid);
                continue;
            }
            let declaration = crate::attr::external::lower(function, &stmt.attributes, interner);
            lowerer.diagnostics.extend(declaration.diagnostics);
            let kind = match declaration.output {
                Some(declaration) => {
                    let text = interner.resolve(&name.id);
                    if let Some(old) = symbols.and_then(|symbols| symbols.lookup(text))
                        && !matches!(old, Symbol::External(previous) if previous == &declaration)
                    {
                        lowerer.error(&name.span, format!("conflicting declaration '{text}'"));
                    }
                    let arity = declaration.parameters.len();
                    let id = lowerer.builder.external(declaration);
                    if symbols.is_some() {
                        lowerer.builder.declare_external(text, id);
                    }
                    DeclarationKind::Function { id, arity }
                }
                None => DeclarationKind::Invalid,
            };
            lowerer.declare(name, kind);
        }
    }
    for stmt in &module.stmts {
        if !matches!(stmt.stmt, ast::StmtImpl::Function(_)) {
            lowerer.append(stmt, body);
        }
    }
    if let Some(tail) = &module.tail
        && let Some(value) = lowerer.expression(&tail.expr, &tail.span)
    {
        lowerer.builder.append(body, hir::Statement::Return(value));
    }
    let diagnostics = lowerer.diagnostics;
    if diagnostics.is_empty() {
        CompileResult::ok(program)
    } else {
        CompileResult::err(diagnostics)
    }
}

struct Lowerer<'a, 'ir> {
    builder: hir::Builder<'ir>,
    interner: &'a Interner,
    symbols: Option<&'a SymbolTable>,
    imports: HashMap<NameId, DeclarationKind>,
    scopes: Vec<Scope>,
    loop_depth: usize,
    diagnostics: Vec<Diagnostic>,
}

type Scope = HashMap<NameId, Declaration>;

struct Declaration {
    kind: DeclarationKind,
    span: ast::Span,
}

#[derive(Clone, Copy)]
enum Variable {
    Local(hir::LocalId),
    Global(GlobalId),
}

impl Variable {
    fn assign(self, value: hir::ExprId) -> hir::Statement {
        match self {
            Self::Local(local) => hir::Statement::Assign { local, value },
            Self::Global(global) => hir::Statement::StoreGlobal { global, value },
        }
    }
}

#[derive(Clone, Copy)]
enum DeclarationKind {
    Variable(Variable),
    Function { id: FunctionId, arity: usize },
    // The declaration was diagnosed already; uses should not report it as undefined.
    Invalid,
}

impl Lowerer<'_, '_> {
    fn error(&mut self, span: &ast::Span, message: impl Into<String>) {
        self.diagnostics.push(Diagnostic::error(
            Severity::Error,
            span.clone(),
            message.into(),
        ));
    }

    fn lookup(&mut self, name: NameId) -> Option<DeclarationKind> {
        if let Some(declaration) = self.scopes.iter().rev().find_map(|scope| scope.get(&name)) {
            return Some(declaration.kind);
        }
        if let Some(kind) = self.imports.get(&name) {
            return Some(*kind);
        }
        let text = self.interner.resolve(&name);
        let kind = match self.symbols?.lookup(text)? {
            Symbol::Variable => {
                let id = self.builder.global(text);
                self.builder.import(Import::Variable(id));
                DeclarationKind::Variable(Variable::Global(id))
            }
            Symbol::External(decl) => {
                let id = self.builder.external(decl.clone());
                self.builder.import(Import::External {
                    name: text.to_owned(),
                    function: id,
                });
                DeclarationKind::Function {
                    arity: decl.parameters.len(),
                    id,
                }
            }
        };
        self.imports.insert(name, kind);
        Some(kind)
    }

    fn new_variable(&mut self, name: &ast::Ident) -> Option<Variable> {
        if self.symbols.is_none() || self.scopes.len() != 1 {
            return Some(Variable::Local(self.builder.local()));
        }
        // The initializer has already resolved its inputs. A fresh `let x = 7`
        // needs no previous x, while `let x = x` reuses the imported slot.
        if self.scopes[0].contains_key(&name.id) {
            return None; // declare() reports duplicates with both source locations.
        }
        if let Some(DeclarationKind::Variable(var)) = self.imports.get(&name.id) {
            return Some(*var);
        }
        let text = self.interner.resolve(&name.id);
        if matches!(self.symbols?.lookup(text), Some(Symbol::External(_))) {
            self.error(&name.span, format!("conflicting declaration '{text}'"));
            return None;
        }
        Some(Variable::Global(self.builder.global(text)))
    }

    fn resolve(&mut self, name: &ast::Ident) -> Option<Variable> {
        match self.lookup(name.id) {
            Some(DeclarationKind::Variable(var)) => Some(var),
            Some(DeclarationKind::Invalid) => None,
            Some(DeclarationKind::Function { .. }) => {
                self.error(&name.span, "a function can only be used as a call target");
                None
            }
            None => {
                self.error(
                    &name.span,
                    format!("undefined variable '{}'", self.interner.resolve(&name.id)),
                );
                None
            }
        }
    }

    fn declare(&mut self, name: &ast::Ident, kind: DeclarationKind) -> bool {
        let scope = self.scopes.last_mut().unwrap();
        if let Some(previous) = scope.get(&name.id) {
            self.diagnostics.push(
                Diagnostic::error(
                    Severity::Error,
                    name.span.clone(),
                    format!(
                        "duplicate declaration '{}'",
                        self.interner.resolve(&name.id)
                    ),
                )
                .with_related(previous.span.clone(), "also declared here"),
            );
            return false;
        }
        scope.insert(
            name.id,
            Declaration {
                kind,
                span: name.span.clone(),
            },
        );
        true
    }

    fn append(&mut self, stmt: &ast::Stmt, block: hir::BlockId) {
        if let Some(statement) = self.statement(stmt) {
            self.builder.append(block, statement);
        }
    }

    fn statements(&mut self, source: &ast::Block, block: hir::BlockId) {
        for stmt in &source.stmts {
            self.append(stmt, block);
        }
        if let Some(tail) = &source.tail {
            self.error(&tail.span, "block tails are not supported yet");
        }
    }

    fn block(&mut self, block: &ast::Block) -> hir::BlockId {
        let id = self.builder.block();
        self.scopes.push(Scope::new());
        self.statements(block, id);
        self.scopes.pop();
        id
    }

    fn statement(&mut self, stmt: &ast::Stmt) -> Option<hir::Statement> {
        use ast::StmtImpl as S;
        use hir::Statement as H;
        let errors_before = self.diagnostics.len();
        for attribute in &stmt.attributes {
            self.error(&attribute.span, "attributes are not supported yet");
        }
        let span = &stmt.span;
        Some(match &stmt.stmt {
            S::VarDecl(decl) => {
                if decl.ty.is_some() {
                    self.error(span, "type annotations are not supported yet");
                }
                let value = match &decl.init {
                    Some(init) => self.expression(init, span),
                    None => {
                        self.error(&decl.name.span, "a variable requires an initializer");
                        None
                    }
                };
                // Introduce the name after its initializer, even if that initializer failed.
                let local = if value.is_some() && self.diagnostics.len() == errors_before {
                    self.new_variable(&decl.name)
                } else {
                    None
                };
                let kind = local.map_or(DeclarationKind::Invalid, DeclarationKind::Variable);
                if !self.declare(&decl.name, kind) {
                    return None;
                }
                local?.assign(value?)
            }
            S::Assignment { target, value, .. } => {
                let local = match target {
                    ast::Expr::Variable(name) => self.resolve(name),
                    _ => {
                        self.error(span, "only local variables can be assigned");
                        None
                    }
                };
                let value = self.expression(value, span);
                local?.assign(value?)
            }
            S::If {
                condtion,
                then_branch,
                else_branch,
            } => {
                let condition = self.expression(condtion, span);
                let then_body = self.block(then_branch);
                let else_body = match else_branch {
                    Some(ast::ElseBranch::Block(block)) => self.block(block),
                    Some(ast::ElseBranch::If(stmt)) => {
                        let block = self.builder.block();
                        self.append(stmt, block);
                        block
                    }
                    None => self.builder.block(),
                };
                H::If {
                    condition: condition?,
                    then_body,
                    else_body,
                }
            }
            S::For {
                var, range, body, ..
            } => {
                // Resolve bounds before introducing the loop variable.
                let start = self.expression(&range.start, span);
                let end = self.expression(&range.end, span);
                let step = match &range.step {
                    Some(expr) => self.expression(expr, span),
                    None => Some(self.builder.constant(Constant::Int(1))),
                };
                self.scopes.push(Scope::new());
                let local = self.builder.local();
                self.declare(var, DeclarationKind::Variable(Variable::Local(local)));
                self.loop_depth += 1;
                let body_id = self.builder.block();
                self.statements(body, body_id);
                self.loop_depth -= 1;
                self.scopes.pop();
                H::For {
                    local,
                    start: start?,
                    end: end?,
                    step: step?,
                    body: body_id,
                }
            }
            S::Break(span) | S::Continue(span) if self.loop_depth == 0 => {
                self.error(span, "loop control is only valid inside a loop");
                return None;
            }
            S::Break(_) => H::Break,
            S::Continue(_) => H::Continue,
            S::Return(Some(expr)) => H::Return(self.expression(expr, span)?),
            S::Return(None) => {
                self.error(span, "returns without a value are not supported yet");
                return None;
            }
            S::Expr(expr) => H::Evaluate(self.expression(expr, span)?),
            S::ShapeLet { .. } => {
                self.error(span, "shape destructuring is not supported yet");
                return None;
            }
            S::Function(_) => {
                self.error(
                    span,
                    "function declarations are only supported at top level",
                );
                return None;
            }
            S::Struct(_) => {
                self.error(span, "struct declarations are not supported yet");
                return None;
            }
            S::Env(_) => {
                self.error(span, "environment declarations are not supported yet");
                return None;
            }
            S::Error { .. } => {
                self.error(span, "cannot lower an invalid statement");
                return None;
            }
        })
    }

    fn expression(&mut self, expr: &ast::Expr, span: &ast::Span) -> Option<hir::ExprId> {
        Some(match expr {
            ast::Expr::Unit(span) => {
                self.error(span, "unit expressions are not supported yet");
                return None;
            }
            ast::Expr::Block(block) => {
                self.error(&block.span, "block expressions are not supported yet");
                return None;
            }
            ast::Expr::Call {
                func,
                generics,
                args,
            } => {
                return self.call(func, generics, args, span);
            }
            ast::Expr::Literal(literal) => {
                let value = match literal {
                    ast::Literal::Int(value) => Constant::Int(*value),
                    ast::Literal::Float(value) => Constant::Float(*value),
                    ast::Literal::Bool(value) => Constant::Bool(*value),
                    ast::Literal::String(value) => Constant::String(self.string(value, span)?),
                };
                self.builder.constant(value)
            }
            ast::Expr::TensorLiteral { rows, span } => self.tensor_literal(rows, span)?,
            ast::Expr::Variable(name) => match self.resolve(name)? {
                Variable::Local(local) => self.builder.read_local(local),
                Variable::Global(global) => self.builder.read_global(global),
            },
            ast::Expr::Negate(value) => {
                let value = self.expression(value, span)?;
                self.builder.negate(value)
            }
            ast::Expr::Not(value) => {
                let value = self.expression(value, span)?;
                self.builder.not(value)
            }
            ast::Expr::Binary { left, op, right } => {
                let op = match op {
                    ast::BinaryOp::Plus => BinaryOp::Add,
                    ast::BinaryOp::Minus => BinaryOp::Subtract,
                    ast::BinaryOp::Star => BinaryOp::Multiply,
                    ast::BinaryOp::Slash => BinaryOp::Divide,
                    ast::BinaryOp::Percent => BinaryOp::Remainder,
                    ast::BinaryOp::Power => BinaryOp::Power,
                    ast::BinaryOp::And => BinaryOp::And,
                    ast::BinaryOp::Or => BinaryOp::Or,
                    ast::BinaryOp::Equal => BinaryOp::Equal,
                    ast::BinaryOp::NotEqual => BinaryOp::NotEqual,
                    ast::BinaryOp::Less => BinaryOp::Less,
                    ast::BinaryOp::LessEqual => BinaryOp::LessEqual,
                    ast::BinaryOp::Greater => BinaryOp::Greater,
                    ast::BinaryOp::GreaterEqual => BinaryOp::GreaterEqual,
                };
                let left = self.expression(left, span);
                let right = self.expression(right, span);
                self.builder.binary(op, left?, right?)
            }
            _ => {
                self.error(span, "this expression is not supported yet");
                return None;
            }
        })
    }

    fn tensor_literal(&mut self, rows: &[Vec<ast::Expr>], span: &ast::Span) -> Option<hir::ExprId> {
        use ast::{Expr, Literal};

        if rows.is_empty() || rows.iter().any(Vec::is_empty) {
            self.error(
                span,
                "tensor literal requires at least one element in each row",
            );
            return None;
        }
        let columns = rows[0].len();
        if rows.iter().any(|row| row.len() != columns) {
            self.error(span, "tensor literal rows must have the same length");
            return None;
        }
        let shape = if rows.len() == 1 {
            vec![columns]
        } else {
            vec![rows.len(), columns]
        };
        // Source elements are written by row. Kurt uploads by column.
        let elements = (0..columns).flat_map(|column| rows.iter().map(move |row| &row[column]));
        let data = match &rows[0][0] {
            Expr::Literal(Literal::Int(_)) => elements
                .map(|element| match element {
                    Expr::Literal(Literal::Int(value)) => Some(*value),
                    _ => None,
                })
                .collect::<Option<_>>()
                .map(TensorData::I64),
            Expr::Literal(Literal::Float(_)) => elements
                .map(|element| match element {
                    Expr::Literal(Literal::Float(value)) => Some(*value),
                    _ => None,
                })
                .collect::<Option<_>>()
                .map(TensorData::F64),
            Expr::Literal(Literal::Bool(_)) => elements
                .map(|element| match element {
                    Expr::Literal(Literal::Bool(value)) => Some(*value),
                    _ => None,
                })
                .collect::<Option<_>>()
                .map(TensorData::Bool),
            _ => None,
        };
        let Some(data) = data else {
            self.error(
                span,
                "tensor elements must be literals of the same type (i64, f64, or bool)",
            );
            return None;
        };
        Some(self.builder.tensor_literal(TensorPayload { shape, data }))
    }

    fn call(
        &mut self,
        target: &ast::Expr,
        generics: &[ast::TypeExpr],
        arguments: &[ast::Argument],
        span: &ast::Span,
    ) -> Option<hir::ExprId> {
        let errors_before = self.diagnostics.len();
        if !generics.is_empty() {
            self.error(span, "external calls do not support type arguments");
        }
        let function = match target {
            ast::Expr::Variable(name) => match self.lookup(name.id) {
                Some(DeclarationKind::Function { id, arity }) => {
                    if arguments.len() != arity {
                        self.error(
                            &name.span,
                            format!("function expects {arity} positional arguments"),
                        );
                    }
                    Some(id)
                }
                Some(DeclarationKind::Variable(_)) => {
                    self.error(&name.span, "call target is a local value, not a function");
                    None
                }
                Some(DeclarationKind::Invalid) => None,
                None => {
                    self.error(
                        &name.span,
                        format!("undefined function '{}'", self.interner.resolve(&name.id)),
                    );
                    None
                }
            },
            _ => {
                self.error(span, "call target must be a declared function name");
                None
            }
        };
        // Collect first so an invalid argument does not skip the remaining arguments.
        let args: Vec<_> = arguments
            .iter()
            .map(|argument| {
                let ast::ArgumentValue::Expr(expr) = &argument.value else {
                    self.error(
                        &argument.span,
                        "external calls require positional arguments",
                    );
                    return None;
                };
                if let Some(name) = &argument.name {
                    self.error(&name.span, "external calls require positional arguments");
                }
                self.expression(expr, &argument.span)
            })
            .collect();
        let args: Option<Vec<_>> = args.into_iter().collect();
        if self.diagnostics.len() != errors_before {
            return None;
        }
        Some(self.builder.call(function?, &args?))
    }

    fn string(&mut self, raw: &str, span: &ast::Span) -> Option<String> {
        let Some(raw) = raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
            self.error(span, "invalid string literal");
            return None;
        };
        let mut chars = raw.chars();
        let mut result = String::new();
        while let Some(ch) = chars.next() {
            result.push(if ch == '\\' {
                match chars.next() {
                    Some('n') => '\n',
                    Some('r') => '\r',
                    Some('t') => '\t',
                    Some('0') => '\0',
                    Some('"') => '"',
                    Some('\\') => '\\',
                    _ => {
                        self.error(span, "unsupported string escape");
                        return None;
                    }
                }
            } else {
                ch
            });
        }
        Some(result)
    }
}
