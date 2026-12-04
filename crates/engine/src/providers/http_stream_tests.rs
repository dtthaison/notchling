use super::*;
use std::io::Read;
use std::net::TcpListener;

fn request(url: String) -> StreamRequest {
    StreamRequest {
        method: "POST",
        url,
        headers: vec![("Authorization".into(), "Bearer secret-token".into())],
        body: Some(b"{}".to_vec()),
        connect_timeout: Duration::from_secs(5),
        idle_timeout: Duration::from_secs(5),
        allow_plain: true,
        trust: Trust::System,
    }
}

fn serve(pieces: Vec<Vec<u8>>, pause: Duration) -> (String, std::thread::JoinHandle<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/v1/chat",
        listener.local_addr().unwrap().port()
    );
    let handle = std::thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut seen = Vec::new();
        let mut buf = [0u8; 4096];
        while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = sock.read(&mut buf).unwrap();
            seen.extend_from_slice(&buf[..n]);
        }
        for piece in pieces {
            if sock.write_all(&piece).is_err() {
                break;
            }
            let _ = sock.flush();
            std::thread::sleep(pause);
        }
        seen
    });
    (url, handle)
}

fn chunked(parts: &[&str]) -> Vec<Vec<u8>> {
    let mut out = vec![
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n"
            .to_vec(),
    ];
    for p in parts {
        out.push(format!("{:x}\r\n{p}\r\n", p.len()).into_bytes());
    }
    out.push(b"0\r\n\r\n".to_vec());
    out
}

#[test]
fn the_decoder_gives_the_same_bytes_cut_anywhere() {
    let wire = b"4\r\nWiki\r\n5;ext=1\r\npedia\r\n0\r\n\r\n".to_vec();
    for cut in 1..wire.len() {
        let mut d = ChunkDecoder::default();
        let mut out = Vec::new();
        d.feed(&wire[..cut], &mut out).unwrap();
        d.feed(&wire[cut..], &mut out).unwrap();
        assert_eq!(out, b"Wikipedia", "cut at {cut}");
        assert!(d.finished());
    }
    let mut d = ChunkDecoder::default();
    assert!(d.feed(b"zz\r\n", &mut Vec::new()).is_err());
}

#[test]
fn urls_split_into_host_port_and_path() {
    let u = Url::parse("http://127.0.0.1:8000/v1").unwrap();
    assert_eq!(
        (u.https, u.host.as_str(), u.port, u.path.as_str()),
        (false, "127.0.0.1", 8000, "/v1")
    );
    let u = Url::parse("https://Openrouter.AI/api/v1").unwrap();
    assert_eq!(
        (u.https, u.host.as_str(), u.port),
        (true, "openrouter.ai", 443)
    );
    let u = Url::parse("http://[::1]:9/x").unwrap();
    assert_eq!((u.host.as_str(), u.port), ("::1", 9));
    assert!(Url::parse("ftp://x").is_err());
    assert!(Url::parse("http://a@b/").is_err());
    assert!(Url::parse("http://h:0/").is_err());
}

#[test]
fn a_chunked_body_arrives_as_it_is_sent() {
    let (url, server) = serve(
        chunked(&["data: one\n\n", "data: two\n\n"]),
        Duration::from_millis(30),
    );
    let mut req = request(url.to_string());
    req.trust = Trust::LoopbackSelfSigned;
    let mut response = TlsStream
        .open(&req, Arc::new(AtomicBool::new(false)))
        .unwrap();
    assert_eq!(response.status, 200);
    let mut text = String::new();
    response.body.read_to_string(&mut text).unwrap();
    assert_eq!(text, "data: one\n\ndata: two\n\n");
    let seen = String::from_utf8(server.join().unwrap()).unwrap();
    assert!(seen.starts_with("POST /v1/chat HTTP/1.1\r\n"), "{seen}");
    assert!(seen.contains("Authorization: Bearer secret-token"));
}

#[test]
fn a_length_body_and_a_plain_close_body_are_read_whole() {
    let (url, server) = serve(
        vec![
            b"HTTP/1.1 429 Too Many\r\nRetry-After: 2\r\nContent-Length: 5\r\n\r\nhel".to_vec(),
            b"lo".to_vec(),
        ],
        Duration::from_millis(20),
    );
    let mut req = request(url);
    req.trust = Trust::LoopbackSelfSigned;
    let mut response = TlsStream
        .open(&req, Arc::new(AtomicBool::new(false)))
        .unwrap();
    assert_eq!(response.status, 429);
    assert_eq!(response.header("retry-after"), Some("2"));
    let mut text = String::new();
    response.body.read_to_string(&mut text).unwrap();
    assert_eq!(text, "hello");
    server.join().unwrap();
}

#[test]
fn a_cut_stream_is_an_error_and_cancel_stops_a_slow_one() {
    let mut cut = chunked(&["data: one\n\n"]);
    cut.pop();
    let (url, server) = serve(cut, Duration::from_millis(20));
    let mut req = request(url);
    req.trust = Trust::LoopbackSelfSigned;
    let mut response = TlsStream
        .open(&req, Arc::new(AtomicBool::new(false)))
        .unwrap();
    let mut text = Vec::new();
    let err = response.body.read_to_end(&mut text).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::UnexpectedEof);
    server.join().unwrap();

    let (url, server) = serve(
        vec![
            b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nab".to_vec(),
            Vec::new(),
        ],
        Duration::from_millis(1500),
    );
    let mut req = request(url);
    req.trust = Trust::LoopbackSelfSigned;
    let cancel = Arc::new(AtomicBool::new(false));
    let mut response = TlsStream.open(&req, cancel.clone()).unwrap();
    let mut two = [0u8; 2];
    response.body.read_exact(&mut two).unwrap();
    cancel.store(true, Ordering::SeqCst);
    let err = response.body.read(&mut two).unwrap_err();
    assert!(is_cancelled(&err));
    drop(response);
    server.join().unwrap();
}

#[test]
fn plain_http_needs_the_request_to_allow_it() {
    let mut req = request("http://127.0.0.1:1/".into());
    req.allow_plain = false;
    let err = TlsStream
        .open(&req, Arc::new(AtomicBool::new(false)))
        .err()
        .unwrap();
    assert!(err.contains("plain http"), "{err}");
}

#[test]
fn the_scripted_stream_replays_pieces_and_records_requests() {
    let fake = ScriptedStream::new();
    fake.push(Ok(ScriptedAnswer::split(200, "data: hi\n\n", 3)));
    let mut response = fake
        .open(
            &request("http://x/".into()),
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
    let mut text = String::new();
    response.body.read_to_string(&mut text).unwrap();
    assert_eq!(text, "data: hi\n\n");
    assert_eq!(fake.requests().len(), 1);
    assert!(!format!("{:?}", fake.requests()[0]).contains("secret"));
}

#[test]
fn a_server_that_waits_longer_than_a_tick_before_its_first_byte_still_answers() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/v1/chat",
        listener.local_addr().unwrap().port()
    );
    let handle = std::thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut seen = Vec::new();
        let mut buf = [0u8; 4096];
        while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = sock.read(&mut buf).unwrap();
            seen.extend_from_slice(&buf[..n]);
        }
        std::thread::sleep(Duration::from_millis(700));
        for piece in chunked(&["hello"]) {
            let _ = sock.write_all(&piece);
        }
    });
    let cancel = Arc::new(AtomicBool::new(false));
    let response = TlsStream.open(&request(url), cancel).unwrap();
    assert_eq!(response.status, 200);
    handle.join().unwrap();
}
