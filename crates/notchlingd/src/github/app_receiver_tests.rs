use super::*;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn state() -> String {
    "0123456789abcdef".repeat(4)
}

fn open() -> Receiver {
    Receiver::open(&state(), "PAGE".into(), "DONE".into(), Instant::now()).unwrap()
}

fn get(addr: SocketAddr, target: &str) -> String {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(stream, "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
    let mut out = String::new();
    let _ = stream.read_to_string(&mut out);
    out
}

fn spawn(r: Receiver) -> (std::thread::JoinHandle<Outcome>, Arc<AtomicBool>) {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let deadline = Instant::now() + Duration::from_secs(20);
    let handle = std::thread::spawn(move || {
        r.run(&Instant::now, &|| {
            flag.load(Ordering::Relaxed) || Instant::now() > deadline
        })
    });
    (handle, stop)
}

#[test]
fn it_binds_only_the_loopback_address() {
    let r = open();
    let addr = r.address().unwrap();
    assert_eq!(addr.ip(), std::net::IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert_ne!(addr.port(), 0);
    assert!(r.redirect_url().unwrap().starts_with("http://127.0.0.1:"));
    assert!(r.start_url().unwrap().contains(&state()));
}

#[test]
fn a_wrong_state_gets_404_then_the_right_one_closes_it() {
    let r = open();
    let addr = r.address().unwrap();
    let (handle, _stop) = spawn(r);
    let wrong = get(
        addr,
        &format!("{DONE_PATH}?code=abc&state={}", "f".repeat(64)),
    );
    assert!(wrong.starts_with("HTTP/1.1 404"));
    let other = get(addr, "/");
    assert!(other.starts_with("HTTP/1.1 404"));
    let page = get(addr, &format!("{START_PATH}?state={}", state()));
    assert!(page.starts_with("HTTP/1.1 200") && page.ends_with("PAGE"));
    let done = get(addr, &format!("{DONE_PATH}?code=abc_1&state={}", state()));
    assert!(done.starts_with("HTTP/1.1 200") && done.ends_with("DONE"));
    let outcome = handle.join().unwrap();
    assert_eq!(outcome, Outcome::Code(Zeroizing::new("abc_1".into())));
    assert!(TcpStream::connect_timeout(&addr, Duration::from_secs(1)).is_err());
}

#[test]
fn a_post_or_a_bad_code_is_refused() {
    let r = open();
    assert_eq!(
        r.judge(&format!(
            "POST {DONE_PATH}?code=a&state={} HTTP/1.1",
            state()
        )),
        Answer::NotFound
    );
    assert_eq!(
        r.judge(&format!(
            "GET {DONE_PATH}?code=a/b&state={} HTTP/1.1",
            state()
        )),
        Answer::NotFound
    );
    assert_eq!(
        r.judge(&format!("GET {DONE_PATH}?code=a HTTP/1.1")),
        Answer::NotFound
    );
}

#[test]
fn it_closes_after_fifteen_minutes_on_a_fake_clock() {
    let start = Instant::now();
    let r = Receiver::open(&state(), String::new(), String::new(), start).unwrap();
    let addr = r.address().unwrap();
    assert_eq!(r.deadline(), start + LIFE);
    let late = start + LIFE;
    let outcome = r.run(&|| late, &|| false);
    assert_eq!(outcome, Outcome::Expired);
    assert!(TcpStream::connect_timeout(&addr, Duration::from_secs(1)).is_err());
}

#[test]
fn a_trickling_client_is_cut_off_at_the_connection_life() {
    let r = open().with_conn_life(Duration::from_millis(400));
    let addr = r.address().unwrap();
    let (handle, _stop) = spawn(r);
    let trickle = std::thread::spawn(move || {
        let mut stream = TcpStream::connect(addr).unwrap();
        let until = Instant::now() + Duration::from_secs(8);
        while Instant::now() < until {
            if stream.write_all(b"G").is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    std::thread::sleep(Duration::from_millis(50));
    let started = Instant::now();
    let done = get(addr, &format!("{DONE_PATH}?code=abc_1&state={}", state()));
    assert!(done.starts_with("HTTP/1.1 200"), "{done}");
    assert!(started.elapsed() < Duration::from_secs(4));
    assert_eq!(
        handle.join().unwrap(),
        Outcome::Code(Zeroizing::new("abc_1".into()))
    );
    trickle.join().unwrap();
}

#[test]
fn a_bad_state_cannot_open_a_receiver() {
    assert!(Receiver::open("short", String::new(), String::new(), Instant::now()).is_err());
}

#[test]
fn a_pasted_address_gives_the_code_only_with_the_state() {
    let s = state();
    let code = code_from_address(
        &format!("http://127.0.0.1:5000{DONE_PATH}?code=xyz&state={s}#frag"),
        &s,
    )
    .unwrap();
    assert_eq!(code.as_str(), "xyz");
    assert_eq!(
        code_from_address(&format!("http://x/?code=xyz&state={}", "1".repeat(64)), &s),
        Err("wrong_state")
    );
    assert_eq!(
        code_from_address(&format!("http://x/?state={s}"), &s),
        Err("no_code")
    );
    assert_eq!(code_from_address("nothing", &s), Err("no_code"));
}
