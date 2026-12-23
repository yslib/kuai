//! Mutable registers and a control-flow graph owned by one program.
use crate::function::{ExternalFunction, FunctionId};
use crate::global::{GlobalId, Import};
use crate::storage::{Idx, IndexVec};
use crate::tensor::{TensorPayload, TensorPayloadId};
use crate::{BinaryOp, Constant, Operation};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockId(u32);

impl Idx for BlockId {
    fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("BlockId index exceeds u32::MAX"))
    }
    fn index(self) -> usize {
        self.0 as usize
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

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub globals: IndexVec<GlobalId, String>,
    pub imports: Vec<Import>,
    /// Script names of external functions to publish after successful binding.
    pub declarations: Vec<(String, FunctionId)>,
    pub functions: IndexVec<FunctionId, ExternalFunction>,
    pub tensor_payloads: IndexVec<TensorPayloadId, TensorPayload>,
    pub registers: IndexVec<RegisterId, ()>,
    pub blocks: IndexVec<BlockId, Block>,
    pub entry: BlockId,
}

impl Default for Program {
    fn default() -> Self {
        let mut blocks = IndexVec::new();
        let entry = blocks.push(Block::default());
        Self {
            globals: IndexVec::new(),
            imports: Vec::new(),
            declarations: Vec::new(),
            functions: IndexVec::new(),
            tensor_payloads: IndexVec::new(),
            registers: IndexVec::new(),
            blocks,
            entry,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub operations: Vec<Operation<RegisterId>>,
    pub terminator: Terminator,
}

impl Default for Block {
    fn default() -> Self {
        Self {
            operations: Vec::new(),
            terminator: Terminator::Return(None),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Terminator {
    Jump(BlockId),
    Branch {
        condition: RegisterId,
        then_block: BlockId,
        else_block: BlockId,
    },
    Return(Option<RegisterId>),
}

/// Owns the insertion point; lowering policy and loop targets belong to the pass.
pub struct Builder<'a> {
    program: &'a mut Program,
    current: Option<BlockId>,
}

impl<'a> Builder<'a> {
    pub fn new(program: &'a mut Program) -> Self {
        let current = Some(program.entry);
        Self { program, current }
    }
    pub fn is_open(&self) -> bool {
        self.current.is_some()
    }
    pub fn switch_to(&mut self, block: BlockId) {
        self.current = Some(block);
    }
    pub fn block(&mut self) -> BlockId {
        self.program.blocks.push(Block::default())
    }
    pub fn register(&mut self) -> RegisterId {
        self.program.registers.push(())
    }

    pub fn constant(&mut self, value: Constant) -> RegisterId {
        let dst = self.register();
        self.emit(Operation::Constant { dst, value });
        dst
    }
    pub fn load_global(&mut self, global: GlobalId) -> RegisterId {
        let dst = self.register();
        self.emit(Operation::LoadGlobal { dst, global });
        dst
    }
    pub fn store_global(&mut self, global: GlobalId, src: RegisterId) {
        self.emit(Operation::StoreGlobal { global, src });
    }
    pub fn load_tensor(&mut self, payload: TensorPayloadId) -> RegisterId {
        let dst = self.register();
        self.emit(Operation::LoadTensor { dst, payload });
        dst
    }
    pub fn copy(&mut self, src: RegisterId) -> RegisterId {
        let dst = self.register();
        self.assign(dst, src);
        dst
    }
    pub fn assign(&mut self, dst: RegisterId, src: RegisterId) {
        self.emit(Operation::Copy { dst, src });
    }
    pub fn binary(&mut self, op: BinaryOp, left: RegisterId, right: RegisterId) -> RegisterId {
        let dst = self.register();
        self.emit(Operation::Binary {
            dst,
            op,
            left,
            right,
        });
        dst
    }
    pub fn negate(&mut self, src: RegisterId) -> RegisterId {
        let dst = self.register();
        self.emit(Operation::Negate { dst, src });
        dst
    }
    pub fn not(&mut self, src: RegisterId) -> RegisterId {
        let dst = self.register();
        self.emit(Operation::Not { dst, src });
        dst
    }
    pub fn call(&mut self, function: FunctionId, args: &[RegisterId]) -> RegisterId {
        let dst = self.register();
        self.emit(Operation::Call {
            dst,
            function,
            args: args.to_vec(),
        });
        dst
    }
    pub fn check_range(&mut self, start: RegisterId, end: RegisterId, step: RegisterId) {
        self.emit(Operation::CheckRange { start, end, step });
    }
    pub fn jump(&mut self, block: BlockId) {
        self.terminate(Terminator::Jump(block));
    }
    pub fn branch(&mut self, condition: RegisterId, then_block: BlockId, else_block: BlockId) {
        self.terminate(Terminator::Branch {
            condition,
            then_block,
            else_block,
        });
    }
    pub fn ret(&mut self, value: Option<RegisterId>) {
        self.terminate(Terminator::Return(value));
    }

    fn emit(&mut self, operation: Operation<RegisterId>) {
        let current = self.current.expect("operation requires an open block");
        self.program.blocks[current].operations.push(operation);
    }
    fn terminate(&mut self, terminator: Terminator) {
        if let Some(current) = self.current.take() {
            self.program.blocks[current].terminator = terminator;
        }
    }
}
