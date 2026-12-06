use super::*;
use crate::provider::{
    ChatRequest, Completion, Delta, ModelEntry, Provider, ProviderError, ToolCall,
};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

struct Fake {
    models: Result<Vec<ModelEntry>, ProviderError>,
    answer: Result<Completion, ProviderError>,
}

impl Provider for Fake {
    fn complete(
        &self,
        _request: &ChatRequest,
        _cancel: &Arc<AtomicBool>,
        _on_delta: &mut dyn FnMut(Delta),
    ) -> Result<Completion, ProviderError> {
        self.answer.clone()
    }

    fn models(&self, _cancel: &Arc<AtomicBool>) -> Result<Vec<ModelEntry>, ProviderError> {
        self.models.clone()
    }
}

fn entry(id: &str, context: Option<u64>) -> ModelEntry {
    ModelEntry {
        id: id.into(),
        context,
    }
}

fn calling() -> Completion {
    Completion {
        tool_calls: vec![ToolCall {
            id: "1".into(),
            name: "probe_ping".into(),
            raw_arguments: "{\"value\":1}".into(),
        }],
        ..Completion::default()
    }
}

fn cancel() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

#[test]
fn presets_fill_the_address_and_say_which_need_no_key() {
    assert_eq!(preset("ollama").unwrap().url, "http://localhost:11434/v1");
    assert!(preset("ollama").unwrap().keyless);
    assert_eq!(preset("LMStudio").unwrap().url, "http://localhost:1234/v1");
    assert!(preset("lmstudio").unwrap().keyless);
    assert_eq!(
        preset("openrouter").unwrap().url,
        "https://openrouter.ai/api/v1"
    );
    assert_eq!(
        preset("deepseek").unwrap().url,
        "https://api.deepseek.com/v1"
    );
    assert_eq!(preset("minimax").unwrap().url, "https://api.minimax.io/v1");
    assert_eq!(preset("custom").unwrap().url, "");
    assert!(preset("nope").is_none());
    assert_eq!(preset_names().len(), 6);
}

#[test]
fn names_are_checked_and_lowercased() {
    assert_eq!(check_name(" MyGpu ").unwrap(), "mygpu");
    assert!(check_name("").is_err());
    assert!(check_name("1gpu").is_err());
    assert!(check_name("a b").is_err());
    assert!(check_name("local").is_err());
    assert!(check_name("LOCAL").is_err());
    assert!(check_name(&"a".repeat(56)).is_ok());
    assert!(check_name(&"a".repeat(57)).is_err());
    assert_eq!(entry_name("MyGpu"), "agent-mygpu");
    assert!(entry_name(&"a".repeat(56)).len() <= 64);
    assert_eq!(entry_var("agent-mygpu"), "AGENT_MYGPU_TOKEN");
}

#[test]
fn the_registry_round_trips_with_private_mode_and_no_leftover_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    assert_eq!(Registry::load(&path).unwrap(), Registry::default());
    let mut registry = Registry::default();
    let mut row = Saved::new("Gpu", "custom", "https://gpu.example/v1");
    row.entry = Some("agent-gpu".into());
    row.owned = true;
    registry.upsert(row);
    registry.upsert(Saved::new("ollama", "ollama", "http://localhost:11434/v1"));
    registry.save(&path).unwrap();
    let back = Registry::load(&path).unwrap();
    assert_eq!(back, registry);
    assert_eq!(back.endpoints[0].name, "gpu");
    assert!(back.get("GPU").is_some());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec![FILE.to_string()]);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"version\": 1") && text.contains("\"owned\": true"));
}

#[test]
fn upsert_replaces_by_name_and_remove_returns_the_row() {
    let mut registry = Registry::default();
    registry.upsert(Saved::new("a", "custom", "https://a.example/v1"));
    let mut again = Saved::new("A", "custom", "https://b.example/v1");
    again.models = (0..80).map(|i| format!("m{i}")).collect();
    registry.upsert(again);
    assert_eq!(registry.endpoints.len(), 1);
    assert_eq!(registry.get("a").unwrap().url, "https://b.example/v1");
    assert_eq!(registry.get("a").unwrap().models.len(), MAX_MODELS);
    assert!(registry.remove("A").is_some());
    assert!(registry.remove("a").is_none());
    assert!(registry.endpoints.is_empty());
}

