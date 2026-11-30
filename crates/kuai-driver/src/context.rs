use crate::attr::traits::Artifact;
use syntax::name::Interner;
use syntax::name::NameId;

pub struct Context {
    pub interner: Interner,
    pub artifacts: Vec<Artifact>,
}

impl Context {
    pub fn new() -> Self {
        Context {
            interner: Interner::new(),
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
