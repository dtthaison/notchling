#![cfg(target_os = "macos")]

use crate::common::*;
use notchling_platform::draining::{accepted, drain, is_taken, listener, take_away, At};
use notchling_platform::waiting::Breaks;
use notchling_ptyhost::client::HostClient;
use notchling_ptyhost::server::{same_user, HostServer};
use serde_json::Map;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(10);

#[test]
fn a_listener_the_kernel_marked_while_a_child_started_still_serves_everyone() {
    let scratch = Scratch::new();
    let path = scratch.path("h.sock");
    let (host, _) = make_host(&scratch, FakeSpawner::new(), never_alive, nothing_found);
    let server = HostServer::new(host, &path, same_user());
    server.start().expect("the server starts");
    let number = listener(At::Path(&path)).expect("the listener");
    assert!(drain(number), "the fault did not come");
    let mut answers = Vec::new();
    for _ in 0..3 {
        let client = HostClient::connect(&path, WAIT).expect("connects");
        for _ in 0..5 {
            let answer = client.request("hello", Map::new(), WAIT);
            answers.push(answer.map(|_| ()).map_err(|e| e.to_string()));
        }
        client.close();
    }
    server.stop();
    assert_eq!(answers, vec![Ok(()); 15]);
}

#[test]
fn a_connection_the_system_took_away_is_told_and_closed_and_the_next_is_served() {
    let scratch = Scratch::new();
    let path = scratch.path("h.sock");
    let (host, _) = make_host(&scratch, FakeSpawner::new(), never_alive, nothing_found);
    let (tell, told) = channel();
    let breaks = Breaks::new(move |broke| {
        let _ = tell.send((broke.count, broke.os_error));
    });
    let server = HostServer::telling(host, &path, same_user(), breaks);
    server.start().expect("the server starts");

    let left = HostClient::connect(&path, WAIT).expect("connects");
    left.request("hello", Map::new(), WAIT).expect("hello");
    left.close();
    let client = HostClient::connect(&path, WAIT).expect("connects");
    client.request("hello", Map::new(), WAIT).expect("hello");
    assert!(told.try_recv().is_err(), "a client may leave");

    let (closed, ended) = channel();
    client.on_closed(move || {
        let _ = closed.send(());
    });
    for number in accepted(At::Path(&path)) {
        take_away(number).expect("taken");
    }
    assert_eq!(told.recv_timeout(WAIT), Ok((1, Some(libc::EBADF))));
    assert_eq!(ended.recv_timeout(WAIT), Ok(()));
    let next = HostClient::connect(&path, WAIT).expect("connects");
    next.request("hello", Map::new(), WAIT).expect("hello");
    server.stop();
}

fn served_again(path: &std::path::Path) -> bool {
    let began = Instant::now();
    while began.elapsed() < WAIT {
        let hello = HostClient::connect(path, WAIT)
            .and_then(|client| client.request("hello", Map::new(), WAIT));
        if hello.is_ok() {
            return true;
        }
        std::thread::yield_now();
    }
    false
}

#[test]
fn a_listener_the_system_took_away_is_back_at_its_path_and_its_connections_stay() {
    let scratch = Scratch::new();
    let path = scratch.path("h.sock");
    let (host, _) = make_host(&scratch, FakeSpawner::new(), never_alive, nothing_found);
    let (tell, told) = channel();
    let breaks = Breaks::new(move |broke| {
        let _ = tell.send((broke.count, broke.os_error));
    });
    let server = HostServer::telling(host, &path, same_user(), breaks);
    server.start().expect("the server starts");
    let before = HostClient::connect(&path, WAIT).expect("connects");
    before.request("hello", Map::new(), WAIT).expect("hello");
    let number = listener(At::Path(&path)).expect("the listener");
    take_away(number).expect("taken");
    assert!(served_again(&path), "nobody listens");
    assert_eq!(told.try_recv(), Ok((1, Some(libc::ENOTSOCK))));
    before.request("hello", Map::new(), WAIT).expect("hello");
    assert!(is_taken(number), "the new owner keeps the number");
    server.stop();
    assert!(!path.exists());
}

#[test]
fn a_listener_whose_number_went_to_a_quiet_descriptor_is_back_at_its_path() {
    let scratch = Scratch::new();
    let path = scratch.path("h.sock");
    let (host, _) = make_host(&scratch, FakeSpawner::new(), never_alive, nothing_found);
    let server = HostServer::new(host, &path, same_user());
    server.start().expect("the server starts");
    let number = listener(At::Path(&path)).expect("the listener");
    let (quiet, mut far) = UnixStream::pair().expect("a pair");
    let taken = unsafe { libc::dup2(quiet.as_raw_fd(), number) };
    assert_eq!(taken, number);
    drop(quiet);
    let served = served_again(&path);
    server.stop();
    far.write_all(b"new")
        .expect("the new owner's number is open");
    let mut new = unsafe { UnixStream::from_raw_fd(number) };
    new.set_read_timeout(Some(WAIT)).expect("a deadline");
    let mut some = [0u8; 3];
    new.read_exact(&mut some).expect("nobody read it");
    assert_eq!(&some, b"new");
    assert!(served, "nobody listens");
}

#[test]
fn a_host_that_cannot_listen_again_has_no_use_once_nothing_runs_and_leaves_the_path() {
    let scratch = Scratch::new();
    let path = scratch.path("h.sock");
    let spawner = FakeSpawner::new();
    let (host, _) = make_host(&scratch, spawner.clone(), never_alive, nothing_found);
    let server = HostServer::new(host.clone(), &path, same_user());
    server.start().expect("the server starts");
    assert!(!server.has_no_use());
    let number = listener(At::Path(&path)).expect("the listener");
    std::fs::remove_file(&path).expect("removed");
    let _other = std::os::unix::net::UnixListener::bind(&path).expect("another host");
    take_away(number).expect("taken");
    wait_until(|| server.has_no_use());
    host.spawn_claude(std::path::Path::new("nowhere"), None)
        .expect("spawned");
    assert!(!server.has_no_use(), "a session is running");
    spawner.handle(0).finish();
    wait_until(|| server.has_no_use());
    server.stop();
    assert!(path.exists(), "the socket is the other host's");
    assert!(is_taken(number), "the new owner keeps the number");
}
