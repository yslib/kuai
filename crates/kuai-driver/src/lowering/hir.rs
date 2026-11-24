//! Resolve script locals and retain structured control flow.
use crate::diagnostic::{Diagnostic, Severity};
use kuai_ir::{BinaryOp, Value, hir};
use std::collections::HashMap;
use syntax::ast;
use syntax::name::{Interner, NameId};

type Result<T> = std::result::Result<T, Diagnostic>;

pub fn lower(module: &ast::Module, interner: &Interner) -> Result<hir::Program> {
    let mut program = hir::Program::default();
    let body = program.body;
    let mut lowerer = Lowerer {
        builder: hir::Builder::new(&mut program),
        interner,
        scopes: vec![HashMap::new()],
        loop_depth: 0,
        span: module.span.clone(),
    };
    if !module.top_level_attributes.is_empty() {
        return Err(lowerer.error("attributes are not supported yet"));
    }
    lowerer.statements(&module.stmts, body)?;
    Ok(program)
}

struct Lowerer<'a, 'ir> {
    builder: hir::Builder<'ir>,
    interner: &'a Interner,
    scopes: Vec<HashMap<NameId, hir::LocalId>>,
    loop_depth: usize,
    span: ast::Span,
}

impl Lowerer<'_, '_> {
    fn error(&self, message: impl Into<String>) -> Diagnostic {
        Diagnostic::error(Severity::Error, self.span.clone(), message.into())
    }

