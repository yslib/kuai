use std::fs::File;
use std::path::Path;
use std::process::{Command, Output};

fn run(option: &str, case: impl AsRef<Path>) -> Output {
    // Pass only the file name so diagnostics are independent of the checkout path.
    let path = case.as_ref();
    Command::new(env!("CARGO_BIN_EXE_kuaic"))
        .current_dir(path.parent().unwrap())
        .arg(option)
        .arg(path.file_name().unwrap())
        .output()
        .unwrap()
}

fn run_stdin(option: &str, path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kuaic"))
        .args([option, "-"])
        .stdin(File::open(path).unwrap())
        .output()
        .unwrap()
}

fn compile(path: &Path, option: &str) -> String {
    let file = run(option, path);
    let stdin = run_stdin(option, path);
    for (input, output) in [("file", &file), ("stdin", &stdin)] {
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "kuaic {option} {} via {input} ({}): {}",
            path.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let text = String::from_utf8(file.stdout).unwrap();
    assert_eq!(
        String::from_utf8(stdin.stdout).unwrap(),
        text,
        "{option} {}",
        path.display()
    );
    text
}

#[test]
fn emits_each_stage_without_running_the_program() {
    kuai_test::cases("ir", |path| {
        assert!(
            compile(path, "--check").is_empty(),
            "--check printed output for {}",
            path.display()
        );
        for stage in ["hir", "mir", "lir", "bytecode"] {
            let text = compile(path, &format!("--emit={stage}"));
            kuai_test::snapshot(path, stage, &text);
        }
    });
}

#[test]
fn syntax_outputs_stop_before_name_resolution() {
    kuai_test::cases("kuaic/syntax", |path| {
        for stage in ["cst", "ast"] {
            kuai_test::snapshot(path, stage, &compile(path, &format!("--emit={stage}")));
        }
    });
}

#[test]
fn syntax_errors_keep_the_recovered_cst_only() {
    kuai_test::cases("kuaic/recovery", |path| {
        let output = run("--emit=cst", path);
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(output.stderr, run("--check", path).stderr);
        kuai_test::snapshot(path, "cst", &String::from_utf8(output.stdout).unwrap());
        assert_eq!(
            diagnostics(path, "--emit=ast"),
            diagnostics(path, "--check")
        );
    });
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
            .contains(r#"intrinsic @0 = "print"(Any) -> Unit"#)
    );
}

fn diagnostics(path: &Path, option: &str) -> String {
    let file = run(option, path);
    let stdin = run_stdin(option, path);
    for (input, output) in [("file", &file), ("stdin", &stdin)] {
        let case = path.display();
        assert_eq!(output.status.code(), Some(1), "{option} {case} via {input}");
        assert!(
            output.stdout.is_empty(),
            "{option} {case} via {input} emitted partial IR"
        );
    }
    let errors = String::from_utf8(file.stderr).unwrap();
    assert!(errors.contains(": error: "), "{}: {errors}", path.display());
    let name = path.file_name().unwrap().to_str().unwrap();
    let mut expected = String::new();
    for line in errors.split_inclusive('\n') {
        expected.push('-');
        expected.push_str(line.strip_prefix(name).unwrap());
    }
    assert_eq!(
        String::from_utf8(stdin.stderr).unwrap(),
        expected,
        "{option} {}",
        path.display()
    );
    errors
}

#[test]
fn errors_go_to_stderr_without_partial_ir() {
    kuai_test::cases("kuaic/fail", |path| {
        let errors = diagnostics(path, "--check");
        for option in ["--emit=hir", "--emit=mir", "--emit=lir", "--emit=bytecode"] {
            assert_eq!(
                diagnostics(path, option),
                errors,
                "{option} {}",
                path.display()
            );
        }
        kuai_test::snapshot(path, "diag", &errors);
    });
}
