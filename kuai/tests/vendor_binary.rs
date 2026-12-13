#![cfg(feature = "cpu")]

use driver::attr::registry::AttributeRegistry;
use driver::compiler::Compiler;
use driver::context::Context;
use driver::session::{Session, TargetArch};
use kuai_executor::{execute, runtime::Runtime};
use kuai_ir::{Value, opcode::Program};
use kurt::Vendor;
use std::sync::{Arc, Mutex};

static CPU: Mutex<()> = Mutex::new(());

fn compile(source: &str) -> Program {
    let session = Session {
        target_arch: TargetArch::AArch64,
        attr_registry: Arc::new(AttributeRegistry::new()),
    };
    let result = Compiler::new().compile(&session, &mut Context::new(), source);
    result
        .output
        .unwrap_or_else(|| panic!("{:?}", result.diagnostics))
}

#[test]
fn invalid_declarations_are_reported_even_when_the_cpu_is_busy() {
    let _cpu = CPU.lock().unwrap();
    let _instance = kurt::KuInstance::new(Vendor::Cpu).unwrap();
    let program = compile(include_str!("cases/diagnostics/unary_signature.ku"));
    let mut input = std::io::empty();
    let mut output = Vec::new();
    let mut error = std::io::sink();
    let mut runtime = Runtime::new(&mut input, &mut output, &mut error).with_vendor(Vendor::Cpu);
    let error = execute(&program, &mut runtime).unwrap_err();
    assert_eq!(error.pc, 0);
    assert_eq!(
        error.message,
        "external signature mismatch: sqrt expects (Any) -> f64"
    );
}

#[test]
fn cpu_builtin_operations_preserve_script_results() {
    let _cpu = CPU.lock().unwrap();
    let program = compile(include_str!("cases/vendor_binary.ku"));
    let mut input = std::io::empty();
    let mut output = Vec::new();
    let mut error = std::io::sink();
    {
        let mut runtime =
            Runtime::new(&mut input, &mut output, &mut error).with_vendor(Vendor::Cpu);
        assert_eq!(execute(&program, &mut runtime).unwrap(), Value::Unit);
    }
    assert_eq!(
        String::from_utf8(output).unwrap(),
        include_str!("cases/vendor_binary.stdout").replace("\r\n", "\n")
    );
}

#[test]
fn cpu_builtin_operations_reject_invalid_arithmetic() {
    let _cpu = CPU.lock().unwrap();
    let mut input = std::io::empty();
    let mut output = std::io::sink();
    let mut error = std::io::sink();
    let mut runtime = Runtime::new(&mut input, &mut output, &mut error).with_vendor(Vendor::Cpu);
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
        let error = execute(&compile(source), &mut runtime).unwrap_err();
        assert_eq!(error.message, expected, "{source}");
    }
}
