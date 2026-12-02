use syntax::ast::{Argument, Expr, Pattern, Qualifier, StmtImpl};
use syntax::name::Interner;
use syntax::parser::Parser;

fn expression(source: &str) -> Expr {
    let mut interner = Interner::new();
    let result = Parser::new(source, &mut interner).parse();
    assert!(result.is_ok(), "{source}: {:?}", result.diagnostics);
    let mut module = result.output.unwrap();
    let StmtImpl::Expr(expr) = module.stmts.remove(0).stmt else {
        panic!("expected expression statement");
    };
    expr
}

#[test]
fn matrix_and_reduction_share_qualifiers() {
    let Expr::Comprehension(outer) =
        expression("[sum(A[i,k] * B[k,j] | k in K) | i in I, j in J];")
    else {
        panic!("expected comprehension");
    };
    assert_eq!(outer.qualifiers.len(), 2);
    let Expr::Call { args, .. } = outer.body else {
        panic!("expected ordinary call");
    };
    let [Argument::Positional(Expr::Generator(inner))] = args.as_slice() else {
        panic!("expected single generator argument");
    };
    assert!(matches!(inner.qualifiers.as_slice(), [Qualifier::Bind { .. }]));
}

#[test]
fn dependent_range_filter_and_local_binding() {
    let Expr::Comprehension(expr) =
        expression("[x | i in N, j in 0..i+1 step 2, let x = A[i,j], x > 0];")
    else {
        panic!("expected comprehension");
    };
    assert!(matches!(
        expr.qualifiers.as_slice(),
        [Qualifier::Bind { .. }, Qualifier::Bind { source: Expr::Range(_), .. },
         Qualifier::Let { .. }, Qualifier::Filter(_)]
    ));
}

#[test]
fn nested_construction_and_tuple_pattern() {
    let Expr::Comprehension(expr) =
        expression("[[(i,j) | j in J] | i in I];")
    else {
        panic!("expected comprehension");
    };
    assert!(matches!(expr.body, Expr::Comprehension(_)));
    let Expr::Comprehension(expr) = expression("[x+y | (x,y) in pairs];") else {
        panic!("expected comprehension");
    };
    assert!(matches!(expr.qualifiers.as_slice(),
        [Qualifier::Bind { pattern: Pattern::Tuple(items), .. }] if items.len() == 2));
}

#[test]
fn generator_with_multiple_arguments_is_explicit() {
    let Expr::Call { args, .. } = expression("reduce(add, 0, (x | x in X));") else {
        panic!("expected call");
    };
    assert_eq!(args.len(), 3);
    assert!(matches!(&args[2], Argument::Positional(Expr::Generator(_))));
    for source in ["reduce(add, x | x in X);", "[x | ];", "[x | x > 0];", "[x | 1 in X];"] {
        let mut interner = Interner::new();
        let result = Parser::new(source, &mut interner).parse();
        assert!(result.has_errors(), "{source}");
    }
}

#[test]
fn matrix_literal_rows_survive_comprehension_parser() {
    let Expr::TensorLiteral { rows, .. } = expression("[1 2; 3 4];") else {
        panic!("expected tensor literal");
    };
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.len() == 2));
    let Expr::Comprehension(expr) = expression("[[1 2; 3 4] | k in K];") else {
        panic!("expected comprehension");
    };
    assert!(matches!(expr.body, Expr::TensorLiteral { .. }));
    let mut interner = Interner::new();
    let parsed = Parser::new("[1; x | x in X];", &mut interner).parse();
    assert!(parsed.has_errors());
}