    fn lookup(&self, name: NameId) -> Option<hir::LocalId> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(&name).copied())
    }

    fn resolve(&self, name: &ast::Ident) -> Result<hir::LocalId> {
        self.lookup(name.id).ok_or_else(|| {
            Diagnostic::error(
                Severity::Error,
                name.span.clone(),
                format!("undefined variable '{}'", self.interner.resolve(&name.id)),
            )
        })
    }

    fn declare(&mut self, name: &ast::Ident) -> Result<hir::LocalId> {
        let scope = self.scopes.last_mut().unwrap();
        if scope.contains_key(&name.id) {
            return Err(Diagnostic::error(
                Severity::Error,
                name.span.clone(),
                format!("duplicate variable '{}'", self.interner.resolve(&name.id)),
            ));
        }
        let local = self.builder.local();
        scope.insert(name.id, local);
        Ok(local)
    }

    fn statements(&mut self, stmts: &[ast::Stmt], block: hir::BlockId) -> Result<()> {
        for stmt in stmts {
            let statement = self.statement(stmt)?;
            self.builder.append(block, statement);
        }
        Ok(())
    }

    fn block(&mut self, block: &ast::Block) -> Result<hir::BlockId> {
        let id = self.builder.block();
        self.scopes.push(HashMap::new());
        let result = self.statements(&block.stmts, id);
        self.scopes.pop();
        result?;
        Ok(id)
    }

    fn statement(&mut self, stmt: &ast::Stmt) -> Result<hir::Statement> {
        use ast::StmtImpl as S;
        use hir::Statement as H;
        if !stmt.attributes.is_empty() {
            return Err(self.error("attributes are not supported yet"));
        }
        Ok(match &stmt.stmt {
            S::VarDecl(decl) => {
                if decl.ty.is_some() {
                    return Err(self.error("type annotations are not supported yet"));
                }
                let init = decl
                    .init
                    .as_ref()
                    .ok_or_else(|| self.error("a variable requires an initializer"))?;
                let value = self.expression(init)?;
                H::Assign {
                    local: self.declare(&decl.name)?,
                    value,
                }
            }
            S::Assignment {
                target: ast::Expr::Variable(name),
                value,
                ..
            } => H::Assign {
                local: self.resolve(name)?,
                value: self.expression(value)?,
            },
            S::Assignment { .. } => return Err(self.error("only local variables can be assigned")),
            S::If {
                condtion,
                then_branch,
                else_branch,
            } => {
                let condition = self.expression(condtion)?;
                let then_body = self.block(then_branch)?;
                let else_body = match else_branch {
                    Some(ast::ElseBranch::Block(block)) => self.block(block)?,
                    Some(ast::ElseBranch::If(stmt)) => {
                        let block = self.builder.block();
                        let statement = self.statement(stmt)?;
                        self.builder.append(block, statement);
                        block
                    }
                    None => self.builder.block(),
                };
                H::If {
                    condition,
                    then_body,
                    else_body,
                }
            }
            S::For {
                var, range, body, ..
            } => {
                // Resolve bounds before introducing the loop variable.
                let start = self.expression(&range.start)?;
                let end = self.expression(&range.end)?;
                let step = match &range.step {
                    Some(expr) => self.expression(expr)?,
                    None => self.builder.constant(Value::Int(1)),
                };
                self.scopes.push(HashMap::new());
                let local = self.declare(var)?;
                self.loop_depth += 1;
                let body_id = self.builder.block();
                let result = self.statements(&body.stmts, body_id);
                self.loop_depth -= 1;
                self.scopes.pop();
                result?;
                H::For {
                    local,
                    start,
                    end,
                    step,
                    body: body_id,
                }
            }
            S::Break(span) | S::Continue(span) if self.loop_depth == 0 => {
                return Err(Diagnostic::error(
                    Severity::Error,
                    span.clone(),
                    "loop control is only valid inside a loop".into(),
                ));
            }
            S::Break(_) => H::Break,
            S::Continue(_) => H::Continue,
            S::Return(expr) => H::Return(self.expression(expr)?),
            S::Expr(ast::Expr::Call {
                func,
                generics,
                args,
            }) if matches!(func.as_ref(), ast::Expr::Variable(name)
                    if self.interner.resolve(&name.id) == "print" && self.lookup(name.id).is_none()) =>
            {
                if !generics.is_empty() {
                    return Err(self.error("print does not accept type arguments"));
                }
                let [ast::Argument::Positional(expr)] = args.as_slice() else {
                    return Err(self.error("print expects one positional argument"));
                };
                H::Print(self.expression(expr)?)
            }
            S::Expr(expr) => H::Evaluate(self.expression(expr)?),
            S::DimDecl(_) => return Err(self.error("dim declarations are not supported yet")),
            S::Function(_) => return Err(self.error("function declarations are not supported yet")),
            S::Struct(_) => return Err(self.error("struct declarations are not supported yet")),
            S::Import(_) => return Err(self.error("imports are not supported yet")),
            S::Error { .. } => return Err(self.error("cannot lower an invalid statement")),
        })
    }

    fn expression(&mut self, expr: &ast::Expr) -> Result<hir::ExprId> {
        Ok(match expr {
            ast::Expr::Literal(literal) => {
                let value = match literal {
                    ast::Literal::Int(value) => Value::Int(*value),
                    ast::Literal::Float(value) => Value::Float(*value),
                    ast::Literal::Bool(value) => Value::Bool(*value),
                    ast::Literal::String(value) => Value::String(self.string(value)?),
                };
                self.builder.constant(value)
            }
            ast::Expr::Variable(name) => {
                let local = self.resolve(name)?;
                self.builder.read_local(local)
            }
            ast::Expr::Negate(value) => {
                let value = self.expression(value)?;
                self.builder.negate(value)
            }
            ast::Expr::Binary { left, op, right } => {
                let op = match op {
                    ast::BinaryOp::Plus => BinaryOp::Add,
                    ast::BinaryOp::Minus => BinaryOp::Subtract,
                    ast::BinaryOp::Star => BinaryOp::Multiply,
                    ast::BinaryOp::Slash => BinaryOp::Divide,
                    ast::BinaryOp::Equal => BinaryOp::Equal,
                    ast::BinaryOp::NotEqual => BinaryOp::NotEqual,
                    ast::BinaryOp::Less => BinaryOp::Less,
                    ast::BinaryOp::LessEqual => BinaryOp::LessEqual,
                    ast::BinaryOp::Greater => BinaryOp::Greater,
                    ast::BinaryOp::GreaterEqual => BinaryOp::GreaterEqual,
                };
                let left = self.expression(left)?;
                let right = self.expression(right)?;
                self.builder.binary(op, left, right)
            }
            _ => return Err(self.error("this expression is not supported yet")),
        })
    }

    fn string(&self, raw: &str) -> Result<String> {
        let raw = raw
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .ok_or_else(|| self.error("invalid string literal"))?;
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
                    _ => return Err(self.error("unsupported string escape")),
                }
            } else {
                ch
            });
        }
        Ok(result)
    }
}
