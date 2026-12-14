#![cfg(unix)]

use super::still_there::{caller_still_there, watch};
use std::io::Write;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;

#[test]
fn a_thread_serving_no_caller_counts_as_there() {
    assert!(caller_still_there());
}

#[test]
fn a_caller_that_hung_up_is_gone_and_the_watch_ends_with_its_scope() {
    let (served, caller) = UnixStream::pair().unwrap();
    {
        let _watched = watch(&served);
        assert!(caller_still_there());
        drop(caller);
        assert!(!caller_still_there());
    }
    assert!(caller_still_there());
}

#[test]
fn a_caller_that_sent_more_is_still_there() {
    let (served, mut caller) = UnixStream::pair().unwrap();
    caller.write_all(b"{}\n").unwrap();
    let _watched = watch(&served);
    assert!(caller_still_there());
}

#[test]
fn unread_bytes_do_not_hide_a_hang_up() {
    let (served, mut caller) = UnixStream::pair().unwrap();
    caller.write_all(b"{\"op\":\"next\"}\n").unwrap();
    drop(caller);
    let _watched = watch(&served);
    assert!(!caller_still_there());
}

#[test]
fn a_caller_that_only_stopped_sending_is_still_there() {
    let (served, mut caller) = UnixStream::pair().unwrap();
    caller.write_all(b"{}\n").unwrap();
    caller.shutdown(Shutdown::Write).unwrap();
    let _watched = watch(&served);
    assert!(caller_still_there());
    drop(caller);
    assert!(!caller_still_there());
}
