use syntax::ast::*;
use syntax::name::Interner;
use syntax::parser::Parser;

fn parse(source: &str) -> Module {
    let result = Parser::new(source, &mut Interner::new()).parse();
    assert!(result.is_ok(), "{source}\n{:?}", result.diagnostics);
    result.output.unwrap()
}

fn function(stmt: &Stmt) -> &FuncDecl {
    let StmtImpl::Function(func) = &stmt.stmt else {
        panic!("expected a function, got {stmt:?}");
    };
    func
}

fn init(stmt: &Stmt) -> &Expr {
    let StmtImpl::VarDecl(decl) = &stmt.stmt else {
        panic!("expected a binding, got {stmt:?}");
    };
    decl.init.as_ref().unwrap()
}

fn block(expr: &Expr) -> &Block {
    let Expr::Block(block) = expr else {
        panic!("expected a block, got {expr:?}");
    };
    block
}

fn args(expr: &Expr) -> &[Argument] {
    let Expr::Call { args, .. } = expr else {
        panic!("expected a call, got {expr:?}");
    };
    args
}

#[test]
fn file_scope_static_members_and_block_ownership() {
    let source = r#"@![std::math, std::io,]
@std::statistics
env local {
    ..std::reduction;
    mean;
    avg = mean;
    total = std::reduction::sum;
}

@export(name = "price")
@[local, gpu(device = 0),]
func price(x: f32) -> f32 {
    @std::io { print(x); }
    @std::math { let y = x * x; sqrt(y) }
}"#;
    let module = parse(source);
    let header = module.file_env.unwrap();
    assert_eq!(&source[header.span], "@![std::math, std::io,]");
    let [EnvExpr::Path(math), EnvExpr::Path(io)] = &header.entries[..] else {
        panic!("expected two file environments");
    };
    assert_eq!(&source[math.span.clone()], "std::math");
    assert_eq!(&source[io.segments[1].span.clone()], "io");

    let [local, price] = &module.stmts[..] else {
        panic!("expected an environment and a function");
    };
    assert_eq!(local.attributes.len(), 1);
    assert_eq!(local.attributes[0].name, "std::statistics");
    let StmtImpl::Env(env) = &local.stmt else {
        panic!()
    };
    assert_eq!(&source[env.name.span.clone()], "local");
    assert_eq!(env.members.len(), 4);
    for member in &env.members {
        assert_eq!(&source[member.semicolon.clone()], ";");
        assert_eq!(member.span.end, member.semicolon.end);
    }
    let EnvMemberKind::Spread(EnvExpr::Path(spread)) = &env.members[0].kind else {
        panic!()
    };
    assert_eq!(&source[spread.span.clone()], "std::reduction");
    assert!(matches!(
        env.members[1].kind,
        EnvMemberKind::Binding { source: None, .. }
    ));
    for (member, public, original) in [
        (&env.members[2], "avg", "mean"),
        (&env.members[3], "total", "std::reduction::sum"),
    ] {
        let EnvMemberKind::Binding {
            name,
            source: Some(path),
        } = &member.kind
        else {
            panic!()
        };
        assert_eq!(&source[name.span.clone()], public);
        assert_eq!(&source[path.span.clone()], original);
    }

    let [export, local, gpu] = &price.attributes[..] else {
        panic!()
    };
    assert_eq!(
        [export.name.as_str(), &local.name, &gpu.name],
        ["export", "local", "gpu"]
    );
    assert!(export.group_span.is_none());
    assert_eq!(local.group_span, gpu.group_span);
    assert_eq!(
        &source[gpu.group_span.clone().unwrap()],
        "@[local, gpu(device = 0),]"
    );
    assert_eq!(&source[gpu.span.clone()], "gpu(device = 0)");
    assert_eq!(&source[gpu.args[0].span.clone()], "device = 0");
    let body = function(price).body.as_ref().unwrap();
    let [stmt] = &body.stmts[..] else { panic!() };
    assert!(stmt.attributes.is_empty());
    assert!(stmt.semicolon.is_none());
    let StmtImpl::Expr(Expr::Block(first)) = &stmt.stmt else {
        panic!()
    };
    assert_eq!(first.attributes[0].name, "std::io");
    assert_eq!(&source[first.braces.clone()], "{ print(x); }");
    let last = block(body.tail_expr().unwrap());
    assert_eq!(last.attributes[0].name, "std::math");
    assert_eq!(body.tail.as_ref().unwrap().span, last.span);
    assert_eq!(
        &source[last.span.clone()],
        "@std::math { let y = x * x; sqrt(y) }"
    );
    assert_eq!(&source[last.tail.as_ref().unwrap().span.clone()], "sqrt(y)");
}

