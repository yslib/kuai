//! Project the concrete grammar into the compiler's AST. Required child
//! positions include an Error node during recovery. Only this stage interns
//! names, flattens attributes, discards parens and folds negative literals.
mod expressions;
mod types;

use crate::ast::*;
use crate::cst::{Element, Kind as K, Node};
use crate::lexer::Token;
use crate::name::Interner;

impl<'a> Node<'a> {
    fn child(self, position: usize) -> Self {
        self.children()
            .nth(position)
            .expect("required grammar child")
    }

    fn find(self, kind: K) -> Option<Self> {
        self.children().find(|child| child.kind() == kind)
    }

    fn punctuation(self, kind: Token) -> Option<Span> {
        self.elements().find_map(|item| match item {
            Element::Token(t) if t.kind() == kind => Some(t.span()),
            _ => None,
        })
    }
}

pub(crate) fn module(root: Node<'_>, interner: &mut Interner) -> Module {
    let mut lower = Lower { interner };
    let file_env = root.find(K::FileEnv).map(|node| FileEnv {
        entries: node
            .find(K::EnvList)
            .into_iter()
            .flat_map(Node::children)
            .map(|path| EnvExpr::Path(lower.path(path)))
            .collect(),
        span: node.span(),
    });
    let end = root.span().end;
    let start = root
        .tokens()
        .find(|t| {
            !matches!(
                t.kind(),
                Token::Whitespace | Token::Comment | Token::Invalid
            )
        })
        .map_or(end, |t| t.span().start);
    Module {
        file_env,
        stmts: lower.statements(root),
        tail: lower.tail(root),
        span: start..end,
    }
}

struct Lower<'a> {
    interner: &'a mut Interner,
}

