use crate::link_tests::{ids, loopback, pins};
use crate::testutil::{broke, closed, line, opened, Rec, WAIT};
use crate::{TcpTls, Transport};
use notchling_platform::draining::{accepted, drain, is_taken, listener, take_away, At};
use std::time::Instant;

const NO_DESCRIPTOR: i32 = 9;
const NO_SOCKET: i32 = 38;

#[test]
fn nodes_link_over_a_listener_the_kernel_marked_while_a_child_started() {
    let (_s, ids) = ids(2);
    let (a, b) = (&ids[0], &ids[1]);
    let ta = TcpTls::new(a.clone(), pins(&[&b.fingerprint]), true);
    let tb = TcpTls::new(b.clone(), pins(&[&a.fingerprint]), true);
    let (rb, eb) = Rec::new();
    let listens = tb.listen(0, rb).unwrap();
    let port = listens.ports()[0];
    let number = listener(At::Port(port)).unwrap();
    assert!(drain(number), "the fault did not come");
    for _ in 0..3 {
        let (ra, ea) = Rec::new();
        let conn = ta.dial(&loopback(), port, &b.fingerprint, ra).unwrap();
        let served = opened(&eb);
        for _ in 0..5 {
            conn.send(b"ask\n".to_vec()).unwrap();
            assert_eq!(line(&eb), (a.fingerprint.clone(), b"ask".to_vec()));
            served.send(b"answer\n".to_vec()).unwrap();
            assert_eq!(line(&ea), (b.fingerprint.clone(), b"answer".to_vec()));
        }
        conn.close();
        assert_eq!(closed(&eb), a.fingerprint);
    }
}

#[test]
fn a_link_the_system_took_away_is_told_and_the_listener_goes_on() {
    let (_s, ids) = ids(2);
    let (a, b) = (&ids[0], &ids[1]);
    let ta = TcpTls::new(a.clone(), pins(&[&b.fingerprint]), true);
    let tb = TcpTls::new(b.clone(), pins(&[&a.fingerprint]), true);
    let (rb, eb) = Rec::new();
    let listens = tb.listen(0, rb).unwrap();
    let port = listens.ports()[0];
    let (ra, _ea) = Rec::new();
    let _conn = ta.dial(&loopback(), port, &b.fingerprint, ra).unwrap();
    opened(&eb);
    let numbers = accepted(At::Port(port));
    for number in &numbers {
        take_away(*number).unwrap();
    }
    assert_eq!(broke(&eb), (1, Some(NO_DESCRIPTOR)));
    assert_eq!(closed(&eb), a.fingerprint);
    assert!(!numbers.is_empty());
    for number in numbers {
        assert!(is_taken(number), "the link closed a file of someone else");
    }

    let (ra, _ea) = Rec::new();
    let conn = ta.dial(&loopback(), port, &b.fingerprint, ra).unwrap();
    opened(&eb);
    conn.send(b"again\n".to_vec()).unwrap();
    assert_eq!(line(&eb), (a.fingerprint.clone(), b"again".to_vec()));
}

#[test]
fn a_listener_the_system_took_away_is_back_at_its_port_and_the_links_it_had_go_on() {
    let (_s, ids) = ids(2);
    let (a, b) = (&ids[0], &ids[1]);
    let ta = TcpTls::new(a.clone(), pins(&[&b.fingerprint]), true);
    let tb = TcpTls::new(b.clone(), pins(&[&a.fingerprint]), true);
    let (rb, eb) = Rec::new();
    let listens = tb.listen(0, rb).unwrap();
    let port = listens.ports()[0];
    let (ra, _ea) = Rec::new();
    let before = ta.dial(&loopback(), port, &b.fingerprint, ra).unwrap();
    opened(&eb);

    let number = listener(At::Port(port)).unwrap();
    take_away(number).unwrap();
    assert_eq!(broke(&eb), (1, Some(NO_SOCKET)));
    let began = Instant::now();
    let conn = loop {
        let (ra, _ea) = Rec::new();
        match ta.dial(&loopback(), port, &b.fingerprint, ra) {
            Ok(conn) => break conn,
            Err(e) => assert!(began.elapsed() < WAIT, "nobody listens: {e}"),
        }
    };
    opened(&eb);
    for link in [&conn, &before] {
        link.send(b"again\n".to_vec()).unwrap();
        assert_eq!(line(&eb), (a.fingerprint.clone(), b"again".to_vec()));
    }
    assert!(is_taken(number), "the new owner keeps the number");
}
