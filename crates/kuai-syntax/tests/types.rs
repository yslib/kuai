use syntax::ast::*;
use syntax::name::Interner;
use syntax::parser::Parser;

fn variable(stmt: &Stmt) -> &VarDecl {
    let StmtImpl::VarDecl(var) = &stmt.stmt else {
        panic!("expected variable")
    };
    var
}

fn generator(ty: &TypeExpr) -> (&TypeExpr, &FramePattern) {
    let TypeExpr::Generator { cell, frame, .. } = ty else {
        panic!("expected generator type")
    };
    (cell, frame)
}

// AST snapshots show the tree but omit the byte ranges of its nodes.
#[test]
fn generator_and_shape_spans_cover_their_source() {
    let source = kuai_test::read_case("syntax/types/valid/generator_types.ku");
    let result = Parser::new(&source, &mut Interner::new()).parse();
    assert!(result.is_ok(), "{:?}", result.diagnostics);
    let module = result.output.unwrap();
    let ty = |i: usize| variable(&module.stmts[i]).ty.as_ref().unwrap();
    let text = |s: &Span| &source[s.clone()];

    assert_eq!(text(ty(0).span()), "(f32 | [K])");
    assert!(matches!(generator(ty(1)).1, FramePattern::Wildcard(s) if text(s) == "_"));
    assert!(matches!(generator(ty(2)).1, FramePattern::Shape(shape)
        if matches!(&shape.items[..], [ShapeItem::Hole(s)] if text(s) == "_")));
    let (cell, FramePattern::Shape(shape)) = generator(ty(3)) else {
        panic!()
    };
    assert_eq!(text(cell.span()), "f32[M,N]");
    assert_eq!(text(&shape.span), "[_,(K+1)/2]");
    assert!(
        matches!(&shape.items[..], [ShapeItem::Hole(_), ShapeItem::Extent {
        expr: DimExpr::Binary { op: DimBinaryOp::Div, .. }, span
    }] if text(span) == "(K+1)/2")
    );
    assert!(matches!(generator(ty(4)).0, TypeExpr::Tuple { items, .. }
        if items.len() == 2 && text(items[1].span()) == "index<N>"));
    let TypeExpr::Named { generics, .. } = ty(5) else {
        panic!()
    };
    assert!(
        matches!(generator(&generics[0]).1, FramePattern::Shape(shape)
        if matches!(&shape.items[..], [ShapeItem::Splice { name, .. }, ShapeItem::Extent { .. }] if text(&name.span) == "F"))
    );
    let TypeExpr::Tensor { shape, .. } = ty(8) else {
        panic!()
    };
    assert!(
        matches!(&shape.items[..], [ShapeItem::Splice { span: a, .. }, ShapeItem::Splice { span: b, .. }]
        if text(a) == "..F" && text(b) == "..C")
    );
    let TypeExpr::Tensor { shape, .. } = ty(9) else {
        panic!()
    };
    assert!(
        matches!(&shape.items[..], [ShapeItem::Extent { .. }, ShapeItem::Splice { span, .. }, ShapeItem::Extent { .. }]
        if text(span) == "..F")
    );

    let StmtImpl::Function(f) = &module.stmts[10].stmt else {
        panic!()
    };
    for ty in [&f.proto.params[0].ty, f.proto.return_type.as_ref().unwrap()] {
        assert!(matches!(generator(ty).1, FramePattern::Named(id) if text(&id.span) == "F"));
    }
}

#[test]
fn type_recovery_preserves_name_and_parameter_spans() {
    kuai_test::cases("syntax/types/invalid", |path| {
        let source = kuai_test::read_case(path);
        let mut interner = Interner::new();
        let module = Parser::new(&source, &mut interner).parse().output.unwrap();
        for stmt in &module.stmts {
            let StmtImpl::Function(f) = &stmt.stmt else {
                continue;
            };
            let name = &f.proto.name;
            assert_eq!(
                &source[name.span.clone()],
                interner.resolve(&name.id),
                "{}",
                path.display()
            );
            for param in &f.proto.params {
                if interner.resolve(&param.name.id) == "next" {
                    assert_eq!(
                        &source[param.span.clone()],
                        "next: i32",
                        "{}",
                        path.display()
                    );
                }
            }
        }
    });
}
