use super::Channel;
use crate::bots::personal::media;
use notchling_engine::bridge::net::crypto::{random_token, sha256_hex};
use notchling_engine::providers::{HttpClient, HttpRequest, Trust};
use notchling_engine::vault::redact::wipe_string;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

pub const ID: &str = "telegram";
pub const CHILD: &str = "--bot-telegram-connector";
pub const TOKEN_VAR: &str = "TELEGRAM_BOT_TOKEN";
pub const POLL_SECONDS: u64 = 20;
pub const MAX_FILE: usize = 50_000_000;
pub const MAX_DOWNLOAD: usize = 2_500_000;
pub const PAIR_MS: i64 = 600_000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pairing {
    pub owner: Option<i64>,
    pub challenge: Option<String>,
    pub expires_ms: i64,
    pub offset: i64,
    pub dropped: u64,
    #[serde(default)]
    pub handle: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    pub id: i64,
    pub sender: Option<i64>,
    pub event: Event,
    #[serde(default)]
    pub handle: Option<String>,
    #[serde(default)]
    pub sent_ms: i64,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    Text(String),
    Document {
        file: String,
        name: String,
        caption: String,
    },
    Review(String),
    Forwarded,
    Unsupported,
}

#[derive(PartialEq, Eq)]
pub enum Decision {
    Replay,
    Drop,
    Paired,
    Owner(Event),
}

impl Pairing {
    pub fn active(&self, now: i64) -> bool {
        self.owner.is_some() || (self.challenge.is_some() && now < self.expires_ms)
    }

    pub fn accept(&mut self, update: Update, now: i64) -> Decision {
        if update.id < self.offset || update.id == i64::MAX {
            return Decision::Replay;
        }
        self.offset = update.id + 1;
        if let Some(user) = update.sender.filter(|v| *v > 0) {
            if self.owner == Some(user) {
                if !matches!(&update.event, Event::Text(text) if text.starts_with("/pair ")) {
                    return Decision::Owner(update.event);
                }
            } else if self.owner.is_none() && self.active(now) {
                if let Event::Text(text) = update.event {
                    if text.trim().strip_prefix("/pair ").is_some_and(|code| {
                        self.challenge.as_ref() == Some(&sha256_hex(code.as_bytes()))
                    }) {
                        self.owner = Some(user);
                        self.handle = update.handle;
                        self.challenge = None;
                        self.expires_ms = 0;
                        return Decision::Paired;
                    }
                }
            }
        }
        self.dropped = self.dropped.saturating_add(1);
        Decision::Drop
    }
}

fn private_user(from: &Value, chat: &Value) -> Option<i64> {
    let user = from["id"].as_i64()?;
    (user > 0
        && from["is_bot"] == false
        && chat["type"] == "private"
        && chat["id"].as_i64() == Some(user))
    .then_some(user)
}

const FORWARD_MARKS: [&str; 7] = [
    "forward_origin",
    "forward_from",
    "forward_from_chat",
    "forward_sender_name",
    "forward_date",
    "is_automatic_forward",
    "via_bot",
];

