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
    let TypeExpr::Comprehension {
        form: ComprehensionForm::Generator,
        cell,
        frame,
        ..
    } = ty
    else {
        panic!("expected generator type")
    };
    (cell, frame)
}

fn materialized(ty: &TypeExpr) -> (&TypeExpr, &Axes) {
    let TypeExpr::Comprehension {
        form: ComprehensionForm::Materialized,
        cell,
        frame: FramePattern::Axes(axes),
        ..
    } = ty
    else {
        panic!("expected materialized type")
    };
    (cell, axes)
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
    assert!(matches!(generator(ty(2)).1, FramePattern::Axes(shape)
        if matches!(&shape.items[..], [Axis::Hole(s)] if text(s) == "_")));
    let (cell, FramePattern::Axes(shape)) = generator(ty(3)) else {
        panic!()
    };
    assert_eq!(text(cell.span()), "f32[M,N]");
    assert_eq!(text(&shape.span), "[_,(K+1)/2]");
    assert!(matches!(&shape.items[..], [Axis::Hole(_), Axis::Extent {
        expr: DimExpr::Binary { op: DimBinaryOp::Div, .. }, span
    }] if text(span) == "(K+1)/2"));
    assert!(matches!(generator(ty(4)).0, TypeExpr::Tuple { items, .. }
        if items.len() == 2 && text(items[1].span()) == "index<N>"));
    let TypeExpr::Named { generics, .. } = ty(5) else {
        panic!()
    };
    assert!(
        matches!(generator(&generics[0]).1, FramePattern::Axes(shape)
        if matches!(&shape.items[..], [Axis::Splice { name, .. }, Axis::Extent { .. }] if text(&name.span) == "F"))
    );
    let (_, shape) = materialized(ty(8));
    assert!(
        matches!(&shape.items[..], [Axis::Splice { span: a, .. }, Axis::Splice { span: b, .. }]
        if text(a) == "..F" && text(b) == "..C")
    );
    let (_, shape) = materialized(ty(9));
    assert!(
        matches!(&shape.items[..], [Axis::Extent { .. }, Axis::Splice { span, .. }, Axis::Extent { .. }]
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
fn tuple_cells_and_axes_have_independent_spans() {
    let source = kuai_test::read_case("syntax/types/valid/tuple_tensor_axes.ku");
    let result = Parser::new(&source, &mut Interner::new()).parse();
    assert!(result.is_ok(), "{:?}", result.diagnostics);
    let module = result.output.unwrap();
    let ty = |i: usize| variable(&module.stmts[i]).ty.as_ref().unwrap();
    let text = |s: &Span| &source[s.clone()];

    let (cell, axes) = materialized(ty(0));
    assert_eq!(text(ty(0).span()), "(i32,i64)[M,..F,_]");
    assert!(matches!(cell, TypeExpr::Tuple { .. }));
    assert_eq!(text(cell.span()), "(i32,i64)");
    assert_eq!(text(&axes.span), "[M,..F,_]");
    let [
        Axis::Extent { span: extent, .. },
        Axis::Splice { name, span },
        Axis::Hole(hole),
    ] = &axes.items[..]
    else {
        panic!("expected extent, splice and hole")
    };
    assert_eq!(
        [text(extent), text(span), text(&name.span), text(hole)],
        ["M", "..F", "F", "_"]
    );

    let TypeExpr::Tuple { items, .. } = ty(1) else {
        panic!("expected a tuple of tensors")
    };
    assert_eq!(text(&materialized(&items[0]).1.span), "[M]");
    assert_eq!(text(&materialized(&items[1]).1.span), "[N]");

    let (cell, FramePattern::Axes(axes)) = generator(ty(2)) else {
        panic!("expected a generator of pairs")
    };
    assert_eq!(text(ty(2).span()), "((i32,i64) | [M,N])");
    assert_eq!(text(cell.span()), "(i32,i64)");
    assert_eq!(text(&axes.span), "[M,N]");
    assert!(matches!(generator(ty(3)).1, FramePattern::Axes(a)
        if matches!(&a.items[..], [Axis::Extent { expr: DimExpr::Name(id), .. }] if text(&id.span) == "F")));
    assert!(matches!(generator(ty(4)).1, FramePattern::Axes(a)
        if matches!(&a.items[..], [Axis::Splice { name, .. }] if text(&name.span) == "F")));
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
