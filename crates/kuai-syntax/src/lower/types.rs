use super::*;

impl Lower<'_> {
    pub(super) fn generics(&mut self, node: Node<'_>) -> Vec<GenericParam> {
        node.find(K::GenericParameters)
            .into_iter()
            .flat_map(Node::children)
            .map(|param| GenericParam {
                name: self.ident(param.child(0)),
                bound: param
                    .punctuation(Token::Colon)
                    .map(|_| self.ty(param.child(1))),
                default_type: param
                    .punctuation(Token::Assign)
                    .map(|_| self.ty(param.children().next_back().unwrap())),
                span: param.span(),
            })
            .collect()
    }

    pub(super) fn type_arguments(&mut self, node: Node<'_>) -> Vec<TypeExpr> {
        node.find(K::GenericArguments)
            .into_iter()
            .flat_map(Node::children)
            .map(|n| self.ty(n))
            .collect()
    }

    pub(super) fn ty(&mut self, node: Node<'_>) -> TypeExpr {
        let span = node.span();
        match node.kind() {
            K::UnitType => TypeExpr::Unit(span),
            K::PrimitiveType => {
                let token = node.tokens().next().unwrap().kind();
                TypeExpr::Primitive(PrimitiveType::from_token(&token).unwrap(), span)
            }
            K::NamedType => TypeExpr::Named {
                name: self.ident(node.child(0)),
                generics: self.type_arguments(node),
                span,
            },
            K::TupleType => TypeExpr::Tuple {
                items: node.children().map(|n| self.ty(n)).collect(),
                span,
            },
            K::TensorType | K::GeneratorType => {
                let form = if node.kind() == K::TensorType {
                    ComprehensionForm::Materialized
                } else {
                    ComprehensionForm::Generator
                };
                let mut children = node.children();
                let (Some(cell), Some(frame)) = (children.next(), children.next()) else {
                    return TypeExpr::Error { span };
                };
                let cell = Box::new(self.ty(cell));
                let frame = match frame.kind() {
                    K::Hole => FramePattern::Wildcard(frame.span()),
                    K::Name => FramePattern::Named(self.ident(frame)),
                    K::Shape => FramePattern::Axes(self.axes(frame)),
                    _ => FramePattern::Error(frame.span()),
                };
                TypeExpr::Comprehension {
                    cell,
                    frame,
                    form,
                    span,
                }
            }
            _ => TypeExpr::Error { span },
        }
    }

    fn axes(&mut self, node: Node<'_>) -> Axes {
        let items = node
            .children()
            .map(|n| match n.kind() {
                K::Splice => Axis::Splice {
                    name: self.ident(n.child(0)),
                    span: n.span(),
                },
                K::Hole => Axis::Hole(n.span()),
                K::Extent => Axis::Extent {
                    expr: self.dim(n.child(0)),
                    span: n.span(),
                },
                _ => Axis::Error(n.span()),
            })
            .collect();
        Axes {
            items,
            span: node.span(),
        }
    }

    pub(super) fn where_clause(&mut self, node: Node<'_>) -> WhereClause {
        let constraints = node
            .children()
            .map(|item| match item.kind() {
                K::DimConstraint(op) => DimConstraint::Compare {
                    left: self.dim(item.child(0)),
                    op,
                    right: self.dim(item.child(1)),
                    span: item.span(),
                },
                _ => DimConstraint::Error(item.span()),
            })
            .collect();
        WhereClause {
            constraints,
            span: node.span(),
        }
    }

    fn dim(&mut self, node: Node<'_>) -> DimExpr {
        match node.kind() {
            K::DimInt => DimExpr::Int(node.text().parse().expect("validated extent")),
            K::Name => DimExpr::Name(self.ident(node)),
            K::DimParens => self.dim(node.child(0)),
            K::DimBinary(op) => DimExpr::Binary {
                left: Box::new(self.dim(node.child(0))),
                op,
                right: Box::new(self.dim(node.child(1))),
            },
            _ => DimExpr::Error(node.span()),
        }
    }
}
