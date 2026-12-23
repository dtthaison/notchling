#![cfg(unix)]

use crate::common;

use common::model::{until, Fake};
use common::{connect, scratch, Daemon};
use notchling_agent::endpoints::{Registry, Saved, FILE};
use notchling_local_api::{ops, topics, Client, ClientKind};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::ErrorKind;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tungstenite::client::IntoClientRequest;
use tungstenite::{Message, WebSocket};

const REPLY_WAIT: Duration = Duration::from_secs(40);
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

#[derive(Debug)]
struct Pinned(String);

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let seen: String = Sha256::digest(cert.as_ref())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if seen.eq_ignore_ascii_case(&self.0) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("fingerprint mismatch".into()))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algs = rustls::crypto::ring::default_provider().signature_verification_algorithms;
        rustls::crypto::verify_tls12_signature(message, cert, dss, &algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algs = rustls::crypto::ring::default_provider().signature_verification_algorithms;
        rustls::crypto::verify_tls13_signature(message, cert, dss, &algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

struct Phone {
    socket: WebSocket<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>,
    last: u64,
}

impl Phone {
    fn open(port: u16, fingerprint: &str) -> Phone {
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned(fingerprint.to_string())))
        .with_no_client_auth();
        let name = ServerName::try_from("bridge.local").unwrap();
        let tls = rustls::ClientConnection::new(Arc::new(config), name).unwrap();
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut request = format!("ws://127.0.0.1:{port}/v1")
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("Sec-WebSocket-Protocol", "agentconsole.v1".parse().unwrap());
        let (socket, _) =
            tungstenite::client(request, rustls::StreamOwned::new(tls, stream)).unwrap();
        Phone { socket, last: 0 }
    }

    fn post(&mut self, op: &str, mut body: Value) -> u64 {
        self.last += 1;
        body["id"] = json!(self.last);
        body["op"] = json!(op);
        self.socket.send(Message::text(body.to_string())).unwrap();
        self.last
    }

    fn reply(&mut self, id: u64, what: &str) -> Value {
        let deadline = Instant::now() + REPLY_WAIT;
        loop {
            match self.socket.read() {
                Ok(Message::Text(text)) => {
                    let value: Value = serde_json::from_str(text.as_str()).unwrap();
                    if value["id"] == json!(id) {
                        return value;
                    }
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(e))
                    if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(e) => panic!("the bridge ended the connection, waiting for {what}: {e}"),
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
        }
    }

    fn call(&mut self, op: &str, body: Value) -> Value {
        let id = self.post(op, body);
        let answer = self.reply(id, &format!("the reply to {op}"));
        assert_eq!(answer["ok"], true, "{op}: {answer}");
        answer["data"].clone()
    }
}

fn wait<T>(what: &str, probe: impl FnMut() -> Option<T>) -> T {
    until(what, probe).unwrap_or_else(|e| panic!("{e}"))
}

fn plant_certificate(root: &Path) {
    let bridge = root.join("AgentConsole/bridge");
    std::fs::create_dir_all(&bridge).unwrap();
    let key = rcgen::KeyPair::generate().unwrap();
    let cert = rcgen::CertificateParams::new(vec!["Agent Console (test)".to_string()])
        .unwrap()
        .self_signed(&key)
        .unwrap();
    std::fs::write(bridge.join("cert.pem"), cert.pem()).unwrap();
    std::fs::write(bridge.join("key.pem"), key.serialize_pem()).unwrap();
}

fn register_model(root: &Path, url: &str) {
    let mut endpoints = Registry::default();
    let mut saved = Saved::new("fake", "custom", url);
    saved.models = vec!["gpt-4o".into()];
    endpoints.upsert(saved);
    endpoints.save(&root.join("notchling").join(FILE)).unwrap();
}

fn pair(root: &Path, app: &mut Client) -> Phone {
    let status = app.call(ops::BRIDGE_SET, json!({"on": true})).unwrap();
    assert_eq!(status["state"], "on", "the bridge: {status}");
    let port_of = |key: &str| status[key].as_u64().and_then(|p| u16::try_from(p).ok());
    let port = port_of("port").expect("a port");
    for used in [port_of("port"), port_of("tunnelPort")] {
        assert!(
            !matches!(used, None | Some(0 | 47821 | 47822)),
            "the bridge took the installed app's ports: {status}"
        );
    }
    let fingerprint = status["fingerprint"].as_str().expect("a fingerprint");
    let mut asked = connect(root, ClientKind::App);
    asked.subscribe(&[topics::BRIDGE]).unwrap();
    let begun = app.call(ops::BRIDGE_PAIR_BEGIN, json!({})).unwrap();
    let mut phone = Phone::open(port, fingerprint);
    let pairing = phone.post(
        "pair",
        json!({"code": begun["code"], "device": {"name": "Test phone", "platform": "ios"}}),
    );
    let request = wait("the Mac to be asked about the phone", || {
        asked
            .next_event(Duration::from_millis(200))
            .unwrap()
            .filter(|e| e.event == topics::BRIDGE_PAIR_REQUEST)
    });
    asked
        .call(
            ops::BRIDGE_PAIR_ANSWER,
            json!({"request": request.data["request"], "allow": true}),
        )
        .unwrap();
    let paired = phone.reply(pairing, "the pairing to be answered");
    assert_eq!(paired["ok"], true, "pair: {paired}");
    assert!(paired["data"]["token"].is_string(), "{paired}");
    phone
}

struct World {
    app: Client,
    phone: Phone,
    fake: Arc<Fake>,
    folder: PathBuf,
    session: String,
}

impl World {
    fn row(&mut self) -> Option<Value> {
        let listed = self.phone.call("sessions.list", json!({}));
        listed["sessions"]
            .as_array()?
            .iter()
            .find(|s| s["id"] == json!(self.session))
            .cloned()
    }

    fn messages(&mut self) -> Vec<Value> {
        let data = self
            .phone
            .call("chat.get", json!({"sessionId": self.session, "limit": 200}));
        data["messages"].as_array().cloned().unwrap_or_default()
    }

    fn message_with(&mut self, needle: &str) -> Value {
        let deadline = Instant::now() + REPLY_WAIT;
        loop {
            let messages = self.messages();
            let found = messages
                .iter()
                .find(|m| m["text"].as_str().is_some_and(|t| t.contains(needle)));
            if let Some(found) = found {
                return found.clone();
            }
            if Instant::now() >= deadline {
                let held = self
                    .app
                    .call("outbox.list", json!({"session": self.session}));
                panic!("timed out waiting for the phone's chat to hold {needle:?}: {messages:?}, the Mac's outbox: {held:?}");
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn idle(&mut self) {
        let id = self.session.clone();
        wait("the session to be open and idle", || {
            let state = self.app.call("agent.state", json!({"id": id})).ok()?;
            (state["open"] == json!(true) && state["working"] == json!(false)).then_some(())
        });
    }

    fn say(&mut self, text: &str) {
        let sent = self.phone.call(
            "session.message",
            json!({"sessionId": self.session, "text": text}),
        );
        assert_eq!(sent["sent"], true, "session.message: {sent}");
    }

    fn turns_for(&self, needle: &str) -> usize {
        self.fake
            .requests()
            .iter()
            .filter(|body| {
                body["messages"]
                    .as_array()
                    .and_then(|m| m.last())
                    .is_some_and(|m| m["role"] == "user" && m.to_string().contains(needle))
            })
            .count()
    }

    fn command_request(&mut self, text: &str, seen: &[String]) -> String {
        self.say(text);
        let deadline = Instant::now() + REPLY_WAIT;
        loop {
            let row = self.row();
            if let Some(pending) = row.as_ref().map(|r| &r["pending"]) {
                if let Some(id) = pending["requestId"].as_str() {
                    if !seen.iter().any(|s| s == id) {
                        assert_eq!(pending["kind"], "permission", "{pending}");
                        assert_eq!(pending["toolName"], "Bash", "{pending}");
                        return id.to_string();
                    }
                }
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for a permission on the phone's session: {row:?}"
            );
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn answer(&mut self, request: &str, allow: bool) {
        self.phone.call(
            "prompt.answer",
            json!({"requestId": request, "allow": allow}),
        );
    }

    fn the_phone_sees_the_session(&mut self) {
        let deadline = Instant::now() + REPLY_WAIT;
        let row = loop {
            if let Some(row) = self.row() {
                break row;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {} in the phone's sessions.list",
                self.session
            );
            std::thread::sleep(Duration::from_millis(200));
        };
        assert_eq!(row["control"], "job", "{row}");
        assert_eq!(row["tool"], "notchling", "{row}");
    }

    fn a_message_is_answered(&mut self) {
        self.say("hello from the phone");
        wait("the model to get the phone's message", || {
            self.fake.saw_last("hello from the phone").then_some(())
        });
        self.message_with("ok: hello from the phone");
        self.idle();
    }

    fn a_message_during_a_turn_is_queued(&mut self) {
        self.say("HOLDME first");
        wait("a turn held at the model", || {
            (self.fake.holding() > 0).then_some(())
        });
        self.say("second from the phone");
        let waiting = self.message_with("second from the phone");
        assert_eq!(waiting["queued"], true, "{waiting}");
        assert_eq!(self.turns_for("second from the phone"), 0);
        self.fake.release();
        self.message_with("ok: second from the phone");
        self.idle();
        assert_eq!(self.turns_for("second from the phone"), 1);
        let shown: Vec<Value> = self
            .messages()
            .into_iter()
            .filter(|m| m["text"] == json!("second from the phone"))
            .collect();
        assert_eq!(shown.len(), 1, "{shown:?}");
        assert_eq!(shown[0]["queued"], false, "{shown:?}");
    }

    fn a_permission_is_answered_from_the_phone(&mut self) {
        let written = self.folder.join("command-ran.txt");
        let first = self.command_request("RUNCOMMAND one", &[]);
        assert!(!written.exists(), "the command ran before any answer");
        self.answer(&first, false);
        let told = wait("the model to be told of the refusal", || {
            self.fake.tool_results().first().cloned()
        });
        assert!(told.to_lowercase().contains("denied"), "{told}");
        self.idle();
        assert!(!written.exists(), "a denied command ran");

        let second = self.command_request("RUNCOMMAND two", std::slice::from_ref(&first));
        assert!(!written.exists(), "the command ran before any answer");
        self.answer(&second, true);
        wait("the allowed command to write its file", || {
            written.exists().then_some(())
        });
        self.idle();
    }

    fn a_picture_reaches_the_model(&mut self) {
        let bytes = PNG.len() / 4 * 3 - PNG.matches('=').count();
        let begun = self.phone.call(
            "session.image.begin",
            json!({"sessionId": self.session, "bytes": bytes, "caption": "a picture from the phone"}),
        );
        let upload = begun["uploadId"].clone();
        self.phone.call(
            "session.image.chunk",
            json!({"uploadId": upload, "seq": 0, "data": PNG}),
        );
        self.phone
            .call("session.image.end", json!({"uploadId": upload}));
        let url = format!("data:image/png;base64,{PNG}");
        wait("the model to get the picture", || {
            self.fake
                .requests()
                .iter()
                .any(|body| body.to_string().contains(&url))
                .then_some(())
        });
        assert!(self.fake.saw_last("a picture from the phone"));
        self.idle();
        let shown = self.message_with("a picture from the phone");
        assert_eq!(shown["role"], "user", "{shown}");
        assert_eq!(shown["queued"], false, "{shown}");
    }
}

#[test]
fn a_paired_phone_works_a_notchling_agent_session() {
    assert!(
        notchling_local_api::spawn::in_cargo_target(Path::new(env!("CARGO_BIN_EXE_notchling"))),
        "the daemon would take the installed app's ports: its build folder is not Cargo's"
    );
    let dir = scratch("phone-e2e");
    let root = dir.0.join("root");
    let home = common::home(&dir.0);
    let folder = dir.0.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(root.join("notchling")).unwrap();
    let fake = Fake::start(&folder);
    register_model(&root, &fake.url);
    plant_certificate(&root);
    let _daemon = Daemon::start_for_phone(&root, &home);
    let mut app = connect(&root, ClientKind::App);
    app.set_timeout(Duration::from_secs(30));
    app.call("settings.set_acting", json!({"on": true}))
        .unwrap();
    let phone = pair(&root, &mut app);
    let started = app
        .call(
            "session.new",
            json!({"tool": "notchling", "folder": folder.to_string_lossy(),
                "endpoint": "fake", "model": "gpt-4o", "mode": "ask"}),
        )
        .unwrap();
    let mut world = World {
        session: started["session"].as_str().expect("a session").to_string(),
        app,
        phone,
        fake,
        folder,
    };
    world.idle();
    world.the_phone_sees_the_session();
    world.a_message_is_answered();
    world.a_message_during_a_turn_is_queued();
    world.a_permission_is_answered_from_the_phone();
    world.a_picture_reaches_the_model();
}
