//! Executable plan. Encoding ends typed register identities here: operands are
//! integer slots and jump targets are instruction offsets. Per-run values belong
//! to the executor; the plan has no dependency on compiler storage.
use crate::Operation;
use crate::function::{ExternalFunction, FunctionId};
use crate::global::{GlobalId, Import};
use crate::storage::IndexVec;
use crate::tensor::{TensorPayload, TensorPayloadId};

pub type Register = usize;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub globals: IndexVec<GlobalId, String>,
    pub imports: Vec<Import>,
    /// Script names of external functions to publish after successful binding.
    pub declarations: Vec<(String, FunctionId)>,
    pub functions: IndexVec<FunctionId, ExternalFunction>,
    pub tensor_payloads: IndexVec<TensorPayloadId, TensorPayload>,
    pub register_count: usize,
    pub instructions: Vec<Instruction>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Instruction {
    Operation(Operation<Register>),
    Jump(usize),
    Branch {
        condition: Register,
        then_pc: usize,
        else_pc: usize,
    },
    Return(Option<Register>),
}

pub struct Builder<'a> {
    program: &'a mut Program,
}

impl<'a> Builder<'a> {
    pub fn new(program: &'a mut Program) -> Self {
        Self { program }
    }
    pub fn register(&mut self) -> Register {
        let register = self.program.register_count;
        self.program.register_count += 1;
        register
    }
    pub fn operation(&mut self, operation: Operation<Register>) {
        self.program
            .instructions
            .push(Instruction::Operation(operation));
    }
    pub fn jump(&mut self, pc: usize) {
        self.program.instructions.push(Instruction::Jump(pc));
    }
    pub fn branch(&mut self, condition: Register, then_pc: usize, else_pc: usize) {
        self.program.instructions.push(Instruction::Branch {
            condition,
            then_pc,
            else_pc,
        });
    }
    pub fn ret(&mut self, value: Option<Register>) {
        self.program.instructions.push(Instruction::Return(value));
    }
}
