use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(40);
const GATE_CAP: Duration = Duration::from_secs(45);
const IO_CAP: Duration = Duration::from_secs(30);
const SUMMARIZES: &str = "Summarize the earlier conversation";

#[derive(Clone, Copy, PartialEq)]
pub enum Summary {
    Given,
    Held,
    Refused,
}

pub const REFUSAL: &str = "no summary today";

pub fn asks_for_a_summary(request: &Value) -> bool {
    request["messages"][0]["content"]
        .as_str()
        .is_some_and(|system| system.starts_with(SUMMARIZES))
}

pub fn until<T>(what: &str, mut probe: impl FnMut() -> Option<T>) -> Result<T, String> {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        if let Some(found) = probe() {
            return Ok(found);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(format!("timed out waiting for {what}"))
}

fn text_chunk(text: &str) -> Value {
    json!({"choices": [{"index": 0, "delta": {"content": text}}]})
}

fn finish_chunk(reason: &str) -> Value {
    json!({"choices": [{"index": 0, "delta": {}, "finish_reason": reason}]})
}

fn usage_chunk(input: u64, output: u64) -> Value {
    json!({"choices": [], "usage": {"prompt_tokens": input, "completion_tokens": output}})
}

fn call_chunk(name: &str, args: &str) -> Value {
    json!({"choices": [{"index": 0, "delta": {"tool_calls": [{
        "index": 0, "id": "call_1", "type": "function",
        "function": {"name": name, "arguments": args}
    }]}}]})
}

pub struct Fake {
    pub url: String,
    gate: Mutex<u64>,
    wake: Condvar,
    waiting: AtomicUsize,
    hits: Mutex<Vec<Value>>,
    summary: Mutex<Summary>,
    summaries: AtomicUsize,
}

impl Fake {
    pub fn start(folder: &Path) -> Arc<Fake> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let fake = Arc::new(Fake {
            url: format!("http://127.0.0.1:{port}/v1"),
            gate: Mutex::new(0),
            wake: Condvar::new(),
            waiting: AtomicUsize::new(0),
            hits: Mutex::new(Vec::new()),
            summary: Mutex::new(Summary::Given),
            summaries: AtomicUsize::new(0),
        });
        let serving = fake.clone();
        let folder = folder.to_path_buf();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let fake = serving.clone();
                let folder = folder.clone();
                std::thread::spawn(move || fake.serve(stream, &folder));
            }
        });
        fake
    }

    pub fn release(&self) {
        *self.gate.lock().unwrap() += 1;
        self.wake.notify_all();
    }

    fn hold(&self) {
        let mut gate = self.gate.lock().unwrap();
        let started = *gate;
        let deadline = Instant::now() + GATE_CAP;
        self.waiting.fetch_add(1, Ordering::SeqCst);
        while *gate == started {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            gate = self.wake.wait_timeout(gate, left).unwrap().0;
        }
        self.waiting.fetch_sub(1, Ordering::SeqCst);
    }

    pub fn summarize(&self, how: Summary) {
        *self.summary.lock().unwrap() = how;
    }

    pub fn holding(&self) -> usize {
        self.waiting.load(Ordering::SeqCst)
    }

    pub fn requests(&self) -> Vec<Value> {
        self.hits.lock().unwrap().clone()
    }

    pub fn saw(&self, needle: &str) -> bool {
        self.requests()
            .iter()
            .any(|body| body.to_string().contains(needle))
    }

    pub fn saw_last(&self, needle: &str) -> bool {
        self.requests().iter().any(|body| {
            body["messages"]
                .as_array()
                .and_then(|m| m.last())
                .is_some_and(|m| m.to_string().contains(needle))
        })
    }

    pub fn shape(&self) -> String {
        self.requests()
            .iter()
            .map(|body| {
                let messages = body["messages"].as_array().cloned().unwrap_or_default();
                let tail: Vec<String> = messages
                    .iter()
                    .rev()
                    .take(3)
                    .map(|m| {
                        format!(
                            "{}:{}",
                            m["role"],
                            m["content"]
                                .to_string()
                                .chars()
                                .take(40)
                                .collect::<String>()
                        )
                    })
                    .collect();
                tail.join(" | ")
            })
            .collect::<Vec<_>>()
            .join(" // ")
    }

    pub fn steered_after_tool(&self, needle: &str) -> bool {
        self.requests().iter().any(|body| {
            let Some(messages) = body["messages"].as_array() else {
                return false;
            };
            let [.., before, last] = messages.as_slice() else {
                return false;
            };
            before["role"] == "tool" && last["role"] == "user" && last.to_string().contains(needle)
        })
    }

    pub fn tool_results(&self) -> Vec<String> {
        self.requests()
            .iter()
            .filter_map(|body| body["messages"].as_array()?.last().cloned())
            .filter(|m| m["role"] == "tool")
            .map(|m| m["content"].to_string())
            .collect()
    }

    fn serve(&self, stream: TcpStream, folder: &Path) {
        let _ = stream.set_read_timeout(Some(IO_CAP));
        let _ = stream.set_write_timeout(Some(IO_CAP));
        let Ok(mut writer) = stream.try_clone() else {
            return;
        };
        let mut reader = BufReader::new(stream);
        let mut first = String::new();
        if reader.read_line(&mut first).is_err() {
            return;
        }
        let mut length = 0usize;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let line = line.trim().to_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(n) = line.strip_prefix("content-length:") {
                length = n.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0u8; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        if first.contains("/models") {
            let models = json!({"data": [{"id": "fake-a"}, {"id": "fake-b"}]}).to_string();
            let _ = write!(
                writer,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{models}",
                models.len()
            );
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        self.hits.lock().unwrap().push(request.clone());
        let mut summary = None;
        if asks_for_a_summary(&request) {
            let number = self.summaries.fetch_add(1, Ordering::SeqCst) + 1;
            let how = *self.summary.lock().unwrap();
            if how == Summary::Refused {
                let why = json!({"error": {"message": REFUSAL}}).to_string();
                let _ = write!(
                    writer,
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{why}",
                    why.len()
                );
                return;
            }
            if how == Summary::Held {
                self.hold();
            }
            summary = Some(format!("SUMMARY-{number} of the earlier talk"));
        }
        let last = request["messages"]
            .as_array()
            .and_then(|m| m.last().cloned())
            .unwrap_or(Value::Null);
        let text = if last["content"].is_string() {
            last["content"].as_str().unwrap_or("").to_string()
        } else {
            last["content"].to_string()
        };
        let text = match text.strip_prefix("Folder: ") {
            Some(rest) => rest.rsplit("\n\n").next().unwrap_or(rest).to_string(),
            None => text,
        };
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
        if writer.write_all(head.as_bytes()).is_err() {
            return;
        }
        let send = |writer: &mut TcpStream, chunk: &Value| -> bool {
            writer
                .write_all(format!("data: {chunk}\n\n").as_bytes())
                .and_then(|_| writer.flush())
                .is_ok()
        };
        let mut tail = vec![];
        if let Some(summary) = summary {
            tail.push(text_chunk(&summary));
            tail.push(finish_chunk("stop"));
        } else if last["role"] == "tool" {
            tail.push(text_chunk(&format!("Tool finished: {text}")));
            tail.push(finish_chunk("stop"));
        } else if text.contains("HOLDME") {
            if !send(&mut writer, &text_chunk("working")) {
                return;
            }
            self.hold();
            tail.push(text_chunk(" and done"));
            tail.push(finish_chunk("stop"));
        } else if text.contains("HOLDTOOL") {
            if !send(&mut writer, &text_chunk("working")) {
                return;
            }
            self.hold();
            let args = json!({"file_path": folder.join("seed.txt").to_string_lossy()});
            tail.push(call_chunk("Read", &args.to_string()));
            tail.push(finish_chunk("tool_calls"));
        } else if text.contains("WRITEFILE") {
            let args = json!({
                "file_path": folder.join("out.txt").to_string_lossy(),
                "content": "written by the fake"
            });
            tail.push(call_chunk("Write", &args.to_string()));
            tail.push(finish_chunk("tool_calls"));
        } else if text.contains("RUNCOMMAND") {
            let args = json!({"command": "echo ran > command-ran.txt"});
            tail.push(call_chunk("Bash", &args.to_string()));
            tail.push(finish_chunk("tool_calls"));
        } else if text.contains("ASKCOLOR") {
            let args = json!({"question": "Pick a colour", "options": ["red", "blue"]});
            tail.push(call_chunk("Ask", &args.to_string()));
            tail.push(finish_chunk("tool_calls"));
        } else {
            tail.push(text_chunk(&format!("ok: {text}")));
            tail.push(finish_chunk("stop"));
        }
        tail.push(usage_chunk(10, 3));
        for chunk in &tail {
            if !send(&mut writer, chunk) {
                return;
            }
        }
        let _ = writer.write_all(b"data: [DONE]\n\n");
        let _ = writer.flush();
    }
}
