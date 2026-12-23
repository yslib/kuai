//! Resolved, structured control flow with flat, body-owned expression/block tables.
use crate::function::{ExternalFunction, FunctionId};
use crate::global::{GlobalId, Import};
use crate::storage::{Idx, IndexVec};
use crate::tensor::{TensorPayload, TensorPayloadId};
use crate::{BinaryOp, Constant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LocalId(u32);

impl Idx for LocalId {
    fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("LocalId index exceeds u32::MAX"))
    }
    fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExprId(u32);

impl Idx for ExprId {
    fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("ExprId index exceeds u32::MAX"))
    }
    fn index(self) -> usize {
        self.0 as usize
    }
}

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

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub globals: IndexVec<GlobalId, String>,
    pub imports: Vec<Import>,
    /// Script names of external functions to publish after successful binding.
    pub declarations: Vec<(String, FunctionId)>,
    pub functions: IndexVec<FunctionId, ExternalFunction>,
    pub tensor_payloads: IndexVec<TensorPayloadId, TensorPayload>,
    pub locals: IndexVec<LocalId, ()>,
    pub expressions: IndexVec<ExprId, Expression>,
    pub blocks: IndexVec<BlockId, Block>,
    pub body: BlockId,
}

impl Default for Program {
    fn default() -> Self {
        let mut blocks = IndexVec::new();
        let body = blocks.push(Block::default());
        Self {
            globals: IndexVec::new(),
            imports: Vec::new(),
            declarations: Vec::new(),
            functions: IndexVec::new(),
            tensor_payloads: IndexVec::new(),
            locals: IndexVec::new(),
            expressions: IndexVec::new(),
            blocks,
            body,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub statements: Vec<Statement>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expression {
    Call {
        function: FunctionId,
        args: Vec<ExprId>,
    },
    Constant(Constant),
    TensorLiteral(TensorPayloadId),
    Local(LocalId),
    Global(GlobalId),
    Negate(ExprId),
    Not(ExprId),
    Binary {
        op: BinaryOp,
        left: ExprId,
        right: ExprId,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Statement {
    StoreGlobal {
        global: GlobalId,
        value: ExprId,
    },
    Assign {
        local: LocalId,
        value: ExprId,
    },
    If {
        condition: ExprId,
        then_body: BlockId,
        else_body: BlockId,
    },
    For {
        local: LocalId,
        start: ExprId,
        end: ExprId,
        step: ExprId,
        body: BlockId,
    },
    Break,
    Continue,
    Return(ExprId),
    Evaluate(ExprId),
}

pub struct Builder<'a> {
    program: &'a mut Program,
}

impl<'a> Builder<'a> {
    pub fn new(program: &'a mut Program) -> Self {
        Self { program }
    }
    pub fn local(&mut self) -> LocalId {
        self.program.locals.push(())
    }
    pub fn external(&mut self, declaration: ExternalFunction) -> FunctionId {
        self.program.functions.push(declaration)
    }
    pub fn import(&mut self, import: Import) {
        self.program.imports.push(import);
    }
    pub fn declare_external(&mut self, name: &str, function: FunctionId) {
        self.program.declarations.push((name.to_owned(), function));
    }
    pub fn call(&mut self, function: FunctionId, args: &[ExprId]) -> ExprId {
        self.program.expressions.push(Expression::Call {
            function,
            args: args.to_vec(),
        })
    }
    pub fn block(&mut self) -> BlockId {
        self.program.blocks.push(Block::default())
    }
    pub fn constant(&mut self, value: Constant) -> ExprId {
        self.program.expressions.push(Expression::Constant(value))
    }
    pub fn tensor_literal(&mut self, payload: TensorPayload) -> ExprId {
        let payload = self.program.tensor_payloads.push(payload);
        self.program
            .expressions
            .push(Expression::TensorLiteral(payload))
    }
    pub fn global(&mut self, name: &str) -> GlobalId {
        self.program.globals.push(name.to_owned())
    }
    pub fn read_global(&mut self, global: GlobalId) -> ExprId {
        self.program.expressions.push(Expression::Global(global))
    }
    pub fn read_local(&mut self, local: LocalId) -> ExprId {
        self.program.expressions.push(Expression::Local(local))
    }
    pub fn negate(&mut self, value: ExprId) -> ExprId {
        self.program.expressions.push(Expression::Negate(value))
    }
    pub fn not(&mut self, value: ExprId) -> ExprId {
        self.program.expressions.push(Expression::Not(value))
    }
    pub fn binary(&mut self, op: BinaryOp, left: ExprId, right: ExprId) -> ExprId {
        self.program
            .expressions
            .push(Expression::Binary { op, left, right })
    }
    pub fn append(&mut self, block: BlockId, statement: Statement) {
        self.program.blocks[block].statements.push(statement);
    }
}
