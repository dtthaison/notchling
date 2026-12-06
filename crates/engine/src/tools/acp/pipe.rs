use super::process::Killer;
use super::stream::Source;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

const LOOK_AGAIN: Duration = Duration::from_millis(250);

#[derive(Default)]
struct Lane {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    chunks: VecDeque<Vec<u8>>,
    no_writer: bool,
    no_reader: bool,
}

pub struct PipeReader {
    lane: Arc<Lane>,
    pending: Vec<u8>,
    at: usize,
}

pub struct PipeWriter {
    lane: Arc<Lane>,
}

pub struct PipeEnd {
    pub reader: PipeReader,
    pub writer: PipeWriter,
}

struct ReadCloser(Arc<Lane>);

pub fn pair() -> (PipeEnd, PipeEnd) {
    let (a_writer, b_reader) = lane();
    let (b_writer, a_reader) = lane();
    (
        PipeEnd {
            reader: a_reader,
            writer: a_writer,
        },
        PipeEnd {
            reader: b_reader,
            writer: b_writer,
        },
    )
}

fn lane() -> (PipeWriter, PipeReader) {
    let lane = Arc::new(Lane::default());
    let writer = PipeWriter { lane: lane.clone() };
    let reader = PipeReader {
        lane,
        pending: Vec::new(),
        at: 0,
    };
    (writer, reader)
}

impl Lane {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn push(&self, chunk: Vec<u8>) -> io::Result<()> {
        let mut state = self.lock();
        if state.no_reader {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"));
        }
        state.chunks.push_back(chunk);
        drop(state);
        self.changed.notify_all();
        Ok(())
    }

    fn pop(&self) -> Option<Vec<u8>> {
        let mut state = self.lock();
        loop {
            if state.no_reader {
                return None;
            }
            if let Some(chunk) = state.chunks.pop_front() {
                return Some(chunk);
            }
            if state.no_writer {
                return None;
            }
            state = self
                .changed
                .wait_timeout(state, LOOK_AGAIN)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    fn reader_gone(&self) -> bool {
        self.lock().no_reader
    }

    fn end_writing(&self) {
        self.lock().no_writer = true;
        self.changed.notify_all();
    }

    fn end_reading(&self) {
        let unread = {
            let mut state = self.lock();
            state.no_reader = true;
            std::mem::take(&mut state.chunks)
        };
        self.changed.notify_all();
        drop(unread);
    }
}

impl Read for PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.lane.reader_gone() {
            return Ok(0);
        }
        while self.at >= self.pending.len() {
            let Some(chunk) = self.lane.pop() else {
                return Ok(0);
            };
            self.pending = chunk;
            self.at = 0;
        }
        let n = buf.len().min(self.pending.len() - self.at);
        buf[..n].copy_from_slice(&self.pending[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

impl Source for PipeReader {
    fn closer(&self) -> Arc<dyn Killer> {
        Arc::new(ReadCloser(self.lane.clone()))
    }
}

impl Killer for ReadCloser {
    fn kill(&self) {
        self.0.end_reading();
    }
}

impl Drop for PipeReader {
    fn drop(&mut self) {
        self.lane.end_reading();
    }
}

impl Write for PipeWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        self.lane.push(data.to_vec())?;
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for PipeWriter {
    fn drop(&mut self) {
        self.lane.end_writing();
    }
}

#[cfg(test)]
#[path = "pipe_tests.rs"]
mod tests;
