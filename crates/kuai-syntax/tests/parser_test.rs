use std::fmt::Write;
use std::path::Path;
use syntax::cst;
use syntax::lexer::Token;
use syntax::name::Interner;
use syntax::parser::Parser;
use syntax::pretty::print_ast;

fn valid_ast(path: &Path, input: &str) -> String {
    let mut interner = Interner::new();
    let result = Parser::new(input, &mut interner).parse();
    assert!(
        result.is_ok(),
        "{}: {:?}",
        path.display(),
        result.diagnostics
    );
    print_ast(&result.output.unwrap(), &interner)
}

// A line break inside a string literal is part of its value.
fn with_crlf(input: &str) -> String {
    let tree = cst::parse(input).output.unwrap();
    let mut text = String::new();
    for token in tree.tokens() {
        if token.kind() == Token::Whitespace {
            text.push_str(&token.text().replace('\n', "\r\n"));
        } else {
            text.push_str(token.text());
        }
    }
    text
}

#[test]
fn test_parser() {
    kuai_test::cases("syntax", |path| {
        let input = kuai_test::read_case(path);
        let dir = path.parent().unwrap();
        if dir.ends_with("valid") {
            let ast = valid_ast(path, &input);
            let crlf = with_crlf(&input);
            assert_eq!(
                valid_ast(path, &crlf),
                ast,
                "CRLF changed {}",
                path.display()
            );
            kuai_test::snapshot(path, "ast", &ast);
        } else if dir.ends_with("invalid") {
            let mut interner = Interner::new();
            let result = Parser::new(&input, &mut interner).parse();
            assert!(
                result.has_errors(),
                "{} must report a syntax error",
                path.display()
            );
            let mut diagnostics = String::new();
            for diagnostic in &result.diagnostics {
                writeln!(
                    diagnostics,
                    "[{:?}] {:?}: {}",
                    diagnostic.severity, diagnostic.span, diagnostic.message
                )
                .unwrap();
            }
            kuai_test::snapshot(path, "diag", &diagnostics);
            let module = result
                .output
                .unwrap_or_else(|| panic!("{} lost the recovered module", path.display()));
            kuai_test::snapshot(path, "ast", &print_ast(&module, &interner));
        } else {
            panic!("expected a valid/ or invalid/ case, got {}", path.display());
        }
    });
}

#[test]
fn lexical_error_does_not_truncate_input() {
    let source = kuai_test::read_case("syntax/lexical/invalid/invalid_token_between_statements.ku");
    let mut interner = Interner::new();
    let result = Parser::new(&source, &mut interner).parse();
    assert!(result.has_errors());
    assert_eq!(result.output.unwrap().stmts.len(), 2);
}

#[test]
fn shape_of_binds_like_other_prefix_operators() {
    for (expr, expected) in [
        ("#x[i]", "(shape-of (index x i))"),
        ("(#x)[i]", "(index (shape-of x) i)"),
        ("#f(x).a", "(shape-of (member (call f x) a))"),
        ("#x ** 2 * y", "(* (shape-of (** x 2)) y)"),
        ("#(x + y)", "(shape-of (+ x y))"),
        ("!#x", "(! (shape-of x))"),
    ] {
        let source = format!("let s = {expr};");
        let ast = valid_ast(Path::new(expr), &source);
        assert_eq!(ast, format!("(module (let s {expected}))"), "{expr}");
    }
}

#[test]
fn shape_slots_preserve_source_ranges() {
    use syntax::ast::{Expr, ShapeSlot, StmtImpl};

    let source = "let [..batch, _, W,] = #image;";
    let module = Parser::new(source, &mut Interner::new())
        .parse()
        .output
        .unwrap();
    let StmtImpl::ShapeLet {
        pattern,
        value: Expr::ShapeOf(_),
    } = &module.stmts[0].stmt
    else {
        panic!("expected a shape pattern and a shape query");
    };
    let [
        ShapeSlot::Rest { name, span },
        ShapeSlot::Hole(hole),
        ShapeSlot::Name(width),
    ] = pattern.slots.as_slice()
    else {
        panic!("expected rest, hole and name");
    };
    assert_eq!(&source[pattern.span.clone()], "[..batch, _, W,]");
    assert_eq!(&source[span.clone()], "..batch");
    assert_eq!(&source[name.span.clone()], "batch");
    assert_eq!(&source[hole.clone()], "_");
    assert_eq!(&source[width.span.clone()], "W");
}

