use super::{OllamaContext, Served};
use crate::endpoint::Endpoint;
use crate::mcp::http::bounded;
use notchling_engine::providers::http::Trust;
use notchling_engine::providers::http_stream::{HttpStream, StreamRequest};
use serde_json::Value;
use std::io::Read;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) const DEFAULT_CONTEXT: u64 = 4096;
const DEADLINE: Duration = Duration::from_secs(5);
const MAX_WINDOW: u64 = crate::catalog::MAX_WINDOW;

fn fetch(
    endpoint: &Endpoint,
    http: &dyn HttpStream,
    cancel: &Arc<AtomicBool>,
    end: Instant,
    path: &str,
    body: Option<Vec<u8>>,
) -> Option<Value> {
    let base = endpoint.base.strip_suffix("/v1").unwrap_or(&endpoint.base);
    let url = format!("{base}{path}");
    let mut headers = endpoint.auth_for(&url).ok()?;
    headers.push(("Accept".into(), "application/json".into()));
    if body.is_some() {
        headers.push(("Content-Type".into(), "application/json".into()));
    }
    let left = end.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return None;
    }
    let request = StreamRequest {
        method: if body.is_some() { "POST" } else { "GET" },
        url,
        headers,
        body,
        connect_timeout: left.min(Duration::from_secs(2)),
        idle_timeout: left.min(Duration::from_secs(2)),
        allow_plain: !endpoint.is_https(),
        trust: Trust::System,
    };
    let response = http.open_by(&request, cancel.clone(), end).ok()?;
    if !(200..300).contains(&response.status) {
        return None;
    }
    if Instant::now() >= end {
        return None;
    }
    serde_json::from_reader(bounded(response.body, end, cancel).take(256 * 1024)).ok()
}

pub(super) fn context(
    endpoint: &Endpoint,
    http: &dyn HttpStream,
    cancel: &Arc<AtomicBool>,
) -> Option<OllamaContext> {
    context_by(endpoint, http, cancel, Instant::now() + DEADLINE)
}

fn context_by(
    endpoint: &Endpoint,
    http: &dyn HttpStream,
    cancel: &Arc<AtomicBool>,
    end: Instant,
) -> Option<OllamaContext> {
    let version = fetch(endpoint, http, cancel, end, "/api/version", None)?;
    if version.get("version")?.as_str()?.trim().is_empty() {
        return None;
    }
    Some(
        version
            .get("num_ctx")
            .and_then(Value::as_u64)
            .filter(|n| (1..=MAX_WINDOW).contains(n))
            .map_or(OllamaContext::Default, OllamaContext::Reported),
    )
}

fn same_model(listed: &str, wanted: &str) -> bool {
    listed == wanted || (!wanted.contains(':') && listed.strip_suffix(":latest") == Some(wanted))
}

fn loaded_context(ps: &Value, model: &str) -> Option<u64> {
    ps.get("models")?
        .as_array()?
        .iter()
        .filter(|m| {
            ["name", "model"].iter().any(|k| {
                m.get(*k)
                    .and_then(Value::as_str)
                    .is_some_and(|n| same_model(n, model))
            })
        })
        .find_map(|m| m.get("context_length").and_then(Value::as_u64))
        .filter(|n| (1..=MAX_WINDOW).contains(n))
}

fn model_max(show: &Value) -> Option<u64> {
    show.get("model_info")?
        .as_object()?
        .iter()
        .filter(|(k, _)| k.ends_with(".context_length"))
        .filter_map(|(_, v)| v.as_u64())
        .find(|n| (1..=MAX_WINDOW).contains(n))
}

fn parameter_num_ctx(show: &Value) -> Option<u64> {
    show.get("parameters")?
        .as_str()?
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            (words.next()? == "num_ctx")
                .then(|| words.next()?.parse::<u64>().ok())
                .flatten()
        })
        .next_back()
        .filter(|n| (1..=MAX_WINDOW).contains(n))
}

pub(super) fn served(
    endpoint: &Endpoint,
    http: &dyn HttpStream,
    model: &str,
    cancel: &Arc<AtomicBool>,
) -> Option<Served> {
    let end = Instant::now() + DEADLINE;
    let early = if endpoint.is_local() {
        None
    } else {
        Some(context_by(endpoint, http, cancel, end)?)
    };
    let loaded = fetch(endpoint, http, cancel, end, "/api/ps", None)
        .and_then(|ps| loaded_context(&ps, model))
        .map(|n| (n, "/api/ps"));
    let body = serde_json::json!({"model": model}).to_string().into_bytes();
    let show = fetch(endpoint, http, cancel, end, "/api/show", Some(body));
    let configured = show
        .as_ref()
        .and_then(parameter_num_ctx)
        .map(|n| (n, "/api/show num_ctx"));
    let max = show
        .as_ref()
        .and_then(model_max)
        .map(|n| (n, "/api/show context_length"));
    let runtime = match loaded.or(configured) {
        Some(runtime) => runtime,
        None if show.is_some() => {
            let reported = early.or_else(|| context_by(endpoint, http, cancel, end));
            let tokens = match reported {
                Some(OllamaContext::Reported(n)) => n,
                _ => DEFAULT_CONTEXT,
            };
            (tokens, "ollama default")
        }
        None => return None,
    };
    let (tokens, source) = match max {
        Some(max) if max.0 < runtime.0 => max,
        _ => runtime,
    };
    Some(Served { tokens, source })
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchling_engine::providers::http_stream::StreamResponse;
    use std::sync::Mutex;

    struct Spy(Mutex<Vec<Instant>>);

    impl HttpStream for Spy {
        fn open(
            &self,
            _request: &StreamRequest,
            _cancel: Arc<AtomicBool>,
        ) -> Result<StreamResponse, String> {
            Err("no deadline was passed".into())
        }

        fn open_by(
            &self,
            _request: &StreamRequest,
            _cancel: Arc<AtomicBool>,
            deadline: Instant,
        ) -> Result<StreamResponse, String> {
            self.0.lock().unwrap().push(deadline);
            Err("down".into())
        }
    }

    #[test]
    fn every_lookup_shares_one_overall_deadline() {
        let endpoint = Endpoint {
            name: "o".into(),
            base: "http://127.0.0.1:11434/v1".into(),
            key: None,
            key_host: None,
            allow_http: true,
            via: None,
        };
        let spy = Spy(Mutex::new(Vec::new()));
        let before = Instant::now();
        let cancel = Arc::new(AtomicBool::new(false));
        assert!(served(&endpoint, &spy, "m", &cancel).is_none());
        let seen = spy.0.lock().unwrap().clone();
        assert!(seen.len() >= 2, "{seen:?}");
        assert!(seen.iter().all(|d| *d == seen[0]));
        assert!(seen[0] <= before + DEADLINE + Duration::from_secs(1));
    }
}
