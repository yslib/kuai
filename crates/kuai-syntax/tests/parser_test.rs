use std::fmt::Write;
use std::path::Path;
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

#[test]
fn test_parser() {
    kuai_test::cases("syntax", |path| {
        // Diagnostics use byte ranges in the LF source stored in Git.
        let input = kuai_test::read_case(path).replace("\r\n", "\n");
        let dir = path.parent().unwrap();
        if dir.ends_with("valid") {
            let ast = valid_ast(path, &input);
            let crlf = input.replace('\n', "\r\n");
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
            let mut recovered = String::new();
            for line in print_ast(&module, &interner).lines() {
                // Empty field lists can leave an indented blank line.
                if !line.trim().is_empty() {
                    recovered.push_str(line);
                }
                recovered.push('\n');
            }
            if recovered.is_empty() {
                recovered.push_str("<empty module>");
            }
            kuai_test::snapshot(path, "ast", &recovered);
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
