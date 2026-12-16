use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

fn tool() -> Command {
    Command::new(env!("CARGO_BIN_EXE_kuaifmt"))
}

#[test]
fn check_write_and_check_again() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("test.ku");
    fs::write(&file, "let x=1;").unwrap();

    let checked = tool().arg("--check").arg(&file).output().unwrap();
    assert_eq!(checked.status.code(), Some(1));
    assert_eq!(fs::read_to_string(&file).unwrap(), "let x=1;");

    let applied = tool().arg(&file).output().unwrap();
    assert!(applied.status.success());
    assert_eq!(fs::read_to_string(&file).unwrap(), "let x = 1;\n");

    let checked = tool().arg("--check").arg(&file).output().unwrap();
    assert!(checked.status.success());
}

#[test]
fn invalid_batch_leaves_every_file_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let valid = dir.path().join("a.ku");
    let invalid = dir.path().join("b.ku");
    fs::write(&valid, "let x=1;").unwrap();
    fs::write(&invalid, "let x=;").unwrap();
    let result = tool().arg(dir.path()).output().unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert_eq!(fs::read_to_string(valid).unwrap(), "let x=1;");
    assert_eq!(fs::read_to_string(invalid).unwrap(), "let x=;");
}

#[test]
fn editor_stdin_mode() {
    let mut child = tool()
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"let x=1;").unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    assert_eq!(result.stdout, b"let x = 1;\n");
}

#[test]
fn stdout_does_not_change_input() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("test.ku");
    fs::write(&file, "let x=1;").unwrap();
    let result = tool().arg("--stdout").arg(&file).output().unwrap();
    assert!(result.status.success());
    assert_eq!(result.stdout, b"let x = 1;\n");
    assert_eq!(fs::read_to_string(file).unwrap(), "let x=1;");
}

#[test]
fn help_exposes_the_formatter_directly() {
    let result = tool().arg("--help").output().unwrap();
    assert!(result.status.success());
    let help = String::from_utf8(result.stdout).unwrap();
    assert!(help.contains("Usage: kuaifmt"));
    assert!(help.contains("--check"));
    assert!(!help.contains("Commands:"));
}

#[test]
fn recursive_discovery_is_deduplicated_and_skips_build_outputs() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for dir in ["src", ".git", "target"] {
        fs::create_dir(root.join(dir)).unwrap();
    }
    let file = root.join("src/script.ku");
    fs::write(&file, "let a=1;").unwrap();
    for path in [".git/index.ku", "target/bad.ku", "src/ignored.txt"] {
        fs::write(root.join(path), "invalid").unwrap();
    }
    let result = tool().arg("--check").arg(root).arg(&file).output().unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(String::from_utf8(result.stdout).unwrap().lines().count(), 1);
    assert!(tool().arg(root).output().unwrap().status.success());
    assert_eq!(fs::read_to_string(file).unwrap(), "let a = 1;\n");
}

#[test]
fn stdin_check_and_error_do_not_emit_source() {
    for (source, code) in [
        ("let a = 1;\n", 0),
        ("let a=1;", 1),
        ("// 说明\r\nlet a = ;", 2),
    ] {
        let mut child = tool()
            .arg("--check")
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
        let result = child.wait_with_output().unwrap();
        assert_eq!(result.status.code(), Some(code));
        assert!(result.stdout.is_empty());
        assert_eq!(result.stderr.is_empty(), code != 2);
        if code == 2 {
            assert!(
                String::from_utf8(result.stderr)
                    .unwrap()
                    .contains("<stdin>:2:9:")
            );
        }
    }
}
