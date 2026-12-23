use super::{ask, stopped};
use crate::contract::Failure;
use notchling_engine::vault::exec;
use notchling_local_api::{ops, transport};
use serde_json::Value;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

const NO_LIMIT: Duration = Duration::from_secs(365 * 24 * 60 * 60);
const TICK: Duration = Duration::from_millis(5);
const SOCKET_PATH_MAX: usize = 100;

enum News {
    Answered(Box<Result<Value, Failure>>),
    Unread,
}

struct Folder(PathBuf);

impl Folder {
    fn new() -> io::Result<Folder> {
        let id = notchling_engine::vault::random_id("")
            .ok_or_else(|| io::Error::other("no random numbers"))?;
        let name = format!("nl-live-{}", &id[..16]);
        let temp = std::env::temp_dir().join(&name);
        let fits = temp.is_absolute() && temp.join("s").as_os_str().len() < SOCKET_PATH_MAX;
        let path = if fits {
            temp
        } else {
            Path::new("/tmp").join(name)
        };
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Folder(path))
    }

    fn socket(&self) -> PathBuf {
        self.0.join("s")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.socket());
        let _ = std::fs::remove_dir(&self.0);
    }
}

fn no_socket(e: io::Error, json: bool) -> i32 {
    stopped(
        Failure::usage(format!("Couldn't open a socket for the command: {e}")),
        json,
    )
}

pub fn open(socket: Option<PathBuf>, mut args: Value, json: bool) -> i32 {
    let folder = match Folder::new() {
        Ok(folder) => folder,
        Err(e) => return no_socket(e, json),
    };
    let listener =
        match transport::bind(&folder.socket()).and_then(|l| l.set_nonblocking(true).map(|()| l)) {
            Ok(listener) => listener,
            Err(e) => return no_socket(e, json),
        };
    args["io"] = Value::String(folder.socket().to_string_lossy().into_owned());
    let (news, heard) = mpsc::channel();
    let answered = news.clone();
    std::thread::spawn(move || {
        let reply = ask(socket.as_deref(), ops::VAULT_OPEN, args, NO_LIMIT);
        let _ = answered.send(News::Answered(Box::new(reply)));
    });
    let mut streams = Vec::new();
    let mut reply = None;
    while streams.len() < 2 {
        match listener.accept() {
            Ok((stream, _)) => streams.push(stream),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && reply.is_none() => {
                match heard.recv_timeout(TICK) {
                    Ok(News::Answered(answer)) => reply = Some(*answer),
                    Ok(News::Unread) | Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    drop(listener);
    drop(folder);
    let mut streams = streams.into_iter();
    let (Some(io), Some(err)) = (streams.next(), streams.next()) else {
        return match reply.or_else(|| answer(&heard)) {
            Some(Err(failure)) => stopped(failure, json),
            _ => stopped(
                Failure::usage("The daemon didn't open the command's streams.".to_string()),
                json,
            ),
        };
    };
    let blocking = io.set_nonblocking(false).and(err.set_nonblocking(false));
    let copies = blocking.and_then(|()| Ok((io.try_clone()?, io.try_clone()?, err.try_clone()?)));
    let (mut input, output, errors) = match copies {
        Ok(copies) => copies,
        Err(e) => return no_socket(e, json),
    };
    std::thread::spawn(move || {
        let _ = copy(&mut io::stdin(), &mut input);
        let _ = input.shutdown(Shutdown::Write);
    });
    let out = show(output, io::stdout(), news.clone());
    let shown_err = show(errors, io::stderr(), news);
    let reply = match reply.or_else(|| answer(&heard)) {
        Some(reply) => reply,
        None => return exec::STOPPED_RUN,
    };
    if reply.is_err() {
        let _ = io.shutdown(Shutdown::Both);
        let _ = err.shutdown(Shutdown::Both);
    }
    while !(out.is_finished() && shown_err.is_finished()) {
        std::thread::sleep(TICK);
    }
    match reply {
        Ok(reply) => reply
            .get("exit")
            .and_then(Value::as_i64)
            .and_then(|exit| i32::try_from(exit).ok())
            .unwrap_or(exec::STOPPED_RUN),
        Err(failure) => stopped(failure, json),
    }
}

fn answer(heard: &mpsc::Receiver<News>) -> Option<Result<Value, Failure>> {
    match heard.recv_timeout(NO_LIMIT) {
        Ok(News::Answered(reply)) => Some(*reply),
        Ok(News::Unread) | Err(_) => None,
    }
}

fn show(
    mut from: transport::Stream,
    mut to: impl Write + Send + 'static,
    news: Sender<News>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        if copy(&mut from, &mut to).is_err() {
            let _ = news.send(News::Unread);
        }
    })
}

fn copy(from: &mut dyn Read, to: &mut dyn Write) -> io::Result<()> {
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Ok(()),
        };
        to.write_all(&buf[..n])?;
        to.flush()?;
    }
}
