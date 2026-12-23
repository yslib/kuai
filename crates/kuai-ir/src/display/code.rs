use super::{arguments, tables};
use crate::Operation;
use crate::storage::Idx;
use crate::{lir, mir, opcode};
use std::fmt::{self, Display, Formatter};

impl Display for mir::RegisterId {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.index().fmt(f)
    }
}

impl Display for lir::RegisterId {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.index().fmt(f)
    }
}

impl<R: Display> Display for Operation<R> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Constant { dst, value } => write!(f, "%{dst} = const {value}"),
            Self::LoadGlobal { dst, global } => {
                write!(f, "%{dst} = load_global ${}", global.index())
            }
            Self::StoreGlobal { global, src } => {
                write!(f, "store_global ${}, %{src}", global.index())
            }
            Self::LoadTensor { dst, payload } => {
                write!(f, "%{dst} = load_tensor #{}", payload.index())
            }
            Self::Copy { dst, src } => write!(f, "%{dst} = copy %{src}"),
            Self::Negate { dst, src } => write!(f, "%{dst} = neg %{src}"),
            Self::Not { dst, src } => write!(f, "%{dst} = not %{src}"),
            Self::Binary {
                dst,
                op,
                left,
                right,
            } => write!(f, "%{dst} = {op} %{left}, %{right}"),
            Self::Call {
                dst,
                function,
                args,
            } => {
                write!(f, "%{dst} = call @{}", function.index())?;
                arguments(f, "%", args)
            }
            Self::CheckRange { start, end, step } => {
                write!(f, "check_range %{start}, %{end}, %{step}")
            }
        }
    }
}

impl Display for mir::Program {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "mir registers={} entry=bb{}",
            self.registers.len(),
            self.entry.index()
        )?;
        tables(
            f,
            &self.functions,
            &self.tensor_payloads,
            &self.globals,
            &self.imports,
            &self.declarations,
        )?;
        for (id, block) in self.blocks.iter_enumerated() {
            writeln!(f, "bb{}:", id.index())?;
            for op in &block.operations {
                writeln!(f, "  {op}")?;
            }
            writeln!(f, "  {}", block.terminator)?;
        }
        Ok(())
    }
}

impl Display for mir::Terminator {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Jump(block) => write!(f, "jump bb{}", block.index()),
            Self::Branch {
                condition,
                then_block,
                else_block,
            } => write!(
                f,
                "branch %{condition}, bb{}, bb{}",
                then_block.index(),
                else_block.index()
            ),
            Self::Return(Some(value)) => write!(f, "return %{value}"),
            Self::Return(None) => f.write_str("return"),
        }
    }
}

impl Display for lir::Program {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        use lir::Instruction::*;
        writeln!(f, "lir registers={}", self.registers.len())?;
        tables(
            f,
            &self.functions,
            &self.tensor_payloads,
            &self.globals,
            &self.imports,
            &self.declarations,
        )?;
        for instruction in &self.instructions {
            match instruction {
                Label(label) => writeln!(f, "L{label}:")?,
                Operation(op) => writeln!(f, "  {op}")?,
                Jump(label) => writeln!(f, "  jump L{label}")?,
                Branch {
                    condition,
                    then_label,
                    else_label,
                } => writeln!(f, "  branch %{condition}, L{then_label}, L{else_label}")?,
                Return(Some(value)) => writeln!(f, "  return %{value}")?,
                Return(None) => writeln!(f, "  return")?,
            }
        }
        Ok(())
    }
}

impl Display for opcode::Program {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        writeln!(f, "bytecode registers={}", self.register_count)?;
        tables(
            f,
            &self.functions,
            &self.tensor_payloads,
            &self.globals,
            &self.imports,
            &self.declarations,
        )?;
        for (pc, instruction) in self.instructions.iter().enumerate() {
            writeln!(f, "{pc:04}: {instruction}")?;
        }
        Ok(())
    }
}

impl Display for opcode::Instruction {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Operation(op) => op.fmt(f),
            Self::Jump(pc) => write!(f, "jump {pc:04}"),
            Self::Branch {
                condition,
                then_pc,
                else_pc,
            } => {
                write!(f, "branch %{condition}, {then_pc:04}, {else_pc:04}")
            }
            Self::Return(Some(value)) => write!(f, "return %{value}"),
            Self::Return(None) => f.write_str("return"),
        }
    }
}
