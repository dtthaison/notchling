use super::http::Trust;
use super::http_real::{
    client_config, connect_within, left, resolve_within, LOOKUP_FAILED, LOOKUP_SLOW, NOT_CONNECTED,
};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[path = "http_deadline.rs"]
mod deadline;
use deadline::{remaining, DeadlineSocket};

const TICK: Duration = Duration::from_millis(250);
const MAX_HEAD: usize = 64 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub struct StreamRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub connect_timeout: Duration,
    pub idle_timeout: Duration,
    pub allow_plain: bool,
    pub trust: Trust,
}

impl std::fmt::Debug for StreamRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.headers.iter().map(|(k, _)| k.as_str()).collect();
        f.debug_struct("StreamRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &names)
            .field("body_bytes", &self.body.as_ref().map(Vec::len))
            .field("allow_plain", &self.allow_plain)
            .finish()
    }
}

pub struct StreamResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Read + Send>,
}

impl StreamResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub trait HttpStream: Send + Sync {
    fn open(
        &self,
        request: &StreamRequest,
        cancel: Arc<AtomicBool>,
    ) -> Result<StreamResponse, String>;

    fn open_by(
        &self,
        request: &StreamRequest,
        cancel: Arc<AtomicBool>,
        _deadline: Instant,
    ) -> Result<StreamResponse, String> {
        self.open(request, cancel)
    }

    fn refused_exit(&self) -> Option<i32> {
        None
    }
}

const UNREACHABLE: [&str; 6] = [
    LOOKUP_FAILED,
    LOOKUP_SLOW,
    NOT_CONNECTED,
    HANDSHAKE_SLOW,
    HANDSHAKE_LOST,
    NOT_SENT,
];
const LOST_ON_THE_WAY: [&str; 2] = [CLOSED, HEAD_LOST];
const HANDSHAKE_SLOW: &str = "the secure connection timed out";
const HANDSHAKE_LOST: &str = "the secure connection was lost";
const NOT_SENT: &str = "the request couldn't be sent";
const CLOSED: &str = "the server closed the connection";
const HEAD_LOST: &str = "the answer couldn't be read";
const HEAD_SLOW: &str = "the answer timed out";
const STALLED: &str = "the server stopped answering";

pub fn is_unreachable(message: &str) -> bool {
    UNREACHABLE.contains(&message)
}

pub fn is_cut(message: &str) -> bool {
    LOST_ON_THE_WAY.contains(&message)
}

pub fn closed_message() -> &'static str {
    CLOSED
}

pub fn not_connected_message() -> &'static str {
    NOT_CONNECTED
}

pub fn timed_out_message() -> &'static str {
    HEAD_SLOW
}

pub fn stalled_error() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::TimedOut, STALLED)
}

pub fn cancelled_error() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::ConnectionAborted, "cancelled")
}

pub fn is_cancelled(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::ConnectionAborted && e.to_string() == "cancelled"
}

#[derive(Debug, PartialEq, Eq)]
pub struct Url {
    pub https: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

impl Url {
    pub fn parse(text: &str) -> Result<Url, String> {
        let (https, rest) = if let Some(r) = text.strip_prefix("https://") {
            (true, r)
        } else if let Some(r) = text.strip_prefix("http://") {
            (false, r)
        } else {
            return Err("the address must start with http:// or https://".into());
        };
        let (authority, path) = rest
            .split_once('/')
            .map_or((rest, "/".to_string()), |(a, p)| (a, format!("/{p}")));
        if path.contains(['\r', '\n', ' ']) || authority.contains(['@', ' ']) {
            return Err("the address is not valid".into());
        }
        let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
            let (h, after) = inner.split_once(']').ok_or("the address is not valid")?;
            (h.to_string(), after.strip_prefix(':'))
        } else {
            match authority.rsplit_once(':') {
                Some((h, p)) => (h.to_string(), Some(p)),
                None => (authority.to_string(), None),
            }
        };
        let port = match port {
            None => {
                if https {
                    443
                } else {
                    80
                }
            }
            Some(p) => p
                .parse::<u16>()
                .ok()
                .filter(|p| *p != 0)
                .ok_or("the port is not valid")?,
        };
        if host.is_empty() {
            return Err("the address has no host".into());
        }
        Ok(Url {
            https,
            host: host.to_lowercase(),
            port,
            path,
        })
    }
}

pub struct TlsStream;

enum Conn {
    Plain(DeadlineSocket),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, DeadlineSocket>>),
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Conn::Plain(s) => s.read(buf),
            Conn::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Conn::Plain(s) => s.write(buf),
            Conn::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Conn::Plain(s) => s.flush(),
            Conn::Tls(s) => s.flush(),
        }
    }
}

