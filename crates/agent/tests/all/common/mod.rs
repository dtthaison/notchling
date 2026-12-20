#![allow(dead_code)]
use notchling_agent::endpoint::Endpoint;
use notchling_agent::provider::openai::OpenAi;
use notchling_agent::secrets::MapEnv;
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

pub mod schema;

pub fn sse(chunks: &[Value]) -> String {
    let mut out = String::new();
    for c in chunks {
        out.push_str(&format!("data: {c}\n\n"));
    }
    out.push_str("data: [DONE]\n\n");
    out
}

pub fn text_chunk(text: &str) -> Value {
    json!({"choices": [{"index": 0, "delta": {"content": text}}]})
}

pub fn finish_chunk(reason: &str) -> Value {
    json!({"choices": [{"index": 0, "delta": {}, "finish_reason": reason}]})
}

pub fn usage_chunk(input: u64, output: u64) -> Value {
    json!({"choices": [], "usage": {
        "prompt_tokens": input, "completion_tokens": output,
        "prompt_tokens_details": {"cached_tokens": 2},
        "completion_tokens_details": {"reasoning_tokens": 1}}})
}

pub fn call_chunk(index: u64, id: Option<&str>, name: Option<&str>, args: &str) -> Value {
    let mut f = json!({"arguments": args});
    if let Some(n) = name {
        f["name"] = json!(n);
    }
    let mut c = json!({"index": index, "function": f});
    if let Some(i) = id {
        c["id"] = json!(i);
        c["type"] = json!("function");
    }
    json!({"choices": [{"index": 0, "delta": {"tool_calls": [c]}}]})
}

pub fn answer(chunks: &[Value]) -> ScriptedAnswer {
    ScriptedAnswer::split(200, &sse(chunks), 7)
}

pub fn text_answer(text: &str) -> ScriptedAnswer {
    answer(&[text_chunk(text), finish_chunk("stop"), usage_chunk(10, 3)])
}

pub fn tool_answer(id: &str, name: &str, args: &str) -> ScriptedAnswer {
    answer(&[
        call_chunk(0, Some(id), Some(name), ""),
        call_chunk(0, None, None, args),
        finish_chunk("tool_calls"),
        usage_chunk(20, 5),
    ])
}

pub fn fake() -> Arc<ScriptedStream> {
    Arc::new(ScriptedStream::new())
}

pub fn keyless(fake: &Arc<ScriptedStream>) -> OpenAi {
    OpenAi::new(
        Endpoint::keyless("http://127.0.0.1:8000/v1").unwrap(),
        fake.clone(),
    )
    .with_retry(vec![Duration::ZERO; 3])
}

pub const KEY: &str = "sk-test-0123456789abcdef";

pub fn keyed(fake: &Arc<ScriptedStream>) -> OpenAi {
    let mut env = MapEnv::default();
    env.0.insert("OPENROUTER_TOKEN".into(), KEY.into());
    env.0.insert(
        "OPENROUTER_URL".into(),
        "https://openrouter.ai/api/v1".into(),
    );
    OpenAi::new(
        Endpoint::from_vault("openrouter", &mut env, false).unwrap(),
        fake.clone(),
    )
    .with_retry(vec![Duration::ZERO; 3])
}

pub fn cancel() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

pub struct Temp(PathBuf);

impl std::ops::Deref for Temp {
    type Target = PathBuf;

    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl AsRef<std::path::Path> for Temp {
    fn as_ref(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn temp(name: &str) -> Temp {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "nl-agent-{name}-{}-{}-{}",
        std::process::id(),
        notchling_agent::run::now_ms(),
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    Temp(dir)
}
