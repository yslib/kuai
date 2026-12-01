//! Lower structured control flow from a read-only HIR into a MIR builder.
use kuai_ir::{BinaryOp, Value, hir, mir};
use std::collections::HashMap;

pub fn lower(source: &hir::Program) -> mir::Program {
    let mut program = mir::Program {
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
            hir::Expression::Local(local) => self.builder.copy(self.locals[local]),
            hir::Expression::Negate(operand) => {
                let operand = self.expression_inner(*operand, values);
                self.builder.negate(operand)
            }
            hir::Expression::Binary { op, left, right } => {
                let left = self.expression_inner(*left, values);
                let right = self.expression_inner(*right, values);
                self.builder.binary(*op, left, right)
            }
        };
        values.insert(id, value);
        value
    }

    fn statements(&mut self, block: hir::BlockId) {
        let source = self.source;
        for statement in &source.blocks[block].statements {
            if !self.builder.is_open() {
                break;
            }
            match statement {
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
        let zero = self.builder.constant(Value::Int(0));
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

#[cfg(test)]
mod tests {
    use super::*;
    use kuai_ir::Operation;

    fn execute(program: &mir::Program) -> (Value, String) {
        let linear = crate::lowering::lir::lower(program);
        let encoded = crate::lowering::opcode::lower(&linear).unwrap();
        let mut output = Vec::new();
        let value = kuai_executor::execute(
            &encoded,
            &mut kuai_executor::runtime::Runtime::new(
                &mut std::io::empty(),
                &mut output,
                &mut std::io::sink(),
            ),
        )
        .unwrap();
        (value, String::from_utf8(output).unwrap())
    }

    #[test]
    fn shared_expression_lowers_to_one_definition_and_two_uses() {
        let mut source = hir::Program::default();
        let root = source.body;
        {
            let mut builder = hir::Builder::new(&mut source);
            let a = builder.constant(Value::Int(2));
            let b = builder.constant(Value::Int(3));
            let sum = builder.binary(BinaryOp::Add, a, b);
            let square = builder.binary(BinaryOp::Multiply, sum, sum);
            builder.append(root, hir::Statement::Return(square));
        }
        let program = lower(&source);
        let operations = &program.blocks[program.entry].operations;
        let sums: Vec<_> = operations
            .iter()
            .filter_map(|op| match op {
                Operation::Binary {
                    dst,
                    op: BinaryOp::Add,
                    ..
                } => Some(*dst),
                _ => None,
            })
            .collect();
        let [sum] = sums.as_slice() else {
            panic!("sum must have one definition")
        };
        let multiply = operations
            .iter()
            .find(|op| {
                matches!(
                    op,
                    Operation::Binary {
                        op: BinaryOp::Multiply,
                        ..
                    }
                )
            })
            .unwrap();
        assert!(matches!(multiply, Operation::Binary { left, right, .. }
            if left == sum && right == sum));
        assert_eq!(execute(&program).0, Value::Int(25));
    }

    #[test]
    fn shared_local_read_is_reevaluated_after_assignment() {
        let mut source = hir::Program::default();
        let root = source.body;
        {
            let mut builder = hir::Builder::new(&mut source);
            let local = builder.local();
            let first = builder.constant(Value::Int(2));
            builder.append(
                root,
                hir::Statement::Assign {
                    local,
                    value: first,
                },
            );
            let read = builder.read_local(local);
            let square = builder.binary(BinaryOp::Multiply, read, read);
            let function = builder.external(kuai_ir::function::ExternalFunction {
                symbol: "sys_print".into(),
                parameters: vec![kuai_ir::function::ValueType::Any],
                result: kuai_ir::function::ValueType::Unit,
            });
            let printed = builder.call(function, &[square]);
            builder.append(root, hir::Statement::Evaluate(printed));
            let second = builder.constant(Value::Int(3));
            builder.append(
                root,
                hir::Statement::Assign {
                    local,
                    value: second,
                },
            );
            builder.append(root, hir::Statement::Return(square));
        }
        assert_eq!(execute(&lower(&source)), (Value::Int(9), "4\n".into()));
    }
}
