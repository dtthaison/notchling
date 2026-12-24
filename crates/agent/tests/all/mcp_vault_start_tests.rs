#![cfg(unix)]

use notchling_agent::mcp::config::{Server, Wire};
use notchling_agent::mcp::host::{Host, Options};
use notchling_agent::mcp::vault::{Used, Vault};
use notchling_engine::providers::http_stream::ScriptedStream;
use notchling_engine::vault::{list, Kind, VaultEntry, VaultValue};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::Arc;
use std::time::Duration;

const FAKE_SECRET: &str = env!("CARGO_BIN_EXE_notchling-fake-secret");
const DEADLINE: Duration = Duration::from_secs(20);

struct Entries;

impl Vault for Entries {
    fn entries(&self, _names: &[String]) -> Result<Vec<VaultEntry>, String> {
        Ok(vec![entry()])
    }

    fn values(
        &self,
        _names: &[String],
        _command: &str,
        _folder: &Path,
        _limit: Duration,
        _cancel: &AtomicBool,
    ) -> Result<Used, String> {
        Err("not used".into())
    }
}

fn entry() -> VaultEntry {
    let mut e = VaultEntry::new("gh", Kind::Token);
    e.secret_var = "GH_START_SECRET".into();
    e
}

#[test]
fn a_hung_vault_server_is_given_up_after_its_start_limit_once_its_command_runs() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let value = VaultValue {
        username: String::new(),
        secret: "s3cr3t-Value-For-Start-0042".into(),
    };
    let (env, hide) = list::environment(&[(entry(), value)]);
    std::fs::write(
        home.path().join("fake-vault.json"),
        json!({"env": env, "hide": hide}).to_string(),
    )
    .unwrap();
    let mut server = Server::stdio(
        "gh",
        "/bin/sh",
        &["-c".into(), "echo last-words >&2; exec sleep 30".into()],
    );
    server.start_secs = 1;
    if let Wire::Stdio { env, .. } = &mut server.wire {
        env.insert("GH".into(), "${vault:gh}".into());
    }
    let base: BTreeMap<String, String> = [
        ("PATH".to_string(), "/usr/bin:/bin".to_string()),
        ("HOME".to_string(), home.path().display().to_string()),
    ]
    .into();
    let cancel = Arc::new(AtomicBool::new(false));
    let options = Options {
        home: home.path().to_path_buf(),
        cwd: cwd.path().to_path_buf(),
        roots: vec![cwd.path().to_path_buf()],
        http: Arc::new(ScriptedStream::new()),
        secret_program: FAKE_SECRET.into(),
        base_env: base,
        cancel: cancel.clone(),
        vault: Some(Arc::new(Entries)),
    };
    let (done, told) = sync_channel(1);
    std::thread::spawn(move || {
        let host = Host::open(vec![server], options);
        let _ = done.send(host.take_notes().join("\n"));
        host.shutdown();
    });
    let notes = told.recv_timeout(DEADLINE);
    cancel.store(true, Ordering::SeqCst);
    let notes = notes.expect("the start limit never ran out");
    assert!(notes.contains("didn't start"), "{notes}");
    assert!(!notes.contains("mcp-started"), "{notes}");
}
