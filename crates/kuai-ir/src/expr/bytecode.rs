//! Owned device bytecode and structural validation of its ABI records.
use super::Error;
use crate::expr_abi::{
    ABI_VERSION, Instruction, OpClass, Opcode, ProgramHeader, ProgramView, RawSlice, TensorBinding,
    TypeCode, TypeLayout,
};
use std::collections::BTreeMap;

/// Owns all arrays that would be borrowed by a C/vendor call.
/// A layout is a logical scratch requirement, not a CUDA hardware register count.
#[derive(Clone, Debug)]
pub struct Bytecode {
    header: ProgramHeader,
    instructions: Vec<Instruction>,
    constants: Vec<u32>,
    parameter_types: Vec<TypeCode>,
    tensor_bindings: Vec<TensorBinding>,
    index_words: Vec<u32>,
    type_layouts: Vec<TypeLayout>,
}

impl Bytecode {
    /// Constructs bytecode from owned ABI records after structural validation.
    pub fn try_from_parts(
        header: ProgramHeader,
        instructions: Vec<Instruction>,
        constants: Vec<u32>,
        parameter_types: Vec<TypeCode>,
        tensor_bindings: Vec<TensorBinding>,
        index_words: Vec<u32>,
        type_layouts: Vec<TypeLayout>,
    ) -> Result<Self, Error> {
        let bytecode = Self {
            header,
            instructions,
            constants,
            parameter_types,
            tensor_bindings,
            index_words,
            type_layouts,
        };
        bytecode.verify()?;
        Ok(bytecode)
    }

    pub fn header(&self) -> &ProgramHeader {
        &self.header
    }
    pub fn instructions(&self) -> &[Instruction] {
        &self.instructions
    }
    pub fn constants(&self) -> &[u32] {
        &self.constants
    }
    pub fn parameter_types(&self) -> &[TypeCode] {
        &self.parameter_types
    }
    pub fn tensor_bindings(&self) -> &[TensorBinding] {
        &self.tensor_bindings
    }
    pub fn index_words(&self) -> &[u32] {
        &self.index_words
    }
    pub fn type_layouts(&self) -> &[TypeLayout] {
        &self.type_layouts
    }

