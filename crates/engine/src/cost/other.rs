use crate::catalog::{Catalog, Price, Tool};
use crate::transcript::util::parse_date;
use serde_json::Value;

pub mod codex {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    pub struct Tokens {
        pub total: f64,
        pub input: f64,
        pub cached: f64,
        pub output: f64,
        pub date: f64,
        pub ordinal: Option<f64>,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub enum Event {
        Session {
            account: Option<String>,
        },
        Turn {
            model: Option<String>,
            folder: Option<String>,
        },
        Tokens(Tokens),
    }

    fn n(from: &Value, key: &str) -> f64 {
        from.get(key).and_then(Value::as_f64).unwrap_or(0.0)
    }

    pub fn parse(object: &Value) -> Option<Event> {
        let payload = object.get("payload")?.as_object()?;
        let payload = Value::Object(payload.clone());
        match object.get("type").and_then(Value::as_str)? {
            "session_meta" => {
                let user = payload.get("creator_user_id").and_then(Value::as_str);
                let account = payload.get("creator_account_id").and_then(Value::as_str);
                Some(Event::Session {
                    account: user.zip(account).map(|(u, a)| format!("{u}:{a}")),
                })
            }
            "turn_context" => Some(Event::Turn {
                model: payload
                    .get("model")
                    .and_then(Value::as_str)
                    .map(String::from),
                folder: payload.get("cwd").and_then(Value::as_str).map(String::from),
            }),
            "event_msg" => {
                if payload.get("type").and_then(Value::as_str) != Some("token_count") {
                    return None;
                }
                let info = payload.get("info")?;
                let last = info.get("last_token_usage").filter(|v| v.is_object())?;
                let date = parse_date(object.get("timestamp")?.as_str()?)?;
                let total = info
                    .get("total_token_usage")
                    .filter(|v| v.is_object())
                    .map_or(-1.0, |t| n(t, "total_tokens"));
                Some(Event::Tokens(Tokens {
                    total,
                    input: n(last, "input_tokens"),
                    cached: n(last, "cached_input_tokens"),
                    output: n(last, "output_tokens"),
                    date,
                    ordinal: object.get("ordinal").and_then(Value::as_f64),
                }))
            }
            _ => None,
        }
    }

    pub fn counts(t: &Tokens) -> [f64; 4] {
        [(t.input - t.cached).max(0.0), t.output, t.cached, 0.0]
    }
}

pub mod antigravity {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    pub struct Tokens {
        pub input: f64,
        pub cache_read: f64,
        pub output: f64,
        pub date: f64,
        pub step: f64,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub enum Event {
        Model(String),
        Tokens(Tokens),
    }

    pub fn parse(object: &Value) -> Option<Event> {
        match object.get("type").and_then(Value::as_str)? {
            "USER_INPUT" => model_in(object.get("content")?.as_str()?).map(Event::Model),
            "PLANNER_RESPONSE" => {
                let input = object.get("input_tokens")?.as_f64()?;
                let step = object.get("step_index")?.as_f64()?;
                let date = parse_date(object.get("created_at")?.as_str()?)?;
                let n = |key: &str| object.get(key).and_then(Value::as_f64).unwrap_or(0.0);
                Some(Event::Tokens(Tokens {
                    input,
                    cache_read: n("cache_read_tokens"),
                    output: n("output_tokens"),
                    date,
                    step,
                }))
            }
            _ => None,
        }
    }

    pub fn model_in(content: &str) -> Option<String> {
        let marker = "`Model Selection` from ";
        let rest = &content[content.find(marker)? + marker.len()..];
        let end = rest.find(". No need")?;
        let head = &rest[..end];
        let to = head
            .char_indices()
            .filter(|(i, _)| head[*i..].starts_with(" to "))
            .find(|(i, _)| *i > 0)?
            .0;
        let mut name = &head[to + 4..];
        if let Some(open) = name.rfind(" (") {
            let level = &name[open + 2..];
            if level.ends_with(')')
                && level[..level.len() - 1]
                    .chars()
                    .all(|c| c.is_ascii_alphabetic() || c == ' ')
            {
                name = &name[..open];
            }
        }
        (!name.is_empty()).then(|| name.to_string())
    }

