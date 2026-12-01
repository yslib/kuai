//! Encode LIR identities into register slots and instruction offsets.
use kuai_ir::{lir, opcode};
use std::collections::HashMap;

pub fn lower(source: &lir::Program) -> Result<opcode::Program, String> {
    let mut labels = HashMap::new();
    let mut pc = 0;
    for instruction in &source.instructions {
        if let lir::Instruction::Label(label) = instruction {
            if labels.insert(*label, pc).is_some() {
                return Err(format!("duplicate label {label}"));
            }
        } else {
            pc += 1;
        }
    }
    let address = |label: &lir::LabelId| -> Result<usize, String> {
        match labels.get(label) {
            Some(&address) if address < pc => Ok(address),
            Some(_) => Err(format!("label {label} has no instruction")),
            None => Err(format!("undefined label {label}")),
        }
    };
    if pc == 0 {
        return Err("program has no instructions".into());
    }
    let mut program = opcode::Program {
        functions: source.functions.clone(),
        tensor_payloads: source.tensor_payloads.clone(),
        ..Default::default()
    };
    let mut builder = opcode::Builder::new(&mut program);
    let registers: HashMap<_, _> = source
        .registers
        .indices()
        .map(|register| (register, builder.register()))
        .collect();
    for instruction in &source.instructions {
        use lir::Instruction as L;
        match instruction {
            L::Label(_) => {}
            L::Operation(operation) => {
                builder.operation(operation.map_registers(|register| registers[&register]));
            }
            L::Jump(label) => builder.jump(address(label)?),
            L::Branch {
                condition,
                then_label,
                else_label,
            } => {
                builder.branch(
                    registers[condition],
                    address(then_label)?,
                    address(else_label)?,
                );
            }
            L::Return(value) => builder.ret(value.map(|register| registers[&register])),
        }
    }
    Ok(program)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_must_be_bound_once_and_target_an_instruction() {
        for (bindings, trailing) in [(0, false), (2, false), (1, true)] {
            let mut source = lir::Program::default();
            {
                let mut builder = lir::Builder::new(&mut source);
                let label = builder.label();
                builder.jump(label);
                for _ in 0..bindings {
                    builder.bind(label);
                }
                if !trailing {
                    builder.ret(None);
                }
            }
            assert!(lower(&source).is_err());
        }
    }
}
