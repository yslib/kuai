#![cfg(feature = "cpu")]

use kuai_session::{Compiler, Compute, Io, RuntimeError, Session, Value, Vendor};
use std::io::{self, Write};
use std::sync::Mutex;

static CPU: Mutex<()> = Mutex::new(());

#[test]
fn cpu_initialization_is_lazy_and_retryable() {
    let _cpu = CPU.lock().unwrap();
    let busy = kurt::KuInstance::new(Vendor::Cpu).unwrap();
    let mut session = Session::new(Compiler::new()).with_vendor(Vendor::Cpu);
    let (mut input, mut output, mut error) = (io::empty(), Vec::new(), io::sink());
    let mut io = Io::new(&mut input, &mut output, &mut error);
    let host = include_str!("cases/repl/host_only.ku");
    assert_eq!(
        session.eval(host, &mut io).result.unwrap(),
        Value::Bool(true)
    );
    session
        .eval(include_str!("cases/repl/cpu_init.ku"), &mut io)
        .result
        .unwrap();
    let source = include_str!("cases/repl/cpu_increment.ku");
    let failure = session.eval(source, &mut io).result.unwrap_err();
    assert!(
        failure.to_string().contains("could not initialize"),
        "{failure}"
    );
    drop(busy);
    assert_eq!(
        session.eval(source, &mut io).result.unwrap(),
        Value::Int(42)
    );
    assert_eq!(output, b"41\n41\n");
}

#[test]
fn session_can_use_an_instance_owned_by_the_host() {
    let _cpu = CPU.lock().unwrap();
    let instance = kurt::KuInstance::new(Vendor::Cpu).unwrap();
    let mut session =
        Session::new(Compiler::new()).with_compute(Compute::from_instance(instance.clone()));
    let (mut input, mut output, mut error) = (io::empty(), Vec::new(), io::sink());
    let mut io = Io::new(&mut input, &mut output, &mut error);
    session
        .eval(include_str!("cases/repl/cpu_init.ku"), &mut io)
        .result
        .unwrap();
    let value = session
        .eval(include_str!("cases/repl/cpu_increment.ku"), &mut io)
        .result
        .unwrap();
    assert_eq!(value, Value::Int(42));
    drop(session);
    instance.close().unwrap();
}

#[test]
fn concurrent_sessions_share_one_cpu_instance_and_release_it() {
    let _cpu = CPU.lock().unwrap();
    let compiler = Compiler::new();
    let cpu = Compute::new(Vendor::Cpu);
    let session = || Session::new(compiler.clone()).with_compute(cpu.clone());
    let mut a = session();
    let mut b = session();
    let (mut input, mut output, mut error) = (io::empty(), io::sink(), io::sink());
    let mut io = Io::new(&mut input, &mut output, &mut error);
    a.eval(include_str!("cases/repl/cpu_init.ku"), &mut io)
        .result
        .unwrap();
    b.eval(include_str!("cases/repl/multiline.ku"), &mut io)
        .result
        .unwrap();
    let program = compiler
        .compile_in(include_str!("cases/repl/cpu_increment.ku"), a.symbols())
        .output
        .unwrap();
    let run = |s: &mut Session| {
        let mut out = Vec::new();
        let value = s
            .run(
                &program,
                &mut Io::new(&mut io::empty(), &mut out, &mut io::sink()),
            )
            .unwrap();
        (value, out)
    };
    std::thread::scope(|scope| {
        let first = scope.spawn(|| run(&mut a));
        let second = scope.spawn(|| run(&mut b));
        assert_eq!(first.join().unwrap(), (Value::Int(42), b"41\n".to_vec()));
        assert_eq!(second.join().unwrap(), (Value::Int(22), b"21\n".to_vec()));
    });
    drop(a);
    drop(cpu);
    assert_eq!(run(&mut b), (Value::Int(22), b"21\n".to_vec()));
    drop(b);
    kurt::KuInstance::new(Vendor::Cpu).unwrap().close().unwrap();
}

fn run(source: &str, output: &mut dyn Write) -> Result<Value, RuntimeError> {
    let compiler = Compiler::new();
    let compiled = compiler.compile(source);
    let program = compiled
        .output
        .unwrap_or_else(|| panic!("{:?}", compiled.diagnostics));
    Session::new(compiler).with_vendor(Vendor::Cpu).run(
        &program,
        &mut Io::new(&mut io::empty(), output, &mut io::sink()),
    )
}

#[test]
fn invalid_declarations_are_reported_even_when_the_cpu_is_busy() {
    let _cpu = CPU.lock().unwrap();
    let _instance = kurt::KuInstance::new(Vendor::Cpu).unwrap();
    let error = run(
        include_str!("cases/diagnostics/unary_signature.ku"),
        &mut io::sink(),
    )
    .unwrap_err();
    assert_eq!(error.pc, 0);
    assert_eq!(
        error.message,
        "intrinsic signature mismatch: sqrt expects (Any) -> f64"
    );
}

#[test]
fn cpu_builtin_operations_preserve_script_results() {
    let _cpu = CPU.lock().unwrap();
    let mut output = Vec::new();
    let value = run(include_str!("cases/vendor_binary.ku"), &mut output).unwrap();
    assert_eq!(value, Value::Unit);
    assert_eq!(
        String::from_utf8(output).unwrap(),
        include_str!("cases/vendor_binary.stdout").replace("\r\n", "\n")
    );
}

#[test]
fn cpu_builtin_operations_reject_invalid_arithmetic() {
    let _cpu = CPU.lock().unwrap();
    for (source, expected) in [
        (
            include_str!("cases/arithmetic/addition_overflow.ku"),
            "integer arithmetic overflow",
        ),
        (
            include_str!("cases/arithmetic/division_overflow.ku"),
            "integer arithmetic overflow",
        ),
        (
            include_str!("cases/arithmetic/subtraction_overflow.ku"),
            "integer arithmetic overflow",
        ),
        (
            include_str!("cases/arithmetic/multiplication_overflow.ku"),
            "integer arithmetic overflow",
        ),
        (
            include_str!("cases/arithmetic/integer_division_by_zero.ku"),
            "division by zero",
        ),
        (
            include_str!("cases/arithmetic/float_division_by_zero.ku"),
            "division by zero",
        ),
        (
            include_str!("cases/arithmetic/mixed_operand_types.ku"),
            "type error: operation requires numbers of the same kind",
        ),
    ] {
        let error = run(source, &mut io::sink()).unwrap_err();
        assert_eq!(error.message, expected, "{source}");
    }
}