#[test]
fn unit_tuple_prototypes_calls_and_block_continuations() {
    let source = r#"@intrinsic("print") func print(x: Any) -> ();
func noop() {}
func stop() -> () { return; }
func explicit() -> () { return (); }
let u: () = ();
let one = ((),);
let pair = ((), (1,));
let a = f();
let b = f(());
let c = f(@math { sqrt(x) });
let d = { { 1 } };
let e = { { 1 }; };
let k = { a }[i];
let r = @[A, B] { x } if p else @C { y };"#;
    let module = parse(source);
    let [
        print,
        noop,
        stop,
        explicit,
        u,
        one,
        pair,
        a,
        b,
        c,
        d,
        e,
        k,
        r,
    ] = &module.stmts[..]
    else {
        panic!("unexpected number of statements");
    };
    assert!(function(print).body.is_none());
    assert!(matches!(
        function(print).proto.return_type,
        Some(TypeExpr::Unit(_))
    ));
    assert_eq!(&source[print.semicolon.clone().unwrap()], ";");
    let empty = function(noop).body.as_ref().unwrap();
    assert!(empty.stmts.is_empty() && empty.tail.is_none());
    let ret = &function(stop).body.as_ref().unwrap().stmts[0];
    assert!(matches!(ret.stmt, StmtImpl::Return(None)));
    assert_eq!(&source[ret.span.clone()], "return;");
    let ret = &function(explicit).body.as_ref().unwrap().stmts[0];
    assert!(
        matches!(&ret.stmt, StmtImpl::Return(Some(Expr::Unit(span))) if &source[span.clone()] == "()")
    );
    assert!(matches!(
        u.stmt,
        StmtImpl::VarDecl(VarDecl {
            ty: Some(TypeExpr::Unit(_)),
            init: Some(Expr::Unit(_)),
            ..
        })
    ));
    assert!(matches!(init(one), Expr::Tuple(items) if matches!(&items[..], [Expr::Unit(_)])));
    assert!(
        matches!(init(pair), Expr::Tuple(items) if matches!(&items[..], [Expr::Unit(_), Expr::Tuple(inner)] if inner.len() == 1))
    );
    assert!(args(init(a)).is_empty());
    assert!(matches!(
        args(init(b)),
        [Argument {
            value: ArgumentValue::Expr(Expr::Unit(_)),
            ..
        }]
    ));
    let [arg] = args(init(c)) else { panic!() };
    assert!(
        matches!(&arg.value, ArgumentValue::Expr(Expr::Block(inner)) if inner.attributes[0].name == "math")
    );
    assert_eq!(&source[arg.span.clone()], "@math { sqrt(x) }");
    assert!(matches!(block(init(d)).tail_expr(), Some(Expr::Block(_))));
    let discarded = block(init(e));
    assert!(discarded.tail.is_none());
    assert_eq!(&source[discarded.stmts[0].semicolon.clone().unwrap()], ";");
    assert!(matches!(init(k), Expr::Index { target, .. } if matches!(**target, Expr::Block(_))));
    let Expr::Conditional(cond) = init(r) else {
        panic!()
    };
    assert_eq!(
        &source[cond.span.clone()],
        "@[A, B] { x } if p else @C { y }"
    );
    assert_eq!(block(&cond.then_value).attributes.len(), 2);
    assert_eq!(block(&cond.else_value).attributes[0].name, "C");
}

