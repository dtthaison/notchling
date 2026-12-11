use notchling_engine::github::manifest::{valid_code, valid_state, DONE_PATH, START_PATH};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub const LIFE: Duration = Duration::from_secs(15 * 60);
const REQUEST_MAX: usize = 8 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(5);
const CONN_LIFE: Duration = Duration::from_secs(10);
const IDLE: Duration = Duration::from_millis(50);

pub struct Receiver {
    listener: TcpListener,
    state: Zeroizing<String>,
    page: String,
    done_page: String,
    deadline: Instant,
    conn_life: Duration,
    wrong: AtomicU32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Code(Zeroizing<String>),
    Expired,
}

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Page,
    Done(Zeroizing<String>),
    NotFound,
}

fn query_value<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then_some(v)
    })
}

pub fn code_from_address(address: &str, state: &str) -> Result<Zeroizing<String>, &'static str> {
    let query = address
        .trim()
        .split_once('?')
        .map(|(_, q)| q.split('#').next().unwrap_or_default())
        .ok_or("no_code")?;
    let given = query_value(query, "state").ok_or("wrong_state")?;
    if !valid_state(state) || given != state {
        return Err("wrong_state");
    }
    let code = query_value(query, "code")
        .filter(|c| valid_code(c))
        .ok_or("no_code")?;
    Ok(Zeroizing::new(code.to_string()))
}

impl Receiver {
    pub fn open(
        state: &str,
        page: String,
        done_page: String,
        now: Instant,
    ) -> std::io::Result<Receiver> {
        if !valid_state(state) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "state",
            ));
        }
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        listener.set_nonblocking(true)?;
        Ok(Receiver {
            listener,
            state: Zeroizing::new(state.to_string()),
            page,
            done_page,
            deadline: now + LIFE,
            conn_life: CONN_LIFE,
            wrong: AtomicU32::new(0),
        })
    }

    pub fn with_conn_life(mut self, life: Duration) -> Receiver {
        self.conn_life = life;
        self
    }

    pub fn set_page(&mut self, page: String) {
        self.page = page;
    }

    pub fn address(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    pub fn start_url(&self) -> std::io::Result<String> {
        Ok(format!(
            "http://127.0.0.1:{}{START_PATH}?state={}",
            self.address()?.port(),
            self.state.as_str()
        ))
    }

    pub fn redirect_url(&self) -> std::io::Result<String> {
        Ok(format!(
            "http://127.0.0.1:{}{DONE_PATH}",
            self.address()?.port()
        ))
    }

    pub fn wrong(&self) -> u32 {
        self.wrong.load(Ordering::Relaxed)
    }

    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    fn judge(&self, request_line: &str) -> Answer {
        let mut parts = request_line.split(' ');
        let (Some("GET"), Some(target)) = (parts.next(), parts.next()) else {
            return Answer::NotFound;
        };
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let state_ok = query_value(query, "state") == Some(self.state.as_str());
        match path {
            START_PATH if state_ok => Answer::Page,
            DONE_PATH if state_ok => match query_value(query, "code").filter(|c| valid_code(c)) {
                Some(code) => Answer::Done(Zeroizing::new(code.to_string())),
                None => Answer::NotFound,
            },
            _ => Answer::NotFound,
        }
    }

    fn serve(&self, mut stream: TcpStream) -> Option<Zeroizing<String>> {
        let _ = stream.set_nonblocking(false);
        let until = Instant::now() + self.conn_life;
        let _ = stream.set_write_timeout(Some(READ_TIMEOUT.min(self.conn_life)));
        let mut buf = Zeroizing::new(Vec::with_capacity(1024));
        let mut chunk = [0u8; 1024];
        while buf.len() < REQUEST_MAX && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let _ = stream.set_read_timeout(Some(READ_TIMEOUT.min(left)));
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
        let text = String::from_utf8_lossy(&buf);
        let line = text.lines().next().unwrap_or_default();
        let answer = self.judge(line);
        let (status, body, code) = match answer {
            Answer::Page => ("200 OK", self.page.as_str(), None),
            Answer::Done(code) => ("200 OK", self.done_page.as_str(), Some(code)),
            Answer::NotFound => {
                self.wrong.fetch_add(1, Ordering::Relaxed);
                ("404 Not Found", "", None)
            }
        };
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(body.as_bytes());
        let _ = stream.flush();
        code
    }

    pub fn run(self, now: &dyn Fn() -> Instant, stop: &dyn Fn() -> bool) -> Outcome {
        loop {
            if now() >= self.deadline || stop() {
                return Outcome::Expired;
            }
            match self.listener.accept() {
                Ok((stream, peer)) => {
                    if !peer.ip().is_loopback() {
                        self.wrong.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    if let Some(code) = self.serve(stream) {
                        return Outcome::Code(code);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(IDLE),
                Err(_) => std::thread::sleep(IDLE),
            }
        }
    }
}

#[cfg(test)]
#[path = "github_app_receiver_tests.rs"]
mod tests;
