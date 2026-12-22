use crate::ast::*;
use crate::cst::{Element, Node};
use crate::lexer::Token;
use crate::name::Interner;
use pretty::{Arena, DocAllocator, DocBuilder};
use std::fmt::Write;

pub struct PrintContext<'a> {
    pub interner: &'a Interner,
}

pub trait Pretty {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone;
}

fn wrap_list<'a, 'b, D, T>(
    alloc: &'a D,
    ctx: &PrintContext<'a>,
    open: &'a str,
    items: &'b [T],
    close: &'a str,
) -> DocBuilder<'a, D>
where
    D: DocAllocator<'a>,
    D::Doc: Clone,
    T: Pretty,
{
    if items.is_empty() {
        return alloc.text(format!("{}{}", open, close));
    }
    let inner = alloc.intersperse(
        items.iter().map(|item| item.to_doc(alloc, ctx)),
        alloc.text(", "),
    );
    alloc
        .text(open)
        .append(inner)
        .append(alloc.text(close))
        .group()
}

impl Pretty for PrimitiveType {
    fn to_doc<'a, D>(&self, alloc: &'a D, _ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        match self {
            PrimitiveType::Bool => alloc.text("<bool>"),
            PrimitiveType::Char => alloc.text("<char>"),
            PrimitiveType::I8 => alloc.text("<i8>"),
            PrimitiveType::I16 => alloc.text("<i16>"),
            PrimitiveType::I32 => alloc.text("<i32>"),
            PrimitiveType::I64 => alloc.text("<i64>"),
            PrimitiveType::F32 => alloc.text("<f32>"),
            PrimitiveType::F64 => alloc.text("<f64>"),
        }
    }
}

// display as (type value)
impl Pretty for Literal {
    fn to_doc<'a, D>(&self, alloc: &'a D, _ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        match self {
            Literal::Bool(value) => alloc.text(format!("(<bool> {})", value)),
            Literal::Float(f) => alloc.text(format!("(<f64> {})", f)),
            Literal::Int(i) => alloc.text(format!("(<i64> {})", i)),
            Literal::String(s) => alloc.text(format!("(<str> {:?})", s)),
        }
    }
}

impl Pretty for Ident {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        alloc.text(ctx.interner.resolve(&self.id))
    }
}

impl Pretty for Argument {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        let value = match &self.value {
            ArgumentValue::Expr(expr) => expr.to_doc(alloc, ctx),
            ArgumentValue::Attribute(attr) => attr.to_doc(alloc, ctx),
        };
        match &self.name {
            Some(name) => name
                .to_doc(alloc, ctx)
                .append(alloc.text(" = "))
                .append(value),
            None => value,
        }
    }
}

impl Pretty for Path {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        alloc.intersperse(
            self.segments.iter().map(|seg| seg.to_doc(alloc, ctx)),
            alloc.text("::"),
        )
    }
}

impl Pretty for Attribute {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        let mut doc = self.path.to_doc(alloc, ctx);
        if self.group_span.is_none() {
            doc = alloc.text("@").append(doc);
        }
        if self.args_span.is_some() {
            doc = doc.append(wrap_list(alloc, ctx, "(", &self.args, ")"));
        }
        doc
    }
}

// Groups share a span. A sequence of ungrouped attributes stays separate.
fn attributes_doc<'a, D>(
    alloc: &'a D,
    ctx: &PrintContext<'a>,
    attributes: &[Attribute],
) -> DocBuilder<'a, D>
where
    D: DocAllocator<'a>,
    D::Doc: Clone,
{
    if attributes.is_empty() {
        return alloc.nil();
    }
    let groups = attributes.chunk_by(|a, b| a.group_span.is_some() && a.group_span == b.group_span);
    let docs = groups.map(|group| {
        if group[0].group_span.is_some() {
            wrap_list(alloc, ctx, "@[", group, "]")
        } else {
            group[0].to_doc(alloc, ctx)
        }
    });
    alloc
        .text(" [")
        .append(alloc.intersperse(docs, alloc.text(", ")))
        .append(alloc.text("]"))
}

impl Pretty for EnvExpr {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        match self {
            EnvExpr::Path(path) => path.to_doc(alloc, ctx),
        }
    }
}

impl Pretty for EnvMember {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        match &self.kind {
            EnvMemberKind::Spread(env) => alloc
                .text("(<spread> ")
                .append(env.to_doc(alloc, ctx))
                .append(alloc.text(")")),
            EnvMemberKind::Binding { name, source } => {
                let mut doc = alloc.text("(<binding> ").append(name.to_doc(alloc, ctx));
                if let Some(source) = source {
                    doc = doc
                        .append(alloc.text(" = "))
                        .append(source.to_doc(alloc, ctx));
                }
                doc.append(alloc.text(")"))
            }
        }
    }
}

