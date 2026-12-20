use kuai_session::{Compiler, EvalError, Evaluation, Io, Session, Value};
use std::io;

fn fixture(name: &str) -> String {
    kuai_test::read_fixture(format!("session/{name}.ku"))
}

fn eval(session: &mut Session, source: &str) -> Evaluation {
    session.eval(
        source,
        &mut Io::new(&mut io::empty(), &mut io::sink(), &mut io::sink()),
    )
}

#[test]
fn shared_program_checks_inputs_before_output_and_reads_the_target_session() {
    let compiler = Compiler::new();
    let mut a = Session::new(compiler.clone());
    let mut b = Session::new(compiler.clone());
    eval(&mut a, &fixture("init")).result.unwrap();
    let compile = |name| {
        compiler
            .compile_in(&fixture(name), a.symbols())
            .output
            .unwrap()
    };
    let read = compile("print_before_read");
    let call = compile("print_before_call");
    let assign = compile("assign_only");
    let redeclare = compile("redeclare");
    let init = compile("read_after_init");
    let mut output = Vec::new();
    let (mut input, mut error) = (io::empty(), io::sink());
    let mut io = Io::new(&mut input, &mut output, &mut error);
    for program in [&read, &call, &assign, &redeclare] {
        assert!(b.run(program, &mut io).is_err());
    }
    assert_eq!(b.run(&init, &mut io).unwrap(), Value::Int(7));
    assert!(matches!(
        eval(&mut b, &fixture("print")).result,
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
    eval(&mut a, &fixture("init")).result.unwrap();
    eval(&mut b, &fixture("other")).result.unwrap();
    eval(&mut b, &fixture("variable_conflict")).result.unwrap();
    let mut out = Vec::new();
    for source in [&fixture("print_before_call"), &fixture("print_before_read")] {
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
    let source = kuai_test::read_case("session/constants/01_constants.ku");
    eval(&mut session, &source).result.unwrap();
    let value = eval(&mut session, &fixture("read")).result.unwrap();
    drop(session);
    assert_eq!(value, Value::String("Kuai\0runtime".into()));
}

#[test]
fn sessions_share_scripts_but_not_globals() {
    let compiler = Compiler::new();
    let mut a = Session::new(compiler.clone());
    let mut b = Session::new(compiler.clone());
    eval(&mut a, &fixture("init")).result.unwrap();
    eval(&mut b, &fixture("other")).result.unwrap();
    assert!(matches!(
        eval(&mut b, &fixture("print")).result,
        Err(EvalError::Compile)
    ));
    let program = compiler.compile(&fixture("standalone")).output.unwrap();
    for session in [&mut a, &mut b] {
        let (mut input, mut output, mut error) = (io::empty(), io::sink(), io::sink());
        let mut io = Io::new(&mut input, &mut output, &mut error);
        assert_eq!(session.run(&program, &mut io).unwrap(), Value::Int(7));
    }
    assert_eq!(
        eval(&mut a, &fixture("read")).result.unwrap(),
        Value::Int(41)
    );
    drop(a);
    assert_eq!(
        eval(&mut b, &fixture("read")).result.unwrap(),
        Value::Int(99)
    );
    assert!(!compiler.compile(&fixture("read")).is_ok());
}

#[test]
fn parallel_sessions_share_code_and_keep_separate_output() {
    let compiler = Compiler::new();
    let program = compiler.compile(&fixture("aliased_print")).output.unwrap();
    let worker = |init: &str| {
        let mut session = Session::new(compiler.clone());
        let (mut input, mut output, mut error) = (io::empty(), Vec::new(), io::sink());
        let mut io = Io::new(&mut input, &mut output, &mut error);
        session.eval(&fixture("init"), &mut io).result.unwrap();
        session.eval(&fixture(init), &mut io).result.unwrap();
        session.run(&program, &mut io).unwrap();
        session.eval(&fixture("print"), &mut io).result.unwrap();
        output
    };
    std::thread::scope(|scope| {
        let a = scope.spawn(|| worker("redeclare"));
        let b = scope.spawn(|| worker("other"));
        assert_eq!(a.join().unwrap(), b"7\n41\n");
        assert_eq!(b.join().unwrap(), b"7\n99\n");
    });
}

#[test]
fn intrinsic_permissions_follow_the_session_and_the_id() {
    let compiler = Compiler::new();
    let program = compiler.compile(&fixture("aliased_print")).output.unwrap();
    let mut a = Session::new(compiler.clone()).with_allowed_externals(&["print"]);
    let mut b = Session::new(compiler).with_allowed_externals(&["echo"]);
    let mut output = Vec::new();
    let (mut input, mut error) = (io::empty(), io::sink());
    let mut io = Io::new(&mut input, &mut output, &mut error);
    a.run(&program, &mut io).unwrap();
    let denied = b.run(&program, &mut io).unwrap_err();
    assert_eq!(denied.message, "intrinsic 'print' is not allowed");
    assert!(matches!(
        b.eval(&fixture("init"), &mut io).result,
        Err(EvalError::Runtime(_))
    ));
    assert!(matches!(
        eval(&mut b, &fixture("read")).result,
        Err(EvalError::Compile)
    ));
    a.run(&program, &mut io).unwrap();
    assert_eq!(output, b"7\n7\n");
}

#[test]
fn a_session_can_change_workers_and_output_streams() {
    let mut session = Session::new(Compiler::new());
    eval(&mut session, &fixture("init")).result.unwrap();
    for _ in 0..2 {
        session = std::thread::spawn(move || {
            let mut output = Vec::new();
            session
                .eval(
                    &fixture("print"),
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