impl Lower<'_> {
    fn ident(&mut self, node: Node<'_>) -> Ident {
        let name = if node.kind() == K::Name {
            node.text()
        } else {
            ERROR_IDENT_NAME
        };
        Ident {
            id: self.interner.get_or_intern(name),
            span: node.span(),
        }
    }

    fn path(&mut self, node: Node<'_>) -> Path {
        Path {
            segments: node.children().map(|n| self.ident(n)).collect(),
            span: node.span(),
        }
    }

    fn attributes(&mut self, node: Node<'_>) -> Vec<Attribute> {
        let mut items = Vec::new();
        for child in node.children() {
            match child.kind() {
                K::Attribute => items.push(self.attribute(child.child(0), child.span(), None)),
                K::AttributeGroup => {
                    for item in child.child(0).children() {
                        items.push(self.attribute(item, item.span(), Some(child.span())));
                    }
                }
                _ => {}
            }
        }
        items
    }

    fn attribute(&mut self, item: Node<'_>, span: Span, group_span: Option<Span>) -> Attribute {
        let path = self.path(item.child(0));
        let name = path
            .segments
            .iter()
            .map(|segment| self.interner.resolve(&segment.id))
            .collect::<Vec<_>>()
            .join("::");
        let args = item.find(K::Arguments);
        Attribute {
            name,
            path,
            args: args.map(|n| self.arguments(n)).unwrap_or_default(),
            args_span: args.map(Node::span),
            group_span,
            span,
        }
    }

    fn arguments(&mut self, args: Node<'_>) -> Vec<Argument> {
        args.children()
            .map(|arg| {
                let name = arg
                    .punctuation(Token::Assign)
                    .map(|_| self.ident(arg.child(0)));
                let value = arg.children().next_back().expect("argument value");
                let value = if value.kind() == K::Attribute {
                    ArgumentValue::Attribute(self.attribute(value.child(0), value.span(), None))
                } else {
                    ArgumentValue::Expr(self.expr(value))
                };
                Argument {
                    name,
                    value,
                    span: arg.span(),
                }
            })
            .collect()
    }

    fn environment(&mut self, node: Node<'_>) -> EnvDecl {
        let name = self.ident(node.child(0));
        let body = node.child(1);
        let members = body
            .children()
            .filter_map(|member| {
                let kind = match member.kind() {
                    K::Spread => EnvMemberKind::Spread(EnvExpr::Path(self.path(member.child(0)))),
                    K::Binding => EnvMemberKind::Binding {
                        name: self.ident(member.child(0)),
                        source: member.find(K::Path).map(|n| self.path(n)),
                    },
                    _ => return None,
                };
                Some(EnvMember {
                    kind,
                    semicolon: member.punctuation(Token::SemiColon)?,
                    span: member.span(),
                })
            })
            .collect();
        EnvDecl {
            name,
            members,
            braces: body.span(),
            span: node.span(),
        }
    }

    fn prototype(&mut self, node: Node<'_>) -> FuncProto {
        let name = self.ident(node.child(0));
        let generics = self.generics(node);
        let mut children = node.children();
        let params = children
            .find(|n| n.kind() == K::Parameters)
            .expect("parameter list")
            .children()
            .filter(|n| n.kind() == K::Parameter)
            .map(|param| Param {
                name: self.ident(param.child(0)),
                ty: self.ty(param.child(1)),
                default_value: None,
                span: param.span(),
            })
            .collect();
        let mut children = children.peekable();
        let return_type = children
            .next_if(|n| n.kind() != K::WhereClause)
            .map(|n| self.ty(n));
        let where_clause = children.next().map(|n| self.where_clause(n));
        FuncProto {
            name,
            generics,
            params,
            return_type,
            where_clause,
            span: node.span(),
        }
    }

    fn block(&mut self, node: Node<'_>) -> Block {
        let body = node.find(K::Body).expect("block body");
        Block {
            attributes: self.attributes(node),
            stmts: self.statements(body),
            tail: self.tail(body),
            braces: body.span(),
            span: node.span(),
        }
    }

    fn tail(&mut self, parent: Node<'_>) -> Option<Box<BlockTail>> {
        let node = parent.find(K::Tail)?;
        Some(Box::new(BlockTail {
            expr: self.expr(node.child(0)),
            span: node.span(),
        }))
    }

    fn statements(&mut self, parent: Node<'_>) -> Vec<Stmt> {
        parent
            .children()
            .filter(|n| n.kind() == K::Statement)
            .map(|node| {
                let inner = node.children().next_back().expect("statement body");
                Stmt {
                    attributes: self.attributes(node),
                    stmt: self.stmt(inner),
                    semicolon: node.punctuation(Token::SemiColon),
                    span: node.span(),
                }
            })
            .collect()
    }

    fn stmt(&mut self, node: Node<'_>) -> StmtImpl {
        let span = node.span();
        match node.kind() {
            K::Function => StmtImpl::Function(FuncDecl {
                proto: self.prototype(node.child(0)),
                body: node.find(K::Block).map(|n| self.block(n)),
            }),
            K::Struct => StmtImpl::Struct(StructDecl {
                name: self.ident(node.child(0)),
                generics: self.generics(node),
                fields: node
                    .find(K::Fields)
                    .expect("field list")
                    .children()
                    .filter(|n| n.kind() == K::Field)
                    .map(|field| FieldDecl {
                        name: self.ident(field.child(0)),
                        ty: self.ty(field.child(1)),
                        span: field.span(),
                    })
                    .collect(),
            }),
            K::Environment => StmtImpl::Env(self.environment(node)),
            K::If => StmtImpl::If {
                condtion: self.expr(node.child(0)),
                then_branch: self.block(node.child(1)),
                else_branch: node.children().nth(2).map(|branch| {
                    if branch.kind() == K::If {
                        ElseBranch::If(Box::new(Stmt {
                            attributes: Vec::new(),
                            stmt: self.stmt(branch),
                            semicolon: None,
                            span: branch.span(),
                        }))
                    } else {
                        ElseBranch::Block(self.block(branch))
                    }
                }),
            },
            K::For => StmtImpl::For {
                var: self.ident(node.child(0)),
                range: self.range(node.child(1)),
                body: self.block(node.child(2)),
                span,
            },
            K::Dimensions => StmtImpl::DimDecl(
                node.children()
                    .map(|dim| DimDecl {
                        name: self.ident(dim.child(0)),
                        bound: dim
                            .punctuation(Token::Colon)
                            .map(|_| self.expr(dim.child(1))),
                        value: dim
                            .punctuation(Token::Assign)
                            .map(|_| self.expr(dim.children().next_back().unwrap())),
                        span: dim.span(),
                    })
                    .collect(),
            ),
            K::Let => StmtImpl::VarDecl(VarDecl {
                name: self.ident(node.child(0)),
                ty: node
                    .punctuation(Token::Colon)
                    .map(|_| self.ty(node.child(1))),
                init: node
                    .punctuation(Token::Assign)
                    .map(|_| self.expr(node.children().next_back().unwrap())),
                span,
            }),
            K::Break => StmtImpl::Break(span),
            K::Continue => StmtImpl::Continue(span),
            K::Return => StmtImpl::Return(node.children().next().map(|n| self.expr(n))),
            K::Assignment => {
                // The assignment span starts after any leading attributes.
                // In @A { x }.field = v those attributes live on the block
                // operand, whose own span still includes them.
                let mut span = span;
                if node.tokens().next().is_some_and(|t| t.kind() == Token::At) {
                    let mut lhs = node.child(0);
                    while let Some(first) = lhs.children().next() {
                        if lhs.kind() == K::Block {
                            span.start = lhs.find(K::Body).expect("block body").span().start;
                            break;
                        }
                        lhs = first;
                    }
                }
                StmtImpl::Assignment {
                    target: self.expr(node.child(0)),
                    value: self.expr(node.child(1)),
                    span,
                }
            }
            K::ExprStmt => StmtImpl::Expr(self.expr(node.child(0))),
            _ => StmtImpl::Error { span },
        }
    }
}
