use std::fs::File;
use std::path::Path;
use std::process::{Command, Output};

fn run(option: &str, case: impl AsRef<Path>) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kuaic"))
        .arg(option)
        .arg(case.as_ref())
        .output()
        .unwrap()
}

#[test]
fn emits_each_stage_without_running_the_program() {
    insta::glob!("cases/emit/*.ku", |path| {
        for stage in ["hir", "mir", "bytecode"] {
            let output = run(&format!("--emit={stage}"), path);
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(output.stderr.is_empty());
            let text = String::from_utf8(output.stdout).unwrap();
            insta::assert_snapshot!(stage, text);
        }
    });
}

#[test]
fn stdin_and_file_emit_identical_ir() {
    let path = "tests/cases/emit/branch.ku";
    let output = Command::new(env!("CARGO_BIN_EXE_kuaic"))
        .args(["--emit=hir", "-"])
        .stdin(File::open(path).unwrap())
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    assert_eq!(output.stdout, run("--emit=hir", path).stdout);
}

#[test]
fn compiles_the_standard_library_print_declaration() {
    let output = Command::new(env!("CARGO_BIN_EXE_kuaic"))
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
    let hir = run(
        "--emit=hir",
        Path::new(root.trim_end()).join("std/io/print.ku"),
    );
    assert!(
        hir.status.success(),
        "{}",
        String::from_utf8_lossy(&hir.stderr)
    );
    assert!(
        String::from_utf8(hir.stdout)
            .unwrap()
            .contains(r#"extern @0 = "sys_print"(Any) -> Unit"#)
    );
}

#[test]
fn check_is_silent_on_success() {
    let output = run("--check", "tests/cases/emit/branch.ku");
    assert!(output.status.success());
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
}

#[test]
fn errors_go_to_stderr_without_partial_ir() {
    for option in ["--check", "--emit=hir", "--emit=mir", "--emit=bytecode"] {
        let output = run(option, "tests/cases/invalid.ku");
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let errors = String::from_utf8(output.stderr).unwrap();
        assert!(
            errors.contains("invalid.ku:1:9") && errors.contains("missing"),
            "{errors}"
        );
        assert!(
            errors.contains("invalid.ku:2:1") && errors.contains("other"),
            "{errors}"
        );
    }
}