impl HttpStream for TlsStream {
    fn open(
        &self,
        request: &StreamRequest,
        cancel: Arc<AtomicBool>,
    ) -> Result<StreamResponse, String> {
        self.open_inner(request, cancel, None, |_| Ok(()))
    }

    fn open_by(
        &self,
        request: &StreamRequest,
        cancel: Arc<AtomicBool>,
        deadline: Instant,
    ) -> Result<StreamResponse, String> {
        self.open_inner_with(request, cancel, Some(deadline), false, |_| Ok(()))
    }
}

impl TlsStream {
    pub fn open_checked(
        &self,
        request: &StreamRequest,
        cancel: Arc<AtomicBool>,
        deadline: Instant,
        check: impl FnOnce(&[SocketAddr]) -> Result<(), String>,
    ) -> Result<StreamResponse, String> {
        if request.trust != Trust::System {
            return Err("a checked request needs system TLS trust".into());
        }
        self.open_inner(request, cancel, Some(deadline), check)
    }

    fn open_inner(
        &self,
        request: &StreamRequest,
        cancel: Arc<AtomicBool>,
        deadline: Option<Instant>,
        check: impl FnOnce(&[SocketAddr]) -> Result<(), String>,
    ) -> Result<StreamResponse, String> {
        self.open_inner_with(request, cancel, deadline, deadline.is_some(), check)
    }

    fn open_inner_with(
        &self,
        request: &StreamRequest,
        cancel: Arc<AtomicBool>,
        deadline: Option<Instant>,
        absolute_host: bool,
        check: impl FnOnce(&[SocketAddr]) -> Result<(), String>,
    ) -> Result<StreamResponse, String> {
        let url = Url::parse(&request.url)?;
        if !url.https && !request.allow_plain {
            return Err("plain http isn't allowed for this address".into());
        }
        let connect_by = Instant::now() + request.connect_timeout;
        let connect_by = deadline.map_or(connect_by, |end| end.min(connect_by));
        let addrs = if request.trust == Trust::LoopbackSelfSigned {
            vec![SocketAddr::from((Ipv4Addr::LOCALHOST, url.port))]
        } else if let Ok(ip) = url.host.parse::<IpAddr>() {
            vec![SocketAddr::new(ip, url.port)]
        } else {
            let host = if absolute_host && !url.host.ends_with('.') {
                format!("{}.", url.host)
            } else {
                url.host.clone()
            };
            resolve_within(host, url.port, left(connect_by))?
        };
        check(&addrs)?;
        if cancel.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        let sock = connect_within(&addrs, left(connect_by))?;
        let _ = sock.set_nodelay(true);
        sock.set_read_timeout(Some(TICK))
            .and_then(|_| sock.set_write_timeout(Some(request.connect_timeout)))
            .map_err(|_| "socket failed".to_string())?;
        let sock = DeadlineSocket {
            socket: sock,
            deadline,
            tick: TICK,
        };
        let mut conn = if url.https {
            let config = client_config(request.trust)?;
            let name = rustls::pki_types::ServerName::try_from(url.host.clone())
                .map_err(|_| "bad host".to_string())?;
            let tls = rustls::ClientConnection::new(Arc::new(config), name)
                .map_err(|_| "TLS setup failed".to_string())?;
            Conn::Tls(Box::new(rustls::StreamOwned::new(tls, sock)))
        } else {
            Conn::Plain(sock)
        };
        finish_handshake(&mut conn, &cancel, request.connect_timeout)?;
        conn.write_all(&build_request(request, &url))
            .and_then(|_| conn.flush())
            .map_err(|_| NOT_SENT.to_string())?;
        let idle = request.idle_timeout;
        let mut raw = Raw {
            conn,
            idle,
            last: Instant::now(),
            deadline,
        };
        let mut head = Vec::new();
        let end = loop {
            if let Some(at) = find(&head, b"\r\n\r\n") {
                break at;
            }
            if head.len() > MAX_HEAD {
                return Err("the answer's head was too large".into());
            }
            let mut chunk = [0u8; 4096];
            match raw.read_ticking(&mut chunk, &cancel) {
                Ok(0) => return Err(CLOSED.into()),
                Ok(n) => head.extend_from_slice(&chunk[..n]),
                Err(e) if is_cancelled(&e) => return Err("cancelled".into()),
                Err(e)
                    if e.kind() == std::io::ErrorKind::TimedOut && e.raw_os_error().is_none() =>
                {
                    return Err(HEAD_SLOW.into())
                }
                Err(_) => return Err(HEAD_LOST.into()),
            }
        };
        let (status, headers) = parse_head(&head[..end])?;
        let leftover = head[end + 4..].to_vec();
        let chunked = headers.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
        });
        let length = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, v)| v.trim().parse::<u64>().ok());
        let mode = if chunked {
            Mode::Chunked(ChunkDecoder::default())
        } else if let Some(n) = length {
            Mode::Length(n)
        } else {
            Mode::Close
        };
        let done = matches!(mode, Mode::Length(0));
        Ok(StreamResponse {
            status,
            headers,
            body: Box::new(Body {
                raw,
                mode,
                pending: leftover,
                decoded: VecDeque::new(),
                done,
                cancel,
            }),
        })
    }
}

