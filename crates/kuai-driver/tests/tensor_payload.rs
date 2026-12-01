use driver::attr::registry::AttributeRegistry;
use driver::compiler::Compiler;
use driver::context::Context;
use driver::diagnostic::CompileResult;
use driver::session::{Session, TargetArch};
use kuai_ir::Operation;
use kuai_ir::opcode::{Instruction, Program};
use kuai_ir::tensor::{TensorData, TensorPayload};
use std::sync::Arc;

fn compile(source: &str) -> CompileResult<Program> {
    let session = Session {
        target_arch: TargetArch::AArch64,
        attr_registry: Arc::new(AttributeRegistry::new()),
    };
    Compiler::new().compile(&session, &mut Context::new(), source)
}

#[test]
fn tensor_literals_compile_to_column_major_payloads_without_a_device() {
    let result = compile(include_str!("tensor_cases/literals.ku"));
    assert!(result.is_ok(), "{:?}", result.diagnostics);
    let program = result.output.unwrap();
    let payloads: Vec<_> = program
        .instructions
        .iter()
        .filter_map(|instruction| match instruction {
            Instruction::Operation(Operation::LoadTensor { payload, .. }) => {
                Some(&program.tensor_payloads[*payload])
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        payloads,
        [
            &TensorPayload {
                shape: vec![2],
                data: TensorData::I64([10, 20].into())
            },
            &TensorPayload {
                shape: vec![2],
                data: TensorData::F64([1.5, -2.25].into())
            },
            &TensorPayload {
                shape: vec![2],
                data: TensorData::Bool([true, false].into())
            },
            &TensorPayload {
                shape: vec![2, 3],
                data: TensorData::I64([1, 4, 2, 5, 3, 6].into())
            },
        ]
    );
}

#[test]
fn bad_tensor_literals_report_the_literal_range() {
    let source = include_str!("tensor_cases/invalid_literals.ku");
    let result = compile(source);
    assert!(result.output.is_none());
    let errors = result.errors();
    let actual: Vec<_> = errors
        .iter()
        .map(|error| (&source[error.span.clone()], error.message.as_str()))
        .collect();
    let dtype = "tensor elements must be literals of the same type (i64, f64, or bool)";
    let empty = "tensor literal requires at least one element in each row";
    assert_eq!(
        actual,
        [
            ("[1 2; 3]", "tensor literal rows must have the same length"),
            ("[1 2.0]", dtype),
            ("[[1], [2]]", dtype),
            ("[]", empty),
            ("[1;]", empty),
        ]
    );
}
