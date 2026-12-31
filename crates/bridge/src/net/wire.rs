use notchling_platform::waiting::{waits_by_poll, Born, Breaks, Waiting};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::Duration;

pub(crate) trait Wire: Send + Sync {
    fn read(&self, buf: &mut [u8]) -> io::Result<usize>;
    fn write_all(&self, data: &[u8]) -> io::Result<()>;
    fn set_read_timeout(&self, timeout: Duration);
    fn shutdown(&self);
}

pub(crate) struct Line {
    socket: TcpStream,
    born: Born,
    read_ms: AtomicU64,
    write_within: Duration,
    breaks: Arc<Breaks>,
}

impl Line {
    pub fn new(socket: TcpStream, write_within: Duration, breaks: Arc<Breaks>) -> io::Result<Line> {
        waits_by_poll(&socket)?;
        Ok(Line {
            born: Born::of(&socket),
            socket,
            read_ms: AtomicU64::new(0),
            write_within,
            breaks,
        })
    }

    fn waiting(&self, write_within: Duration) -> Waiting<&TcpStream> {
        let read_within = Duration::from_millis(self.read_ms.load(Ordering::SeqCst));
        Waiting::new(&self.socket, self.born, read_within, write_within)
            .telling(self.breaks.clone())
    }

    fn stream(&self) -> Waiting<&TcpStream> {
        self.waiting(self.write_within)
    }

    fn stream_at_once(&self) -> Waiting<&TcpStream> {
        self.waiting(Duration::ZERO)
    }

    fn set_read_timeout(&self, timeout: Duration) {
        let ms = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
        self.read_ms.store(ms.max(1), Ordering::SeqCst);
    }

    fn shutdown(&self) {
        if self.born.is_still(&self.socket) {
            let _ = self.socket.shutdown(Shutdown::Both);
        }
    }
}

pub(crate) struct PlainWire {
    line: Line,
    writing: Mutex<()>,
}

impl PlainWire {
    pub fn new(line: Line) -> PlainWire {
        PlainWire {
            line,
            writing: Mutex::new(()),
        }
    }
}

impl Wire for PlainWire {
    fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        self.line.stream().read(buf)
    }
    fn write_all(&self, data: &[u8]) -> io::Result<()> {
        let _one_at_a_time = lock(&self.writing);
        self.line.stream().write_all(data)
    }
    fn set_read_timeout(&self, timeout: Duration) {
        self.line.set_read_timeout(timeout);
    }
    fn shutdown(&self) {
        self.line.shutdown();
    }
}

struct TlsState {
    conn: rustls::ServerConnection,
    pending: Vec<u8>,
}

pub(crate) struct TlsWire {
    line: Line,
    state: Mutex<TlsState>,
}

impl TlsWire {
    pub fn new(line: Line, conn: rustls::ServerConnection) -> TlsWire {
        TlsWire {
            line,
            state: Mutex::new(TlsState {
                conn,
                pending: Vec::new(),
            }),
        }
    }

    fn flush(&self, state: &mut TlsState) -> io::Result<()> {
        flush(state, self.line.stream())
    }

    fn plaintext(&self, buf: &mut [u8]) -> io::Result<Option<usize>> {
        let mut state = lock(&self.state);
        loop {
            match state.conn.reader().read(buf) {
                Ok(n) => return Ok(Some(n)),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e),
            }
            if state.pending.is_empty() {
                self.flush(&mut state)?;
                return Ok(None);
            }
            let TlsState { conn, pending } = &mut *state;
            let taken = conn.read_tls(&mut &pending[..])?;
            pending.drain(..taken);
            let processed = state.conn.process_new_packets();
            let _ = self.flush(&mut state);
            if let Err(e) = processed {
                return Err(io::Error::new(io::ErrorKind::InvalidData, e));
            }
            if taken == 0 && state.conn.wants_read() {
                return Err(io::Error::other("TLS buffer full"));
            }
        }
    }
}

fn flush(state: &mut TlsState, mut to: Waiting<&TcpStream>) -> io::Result<()> {
    while state.conn.wants_write() {
        state.conn.write_tls(&mut to)?;
    }
    Ok(())
}

impl Wire for TlsWire {
    fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(n) = self.plaintext(buf)? {
            return Ok(n);
        }
        let mut raw = [0u8; 16 * 1024];
        let n = self.line.stream().read(&mut raw)?;
        if n == 0 {
            return Ok(0);
        }
        lock(&self.state).pending.extend_from_slice(&raw[..n]);
        match self.plaintext(buf)? {
            Some(n) => Ok(n),
            None => Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "no plaintext yet",
            )),
        }
    }

    fn write_all(&self, data: &[u8]) -> io::Result<()> {
        let mut state = lock(&self.state);
        let mut rest = data;
        while !rest.is_empty() {
            let n = state.conn.writer().write(rest)?;
            self.flush(&mut state)?;
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            rest = &rest[n..];
        }
        self.flush(&mut state)
    }

    fn set_read_timeout(&self, timeout: Duration) {
        self.line.set_read_timeout(timeout);
    }

    fn shutdown(&self) {
        let state = match self.state.try_lock() {
            Ok(state) => Some(state),
            Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        if let Some(mut state) = state {
            state.conn.send_close_notify();
            let _ = flush(&mut state, self.line.stream_at_once());
        }
        self.line.shutdown();
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
