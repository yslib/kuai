use syntax::ast::{DimBinaryOp, DimExpr, StmtImpl, TypeExpr};
use syntax::name::Interner;
use syntax::parser::Parser;

#[test]
fn shape_has_restricted_ast_and_precedence() {
    let mut interner = Interner::new();
    let result = Parser::new("func f(x: f32[N + 2 * M, (K - 1) / 2]);", &mut interner).parse();
    assert!(result.is_ok(), "{:?}", result.diagnostics);
    let module = result.output.unwrap();
    let StmtImpl::Function(function) = &module.stmts[0].stmt else {
        panic!("expected function");
    };
    let TypeExpr::Tensor { shape, .. } = &function.proto.params[0].ty else {
        panic!("expected tensor");
    };
    assert_eq!(shape.len(), 2);
    assert!(matches!(&shape[0], DimExpr::Binary {
        op: DimBinaryOp::Add, right, ..
    } if matches!(right.as_ref(), DimExpr::Binary { op: DimBinaryOp::Mul, .. })));
    assert!(matches!(&shape[1], DimExpr::Binary {
        op: DimBinaryOp::Div, left, ..
    } if matches!(left.as_ref(), DimExpr::Binary { op: DimBinaryOp::Sub, .. })));
}

#[test]
fn general_value_expressions_are_not_shape_expressions() {
    for shape in ["1.5", "true", "foo()", "x.y", "x[0]", "N < 2", "-1", "N +"] {
        let mut interner = Interner::new();
        let source = format!("func f(x: f32[{shape}]);");
        let result = Parser::new(&source, &mut interner).parse();
        assert!(result.has_errors(), "{source}");
    }
}
