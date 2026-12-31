use super::tests::{
    limits, ping, read_text, tls_phone, wait_for, ws_ask, ws_hello, Rig, IPHONE_TOKEN, PIXEL_TOKEN,
};
use super::*;
use crate::backend::{Audit, AuditEntry};
use crate::net::frame::masked;
use notchling_platform::draining::{accepted, drain, is_taken, listener, take_away, At};
use notchling_platform::waiting::Break;
use std::io::Write;

#[derive(Default)]
struct Heard(Mutex<Vec<(u64, Option<i32>)>>);

impl Audit for Heard {
    fn append(&self, _: AuditEntry) {}

    fn link_broke(&self, broke: Break) {
        self.0.lock().unwrap().push((broke.count, broke.os_error));
    }
}

#[test]
fn phones_are_served_by_a_listener_the_kernel_marked_while_a_child_started() {
    let rig = Rig::new();
    for port in [rig.tunnel.port(), rig.lan.port()] {
        let number = listener(At::Port(port)).unwrap();
        assert!(drain(number), "the fault did not come");
    }
    for round in 0..3 {
        let mut far = rig.tunnel_client(&format!("203.0.113.{}", 40 + round));
        assert_eq!(rig.hello(&mut far, IPHONE_TOKEN)["ok"], true);
        for id in 2..8 {
            assert_eq!(ping(&mut far, id)["ok"], true);
        }
        let mut near = tls_phone(&rig, &rig.fingerprint).unwrap();
        assert_eq!(ws_hello(&mut near, PIXEL_TOKEN)["ok"], true);
        for id in 2..8 {
            let asked = format!(r#"{{"id":{id},"op":"ping"}}"#);
            assert_eq!(ws_ask(&mut near, asked)["ok"], true);
        }
    }
}

#[test]
fn a_phone_link_the_system_took_away_is_recorded_and_the_others_go_on() {
    let heard = Arc::new(Heard::default());
    let quick = Limits {
        ping_every: Duration::from_millis(100),
        ..limits()
    };
    let rig = Rig::audited(quick, Arc::default(), Some(heard.clone()));
    let mut phone = rig.tunnel_client("203.0.113.50");
    assert_eq!(greeted(&mut phone, IPHONE_TOKEN)["ok"], true);
    let mut left = rig.tunnel_client("203.0.113.51");
    assert_eq!(greeted(&mut left, PIXEL_TOKEN)["ok"], true);
    drop(left);
    assert!(wait_for(|| rig.tunnel.sockets() == 1));
    assert!(heard.0.lock().unwrap().is_empty(), "a phone may leave");

    for number in accepted(At::Port(rig.tunnel.port())) {
        take_away(number).unwrap();
    }
    assert!(wait_for(|| !heard.0.lock().unwrap().is_empty()));
    assert_eq!(*heard.0.lock().unwrap(), [(1, Some(libc::EBADF))]);
    let mut next = rig.tunnel_client("203.0.113.52");
    assert_eq!(greeted(&mut next, IPHONE_TOKEN)["ok"], true);
}

fn greeted(phone: &mut TcpStream, token: &str) -> serde_json::Value {
    let hello = format!(r#"{{"id":1,"op":"hello","token":"{token}"}}"#);
    let sent = masked(frame::TEXT, hello.as_bytes(), true);
    phone.write_all(&sent).unwrap();
    serde_json::from_str(&read_text(phone)).unwrap()
}

#[test]
fn a_link_that_lost_its_number_leaves_it_to_the_new_owner() {
    let far = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let phone = TcpStream::connect(far.local_addr().unwrap()).unwrap();
    let (stream, _) = far.accept().unwrap();
    let number = std::os::fd::AsRawFd::as_raw_fd(&stream);
    let breaks = notchling_platform::waiting::Breaks::new(|_| {});
    let line = Line::new(Ours::new(stream), Duration::from_secs(1), breaks).unwrap();
    take_away(number).unwrap();
    drop(line);
    assert!(is_taken(number), "it closed a file of someone else");
    drop(phone);
}

#[test]
fn listeners_the_system_took_away_are_back_at_their_ports() {
    let heard = Arc::new(Heard::default());
    let rig = Rig::audited(limits(), Arc::default(), Some(heard.clone()));
    let mut before = rig.tunnel_client("203.0.113.60");
    assert_eq!(rig.hello(&mut before, IPHONE_TOKEN)["ok"], true);
    for port in [rig.tunnel.port(), rig.lan.port()] {
        let number = listener(At::Port(port)).unwrap();
        take_away(number).unwrap();
        let back = || listener(At::Port(port)).is_some();
        assert!(wait_for(back), "nobody listens at {port}");
        assert!(is_taken(number), "the new owner keeps the number");
    }
    assert_eq!(*heard.0.lock().unwrap(), [(1, Some(libc::ENOTSOCK))]);
    assert_eq!(ping(&mut before, 2)["ok"], true, "its phones stay");
    let mut far = rig.tunnel_client("203.0.113.61");
    assert_eq!(rig.hello(&mut far, IPHONE_TOKEN)["ok"], true);
    let mut near = tls_phone(&rig, &rig.fingerprint).unwrap();
    assert_eq!(ws_hello(&mut near, PIXEL_TOKEN)["ok"], true);
}
