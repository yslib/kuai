//! Index into a single program's table of global names.
use crate::function::FunctionId;
use crate::storage::Idx;

/// Names a program reads from the target session before defining them itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Import {
    Variable(GlobalId),
    External { name: String, function: FunctionId },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlobalId(u32);

impl Idx for GlobalId {
    fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("GlobalId index exceeds u32::MAX"))
    }
    fn index(self) -> usize {
        self.0 as usize
    }
}
