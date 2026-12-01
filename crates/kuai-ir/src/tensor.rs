//! Host data for a tensor literal, shared by the lowering stages.
use crate::storage::Idx;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TensorPayloadId(u32);

impl Idx for TensorPayloadId {
    fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("TensorPayloadId index exceeds u32::MAX"))
    }

    fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TensorPayload {
    /// A vector has one extent. A matrix stores rows followed by columns.
    pub shape: Vec<usize>,
    /// Contiguous column-major elements, in Kurt's upload order.
    pub data: TensorData,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TensorData {
    I64(Arc<[i64]>),
    F64(Arc<[f64]>),
    Bool(Arc<[bool]>),
}
