//! Lay out MIR blocks, explicitly remapping registers and block identities.
use kuai_ir::{lir, mir};
use std::collections::HashMap;

pub fn lower(source: &mir::Program) -> lir::Program {
    let mut program = lir::Program {
        functions: source.functions.clone(),
        tensor_payloads: source.tensor_payloads.clone(),
        ..Default::default()
    };
    let mut builder = lir::Builder::new(&mut program);
    let registers: HashMap<_, _> = source
        .registers
        .indices()
        .map(|register| (register, builder.register()))
        .collect();
    let labels: HashMap<_, _> = source
        .blocks
        .indices()
        .map(|block| (block, builder.label()))
        .collect();
    // Entry is a semantic edge, not a consequence of the table's storage order.
    let order = std::iter::once(source.entry)
        .chain(source.blocks.indices().filter(|id| *id != source.entry));
    for id in order {
        let block = &source.blocks[id];
        builder.bind(labels[&id]);
        for operation in &block.operations {
            builder.operation(operation.map_registers(|register| registers[&register]));
        }
        match block.terminator {
            mir::Terminator::Jump(block) => builder.jump(labels[&block]),
            mir::Terminator::Branch {
                condition,
                then_block,
                else_block,
            } => {
                builder.branch(
                    registers[&condition],
                    labels[&then_block],
                    labels[&else_block],
                );
            }
            mir::Terminator::Return(value) => {
                builder.ret(value.map(|register| registers[&register]))
            }
        }
    }
    program
}

#[cfg(test)]
mod tests {
    use super::*;
    use kuai_ir::Value;

    #[test]
    fn entry_block_is_independent_of_storage_order() {
        let mut source = mir::Program::default();
        let entry;
        {
            let mut builder = mir::Builder::new(&mut source);
            builder.ret(None);
            entry = builder.block();
            builder.switch_to(entry);
            let value = builder.constant(Value::Int(7));
            builder.ret(Some(value));
        }
        source.entry = entry;
        let program = crate::lowering::opcode::lower(&lower(&source)).unwrap();
        assert_eq!(
            kuai_executor::execute(
                &program,
                &mut kuai_executor::runtime::Runtime::new(
                    &mut std::io::empty(),
                    &mut Vec::new(),
                    &mut std::io::sink()
                )
            )
            .unwrap(),
            Value::Int(7)
        );
    }
}
