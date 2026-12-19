//! Names and signatures visible to the compiler across submissions.
use kuai_ir::function::ExternalFunction;
use std::collections::HashMap;

pub enum Symbol {
    Variable,
    External(ExternalFunction),
}

#[derive(Default)]
pub struct SymbolTable {
    symbols: HashMap<String, Symbol>,
}

impl SymbolTable {
    pub fn lookup(&self, name: &str) -> Option<&Symbol> {
        self.symbols.get(name)
    }

    pub fn insert(&mut self, name: String, symbol: Symbol) {
        self.symbols.insert(name, symbol);
    }
}
