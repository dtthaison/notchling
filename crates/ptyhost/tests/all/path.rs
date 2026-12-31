#![cfg(unix)]

use crate::common::*;
use notchling_ptyhost::server::{same_user, HostServer};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;

fn server_at(scratch: &Scratch, path: &Path) -> Arc<HostServer> {
    let (host, _) = make_host(scratch, FakeSpawner::new(), never_alive, nothing_found);
    HostServer::new(host, path, same_user())
}

fn inode(path: &Path) -> Option<u64> {
    path.symlink_metadata().ok().map(|file| file.ino())
}

fn set_mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("the mode");
}

#[test]
fn a_socket_that_fails_in_another_way_than_refusing_keeps_its_file() {
    let scratch = Scratch::new();
    let path = scratch.path("h.sock");
    let _newer = UnixListener::bind(&path).expect("a newer host");
    let file = inode(&path);
    set_mode(&path, 0);
    let server = server_at(&scratch, &path);
    let started = server.start();
    server.stop();
    assert_eq!(inode(&path), file, "the file is the newer host's");
    assert!(started.is_err(), "nobody knows whether a host answers");
    set_mode(&path, 0o600);
    UnixStream::connect(&path).expect("the newer host still serves the path");
}

#[test]
fn a_socket_whose_host_is_gone_is_replaced() {
    let scratch = Scratch::new();
    let path = scratch.path("h.sock");
    drop(UnixListener::bind(&path).expect("an old host"));
    assert!(path.exists());
    let server = server_at(&scratch, &path);
    server.start().expect("starts over the old socket");
    UnixStream::connect(&path).expect("connects");
    server.stop();
    assert!(!path.exists(), "its own file goes with it");
}

#[test]
fn a_link_to_nothing_is_replaced() {
    let scratch = Scratch::new();
    let path = scratch.path("h.sock");
    std::os::unix::fs::symlink(scratch.path("gone"), &path).expect("a link");
    let server = server_at(&scratch, &path);
    server.start().expect("starts over the link");
    let kind = std::fs::symlink_metadata(&path).expect("there").file_type();
    assert!(!kind.is_symlink(), "no longer a link");
    UnixStream::connect(&path).expect("connects");
    server.stop();
}

#[test]
fn a_host_that_stops_leaves_the_file_a_newer_host_bound() {
    let scratch = Scratch::new();
    let path = scratch.path("h.sock");
    let server = server_at(&scratch, &path);
    server.start().expect("the server starts");
    std::fs::remove_file(&path).expect("removed");
    let _newer = UnixListener::bind(&path).expect("a newer host");
    let file = inode(&path);
    server.stop();
    assert_eq!(inode(&path), file, "the file is the newer host's");
    UnixStream::connect(&path).expect("the newer host still serves the path");
}