    /// Raw host pointers are valid only while this owner remains alive.
    /// A foreign async submission must retain the owner or copy the data.
    ///
    /// ```compile_fail
    /// use kuai_ir::{expr::Bytecode, expr_abi::ProgramView};
    /// fn detach(code: &Bytecode) -> ProgramView<'static> {
    ///     code.as_view()
    /// }
    /// ```
    pub fn as_view(&self) -> ProgramView<'_> {
        ProgramView {
            header: self.header,
            instructions: RawSlice::new(&self.instructions),
            constants: RawSlice::new(&self.constants),
            parameter_types: RawSlice::new(&self.parameter_types),
            tensor_bindings: RawSlice::new(&self.tensor_bindings),
            index_words: RawSlice::new(&self.index_words),
            type_layouts: RawSlice::new(&self.type_layouts),
        }
    }

    /// Structural verification: bounds, alignment, initialized typed operands,
    /// descriptor and instruction consistency. Not vendor capability validation
    /// or proof of numeric semantics. No foreign pointers are dereferenced.
    pub fn verify(&self) -> Result<(), Error> {
        let bad = |pc, reason| Error::InvalidBytecode { pc, reason };
        let h = self.header;
        if h.abi_version != ABI_VERSION
            || h.reserved != 0
            || !h.scratch_align_words.is_power_of_two()
            || !h.scratch_words.is_multiple_of(h.scratch_align_words)
        {
            return Err(bad(0, "invalid header"));
        }
        for n in [
            self.instructions.len(),
            self.constants.len(),
            self.parameter_types.len(),
            self.tensor_bindings.len(),
            self.index_words.len(),
            self.type_layouts.len(),
        ] {
            u32::try_from(n).map_err(|_| Error::Limit)?;
        }

        let mut layouts = BTreeMap::new();
        for layout in &self.type_layouts {
            if layout.ty == TypeCode::NONE
                || layout.reserved != 0
                || layout.words == 0
                || !layout.align_words.is_power_of_two()
                || !layout.words.is_multiple_of(layout.align_words)
                || layouts.insert(layout.ty, *layout).is_some()
            {
                return Err(bad(0, "invalid or duplicate type layout"));
            }
            if let Some(core) = crate::expr_abi::PRIMITIVE_LAYOUTS
                .iter()
                .find(|x| x.ty == layout.ty)
            {
                if core != layout {
                    return Err(bad(0, "primitive layout mismatch"));
                }
            } else if layout.ty.0 < 0x8000 {
                return Err(bad(0, "unknown reserved type"));
            }
        }
        for ty in &self.parameter_types {
            if !layouts.contains_key(ty) {
                return Err(bad(0, "unknown parameter type"));
            }
        }
        for t in &self.tensor_bindings {
            if t.reserved != 0 || !layouts.contains_key(&t.element_type) {
                return Err(bad(0, "invalid tensor binding"));
            }
        }

        let mut live: BTreeMap<u32, (u32, TypeCode)> = BTreeMap::new();
        for (pc, inst) in self.instructions.iter().enumerate() {
            let op = Opcode::from_raw(inst.opcode).ok_or_else(|| bad(pc, "unknown opcode"))?;
            let layout = layouts
                .get(&inst.result_type)
                .ok_or_else(|| bad(pc, "unknown result type"))?;
            let end = inst
                .dst
                .checked_add(layout.words)
                .ok_or_else(|| bad(pc, "slot overflow"))?;
            if layout.align_words > h.scratch_align_words
                || !inst.dst.is_multiple_of(layout.align_words)
                || end > h.scratch_words
            {
                return Err(bad(pc, "result slot out of bounds or misaligned"));
            }
            let read = |word, ty| -> Result<(), Error> {
                if live.get(&word).is_some_and(|&(_, actual)| actual == ty) {
                    Ok(())
                } else {
                    Err(bad(pc, "uninitialized or mistyped operand"))
                }
            };
            let unused = |lhs, rhs, b, c| -> Result<(), Error> {
                if lhs || rhs || b || c {
                    Err(bad(pc, "nonzero unused operand"))
                } else {
                    Ok(())
                }
            };
            let no_lhs = inst.lhs_type == TypeCode::NONE;
            let no_rhs = inst.rhs_type == TypeCode::NONE;
            match op.class() {
                OpClass::Parameter => {
                    unused(!no_lhs, !no_rhs, inst.b != 0, inst.c != 0)?;
                    if self.parameter_types.get(inst.a as usize) != Some(&inst.result_type) {
                        return Err(bad(pc, "parameter type or index mismatch"));
                    }
                }
                OpClass::Constant => {
                    unused(!no_lhs, !no_rhs, inst.b != 0, inst.c != 0)?;
                    if inst
                        .a
                        .checked_add(layout.words)
                        .is_none_or(|end| end as usize > self.constants.len())
                    {
                        return Err(bad(pc, "constant out of bounds"));
                    }
                }
                OpClass::Cast | OpClass::Unary => {
                    unused(false, !no_rhs, inst.b != 0, inst.c != 0)?;
                    read(inst.a, inst.lhs_type)?;
                }
                OpClass::Binary => {
                    unused(false, false, false, inst.c != 0)?;
                    read(inst.a, inst.lhs_type)?;
                    read(inst.b, inst.rhs_type)?;
                }
                OpClass::Select => {
                    if inst.lhs_type != TypeCode::BOOL || inst.rhs_type != inst.result_type {
                        return Err(bad(pc, "invalid select signature"));
                    }
                    read(inst.a, TypeCode::BOOL)?;
                    read(inst.b, inst.result_type)?;
                    read(inst.c, inst.result_type)?;
                }
                OpClass::TensorLoad => {
                    if inst.lhs_type != TypeCode::I64 || !no_rhs {
                        return Err(bad(pc, "invalid tensor index signature"));
                    }
                    let binding = self
                        .tensor_bindings
                        .get(inst.a as usize)
                        .ok_or_else(|| bad(pc, "unknown tensor binding"))?;
                    if binding.rank != inst.c || binding.element_type != inst.result_type {
                        return Err(bad(pc, "tensor load signature mismatch"));
                    }
                    let stop = inst
                        .b
                        .checked_add(inst.c)
                        .ok_or_else(|| bad(pc, "index span overflow"))?;
                    let indices = self
                        .index_words
                        .get(inst.b as usize..stop as usize)
                        .ok_or_else(|| bad(pc, "index span out of bounds"))?;
                    for &word in indices {
                        read(word, TypeCode::I64)?;
                    }
                }
            }
            // All operands have been read. Invalidate any overlapping old value.
            // Usually a whole slot is reused; this also catches partial overlap.
            let mut overwritten = Vec::new();
            if let Some((&start, &(old_end, _))) = live.range(..inst.dst).next_back()
                && old_end > inst.dst
            {
                overwritten.push(start);
            }
            overwritten.extend(live.range(inst.dst..end).map(|(&start, _)| start));
            for start in overwritten {
                live.remove(&start);
            }
            live.insert(inst.dst, (end, inst.result_type));
        }
        if live
            .get(&h.result_word)
            .is_none_or(|&(_, ty)| ty != h.result_type)
        {
            return Err(bad(self.instructions.len(), "invalid result slot"));
        }
        Ok(())
    }
}
