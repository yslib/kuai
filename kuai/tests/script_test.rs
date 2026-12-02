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

fn compilation_errors(case: &str) -> String {
    let output = run(case);
    assert!(!output.status.success(), "{case} unexpectedly ran");
    assert!(output.stdout.is_empty(), "{case} wrote to stdout");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn cli_renders_undefined_name_at_the_source_location() {
    let stderr = compilation_errors("diagnostics/undefined_name.ku");
    assert!(stderr.contains("undefined variable 'missing'"), "{stderr}");
    assert!(stderr.contains("return missing;"), "{stderr}");
    assert!(stderr.contains("Here"), "{stderr}");
}

#[test]
fn cli_renders_an_error_at_end_of_input() {
    let stderr = compilation_errors("diagnostics/end_of_input.ku");
    assert!(
        stderr.contains("Expected ';' at end of return statement"),
        "{stderr}"
    );
    assert!(stderr.contains("return 1"), "{stderr}");
    assert!(stderr.contains("stdin:1:9"), "{stderr}");
}

#[test]
fn cli_renders_both_declarations() {
    let stderr = compilation_errors("diagnostics/duplicate_declaration.ku");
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
    let output = run("control_flow.ku");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout)
            .unwrap()
            .replace("\r\n", "\n"),
        "4\n9\n"
    );
}
