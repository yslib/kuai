//! Host resources available during one execution.
mod compute;
mod io;
mod resources;

pub use compute::Compute;
pub use io::Io;
pub use kurt::Vendor;
pub use resources::{Resources, StreamId};
use std::fs::OpenOptions;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::path::Path;
use std::sync::Arc;

pub struct Runtime<'a> {
    resources: &'a mut Resources,
    ports: Arc<()>,
    input: Option<&'a mut dyn Read>,
    outputs: [Option<&'a mut dyn Write>; 2],
    pub(crate) compute: Option<Compute>,
}

impl<'a> Runtime<'a> {
    pub(crate) fn allows_external(&self, symbol: &str) -> bool {
        self.resources
            .allowed_externals
            .as_ref()
            .is_none_or(|allowed| allowed.contains(symbol))
    }

    pub fn new(resources: &'a mut Resources, io: &'a mut Io<'_>) -> Self {
        Self {
            resources,
            ports: Arc::new(()),
            input: Some(io.stdin),
            outputs: [Some(io.stdout), Some(io.stderr)],
            compute: None,
        }
    }

    pub fn with_vendor(self, vendor: Vendor) -> Self {
        self.with_compute(Compute::new(vendor))
    }

    pub fn with_compute(mut self, compute: Compute) -> Self {
        self.compute = Some(compute);
        self
    }

    pub fn stdin(&self) -> StreamId {
        StreamId::new(&self.ports, 0)
    }

    pub fn stdout(&self) -> StreamId {
        StreamId::new(&self.ports, 1)
    }

    pub fn stderr(&self) -> StreamId {
        StreamId::new(&self.ports, 2)
    }

    pub fn open(&mut self, path: &Path, options: &OpenOptions) -> Result<StreamId> {
        self.resources.open(path, options)
    }

    pub fn read(&mut self, id: &StreamId, buffer: &mut [u8]) -> Result<usize> {
        match id.index_in(&self.ports) {
            Some(0) => self.input.as_mut().ok_or_else(closed)?.read(buffer),
            Some(_) => Err(Error::new(
                ErrorKind::PermissionDenied,
                "stream is not readable",
            )),
            None => self
                .resources
                .file(id)?
                .as_mut()
                .ok_or_else(closed)?
                .read(buffer),
        }
    }

    fn writer(&mut self, id: &StreamId) -> Result<&mut dyn Write> {
        match id.index_in(&self.ports) {
            Some(0) => Err(Error::new(
                ErrorKind::PermissionDenied,
                "stream is not writable",
            )),
            Some(i) => Ok(*self.outputs[i - 1].as_mut().ok_or_else(closed)?),
            None => Ok(self.resources.file(id)?.as_mut().ok_or_else(closed)?),
        }
    }

    pub fn write(&mut self, id: &StreamId, bytes: &[u8]) -> Result<usize> {
        self.writer(id)?.write(bytes)
    }

    pub fn write_all(&mut self, id: &StreamId, bytes: &[u8]) -> Result<()> {
        self.writer(id)?.write_all(bytes)
    }

    pub fn flush(&mut self, id: &StreamId) -> Result<()> {
        if id.index_in(&self.ports) == Some(0) && self.input.is_some() {
            return Ok(());
        }
        self.writer(id)?.flush()
    }

    pub fn close(&mut self, id: &StreamId) -> Result<()> {
        match id.index_in(&self.ports) {
            Some(0) => {
                self.input = None;
            }
            Some(i) => {
                if let Some(stream) = self.outputs[i - 1].take() {
                    stream.flush()?;
                }
            }
            None => {
                if let Some(mut file) = self.resources.file(id)?.take() {
                    file.flush()?;
                }
            }
        }
        Ok(())
    }
}

fn closed() -> Error {
    Error::new(ErrorKind::NotConnected, "closed stream")
}
