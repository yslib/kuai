mod common;

use std::path::Path;
use std::process::ExitStatus;

fn run(path: &Path, graphical: bool) -> (ExitStatus, String, String) {
    let mut command = common::kuai();
    if graphical {
        command.env("NO_GRAPHICS", "0");
    }
    common::run(command.arg("--file").arg(path), path, None)
}

fn check_script(path: &Path) {
    let (status, stdout, stderr) = run(path, false);
    let dir = path.parent().unwrap();
    let case = path.display();
    let exit = if dir.ends_with("pass") {
        assert!(stderr.is_empty(), "{case}: {stderr}");
        0
    } else if dir.ends_with("fail/compile") {
        assert!(stdout.is_empty(), "{case}: {stdout}");
        assert!(
            stderr.contains("Begin snippet for stdin"),
            "{case}: {stderr}"
        );
        1
    } else if dir.ends_with("fail/runtime") {
        assert!(
            stderr.starts_with("Error: runtime error at pc "),
            "{case}: {stderr}"
        );
        1
    } else {
        panic!("expected pass/, fail/compile/ or fail/runtime/, got {case}");
    };
    assert_eq!(status.code(), Some(exit), "{case}: {stderr}");
    let text = format!("exit: {exit}\nstdout: {stdout:?}\nstderr: {stderr:?}");
    kuai_test::snapshot(path, "run", &text);
}

#[test]
fn host_scripts() {
    kuai_test::cases("run/host", check_script);
}

#[cfg(feature = "cpu")]
#[test]
fn cpu_scripts() {
    kuai_test::cases("run/cpu", check_script);
}

#[test]
fn cli_renders_an_error_at_end_of_input() {
    let path = kuai_test::case_path("run/host/fail/compile/end_of_input.ku");
    let (status, stdout, stderr) = run(&path, true);
    assert_eq!(status.code(), Some(1));
    assert!(stdout.is_empty());
    assert!(stderr.contains("stdin:1:9"), "{stderr}");
}

#[cfg(not(any(feature = "cpu", feature = "cuda")))]
#[test]
fn cli_reports_missing_vendor_for_unary_functions() {
    let path = kuai_test::case_path("run/cpu/pass/vendor_unary.ku");
    let (status, stdout, stderr) = run(&path, false);
    assert_eq!(status.code(), Some(1));
    assert!(stdout.is_empty());
    assert!(stderr.contains("'abs' requires a vendor"), "{stderr}");
}
