use crate::Value;
use std::collections::HashMap;

/// Values of initialized top-level variables in this session.
#[derive(Default)]
pub(crate) struct Globals {
    pub values: HashMap<String, Value>,
}
