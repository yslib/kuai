use super::{arguments, tables};
use crate::hir::{ExprId, Expression, Program, Statement};
use crate::storage::Idx;
use std::fmt::{self, Display, Formatter};

impl Display for Program {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "hir locals={} body=b{}",
            self.locals.len(),
            self.body.index()
        )?;
        tables(
            f,
            &self.functions,
            &self.tensor_payloads,
            &self.globals,
            &self.imports,
            &self.declarations,
        )?;
        if !self.expressions.is_empty() {
            writeln!(f, "expressions:")?;
        }
        for (id, expr) in self.expressions.iter_enumerated() {
            writeln!(f, "  {id} = {expr}")?;
        }
        for (id, block) in self.blocks.iter_enumerated() {
            writeln!(f, "b{}:", id.index())?;
            for statement in &block.statements {
                writeln!(f, "  {statement}")?;
            }
        }
        Ok(())
    }
}

impl Display for ExprId {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "e{}", self.index())
    }
}

impl Display for Expression {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Constant(value) => write!(f, "const {value}"),
            Self::Local(id) => write!(f, "local l{}", id.index()),
            Self::Global(id) => write!(f, "global ${}", id.index()),
            Self::TensorLiteral(id) => write!(f, "tensor #{}", id.index()),
            Self::Negate(value) => write!(f, "neg {value}"),
            Self::Not(value) => write!(f, "not {value}"),
            Self::Binary { op, left, right } => write!(f, "{op} {left}, {right}"),
            Self::Call { function, args } => {
                write!(f, "call @{}", function.index())?;
                arguments(f, "", args)
            }
        }
    }
}

impl Display for Statement {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Assign { local, value } => write!(f, "l{} = {value}", local.index()),
            Self::StoreGlobal { global, value } => write!(f, "${} = {value}", global.index()),
            Self::Evaluate(value) => write!(f, "eval {value}"),
            Self::Return(value) => write!(f, "return {value}"),
            Self::Break => f.write_str("break"),
            Self::Continue => f.write_str("continue"),
            Self::If {
                condition,
                then_body,
                else_body,
            } => write!(
                f,
                "if {condition} then b{} else b{}",
                then_body.index(),
                else_body.index()
            ),
            Self::For {
                local,
                start,
                end,
                step,
                body,
            } => write!(
                f,
                "for l{} in {start}..{end} step {step} do b{}",
                local.index(),
                body.index()
            ),
        }
    }
}
