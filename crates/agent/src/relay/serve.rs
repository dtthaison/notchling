use super::{placeholder, Asked, Open, Said};
use crate::secrets::MASK;
use base64::Engine as _;
use notchling_engine::providers::http::Trust;
use notchling_engine::providers::http_stream::{
    HttpStream, StreamRequest, StreamResponse, TlsStream, Url,
};
use notchling_engine::vault::{hide_forms, Redactor};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const USAGE: &str =
    "usage: notchling agent relay <origin> --fill VAR[,VAR] [--allow-plain] (run through notchling secret --live)";

pub struct Plan {
    origin: Url,
    fill: BTreeMap<String, Option<Zeroizing<String>>>,
    allow_plain: bool,
}

impl Plan {
    pub fn read(args: &[String], value: impl Fn(&str) -> Option<String>) -> Result<Plan, String> {
        let (mut origin, mut fill, mut allow_plain) = (None, BTreeMap::new(), false);
        let mut rest = args.iter();
        while let Some(arg) = rest.next() {
            match arg.as_str() {
                "--allow-plain" => allow_plain = true,
                "--fill" => {
                    let names = rest.next().ok_or(USAGE)?;
                    for name in names.split(',').filter(|name| !name.is_empty()) {
                        let found = value(name).filter(|found| !found.is_empty());
                        fill.insert(name.to_string(), found.map(Zeroizing::new));
                    }
                }
                other if origin.is_none() => origin = Some(Url::parse(other)?),
                _ => return Err(USAGE.into()),
            }
        }
        Ok(Plan {
            origin: origin.ok_or(USAGE)?,
            fill,
            allow_plain,
        })
    }

    fn request(&self, open: Open) -> Result<StreamRequest, String> {
        let url = Url::parse(&open.url)?;
        let origin = &self.origin;
        if (url.https, &url.host, url.port) != (origin.https, &origin.host, origin.port) {
            return Err("this relay doesn't send to that address".into());
        }
        let method = ["GET", "POST", "PUT", "PATCH", "DELETE"]
            .into_iter()
            .find(|known| *known == open.method)
            .ok_or("this relay doesn't send that method")?;
        let mut headers = Vec::with_capacity(open.headers.len());
        for (name, mut value) in open.headers {
            for (var, secret) in &self.fill {
                let slot = placeholder(var);
                if !value.contains(&slot) {
                    continue;
                }
                let Some(secret) = secret else {
                    return Err(format!(
                        "the header {name} needs {var} from the Vault, and it's empty"
                    ));
                };
                if secret.contains(['\r', '\n']) {
                    return Err(format!(
                        "the header {name} can't hold {var}: the value has a line break"
                    ));
                }
                value = value.replace(&slot, secret);
            }
            headers.push((name, value));
        }
        Ok(StreamRequest {
            method,
            url: open.url,
            headers,
            body: open.body.map(String::into_bytes),
            connect_timeout: Duration::from_millis(open.connect_ms),
            idle_timeout: Duration::from_millis(open.idle_ms),
            allow_plain: self.allow_plain,
            trust: Trust::System,
        })
    }

    fn hidden(&self) -> BTreeMap<String, String> {
        let mut hide = BTreeMap::new();
        for value in self.fill.values().flatten() {
            hide.extend(hide_forms(value, MASK));
        }
        hide
    }
}

#[derive(Clone)]
struct Out(Arc<Mutex<Box<dyn Write + Send>>>);

impl Out {
    fn say(&self, said: &Said) -> bool {
        let Ok(mut line) = serde_json::to_vec(said) else {
            return false;
        };
        line.push(b'\n');
        let mut out = self.0.lock().unwrap_or_else(|e| e.into_inner());
        out.write_all(&line).and_then(|()| out.flush()).is_ok()
    }

    fn failed(&self, id: u64, error: String, timeout: bool) {
        self.say(&Said {
            id: Some(id),
            error: Some(error),
            timeout,
            ..Said::default()
        });
    }