#[test]
fn shape_syntax_defers_name_resolution_and_solvability() {
    for source in [
        "func f(x: f32[N+1], y: f32[n], n: i64) -> f32[N];",
        "func f(x: f32[M*N,K/0,..A,..B]) -> f32[Q] where K == 0, K > 0;",
        "func f(n: f64, x: f32[n]) -> f32[n];",
        "let [..B,N,N,..C] = value;",
        "let [] = #x;",
    ] {
        let result = cst::parse(source);
        assert!(result.is_ok(), "{source}: {:?}", result.diagnostics);
    }
}

#[test]
fn shape_errors_preserve_the_following_declaration() {
    use syntax::ast::StmtImpl;

    for invalid in [
        "dim M, N;",
        "dim TILE : 8 = 64;",
        "let [N+1] = #x;",
        "let [a[i,j], B] = #x;",
        "let [M, ..B+1] = #x;",
        "let [M] = ;",
        "let [M, N] = #x",
        "let [M",
        "let [..] = #x;",
        "let [.._] = #x;",
        "let [M,N = #x;",
        "let [M,N];",
        "let [M]: Shape = #x;",
        "let s = #;",
        "let s = [..S,N];",
        "let x: f32[#a];",
        "func f(x: f32[N]) where #x == N;",
        "func f(s: ..S);",
        "func f() -> ..S;",
        "let x: f32[..#a];",
        "let x = [n | [n] in items];",
        "let x = [n | let [n] = #a];",
        "let x = [n | a in items, let [n+1] = #a];",
    ] {
        let source = format!("{invalid}\nlet survived = 1;");
        let mut interner = Interner::new();
        let result = Parser::new(&source, &mut interner).parse();
        assert!(result.has_errors(), "unexpectedly accepted {invalid}");
        let module = result.output.unwrap();
        let last = module.stmts.last().unwrap();
        let StmtImpl::VarDecl(var) = &last.stmt else {
            panic!("lost declaration after {invalid}")
        };
        assert_eq!(interner.resolve(&var.name.id), "survived", "{invalid}");
        assert_eq!(&source[last.span.clone()], "let survived = 1;", "{invalid}");
    }
}

#[test]
fn invalid_index_separator_preserves_next_index_and_statement() {
    use syntax::ast::{Expr, StmtImpl};

    let source = kuai_test::read_case("syntax/expression/invalid/index_separator.ku");
    let mut interner = Interner::new();
    let result = Parser::new(&source, &mut interner).parse();
    assert_eq!(result.errors().len(), 2);
    let stmts = result.output.unwrap().stmts;
    let StmtImpl::Expr(Expr::Comprehension(comp)) = &stmts[1].stmt else {
        panic!("expected a comprehension");
    };
    let Expr::Index { indices, .. } = &comp.body else {
        panic!("expected an index expression");
    };
    assert!(matches!(&indices[..], [_, Expr::Variable(id)] if &source[id.span.clone()] == "k"));
    assert_eq!(comp.qualifiers.len(), 1);
    assert!(matches!(stmts[2].stmt, StmtImpl::VarDecl(_)));
}

#[test]
fn missing_else_preserves_enclosing_syntax_and_next_statement() {
    use syntax::ast::{Expr, StmtImpl};

    let source = kuai_test::read_case("syntax/conditional/invalid/missing_else.ku");
    let mut interner = Interner::new();
    let result = Parser::new(&source, &mut interner).parse();
    assert_eq!(result.errors().len(), 3);
    let stmts = result.output.unwrap().stmts;
    let StmtImpl::Expr(Expr::Comprehension(comp)) = &stmts[1].stmt else {
        panic!("expected a comprehension after the first error");
    };
    assert_eq!(comp.qualifiers.len(), 1);
    let StmtImpl::Expr(Expr::Call { args, .. }) = &stmts[2].stmt else {
        panic!("expected a call after the second error");
    };
    assert_eq!(args.len(), 2);
    let StmtImpl::VarDecl(decl) = &stmts[3].stmt else {
        panic!("expected the next declaration");
    };
    let Some(Expr::Conditional(expr)) = &decl.init else {
        panic!("expected a complete conditional");
    };
    assert_eq!(&source[expr.span.clone()], "a if p else b");
}

