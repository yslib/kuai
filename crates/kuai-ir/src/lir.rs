//! Linear instructions with stage-local registers and symbolic labels.
use crate::Operation;
use crate::function::{ExternalFunction, FunctionId};
use crate::global::{GlobalId, Import};
use crate::storage::{Idx, IndexVec};
use crate::tensor::{TensorPayload, TensorPayloadId};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LabelId(u32);

impl Idx for LabelId {
    fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("LabelId index exceeds u32::MAX"))
    }
    fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Display for LabelId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RegisterId(u32);

impl Idx for RegisterId {
    fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("RegisterId index exceeds u32::MAX"))
    }
    fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub globals: IndexVec<GlobalId, String>,
    pub imports: Vec<Import>,
    /// Script names of external functions to publish after successful binding.
    pub declarations: Vec<(String, FunctionId)>,
    pub functions: IndexVec<FunctionId, ExternalFunction>,
    pub tensor_payloads: IndexVec<TensorPayloadId, TensorPayload>,
    pub registers: IndexVec<RegisterId, ()>,
    pub labels: IndexVec<LabelId, ()>,
    pub instructions: Vec<Instruction>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Instruction {
    Label(LabelId),
    Operation(Operation<RegisterId>),
    Jump(LabelId),
    Branch {
        condition: RegisterId,
        then_label: LabelId,
        else_label: LabelId,
    },
    Return(Option<RegisterId>),
}

pub struct Builder<'a> {
    program: &'a mut Program,
}

impl<'a> Builder<'a> {
    pub fn new(program: &'a mut Program) -> Self {
        Self { program }
    }
    pub fn register(&mut self) -> RegisterId {
        self.program.registers.push(())
    }
    pub fn label(&mut self) -> LabelId {
        self.program.labels.push(())
    }
    pub fn bind(&mut self, label: LabelId) {
        self.program.instructions.push(Instruction::Label(label));
    }
    pub fn operation(&mut self, operation: Operation<RegisterId>) {
        self.program
            .instructions
            .push(Instruction::Operation(operation));
    }
    pub fn jump(&mut self, label: LabelId) {
        self.program.instructions.push(Instruction::Jump(label));
    }
    pub fn branch(&mut self, condition: RegisterId, then_label: LabelId, else_label: LabelId) {
        self.program.instructions.push(Instruction::Branch {
            condition,
            then_label,
            else_label,
        });
    }
    pub fn ret(&mut self, value: Option<RegisterId>) {
        self.program.instructions.push(Instruction::Return(value));
    }
}
