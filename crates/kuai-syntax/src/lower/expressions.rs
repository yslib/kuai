use super::*;

impl Lower<'_> {
    pub(super) fn expr(&mut self, mut node: Node<'_>) -> Expr {
        // The Pratt loop can build an arbitrarily long left spine without
        // recursion. Keep the same property when constructing the AST.
        let mut suffixes = Vec::new();
        while matches!(
            node.kind(),
            K::Binary(_) | K::Conditional | K::Call | K::Index | K::Member | K::Namespace
        ) {
            suffixes.push(node);
            node = node.child(0);
        }
        let mut value = self.operand(node);
        for suffix in suffixes.into_iter().rev() {
            value = self.continuation(value, suffix);
        }
        value
    }

    fn continuation(&mut self, left: Expr, node: Node<'_>) -> Expr {
        match node.kind() {
            K::Binary(op) => Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(self.expr(node.child(1))),
            },
            K::Conditional => Expr::Conditional(Box::new(ConditionalExpr {
                then_value: left,
                condition: self.expr(node.child(1)),
                else_value: self.expr(node.child(2)),
                span: node.span(),
            })),
            K::Member => Expr::MemberAccess {
                target: Box::new(left),
                member: self.ident(node.child(1)),
            },
            K::Namespace => Expr::NamespaceAccess {
                namespace: Box::new(left),
                member: self.ident(node.child(1)),
            },
            K::Call => Expr::Call {
                func: Box::new(left),
                generics: self.type_arguments(node),
                args: self.arguments(node.find(K::Arguments).expect("call arguments")),
            },
            K::Index => Expr::Index {
                target: Box::new(left),
                indices: node.child(1).children().map(|n| self.expr(n)).collect(),
            },
            _ => unreachable!("expression continuation"),
        }
    }

    fn operand(&mut self, node: Node<'_>) -> Expr {
        let span = node.span();
        match node.kind() {
            K::Unit => Expr::Unit(span),
            K::Block => Expr::Block(Box::new(self.block(node))),
            K::Name => Expr::Variable(self.ident(node)),
            K::Literal => {
                let text = node.text();
                Expr::Literal(match node.tokens().next().unwrap().kind() {
                    Token::KwTrue => Literal::Bool(true),
                    Token::KwFalse => Literal::Bool(false),
                    Token::StringLiteral => Literal::String(text.to_owned()),
                    Token::IntegerLiteral => Literal::Int(text.parse().expect("validated integer")),
                    Token::FloatLiteral => Literal::Float(text.parse().expect("validated float")),
                    _ => unreachable!("literal token"),
                })
            }
            K::ShapeOf => Expr::ShapeOf(Box::new(self.expr(node.child(0)))),
            K::Not => Expr::Not(Box::new(self.expr(node.child(0)))),
            K::Negate => {
                let value = node.child(0);
                if value.kind() == K::Literal && value.text() == "9223372036854775808" {
                    return Expr::Literal(Literal::Int(i64::MIN));
                }
                match self.expr(value) {
                    Expr::Literal(Literal::Int(x)) if x != i64::MIN => {
                        Expr::Literal(Literal::Int(-x))
                    }
                    Expr::Literal(Literal::Float(x)) => Expr::Literal(Literal::Float(-x)),
                    expr => Expr::Negate(Box::new(expr)),
                }
            }
            K::Parens => self.expr(node.child(0)),
            K::Tuple => Expr::Tuple(node.children().map(|n| self.expr(n)).collect()),
            K::Tensor => Expr::TensorLiteral {
                rows: node
                    .children()
                    .map(|row| row.children().map(|n| self.expr(n)).collect())
                    .collect(),
                span,
            },
            K::Range => Expr::Range(Box::new(self.range(node))),
            K::Generator => self.expr(node.child(0)),
            K::Qualified => Expr::Generator(Box::new(self.qualified(node))),
            K::Comprehension => {
                let Some(inner) = node.find(K::Qualified) else {
                    return Expr::Error(span);
                };
                let mut expr = self.qualified(inner);
                // The compiler's comprehension span includes the opening '['.
                expr.span.start = span.start;
                Expr::Comprehension(Box::new(expr))
            }
            _ => Expr::Error(span),
        }
    }

    pub(super) fn range(&mut self, node: Node<'_>) -> Range {
        Range {
            start: self.expr(node.child(0)),
            end: self.expr(node.child(1)),
            step: node.children().nth(2).map(|n| self.expr(n)),
            span: node.span(),
        }
    }

    pub(super) fn shape_pattern(&mut self, node: Node<'_>) -> ShapePattern {
        let slots = node
            .children()
            .map(|slot| match slot.kind() {
                K::Name => ShapeSlot::Name(self.ident(slot)),
                K::Hole => ShapeSlot::Hole(slot.span()),
                K::Rest => ShapeSlot::Rest {
                    name: self.ident(slot.child(0)),
                    span: slot.span(),
                },
                K::Error => ShapeSlot::Error(slot.span()),
                _ => unreachable!("shape pattern slot"),
            })
            .collect();
        ShapePattern {
            slots,
            span: node.span(),
        }
    }

    fn pattern(&mut self, node: Node<'_>) -> Pattern {
        match node.kind() {
            K::ShapePattern => Pattern::Shape(self.shape_pattern(node)),
            K::Parens => self.pattern(node.child(0)),
            K::Tuple => Pattern::Tuple(node.children().map(|n| self.pattern(n)).collect()),
            _ => Pattern::Name(self.ident(node)),
        }
    }

    fn qualified(&mut self, node: Node<'_>) -> QualifiedExpr {
        let body = self.expr(node.child(0));
        let qualifiers = node
            .children()
            .skip(1)
            .map(|q| match q.kind() {
                K::Bind => Qualifier::Bind {
                    pattern: self.pattern(q.child(0)),
                    source: self.expr(q.child(1)),
                },
                K::LetQualifier => Qualifier::Let {
                    pattern: self.pattern(q.child(0)),
                    value: self.expr(q.child(1)),
                },
                K::Filter => Qualifier::Filter(self.expr(q.child(0))),
                _ => Qualifier::Error(q.span()),
            })
            .collect();
        QualifiedExpr {
            body,
            qualifiers,
            span: node.span(),
        }
    }
}
