use kuai_session::{Compiler, EvalError, Evaluation, Io, Session, Value};
use std::io;

fn eval(session: &mut Session, source: &str) -> Evaluation {
    session.eval(
        source,
        &mut Io::new(&mut io::empty(), &mut io::sink(), &mut io::sink()),
    )
}

const INIT: &str = include_str!("cases/init.ku");
const READ: &str = include_str!("cases/read.ku");
const PRINT: &str = include_str!("cases/print.ku");

#[test]
fn eval_returns_the_tail_value_and_discards_terminated_expressions() {
    let mut session = Session::new(Compiler::new());
    eval(&mut session, INIT).result.unwrap();
    let value = eval(&mut session, include_str!("cases/tail.ku"));
    assert_eq!(value.result.unwrap(), Value::Int(41));
    let discarded = eval(&mut session, include_str!("cases/discard.ku"));
    assert_eq!(discarded.result.unwrap(), Value::Unit);
}

#[test]
fn incomplete_input_keeps_its_diagnostics_but_never_executes() {
    let mut session = Session::new(Compiler::new());
    let partial = eval(&mut session, include_str!("cases/incomplete.ku"));
    assert!(matches!(partial.result, Err(EvalError::Incomplete)));
    assert!(!partial.diagnostics.is_empty());
    assert!(session.symbols().lookup("old").is_none());
    let invalid = eval(
        &mut session,
        include_str!("cases/invalid_then_incomplete.ku"),
    );
    assert!(matches!(invalid.result, Err(EvalError::Compile)));
}

#[test]
fn shared_program_checks_inputs_before_output_and_reads_the_target_session() {
    let compiler = Compiler::new();
    let mut a = Session::new(compiler.clone());
    let mut b = Session::new(compiler.clone());
    eval(&mut a, INIT).result.unwrap();
    let compile = |source| compiler.compile_in(source, a.symbols()).output.unwrap();
    let read = compile(include_str!("cases/print_before_read.ku"));
    let call = compile(include_str!("cases/print_before_call.ku"));
    let assign = compile(include_str!("cases/assign_only.ku"));
    let redeclare = compile(include_str!("cases/redeclare.ku"));
    let init = compile(include_str!("cases/read_after_init.ku"));
    let mut output = Vec::new();
    let (mut input, mut error) = (io::empty(), io::sink());
    let mut io = Io::new(&mut input, &mut output, &mut error);
    for program in [&read, &call, &assign, &redeclare] {
        assert!(b.run(program, &mut io).is_err());
    }
    assert_eq!(b.run(&init, &mut io).unwrap(), Value::Int(7));
    assert!(matches!(
        eval(&mut b, PRINT).result,
        Err(EvalError::Compile)
    ));
    assert_eq!(a.run(&read, &mut io).unwrap(), Value::Int(41));
    assert_eq!(b.run(&read, &mut io).unwrap(), Value::Int(7));
    b.run(&call, &mut io).unwrap();
    assert_eq!(output, b"9\n9\n9\n7\n");
}

#[test]
fn reused_program_rejects_conflicting_names_in_the_target_session() {
    let compiler = Compiler::new();
    let mut a = Session::new(compiler.clone());
    let mut b = Session::new(compiler.clone());
    eval(&mut a, INIT).result.unwrap();
    eval(&mut b, include_str!("cases/other.ku")).result.unwrap();
    eval(&mut b, include_str!("cases/variable_conflict.ku"))
        .result
        .unwrap();
    let mut out = Vec::new();
    for source in [
        include_str!("cases/print_before_call.ku"),
        include_str!("cases/print_before_read.ku"),
    ] {
        let program = compiler.compile_in(source, a.symbols()).output.unwrap();
        let error = b
            .run(
                &program,
                &mut Io::new(&mut io::empty(), &mut out, &mut io::sink()),
            )
            .unwrap_err();
        assert!(error.message.contains("print"), "{error}");
    }
    assert!(out.is_empty());
}

