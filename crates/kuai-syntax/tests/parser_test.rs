use std::fmt::Write;
use syntax::name::Interner;
use syntax::parser::Parser;
use syntax::pretty::print_ast;

#[test]
fn test_parser() {
    insta::glob!("**/*.ku", |path| {
        let input = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
        let mut interner = Interner::new();
        let result = Parser::new(&input, &mut interner).parse();

        if path.parent().unwrap().ends_with("invalid") {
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
            insta::assert_snapshot!(diagnostics);
        } else {
            assert!(
                result.is_ok(),
                "{}: {:?}",
                path.display(),
                result.diagnostics
            );
            let pretty_output = print_ast(&result.output.unwrap(), &interner);
            insta::assert_snapshot!(pretty_output);
        }
    });
}

#[test]
fn lexical_error_does_not_truncate_input() {
    let source = include_str!("cases/lexical/invalid/invalid_token_between_statements.ku");
    let mut interner = Interner::new();
    let result = Parser::new(source, &mut interner).parse();
    assert!(result.has_errors());
    assert_eq!(result.output.unwrap().stmts.len(), 2);
}

#[test]
fn crlf_line_endings_parse_like_lf() {
    let lf = include_str!("cases/expression/valid/crlf_line_endings.ku").replace("\r\n", "\n");
    let crlf = lf.replace('\n', "\r\n");
    let mut interner = Interner::new();
    let lf = Parser::new(&lf, &mut interner).parse();
    let crlf = Parser::new(&crlf, &mut interner).parse();
    assert!(lf.is_ok(), "{:?}", lf.diagnostics);
    assert!(crlf.is_ok(), "{:?}", crlf.diagnostics);
    assert_eq!(
        print_ast(&lf.output.unwrap(), &interner),
        print_ast(&crlf.output.unwrap(), &interner),
    );
}

#[test]
fn invalid_index_separator_preserves_next_index_and_statement() {
    use syntax::ast::{Expr, StmtImpl};

    let source = include_str!("cases/expression/invalid/index_separator.ku");
    let mut interner = Interner::new();
    let result = Parser::new(source, &mut interner).parse();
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

    let source = include_str!("cases/conditional/invalid/missing_else.ku");
    let mut interner = Interner::new();
    let result = Parser::new(source, &mut interner).parse();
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
