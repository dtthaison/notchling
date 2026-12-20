#![cfg(unix)]

use notchling_agent::mcp::config::{Server, Wire};
use notchling_agent::mcp::host::{Host, Options};
use notchling_agent::mcp::vault::{Used, Vault};
use notchling_agent::tools::{ToolContext, ToolOutput, ToolSource};
use notchling_engine::providers::http_stream::ScriptedStream;
use notchling_engine::vault::{list, Kind, VaultEntry, VaultValue};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

const FAKE_MCP: &str = env!("CARGO_BIN_EXE_notchling-fake-mcp");
const FAKE_SECRET: &str = env!("CARGO_BIN_EXE_notchling-fake-secret");
const SECRET: &str = "s3cr3t-Value-For-Runner-0042";

struct Entries(Vec<VaultEntry>);

impl Vault for Entries {
    fn entries(&self, _names: &[String]) -> Result<Vec<VaultEntry>, String> {
        Ok(self.0.clone())
    }

    fn values(
        &self,
        _names: &[String],
        _command: &str,
        _folder: &Path,
        _limit: Duration,
        _cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Used, String> {
        Err("not used".into())
    }
}

fn entry() -> VaultEntry {
    let mut e = VaultEntry::new("gh", Kind::Token);
    e.secret_var = "GH_RUNNER_SECRET".into();
    e
}

fn fake_store(home: &Path) {
    let value = VaultValue {
        username: String::new(),
        secret: SECRET.into(),
    };
    let (env, hide) = list::environment(&[(entry(), value)]);
    assert!(!hide.is_empty());
    std::fs::write(
        home.join("fake-vault.json"),
        json!({"env": env, "hide": hide}).to_string(),
    )
    .unwrap();
}

fn open(home: &Path, cwd: &Path) -> Arc<Host> {
    let mut server = Server::stdio("gh", FAKE_MCP, &[]);
    server.start_secs = 10;
    server.call_secs = 10;
    if let Wire::Stdio { env, .. } = &mut server.wire {
        env.insert("GH".into(), "${vault:gh}".into());
        env.insert("MODE".into(), "fast".into());
    }
    let base: BTreeMap<String, String> = [
        ("PATH".to_string(), "/usr/bin:/bin".to_string()),
        ("HOME".to_string(), home.display().to_string()),
    ]
    .into();
    Host::open(
        vec![server],
        Options {
            home: home.to_path_buf(),
            cwd: cwd.to_path_buf(),
            roots: vec![cwd.to_path_buf()],
            http: Arc::new(ScriptedStream::new()),
            secret_program: FAKE_SECRET.into(),
            base_env: base,
            cancel: Arc::new(AtomicBool::new(false)),
            vault: Some(Arc::new(Entries(vec![entry()]))),
        },
    )
}

fn call(host: &Arc<Host>, name: &str, input: Value, cwd: &Path) -> ToolOutput {
    let tool = host.get(name).unwrap_or_else(|| panic!("no tool {name}"));
    let ctx = ToolContext::new(cwd.to_path_buf(), Arc::new(AtomicBool::new(false)));
    tool.run(&input, &ctx)
}

#[test]
fn a_server_under_the_real_vault_runner_answers_initialize_and_tools_list_promptly() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    fake_store(home.path());
    let started = Instant::now();
    let host = open(home.path(), cwd.path());
    let notes = host.take_notes();
    assert!(notes.is_empty(), "{notes:?}");
    let names: Vec<String> = host.specs().into_iter().map(|s| s.name).collect();
    assert!(names.contains(&"mcp__gh__env".to_string()), "{names:?}");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the runner held the answers back for {:?}",
        started.elapsed()
    );
    let out = call(&host, "mcp__gh__echo", json!({"text": "first"}), cwd.path());
    assert!(out.content.ends_with("first"), "{}", out.content);
    let out = call(
        &host,
        "mcp__gh__echo",
        json!({"text": "second"}),
        cwd.path(),
    );
    assert!(out.content.ends_with("second"), "{}", out.content);
    host.shutdown();
}

#[test]
fn a_secret_the_server_echoes_is_masked_by_the_runner_without_breaking_the_frame() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    fake_store(home.path());
    let host = open(home.path(), cwd.path());
    let out = call(&host, "mcp__gh__env", json!({"text": "GH"}), cwd.path());
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.ends_with("[secret:gh]"), "{}", out.content);
    assert!(!out.content.contains(SECRET));
    let swept = call(
        &host,
        "mcp__gh__env",
        json!({"text": "GH_RUNNER_SECRET"}),
        cwd.path(),
    );
    assert!(swept.content.ends_with("unset"), "{}", swept.content);
    let mode = call(&host, "mcp__gh__env", json!({"text": "MODE"}), cwd.path());
    assert!(mode.content.ends_with("fast"), "{}", mode.content);
    let after = call(&host, "mcp__gh__echo", json!({"text": "still"}), cwd.path());
    assert!(after.content.ends_with("still"), "{}", after.content);
    host.shutdown();
}