#[test]
fn values_survive_the_program_that_loaded_their_constants() {
    let mut session = Session::new(Compiler::new());
    let mut output = Vec::new();
    let evaluation = session.eval(
        include_str!("cases/constants.ku"),
        &mut Io::new(&mut io::empty(), &mut output, &mut io::sink()),
    );
    assert_eq!(evaluation.result.unwrap(), Value::Unit);
    assert_eq!(output, b"42\n1.25\ntrue\n");
    let value = eval(&mut session, READ).result.unwrap();
    drop(session);
    assert_eq!(value, Value::String("Kuai\0runtime".into()));
}

#[test]
fn sessions_share_scripts_but_not_globals() {
    let compiler = Compiler::new();
    let mut a = Session::new(compiler.clone());
    let mut b = Session::new(compiler.clone());
    eval(&mut a, INIT).result.unwrap();
    eval(&mut b, include_str!("cases/other.ku")).result.unwrap();
    assert!(matches!(
        eval(&mut b, PRINT).result,
        Err(EvalError::Compile)
    ));
    let program = compiler
        .compile(include_str!("cases/standalone.ku"))
        .output
        .unwrap();
    for session in [&mut a, &mut b] {
        let (mut input, mut output, mut error) = (io::empty(), io::sink(), io::sink());
        let mut io = Io::new(&mut input, &mut output, &mut error);
        assert_eq!(session.run(&program, &mut io).unwrap(), Value::Int(7));
    }
    assert_eq!(eval(&mut a, READ).result.unwrap(), Value::Int(41));
    drop(a);
    assert_eq!(eval(&mut b, READ).result.unwrap(), Value::Int(99));
    assert!(!compiler.compile(READ).is_ok());
}

#[test]
fn parallel_sessions_share_code_and_keep_separate_output() {
    let compiler = Compiler::new();
    let program = compiler
        .compile(include_str!("cases/aliased_print.ku"))
        .output
        .unwrap();
    let worker = |init| {
        let mut session = Session::new(compiler.clone());
        let (mut input, mut output, mut error) = (io::empty(), Vec::new(), io::sink());
        let mut io = Io::new(&mut input, &mut output, &mut error);
        session.eval(INIT, &mut io).result.unwrap();
        session.eval(init, &mut io).result.unwrap();
        session.run(&program, &mut io).unwrap();
        session.eval(PRINT, &mut io).result.unwrap();
        output
    };
    std::thread::scope(|scope| {
        let a = scope.spawn(|| worker(include_str!("cases/redeclare.ku")));
        let b = scope.spawn(|| worker(include_str!("cases/other.ku")));
        assert_eq!(a.join().unwrap(), b"7\n41\n");
        assert_eq!(b.join().unwrap(), b"7\n99\n");
    });
}

#[test]
fn external_permissions_follow_the_session_and_the_symbol() {
    let compiler = Compiler::new();
    let source = include_str!("cases/aliased_print.ku");
    let program = compiler.compile(source).output.unwrap();
    let mut a = Session::new(compiler.clone()).with_allowed_externals(&["sys_print"]);
    let mut b = Session::new(compiler).with_allowed_externals(&["echo"]);
    let mut output = Vec::new();
    let (mut input, mut error) = (io::empty(), io::sink());
    let mut io = Io::new(&mut input, &mut output, &mut error);
    a.run(&program, &mut io).unwrap();
    let denied = b.run(&program, &mut io).unwrap_err();
    assert_eq!(denied.message, "external symbol 'sys_print' is not allowed");
    assert!(matches!(
        b.eval(INIT, &mut io).result,
        Err(EvalError::Runtime(_))
    ));
    assert!(matches!(eval(&mut b, READ).result, Err(EvalError::Compile)));
    a.run(&program, &mut io).unwrap();
    assert_eq!(output, b"7\n7\n");
}

#[test]
fn a_session_can_change_workers_and_output_streams() {
    let mut session = Session::new(Compiler::new());
    eval(&mut session, INIT).result.unwrap();
    for _ in 0..2 {
        session = std::thread::spawn(move || {
            let mut output = Vec::new();
            session
                .eval(
                    PRINT,
                    &mut Io::new(&mut io::empty(), &mut output, &mut io::sink()),
                )
                .result
                .unwrap();
            assert_eq!(output, b"41\n");
            session
        })
        .join()
        .unwrap();
    }
}

