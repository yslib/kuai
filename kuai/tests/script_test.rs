use std::path::Path;
use std::process::{Command, Output};

fn run(case: &str) -> Output {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/cases")
        .join(case);
    Command::new(env!("CARGO_BIN_EXE_kuai"))
        .arg("--file")
        .arg(fixture)
        .env("NO_COLOR", "1")
        .env("NO_GRAPHICS", "0")
        .output()
        .unwrap()
}

fn cli_error(case: &str) -> String {
    let output = run(case);
    assert!(!output.status.success(), "{case} unexpectedly ran");
    assert!(output.stdout.is_empty(), "{case} wrote to stdout");
    String::from_utf8(output.stderr).unwrap()
}

fn cli_stdout(case: &str) -> String {
    let output = run(case);
    assert!(
        output.status.success(),
        "{case}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .replace("\r\n", "\n")
}

#[test]
fn cli_renders_undefined_name_at_the_source_location() {
    let stderr = cli_error("diagnostics/undefined_name.ku");
    assert!(stderr.contains("undefined variable 'missing'"), "{stderr}");
    assert!(stderr.contains("return missing;"), "{stderr}");
    assert!(stderr.contains("Here"), "{stderr}");
}

#[test]
fn scripts_report_all_errors_from_a_submission() {
    let stderr = cli_error("repl/several_errors.ku");
    assert!(stderr.contains("undefined variable 'missing'"), "{stderr}");
    assert!(
        stderr.contains("user-defined functions are not supported yet"),
        "{stderr}"
    );
    assert!(
        !stderr.to_lowercase().contains("compilation failed"),
        "{stderr}"
    );
}

#[test]
fn cli_renders_an_error_at_end_of_input() {
    let stderr = cli_error("diagnostics/end_of_input.ku");
    assert!(
        stderr.contains("Expected ';' at end of return statement"),
        "{stderr}"
    );
    assert!(stderr.contains("return 1"), "{stderr}");
    assert!(stderr.contains("stdin:1:9"), "{stderr}");
}

#[test]
fn cli_renders_both_declarations() {
    let stderr = cli_error("diagnostics/duplicate_declaration.ku");
    for expected in [
        "duplicate declaration 'x'",
        "let x = 1;",
        "let x = 2;",
        "also declared here",
    ] {
        assert!(stderr.contains(expected), "{stderr}");
    }
}

#[test]
fn cli_compiles_and_executes_local_assignments_and_control_flow() {
    assert_eq!(cli_stdout("control_flow.ku"), "4\n9\n");
}

#[test]
#[cfg(feature = "cpu")]
fn scripts_return_the_value_of_the_tail_expression() {
    assert_eq!(cli_stdout("repl/tail.ku"), "42\n");
}

#[cfg(feature = "cpu")]
#[test]
fn cli_runs_unary_builtins_without_binary_operations() {
    assert_eq!(
        cli_stdout("vendor_unary.ku"),
        include_str!("cases/vendor_unary.stdout").replace("\r\n", "\n")
    );
}

#[cfg(feature = "cpu")]
#[test]
fn cli_combines_aliased_unary_functions_with_binary_operations() {
    assert_eq!(cli_stdout("arithmetic/unary_alias.ku"), "3.5\n");
}

#[test]
fn cli_rejects_invalid_declarations_before_printing() {
    let stderr = cli_error("diagnostics/unary_signature.ku");
    assert!(
        stderr.contains("sqrt expects (Any)") && stderr.contains("f64"),
        "{stderr}"
    );
    let stderr = cli_error("diagnostics/unknown_extern.ku");
    assert!(stderr.contains("unknown external symbol 'add'"), "{stderr}");
    let stderr = cli_error("diagnostics/unknown_intrinsic.ku");
    assert!(
        stderr.contains("unknown intrinsic 'custom.print'"),
        "{stderr}"
    );
}

#[test]
fn extern_does_not_bind_a_vendor_intrinsic() {
    let stderr = cli_error("diagnostics/extern_builtin.ku");
    assert!(
        stderr.contains("unknown external symbol 'sqrt'"),
        "{stderr}"
    );
}

#[cfg(feature = "cpu")]
#[test]
fn cli_rejects_unsupported_unary_arguments() {
    let stderr = cli_error("arithmetic/unary_invalid_input.ku");
    assert!(stderr.contains("invalid argument for 'sqrt'"), "{stderr}");
    let stderr = cli_error("arithmetic/unary_bool_abs.ku");
    assert!(stderr.contains("invalid argument for 'abs'"), "{stderr}");
}

#[cfg(not(any(feature = "cpu", feature = "cuda")))]
#[test]
fn cli_reports_missing_vendor_for_unary_functions() {
    let stderr = cli_error("vendor_unary.ku");
    assert!(stderr.contains("'abs' requires a vendor"), "{stderr}");
}
