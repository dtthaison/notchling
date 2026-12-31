use crate::framing::{write_line, FrameError, LineReader, MAX_LONG_LINE};
use crate::peer::{same_user, PeerInfo};
use crate::spawn::spawn_allowed;
use crate::transport::{self, Stream};
use crate::wire::{
    ops, ApiError, ClientKind, DaemonStatus, Event, Hello, HelloReply, Incoming, Tier, API_VERSION,
};
use serde::de::DeserializeOwned;
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

pub const CALL_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub enum ClientError {
    NotRunning(io::Error),
    Api(ApiError),
    Timeout,
    Closed,
    Protocol(String),
    Unsupported,
    UntrustedServer(String),
    Io(io::Error),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClientError::NotRunning(e) => write!(f, "the daemon isn't running ({e})"),
            ClientError::Api(e) => write!(f, "{e}"),
            ClientError::Timeout => write!(f, "the daemon didn't answer in time"),
            ClientError::Closed => write!(f, "the daemon closed the connection"),
            ClientError::Protocol(e) => write!(f, "the daemon sent something unexpected: {e}"),
            ClientError::Unsupported => {
                write!(f, "the local API is not supported on this system yet")
            }
            ClientError::UntrustedServer(why) => {
                write!(
                    f,
                    "the socket isn't served by a trusted notchling daemon: {why}"
                )
            }
            ClientError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ClientError {}

fn peer_reset(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe
    )
}

impl From<FrameError> for ClientError {
    fn from(e: FrameError) -> Self {
        match e {
            FrameError::TooLong => ClientError::Protocol("a line over the size cap".into()),
            FrameError::PartialAtEof => ClientError::Closed,
            FrameError::Io(e) if peer_reset(&e) => ClientError::Closed,
            FrameError::Io(e) => ClientError::Io(e),
        }
    }
}

pub fn connect_raw(socket: &Path) -> Result<Stream, ClientError> {
    transport::connect(socket).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => ClientError::NotRunning(e),
        io::ErrorKind::Unsupported => ClientError::Unsupported,
        _ => ClientError::Io(e),
    })
}

