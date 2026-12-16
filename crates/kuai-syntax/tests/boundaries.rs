use logos::Logos;
use syntax::{ast::*, diagnostic::CompileResult, lexer::Token, name::Interner, parser::Parser};

fn parse(source: &str) -> CompileResult<Module> {
    Parser::new(source, &mut Interner::new()).parse()
}

#[test]
fn split_attribute_marker_preserves_compound_tokens() {
    use Token::*;
    let tokens: Vec<_> = Token::lexer("@![a::b] @env_name != 0..N ! env _ _width")
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        tokens,
        [
            At,
            Bang,
            LBracket,
            Identifier,
            DoubleColon,
            Identifier,
            RBracket,
            At,
            Identifier,
            Ne,
            IntegerLiteral,
            DoubleDot,
            Identifier,
            Bang,
            KwEnv,
            Identifier,
            Identifier
        ]
    );
}

#[test]
fn pratt_continuations_belong_to_the_block_operand() {
    let source = "// header\n@![a]; @A { f(); }; if p { g(); }
        @B { a } + b * c;
        @C { x }\nif p else { y } if q else z;
        f(a=@ns::inner(), b=@D { x }[i].field, c=@E { y } + 1);
        let m = [{ let x = 1; x } 2; 3 { 4 }];
        let g = [x | x in { xs }, let ok = @A { pred(x) }, { ok }];";
    let result = parse(source);
    assert!(result.is_ok(), "{:?}", result.diagnostics);
    let module = result.output.unwrap();
    let [standalone, branch, sum, conditional, call, matrix, comp] = &module.stmts[..] else {
        panic!()
    };
    assert!(standalone.semicolon.is_some() && standalone.attributes.is_empty());
    assert!(matches!(branch.stmt, StmtImpl::If { .. }));
    let StmtImpl::Expr(Expr::Binary {
        left,
        op: BinaryOp::Plus,
        right,
    }) = &sum.stmt
    else {
        panic!()
    };
    assert!(matches!(&**left, Expr::Block(b) if b.attributes[0].name == "B"));
    assert!(matches!(
        **right,
        Expr::Binary {
            op: BinaryOp::Star,
            ..
        }
    ));
    assert!(sum.attributes.is_empty());
    let StmtImpl::Expr(Expr::Conditional(c)) = &conditional.stmt else {
        panic!()
    };
    assert!(matches!(c.then_value, Expr::Block(_)));
    assert!(matches!(c.else_value, Expr::Conditional(_)));
    let StmtImpl::Expr(Expr::Call { args, .. }) = &call.stmt else {
        panic!()
    };
    let ArgumentValue::Attribute(inner) = &args[0].value else {
        panic!()
    };
    assert_eq!(&source[inner.path.span.clone()], "ns::inner");
    assert_eq!(&source[inner.args_span.clone().unwrap()], "()");
    assert!(
        matches!(&args[1].value, ArgumentValue::Expr(Expr::MemberAccess {target,..})
        if matches!(&**target, Expr::Index {target,..} if matches!(&**target, Expr::Block(_))))
    );
    assert!(matches!(
        args[2].value,
        ArgumentValue::Expr(Expr::Binary { .. })
    ));
    let StmtImpl::VarDecl(VarDecl {
        init: Some(Expr::TensorLiteral { rows, .. }),
        ..
    }) = &matrix.stmt
    else {
        panic!()
    };
    assert_eq!([rows.len(), rows[0].len(), rows[1].len()], [2, 2, 2]);
    assert!(matches!(&rows[0][0], Expr::Block(b) if b.stmts.len()==1 && b.tail.is_some()));
    let StmtImpl::VarDecl(VarDecl {
        init: Some(Expr::Comprehension(q)),
        ..
    }) = &comp.stmt
    else {
        panic!()
    };
    assert!(matches!(
        &q.qualifiers[..],
        [
            Qualifier::Bind {
                source: Expr::Block(_),
                ..
            },
            Qualifier::Let {
                value: Expr::Block(_),
                ..
            },
            Qualifier::Filter(Expr::Block(_))
        ]
    ));
}

#[test]
fn recovery_stays_within_the_current_group_or_member() {
    let source = "@![a, gpu(x, y), b] @[A, @bad(f(x, y)), B] env E {
        ..a; bad = f({ x; y }, z); let bad = 1; bad = @A { x };
        bad = env { x; }; good; ..; alias = lib::x;
    }";
    let result = parse(source);
    assert_eq!(result.errors().len(), 7, "{:?}", result.diagnostics);
    let module = result.output.unwrap();
    let header = module.file_env.unwrap();
    assert!(
        matches!(header.entries.last(), Some(EnvExpr::Path(p)) if &source[p.span.clone()] == "b")
    );
    let [stmt] = &module.stmts[..] else { panic!() };
    assert!(matches!(&stmt.attributes[..],[a,b] if a.name=="A" && b.name=="B"));
    let StmtImpl::Env(env) = &stmt.stmt else {
        panic!()
    };
    let retained: Vec<_> = env
        .members
        .iter()
        .map(|m| &source[m.span.clone()])
        .collect();
    assert_eq!(retained, ["..a;", "good;", "alias = lib::x;"]);
}

#[test]
fn missing_block_close_keeps_outer_arguments_qualifiers_and_declarations() {
    let source = "f(@A { x, y); [ { let v = x[i]; v | i in N ]; let broken = { 1 @B func next() {}";
    let result = parse(source);
    assert!(result.has_errors());
    let module = result.output.unwrap();
    let [call, comp, _, next] = &module.stmts[..] else {
        panic!("{module:?}")
    };
    assert!(
        matches!(&call.stmt, StmtImpl::Expr(Expr::Call{args,..}) if args.len()==2
        && &source[args[1].span.clone()]=="y")
    );
    assert!(matches!(&comp.stmt, StmtImpl::Expr(Expr::Comprehension(q)) if q.qualifiers.len()==1));
    assert!(
        matches!(&next.stmt, StmtImpl::Function(f) if &source[f.proto.name.span.clone()]=="next")
    );
    assert_eq!(next.attributes[0].name, "B");
    assert!(parse("func outer() { @A func local() {} local() }").is_ok());
}

#[test]
fn statement_forms_cannot_supply_implicit_values() {
    for invalid in [
        "x",
        "let a = { x = y };",
        "let a = { @A x };",
        "let a = { env E {} };",
        "env E<T> {}",
        "let a = @A;",
        "f(@[A]);",
        "@A { f(); } if p { g(); }",
        "let a = [x | () in xs];",
        "let a = [x | f(x) in xs];",
    ] {
        let source = format!("{invalid}\nfunc next() {{}}");
        let result = parse(&source);
        assert!(result.has_errors(), "{invalid}");
        let module = result.output.unwrap();
        assert!(
            matches!(&module.stmts.last().unwrap().stmt, StmtImpl::Function(f)
            if &source[f.proto.name.span.clone()]=="next"),
            "{invalid}"
        );
    }
    assert!(parse("[x | x in X, x]; [x | (x,x) in pairs];").is_ok());
}