#[test]
fn a_damaged_or_unreadable_file_is_an_error_and_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    std::fs::write(&path, "{not json").unwrap();
    let err = Registry::load(&path).unwrap_err();
    assert!(err.contains("damaged"), "{err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{not json");
    std::fs::write(&path, "{\"version\":9,\"endpoints\":[]}").unwrap();
    assert!(Registry::load(&path).unwrap_err().contains("newer"));
    let folder = dir.path().join("sub");
    std::fs::create_dir(&folder).unwrap();
    assert!(Registry::load(&folder)
        .unwrap_err()
        .contains("can't be read"));
}

#[test]
fn a_row_never_carries_a_key() {
    let mut row = Saved::new("gpu", "custom", "https://gpu.example/v1");
    row.entry = Some("agent-gpu".into());
    let json = serde_json::to_string(&row).unwrap();
    for word in ["key", "secret", "token", "apiKey"] {
        assert!(!json
            .to_lowercase()
            .contains(&format!("\"{}\"", word.to_lowercase())));
    }
    assert!(json.contains("\"entry\":\"agent-gpu\""));
    assert_eq!(row.host(), "gpu.example");
    assert!(!row.keyless());
}

#[test]
fn a_test_reports_models_tools_and_context() {
    let provider = Fake {
        models: Ok(vec![entry("big", Some(65536)), entry("small", None)]),
        answer: Ok(calling()),
    };
    let report = test(&provider, None, &cancel());
    assert!(report.probe.ok && report.probe.reachable);
    assert_eq!(report.probe.model.as_deref(), Some("big"));
    assert_eq!(report.probe.tools.as_deref(), Some("native"));
    assert_eq!(report.probe.context, Some(65536));
    assert_eq!(report.models, vec!["big".to_string(), "small".to_string()]);
    let named = test(&provider, Some("small"), &cancel());
    assert_eq!(named.probe.model.as_deref(), Some("small"));
}

#[test]
fn a_model_that_does_not_call_the_tool_is_reachable_with_tools_off() {
    let provider = Fake {
        models: Ok(vec![entry("m", None)]),
        answer: Ok(Completion {
            text: "pong".into(),
            ..Completion::default()
        }),
    };
    let report = test(&provider, None, &cancel());
    assert!(report.probe.ok);
    assert_eq!(report.probe.tools.as_deref(), Some("off"));
    assert!(report.probe.error.is_some());
}

#[test]
fn an_unreachable_endpoint_says_so() {
    let provider = Fake {
        models: Err(ProviderError::Network("connection refused".into())),
        answer: Ok(calling()),
    };
    let report = test(&provider, None, &cancel());
    assert!(!report.probe.ok && !report.probe.reachable);
    assert_eq!(report.probe.error.as_deref(), Some("connection refused"));
    assert!(report.models.is_empty());
}

#[test]
fn an_endpoint_with_no_models_asks_for_a_model_name() {
    let provider = Fake {
        models: Ok(Vec::new()),
        answer: Ok(calling()),
    };
    let report = test(&provider, None, &cancel());
    assert!(!report.probe.ok && report.probe.reachable);
    assert!(report.probe.error.unwrap().contains("--model"));
    let named = test(&provider, Some("x"), &cancel());
    assert!(named.probe.ok);
}

#[test]
fn a_failing_probe_is_kept_in_the_report() {
    let provider = Fake {
        models: Ok(vec![entry("m", None)]),
        answer: Err(ProviderError::Status {
            code: 401,
            message: "bad key".into(),
        }),
    };
    let report = test(&provider, None, &cancel());
    assert!(!report.probe.ok && report.probe.reachable);
    assert_eq!(report.probe.error.as_deref(), Some("bad key"));
    assert_eq!(report.probe.model.as_deref(), Some("m"));
}
