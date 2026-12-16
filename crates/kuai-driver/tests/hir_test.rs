use driver::lowering::hir;
use std::fmt::Write;
use syntax::name::Interner;
use syntax::parser::Parser;

#[test]
fn test_hir() {
    insta::glob!("cases/**/*.ku", |path| {
        // Diagnostic snapshots use byte offsets in the LF source stored in Git.
        let source = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
        let mut interner = Interner::new();
        let parsed = Parser::new(&source, &mut interner).parse();
        assert!(
            parsed.is_ok(),
            "HIR fixture {} must parse successfully: {:?}",
            path.display(),
            parsed.diagnostics
        );

        let lowered = hir::lower(&parsed.output.unwrap(), &interner);
        if path.parent().unwrap().ends_with("pass") {
            assert!(
                lowered.is_ok(),
                "{}: {:?}",
                path.display(),
                lowered.diagnostics
            );
            assert!(lowered.diagnostics.is_empty());
        } else {
            assert!(
                lowered.has_errors(),
                "{} must produce a semantic error",
                path.display()
            );
            assert!(
                lowered.output.is_none(),
                "erroneous HIR must not leave lowering"
            );
            let mut output = String::new();
            for diagnostic in &lowered.diagnostics {
                writeln!(
                    output,
                    "[{:?}] {:?}: {}",
                    diagnostic.severity, diagnostic.span, diagnostic.message
                )
                .unwrap();
                for related in &diagnostic.related {
                    writeln!(output, "  {:?}: {}", related.span, related.message).unwrap();
                }
            }
            insta::assert_snapshot!(output);
        }
    });
}
