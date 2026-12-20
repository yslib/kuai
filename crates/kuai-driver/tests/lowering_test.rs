use driver::lowering;
use kuai_executor::Value;
use kuai_executor::runtime::{Io, Resources, Runtime};
use kuai_ir::{BinaryOp, Constant, Operation, hir, lir, mir};

fn execute(program: &mir::Program) -> (Value, String) {
    let linear = lowering::lir::lower(program);
    let encoded = lowering::opcode::lower(&linear).unwrap();
    let mut output = Vec::new();
    let value = kuai_executor::execute(
        &encoded,
        &mut Runtime::new(
            &mut Resources::default(),
            &mut Io::new(&mut std::io::empty(), &mut output, &mut std::io::sink()),
        ),
    )
    .unwrap();
    (value, String::from_utf8(output).unwrap())
}

#[test]
fn shared_expression_lowers_to_one_definition_and_two_uses() {
    let mut source = hir::Program::default();
    let root = source.body;
    {
        let mut builder = hir::Builder::new(&mut source);
        let a = builder.constant(Constant::Int(2));
        let b = builder.constant(Constant::Int(3));
        let sum = builder.binary(BinaryOp::Add, a, b);
        let square = builder.binary(BinaryOp::Multiply, sum, sum);
        builder.append(root, hir::Statement::Return(square));
    }
    let program = lowering::mir::lower(&source);
    let operations = &program.blocks[program.entry].operations;
    let sums: Vec<_> = operations
        .iter()
        .filter_map(|op| match op {
            Operation::Binary {
                dst,
                op: BinaryOp::Add,
                ..
            } => Some(*dst),
            _ => None,
        })
        .collect();
    let [sum] = sums.as_slice() else {
        panic!("sum must have one definition")
    };
    let multiply = operations
        .iter()
        .find(|op| {
            matches!(
                op,
                Operation::Binary {
                    op: BinaryOp::Multiply,
                    ..
                }
            )
        })
        .unwrap();
    assert!(matches!(multiply, Operation::Binary { left, right, .. }
        if left == sum && right == sum));
    assert_eq!(execute(&program).0, Value::Int(25));
}

#[test]
fn shared_local_read_is_reevaluated_after_assignment() {
    let mut source = hir::Program::default();
    let root = source.body;
    {
        let mut builder = hir::Builder::new(&mut source);
        let local = builder.local();
        let first = builder.constant(Constant::Int(2));
        builder.append(
            root,
            hir::Statement::Assign {
                local,
                value: first,
            },
        );
        let read = builder.read_local(local);
        let square = builder.binary(BinaryOp::Multiply, read, read);
        let function = builder.external(kuai_ir::function::ExternalFunction {
            kind: kuai_ir::function::FunctionKind::Intrinsic,
            symbol: "print".into(),
            parameters: vec![kuai_ir::function::ValueType::Any],
            result: kuai_ir::function::ValueType::Unit,
        });
        let printed = builder.call(function, &[square]);
        builder.append(root, hir::Statement::Evaluate(printed));
        let second = builder.constant(Constant::Int(3));
        builder.append(
            root,
            hir::Statement::Assign {
                local,
                value: second,
            },
        );
        builder.append(root, hir::Statement::Return(square));
    }
    assert_eq!(
        execute(&lowering::mir::lower(&source)),
        (Value::Int(9), "4\n".into())
    );
}

#[test]
fn entry_block_is_independent_of_storage_order() {
    let mut source = mir::Program::default();
    let entry;
    {
        let mut builder = mir::Builder::new(&mut source);
        builder.ret(None);
        entry = builder.block();
        builder.switch_to(entry);
        let value = builder.constant(Constant::Int(7));
        builder.ret(Some(value));
    }
    source.entry = entry;
    let program = lowering::opcode::lower(&lowering::lir::lower(&source)).unwrap();
    assert_eq!(
        kuai_executor::execute(
            &program,
            &mut Runtime::new(
                &mut Resources::default(),
                &mut Io::new(&mut std::io::empty(), &mut Vec::new(), &mut std::io::sink())
            )
        )
        .unwrap(),
        Value::Int(7)
    );
}

#[test]
fn labels_must_be_bound_once_and_target_an_instruction() {
    for (bindings, trailing) in [(0, false), (2, false), (1, true)] {
        let mut source = lir::Program::default();
        {
            let mut builder = lir::Builder::new(&mut source);
            let label = builder.label();
            builder.jump(label);
            for _ in 0..bindings {
                builder.bind(label);
            }
            if !trailing {
                builder.ret(None);
            }
        }
        assert!(lowering::opcode::lower(&source).is_err());
    }
}
