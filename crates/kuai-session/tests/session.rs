use kuai_session::{Compiler, EvalError, Io, Session, Severity};
use std::fmt::Write;
use std::io;
use std::path::Path;

fn step(session: &mut Session, path: &Path, text: &mut String) {
    let source = kuai_test::read_case(path).replace("\r\n", "\n");
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let evaluation = session.eval(
        &source,
        &mut Io::new(&mut io::empty(), &mut stdout, &mut stderr),
    );

    // An updated snapshot must not turn a different failure into a passing step.
    let stem = Path::new(path.file_stem().unwrap());
    let expected = stem.extension().map_or("ok", |ext| ext.to_str().unwrap());
    let actual = match &evaluation.result {
        Ok(_) => "ok",
        Err(EvalError::Incomplete) => "incomplete",
        Err(EvalError::Compile) => "compile",
        Err(EvalError::Runtime(_)) => "runtime",
    };
    assert_eq!(actual, expected, "{}: {evaluation:?}", path.display());
    if matches!(
        evaluation.result,
        Err(EvalError::Compile | EvalError::Incomplete)
    ) {
        assert!(
            evaluation
                .diagnostics
                .iter()
                .any(|d| matches!(d.severity, Severity::Error)),
            "missing error diagnostic: {}",
            path.display()
        );
        assert!(
            stdout.is_empty() && stderr.is_empty(),
            "unexpected output: {}",
            path.display()
        );
    }

    writeln!(text, "[{}]", path.file_name().unwrap().to_str().unwrap()).unwrap();
    writeln!(text, "stdout: {:?}", String::from_utf8(stdout).unwrap()).unwrap();
    writeln!(text, "stderr: {:?}", String::from_utf8(stderr).unwrap()).unwrap();
    match evaluation.result {
        Ok(value) => writeln!(text, "value: {value:?}"),
        Err(error) => writeln!(text, "error: {error}"),
    }
    .unwrap();
    for diagnostic in evaluation.diagnostics {
        writeln!(
            text,
            "[{:?}] {:?}: {}",
            diagnostic.severity, diagnostic.span, diagnostic.message
        )
        .unwrap();
        for related in diagnostic.related {
            writeln!(text, "  {:?}: {}", related.span, related.message).unwrap();
        }
    }
}

#[test]
fn sessions() {
    kuai_test::scenarios("session", |dir, steps| {
        let mut session = Session::new(Compiler::new());
        let mut text = String::new();
        for path in steps {
            step(&mut session, path, &mut text);
        }
        kuai_test::snapshot(dir, "session", &text);
    });
}
