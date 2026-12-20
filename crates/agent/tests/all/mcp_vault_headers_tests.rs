use notchling_agent::mcp::cache;
use notchling_agent::mcp::client::ToolDef;
use notchling_agent::mcp::config::{Server, Wire};
use notchling_agent::mcp::host::{Host, Options};
use notchling_agent::mcp::vault::{Used, Vault};
use notchling_agent::tools::{ToolContext, ToolSource};
use notchling_engine::providers::http_stream::ScriptedStream;
use notchling_engine::vault::{Kind, VaultEntry};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

struct Counting {
    uses: Arc<AtomicUsize>,
    fail: bool,
}

impl Vault for Counting {
    fn entries(&self, _names: &[String]) -> Result<Vec<VaultEntry>, String> {
        Ok(vec![VaultEntry::new("web", Kind::Token)])
    }

    fn values(
        &self,
        _names: &[String],
        _command: &str,
        _folder: &Path,
        _limit: Duration,
        _cancel: &AtomicBool,
    ) -> Result<Used, String> {
        self.uses.fetch_add(1, Ordering::SeqCst);
        if self.fail {
            return Err("the approval timed out".into());
        }
        Ok(Used {
            env: [("WEB_TOKEN".to_string(), "tok-from-vault-123".to_string())].into(),
            hide: Vec::new(),
        })
    }
}

fn run(fail: bool) -> usize {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let mut s = Server::http("web", "https://m.test/x");
    s.start_secs = 2;
    if let Wire::Http { headers, .. } = &mut s.wire {
        headers.insert("Authorization".into(), "Bearer ${vault:web}".into());
    }
    let tools = vec![ToolDef {
        name: "look".into(),
        description: "d".into(),
        schema: json!({"type": "object"}),
        read_only: true,
    }];
    cache::write(home.path(), &s.hash(), &tools);
    let uses = Arc::new(AtomicUsize::new(0));
    let opts = Options {
        home: home.path().to_path_buf(),
        cwd: cwd.path().to_path_buf(),
        roots: vec![cwd.path().to_path_buf()],
        http: Arc::new(ScriptedStream::new()),
        secret_program: "/nonexistent/notchling".into(),
        base_env: BTreeMap::new(),
        cancel: Arc::new(AtomicBool::new(false)),
        vault: Some(Arc::new(Counting {
            uses: Arc::clone(&uses),
            fail,
        })),
    };
    let host = Host::open(vec![s], opts);
    let tool = host.get("mcp__web__look").unwrap();
    let ctx = ToolContext::new(cwd.path().to_path_buf(), Arc::new(AtomicBool::new(false)));
    for _ in 0..3 {
        let out = tool.run(&json!({}), &ctx);
        assert!(out.is_error);
        assert!(
            !out.content.contains("tok-from-vault-123"),
            "{}",
            out.content
        );
    }
    uses.load(Ordering::SeqCst)
}

#[test]
fn a_failed_vault_read_is_remembered_so_each_call_does_not_raise_a_new_approval() {
    assert_eq!(run(true), 1);
}

#[test]
fn resolved_headers_are_kept_for_the_run_across_reconnects() {
    assert_eq!(run(false), 1);
}
