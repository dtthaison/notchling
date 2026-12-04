use super::OllamaContext;
use crate::endpoint::Endpoint;
use notchling_engine::providers::http::Trust;
use notchling_engine::providers::http_stream::{HttpStream, StreamRequest};
use serde_json::Value;
use std::io::Read;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

pub(crate) const DEFAULT_CONTEXT: u64 = 4096;

pub(super) fn context(
    endpoint: &Endpoint,
    http: &dyn HttpStream,
    cancel: &Arc<AtomicBool>,
) -> Option<OllamaContext> {
    let base = endpoint.base.strip_suffix("/v1").unwrap_or(&endpoint.base);
    let url = format!("{base}/api/version");
    let mut headers = endpoint.auth_for(&url).ok()?;
    headers.push(("Accept".into(), "application/json".into()));
    let request = StreamRequest {
        method: "GET",
        url,
        headers,
        body: None,
        connect_timeout: Duration::from_secs(2),
        idle_timeout: Duration::from_secs(2),
        allow_plain: !endpoint.is_https(),
        trust: Trust::System,
    };
    let response = http.open(&request, cancel.clone()).ok()?;
    if !(200..300).contains(&response.status) {
        return None;
    }
    let version: Value = serde_json::from_reader(response.body.take(4096)).ok()?;
    if version.get("version")?.as_str()?.trim().is_empty() {
        return None;
    }
    Some(
        version
            .get("num_ctx")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
            .map_or(OllamaContext::Default, OllamaContext::Reported),
    )
}
