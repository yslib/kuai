//! Lower structured control flow from a read-only HIR into a MIR builder.
use kuai_ir::{BinaryOp, Constant, hir, mir};
use std::collections::HashMap;

pub fn lower(source: &hir::Program) -> mir::Program {
    let mut program = mir::Program {
        globals: source.globals.clone(),
        imports: source.imports.clone(),
        declarations: source.declarations.clone(),
        functions: source.functions.clone(),
        tensor_payloads: source.tensor_payloads.clone(),
        ..Default::default()
    };
    let mut builder = mir::Builder::new(&mut program);
    let locals = source
        .locals
        .indices()
        .map(|local| (local, builder.register()))
        .collect();
    Lowerer {
        source,
        builder,
        locals,
        loops: Vec::new(),
    }
    .statements(source.body);
    program
}

struct LoopTargets {
    increment: mir::BlockId,
    exit: mir::BlockId,
}

struct Lowerer<'source, 'output> {
    source: &'source hir::Program,
    builder: mir::Builder<'output>,
    locals: HashMap<hir::LocalId, mir::RegisterId>,
    loops: Vec<LoopTargets>,
}

impl Lowerer<'_, '_> {
    fn expression(&mut self, id: hir::ExprId) -> mir::RegisterId {
        // HIR can share expression records, but mutable reads are only reusable
        // within this evaluation. A later statement must observe new local values.
        self.expression_inner(id, &mut HashMap::new())
    }

    fn expression_inner(
        &mut self,
        id: hir::ExprId,
        values: &mut HashMap<hir::ExprId, mir::RegisterId>,
    ) -> mir::RegisterId {
        if let Some(&value) = values.get(&id) {
            return value;
        }
        let source = self.source;
        let value = match &source.expressions[id] {
            hir::Expression::Call { function, args } => {
                let args: Vec<_> = args
                    .iter()
                    .map(|arg| self.expression_inner(*arg, values))
                    .collect();
                self.builder.call(*function, &args)
            }
            hir::Expression::Constant(value) => self.builder.constant(value.clone()),
            hir::Expression::TensorLiteral(payload) => self.builder.load_tensor(*payload),
            hir::Expression::Global(global) => self.builder.load_global(*global),
            hir::Expression::Local(local) => self.builder.copy(self.locals[local]),
            hir::Expression::Negate(operand) => {
                let operand = self.expression_inner(*operand, values);
                self.builder.negate(operand)
            }
            hir::Expression::Not(operand) => {
                let operand = self.expression_inner(*operand, values);
                self.builder.not(operand)
            }
            hir::Expression::Binary { op, left, right } => {
                let left = self.expression_inner(*left, values);
                if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    self.short_circuit(*op, left, *right)
                } else {
                    let right = self.expression_inner(*right, values);
                    self.builder.binary(*op, left, right)
                }
            }
        };
        values.insert(id, value);
        value
    }

    fn short_circuit(
        &mut self,
        op: BinaryOp,
        left: mir::RegisterId,
        right: hir::ExprId,
    ) -> mir::RegisterId {
        let result = self.builder.copy(left);
        let rhs = self.builder.block();
        let join = self.builder.block();
        if op == BinaryOp::And {
            self.builder.branch(left, rhs, join);
        } else {
            self.builder.branch(left, join, rhs);
        }
        self.builder.switch_to(rhs);
        // Values computed only on this path cannot be reused after the join.
        let right = self.expression(right);
        let value = self.builder.binary(op, left, right);
        self.builder.assign(result, value);
        self.builder.jump(join);
        self.builder.switch_to(join);
        result
    }

    fn statements(&mut self, block: hir::BlockId) {
        let source = self.source;
        for statement in &source.blocks[block].statements {
            if !self.builder.is_open() {
                break;
            }
            match statement {
                hir::Statement::StoreGlobal { global, value } => {
                    let src = self.expression(*value);
                    self.builder.store_global(*global, src);
                }
                hir::Statement::Assign { local, value } => {
                    let src = self.expression(*value);
                    self.builder.assign(self.locals[local], src);
                }
                hir::Statement::Evaluate(value) => {
                    self.expression(*value);
                }
                hir::Statement::Return(value) => {
                    let src = self.expression(*value);
                    self.builder.ret(Some(src));
                }
                hir::Statement::Break => {
                    self.builder
                        .jump(self.loops.last().expect("HIR break must be in a loop").exit);
                }
                hir::Statement::Continue => {
                    self.builder.jump(
                        self.loops
                            .last()
                            .expect("HIR continue must be in a loop")
                            .increment,
                    );
                }
                hir::Statement::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    let condition = self.expression(*condition);
                    let then_block = self.builder.block();
                    let else_block = self.builder.block();
                    let join = self.builder.block();
                    self.builder.branch(condition, then_block, else_block);
                    self.builder.switch_to(then_block);
                    self.statements(*then_body);
                    self.builder.jump(join);
                    self.builder.switch_to(else_block);
                    self.statements(*else_body);
                    self.builder.jump(join);
                    self.builder.switch_to(join);
                }
                hir::Statement::For {
                    local,
                    start,
                    end,
                    step,
                    body,
                } => {
                    self.for_loop(*local, *start, *end, *step, *body);
                }
            }
        }
    }

    fn for_loop(
        &mut self,
        local: hir::LocalId,
        start: hir::ExprId,
        end: hir::ExprId,
        step: hir::ExprId,
        body: hir::BlockId,
    ) {
        // Each expression result is a snapshot, independent of loop-body writes.
        let start = self.expression(start);
        let end = self.expression(end);
        let step = self.expression(step);
        let local = self.locals[&local];
        self.builder.check_range(start, end, step);
        self.builder.assign(local, start);
        let zero = self.builder.constant(Constant::Int(0));
        let ascending = self.builder.binary(BinaryOp::Greater, step, zero);

        let direction = self.builder.block();
        let ascending_test = self.builder.block();
        let descending_test = self.builder.block();
        let body_block = self.builder.block();
        let increment = self.builder.block();
        let exit = self.builder.block();
        self.builder.jump(direction);
        self.builder.switch_to(direction);
        self.builder
            .branch(ascending, ascending_test, descending_test);
        for (block, op) in [
            (ascending_test, BinaryOp::Less),
            (descending_test, BinaryOp::Greater),
        ] {
            self.builder.switch_to(block);
            let condition = self.builder.binary(op, local, end);
            self.builder.branch(condition, body_block, exit);
        }
        self.builder.switch_to(body_block);
        self.loops.push(LoopTargets { increment, exit });
        self.statements(body);
        self.loops.pop();
        self.builder.jump(increment);

        self.builder.switch_to(increment);
        let next = self.builder.binary(BinaryOp::Add, local, step);
        self.builder.assign(local, next);
        self.builder.jump(direction);
        self.builder.switch_to(exit);
    }
}
