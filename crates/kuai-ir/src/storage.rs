//! Append-only, body-owned records. IDs remain valid while slots are preserved.
//! An ID must stay with its owning body; equal slot numbers in other bodies
//! do not identify the same entity. No removal or compaction is exposed.
use std::fmt;
use std::hash::Hash;
use std::marker::PhantomData;
use std::ops::{Index, IndexMut};

/// An index domain, independent of the type of record stored at that index.
pub trait Idx: Copy + Eq + fmt::Debug + Hash {
    /// Panics if the index cannot be represented. Must round-trip through `index`.
    fn new(index: usize) -> Self;
    fn index(self) -> usize;
}

/// Append-only storage indexed by a distinct ID type.
///
/// ```compile_fail
/// use kuai_ir::{hir, storage::IndexVec};
/// let mut expressions: IndexVec<hir::ExprId, ()> = IndexVec::new();
/// let expr = expressions.push(());
/// let mut blocks: IndexVec<hir::BlockId, ()> = IndexVec::new();
/// blocks.push(());
/// let _ = blocks[expr]; // Same payload type, different index domains.
/// ```
///
/// ```compile_fail
/// use kuai_ir::hir::{Builder, Program};
/// let mut program = Program::default();
/// let block = program.body;
/// Builder::new(&mut program).negate(block); // BlockId is not ExprId.
/// ```
///
/// ```compile_fail
/// use kuai_ir::{lir, mir};
/// let mut source = mir::Program::default();
/// let register = mir::Builder::new(&mut source).register();
/// let mut destination = lir::Program::default();
/// lir::Builder::new(&mut destination).ret(Some(register)); // Stage IDs differ.
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct IndexVec<I: Idx, T> {
    records: Vec<T>,
    marker: PhantomData<fn(I) -> I>,
}

impl<I: Idx, T> Default for IndexVec<I, T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<I: Idx, T> IndexVec<I, T> {
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
            marker: PhantomData,
        }
    }

    pub fn push(&mut self, record: T) -> I {
        let id = I::new(self.records.len());
        self.records.push(record);
        id
    }

    pub fn get(&self, id: I) -> Option<&T> {
        self.records.get(id.index())
    }

    pub fn get_mut(&mut self, id: I) -> Option<&mut T> {
        self.records.get_mut(id.index())
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &T> {
        self.records.iter()
    }

    pub fn iter_enumerated(&self) -> impl ExactSizeIterator<Item = (I, &T)> {
        self.records
            .iter()
            .enumerate()
            .map(|(index, record)| (I::new(index), record))
    }

    pub fn indices(&self) -> impl ExactSizeIterator<Item = I> {
        (0..self.len()).map(I::new)
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

impl<I: Idx, T> Index<I> for IndexVec<I, T> {
    type Output = T;
    fn index(&self, id: I) -> &T {
        &self.records[id.index()]
    }
}
impl<I: Idx, T> IndexMut<I> for IndexVec<I, T> {
    fn index_mut(&mut self, id: I) -> &mut T {
        &mut self.records[id.index()]
    }
}
