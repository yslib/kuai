mod common;

use std::path::Path;

fn repl(path: &Path, source: String) -> (String, String) {
    let dir = std::env::temp_dir().join(format!(
        "kuai-repl-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir(&dir).unwrap();
    let (status, stdout, stderr) =
        common::run(common::kuai().current_dir(&dir), path, Some(source));
    std::fs::remove_dir(dir).unwrap();
    assert!(status.success(), "{} ({status}): {stderr}", path.display());
    (stdout, stderr)
}

fn check_repl(path: &Path) {
    let (stdout, stderr) = repl(path, kuai_test::read_case(path));
    let text = format!("stdout: {stdout:?}\nstderr: {stderr:?}");
    kuai_test::snapshot(path, "repl", &text);
}

#[test]
fn host_repl() {
    kuai_test::cases("repl/host", check_repl);
}

#[cfg(feature = "cpu")]
#[test]
fn cpu_repl() {
    kuai_test::cases("repl/cpu", check_repl);
}

#[test]
fn repl_accepts_the_standard_library_print_declaration() {
    let output = common::kuai()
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
    let path = Path::new("stdlib/print.ku");
    source.push_str(&kuai_test::read_fixture(path));
    let (out, err) = repl(path, source);
    assert!(err.is_empty(), "{err}");
    assert_eq!(out, "hello\n");
}
