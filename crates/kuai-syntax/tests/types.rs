use syntax::ast::*;
use syntax::name::Interner;
use syntax::parser::Parser;

fn parse(source: &str) -> Module {
    let result = Parser::new(source, &mut Interner::new()).parse();
    assert!(result.is_ok(), "{source}: {:?}", result.diagnostics);
    result.output.unwrap()
}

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

#[test]
fn generator_cell_and_frame_are_separate_from_the_initializer() {
    let source = "
        let g: (f32 | [K]) = (a[k] | k in K);
        let xs: (Pixel | _) = (p | p in pixels);
        let kept: (f32 | [_]) = (x | x in a, x > 0);
        let tiles: (f32[M,N] | [_,(K+1)/2]);
        let pairs: ((f32,index<N>) | [N]) = ((x,i) | (i,x) in entries(a));
        let nested: Wrapper<(T | [..F,N])>;
        let single: ((T,) | []);
        let zero: (T | [0]);
        let out: T[..F,..C];
        let middle: T[M,..F,N];
        func forward<T,F: Frame>(x: (T | F)) -> (T | F) { return x; }
        func total(x: (f32 | _)) -> f32 { return reduce(add, 0.0, x); }
    ";
    let module = parse(source);
    assert_eq!(module.stmts.len(), 12);
    let ty = |i: usize| variable(&module.stmts[i]).ty.as_ref().unwrap();
    let text = |s: &Span| &source[s.clone()];

    assert_eq!(text(ty(0).span()), "(f32 | [K])");
    assert!(matches!(
        variable(&module.stmts[0]).init,
        Some(Expr::Generator(_))
    ));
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
    let (singleton, FramePattern::Shape(empty)) = generator(ty(6)) else {
        panic!()
    };
    assert!(matches!(singleton, TypeExpr::Tuple { items, .. } if items.len() == 1));
    assert!(empty.items.is_empty());
    assert!(matches!(generator(ty(7)).1, FramePattern::Shape(shape)
        if matches!(shape.items[..], [ShapeItem::Extent { expr: DimExpr::Int(0), .. }])));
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
fn frame_positions_and_cell_axes_do_not_flatten() {
    let source = "
        let scalars: (f32 | [M,N]) = (A[i,j] | i in M, j in N);
        let vectors: (f32[N] | [M]) = (r | r in rows(A));
        let a: f32[M,N] = [x | x in scalars];
        let b: f32[M,N] = [v | v in vectors];
    ";
    let module = parse(source);
    let split = |i: usize| generator(variable(&module.stmts[i]).ty.as_ref().unwrap());
    let (scalar, FramePattern::Shape(grid)) = split(0) else {
        panic!()
    };
    let (vector, FramePattern::Shape(rows)) = split(1) else {
        panic!()
    };
    assert!(matches!(scalar, TypeExpr::Primitive(PrimitiveType::F32, _)));
    assert_eq!(grid.items.len(), 2);
    assert!(matches!(vector, TypeExpr::Tensor { shape, .. } if shape.items.len() == 1));
    assert_eq!(rows.items.len(), 1);
    for stmt in &module.stmts[2..] {
        assert!(matches!(variable(stmt).init, Some(Expr::Comprehension(_))));
    }
}

#[test]
fn type_and_value_contexts_keep_their_own_delimiters() {
    let source = "
        let a: f32[(N+15)/16];
        let b: Vector<f32>[M,N];
        let c: (T | [F]);
        let d: (T | _width);
        let e: T[_width, .._axes, _,];
        func map<T: Atom, U: Bound = (T | F),>(x: (T[..C] | F)) -> T[..F,..C] {
            convert::<(T | F), (K,V), ()>(x)
        }
        [1 2; 3 4]; (x,y); [f(i) | i in 0..N]; sum(x | x in a); f((x | x in a), y);
    ";
    let module = parse(source);
    assert_eq!(module.stmts.len(), 11);
    let ty = |i: usize| variable(&module.stmts[i]).ty.as_ref().unwrap();
    assert!(matches!(generator(ty(2)).1, FramePattern::Shape(shape)
        if matches!(shape.items[..], [ShapeItem::Extent { expr: DimExpr::Name(_), .. }])));
    assert!(matches!(generator(ty(3)).1, FramePattern::Named(_)));
    let TypeExpr::Tensor { shape, .. } = ty(4) else {
        panic!()
    };
    assert!(matches!(
        shape.items[..],
        [
            ShapeItem::Extent {
                expr: DimExpr::Name(_),
                ..
            },
            ShapeItem::Splice { .. },
            ShapeItem::Hole(_)
        ]
    ));
    let StmtImpl::Function(f) = &module.stmts[5].stmt else {
        panic!()
    };
    assert!(matches!(
        f.proto.generics[1].default_type,
        Some(TypeExpr::Generator { .. })
    ));
    let Some(Expr::Call { generics, .. }) = f.body.as_ref().unwrap().tail_expr() else {
        panic!()
    };
    assert!(matches!(
        generics[..],
        [
            TypeExpr::Generator { .. },
            TypeExpr::Tuple { .. },
            TypeExpr::Unit(_)
        ]
    ));
    assert!(
        matches!(&module.stmts[6].stmt, StmtImpl::Expr(Expr::TensorLiteral { rows, .. }) if rows.len() == 2)
    );
    assert!(
        matches!(&module.stmts[7].stmt, StmtImpl::Expr(Expr::Tuple(items)) if items.len() == 2)
    );
    assert!(
        matches!(&module.stmts[8].stmt, StmtImpl::Expr(Expr::Comprehension(q))
        if matches!(q.qualifiers[..], [Qualifier::Bind { source: Expr::Range(_), .. }]))
    );
    for (stmt, arity) in module.stmts[9..].iter().zip([1, 2]) {
        let StmtImpl::Expr(Expr::Call { args, .. }) = &stmt.stmt else {
            panic!()
        };
        assert_eq!(args.len(), arity);
        assert!(matches!(
            args[0].value,
            ArgumentValue::Expr(Expr::Generator(_))
        ));
    }
}

#[test]
fn malformed_types_point_at_the_bad_token_and_keep_the_next_declaration() {
    // The caret marks the first invalid token, including the surrounding ';'.
    for (marked, token, diagnostic) in [
        ("(f32 | ^)", ")", "frame"),
        ("(^| [N])", "|", "type expression"),
        ("(f32 | i ^in N)", "in", "generator frame"),
        ("(K,V ^| [N])", "|", "tuple cell"),
        ("(f32 | [M,N]^", ";", "generator frame"),
        ("(f32 | [M,^,N])", ",", "dimension"),
        ("T[..^]", "]", "splice name"),
        ("T[..F^+1]", "+", "splice"),
        ("(f32 | [count^(xs)])", "(", "dimension"),
        ("(T^)", ")", "tuple type"),
        ("T[..^_]", "_", "splice name"),
        ("T[_^+1]", "+", "hole"),
        ("T[N+^_]", "_", "dimension"),
        ("T[N+^..F]", "..", "dimension"),
        ("T[(^_)]", "_", "dimension"),
        (
            "T[^9223372036854775808]",
            "9223372036854775808",
            "out of range",
        ),
    ] {
        let (before, after) = marked.split_once('^').unwrap();
        let source = format!("let x: {before}{after}; func next() {{}}");
        let result = Parser::new(&source, &mut Interner::new()).parse();
        let first = result.errors()[0];
        let start = "let x: ".len() + before.len();
        assert_eq!(
            first.span,
            start..start + token.len(),
            "{source}: {first:?}"
        );
        assert!(first.message.contains(diagnostic), "{source}: {first:?}");
        let module = result.output.unwrap();
        assert!(
            matches!(&module.stmts.last().unwrap().stmt,
            StmtImpl::Function(f) if &source[f.proto.name.span.clone()] == "next"),
            "{source}"
        );
    }
}

#[test]
fn type_recovery_leaves_enclosing_parameters_intact() {
    for ty in [
        "(T | [M,N]",
        "(T,U",
        "T[M",
        "Wrapper<T",
        "(K,V | [N])",
        "(T | [call(a,b),N])",
        "T[x[0],N]",
        "T[N > 0]",
        "Wrapper<T[N>",
        "T[(N+),M]",
    ] {
        let source = format!("func f(x: {ty}, next: i32) {{}}");
        let result = Parser::new(&source, &mut Interner::new()).parse();
        assert!(result.has_errors(), "{source}");
        let module = result.output.unwrap();
        let StmtImpl::Function(f) = &module.stmts[0].stmt else {
            panic!("{source}")
        };
        assert_eq!(
            f.proto.params.len(),
            2,
            "{source}: {:?}",
            result.diagnostics
        );
        assert_eq!(&source[f.proto.params[1].span.clone()], "next: i32");
        assert!(f.body.is_some());
    }
}