impl Pretty for BinaryOp {
    fn to_doc<'a, D>(&self, alloc: &'a D, _ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        alloc.text(self.pretty_label())
    }
}

impl Pretty for Expr {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        match &self {
            Expr::Unit(_) => alloc.text("<unit>"),
            Expr::Block(block) => block.to_doc(alloc, ctx),
            Expr::Literal(lit) => lit.to_doc(alloc, ctx),
            Expr::Variable(ident) => ident.to_doc(alloc, ctx),
            Expr::Negate(expr) => alloc
                .text("(<negate> ")
                .append(expr.to_doc(alloc, ctx))
                .append(alloc.text(")"))
                .group(),
            Expr::Binary { left, op, right } => alloc
                .text("(")
                .append(op.to_doc(alloc, ctx))
                .append(alloc.space())
                .append(
                    left.to_doc(alloc, ctx)
                        .append(alloc.text(","))
                        .append(alloc.softline())
                        .append(right.to_doc(alloc, ctx)),
                )
                .append(alloc.text(")"))
                .group(),
            Expr::Conditional(expr) => alloc
                .text("(<conditional> ")
                .append(expr.then_value.to_doc(alloc, ctx))
                .append(alloc.softline())
                .append(alloc.text("if "))
                .append(expr.condition.to_doc(alloc, ctx))
                .append(alloc.softline())
                .append(alloc.text("else "))
                .append(expr.else_value.to_doc(alloc, ctx))
                .append(alloc.text(")"))
                .group(),
            Expr::MemberAccess { target, member } => alloc
                .text("(<dot> ")
                .append(target.to_doc(alloc, ctx))
                .append(alloc.text(", "))
                .append(member.to_doc(alloc, ctx))
                .append(alloc.text(")"))
                .group(),
            Expr::NamespaceAccess { namespace, member } => alloc
                .text("(<::> ")
                .append(namespace.to_doc(alloc, ctx))
                .append(alloc.text(", "))
                .append(member.to_doc(alloc, ctx))
                .append(alloc.text(")"))
                .group(),
            Expr::Index { target, indices } => alloc
                .text("(<index> ")
                .append(target.to_doc(alloc, ctx))
                .append(alloc.space())
                .append(wrap_list(alloc, ctx, "[", indices, "]"))
                .append(alloc.text(")"))
                .group(),
            Expr::TensorLiteral { rows, .. } => {
                if let [row] = rows.as_slice() {
                    wrap_list(alloc, ctx, "[", row, "]")
                } else {
                    alloc
                        .text("[")
                        .append(alloc.intersperse(
                            rows.iter().map(|row| wrap_list(alloc, ctx, "", row, "")),
                            alloc.text(";").append(alloc.line()),
                        ))
                        .append(alloc.text("]"))
                        .group()
                }
            }
            Expr::Tuple(items) => wrap_list(alloc, ctx, "(<tuple> ", items, ")"),
            Expr::Range(range) => range.to_doc(alloc, ctx),
            Expr::Generator(expr) => alloc
                .text("(<generator> ")
                .append(expr.to_doc(alloc, ctx))
                .append(alloc.text(")")),
            Expr::Comprehension(expr) => alloc
                .text("(<comprehension> ")
                .append(expr.to_doc(alloc, ctx))
                .append(alloc.text(")")),
            Expr::Call {
                func,
                generics,
                args,
            } => {
                let mut doc = alloc.text("(<call> ").append(func.to_doc(alloc, ctx));
                if !generics.is_empty() {
                    doc = doc.append(wrap_list(alloc, ctx, " <", generics, ">"));
                }
                doc.append(alloc.space())
                    .append(wrap_list(alloc, ctx, "(", args, ")"))
                    .append(alloc.text(")"))
                    .group()
            }
            Expr::Error(_) => alloc.text("<error>"),
        }
    }
}

impl Pretty for Pattern {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        match self {
            Pattern::Name(name) => name.to_doc(alloc, ctx),
            Pattern::Tuple(items) => wrap_list(alloc, ctx, "(<tuple> ", items, ")"),
        }
    }
}