#[test]
fn invalid_coordinates_preserve_the_following_declaration() {
    use syntax::ast::StmtImpl;

    for group in ["types", "comprehension"] {
        kuai_test::cases(&format!("syntax/{group}/invalid"), |path| {
            let source = kuai_test::read_case(path);
            let Some(start) = source.find("let survived:") else {
                return;
            };
            let module = Parser::new(&source, &mut Interner::new())
                .parse()
                .output
                .unwrap();
            let stmt = module.stmts.last().unwrap();
            let StmtImpl::VarDecl(var) = &stmt.stmt else {
                panic!("{}: lost the next declaration", path.display())
            };
            assert_eq!(
                stmt.span,
                start..source.trim_end().len(),
                "{}",
                path.display()
            );
            assert_eq!(&source[var.name.span.clone()], "survived");
        });
    }
}

#[test]
fn where_constraints_preserve_source_order_and_dimension_precedence() {
    use syntax::ast::{DimBinaryOp, DimCompareOp::*, DimConstraint, DimExpr, StmtImpl};

    let source = kuai_test::read_case("syntax/functions/valid/where_multiline.ku");
    let module = Parser::new(&source, &mut Interner::new())
        .parse()
        .output
        .unwrap();
    let StmtImpl::Function(f) = &module.stmts[0].stmt else {
        panic!("expected function")
    };
    let proto = &f.proto;
    let clause = proto.where_clause.as_ref().unwrap();
    assert_eq!(
        &source[proto.return_type.as_ref().unwrap().span().clone()],
        "f32[N % 16]"
    );
    assert_eq!(
        clause.span,
        source.find("where").unwrap()..source.rfind(',').unwrap() + 1
    );
    assert_eq!(proto.span, source.find("tile").unwrap()..clause.span.end);
    let items: Vec<_> = clause
        .constraints
        .iter()
        .map(|item| {
            let DimConstraint::Compare { op, span, .. } = item else {
                panic!("expected comparison")
            };
            (*op, &source[span.clone()])
        })
        .collect();
    assert_eq!(
        items,
        [
            (Le, "(N+1)*2 <= M"),
            (Eq, "N / 2 % 4 == K + 1"),
            (Lt, "0 < N"),
            (Ne, "M != 0"),
            (Ge, "N >= K"),
            (Gt, "N > 0"),
        ]
    );
    let DimConstraint::Compare {
        left:
            DimExpr::Binary {
                left,
                op: DimBinaryOp::Rem,
                ..
            },
        right: DimExpr::Binary {
            op: DimBinaryOp::Add,
            ..
        },
        ..
    } = &clause.constraints[1]
    else {
        panic!("expected remainder and sum")
    };
    assert!(matches!(
        **left,
        DimExpr::Binary {
            op: DimBinaryOp::Div,
            ..
        }
    ));
}

#[test]
fn a_where_clause_is_independent_of_the_return_type() {
    use syntax::ast::StmtImpl;

    for (case, has_clause) in [("declarations", false), ("where_no_return", true)] {
        let source = kuai_test::read_case(format!("syntax/functions/valid/{case}.ku"));
        let module = Parser::new(&source, &mut Interner::new())
            .parse()
            .output
            .unwrap();
        let StmtImpl::Function(f) = &module.stmts[0].stmt else {
            panic!("expected function")
        };
        assert!(f.proto.return_type.is_none());
        assert_eq!(f.proto.where_clause.is_some(), has_clause);
    }
}

#[test]
fn where_errors_preserve_the_following_function() {
    use syntax::ast::StmtImpl;

    kuai_test::cases("syntax/functions/invalid", |path| {
        let source = kuai_test::read_case(path);
        let Some(start) = source.find("func survived()") else {
            return;
        };
        let module = Parser::new(&source, &mut Interner::new())
            .parse()
            .output
            .unwrap();
        let stmt = module.stmts.last().unwrap();
        let StmtImpl::Function(f) = &stmt.stmt else {
            panic!("{}: lost next function", path.display())
        };
        assert_eq!(
            stmt.span,
            start..source.trim_end().len(),
            "{}",
            path.display()
        );
        assert_eq!(&source[f.proto.span.clone()], "survived()");
    });
}
