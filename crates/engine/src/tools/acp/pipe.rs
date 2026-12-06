use std::io::{self, Read, Write};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

const POLL: Duration = Duration::from_secs(1);

pub struct PipeReader {
    rx: Receiver<Vec<u8>>,
    pending: Vec<u8>,
    at: usize,
}

pub struct PipeWriter {
    tx: Sender<Vec<u8>>,
}

pub struct PipeEnd {
    pub reader: PipeReader,
    pub writer: PipeWriter,
}

pub fn pair() -> (PipeEnd, PipeEnd) {
    let (a_tx, a_rx) = channel();
    let (b_tx, b_rx) = channel();
    (
        PipeEnd {
            reader: PipeReader::new(b_rx),
            writer: PipeWriter { tx: a_tx },
        },
        PipeEnd {
            reader: PipeReader::new(a_rx),
            writer: PipeWriter { tx: b_tx },
        },
    )
}

impl PipeReader {
    fn new(rx: Receiver<Vec<u8>>) -> PipeReader {
        PipeReader {
            rx,
            pending: Vec::new(),
            at: 0,
        }
    }
}

impl Read for PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        while self.at >= self.pending.len() {
            match self.rx.recv_timeout(POLL) {
                Ok(chunk) => {
                    self.pending = chunk;
                    self.at = 0;
                }
                Err(RecvTimeoutError::Timeout) => {
                    return Err(io::Error::from(io::ErrorKind::Interrupted));
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(0),
            }
        }
        let n = buf.len().min(self.pending.len() - self.at);
        buf[..n].copy_from_slice(&self.pending[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

impl Write for PipeWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        self.tx
            .send(data.to_vec())
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "closed"))?;
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "pipe_tests.rs"]
mod tests;
