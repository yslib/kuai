//! Linear liveness allocation and lowering into the device ABI.
use super::{Bytecode, Error, Operation, Program, StorageClass, ValueId};
use crate::expr_abi::{ABI_VERSION, Instruction, Opcode, ProgramHeader, TensorBinding, TypeCode};
use crate::storage::{Idx, IndexVec};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug)]
struct Slot {
    class: StorageClass,
    index: u32,
}

#[derive(Default)]
struct Pool {
    count: u32,
    free: Vec<u32>,
}

fn u32_len(n: usize) -> Result<u32, Error> {
    u32::try_from(n).map_err(|_| Error::Limit)
}

fn align_up(value: u32, align: u32) -> Result<u32, Error> {
    let mask = align - 1;
    value
        .checked_add(mask)
        .map(|n| n & !mask)
        .ok_or(Error::Limit)
}

/// Every SSA definition is emitted once. No DCE: unused potentially trapping
/// operations are not silently removed. For a future CFG use block liveness
/// instead of these straight-line last-use positions.
pub fn lower(program: &Program) -> Result<Bytecode, Error> {
    let n = program.values.len();
    u32_len(n)?;
    let mut last_use = IndexVec::<ValueId, Option<ValueId>>::new();
    for (id, node) in program.values.iter_enumerated() {
        last_use.push(Some(id));
        node.op.for_each_input(|input| last_use[input] = Some(id));
    }
    // Keep the result live through the end of the program.
    last_use[program.result] = None;
    let mut pools: BTreeMap<StorageClass, Pool> = BTreeMap::new();
    let mut slots = IndexVec::<ValueId, Slot>::new();
    for (id, node) in program.values.iter_enumerated() {
        node.op.for_each_input(|input| {
            if last_use[input] == Some(id) {
                // A repeated input such as x + x releases its slot only once.
                last_use[input] = None;
                let slot = slots[input];
                pools.get_mut(&slot.class).unwrap().free.push(slot.index);
            }
        });
        let class = program.types.layout(node.ty)?;
        let pool = pools.entry(class).or_default();
        let index = if let Some(index) = pool.free.pop() {
            index
        } else {
            let index = pool.count;
            pool.count = pool.count.checked_add(1).ok_or(Error::Limit)?;
            index
        };
        slots.push(Slot { class, index });
        if last_use[id] == Some(id) {
            pool.free.push(index);
        }
    }
    let mut bases = BTreeMap::new();
    let mut scratch_words = 0u32;
    let mut scratch_align_words = 1u32;
    for (class, pool) in &pools {
        scratch_align_words = scratch_align_words.max(class.align_words);
        scratch_words = align_up(scratch_words, class.align_words)?;
        bases.insert(*class, scratch_words);
        let size = class.words.checked_mul(pool.count).ok_or(Error::Limit)?;
        scratch_words = scratch_words.checked_add(size).ok_or(Error::Limit)?;
    }
    // Pad the per-evaluation stride for arrays of scratch frames.
    scratch_words = align_up(scratch_words, scratch_align_words)?;
    let word = |id: ValueId| {
        let slot = slots[id];
        // Checked bank-size calculation above proves this expression fits.
        bases[&slot.class] + slot.index * slot.class.words
    };
    let ty = |id: ValueId| program.values[id].ty;
    let parameter_types: Vec<_> = program.params.iter().copied().collect();
    let tensor_bindings: Vec<_> = program
        .tensors
        .iter()
        .map(|tensor| TensorBinding {
            element_type: tensor.element_type,
            rank: tensor.rank,
            reserved: 0,
        })
        .collect();
    let header = ProgramHeader {
        abi_version: ABI_VERSION,
        scratch_words,
        scratch_align_words,
        result_word: word(program.result),
        result_type: ty(program.result),
        reserved: 0,
    };
    let mut instructions = Vec::with_capacity(n);
    let mut constants = Vec::new();
    let mut index_words = Vec::new();
    let mut used_types = BTreeSet::new();
    used_types.extend(parameter_types.iter().copied());
    used_types.extend(tensor_bindings.iter().map(|t| t.element_type));
    for (id, node) in program.values.iter_enumerated() {
        used_types.insert(node.ty);
        let mut inst = Instruction {
            opcode: 0,
            result_type: node.ty,
            lhs_type: TypeCode::NONE,
            rhs_type: TypeCode::NONE,
            dst: word(id),
            a: 0,
            b: 0,
            c: 0,
        };
        let opcode = match &node.op {
            Operation::Parameter(id) => {
                inst.a = u32_len(id.index())?;
                Opcode::Parameter
            }
            Operation::Constant(words) => {
                inst.a = u32_len(constants.len())?;
                constants.extend_from_slice(words);
                Opcode::Constant
            }
            Operation::Cast(value) => {
                inst.a = word(*value);
                inst.lhs_type = ty(*value);
                Opcode::Cast
            }
            Operation::Unary { op, input } => {
                inst.a = word(*input);
                inst.lhs_type = ty(*input);
                *op
            }
            Operation::Binary { op, lhs, rhs } => {
                inst.a = word(*lhs);
                inst.b = word(*rhs);
                inst.lhs_type = ty(*lhs);
                inst.rhs_type = ty(*rhs);
                *op
            }
            Operation::Select {
                condition,
                on_true,
                on_false,
            } => {
                inst.a = word(*condition);
                inst.b = word(*on_true);
                inst.c = word(*on_false);
                inst.lhs_type = TypeCode::BOOL;
                inst.rhs_type = node.ty;
                Opcode::Select
            }
            Operation::TensorLoad { tensor, indices } => {
                inst.a = u32_len(tensor.index())?;
                inst.b = u32_len(index_words.len())?;
                inst.c = u32_len(indices.len())?;
                inst.lhs_type = TypeCode::I64;
                index_words.extend(indices.iter().copied().map(word));
                Opcode::TensorLoad
            }
        };
        inst.opcode = opcode as u16;
        instructions.push(inst);
    }
    let type_layouts = used_types
        .into_iter()
        .map(|ty| program.types.abi_layout(ty))
        .collect::<Result<_, _>>()?;
    Bytecode::try_from_parts(
        header,
        instructions,
        constants,
        parameter_types,
        tensor_bindings,
        index_words,
        type_layouts,
    )
}