#[test]
fn nested_attributes_typed_generators_and_tensor_rows() {
    let source = "env helpers {}
@kernel(a=@inline, b=@unroll(factor=2))
func annotated() {}
let u: (() | [N]) = (() | i in N);
let pairs: ((f32,()) | [_]) = ((x[i], ()) | i in N, keep(i));
func magnitudes<F: Frame>(input: (f32 | F)) -> f32[..F] {
    [ @math { let z = v; abs(z) } | v in input ]
}
let z = f(({ let t = x[i]; t } | i in N), ());
let m = [1 2; 3 4];";
    let module = parse(source);
    let [helpers, annotated, u, pairs, magnitudes, z, m] = &module.stmts[..] else {
        panic!()
    };
    assert!(matches!(&helpers.stmt, StmtImpl::Env(env) if env.members.is_empty()));
    let [a, b] = &annotated.attributes[0].args[..] else {
        panic!()
    };
    for (arg, name, attr) in [(a, "a", "inline"), (b, "b", "unroll")] {
        assert_eq!(&source[arg.name.as_ref().unwrap().span.clone()], name);
        assert!(matches!(&arg.value, ArgumentValue::Attribute(nested) if nested.name == attr));
    }
    assert_eq!(&source[b.span.clone()], "b=@unroll(factor=2)");
    for binding in [u, pairs] {
        let StmtImpl::VarDecl(decl) = &binding.stmt else {
            panic!()
        };
        assert!(matches!(
            decl.ty,
            Some(TypeExpr::Comprehension {
                form: ComprehensionForm::Generator,
                ..
            })
        ));
        assert!(matches!(init(binding), Expr::Generator(_)));
    }
    let func = function(magnitudes);
    let Some(TypeExpr::Comprehension {
        form: ComprehensionForm::Materialized,
        frame: FramePattern::Axes(shape),
        ..
    }) = &func.proto.return_type
    else {
        panic!()
    };
    assert!(
        matches!(&shape.items[..], [Axis::Splice { span, .. }] if &source[span.clone()] == "..F")
    );
    let Some(Expr::Comprehension(comp)) = func.body.as_ref().unwrap().tail_expr() else {
        panic!()
    };
    assert_eq!(block(&comp.body).attributes[0].name, "math");
    let [first, second] = args(init(z)) else {
        panic!()
    };
    assert!(
        matches!(&first.value, ArgumentValue::Expr(Expr::Generator(g)) if block(&g.body).stmts.len() == 1)
    );
    assert!(matches!(second.value, ArgumentValue::Expr(Expr::Unit(_))));
    assert!(
        matches!(init(m), Expr::TensorLiteral { rows, .. } if rows.len() == 2 && rows.iter().all(|row| row.len() == 2))
    );
}

