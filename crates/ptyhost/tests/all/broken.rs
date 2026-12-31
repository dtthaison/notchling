#![cfg(target_os = "macos")]

use crate::common::*;
use notchling_platform::draining::{accepted, drain, listener, take_away, At};
use notchling_platform::waiting::Breaks;
use notchling_ptyhost::client::HostClient;
use notchling_ptyhost::server::{same_user, HostServer};
use serde_json::Map;
use std::sync::mpsc::channel;
use std::time::Duration;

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