    pub fn counts(t: &Tokens) -> [f64; 4] {
        [t.input, t.output, t.cache_read, 0.0]
    }
}

pub mod notchling {
    use super::*;
    use std::net::IpAddr;

    #[derive(Clone, Debug, PartialEq)]
    pub struct Tokens {
        pub input: f64,
        pub cached: f64,
        pub output: f64,
        pub date: f64,
        pub turn: f64,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub enum Event {
        Meta {
            model: Option<String>,
            folder: Option<String>,
            local: Option<bool>,
        },
        Tokens {
            model: Option<String>,
            tokens: Tokens,
        },
    }

    fn text(object: &Value, key: &str) -> Option<String> {
        object
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(String::from)
    }

    fn bare_host(text: &str) -> String {
        let t = text.trim();
        let t = t.split_once("://").map_or(t, |(_, rest)| rest);
        let t = t.split(['/', '?']).next().unwrap_or(t);
        let t = t.rsplit_once('@').map_or(t, |(_, host)| host);
        if let Some(rest) = t.strip_prefix('[') {
            return rest.split(']').next().unwrap_or("").to_lowercase();
        }
        if t.matches(':').count() == 1 {
            return t.split(':').next().unwrap_or(t).to_lowercase();
        }
        t.to_lowercase()
    }

    pub fn self_hosted(host: &str) -> bool {
        let host = bare_host(host);
        if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".ts.net") {
            return true;
        }
        match host.parse::<IpAddr>() {
            Ok(IpAddr::V4(ip)) => {
                let o = ip.octets();
                ip.is_loopback()
                    || o[0] == 10
                    || (o[0] == 172 && (16..=31).contains(&o[1]))
                    || (o[0] == 192 && o[1] == 168)
                    || (o[0] == 100 && (64..=127).contains(&o[1]))
            }
            Ok(IpAddr::V6(ip)) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00,
            Err(_) => false,
        }
    }

    pub fn parse(object: &Value) -> Option<Event> {
        match object.get("t").and_then(Value::as_str)? {
            "meta" => {
                let host = text(object, "host").or_else(|| {
                    text(object, "endpoint").filter(|e| {
                        e == "local" || e == "localhost" || e.contains('.') || e.contains(':')
                    })
                });
                Some(Event::Meta {
                    model: text(object, "model"),
                    folder: text(object, "cwd"),
                    local: host.map(|h| h == "local" || self_hosted(&h)),
                })
            }
            "usage" => {
                let n = |key: &str| object.get(key).and_then(Value::as_f64).unwrap_or(0.0);
                let date = object.get("ts").and_then(Value::as_f64)? / 1000.0;
                Some(Event::Tokens {
                    model: text(object, "model"),
                    tokens: Tokens {
                        input: n("input"),
                        cached: n("cached"),
                        output: n("output"),
                        date,
                        turn: n("turn"),
                    },
                })
            }
            _ => None,
        }
    }

    pub fn counts(t: &Tokens) -> [f64; 4] {
        [(t.input - t.cached).max(0.0), t.output, t.cached, 0.0]
    }

    pub fn call_key(file_id: &str, t: &Tokens, counts: &[f64; 4]) -> String {
        format!(
            "notchling|{file_id}|{}|{}|{}|{}",
            t.date, t.turn, counts[0], counts[1]
        )
    }
}

pub struct OtherPrices;

impl OtherPrices {
    pub fn cost(catalog: &Catalog, tool: Tool, model: &str, counts: &[f64]) -> Option<f64> {
        let price = catalog.price(tool, model)?;
        if counts.len() < 3 {
            return None;
        }
        Some(OtherPrices::cost_at(&price, counts))
    }

    pub fn cost_at(price: &Price, counts: &[f64]) -> f64 {
        let n = |i: usize| counts.get(i).copied().unwrap_or(0.0);
        (n(0) * price.input + n(2) * price.cache_read + n(1) * price.output) / 1_000_000.0
    }
}
