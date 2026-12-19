//! Lay out MIR blocks, explicitly remapping registers and block identities.
use kuai_ir::{lir, mir};
use std::collections::HashMap;

pub fn lower(source: &mir::Program) -> lir::Program {
    let mut program = lir::Program {
        globals: source.globals.clone(),
        imports: source.imports.clone(),
        declarations: source.declarations.clone(),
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