#[test]
fn static_interfaces_and_lexical_openings() {
    let library = parse(
        "@std::statistics
env financial {
    ..std::reduction;
    avg = mean;
    discount;
}
func discount(value: f32, factor: f32) -> f32 {
    value * factor
}",
    );
    assert!(library.file_env.is_none());
    assert!(library.stmts[1].attributes.is_empty());

    let client = parse(
        "@![std::math]
@[financial, gpu]
func monteCarlo<M,N>(
    prices: f32[M,N],
    strike: f32,
    factor: f32
) -> f32[M] {
    [
        {
            let payoff: (f32 | [N]) =
                (max(prices[i,j] - strike, 0.0) | j in N);
            discount(avg(payoff), factor)
        }
        | i in M
    ]
}
func positive(x: f32) -> f32 {
    max(x, 0.0)
}",
    );
    assert_eq!(client.stmts[0].attributes.len(), 2);
    assert!(client.stmts[1].attributes.is_empty());
    let body = function(&client.stmts[0]).body.as_ref().unwrap();
    let Some(Expr::Comprehension(outer)) = body.tail_expr() else {
        panic!()
    };
    assert!(matches!(
        init(&block(&outer.body).stmts[0]),
        Expr::Generator(_)
    ));

    let shader = parse(
        r#"@swizzle_set(chars = "xyzw")
struct Vec4 { x: f32, y: f32, z: f32, w: f32, }
env shader { Vec4; }
@shader
func reverse(v: Vec4) -> f32[3] { v.zyx }"#,
    );
    let body = function(&shader.stmts[2]).body.as_ref().unwrap();
    assert!(matches!(body.tail_expr(), Some(Expr::MemberAccess { .. })));

    let names = parse(
        "@std::statistics
env names { avg = mean; }
env both { ..std::statistics; avg = std::statistics::mean; }",
    );
    assert!(names.stmts[1].attributes.is_empty());
    let selection = parse(
        "env fast { sum = algorithms::tree_sum; }
env stable { sum = algorithms::kahan_sum; }
env selected { ..fast; ..stable; sum = algorithms::kahan_sum; }",
    );
    assert!(matches!(&selection.stmts[2].stmt, StmtImpl::Env(env) if env.members.len() == 3));

    let nested = parse(
        "@fast {
    sum(xs);                    // tree_sum
    @stable { sum(xs); }        // kahan_sum
    sum(xs);                    // tree_sum
}",
    );
    let StmtImpl::Expr(Expr::Block(outer)) = &nested.stmts[0].stmt else {
        panic!()
    };
    assert_eq!(outer.attributes[0].name, "fast");
    assert_eq!(outer.stmts.len(), 3);
    assert!(
        matches!(&outer.stmts[1].stmt, StmtImpl::Expr(Expr::Block(inner)) if inner.attributes[0].name == "stable")
    );
}

#[test]
fn normal_and_early_block_results() {
    let module = parse(
        "let value = { let n = 6; n * 7 };
let discarded: () = { let n = 6; n * 7; };
let empty: () = {};
let explicit: () = { () };",
    );
    let [value, discarded, empty, explicit] = &module.stmts[..] else {
        panic!()
    };
    assert!(matches!(
        block(init(value)).tail_expr(),
        Some(Expr::Binary { .. })
    ));
    assert_eq!(block(init(discarded)).stmts.len(), 2);
    assert!(block(init(discarded)).tail.is_none());
    assert!(block(init(empty)).tail.is_none());
    assert!(matches!(
        block(init(explicit)).tail_expr(),
        Some(Expr::Unit(_))
    ));

    let module = parse(
        "func total<N>(xs: f32[N], accurate: bool) -> f32 {
    return @stable {
        sum(xs[i] | i in N)
    } if accurate else @fast {
        sum(xs[i] | i in N)
    };
}",
    );
    let body = function(&module.stmts[0]).body.as_ref().unwrap();
    assert!(matches!(
        body.stmts[0].stmt,
        StmtImpl::Return(Some(Expr::Conditional(_)))
    ));
    assert!(body.tail.is_none());

    let module = parse(
        "func score(x: f32, valid: bool) -> f32 {
    let y = x if valid else { return 0.0; };
    y * y
}",
    );
    let body = function(&module.stmts[0]).body.as_ref().unwrap();
    let Expr::Conditional(cond) = init(&body.stmts[0]) else {
        panic!()
    };
    assert!(matches!(
        block(&cond.else_value).stmts[0].stmt,
        StmtImpl::Return(Some(_))
    ));
    assert!(matches!(body.tail_expr(), Some(Expr::Binary { .. })));
}

