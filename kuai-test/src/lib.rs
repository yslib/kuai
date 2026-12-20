//! Shared discovery and snapshot layout for Kuai language tests.
use std::path::{Path, PathBuf};

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus")
}

/// Resolve a name relative to `corpus/cases/` for a tool that takes a file path.
pub fn case_path(path: impl AsRef<Path>) -> PathBuf {
    corpus().join("cases").join(path)
}

/// Read a path from `cases` or a name relative to `corpus/cases/`, preserving line endings.
pub fn read_case(path: impl AsRef<Path>) -> String {
    read(case_path(path))
}

/// Read a script that needs test-specific setup and cannot run on its own.
pub fn read_fixture(path: impl AsRef<Path>) -> String {
    read(corpus().join("fixtures").join(path))
}

fn read(path: PathBuf) -> String {
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// Visit every script under `corpus/cases/<suite>` in path order.
pub fn cases(suite: &str, run: impl FnMut(&Path)) {
    visit(suite, "**/*.ku", run);
}

/// Visit one directory per scenario, with its scripts in filename order.
pub fn scenarios(suite: &str, mut run: impl FnMut(&Path, &[PathBuf])) {
    visit(suite, "[!.]*", |dir| {
        assert!(
            dir.is_dir(),
            "expected a scenario directory: {}",
            dir.display()
        );
        let mut steps = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            assert!(
                !path.is_dir(),
                "unexpected subdirectory: {}",
                path.display()
            );
            if path.extension().is_some_and(|ext| ext == "ku") {
                steps.push(path);
            }
        }
        assert!(!steps.is_empty(), "empty scenario: {}", dir.display());
        steps.sort();
        run(dir, &steps);
    });
}

fn visit(suite: &str, pattern: &str, mut run: impl FnMut(&Path)) {
    let corpus = corpus();
    let cases = corpus.join("cases").join(suite);
    let cases = cases
        .canonicalize()
        .unwrap_or_else(|error| panic!("{}: {error}", cases.display()));
    let snapshots = corpus.join("snapshots").join(suite);
    insta::glob!(&cases, pattern, |path| {
        let relative = path.strip_prefix(&cases).unwrap();
        let mut settings = insta::Settings::clone_current();
        // Mirror the input directories so adding a sibling cannot rename old snapshots.
        settings.set_snapshot_path(snapshots.join(relative.parent().unwrap()));
        settings.remove_snapshot_suffix();
        settings.set_prepend_module_to_snapshot(false);
        settings.set_omit_expression(true);
        settings.bind(|| run(path));
    });
}

/// Compare one output of a script or scenario with `<stem>.<kind>.snap`.
pub fn snapshot(path: &Path, kind: &str, text: &str) {
    let name = if path.is_dir() {
        path.file_name()
    } else {
        path.file_stem()
    };
    let stem = name.unwrap().to_str().unwrap();
    insta::assert_snapshot!(format!("{stem}.{kind}"), text);
}
