use super::*;
use notchling_agent::endpoints::Saved;
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream};
use serde_json::json;
use serde_json::Value;
use std::sync::Mutex;

const SOURCE: &str = "#[test]\nfn issue_9() {\n    assert_eq!(1, 2);\n}\n";

fn data_with(endpoints: &[Saved], default: Option<&str>) -> tempfile::TempDir {
    let data = tempfile::tempdir().unwrap();
    let registry = Registry {
        version: notchling_agent::endpoints::VERSION,
        endpoints: endpoints.to_vec(),
    };
    std::fs::write(
        data.path().join(FILE),
        serde_json::to_string(&registry).unwrap(),
    )
    .unwrap();
    if let Some(name) = default {
        let mut settings =
            notchling_engine::settings::Settings::open(&data.path().join("settings.json")).unwrap();
        settings
            .set(notchling_agent::defaults::ENDPOINT_KEY, json!(name))
            .unwrap();
    }
    data
}

fn lab(models: &[&str]) -> Saved {
    let mut saved = Saved::new("lab", "custom", "http://127.0.0.1:11434/v1");
    saved.models = models.iter().map(|m| m.to_string()).collect();
    saved
}

fn ready_data() -> tempfile::TempDir {
    data_with(&[lab(&["model-a"])], Some("lab"))
}

fn result(text: &str, stop: &str, denied: u64) -> String {
    json!({"text": text, "stop": stop, "denied": denied, "toolsOff": true}).to_string()
}

struct Fake {
    seen: Mutex<Vec<Vec<String>>>,
    code: i32,
    out: String,
}

impl Fake {
    fn new(code: i32, out: String) -> Arc<Fake> {
        Arc::new(Fake {
            seen: Mutex::new(Vec::new()),
            code,
            out,
        })
    }
}

impl AgentRun for Fake {
    fn run(&self, args: &[String], _private: &Path, _cancel: Arc<AtomicBool>) -> (i32, String) {
        self.seen.lock().unwrap().push(args.to_vec());
        (self.code, self.out.clone())
    }
}

fn write_with(data: &Path, run: Arc<dyn AgentRun>, dir: &Path) -> Result<(), ReproError> {
    AgentWriter::new(data.to_path_buf(), run).write(
        dir,
        "issue_9",
        "brief",
        Duration::from_secs(30),
        &CancelToken::new(),
    )
}

fn crate_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    dir
}

#[test]
fn the_writer_is_enforced_only_when_a_default_endpoint_with_a_model_is_saved() {
    let run = Fake::new(0, String::new());
    let writer =
        |data: &tempfile::TempDir| AgentWriter::new(data.path().to_path_buf(), run.clone());
    assert!(writer(&ready_data()).enforced());
    assert!(!writer(&data_with(&[], None)).enforced());
    assert!(!writer(&data_with(&[lab(&["m"])], None)).enforced());
    assert!(!writer(&data_with(&[lab(&[])], Some("lab"))).enforced());
    assert!(!writer(&data_with(&[lab(&["m"])], Some("gone"))).enforced());
}

#[test]
fn the_pick_is_the_default_endpoint_and_its_first_model() {
    let data = data_with(&[lab(&["model-a", "model-b"])], Some("LAB"));
    assert_eq!(
        pick_of(data.path()),
        Some(Pick {
            endpoint: "lab".into(),
            model: "model-a".into()
        })
    );
}

#[test]
fn the_agent_is_started_with_tools_off_plan_mode_no_network_and_a_private_home() {
    let pick = Pick {
        endpoint: "lab".into(),
        model: "m".into(),
    };
    let args = agent_args(
        &pick,
        Path::new("/p/empty"),
        Path::new("/p/agent"),
        "the brief",
        Duration::from_secs(90),
    );
    let at = |flag: &str| args.iter().position(|a| a == flag).unwrap();
    assert_eq!(args[0], "/p/empty");
    assert_eq!(args[at("--tools") + 1], "off");
    assert_eq!(args[at("--mode") + 1], "plan");
    assert_eq!(args[at("--home") + 1], "/p/agent");
    assert_eq!(args[at("-p") + 1], "the brief");
    assert_eq!(args[at("--timeout") + 1], "90");
    for flag in [
        "--network",
        "--no-sandbox",
        "--trust",
        "--allow",
        "--add-dir",
    ] {
        assert!(!args.iter().any(|a| a == flag), "{flag}");
    }
    assert!(args.iter().any(|a| a == "--no-mcp"));
    assert!(args.iter().any(|a| a == "--no-instructions"));
    assert!(args.iter().any(|a| a == "--isolated"));
}

#[test]
fn only_a_finished_clean_answer_is_taken_and_a_fence_is_removed() {
    assert_eq!(
        reply_of(&result("{\"source\":\"x\"}", "done", 0)).unwrap(),
        "{\"source\":\"x\"}"
    );
    assert_eq!(
        reply_of(&result("```json\n{\"source\":\"x\"}\n```", "done", 0)).unwrap(),
        "{\"source\":\"x\"}"
    );
    for bad in [
        result("x", "error", 0),
        result("x", "budget", 0),
        result("x", "done", 1),
        json!({"text": "x", "stop": "done", "denied": 0, "error": "boom"}).to_string(),
        "not json".to_string(),
        String::new(),
    ] {
        assert_eq!(reply_of(&bad), Err(ReproError::Failed), "{bad}");
    }
}