#[test]
fn blocks_as_cells_in_constructors_generators_and_consumers() {
    let module = parse(
        "func materialize<T: Atom, F: Frame, C: Shape>(
    input: (T[..C] | F)
) -> T[..F, ..C] {
    [ { let out = cell; out } | cell in input ]
}
let g: (f32 | [N]) = (@math { let v = a[i]; v * v } | i in 0..N);
let total = sum({ let v = a[i]; v * v } | i in N);
let picked = [ { let row = rows[i]; row } | i in selected ];",
    );
    let [materialize, g, total, picked] = &module.stmts[..] else {
        panic!()
    };
    let body = function(materialize).body.as_ref().unwrap();
    let Some(Expr::Comprehension(output)) = body.tail_expr() else {
        panic!()
    };
    let Expr::Generator(generator) = init(g) else {
        panic!()
    };
    assert!(matches!(
        generator.qualifiers[0],
        Qualifier::Bind {
            source: Expr::Range(_),
            ..
        }
    ));
    let ArgumentValue::Expr(Expr::Generator(consumed)) = &args(init(total))[0].value else {
        panic!()
    };
    let Expr::Comprehension(rows) = init(picked) else {
        panic!()
    };
    for qualified in [output, generator, consumed, rows] {
        let cell = block(&qualified.body);
        assert_eq!(cell.stmts.len(), 1);
        assert!(cell.tail.is_some());
        assert_eq!(qualified.qualifiers.len(), 1);
    }
}

#[test]
fn accept_syntax_before_name_type_and_control_flow_checks() {
    for input in [
        "@unknown func f() {}",
        "@![gpu] func f() {}",
        "@financial(1) func f() {}",
        "env E { x; x = y; }",
        "env A { ..B; } env B { ..A; }",
        r#"@swizzle_set(chars="xy") func f() {}"#,
        "let y = 1 if p else {};",
        "func f() -> f32 { 1.0; }",
        "let t = [ { print(i); } | i in N ];",
    ] {
        let module = parse(input);
        assert_eq!(
            module.stmts.last().unwrap().span.end,
            input.len(),
            "{input}"
        );
    }
}

#[test]
fn diagnose_at_the_bad_token_and_resume_at_the_next_declaration() {
    for (bad, token, message) in [
        ("@[] func f() {}", "]", "attribute group"),
        ("@![]", "]", "environment path"),
        ("@![gpu(device=0)]", "(", "only environment paths"),
        ("@[A,,B] {}", ",", "attribute group"),
        ("@std:: {}", "{", "path segment"),
        ("@E;", ";", "target"),
        ("func f() {} @![A]", "@", "first"),
        ("@![A] @![B] func f() {}", "@", "header"),
        ("import a::b;", "import", "Import"),
        ("env { ..A; }", "{", "environment name"),
        ("env E = { x; };", "=", "'{'"),
        ("env E { ..; }", ";", "environment path"),
        ("env E { ..A; print(x); }", "(", "static members"),
        ("@A { ..B; }", "..", "spread"),
        ("env E { x = f(); }", "(", "static path"),
        ("env E { a, b; }", ",", "';'"),
        ("env E { x }", "}", "';'"),
        ("let E = env { ..A; };", "env", "value expression"),
        ("let x = @A y;", "y", "block"),
        ("let x = { a b };", "b", "';'"),
        ("let x = { let y = 1 };", "}", "';'"),
        ("let x = (,);", ",", "tuple"),
        ("let x: f32[{ 1 }];", "{", "dimension"),
        ("let x: (T, U | [N]);", "|", "tuple cell"),
        ("let x = { a } if p;", ";", "'else'"),
    ] {
        let start = bad.rfind(token).unwrap();
        for suffix in ["", "\nfunc next() {}"] {
            let input = format!("{bad}{suffix}");
            let result = Parser::new(&input, &mut Interner::new()).parse();
            assert!(result.has_errors(), "accepted {input}");
            let error = result.errors()[0];
            assert_eq!(error.span, start..start + token.len(), "{input}: {error:?}");
            assert!(error.message.contains(message), "{input}: {error:?}");
            if !suffix.is_empty() {
                let module = result.output.unwrap();
                let next = function(module.stmts.last().unwrap());
                assert_eq!(&input[next.proto.name.span.clone()], "next", "{input}");
                assert_eq!(
                    &input[next.body.as_ref().unwrap().span.clone()],
                    "{}",
                    "{input}"
                );
            }
        }
    }
}