    fn data(&self, id: u64, pending: &mut Vec<u8>, last: bool) -> bool {
        if pending.is_empty() {
            return true;
        }
        let (whole, text) = match std::str::from_utf8(pending) {
            Ok(_) => (pending.len(), true),
            Err(e) if e.error_len().is_none() && !last => (e.valid_up_to(), true),
            Err(_) => (pending.len(), false),
        };
        if whole == 0 {
            return true;
        }
        let part: Vec<u8> = pending.drain(..whole).collect();
        let mut said = Said {
            id: Some(id),
            ..Said::default()
        };
        match String::from_utf8(part) {
            Ok(part) if text => said.data = Some(part),
            Ok(part) => {
                said.bytes = Some(base64::engine::general_purpose::STANDARD.encode(part));
            }
            Err(e) => {
                said.bytes = Some(base64::engine::general_purpose::STANDARD.encode(e.as_bytes()));
            }
        }
        self.say(&said)
    }
}

fn answer(id: u64, mut response: StreamResponse, hide: &BTreeMap<String, String>, out: &Out) {
    let mut redactor = Redactor::new(hide);
    let headers = response
        .headers
        .iter()
        .map(|(name, value)| {
            let mut one = Redactor::new(hide);
            let mut masked = one.feed(value.as_bytes());
            masked.extend(one.finish());
            (name.clone(), String::from_utf8_lossy(&masked).into_owned())
        })
        .collect();
    let head = Said {
        id: Some(id),
        status: Some(response.status),
        headers: Some(headers),
        ..Said::default()
    };
    if !out.say(&head) {
        return;
    }
    let mut pending = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match response.body.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                pending.extend(redactor.feed(&chunk[..n]));
                if !out.data(id, &mut pending, false) {
                    return;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => {
                pending.extend(redactor.finish_closed());
                out.data(id, &mut pending, true);
                let timeout = e.kind() == std::io::ErrorKind::TimedOut;
                return out.failed(id, e.to_string(), timeout);
            }
        }
    }
    pending.extend(redactor.finish());
    out.data(id, &mut pending, true);
    out.say(&Said {
        id: Some(id),
        end: true,
        ..Said::default()
    });
}

type Running = Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>;

pub fn serve(
    plan: Plan,
    input: impl BufRead,
    output: Box<dyn Write + Send>,
    http: Arc<dyn HttpStream>,
) {
    let out = Out(Arc::new(Mutex::new(output)));
    let ready = Said {
        ready: true,
        ..Said::default()
    };
    if !out.say(&ready) {
        return;
    }
    let hide = Arc::new(plan.hidden());
    let running: Running = Arc::default();
    let held = |running: &Running| {
        let held = running.lock().unwrap_or_else(|e| e.into_inner());
        held.values().cloned().collect::<Vec<_>>()
    };
    for line in input.lines() {
        let Ok(line) = line else {
            break;
        };
        let Ok(asked) = serde_json::from_str::<Asked>(&line) else {
            continue;
        };
        let id = asked.id;
        if asked.cancel {
            let held = running.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(cancel) = held.get(&id) {
                cancel.store(true, Ordering::SeqCst);
            }
            continue;
        }
        let Some(open) = asked.open else {
            continue;
        };
        let deadline = open.deadline_ms.map(Duration::from_millis);
        let request = match plan.request(open) {
            Ok(request) => request,
            Err(error) => {
                out.failed(id, error, false);
                continue;
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, cancel.clone());
        let (thread_out, thread_hide) = (out.clone(), hide.clone());
        let (http, done) = (http.clone(), running.clone());
        let started = std::thread::Builder::new()
            .name("relay-request".into())
            .spawn(move || {
                let opened = match deadline {
                    Some(left) => http.open_by(&request, cancel, Instant::now() + left),
                    None => http.open(&request, cancel),
                };
                match opened {
                    Ok(response) => answer(id, response, &thread_hide, &thread_out),
                    Err(error) => thread_out.failed(id, error, false),
                }
                done.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            });
        if started.is_err() {
            out.failed(id, "the request couldn't be started".into(), false);
        }
    }
    for cancel in held(&running) {
        cancel.store(true, Ordering::SeqCst);
    }
}

pub fn run(args: &[String]) -> i32 {
    let plan = match Plan::read(args, |name| std::env::var(name).ok()) {
        Ok(plan) => plan,
        Err(line) => {
            let mut err = std::io::stderr();
            let _ = writeln!(err, "{line}");
            return crate::cli::BAD_REQUEST;
        }
    };
    serve(
        plan,
        std::io::stdin().lock(),
        Box::new(std::io::stdout()),
        Arc::new(TlsStream),
    );
    crate::cli::OK
}
