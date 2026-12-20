use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn repl(source: &str) -> (String, String) {
    let dir = std::env::temp_dir().join(format!(
        "kuai-repl-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir(&dir).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_kuai"))
        .current_dir(&dir)
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let _ = std::fs::remove_file(dir.join("history.txt"));
    std::fs::remove_dir(dir).unwrap();
    assert!(output.status.success());
    (
        String::from_utf8(output.stdout)
            .unwrap()
            .replace("\r\n", "\n"),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn repl_reports_the_first_source_error_once_and_recovers() {
    let (out, err) = repl(include_str!("cases/repl/several_errors.ku"));
    assert_eq!(
        err.matches("undefined variable 'missing'").count(),
        1,
        "{err}"
    );
    assert!(
        !err.contains("Compilation failed")
            && !err.contains("external function")
            && !err.contains("user-defined functions"),
        "{err}"
    );
    assert!(out.lines().any(|line| line == "42"), "{out}");
}

#[test]
fn repl_accepts_the_standard_library_print_declaration() {
    let output = Command::new(env!("CARGO_BIN_EXE_kuai"))
        .current_dir(std::env::temp_dir())
        .arg("--print-libdir")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let root = String::from_utf8(output.stdout).unwrap();
    let mut source =
        std::fs::read_to_string(Path::new(root.trim_end()).join("std/io/print.ku")).unwrap();
    source.push_str(include_str!("cases/repl/print.ku"));
    let (out, err) = repl(&source);
    assert!(err.is_empty(), "{err}");
    assert_eq!(out, "hello\n");
}

#[test]
fn repl_keeps_variables_and_intrinsic_declarations() {
    let (out, err) = repl(include_str!("cases/repl/state.ku"));
    assert!(err.is_empty(), "{err}");
    assert_eq!(out, "41\n7\n");
}

#[test]
#[cfg(feature = "cpu")]
fn repl_reuses_globals_after_a_failed_submission_without_replaying_output() {
    let (out, err) = repl(include_str!("cases/repl/cpu.ku"));
    assert_eq!(
        err.matches("undefined variable 'missing'").count(),
        1,
        "{err}"
    );
    assert_eq!(out.lines().filter(|line| *line == "42").count(), 1, "{out}");
    assert!(out.lines().any(|line| line == "43"), "{out}");
}

#[test]
fn unsupported_function_is_diagnosed_at_its_name() {
    let (_, err) = repl(include_str!("cases/repl/function.ku"));
    assert!(
        err.contains("user-defined functions are not supported yet"),
        "{err}"
    );
    assert!(!err.contains("@extern"), "{err}");
}

#[test]
fn hand_typed_input_continues_until_syntax_is_complete() {
    let (out, err) = repl(include_str!("cases/repl/multiline.ku"));
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("21\n"), "{out}");
}

#[test]
fn blank_lines_do_not_end_an_open_block() {
    let (out, err) = repl(include_str!("cases/repl/blank_line.ku"));
    assert!(out.ends_with("1\n"), "{out}");
    assert!(err.is_empty(), "{err}");
}

#[test]
fn invalid_input_does_not_consume_the_next_submission() {
    let (out, err) = repl(include_str!("cases/repl/invalid_input.ku"));
    assert!(err.contains("Unexpected token"), "{err}");
    assert!(out.ends_with("42\n"), "{out}");
}

#[test]
fn end_of_input_reports_the_missing_operand_once() {
    let (_, err) = repl(include_str!("cases/repl/incomplete_expression.ku"));
    assert_eq!(
        err.matches("Expected expression at end of input").count(),
        1,
        "{err}"
    );
}

#[test]
#[cfg(feature = "cpu")]
fn repl_displays_only_the_unterminated_expression() {
    let (out, err) = repl(include_str!("cases/repl/tail.ku"));
    assert!(err.is_empty(), "{err}");
    assert!(out.ends_with("42\n") && !out.contains("41\n"), "{out}");
}

#[test]
#[cfg(feature = "cpu")]
fn expression_can_continue_across_blank_lines_and_comments() {
    let (out, err) = repl(include_str!("cases/repl/continue_expression.ku"));
    assert!(err.is_empty(), "{err}");
    assert!(out.ends_with("42\n"), "{out}");
}
