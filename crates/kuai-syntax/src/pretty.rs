use crate::ast::*;
use crate::cst::{Element, Node};
use crate::lexer::Token;
use crate::name::Interner;
use pretty::{Arena, DocAllocator, DocBuilder};
use std::fmt::Write;

type Doc<'a> = DocBuilder<'a, Arena<'a>>;

/// Canonical S-expression shared by syntax snapshots, the compiler and editors.
/// The caller owns the final newline. Byte offsets and trivia belong to the CST.
pub fn print_ast(ast: &Module, interner: &Interner) -> String {
    let arena = Arena::new();
    let printer = Printer {
        arena: &arena,
        interner,
    };
    let mut text = String::new();
    printer
        .module(ast)
        .into_doc()
        .render_fmt(80, &mut text)
        .expect("writing to String");
    text
}

struct Printer<'a> {
    arena: &'a Arena<'a>,
    interner: &'a Interner,
}

impl<'a> Printer<'a> {
    fn list(
        &self,
        head: Doc<'a>,
        items: impl IntoIterator<Item = Doc<'a>>,
        separator: Doc<'a>,
    ) -> Doc<'a> {
        let body = self
            .arena
            .concat(items.into_iter().map(|item| separator.clone().append(item)));
        self.arena
            .text("(")
            .append(head)
            .append(body.nest(2))
            .append(")")
    }

    fn form(&self, tag: &'static str, args: impl IntoIterator<Item = Doc<'a>>) -> Doc<'a> {
        self.list(self.arena.text(tag), args, self.arena.line())
            .group()
    }

    fn named(
        &self,
        tag: &'static str,
        name: Doc<'a>,
        args: impl IntoIterator<Item = Doc<'a>>,
    ) -> Doc<'a> {
        let head = self.arena.text(tag).append(" ").append(name);
        self.list(head, args, self.arena.line()).group()
    }

    // Keep siblings on separate lines so editing one doesn't reflow its neighbors.
    fn section(&self, tag: &'static str, items: Vec<Doc<'a>>) -> Doc<'a> {
        if items.len() < 2 {
            self.form(tag, items)
        } else {
            self.list(self.arena.text(tag), items, self.arena.hardline())
        }
    }

    fn error(&self, kind: &'static str) -> Doc<'a> {
        self.form("error", [self.arena.text(kind)])
    }

    fn ident(&self, id: &Ident) -> Doc<'a> {
        let name = self.interner.resolve(&id.id);
        if name == ERROR_IDENT_NAME {
            self.error("ident")
        } else {
            self.arena.text(name)
        }
    }

    fn path(&self, path: &Path) -> Doc<'a> {
        self.form(
            "path",
            path.segments.iter().map(|segment| self.ident(segment)),
        )
    }

    fn env_path(&self, env: &EnvExpr) -> Doc<'a> {
        let EnvExpr::Path(path) = env;
        self.path(path)
    }

    fn arg(&self, arg: &Argument) -> Doc<'a> {
        let value = match &arg.value {
            ArgumentValue::Expr(x) => self.expr(x),
            ArgumentValue::Attribute(x) => self.attr(x),
        };
        match &arg.name {
            Some(name) => self.named("arg", self.ident(name), [value]),
            None => value,
        }
    }

    fn attr(&self, attr: &Attribute) -> Doc<'a> {
        let args = attr
            .args_span
            .as_ref()
            .map(|_| self.form("args", attr.args.iter().map(|arg| self.arg(arg))));
        self.named("attr", self.path(&attr.path), args)
    }

    fn attrs(&self, items: &[Attribute]) -> Option<Doc<'a>> {
        if items.is_empty() {
            return None;
        }
        let groups = items.chunk_by(|a, b| a.group_span.is_some() && a.group_span == b.group_span);
        Some(self.form(
            "attrs",
            groups.map(|group| {
                if group[0].group_span.is_some() {
                    self.form("group", group.iter().map(|a| self.attr(a)))
                } else {
                    self.attr(&group[0])
                }
            }),
        ))
    }

    fn literal(&self, literal: &Literal) -> Doc<'a> {
        match literal {
            Literal::Int(value) => self.arena.as_string(*value),
            Literal::Bool(value) => self.arena.as_string(*value),
            Literal::Float(value) if !value.is_finite() => {
                self.form("float", [self.arena.as_string(*value)])
            }
            Literal::Float(value) if value.fract() == 0.0 => self.arena.text(format!("{value}.0")),
            Literal::Float(value) => self.arena.as_string(*value),
            Literal::String(raw) => self.arena.text(string_token(raw)),
        }
    }

    fn expr(&self, expr: &Expr) -> Doc<'a> {
        match expr {
            Expr::Unit(_) => self.form("unit", []),
            Expr::Block(block) => self.block(block),
            Expr::Literal(literal) => self.literal(literal),
            Expr::Variable(name) => self.ident(name),
            Expr::Negate(e) => self.form("-", [self.expr(e)]),
            Expr::ShapeOf(e) => self.form("shape-of", [self.expr(e)]),
            Expr::Not(e) => self.form("!", [self.expr(e)]),
            Expr::Binary { left, op, right } => {
                self.form(op.symbol(), [self.expr(left), self.expr(right)])
            }
            Expr::Conditional(cond) => self.form(
                "if-expr",
                [
                    self.expr(&cond.condition),
                    self.expr(&cond.then_value),
                    self.expr(&cond.else_value),
                ],
            ),
            Expr::MemberAccess { target, member } => {
                self.form("member", [self.expr(target), self.ident(member)])
            }
            Expr::NamespaceAccess { namespace, member } => {
                self.form("namespace", [self.expr(namespace), self.ident(member)])
            }
            Expr::Index { target, indices } => self.form(
                "index",
                std::iter::once(self.expr(target))
                    .chain(indices.iter().map(|index| self.expr(index))),
            ),
            Expr::TensorLiteral { rows, .. } => self.form(
                "tensor",
                rows.iter()
                    .map(|row| self.form("row", row.iter().map(|e| self.expr(e)))),
            ),
            Expr::Tuple(items) => self.form("tuple", items.iter().map(|e| self.expr(e))),
            Expr::Range(range) => self.range(range),
            Expr::Generator(e) => self.qualified("generator", e),
            Expr::Comprehension(e) => self.qualified("comprehension", e),
            Expr::Call {
                func,
                generics,
                args,
            } => {
                let mut items = vec![self.expr(func)];
                if !generics.is_empty() {
                    items.push(self.form("type-args", generics.iter().map(|ty| self.ty(ty))));
                }
                items.extend(args.iter().map(|arg| self.arg(arg)));
                self.form("call", items)
            }
            Expr::Error(_) => self.error("expr"),
        }
    }

    fn range(&self, range: &Range) -> Doc<'a> {
        let mut parts = vec![self.expr(&range.start), self.expr(&range.end)];
        if let Some(step) = &range.step {
            parts.push(self.form("step", [self.expr(step)]));
        }
        self.form("range", parts)
    }

    fn shape_pattern(&self, pattern: &ShapePattern) -> Doc<'a> {
        self.form(
            "shape-pattern",
            pattern.slots.iter().map(|slot| match slot {
                ShapeSlot::Name(name) => self.ident(name),
                ShapeSlot::Hole(_) => self.form("hole", []),
                ShapeSlot::Rest { name, .. } => self.form("rest", [self.ident(name)]),
                ShapeSlot::Error(_) => self.error("shape-slot"),
            }),
        )
    }

    fn pattern(&self, pattern: &Pattern) -> Doc<'a> {
        match pattern {
            Pattern::Shape(pattern) => self.shape_pattern(pattern),
            Pattern::Name(name) => self.ident(name),
            Pattern::Tuple(items) => {
                self.form("tuple", items.iter().map(|pattern| self.pattern(pattern)))
            }
        }
    }

    fn qualified(&self, tag: &'static str, expr: &QualifiedExpr) -> Doc<'a> {
        let qualifiers = expr.qualifiers.iter().map(|qualifier| match qualifier {
            Qualifier::Bind { pattern, source } => {
                self.form("in", [self.pattern(pattern), self.expr(source)])
            }
            Qualifier::Let { pattern, value } => {
                self.form("let", [self.pattern(pattern), self.expr(value)])
            }
            Qualifier::Filter(e) => self.form("filter", [self.expr(e)]),
            Qualifier::Error(_) => self.error("qualifier"),
        });
        self.form(
            tag,
            std::iter::once(self.expr(&expr.body)).chain(qualifiers),
        )
    }

    fn dim(&self, expr: &DimExpr) -> Doc<'a> {
        match expr {
            DimExpr::Int(value) => self.arena.as_string(*value),
            DimExpr::Name(name) => self.ident(name),
            DimExpr::Binary { left, op, right } => {
                self.form(op.symbol(), [self.dim(left), self.dim(right)])
            }
            DimExpr::Error(_) => self.error("dim"),
        }
    }

    fn frame(&self, frame: &FramePattern) -> Doc<'a> {
        match frame {
            FramePattern::Wildcard(_) => self.form("wildcard", []),
            FramePattern::Named(name) => self.ident(name),
            FramePattern::Axes(axes) => self.form(
                "axes",
                axes.items.iter().map(|item| match item {
                    Axis::Extent { expr, .. } => self.dim(expr),
                    Axis::Hole(_) => self.form("hole", []),
                    Axis::Splice { name, .. } => self.form("splice", [self.ident(name)]),
                    Axis::Error(_) => self.error("axis"),
                }),
            ),
            FramePattern::Error(_) => self.error("frame"),
        }
    }

    fn ty(&self, ty: &TypeExpr) -> Doc<'a> {
        use PrimitiveType::*;
        match ty {
            TypeExpr::Unit(_) => self.form("unit-type", []),
            TypeExpr::Primitive(primitive, _) => self.arena.text(match primitive {
                Bool => "bool",
                Char => "char",
                I8 => "i8",
                I16 => "i16",
                I32 => "i32",
                I64 => "i64",
                F32 => "f32",
                F64 => "f64",
            }),
            TypeExpr::Named { name, generics, .. } if generics.is_empty() => self.ident(name),
            TypeExpr::Named { name, generics, .. } => self.named(
                "apply-type",
                self.ident(name),
                generics.iter().map(|ty| self.ty(ty)),
            ),
            TypeExpr::Tuple { items, .. } => {
                self.form("tuple-type", items.iter().map(|ty| self.ty(ty)))
            }
            TypeExpr::Comprehension {
                cell,
                frame,
                form: kind,
                ..
            } => {
                let tag = match kind {
                    ComprehensionForm::Materialized => "tensor-type",
                    ComprehensionForm::Generator => "generator-type",
                };
                self.form(tag, [self.ty(cell), self.frame(frame)])
            }
            TypeExpr::Error { .. } => self.error("type"),
        }
    }

    fn generics(&self, items: &[GenericParam]) -> Option<Doc<'a>> {
        if items.is_empty() {
            return None;
        }
        Some(self.form(
            "generics",
            items.iter().map(|param| {
                let mut parts = Vec::new();
                if let Some(bound) = &param.bound {
                    parts.push(self.form("bound", [self.ty(bound)]));
                }
                if let Some(default) = &param.default_type {
                    parts.push(self.form("default", [self.ty(default)]));
                }
                if parts.is_empty() {
                    self.ident(&param.name)
                } else {
                    self.named("generic", self.ident(&param.name), parts)
                }
            }),
        ))
    }

    fn function(&self, function: &FuncDecl) -> Doc<'a> {
        let proto = &function.proto;
        let mut fields = Vec::new();
        fields.extend(self.generics(&proto.generics));
        fields.push(self.form(
            "params",
            proto.params.iter().map(|param| {
                let mut fields = vec![self.ty(&param.ty)];
                if let Some(default) = &param.default_value {
                    fields.push(self.form("default", [self.expr(default)]));
                }
                self.named("param", self.ident(&param.name), fields)
            }),
        ));
        if let Some(ty) = &proto.return_type {
            fields.push(self.form("returns", [self.ty(ty)]));
        }
        if let Some(clause) = &proto.where_clause {
            let constraints = clause
                .constraints
                .iter()
                .map(|constraint| match constraint {
                    DimConstraint::Compare {
                        left, op, right, ..
                    } => self.form(op.symbol(), [self.dim(left), self.dim(right)]),
                    DimConstraint::Error(_) => self.error("constraint"),
                });
            fields.push(self.section("where", constraints.collect()));
        }
        if let Some(body) = &function.body {
            fields.push(self.block(body));
        }
        self.named("func", self.ident(&proto.name), fields)
    }

    fn stmt(&self, stmt: &Stmt) -> Doc<'a> {
        use StmtImpl::*;
        let inner = match &stmt.stmt {
            Env(env) => self.named(
                "env",
                self.ident(&env.name),
                env.members.iter().map(|member| match &member.kind {
                    EnvMemberKind::Spread(path) => self.form("spread", [self.env_path(path)]),
                    EnvMemberKind::Binding { name, source } => self.named(
                        "binding",
                        self.ident(name),
                        source.iter().map(|path| self.path(path)),
                    ),
                }),
            ),
            Function(function) => self.function(function),
            Struct(decl) => {
                let mut fields = Vec::new();
                fields.extend(self.generics(&decl.generics));
                fields.extend(decl.fields.iter().map(|field| {
                    self.named("field", self.ident(&field.name), [self.ty(&field.ty)])
                }));
                self.named("struct", self.ident(&decl.name), fields)
            }
            ShapeLet { pattern, value } => {
                self.form("let", [self.shape_pattern(pattern), self.expr(value)])
            }
            VarDecl(var) => {
                let mut parts = Vec::new();
                if let Some(ty) = &var.ty {
                    parts.push(self.form("type", [self.ty(ty)]));
                }
                if let Some(x) = &var.init {
                    parts.push(self.expr(x));
                }
                self.named("let", self.ident(&var.name), parts)
            }
            Assignment { target, value, .. } => {
                self.form("set", [self.expr(target), self.expr(value)])
            }
            For {
                var, range, body, ..
            } => self.named(
                "for",
                self.ident(var),
                [self.range(range), self.block(body)],
            ),
            If {
                condtion,
                then_branch,
                else_branch,
            } => {
                let mut args = vec![self.expr(condtion), self.block(then_branch)];
                if let Some(branch) = else_branch {
                    args.push(match branch {
                        ElseBranch::Block(block) => self.block(block),
                        ElseBranch::If(stmt) => self.stmt(stmt),
                    });
                }
                self.form("if", args)
            }
            Break(_) => self.form("break", []),
            Continue(_) => self.form("continue", []),
            Return(value) => self.form("return", value.iter().map(|x| self.expr(x))),
            Expr(x) => self.form(
                if stmt.semicolon.is_some() {
                    "semi"
                } else {
                    "stmt"
                },
                [self.expr(x)],
            ),
            Error { .. } => self.error("stmt"),
        };
        match self.attrs(&stmt.attributes) {
            None => inner,
            Some(attrs) => self.form("attributed", [attrs, inner]),
        }
    }

    fn body(
        &self,
        header: Option<Doc<'a>>,
        stmts: &[Stmt],
        tail: Option<&BlockTail>,
    ) -> Vec<Doc<'a>> {
        let mut docs: Vec<_> = header.into_iter().collect();
        docs.extend(stmts.iter().map(|stmt| self.stmt(stmt)));
        if let Some(tail) = tail {
            docs.push(self.form("tail", [self.expr(&tail.expr)]));
        }
        docs
    }

    fn block(&self, block: &Block) -> Doc<'a> {
        let children = self.body(
            self.attrs(&block.attributes),
            &block.stmts,
            block.tail.as_deref(),
        );
        self.section("block", children)
    }

    fn module(&self, module: &Module) -> Doc<'a> {
        let env = module.file_env.as_ref().map(|header| {
            self.form(
                "file-env",
                header.entries.iter().map(|entry| self.env_path(entry)),
            )
        });
        let children = self.body(env, &module.stmts, module.tail.as_deref());
        self.section("module", children)
    }
}

