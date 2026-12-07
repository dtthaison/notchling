use super::process::{read_lines, Killer, Output, Spawned, ToolProcess, MAX_LINE};
use std::io::{self, Read, Write};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard};

pub trait Source: Read + Send + 'static {
    fn closer(&self) -> Arc<dyn Killer>;
}

pub struct UntilPeerCloses<R>(pub R);

struct NoCloser;

type Sink = Box<dyn Write + Send>;

enum Slot {
    Free(Sink),
    Lent,
    Gone,
}

struct Shared {
    slot: Mutex<Slot>,
    reader: Arc<dyn Killer>,
}

struct Loan<'a> {
    shared: &'a Shared,
    sink: Option<Sink>,
    sound: bool,
}

struct Stoppable<R> {
    inner: R,
    shared: Arc<Shared>,
}

struct StreamProcess {
    shared: Arc<Shared>,
}

pub fn spawned_over<R, W>(reader: R, writer: W) -> Spawned
where
    R: Source,
    W: Write + Send + 'static,
{
    spawned(reader, writer)
}

pub(super) fn spawned<R, W>(reader: R, writer: W) -> Spawned
where
    R: Source,
    W: Write + Send + 'static,
{
    let shared = Arc::new(Shared {
        slot: Mutex::new(Slot::Free(Box::new(writer))),
        reader: reader.closer(),
    });
    let (tx, rx) = channel();
    let lines = Stoppable {
        inner: reader,
        shared: shared.clone(),
    };
    let listener = shared.clone();
    std::thread::spawn(move || {
        read_lines(lines, MAX_LINE, |out| {
            if tx.send(out).is_err() {
                listener.kill();
            }
        });
        let _ = tx.send(Output::Closed(None));
    });
    Spawned {
        process: Box::new(StreamProcess { shared }),
        output: rx,
    }
}

impl<R: Read> Read for UntilPeerCloses<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl<R: Read + Send + 'static> Source for UntilPeerCloses<R> {
    fn closer(&self) -> Arc<dyn Killer> {
        Arc::new(NoCloser)
    }
}

impl Killer for NoCloser {
    fn kill(&self) {}
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn swap(&self, next: Slot) -> Slot {
        std::mem::replace(&mut *self.lock(), next)
    }

    fn is_killed(&self) -> bool {
        matches!(*self.lock(), Slot::Gone)
    }

    fn send(&self, line: &str) -> io::Result<()> {
        let mut data = Vec::with_capacity(line.len() + 1);
        data.extend_from_slice(line.as_bytes());
        data.push(b'\n');
        let mut loan = self.lend()?;
        loan.write(&data)
    }

    fn lend(&self) -> io::Result<Loan<'_>> {
        let mut slot = self.lock();
        match std::mem::replace(&mut *slot, Slot::Lent) {
            Slot::Free(sink) => Ok(Loan {
                shared: self,
                sink: Some(sink),
                sound: false,
            }),
            other => {
                *slot = other;
                Err(closed())
            }
        }
    }

    fn give_back(&self, sink: Sink) -> Option<Sink> {
        let mut slot = self.lock();
        if matches!(*slot, Slot::Lent) {
            *slot = Slot::Free(sink);
            None
        } else {
            Some(sink)
        }
    }
}

impl Killer for Shared {
    fn kill(&self) {
        let before = self.swap(Slot::Gone);
        if matches!(before, Slot::Gone) {
            return;
        }
        self.reader.kill();
        drop(before);
    }
}

impl Loan<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        let Some(sink) = self.sink.as_mut() else {
            return Err(closed());
        };
        let result = sink.write_all(data).and_then(|()| sink.flush());
        self.sound = result.is_ok();
        result
    }
}

impl Drop for Loan<'_> {
    fn drop(&mut self) {
        let Some(sink) = self.sink.take() else {
            return;
        };
        if self.sound {
            let late = self.shared.give_back(sink);
            drop(late);
        } else {
            drop(sink);
            self.shared.kill();
        }
    }
}

impl<R: Read> Read for Stoppable<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.shared.is_killed() {
            return Ok(0);
        }
        let n = self.inner.read(buf)?;
        if self.shared.is_killed() {
            return Ok(0);
        }
        Ok(n)
    }
}

impl ToolProcess for StreamProcess {
    fn write_line(&mut self, line: &str) -> io::Result<()> {
        self.shared.send(line)
    }

    fn killer(&self) -> Arc<dyn Killer> {
        self.shared.clone()
    }
}

impl Drop for StreamProcess {
    fn drop(&mut self) {
        self.shared.kill();
    }
}

fn closed() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "closed")
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;