#[test]
fn globals_survive_redeclaration_and_obey_lexical_scope() {
    let mut s = Session::new(Compiler::new());
    for source in [INIT, INIT, include_str!("cases/redeclare.ku")] {
        eval(&mut s, source).result.unwrap();
    }
    for source in [
        include_str!("cases/shadow.ku"),
        include_str!("cases/early_return.ku"),
    ] {
        assert_eq!(eval(&mut s, source).result.unwrap(), Value::Int(41));
    }
    assert!(matches!(
        eval(&mut s, include_str!("cases/read_y.ku")).result,
        Err(EvalError::Compile)
    ));
    assert_eq!(
        eval(&mut s, include_str!("cases/assign.ku"))
            .result
            .unwrap(),
        Value::Int(41)
    );
    assert_eq!(eval(&mut s, READ).result.unwrap(), Value::Int(7));
    assert_eq!(
        eval(&mut s, include_str!("cases/read_y.ku"))
            .result
            .unwrap(),
        Value::Int(41)
    );
}

#[test]
fn failed_compile_or_bind_publishes_nothing() {
    let mut s = Session::new(Compiler::new());
    eval(&mut s, include_str!("cases/other.ku")).result.unwrap();
    let failure = eval(&mut s, include_str!("cases/compile_error.ku"));
    assert_eq!(failure.diagnostics.len(), 2);
    assert!(matches!(failure.result, Err(EvalError::Compile)));
    assert!(matches!(
        eval(&mut s, include_str!("cases/binding_error.ku")).result,
        Err(EvalError::Runtime(_))
    ));
    assert!(matches!(
        eval(&mut s, PRINT).result,
        Err(EvalError::Compile)
    ));
    assert_eq!(eval(&mut s, READ).result.unwrap(), Value::Int(99));
}

#[test]
fn conflicting_names_are_rejected_before_execution() {
    let mut s = Session::new(Compiler::new());
    eval(&mut s, INIT).result.unwrap();
    eval(&mut s, include_str!("cases/print_decl.ku"))
        .result
        .unwrap();
    for source in [
        include_str!("cases/duplicate.ku"),
        include_str!("cases/conflict.ku"),
        include_str!("cases/extern_conflict.ku"),
        include_str!("cases/variable_conflict.ku"),
    ] {
        assert!(
            matches!(eval(&mut s, source).result, Err(EvalError::Compile)),
            "{source}"
        );
    }
    assert_eq!(eval(&mut s, READ).result.unwrap(), Value::Int(41));
    eval(&mut s, PRINT).result.unwrap();
}

#[test]
fn a_failed_initializer_only_leaves_completed_declarations_visible() {
    let mut s = Session::new(Compiler::new());
    let source = include_str!("cases/partial_initialization.ku");
    assert!(matches!(
        eval(&mut s, source).result,
        Err(EvalError::Runtime(_))
    ));
    assert_eq!(eval(&mut s, READ).result.unwrap(), Value::Int(7));
    eval(&mut s, PRINT).result.unwrap();
    let missing = eval(&mut s, include_str!("cases/read_y.ku"));
    assert!(matches!(missing.result, Err(EvalError::Compile)));
    assert_eq!(missing.diagnostics[0].message, "undefined variable 'y'");
}

#[test]
fn runtime_errors_keep_only_completed_writes() {
    let mut s = Session::new(Compiler::new());
    eval(&mut s, INIT).result.unwrap();
    for source in [
        include_str!("cases/runtime_error.ku"),
        include_str!("cases/bad_initializer.ku"),
    ] {
        assert!(matches!(
            eval(&mut s, source).result,
            Err(EvalError::Runtime(_))
        ));
        assert_eq!(eval(&mut s, READ).result.unwrap(), Value::Int(7));
    }
}
