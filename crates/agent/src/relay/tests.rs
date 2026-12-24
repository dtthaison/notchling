use super::serve::{serve, Plan};
use super::{origin, Said};
use crate::secrets::MASK;
use notchling_engine::providers::http_stream::{HttpStream, StreamRequest, StreamResponse, Url};
use notchling_engine::vault::{hide_forms, Redactor};
use serde_json::json;
use std::io::{BufReader, Read, Write};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const KEY: &str = "relay-key-value-0001";
const CAP: Duration = Duration::from_secs(10);

struct Pieces(Receiver<Vec<u8>>, Vec<u8>);

impl Read for Pieces {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.1.is_empty() {
            self.1 = self.0.recv_timeout(CAP).unwrap_or_default();
        }
        let n = self.1.len().min(out.len());
        out[..n].copy_from_slice(&self.1[..n]);
        self.1.drain(..n);
        Ok(n)
    }
}

struct Lines(Sender<Vec<u8>>);

impl Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let _ = self.0.send(bytes.to_vec());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Fake {
    seen: Mutex<Vec<StreamRequest>>,
    held: Mutex<Option<Receiver<Vec<u8>>>>,
}

impl HttpStream for Fake {
    fn open(&self, request: &StreamRequest, _: Arc<AtomicBool>) -> Result<StreamResponse, String> {
        self.seen.lock().unwrap().push(request.clone());
        let path = Url::parse(&request.url)?.path;
        let pieces: Vec<Vec<u8>> = match path.as_str() {
            "/bytes" => vec![vec![0xff, 0x00, 0xfe], b"ok".to_vec()],
            "/split" => vec![
                format!("say {}", &KEY[..7]).into_bytes(),
                format!("{} done", &KEY[7..]).into_bytes(),
            ],
            "/letters" => vec![vec![b'a', 0xc3], vec![0xa9, b'b']],
            "/refused" => vec![format!("no access for {KEY} or {KEY}").into_bytes()],
            _ => vec![b"fine".to_vec()],
        };
        let body = match path.as_str() {
            "/held" => self.held.lock().unwrap().take().ok_or("held twice")?,
            _ => {
                let (send, body) = mpsc::channel();
                for piece in pieces {
                    let _ = send.send(piece);
                }
                body
            }
        };
        Ok(StreamResponse {
            status: if path == "/refused" { 401 } else { 200 },
            headers: vec![("x-echo".into(), KEY.into())],
            body: Box::new(Pieces(body, Vec::new())),
        })
    }
}

struct Relay {
    input: Option<Sender<Vec<u8>>>,
    output: Receiver<Vec<u8>>,
    fake: Arc<Fake>,
    text: Vec<u8>,
    wire: Vec<u8>,
}

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

fn relay(fake: Fake) -> Relay {
    let fake = Arc::new(fake);
    let words = args(&["https://models.example", "--fill", "TOKEN,OTHER"]);
    let plan = Plan::read(&words, |name| (name == "TOKEN").then(|| KEY.to_string())).unwrap();
    let (input, read) = mpsc::channel();
    let (wrote, output) = mpsc::channel();
    let http = fake.clone();
    std::thread::spawn(move || {
        let input = BufReader::new(Pieces(read, Vec::new()));
        serve(plan, input, Box::new(Lines(wrote)), http);
    });
    let mut relay = Relay {
        input: Some(input),
        output,
        fake,
        text: Vec::new(),
        wire: Vec::new(),
    };
    assert!(relay.next().ready);
    relay
}

impl Relay {
    fn next(&mut self) -> Said {
        let end = Instant::now() + CAP;
        loop {
            if let Some(at) = self.text.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.text.drain(..=at).collect();
                self.wire.extend(&line);
                return serde_json::from_slice(&line).unwrap();
            }
            let left = end.saturating_duration_since(Instant::now());
            let more = self
                .output
                .recv_timeout(left)
                .expect("the relay said nothing");
            self.text.extend(more);
        }
    }

    fn ask(&self, id: u64, url: &str, header: &str, body: &str) {
        let line = json!({"i": id, "o": {"m": "POST", "u": url,
            "h": [["x-key", header]], "b": body, "c": 1000, "i": 1000}});
        let line = format!("{line}\n").into_bytes();
        self.input.as_ref().unwrap().send(line).unwrap();
    }

    fn whole(&mut self) -> (Vec<u8>, Option<String>) {
        use base64::Engine as _;
        let mut body = Vec::new();
        loop {
            let said = self.next();
            if let Some(data) = said.data {
                body.extend(data.into_bytes());
            }
            if let Some(bytes) = said.bytes {
                let engine = base64::engine::general_purpose::STANDARD;
                body.extend(engine.decode(bytes).unwrap());
            }
            if said.end || said.error.is_some() {
                return (body, said.error);
            }
        }
    }
}

#[test]
fn another_origin_is_refused_and_nothing_is_sent() {
    let mut relay = relay(Fake::default());
    for (id, url) in [
        (1, "http://models.example/v1"),
        (2, "https://models.example:444/v1"),
        (3, "https://other.example/v1"),
    ] {
        relay.ask(id, url, "{{vault:TOKEN}}", "");
        let said = relay.next();
        assert!(said.error.is_some(), "{url}");
    }
    assert!(relay.fake.seen.lock().unwrap().is_empty());
}

