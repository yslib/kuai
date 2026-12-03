use kuai_ir::expr::{
    self, BinaryRule, Builder, Conversion, Error, Opcode, Operation, PrecisionPolicy,
    PrimitiveRules, StorageClass, TypeCode, TypeRegistry, TypeRules, UnaryRule,
};
use kuai_ir::expr_abi::{
    Instruction, ProgramHeader, ProgramView, RawSlice, TensorBinding, TypeLayout,
};
use std::mem::{align_of, offset_of, size_of};

#[test]
fn abi_has_fixed_width_records_and_stable_codes() {
    #[repr(C)]
    struct CSlice {
        data: *const u32,
        len: u32,
    }

    #[repr(C)]
    struct CProgramView {
        header: ProgramHeader,
        slices: [CSlice; 6],
    }

    assert_eq!(size_of::<TypeCode>(), 2);
    assert_eq!(size_of::<Instruction>(), 24);
    assert_eq!(align_of::<Instruction>(), 4);
    assert_eq!(offset_of!(Instruction, dst), 8);
    assert_eq!(offset_of!(Instruction, c), 20);
    assert_eq!(size_of::<ProgramHeader>(), 20);
    assert_eq!(size_of::<TypeLayout>(), 12);
    assert_eq!(size_of::<TensorBinding>(), 8);
    assert_eq!(size_of::<RawSlice<'_, u32>>(), size_of::<CSlice>());
    assert_eq!(align_of::<RawSlice<'_, u32>>(), align_of::<CSlice>());
    assert_eq!(offset_of!(RawSlice<'_, u32>, len), offset_of!(CSlice, len));
    assert_eq!(size_of::<ProgramView<'_>>(), size_of::<CProgramView>());
    assert_eq!(align_of::<ProgramView<'_>>(), align_of::<CProgramView>());
    assert_eq!(
        offset_of!(ProgramView<'_>, instructions),
        offset_of!(CProgramView, slices)
    );
    assert_eq!(TypeCode::F64.0, 7);
    for &op in Opcode::ALL {
        assert_eq!(Opcode::from_raw(op as u16), Some(op));
    }
    assert_eq!(Opcode::from_raw(u16::MAX), None);
}

#[test]
fn malformed_abi_records_are_rejected_at_construction() {
    let mut builder = Builder::new(
        TypeRegistry::default(),
        &PrimitiveRules,
        PrecisionPolicy::FollowRules,
    );
    let lhs = builder.parameter(TypeCode::F32).unwrap();
    let rhs = builder.parameter(TypeCode::F32).unwrap();
    let result = builder.binary(Opcode::Add, lhs, rhs).unwrap();
    let code = expr::lower(&builder.finish(result).unwrap()).unwrap();
    let validate = |header, instructions| {
        expr::Bytecode::try_from_parts(
            header,
            instructions,
            code.constants().to_vec(),
            code.parameter_types().to_vec(),
            code.tensor_bindings().to_vec(),
            code.index_words().to_vec(),
            code.type_layouts().to_vec(),
        )
    };
    let header = *code.header();
    let original = code.instructions();
    assert!(validate(header, original.to_vec()).is_ok());

    let mut instructions = original.to_vec();
    instructions[0].opcode = u16::MAX;
    assert!(matches!(
        validate(header, instructions),
        Err(Error::InvalidBytecode {
            pc: 0,
            reason: "unknown opcode"
        })
    ));

    for instructions in [
        {
            let mut instructions = original.to_vec();
            instructions[2].a = header.scratch_words;
            instructions
        },
        {
            let mut instructions = original.to_vec();
            instructions[2].lhs_type = TypeCode::I32;
            instructions
        },
    ] {
        assert!(matches!(
            validate(header, instructions),
            Err(Error::InvalidBytecode {
                pc: 2,
                reason: "uninitialized or mistyped operand"
            })
        ));
    }

    let mut instructions = original.to_vec();
    instructions[2].dst = header.scratch_words;
    assert!(matches!(
        validate(header, instructions),
        Err(Error::InvalidBytecode {
            pc: 2,
            reason: "result slot out of bounds or misaligned"
        })
    ));

    let mut header = header;
    header.result_type = TypeCode::I32;
    assert!(matches!(
        validate(header, original.to_vec()),
        Err(Error::InvalidBytecode {
            pc: 3,
            reason: "invalid result slot"
        })
    ));
}

#[test]
fn promotion_is_explicit_and_intermediate_types_are_retained() {
    let mut b = Builder::new(
        TypeRegistry::default(),
        &PrimitiveRules,
        PrecisionPolicy::FollowRules,
    );
    let a = b.parameter(TypeCode::I8).unwrap();
    let x = b.parameter(TypeCode::I16).unwrap();
    let y = b.parameter(TypeCode::F32).unwrap();
    let z = b.parameter(TypeCode::F64).unwrap();
    let first = b.binary(Opcode::Add, a, x).unwrap();
    assert_eq!(b.value_type(first).unwrap(), TypeCode::I32);
    let second = b.binary(Opcode::Mul, first, y).unwrap();
    assert_eq!(b.value_type(second).unwrap(), TypeCode::F32);
    let result = b.binary(Opcode::Add, second, z).unwrap();
    let program = b.finish(result).unwrap();
    assert_eq!(program.values()[result].ty, TypeCode::F64);
    let casts: Vec<_> = program
        .values()
        .iter()
        .filter_map(|node| match &node.op {
            Operation::Cast(_) => Some(node.ty),
            _ => None,
        })
        .collect();
    assert_eq!(
        casts,
        [TypeCode::I32, TypeCode::I32, TypeCode::F32, TypeCode::F64]
    );
    let code = expr::lower(&program).unwrap();
    let arithmetic: Vec<_> = code
        .instructions()
        .iter()
        .filter(|i| matches!(Opcode::from_raw(i.opcode), Some(Opcode::Add | Opcode::Mul)))
        .map(|i| (i.result_type, i.lhs_type, i.rhs_type))
        .collect();
    assert_eq!(
        arithmetic,
        [
            (TypeCode::I32, TypeCode::I32, TypeCode::I32),
            (TypeCode::F32, TypeCode::F32, TypeCode::F32),
            (TypeCode::F64, TypeCode::F64, TypeCode::F64),
        ]
    );
    assert_eq!(code.header().result_type, TypeCode::F64);
    assert_eq!(
        code.as_view().instructions.len as usize,
        code.instructions().len()
    );
    code.verify().unwrap();
}

#[test]
fn strict_policy_rejects_potentially_lossy_implicit_conversion() {
    let mut b = Builder::new(
        TypeRegistry::default(),
        &PrimitiveRules,
        PrecisionPolicy::RejectLossyImplicit,
    );
    let a = b.parameter(TypeCode::I64).unwrap();
    let f = b.parameter(TypeCode::F64).unwrap();
    assert_eq!(
        b.binary(Opcode::Add, a, f),
        Err(Error::LossyImplicitConversion(TypeCode::I64, TypeCode::F64)),
    );
    let converted = b.cast(a, TypeCode::F64).unwrap();
    let result = b.binary(Opcode::Add, converted, f).unwrap();
    let code = expr::lower(&b.finish(result).unwrap()).unwrap();
    assert_eq!(code.header().result_type, TypeCode::F64);
}

#[test]
fn same_width_slots_are_reused_across_types_and_duplicate_inputs() {
    let mut b = Builder::new(
        TypeRegistry::default(),
        &PrimitiveRules,
        PrecisionPolicy::FollowRules,
    );
    let i = b.parameter(TypeCode::I32).unwrap();
    let x = b.cast(i, TypeCode::F32).unwrap();
    let y = b.binary(Opcode::Add, x, x).unwrap();
    let z = b.parameter(TypeCode::F32).unwrap();
    let result = b.binary(Opcode::Mul, y, z).unwrap();
    let code = expr::lower(&b.finish(result).unwrap()).unwrap();
    let inst = code.instructions();
    assert_eq!(inst[0].dst, inst[1].dst);
    assert_eq!(inst[1].dst, inst[2].dst);
    assert_ne!(inst[2].dst, inst[3].dst);
    assert_eq!(code.header().scratch_words, 2);
}

#[test]
fn exact_constant_words_and_result_liveness() {
    let mut b = Builder::new(
        TypeRegistry::default(),
        &PrimitiveRules,
        PrecisionPolicy::FollowRules,
    );
    let result = b.constant_i64(9_007_199_254_740_993).unwrap();
    let _unused = b.constant_f64(-0.0).unwrap();
    let code = expr::lower(&b.finish(result).unwrap()).unwrap();
    assert_eq!(code.constants(), &[1, 0x0020_0000, 0, 0x8000_0000]);
    assert_eq!(code.header().scratch_align_words, 2);
    assert_ne!(code.instructions()[0].dst, code.instructions()[1].dst);
    assert_eq!(code.header().result_word, code.instructions()[0].dst);
}

#[test]
fn tensor_load_uses_integer_index_slots() {
    let mut b = Builder::new(
        TypeRegistry::default(),
        &PrimitiveRules,
        PrecisionPolicy::FollowRules,
    );
    let tensor = b.tensor(TypeCode::F64, 2).unwrap();
    let i = b.parameter(TypeCode::I64).unwrap();
    let j = b.parameter(TypeCode::I64).unwrap();
    assert!(matches!(b.load(tensor, &[i]), Err(Error::WrongRank { .. })));
    let f = b.constant_f32(0.0).unwrap();
    assert!(matches!(
        b.load(tensor, &[i, f]),
        Err(Error::TypeMismatch { .. })
    ));
    let result = b.load(tensor, &[i, j]).unwrap();
    let code = expr::lower(&b.finish(result).unwrap()).unwrap();
    let inst = code.instructions().last().unwrap();
    assert_eq!(Opcode::from_raw(inst.opcode), Some(Opcode::TensorLoad));
    assert_eq!(inst.c, 2);
    assert_eq!(
        code.index_words(),
        &[code.instructions()[0].dst, code.instructions()[1].dst]
    );
    assert_eq!(code.header().result_type, TypeCode::F64);
}

#[test]
fn comparison_and_select_have_distinct_result_types() {
    let mut b = Builder::new(
        TypeRegistry::default(),
        &PrimitiveRules,
        PrecisionPolicy::FollowRules,
    );
    let a = b.parameter(TypeCode::F32).unwrap();
    let x = b.parameter(TypeCode::F32).unwrap();
    let condition = b.binary(Opcode::Less, a, x).unwrap();
    assert_eq!(b.value_type(condition).unwrap(), TypeCode::BOOL);
    let result = b.select(condition, a, x).unwrap();
    let code = expr::lower(&b.finish(result).unwrap()).unwrap();
    assert_eq!(code.instructions()[2].result_type, TypeCode::BOOL);
    assert_eq!(code.instructions()[2].lhs_type, TypeCode::F32);
    assert_eq!(code.instructions()[3].result_type, TypeCode::F32);
}

// A hypothetical complex/fixed aggregate type. This is a compiler-layout
// experiment, not a claim that a C++ vendor implements these signatures.
const WIDE: TypeCode = TypeCode(0x8001);
struct ExtendedRules;

impl TypeRules for ExtendedRules {
    fn unary(&self, op: Opcode, input: TypeCode) -> Option<UnaryRule> {
        if op == Opcode::Abs && input == WIDE {
            Some(UnaryRule {
                operand: WIDE,
                result: TypeCode::F64,
            })
        } else {
            PrimitiveRules.unary(op, input)
        }
    }

    fn binary(&self, op: Opcode, lhs: TypeCode, rhs: TypeCode) -> Option<BinaryRule> {
        if op == Opcode::Add && lhs == WIDE && rhs == TypeCode::F64 {
            Some(BinaryRule {
                lhs,
                rhs,
                result: WIDE,
            })
        } else {
            PrimitiveRules.binary(op, lhs, rhs)
        }
    }

    fn conversion(&self, from: TypeCode, to: TypeCode) -> Option<Conversion> {
        PrimitiveRules.conversion(from, to)
    }
}

#[test]
fn wider_types_extend_layout_and_rules_without_allocator_changes() {
    let mut types = TypeRegistry::default();
    let class = StorageClass {
        words: 4,
        align_words: 4,
    };
    types.register(WIDE, class).unwrap();
    assert_eq!(types.register(WIDE, class), Err(Error::DuplicateType(WIDE)));
    assert!(matches!(
        types.register(
            TypeCode(0x8002),
            StorageClass {
                words: 3,
                align_words: 2
            }
        ),
        Err(Error::InvalidLayout)
    ));
    let mut b = Builder::new(types, &ExtendedRules, PrecisionPolicy::FollowRules);
    let a = b.constant_bits(WIDE, &[1, 2, 3, 4]).unwrap();
    let x = b.parameter(TypeCode::F64).unwrap();
    let y = b.binary(Opcode::Add, a, x).unwrap();
    let result = b.unary(Opcode::Abs, y).unwrap();
    let code = expr::lower(&b.finish(result).unwrap()).unwrap();
    assert_eq!(code.header().scratch_align_words, 4);
    assert_eq!(code.header().scratch_words % 4, 0);
    let add = &code.instructions()[2];
    assert_eq!(
        (add.lhs_type, add.rhs_type, add.result_type),
        (WIDE, TypeCode::F64, WIDE)
    );
    assert_eq!(add.dst % 4, 0);
    let abs = &code.instructions()[3];
    assert_eq!((abs.lhs_type, abs.result_type), (WIDE, TypeCode::F64));
    assert!(
        code.type_layouts()
            .iter()
            .any(|layout| layout.ty == WIDE && layout.words == 4)
    );
    code.verify().unwrap();
}

#[test]
fn unused_wide_tensor_binding_does_not_require_wide_scratch() {
    let mut types = TypeRegistry::default();
    types
        .register(
            WIDE,
            StorageClass {
                words: 4,
                align_words: 4,
            },
        )
        .unwrap();
    let mut b = Builder::new(types, &ExtendedRules, PrecisionPolicy::FollowRules);
    b.tensor(WIDE, 1).unwrap();
    let value = b.constant_f32(1.0).unwrap();
    let code = expr::lower(&b.finish(value).unwrap()).unwrap();
    assert_eq!(code.header().scratch_align_words, 1);
    assert_eq!(code.header().scratch_words, 1);
}