impl Pretty for Qualifier {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        match self {
            Qualifier::Bind { pattern, source } => alloc
                .text("(<in> ")
                .append(pattern.to_doc(alloc, ctx))
                .append(alloc.space())
                .append(source.to_doc(alloc, ctx))
                .append(alloc.text(")")),
            Qualifier::Let { pattern, value } => alloc
                .text("(<let> ")
                .append(pattern.to_doc(alloc, ctx))
                .append(alloc.text(" = "))
                .append(value.to_doc(alloc, ctx))
                .append(alloc.text(")")),
            Qualifier::Filter(expr) => alloc
                .text("(<filter> ")
                .append(expr.to_doc(alloc, ctx))
                .append(alloc.text(")")),
            Qualifier::Error(_) => alloc.text("<error>"),
        }
    }
}

impl Pretty for QualifiedExpr {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        self.body
            .to_doc(alloc, ctx)
            .append(alloc.text(" | "))
            .append(wrap_list(alloc, ctx, "[", &self.qualifiers, "]"))
            .group()
    }
}

impl Pretty for DimExpr {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        match self {
            DimExpr::Int(value) => Literal::Int(*value).to_doc(alloc, ctx),
            DimExpr::Name(name) => name.to_doc(alloc, ctx),
            DimExpr::Binary { left, op, right } => alloc
                .text("(")
                .append(alloc.text(op.pretty_label()))
                .append(alloc.space())
                .append(
                    left.to_doc(alloc, ctx)
                        .append(alloc.text(","))
                        .append(alloc.softline())
                        .append(right.to_doc(alloc, ctx)),
                )
                .append(alloc.text(")"))
                .group(),
            DimExpr::Error(_) => alloc.text("<error>"),
        }
    }
}

impl Pretty for Axis {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        match self {
            Axis::Extent { expr, .. } => expr.to_doc(alloc, ctx),
            Axis::Hole(_) => alloc.text("_"),
            Axis::Splice { name, .. } => alloc.text("..").append(name.to_doc(alloc, ctx)),
            Axis::Error(_) => alloc.text("<error>"),
        }
    }
}

impl Pretty for Axes {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        wrap_list(alloc, ctx, "[", &self.items, "]")
    }
}

impl Pretty for FramePattern {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        match self {
            FramePattern::Wildcard(_) => alloc.text("_"),
            FramePattern::Named(name) => name.to_doc(alloc, ctx),
            FramePattern::Axes(shape) => shape.to_doc(alloc, ctx),
            FramePattern::Error(_) => alloc.text("<error>"),
        }
    }
}

impl Pretty for TypeExpr {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        match self {
            TypeExpr::Unit(_) => alloc.text("<unit_type>"),
            TypeExpr::Primitive(p, _) => p.to_doc(alloc, ctx),
            TypeExpr::Named { name, generics, .. } => {
                let mut doc = alloc.text("(<type> ").append(name.to_doc(alloc, ctx));
                if !generics.is_empty() {
                    doc = doc.append(wrap_list(alloc, ctx, " <", generics, ">"));
                }
                doc.append(alloc.text(")")).group()
            }
            TypeExpr::Tuple { items, .. } => wrap_list(alloc, ctx, "(<tuple_type> ", items, ")"),
            TypeExpr::Comprehension {
                cell, frame, form, ..
            } => {
                let (tag, separator) = match form {
                    ComprehensionForm::Materialized => ("(<tensor> ", " "),
                    ComprehensionForm::Generator => ("(<generator_type> ", " | "),
                };
                alloc
                    .text(tag)
                    .append(cell.to_doc(alloc, ctx))
                    .append(alloc.text(separator))
                    .append(frame.to_doc(alloc, ctx))
                    .append(alloc.text(")"))
                    .group()
            }
            TypeExpr::Error { .. } => alloc.text("<type_error>"),
        }
    }
}

impl Pretty for Param {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        let mut doc = alloc
            .text("(<param> ")
            .append(self.name.to_doc(alloc, ctx))
            .append(alloc.text(": "))
            .append(self.ty.to_doc(alloc, ctx));

        if let Some(default) = &self.default_value {
            doc = doc
                .append(alloc.text(" = "))
                .append(default.to_doc(alloc, ctx));
        }
        doc.append(alloc.text(")")).group()
    }
}

impl Pretty for GenericParam {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        let mut doc = alloc
            .text("(<generic> ")
            .append(self.name.to_doc(alloc, ctx));
        if let Some(ref bound) = self.bound {
            doc = doc
                .append(alloc.text(": "))
                .append(bound.to_doc(alloc, ctx));
        }
        if let Some(ref default) = self.default_type {
            doc = doc
                .append(alloc.text(" = "))
                .append(default.to_doc(alloc, ctx));
        }
        doc.append(alloc.text(")")).group()
    }
}