// The AST keeps the source token, including quotes. Escape its contents
// once, leaving interpretation of Kuai escape sequences to semantic lowering.
fn string_token(raw: &str) -> String {
    let body = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .expect("string token includes both quotes");
    let mut s = String::from("\"");
    for c in body.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '\t' => s.push_str("\\t"),
            c if c.is_control() => write!(s, "\\u{:04x}", c as u32).unwrap(),
            c => s.push(c),
        }
    }
    s.push('"');
    s
}

/// Show grammar nodes and token spellings with absolute UTF-8 byte offsets.
/// Use an explicit stack for long chains of left-associative operators.
pub fn print_cst(root: Node<'_>) -> String {
    let mut out = format!("{:?}@{:?}\n", root.kind(), root.span());
    let mut stack = vec![root.elements()];
    while let Some(children) = stack.last_mut() {
        let next = children.next();
        let indent = stack.len() * 2;
        match next {
            Some(Element::Node(node)) => {
                writeln!(out, "{:indent$}{:?}@{:?}", "", node.kind(), node.span()).unwrap();
                stack.push(node.elements());
            }
            Some(Element::Token(token)) if token.kind() != Token::Whitespace => {
                writeln!(
                    out,
                    "{:indent$}{:?}@{:?} {:?}",
                    "",
                    token.kind(),
                    token.span(),
                    token.text()
                )
                .unwrap();
            }
            Some(Element::Token(_)) => {}
            None => {
                stack.pop();
            }
        }
    }
    out
}