fn handle_of(from: &Value) -> Option<String> {
    from["username"]
        .as_str()
        .filter(|u| {
            (1..=32).contains(&u.len()) && u.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
        .map(str::to_owned)
}

fn parse(row: &Value) -> Option<Update> {
    let id = row["update_id"].as_i64().filter(|id| *id >= 0)?;
    let msg = &row["message"];
    let cb = &row["callback_query"];
    let mut out = Update {
        id,
        sender: None,
        event: Event::Unsupported,
        handle: None,
        sent_ms: 0,
    };
    if msg.is_object() && msg["sender_chat"].is_null() {
        out.sent_ms = msg["date"]
            .as_i64()
            .unwrap_or_default()
            .saturating_mul(1000);
        out.sender = private_user(&msg["from"], &msg["chat"]);
        out.handle = out.sender.and_then(|_| handle_of(&msg["from"]));
        if out.sender.is_some() {
            if FORWARD_MARKS.iter().any(|k| !msg[*k].is_null()) {
                out.event = Event::Forwarded;
            } else if let Some(text) = msg["text"].as_str().filter(|s| !s.trim().is_empty()) {
                out.event = Event::Text(text.to_owned());
            } else if let Some(file) = msg["document"]["file_id"].as_str() {
                let doc = &msg["document"];
                if doc["file_size"]
                    .as_u64()
                    .is_some_and(|n| n <= MAX_DOWNLOAD as u64)
                {
                    out.event = Event::Document {
                        file: file.to_owned(),
                        name: media::clean_name(doc["file_name"].as_str(), "file"),
                        caption: msg["caption"].as_str().unwrap_or_default().to_owned(),
                    };
                }
            }
        }
    } else if cb["data"] == "review" {
        out.sender = private_user(&cb["from"], &cb["message"]["chat"]);
        if let Some(key) = cb["id"].as_str() {
            out.event = Event::Review(key.to_owned());
        }
    }
    Some(out)
}

#[derive(Serialize, Deserialize)]
pub struct File {
    pub name: String,
    pub base64: String,
}

#[derive(Serialize, Deserialize)]
pub enum Request {
    Poll {
        offset: i64,
    },
    Text(String),
    Card {
        title: String,
        button: String,
    },
    Review {
        callback: String,
        instruction: String,
    },
    Upload(File),
    Download(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Failed;

pub struct Telegram<'a> {
    pub http: &'a dyn HttpClient,
    pub token: &'a str,
    pub owner: Option<i64>,
    pub offset: i64,
}

impl Telegram<'_> {
    fn recipient(&self) -> Result<i64, Failed> {
        self.owner.filter(|id| *id > 0).ok_or(Failed)
    }

    fn request(&self, path: &str, post: Option<(String, Vec<u8>)>) -> Result<Vec<u8>, Failed> {
        if self.token.is_empty()
            || !self
                .token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b":_-".contains(&b))
        {
            return Err(Failed);
        }
        let (method, prefix, headers, body) = match post {
            Some((mime, data)) => ("POST", "", vec![("Content-Type".into(), mime)], Some(data)),
            None => ("GET", "file/", vec![], None),
        };
        let req = HttpRequest {
            method,
            url: format!("https://api.telegram.org/{prefix}bot{}/{path}", self.token),
            headers,
            body,
            timeout: Duration::from_secs(POLL_SECONDS + 20),
            trust: Trust::System,
        };
        let result = self.http.send(&req);
        wipe_string(req.url);
        let response = result.map_err(|_| Failed)?;
        if response.status != 200 {
            return Err(Failed);
        }
        Ok(response.body)
    }

    fn api(&self, method: &str, mime: String, body: Vec<u8>) -> Result<Value, Failed> {
        let bytes = self.request(method, Some((mime, body)))?;
        let mut reply: Value = serde_json::from_slice(&bytes).map_err(|_| Failed)?;
        if reply["ok"] != true || reply["result"].is_null() {
            return Err(Failed);
        }
        Ok(reply["result"].take())
    }

    fn post(&self, method: &str, body: Value) -> Result<Value, Failed> {
        self.api(
            method,
            "application/json".into(),
            body.to_string().into_bytes(),
        )
    }

    pub fn execute(&mut self, request: Request) -> Result<Value, Failed> {
        match request {
            Request::Poll { offset } => {
                self.offset = offset;
                return Ok(json!(self.receive()?));
            }
            Request::Text(text) => self.send_text(&text)?,
            Request::Card { title, button } => {
                self.post("sendMessage", json!({
                    "chat_id":self.recipient()?, "text": title,
                    "reply_markup":{"inline_keyboard":[[{"text":button,"callback_data":"review"}]]}
                }))?;
            }
            Request::Review {
                callback,
                instruction,
            } => {
                self.recipient()?;
                self.post(
                    "answerCallbackQuery",
                    json!({
                        "callback_query_id":callback, "text":instruction, "show_alert":true
                    }),
                )?;
            }
            Request::Upload(file) => self.send_media(&file)?,
            Request::Download(id) => {
                self.recipient()?;
                let file = self.post("getFile", json!({"file_id":id}))?;
                let path = file["file_path"].as_str().ok_or(Failed)?;
                if !path
                    .bytes()
                    .all(|b| b"/_-.".contains(&b) || b.is_ascii_alphanumeric())
                    || path.split('/').any(|part| matches!(part, "" | "." | ".."))
                {
                    return Err(Failed);
                }
                let bytes = self.request(path, None)?;
                if bytes.len() > MAX_DOWNLOAD {
                    return Err(Failed);
                }
                return Ok(json!(media::to_base64(&bytes)));
            }
        }
        Ok(json!(true))
    }
}

impl Channel for Telegram<'_> {
    type Incoming = Vec<Update>;
    type Media = File;
    type Error = Failed;

    fn id(&self) -> &'static str {
        ID
    }

    fn receive(&mut self) -> Result<Vec<Update>, Failed> {
        let reply = self.post(
            "getUpdates",
            json!({
                "offset":self.offset, "timeout":POLL_SECONDS, "limit":25,
                "allowed_updates":["message","callback_query"]
            }),
        )?;
        Ok(reply
            .as_array()
            .ok_or(Failed)?
            .iter()
            .filter_map(parse)
            .collect())
    }

    fn send_text(&mut self, text: &str) -> Result<(), Failed> {
        let owner = self.recipient()?;
        let mut chars = text.chars().peekable();
        while chars.peek().is_some() {
            let part: String = chars.by_ref().take(4096).collect();
            self.post(
                "sendMessage",
                json!({"chat_id":owner, "text":part,
                "link_preview_options":{"is_disabled":true}}),
            )?;
        }
        Ok(())
    }

    fn send_media(&mut self, file: &File) -> Result<(), Failed> {
        let owner = self.recipient()?;
        let data = media::from_base64(&file.base64).ok_or(Failed)?;
        if data.is_empty() || data.len() > MAX_FILE {
            return Err(Failed);
        }
        let name = media::clean_name(Some(&file.name), "file").replace('"', "_");
        let boundary = random_token(24).map_err(|_| Failed)?;
        let mut body = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"chat_id\"\r\n\r\n{owner}\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"document\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
        body.extend_from_slice(&data);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        self.api(
            "sendDocument",
            format!("multipart/form-data; boundary={boundary}"),
            body,
        )?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "telegram_tests.rs"]
mod tests;
