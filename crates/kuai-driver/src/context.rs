use crate::attr::traits::Artifact;
use sema::symbol::*;
use syntax::name::Interner;
use syntax::name::NameId;

use std::sync::{Arc, RwLock};

pub struct Context {
    pub interner: Interner,
    pub global_scope: Arc<RwLock<Scope>>,
    pub artifacts: Vec<Artifact>,
}

impl Context {
    pub fn new() -> Self {
        Context {
            interner: Interner::new(),
            global_scope: Arc::new(RwLock::new(Scope::new(None, ScopeKind::Global))),
            artifacts: Vec::new(),
        }
    }

    pub fn lookup(&self, id: NameId) -> &str {
        self.interner.resolve(&id)
    }
}

impl Default for Context {
    fn default() -> Self {
        Self::new()
    }
}