#[test]
fn the_test_the_agent_answers_with_is_installed_in_the_tree() {
    let data = ready_data();
    let dir = crate_dir();
    let reply = json!({"source": SOURCE}).to_string();
    let run = Fake::new(0, result(&reply, "done", 0));
    write_with(data.path(), run.clone(), dir.path()).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("tests/issue_9.rs")).unwrap(),
        SOURCE
    );
    let seen = run.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].iter().any(|a| a == "model-a"));
}

#[test]
fn nothing_is_written_when_the_agent_fails_or_no_endpoint_is_saved() {
    let dir = crate_dir();
    let reply = json!({"source": SOURCE}).to_string();
    let ok = result(&reply, "done", 0);
    assert_eq!(
        write_with(ready_data().path(), Fake::new(2, ok.clone()), dir.path()),
        Err(ReproError::Failed)
    );
    assert_eq!(
        write_with(
            ready_data().path(),
            Fake::new(0, result(&reply, "done", 1)),
            dir.path()
        ),
        Err(ReproError::Failed)
    );
    let run = Fake::new(0, ok);
    assert_eq!(
        write_with(data_with(&[], None).path(), run.clone(), dir.path()),
        Err(ReproError::Unavailable)
    );
    assert!(run.seen.lock().unwrap().is_empty());
    assert!(!dir.path().join("tests").exists());
}

fn sse(chunks: &[Value]) -> String {
    let mut out = String::new();
    for chunk in chunks {
        out.push_str(&format!("data: {chunk}\n\n"));
    }
    out.push_str("data: [DONE]\n\n");
    out
}

fn text_answer(text: &str) -> ScriptedAnswer {
    ScriptedAnswer::new(
        200,
        &sse(&[
            json!({"choices": [{"index": 0, "delta": {"content": text}}]}),
            json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
        ]),
    )
}

fn call_answer(name: &str, args: &str) -> ScriptedAnswer {
    let call = |function: Value| json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": "c1", "type": "function", "function": function}]}}]});
    ScriptedAnswer::new(
        200,
        &sse(&[
            call(json!({"name": name, "arguments": args})),
            json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}),
        ]),
    )
}

#[test]
fn a_tool_call_the_model_sends_anyway_changes_nothing_and_the_answer_is_still_installed() {
    let data = ready_data();
    let dir = crate_dir();
    let outside = tempfile::tempdir().unwrap();
    let marker = outside.path().join("marker");
    let stream = Arc::new(ScriptedStream::new());
    let call = json!({"file_path": marker.to_string_lossy(), "content": "x"}).to_string();
    stream.push(Ok(call_answer("Write", &call)));
    stream.push(Ok(text_answer(&json!({"source": SOURCE}).to_string())));
    let run = Arc::new(InProcess::new(
        data.path().to_path_buf(),
        data.path().join("no.sock"),
        stream.clone(),
    ));
    write_with(data.path(), run, dir.path()).unwrap();
    assert!(!marker.exists());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("tests/issue_9.rs")).unwrap(),
        SOURCE
    );
    let requests = stream.requests();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        let body: Value = serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
        assert!(body.get("tools").is_none());
        assert_eq!(body["model"], "model-a");
        assert!(request.url.contains("127.0.0.1"), "{}", request.url);
    }
}

#[test]
fn an_answer_cut_by_length_or_by_the_stream_is_never_installed() {
    let cut_by_length = || {
        ScriptedAnswer::new(
            200,
            &sse(&[
                json!({"choices": [{"index": 0, "delta": {"content": json!({"source": SOURCE}).to_string()}}]}),
                json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "length"}]}),
            ]),
        )
    };
    let cut_by_stream = || {
        ScriptedAnswer::new(
            200,
            &format!(
                "data: {}\n\n",
                json!({"choices": [{"index": 0, "delta": {"content": json!({"source": SOURCE}).to_string()}}]})
            ),
        )
    };
    for answer in [cut_by_length(), cut_by_stream()] {
        let data = ready_data();
        let dir = crate_dir();
        let stream = Arc::new(ScriptedStream::new());
        stream.push(Ok(answer));
        let run = Arc::new(InProcess::new(
            data.path().to_path_buf(),
            data.path().join("no.sock"),
            stream.clone(),
        ));
        assert!(write_with(data.path(), run, dir.path()).is_err());
        assert!(!dir.path().join("tests/issue_9.rs").exists());
    }
}

#[test]
fn the_agent_writer_is_off_when_delegating_to_notchling_agent_is_off() {
    let data = ready_data();
    let writer = AgentWriter::new(data.path().to_path_buf(), Fake::new(0, String::new()));
    assert!(writer.enforced());
    notchling_engine::settings::Settings::open(&data.path().join("settings.json"))
        .unwrap()
        .set("delegateAgent", json!(false))
        .unwrap();
    assert!(!writer.enforced());
    let dir = crate_dir();
    let run = Fake::new(0, result(&json!({"source": SOURCE}).to_string(), "done", 0));
    assert_eq!(
        write_with(data.path(), run.clone(), dir.path()),
        Err(ReproError::Unavailable)
    );
    assert!(run.seen.lock().unwrap().is_empty());
}