impl Pretty for BlockTail {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        alloc
            .text("(<tail> ")
            .append(self.expr.to_doc(alloc, ctx))
            .append(alloc.text(")"))
    }
}

impl Pretty for Block {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        let header = alloc
            .text("(<block>")
            .append(attributes_doc(alloc, ctx, &self.attributes));
        if self.stmts.is_empty() && self.tail.is_none() {
            return header.append(alloc.text(")"));
        }
        let statements = self.stmts.iter().map(|s| s.to_doc(alloc, ctx));
        let tail = self.tail.iter().map(|tail| tail.to_doc(alloc, ctx));
        let body = alloc.intersperse(statements.chain(tail), alloc.hardline());
        header
            .append(alloc.hardline().append(body).nest(2))
            .append(alloc.hardline())
            .append(alloc.text(")"))
            .group()
    }
}

impl Pretty for DimConstraint {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        match self {
            Self::Compare {
                left, op, right, ..
            } => left
                .to_doc(alloc, ctx)
                .append(alloc.space())
                .append(alloc.text(op.symbol()))
                .append(alloc.space())
                .append(right.to_doc(alloc, ctx)),
            Self::Error(_) => alloc.text("<error>"),
        }
    }
}

impl Pretty for FuncProto {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        let mut doc = alloc.text("(<proto> ").append(self.name.to_doc(alloc, ctx));
        if !self.generics.is_empty() {
            doc = doc
                .append(alloc.space())
                .append(wrap_list(alloc, ctx, "<", &self.generics, ">"));
        }
        doc = doc
            .append(alloc.space())
            .append(wrap_list(alloc, ctx, "(", &self.params, ")"));

        if let Some(ref ret) = self.return_type {
            doc = doc
                .append(alloc.text(" -> "))
                .append(ret.to_doc(alloc, ctx));
        }
        if let Some(clause) = &self.where_clause {
            doc = doc.append(wrap_list(
                alloc,
                ctx,
                " (<where> [",
                &clause.constraints,
                "])",
            ));
        }
        doc.append(alloc.text(")")).group()
    }
}

impl Pretty for FuncDecl {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        let mut doc = alloc.text("(<func> ");
        doc = doc.append(self.proto.to_doc(alloc, ctx));

        if let Some(ref body) = self.body {
            doc = doc.append(alloc.space()).append(body.to_doc(alloc, ctx));
        }
        doc.append(alloc.text(")")).group()
    }
}

impl Pretty for FieldDecl {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        alloc
            .text("(<field> ")
            .append(self.name.to_doc(alloc, ctx))
            .append(alloc.text(": "))
            .append(self.ty.to_doc(alloc, ctx))
            .append(alloc.text(")"))
            .group()
    }
}

impl Pretty for StructDecl {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        let fields_doc = alloc.intersperse(
            self.fields.iter().map(|f| f.to_doc(alloc, ctx)),
            alloc.hardline(),
        );

        let mut doc = alloc.text("").append(self.name.to_doc(alloc, ctx));
        if !self.generics.is_empty() {
            doc = doc
                .append(alloc.space())
                .append(wrap_list(alloc, ctx, "<", &self.generics, ">"));
        }
        doc.append(alloc.hardline().append(fields_doc).nest(2))
            .append(alloc.hardline())
            .append(alloc.text(")"))
            .group()
    }
}

impl Pretty for Range {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        let mut doc = alloc
            .text("(<range> ")
            .append(self.start.to_doc(alloc, ctx))
            .append(alloc.text(".."))
            .append(self.end.to_doc(alloc, ctx));

        if let Some(step) = &self.step {
            doc = doc
                .append(alloc.text(" step "))
                .append(step.to_doc(alloc, ctx));
        }
        doc.append(alloc.text(")"))
    }
}

impl Pretty for DimDecl {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        let mut doc = alloc.text("(<dim> ").append(self.name.to_doc(alloc, ctx));
        if let Some(bound) = &self.bound {
            doc = doc
                .append(alloc.text(": "))
                .append(bound.to_doc(alloc, ctx));
        }
        if let Some(val) = &self.value {
            doc = doc.append(alloc.text(" = ")).append(val.to_doc(alloc, ctx));
        }
        doc.append(alloc.text(")"))
    }
}

impl Pretty for ElseBranch {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        match self {
            ElseBranch::Block(b) => b.to_doc(alloc, ctx),
            ElseBranch::If(s) => s.to_doc(alloc, ctx),
        }
    }
}

