//! Host resources available to running scripts.
use kuai_ir::storage::{Idx, IndexVec};
use kurt::{KuInstance, Vendor};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StreamId(u32);

impl Idx for StreamId {
    fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("StreamId index exceeds u32::MAX"))
    }
    fn index(self) -> usize {
        self.0 as usize
    }
}

enum Stream<'a> {
    Input(&'a mut dyn Read),
    Output(&'a mut dyn Write),
    File(File),
}

impl Read for Stream<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Input(input) => input.read(buffer),
            Self::File(file) => file.read(buffer),
            Self::Output(_) => Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "stream is not readable",
            )),
        }
    }
}

impl Write for Stream<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Output(output) => output.write(bytes),
            Self::File(file) => file.write(bytes),
            Self::Input(_) => Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "stream is not writable",
            )),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Output(output) => output.flush(),
            Self::File(file) => file.flush(),
            Self::Input(_) => Ok(()),
        }
    }
}

/// Resources shared across executions that use this runtime.
///
/// Standard streams are borrowed and opened files are owned. Stream IDs refer
/// to this runtime's table, where closed slots are never reused.
pub struct Runtime<'io> {
    streams: IndexVec<StreamId, Option<Stream<'io>>>,
    stdin: StreamId,
    stdout: StreamId,
    stderr: StreamId,
    compute: Option<Compute>,
}

struct Compute {
    vendor: Vendor,
    instance: Option<KuInstance>,
}

impl<'io> Runtime<'io> {
    pub fn new(
        input: &'io mut dyn Read,
        output: &'io mut dyn Write,
        error: &'io mut dyn Write,
    ) -> Self {
        let mut streams = IndexVec::new();
        let stdin = streams.push(Some(Stream::Input(input)));
        let stdout = streams.push(Some(Stream::Output(output)));
        let stderr = streams.push(Some(Stream::Output(error)));
        Self {
            streams,
            stdin,
            stdout,
            stderr,
            compute: None,
        }
    }

    /// Select a vendor to initialize on the first execution with binary operations.
    /// The runtime keeps that instance alive. Kurt allows one live instance per vendor.
    pub fn with_vendor(mut self, vendor: Vendor) -> Self {
        self.compute = Some(Compute {
            vendor,
            instance: None,
        });
        self
    }

    pub(crate) fn compute_instance(&mut self) -> Result<Option<KuInstance>, String> {
        let Some(compute) = &mut self.compute else {
            return Ok(None);
        };
        if compute.instance.is_none() {
            compute.instance = Some(KuInstance::new(compute.vendor).map_err(|cause| {
                format!("could not initialize {:?} vendor: {cause}", compute.vendor)
            })?);
        }
        // A shared owner keeps the bindings alive while the executor borrows Runtime mutably.
        Ok(compute.instance.clone())
    }

    pub fn stdin(&self) -> StreamId {
        self.stdin
    }
    pub fn stdout(&self) -> StreamId {
        self.stdout
    }
    pub fn stderr(&self) -> StreamId {
        self.stderr
    }

    pub fn open(&mut self, path: &Path, options: &OpenOptions) -> io::Result<StreamId> {
        let file = options.open(path)?;
        Ok(self.streams.push(Some(Stream::File(file))))
    }
    pub fn read(&mut self, stream: StreamId, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream(stream)?.read(buffer)
    }
    pub fn write(&mut self, stream: StreamId, bytes: &[u8]) -> io::Result<usize> {
        self.stream(stream)?.write(bytes)
    }
    pub fn write_all(&mut self, stream: StreamId, bytes: &[u8]) -> io::Result<()> {
        self.stream(stream)?.write_all(bytes)
    }
    /// Flushes buffering, without requesting durable filesystem synchronization.
    pub fn flush(&mut self, stream: StreamId) -> io::Result<()> {
        self.stream(stream)?.flush()
    }
    /// Invalidates the handle even if flushing fails. Borrowed ports are not destroyed.
    pub fn close(&mut self, stream: StreamId) -> io::Result<()> {
        let slot = self
            .streams
            .get_mut(stream)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "unknown stream"))?;
        if let Some(mut stream) = slot.take() {
            stream.flush()?;
        }
        Ok(())
    }
    fn stream(&mut self, id: StreamId) -> io::Result<&mut Stream<'io>> {
        self.streams
            .get_mut(id)
            .and_then(Option::as_mut)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "unknown or closed stream"))
    }
}