#[test]
fn only_header_values_and_named_variables_are_filled() {
    let mut relay = relay(Fake::default());
    let url = "https://models.example/{{vault:TOKEN}}";
    relay.ask(
        1,
        url,
        "Bearer {{vault:TOKEN}} {{vault:HOME}}",
        "{{vault:TOKEN}}",
    );
    assert_eq!(relay.next().status, Some(200));
    let seen = relay.fake.seen.lock().unwrap().clone();
    assert_eq!(seen[0].url, url);
    assert_eq!(seen[0].body.as_deref(), Some(&b"{{vault:TOKEN}}"[..]));
    assert_eq!(
        seen[0].headers[0].1,
        format!("Bearer {KEY} {{{{vault:HOME}}}}")
    );
}

#[test]
fn an_empty_or_multiline_value_is_an_error_without_the_value_and_nothing_is_sent() {
    let mut empty = relay(Fake::default());
    empty.ask(1, "https://models.example/", "Bearer {{vault:OTHER}}", "");
    let said = empty.next().error.unwrap();
    assert!(said.contains("x-key") && said.contains("empty"), "{said}");
    assert!(empty.fake.seen.lock().unwrap().is_empty());
    let words = args(&["https://models.example", "--fill", "TOKEN"]);
    let plan = Plan::read(&words, |_| Some("line-one\nline-two".to_string())).unwrap();
    let line = json!({"i": 1, "o": {"m": "GET", "u": "https://models.example/",
        "h": [["x-key", "{{vault:TOKEN}}"]], "c": 1000, "i": 1000}});
    let (wrote, output) = mpsc::channel();
    let input = std::io::Cursor::new(format!("{line}\n"));
    serve(
        plan,
        input,
        Box::new(Lines(wrote)),
        Arc::new(Fake::default()),
    );
    let said: Vec<u8> = output.try_iter().flatten().collect();
    let said = String::from_utf8(said).unwrap();
    assert!(
        said.contains("line break") && !said.contains("line-one"),
        "{said}"
    );
}

#[test]
fn bytes_that_are_not_text_survive_and_characters_are_not_cut() {
    let mut relay = relay(Fake::default());
    relay.ask(1, "https://models.example/bytes", "", "");
    relay.next();
    assert_eq!(relay.whole().0, [0xff, 0x00, 0xfe, b'o', b'k']);
    relay.ask(2, "https://models.example/letters", "", "");
    relay.next();
    assert_eq!(relay.next().data.as_deref(), Some("a"));
    assert_eq!(relay.next().data.as_deref(), Some("\u{e9}b"));
}

#[test]
fn a_value_split_over_two_chunks_is_masked() {
    let mut relay = relay(Fake::default());
    relay.ask(1, "https://models.example/split", "", "");
    let head = relay.next();
    assert_eq!(head.headers.unwrap()[0].1, MASK);
    let body = String::from_utf8(relay.whole().0).unwrap();
    assert_eq!(body, format!("say {MASK} done"));
}

#[test]
fn an_error_answer_that_repeats_the_value_is_masked() {
    let mut relay = relay(Fake::default());
    relay.ask(1, "https://models.example/refused", "", "");
    assert_eq!(relay.next().status, Some(401));
    let body = String::from_utf8(relay.whole().0).unwrap();
    assert_eq!(body, format!("no access for {MASK} or {MASK}"));
}

#[test]
fn a_second_request_is_answered_while_the_first_is_still_open() {
    let (more, held) = mpsc::channel();
    let fake = Fake::default();
    *fake.held.lock().unwrap() = Some(held);
    let mut relay = relay(fake);
    relay.ask(1, "https://models.example/held", "", "");
    assert_eq!(relay.next().id, Some(1));
    more.send(b"first".to_vec()).unwrap();
    assert_eq!(relay.next().data.as_deref(), Some("first"));
    relay.ask(2, "https://models.example/", "", "");
    assert_eq!(relay.next().id, Some(2));
    assert_eq!(relay.whole().0, b"fine");
    drop(more);
    assert!(relay.next().end);
}

#[test]
fn a_masked_line_is_never_held_past_its_newline() {
    let hide = hide_forms(KEY, MASK);
    let line = format!("{{\"d\":\"{}\n", &KEY[..9]);
    let mut redactor = Redactor::new(&hide);
    assert_eq!(redactor.feed(line.as_bytes()), line.as_bytes());
}

#[test]
fn a_value_that_is_a_word_of_the_wire_breaks_nothing() {
    let mut relay = relay(Fake::default());
    relay.ask(1, "https://models.example/", "", "");
    assert_eq!(relay.next().status, Some(200));
    assert_eq!(relay.whole().0, b"fine");
    relay.ask(2, "https://models.example/bytes", "", "");
    relay.next();
    assert_eq!(relay.whole().0.len(), 5);
    relay.ask(3, "https://other.example/", "", "");
    assert!(relay.next().error.is_some());
    let mut hide = std::collections::BTreeMap::new();
    for word in ["data", "status", "headers", "true", "error", "bytes"] {
        hide.extend(hide_forms(word, MASK));
    }
    let mut masker = Redactor::new(&hide);
    let mut masked = masker.feed(&relay.wire);
    masked.extend(masker.finish());
    assert_eq!(
        String::from_utf8(masked).unwrap(),
        String::from_utf8(relay.wire.clone()).unwrap()
    );
}

#[test]
fn an_origin_keeps_only_scheme_host_and_port() {
    let of = |url: &str| origin(url).unwrap();
    assert_eq!(of("https://Models.Example/v1"), "https://models.example");
    assert_eq!(
        of("https://models.example:443/v1"),
        "https://models.example"
    );
    assert_eq!(of("http://[::1]:8000/v1"), "http://[::1]:8000");
}
