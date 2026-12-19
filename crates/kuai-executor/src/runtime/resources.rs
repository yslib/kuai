use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;
use std::sync::{Arc, Weak};

/// A slot is only meaningful in its original table. Keeping a weak reference
/// prevents a destroyed table's address from being reused by a live handle.
#[derive(Clone, Debug)]
pub struct StreamId {
    owner: Weak<()>,
    index: usize,
}

impl StreamId {
    pub(super) fn new(owner: &Arc<()>, index: usize) -> Self {
        Self {
            owner: Arc::downgrade(owner),
            index,
        }
    }

    pub(super) fn index_in(&self, owner: &Arc<()>) -> Option<usize> {
        self.owner
            .ptr_eq(&Arc::downgrade(owner))
            .then_some(self.index)
    }
}

/// Session permissions and files. Closed file slots are never reused.
#[derive(Default)]
pub struct Resources {
    owner: Arc<()>,
    files: Vec<Option<File>>,
    pub(super) allowed_externals: Option<HashSet<String>>,
}

impl Resources {
    pub fn restrict_externals(&mut self, symbols: &[&str]) {
        self.allowed_externals = Some(symbols.iter().map(|s| (*s).to_owned()).collect());
    }

    pub(super) fn open(&mut self, path: &Path, options: &OpenOptions) -> io::Result<StreamId> {
        let file = options.open(path)?;
        let id = StreamId::new(&self.owner, self.files.len());
        self.files.push(Some(file));
        Ok(id)
    }

    pub(super) fn file(&mut self, id: &StreamId) -> io::Result<&mut Option<File>> {
        id.index_in(&self.owner)
            .and_then(|i| self.files.get_mut(i))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "foreign stream"))
    }
}