fn finish_handshake(conn: &mut Conn, cancel: &AtomicBool, limit: Duration) -> Result<(), String> {
    let Conn::Tls(tls) = conn else {
        return Ok(());
    };
    let deadline = Instant::now() + limit;
    while tls.conn.is_handshaking() {
        if cancel.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        match tls.conn.complete_io(&mut tls.sock) {
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                if Instant::now() >= deadline {
                    return Err(HANDSHAKE_SLOW.into());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                return Err("the secure connection couldn't be made".into())
            }
            Err(_) => return Err(HANDSHAKE_LOST.into()),
        }
    }
    Ok(())
}

struct Raw {
    conn: Conn,
    idle: Duration,
    last: Instant,
    deadline: Option<Instant>,
}

impl Raw {
    fn read_ticking(&mut self, buf: &mut [u8], cancel: &AtomicBool) -> std::io::Result<usize> {
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(cancelled_error());
            }
            if let Some(deadline) = self.deadline {
                remaining(deadline)?;
            }
            match self.conn.read(buf) {
                Ok(n) => {
                    self.last = Instant::now();
                    return Ok(n);
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    if self.last.elapsed() > self.idle {
                        return Err(stalled_error());
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(0),
                Err(e) => return Err(e),
            }
        }
    }
}

enum Mode {
    Chunked(ChunkDecoder),
    Length(u64),
    Close,
}

struct Body {
    raw: Raw,
    mode: Mode,
    pending: Vec<u8>,
    decoded: VecDeque<u8>,
    done: bool,
    cancel: Arc<AtomicBool>,
}

impl Read for Body {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        loop {
            if !self.decoded.is_empty() {
                let n = out.len().min(self.decoded.len());
                for (slot, byte) in out.iter_mut().zip(self.decoded.drain(..n)) {
                    *slot = byte;
                }
                return Ok(n);
            }
            if self.done {
                return Ok(0);
            }
            let raw = if self.pending.is_empty() {
                let mut buf = [0u8; 8192];
                let n = self.raw.read_ticking(&mut buf, &self.cancel)?;
                if n == 0 {
                    return match &self.mode {
                        Mode::Chunked(d) if !d.finished() => Err(std::io::Error::new(
                            std::io::ErrorKind::UnexpectedEof,
                            "the stream was cut",
                        )),
                        Mode::Length(left) if *left > 0 => Err(std::io::Error::new(
                            std::io::ErrorKind::UnexpectedEof,
                            "the stream was cut",
                        )),
                        _ => {
                            self.done = true;
                            Ok(0)
                        }
                    };
                }
                buf[..n].to_vec()
            } else {
                std::mem::take(&mut self.pending)
            };
            let mut produced = Vec::new();
            match &mut self.mode {
                Mode::Chunked(d) => {
                    if d.feed(&raw, &mut produced)? {
                        self.done = true;
                    }
                }
                Mode::Length(left) => {
                    let take = (*left).min(raw.len() as u64) as usize;
                    produced.extend_from_slice(&raw[..take]);
                    *left -= take as u64;
                    if *left == 0 {
                        self.done = true;
                    }
                }
                Mode::Close => produced = raw,
            }
            self.decoded.extend(produced);
        }
    }
}

#[derive(Default)]
pub struct ChunkDecoder {
    state: ChunkState,
    line: Vec<u8>,
}

#[derive(Default, PartialEq, Eq)]
enum ChunkState {
    #[default]
    Size,
    Data(usize),
    DataEnd(u8),
    Done,
}

impl ChunkDecoder {
    pub fn finished(&self) -> bool {
        self.state == ChunkState::Done
    }