impl Pretty for Stmt {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        let header = |label: &'static str| {
            alloc
                .text(label)
                .append(attributes_doc(alloc, ctx, &self.attributes))
                .append(alloc.space())
        };
        let simple = match &self.stmt {
            StmtImpl::Env(env) => {
                return header("(<env>")
                    .append(env.name.to_doc(alloc, ctx))
                    .append(alloc.space())
                    .append(wrap_list(alloc, ctx, "[", &env.members, "]"))
                    .append(alloc.text(")"))
                    .group();
            }
            StmtImpl::Function(f) => {
                let mut doc = header("(<func>").append(f.proto.to_doc(alloc, ctx));
                if let Some(ref body) = f.body {
                    doc = doc.append(alloc.space()).append(body.to_doc(alloc, ctx));
                }
                return doc.append(alloc.text(")")).group();
            }
            StmtImpl::Struct(s) => return header("(<struct>").append(s.to_doc(alloc, ctx)),
            StmtImpl::Expr(Expr::Block(block)) if self.semicolon.is_some() => {
                block.to_doc(alloc, ctx).append(alloc.text(";"))
            }
            StmtImpl::Expr(expr) => expr.to_doc(alloc, ctx),
            StmtImpl::Return(None) => alloc.text("<return>"),
            StmtImpl::Return(Some(expr)) => alloc
                .text("(<return> ")
                .append(expr.to_doc(alloc, ctx))
                .append(alloc.text(")"))
                .group(),
            StmtImpl::DimDecl(decls) => wrap_list(alloc, ctx, "(<dim_group> ", decls, ")"),
            StmtImpl::VarDecl(VarDecl { name, ty, init, .. }) => {
                let mut doc = alloc.text("(<let> ").append(name.to_doc(alloc, ctx));
                if let Some(ty) = ty {
                    doc = doc.append(alloc.text(": ")).append(ty.to_doc(alloc, ctx));
                }
                if let Some(init) = init {
                    doc = doc
                        .append(alloc.text(" = "))
                        .append(init.to_doc(alloc, ctx));
                }
                doc.append(alloc.text(")")).group()
            }
            StmtImpl::Assignment { target, value, .. } => alloc
                .text("(<set> ")
                .append(target.to_doc(alloc, ctx))
                .append(alloc.text(" = "))
                .append(value.to_doc(alloc, ctx))
                .append(alloc.text(")"))
                .group(),
            StmtImpl::If {
                condtion,
                then_branch,
                else_branch,
                ..
            } => {
                let mut doc = header("(<if>")
                    .append(condtion.to_doc(alloc, ctx))
                    .append(alloc.space())
                    .append(then_branch.to_doc(alloc, ctx));
                if let Some(eb) = else_branch {
                    doc = doc.append(alloc.space()).append(eb.to_doc(alloc, ctx));
                }
                return doc.append(alloc.text(")")).group();
            }
            StmtImpl::For {
                var, range, body, ..
            } => {
                return header("(<for>")
                    .append(var.to_doc(alloc, ctx))
                    .append(alloc.space())
                    .append(range.to_doc(alloc, ctx))
                    .append(alloc.space())
                    .append(body.to_doc(alloc, ctx))
                    .append(alloc.text(")"))
                    .group();
            }
            StmtImpl::Break(_) => alloc.text("<break>"),
            StmtImpl::Continue(_) => alloc.text("<continue>"),
            StmtImpl::Error { .. } => alloc.text("<stmt_error>"),
        };
        if self.attributes.is_empty() {
            simple
        } else {
            header("(<attributed>")
                .append(simple)
                .append(alloc.text(")"))
        }
    }
}

impl Pretty for Module {
    fn to_doc<'a, D>(&self, alloc: &'a D, ctx: &PrintContext<'a>) -> DocBuilder<'a, D>
    where
        D: DocAllocator<'a>,
        D::Doc: Clone,
    {
        let header = self
            .file_env
            .iter()
            .map(|file| wrap_list(alloc, ctx, "@![", &file.entries, "]"));
        let statements = self.stmts.iter().map(|stmt| stmt.to_doc(alloc, ctx));
        let tail = self.tail.iter().map(|tail| tail.to_doc(alloc, ctx));
        alloc.intersperse(header.chain(statements).chain(tail), alloc.hardline())
    }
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

pub fn print_ast(ast: &Module, interner: &Interner) -> String {
    let arena = Arena::new();
    let ctx = PrintContext { interner };
    let doc = ast.to_doc(&arena, &ctx);
    let mut output = Vec::new();
    let res = doc.1.render(80, &mut output);
    match res {
        Ok(_) => String::from_utf8(output).unwrap_or_else(|_| "<invalid utf8>".to_string()),
        Err(_) => "<rendering error>".to_string(),
    }
}