pub fn server_trusted(server: &PeerInfo, my_uid: u32) -> Result<(), String> {
    if !same_user(server.uid, my_uid) {
        return Err(format!("it runs as user {}", server.uid));
    }
    if cfg!(target_os = "macos") {
        let Some(exe) = &server.exe else {
            return Err("its executable can't be named".into());
        };
        if !spawn_allowed(exe) {
            return Err(format!("{} is not a notchling daemon", exe.display()));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectOptions {
    pub timeout: Duration,
    pub check_server: bool,
}

impl Default for ConnectOptions {
    fn default() -> Self {
        ConnectOptions {
            timeout: CALL_TIMEOUT,
            check_server: true,
        }
    }
}

pub struct Client {
    stream: Stream,
    reader: LineReader<Stream>,
    next_id: u64,
    events: VecDeque<Event>,
    hello: HelloReply,
    timeout: Duration,
}

impl Client {
    pub fn connect(socket: &Path, kind: ClientKind, version: &str) -> Result<Client, ClientError> {
        Client::connect_with_timeout(socket, kind, version, CALL_TIMEOUT)
    }

    pub fn connect_with_timeout(
        socket: &Path,
        kind: ClientKind,
        version: &str,
        timeout: Duration,
    ) -> Result<Client, ClientError> {
        let options = ConnectOptions {
            timeout,
            ..ConnectOptions::default()
        };
        Client::connect_with(socket, kind, version, &options)
    }

    pub fn connect_with(
        socket: &Path,
        kind: ClientKind,
        version: &str,
        options: &ConnectOptions,
    ) -> Result<Client, ClientError> {
        let timeout = options.timeout;
        let stream = connect_raw(socket)?;
        let lost = |e: io::Error| match crate::still_there::peer_there(&stream) {
            true => ClientError::Io(e),
            false => ClientError::Closed,
        };
        if options.check_server {
            let server = transport::peer(&stream).map_err(|e| match lost(e) {
                ClientError::Io(e) => {
                    ClientError::UntrustedServer(format!("its process can't be identified ({e})"))
                }
                closed => closed,
            })?;
            server_trusted(&server, crate::peer::current_uid())
                .map_err(ClientError::UntrustedServer)?;
        }
        stream
            .set_read_timeout(Some(Duration::from_millis(100)))
            .map_err(lost)?;
        stream.set_write_timeout(Some(timeout)).map_err(lost)?;
        let reader =
            LineReader::with_max(stream.try_clone().map_err(ClientError::Io)?, MAX_LONG_LINE);
        let mut client = Client {
            stream,
            reader,
            next_id: 1,
            events: VecDeque::new(),
            hello: HelloReply {
                api: API_VERSION,
                daemon: String::new(),
                tier: Tier::Agent,
            },
            timeout,
        };
        let args = serde_json::to_value(Hello {
            client: kind,
            version: version.to_string(),
            api: API_VERSION,
            max_line: Some(MAX_LONG_LINE),
        })
        .map_err(|e| ClientError::Protocol(e.to_string()))?;
        client.hello = match client.call_as(ops::HELLO, args) {
            Err(ClientError::Io(_)) if !crate::still_there::peer_there(&client.stream) => {
                return Err(ClientError::Closed)
            }
            answered => answered?,
        };
        Ok(client)
    }

    pub fn hello(&self) -> &HelloReply {
        &self.hello
    }

    pub fn server_pid(&self) -> Option<u32> {
        let peer = transport::peer(&self.stream).ok()?;
        Some(peer.pid).filter(|pid| *pid != 0)
    }

    pub fn tier(&self) -> Tier {
        self.hello.tier
    }

    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
    }

    pub fn call(&mut self, op: &str, args: Value) -> Result<Value, ClientError> {
        self.call_with_extras(op, args).map(|(result, _)| result)
    }

    pub fn call_with_extras(
        &mut self,
        op: &str,
        args: Value,
    ) -> Result<(Value, Map<String, Value>), ClientError> {
        let id = self.next_id;
        self.next_id += 1;
        let request = json!({ "id": id, "op": op, "args": args });
        write_line(&mut self.stream, &request).map_err(|e| self.ended(e))?;
        let deadline = Instant::now() + self.timeout;
        loop {
            match self.read_until(deadline)? {
                (Incoming::Reply { id: got, result }, extras) if got == id => {
                    return result.map(|ok| (ok, extras)).map_err(ClientError::Api)
                }
                (Incoming::Reply { .. }, _) => {}
                (Incoming::Event(event), _) => self.events.push_back(event),
            }
        }
    }

    pub fn call_as<T: DeserializeOwned>(
        &mut self,
        op: &str,
        args: Value,
    ) -> Result<T, ClientError> {
        let value = self.call(op, args)?;
        serde_json::from_value(value).map_err(|e| ClientError::Protocol(e.to_string()))
    }

    pub fn status(&mut self) -> Result<DaemonStatus, ClientError> {
        self.call_as(ops::DAEMON_STATUS, json!({}))
    }

    pub fn sessions<T: DeserializeOwned>(&mut self) -> Result<Vec<T>, ClientError> {
        self.call_as(ops::SESSIONS_LIST, json!({}))
    }

    pub fn subscribe(&mut self, topics: &[&str]) -> Result<(), ClientError> {
        self.call(ops::EVENTS_SUBSCRIBE, json!({ "topics": topics }))
            .map(|_| ())
    }

    pub fn next_event(&mut self, wait: Duration) -> Result<Option<Event>, ClientError> {
        if let Some(event) = self.events.pop_front() {
            return Ok(Some(event));
        }
        let deadline = Instant::now() + wait;
        loop {
            match self.read_until(deadline) {
                Ok((Incoming::Event(event), _)) => return Ok(Some(event)),
                Ok((Incoming::Reply { .. }, _)) => {}
                Err(ClientError::Timeout) => return Ok(None),
                Err(e) => return Err(e),
            }
        }
    }

    pub fn into_events(mut self) -> Receiver<Result<Event, ClientError>> {
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("notchling-api-events".into())
            .spawn(move || loop {
                match self.next_event(Duration::from_secs(3600)) {
                    Ok(Some(event)) => {
                        if tx.send(Ok(event)).is_err() {
                            return;
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                }
            });
        if let Err(e) = spawned {
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(Err(ClientError::Io(e)));
            return rx;
        }
        rx
    }

    fn ended(&self, error: io::Error) -> ClientError {
        match crate::still_there::peer_there(&self.stream) {
            true => ClientError::Io(error),
            false => ClientError::Closed,
        }
    }

    fn read_until(
        &mut self,
        deadline: Instant,
    ) -> Result<(Incoming, Map<String, Value>), ClientError> {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(ClientError::Timeout);
            }
            let step = remaining.min(Duration::from_millis(100));
            if let Err(e) = self.stream.set_read_timeout(Some(step)) {
                if crate::still_there::peer_there(&self.stream) {
                    return Err(ClientError::Io(e));
                }
            }
            match self.reader.next_line() {
                Ok(Some(line)) => {
                    return Incoming::parse_with_extras(&line).map_err(ClientError::Protocol)
                }
                Ok(None) => return Err(ClientError::Closed),
                Err(e) if e.is_timeout() => continue,
                Err(e) => return Err(e.into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn server(uid: u32, exe: Option<PathBuf>) -> PeerInfo {
        PeerInfo {
            uid,
            pid: 1,
            exe,
            generation: Some(1),
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_server_that_closes_at_once_reads_as_closed_whatever_step_notices_it() {
        let dir = crate::testutil::TempDir::new("closes");
        let socket = dir.path().join("s.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                drop(stream);
            }
        });
        for check_server in [false, true] {
            for turn in 0..150 {
                let options = ConnectOptions {
                    check_server,
                    ..ConnectOptions::default()
                };
                let made = Client::connect_with(&socket, ClientKind::Cli, "0.1.0", &options);
                let error = made.err().expect("nobody answers");
                if matches!(&error, ClientError::NotRunning(e) if e.kind() == io::ErrorKind::ConnectionRefused)
                {
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                }
                let stranger = check_server
                    && matches!(&error, ClientError::UntrustedServer(why) if why.contains("is not a notchling daemon") || why.contains("can't be named"));
                assert!(
                    stranger || matches!(error, ClientError::Closed),
                    "{check_server} {turn}: {error:?}"
                );
            }
        }
    }

    #[test]
    fn a_reset_reads_as_closed_and_any_other_error_stays_itself() {
        let read = |kind: io::ErrorKind| ClientError::from(FrameError::Io(kind.into()));
        for kind in [io::ErrorKind::ConnectionReset, io::ErrorKind::BrokenPipe] {
            assert!(matches!(read(kind), ClientError::Closed), "{kind:?}");
        }
        let other = read(io::ErrorKind::PermissionDenied);
        assert!(matches!(other, ClientError::Io(_)), "{other:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_server_that_closes_right_after_hello_reads_as_closed_at_every_call() {
        use std::io::{Read, Write};
        let dir = crate::testutil::TempDir::new("hello-closes");
        let socket = dir.path().join("s.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut some = [0u8; 512];
                let _ = stream.read(&mut some);
                let hello = json!({"api": 1, "daemon": "9.9.9", "tier": "agent"});
                let line = format!("{}\n", crate::wire::ok_reply(1, hello));
                let _ = stream.write_all(line.as_bytes());
            }
        });
        let options = ConnectOptions {
            check_server: false,
            ..ConnectOptions::default()
        };
        for turn in 0..300 {
            let mut client =
                Client::connect_with(&socket, ClientKind::Cli, "0.1.0", &options).unwrap();
            let error = client.status().unwrap_err();
            assert!(matches!(error, ClientError::Closed), "{turn}: {error:?}");
            let error = client.next_event(Duration::from_secs(1)).unwrap_err();
            assert!(matches!(error, ClientError::Closed), "{turn}: {error:?}");
        }
    }

    #[test]
    fn a_server_of_another_user_is_never_trusted() {
        let err = server_trusted(&server(0, None), 501).unwrap_err();
        assert!(err.contains("user 0"), "{err}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_server_must_be_a_notchling_in_a_bundle_or_target_folder() {
        let dir = crate::testutil::TempDir::new("trust");
        let make = |rel: &str| {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"bin").unwrap();
            path
        };
        let me = crate::peer::current_uid();
        let bundled = make("Notchling.app/Contents/MacOS/notchling");
        let built = make("repo/target/debug/notchling");
        let stranger = make("bin/notchling");
        let renamed = make("repo/target/debug/other");
        assert!(server_trusted(&server(me, Some(bundled)), me).is_ok());
        assert!(server_trusted(&server(me, Some(built)), me).is_ok());
        assert!(server_trusted(&server(me, Some(stranger)), me).is_err());
        assert!(server_trusted(&server(me, Some(renamed)), me).is_err());
        assert!(server_trusted(&server(me, None), me).is_err());
    }
}