    pub fn feed(&mut self, bytes: &[u8], out: &mut Vec<u8>) -> std::io::Result<bool> {
        let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
        let mut i = 0;
        while i < bytes.len() {
            match self.state {
                ChunkState::Done => break,
                ChunkState::Size => {
                    let b = bytes[i];
                    i += 1;
                    if b == b'\n' {
                        let text = std::str::from_utf8(&self.line).map_err(|_| bad("bad chunk"))?;
                        let size =
                            usize::from_str_radix(text.split(';').next().unwrap_or("").trim(), 16)
                                .map_err(|_| bad("bad chunk size"))?;
                        self.line.clear();
                        self.state = if size == 0 {
                            ChunkState::Done
                        } else {
                            ChunkState::Data(size)
                        };
                    } else {
                        if self.line.len() > 1024 {
                            return Err(bad("bad chunk size"));
                        }
                        self.line.push(b);
                    }
                }
                ChunkState::Data(left) => {
                    let take = left.min(bytes.len() - i);
                    out.extend_from_slice(&bytes[i..i + take]);
                    i += take;
                    self.state = if take == left {
                        ChunkState::DataEnd(2)
                    } else {
                        ChunkState::Data(left - take)
                    };
                }
                ChunkState::DataEnd(n) => {
                    i += 1;
                    self.state = if n == 1 {
                        ChunkState::Size
                    } else {
                        ChunkState::DataEnd(n - 1)
                    };
                }
            }
        }
        Ok(self.finished())
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn parse_head(head: &[u8]) -> Result<(u16, Vec<(String, String)>), String> {
    let text = std::str::from_utf8(head).map_err(|_| "the answer's head was not text")?;
    let mut lines = text.split("\r\n");
    let status = lines
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or("the answer had no status")?;
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    Ok((status, headers))
}

fn build_request(request: &StreamRequest, url: &Url) -> Vec<u8> {
    let default = if url.https { 443 } else { 80 };
    let host = if url.host.contains(':') {
        format!("[{}]", url.host)
    } else {
        url.host.clone()
    };
    let host = if url.port == default {
        host
    } else {
        format!("{host}:{}", url.port)
    };
    let mut head = format!(
        "{} {} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n",
        request.method, url.path
    );
    for (name, value) in &request.headers {
        if name.contains([':', '\r', '\n']) || value.contains(['\r', '\n']) {
            continue;
        }
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(body) = &request.body {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    let mut out = head.into_bytes();
    if let Some(body) = &request.body {
        out.extend_from_slice(body);
    }
    out
}

pub struct ScriptedStream {
    seen: Mutex<Vec<StreamRequest>>,
    answers: Mutex<VecDeque<Result<ScriptedAnswer, String>>>,
}

#[derive(Clone)]
pub struct ScriptedAnswer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub pieces: Vec<Vec<u8>>,
    pub then_error: Option<String>,
}

impl ScriptedAnswer {
    pub fn new(status: u16, body: &str) -> ScriptedAnswer {
        ScriptedAnswer {
            status,
            headers: Vec::new(),
            pieces: vec![body.as_bytes().to_vec()],
            then_error: None,
        }
    }

    pub fn split(status: u16, body: &str, size: usize) -> ScriptedAnswer {
        ScriptedAnswer {
            status,
            headers: Vec::new(),
            pieces: body
                .as_bytes()
                .chunks(size.max(1))
                .map(<[u8]>::to_vec)
                .collect(),
            then_error: None,
        }
    }
}

impl Default for ScriptedStream {
    fn default() -> ScriptedStream {
        ScriptedStream::new()
    }
}

impl ScriptedStream {
    pub fn new() -> ScriptedStream {
        ScriptedStream {
            seen: Mutex::new(Vec::new()),
            answers: Mutex::new(VecDeque::new()),
        }
    }

    pub fn push(&self, answer: Result<ScriptedAnswer, String>) {
        lock(&self.answers).push_back(answer);
    }

    pub fn requests(&self) -> Vec<StreamRequest> {
        lock(&self.seen).clone()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Scripted {
    pieces: VecDeque<Vec<u8>>,
    then_error: Option<String>,
}

impl Read for Scripted {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some(mut piece) = self.pieces.pop_front() else {
            return match self.then_error.take() {
                Some(m) => Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, m)),
                None => Ok(0),
            };
        };
        let n = piece.len().min(buf.len());
        buf[..n].copy_from_slice(&piece[..n]);
        if n < piece.len() {
            self.pieces.push_front(piece.split_off(n));
        }
        Ok(n)
    }
}

impl HttpStream for ScriptedStream {
    fn open(
        &self,
        request: &StreamRequest,
        cancel: Arc<AtomicBool>,
    ) -> Result<StreamResponse, String> {
        lock(&self.seen).push(request.clone());
        if cancel.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        let answer = lock(&self.answers)
            .pop_front()
            .unwrap_or_else(|| Err("no answer queued".to_string()))?;
        Ok(StreamResponse {
            status: answer.status,
            headers: answer.headers,
            body: Box::new(Scripted {
                pieces: answer.pieces.into(),
                then_error: answer.then_error,
            }),
        })
    }
}

#[cfg(test)]
#[path = "http_stream_tests.rs"]
mod tests;
