use syntax::name::Interner;
use syntax::parser::Parser;
use syntax::pretty::print_ast;

#[test]
fn function_declarations_need_no_body_or_attribute() {
    use syntax::ast::StmtImpl;
    let mut interner = Interner::new();
    let parsed = Parser::new(
        "func plain(x: i64); @extern(\"sys_print\") func print(value: Any); func defined() {} print(1);",
        &mut interner,
    ).parse();
    assert!(parsed.is_ok(), "{:?}", parsed.diagnostics);
    let module = parsed.output.unwrap();
    assert_eq!(module.stmts.len(), 4);
    for stmt in &module.stmts[..2] {
        assert!(matches!(&stmt.stmt, StmtImpl::Function(function) if function.body.is_none()));
    }
    assert!(
        matches!(&module.stmts[2].stmt, StmtImpl::Function(function) if function.body.is_some())
    );
    assert_eq!(module.stmts[1].attributes[0].name, "extern");
}

#[test]
fn function_declaration_requires_a_terminator() {
    let mut interner = Interner::new();
    let parsed = Parser::new("func unfinished(x: i64)", &mut interner).parse();
    assert!(parsed.has_errors());
}

#[test]
fn test_parser() {
    insta::glob!("**/*.ku", |path| {
        eprintln!("Testing: {:?}", path);
        let input = std::fs::read_to_string(path).unwrap();
        let mut interner = Interner::new();
        let mut parser = Parser::new(&input, &mut interner);

        // Check if this is an invalid test case
        let is_invalid = path.to_str().unwrap().contains("/invalid/");

        let result = parser.parse();

        if is_invalid {
            // Invalid test case - snapshot the errors
            // let mut output = String::new();
            // for diag in &result.diagnostics {
            //     output.push_str(&format!(
            //         "[{:?}] {}:{} - {}\n",
            //         diag.severity, diag.span.start, diag.span.end, diag.message
            //     ));
            // }
            // insta::assert_snapshot!(output);
        } else {
            // Valid test case - snapshot the AST
            if let Some(module) = result.output {
                let pretty_output = print_ast(&module, &interner);
                insta::assert_snapshot!(pretty_output);
            }
        }
    });
}

#[test]
fn test_parser_unclosed_block_does_not_loop_forever() {
    let input = "func broken(a: i32) { let x = 1;";
    let mut interner = Interner::new();
    let mut parser = Parser::new(input, &mut interner);

    let result = parser.parse();

    assert!(
        result.diagnostics.len() < 100,
        "too many diagnostics ({}), possible infinite loop",
        result.diagnostics.len()
    );
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.message.contains("Expected '}' at end of block")),
        "missing expected unclosed block diagnostic"
    );
}

#[test]
fn lexical_errors_at_start_are_diagnostics() {
    for source in ["$", "$ return 2;"] {
        let mut interner = Interner::new();
        let result = Parser::new(source, &mut interner).parse();
        assert!(result.has_errors(), "{source} must not parse successfully");
        assert!(
            result
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.span == (0..1))
        );
    }
}

#[test]
fn lexical_errors_after_statements_do_not_silently_truncate_input() {
    let mut interner = Interner::new();
    let result = Parser::new("print(1); $ print(2);", &mut interner).parse();
    assert!(
        result.has_errors(),
        "invalid source must not parse successfully"
    );
    assert!(
        result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.span == (10..11))
    );
    assert_eq!(
        result.output.unwrap().stmts.len(),
        2,
        "parsing should continue after the invalid token"
    );
}

#[test]
fn unclosed_index_access_reports_an_error_without_panicking() {
    for source in ["return x[1;", "return x[1"] {
        let mut interner = Interner::new();
        let result = Parser::new(source, &mut interner).parse();
        assert!(result.has_errors());
        assert!(
            result
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("Expected ']'"))
        );
    }
}

#[test]
fn crlf_line_endings_parse_like_lf() {
    let mut interner = Interner::new();
    let lf = Parser::new("let x=1;\nreturn x;", &mut interner).parse();
    let crlf = Parser::new("let x=1;\r\nreturn x;", &mut interner).parse();
    assert!(lf.is_ok(), "{:?}", lf.diagnostics);
    assert!(crlf.is_ok(), "{:?}", crlf.diagnostics);
    assert_eq!(
        print_ast(&lf.output.unwrap(), &interner),
        print_ast(&crlf.output.unwrap(), &interner)
    );
}
