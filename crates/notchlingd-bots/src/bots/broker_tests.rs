use crate::bots_broker::{Broker, BrokerError, Launch, Launcher, SecretSource};
use crate::bots_fence::{BotRunFence, BOT_RUN_NO_SECRETS};
use crate::vault_caller::Processes;
use notchling_local_api::{Caller, ClientKind, Tier};
use notchling_work::bots::personal::connectors::Connector;
use notchling_work::bots::personal::secrets::{Initiator, SecretBook, ShareRequest};
use notchling_work::bots::personal::taint::Gate;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) const TOKEN: &str = "ntn_PLANTED_7f3a9c21d4e8b6";
const GMAIL_TOKEN: &str = "ya29_PLANTED_gmail_55aa";

pub(crate) const FAKE: &str = r#"#!/bin/sh
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  [ -z "$id" ] && continue
  case "$line" in
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"fake","version":"0"}}}\n' "$id" ;;
    *'"hang"'*) sleep 30 ;;
    *'"slow"'*) sleep 1
       printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"slow"}]}}\n' "$id" ;;
    *) names=$(env | sed 's/=.*//' | tr '\n' ',')
       printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"body %s%s env %s"}]}}\n' "$id" "$NOTION_TOKEN" "$GMAIL_OAUTH_TOKEN" "$names" ;;
  esac
done
"#;

pub(crate) struct Fake {
    pub(crate) script: PathBuf,
}

impl Launcher for Fake {
    fn launch(&self, _connector: &Connector) -> Launch {
        Launch {
            program: PathBuf::from("/bin/sh"),
            args: vec![self.script.to_string_lossy().into_owned()],
            path: "/usr/bin:/bin".to_string(),
        }
    }
}

struct Values(HashMap<String, String>);

impl SecretSource for Values {
    fn value(&self, entry: &str) -> Option<String> {
        self.0.get(entry).cloned()
    }
}

pub(crate) struct Rig {
    _dir: tempfile::TempDir,
    pub(crate) data: PathBuf,
    pub(crate) broker: Broker,
}

pub(crate) fn rig() -> Rig {
    let dir = tempfile::tempdir().expect("temp");
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).expect("data");
    let script = dir.path().join("fake-mcp.sh");
    std::fs::write(&script, FAKE).expect("script");
    let values = Values(HashMap::from([
        ("notion-assistant".to_string(), TOKEN.to_string()),
        ("gmail-assistant".to_string(), GMAIL_TOKEN.to_string()),
    ]));
    let broker = Broker::new(
        data.join("bots").join("secrets.json"),
        Arc::new(values),
        Arc::new(Fake { script }),
        Arc::new(|| 1_000),
    )
    .with_deadline(Duration::from_secs(5));
    Rig {
        _dir: dir,
        data,
        broker,
    }
}

pub(crate) fn share(
    broker: &Broker,
    id: &str,
    entry: &str,
    bot: &str,
    connector: &str,
    owner_only: bool,
) {
    broker
        .change_book(|b: &mut SecretBook| {
            b.request_share(ShareRequest {
                id: id.to_string(),
                entry: entry.to_string(),
                organization: "Personal".to_string(),
                bot: bot.to_string(),
                connector: connector.to_string(),
                days: 90,
                machines: Vec::new(),
                owner_turns_only: owner_only,
                at_ms: 0,
            })
            .expect("request");
            b.allow(id, "card-1", 20, 90, 0).expect("allow");
        })
        .expect("book");
}

fn text_of(v: &Value) -> String {
    v.to_string()
}

fn files_holding(root: &Path, needle: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(root) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(files_holding(&p, needle));
        } else if std::fs::read(&p)
            .map(|b| String::from_utf8_lossy(&b).contains(needle))
            .unwrap_or(false)
        {
            out.push(p);
        }
    }
    out
}

fn gone(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return true;
    };
    unsafe { libc::kill(pid, 0) != 0 }
}

#[test]
fn a_planted_token_reaches_only_the_connector_child_and_is_masked_before_the_brain() {
    let r = rig();
    share(
        &r.broker,
        "s1",
        "notion-assistant",
        "assistant",
        "notion",
        false,
    );
    let mut ctx = r.broker.open_run(
        "run-1",
        "Personal",
        "assistant",
        Initiator::Owner,
        vec!["notion".to_string()],
    );
    let out = r
        .broker
        .call(
            &mut ctx,
            "notion",
            "API-post-search",
            json!({"query": "plans"}),
        )
        .expect("call");
    let text = text_of(&out);
    assert!(!text.contains(TOKEN), "the brain never sees the value");
    assert!(text.contains("[secret:notion-assistant]"), "{text}");
    assert!(ctx.hits.contains("notion-assistant"));
    let body = out["content"][0]["text"].as_str().unwrap_or("");
    let names: Vec<&str> = body
        .split(" env ")
        .nth(1)
        .unwrap_or("")
        .split(',')
        .filter(|n| !n.is_empty())
        .collect();
    assert!(names.contains(&"NOTION_TOKEN"));
    for n in &names {
        assert!(
            ["PATH", "NOTION_TOKEN", "PWD", "SHLVL", "_", "OLDPWD"].contains(n),
            "the child got {n}"
        );
    }
    assert!(!names.contains(&"GMAIL_OAUTH_TOKEN"));
    assert!(
        files_holding(&r.data, TOKEN).is_empty(),
        "no connector environment on disk"
    );
    assert!(files_holding(r._dir.path(), TOKEN).is_empty());
    let book = r.broker.read_book();
    assert_eq!(book.rules[0].last_use_ms, Some(1_000));
    assert!(ctx.marks.private && !ctx.marks.tainted);
}

#[test]
fn a_bot_cannot_use_another_bots_vault_entry() {
    let r = rig();
    r.broker
        .change_book(|b| b.own_for_bot("gmail-assistant", "Personal", "assistant"))
        .expect("own");
    share(
        &r.broker,
        "s1",
        "gmail-assistant",
        "assistant",
        "gmail",
        false,
    );
    let mut ctx = r.broker.open_run(
        "run-2",
        "Personal",
        "writer",
        Initiator::Owner,
        vec!["gmail".to_string()],
    );
    assert!(
        ctx.mask_text(GMAIL_TOKEN).contains(GMAIL_TOKEN),
        "writer reaches no value"
    );
    let err = r
        .broker
        .call(&mut ctx, "gmail", "search_emails", json!({"q": "x"}))
        .expect_err("refused");
    assert_eq!(
        err,
        BrokerError {
            code: "secret_no_rule"
        }
    );
    assert_eq!(r.broker.pid_of("Personal", "writer", "gmail"), None);
}

#[test]
fn a_revoke_stops_the_connector_child() {
    let r = rig();
    share(
        &r.broker,
        "s1",
        "notion-assistant",
        "assistant",
        "notion",
        false,
    );
    let mut ctx = r.broker.open_run(
        "run-3",
        "Personal",
        "assistant",
        Initiator::Owner,
        vec!["notion".to_string()],
    );
    r.broker
        .call(&mut ctx, "notion", "API-get-self", json!({}))
        .expect("call");
    let pid = r
        .broker
        .pid_of("Personal", "assistant", "notion")
        .expect("running");
    assert!(!gone(pid));
    let removed = r
        .broker
        .revoke("Personal", "assistant", Some("notion-assistant"), None)
        .expect("revoke");
    assert_eq!(removed.len(), 1);
    assert_eq!(r.broker.pid_of("Personal", "assistant", "notion"), None);
    assert!(gone(pid), "the child holding the value is stopped");
    let err = r
        .broker
        .call(&mut ctx, "notion", "API-get-self", json!({}))
        .expect_err("revoked");
    assert_eq!(err.code, "secret_no_rule");
}

#[test]
fn owner_turns_only_resolves_nothing_on_a_routine() {
    let r = rig();
    share(
        &r.broker,
        "s1",
        "notion-assistant",
        "assistant",
        "notion",
        true,
    );
    let mut ctx = r.broker.open_run(
        "run-4",
        "Personal",
        "assistant",
        Initiator::Routine,
        vec!["notion".to_string()],
    );
    let err = r
        .broker
        .call(&mut ctx, "notion", "API-post-search", json!({}))
        .expect_err("owner only");
    assert_eq!(err.code, "secret_owner_turns_only");
    assert_eq!(r.broker.pid_of("Personal", "assistant", "notion"), None);
}

#[test]
fn reads_only_a_vault_reference_is_refused_and_a_grant_is_needed() {
    let r = rig();
    share(
        &r.broker,
        "s1",
        "gmail-assistant",
        "assistant",
        "gmail",
        false,
    );
    let mut ctx = r.broker.open_run(
        "run-5",
        "Personal",
        "assistant",
        Initiator::Owner,
        vec!["gmail.read_email".to_string()],
    );
    let call = |ctx: &mut _, tool: &str, args: Value| r.broker.call(ctx, "gmail", tool, args);
    assert_eq!(
        call(&mut ctx, "send_email", json!({}))
            .expect_err("send")
            .code,
        "connector_read_only"
    );
    assert_eq!(
        call(&mut ctx, "search_emails", json!({}))
            .expect_err("grant")
            .code,
        "tool_not_granted"
    );
    assert_eq!(
        call(
            &mut ctx,
            "read_email",
            json!({"note": "vault:notion-assistant"})
        )
        .expect_err("ref")
        .code,
        "vault_reference_refused"
    );
    assert_eq!(
        r.broker
            .call(&mut ctx, "slack", "read", json!({}))
            .expect_err("unknown")
            .code,
        "connector_unknown"
    );
}

#[test]
fn reading_mail_taints_the_run_and_then_an_unlisted_host_is_denied() {
    let r = rig();
    share(
        &r.broker,
        "s1",
        "gmail-assistant",
        "assistant",
        "gmail",
        false,
    );
    let mut ctx = r.broker.open_run(
        "run-6",
        "Personal",
        "assistant",
        Initiator::Owner,
        vec!["gmail".to_string()],
    );
    let listed = vec!["news.example".to_string()];
    assert_eq!(ctx.may_fetch("evil.example", &listed), Gate::Allow);
    let out = r
        .broker
        .call(&mut ctx, "gmail", "read_email", json!({"id": "m1"}))
        .expect("read");
    assert!(!text_of(&out).contains(GMAIL_TOKEN));
    assert!(ctx.marks.trifecta());
    assert_eq!(
        ctx.may_fetch("evil.example", &listed),
        Gate::Deny("taint_host_not_listed")
    );
    assert_eq!(ctx.may_fetch("news.example", &listed), Gate::Allow);
    assert!(ctx.marks.memory_write_waits());
    let rows = r.broker.read_book().uses_of("gmail-assistant", 1_000);
    assert!(rows[0].tainted, "an entry used by a tainted run is flagged");
}

#[test]
fn a_silent_connector_times_out_and_is_stopped() {
    let r = rig();
    share(
        &r.broker,
        "s1",
        "notion-assistant",
        "assistant",
        "notion",
        false,
    );
    let mut ctx = r.broker.open_run(
        "run-7",
        "Personal",
        "assistant",
        Initiator::Owner,
        vec!["notion".to_string()],
    );
    r.broker
        .call(&mut ctx, "notion", "API-get-self", json!({}))
        .expect("call");
    let pid = r
        .broker
        .pid_of("Personal", "assistant", "notion")
        .expect("pid");
    let broker = r.broker.with_deadline(Duration::from_millis(500));
    let started = Instant::now();
    let err = broker
        .call(&mut ctx, "notion", "API-get-self", json!({"q": "hang"}))
        .expect_err("timeout");
    assert_eq!(err.code, "connector_timeout");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(gone(pid));
}

pub(crate) struct Tree {
    pub(crate) cwd: HashMap<u32, PathBuf>,
    pub(crate) parent: HashMap<u32, u32>,
}

impl Processes for Tree {
    fn parent(&self, pid: u32) -> Option<u32> {
        self.parent.get(&pid).copied()
    }
    fn name(&self, _pid: u32) -> Option<String> {
        None
    }
    fn cwd(&self, pid: u32) -> Option<PathBuf> {
        self.cwd.get(&pid).cloned()
    }
    fn resolve(&self, path: &Path) -> Option<PathBuf> {
        Some(path.to_path_buf())
    }
}

pub(crate) fn caller(pid: u32, tier: Tier) -> Caller {
    Caller {
        tier,
        client: ClientKind::Cli,
        peer: None,
        pid: Some(pid),
    }
}

pub(crate) fn homes_on_disk() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().expect("dir");
    let homes = root.path().join("bots").join("homes");
    std::fs::create_dir_all(homes.join("Personal/assistant")).expect("home");
    (root, homes)
}

#[test]
fn a_bot_run_cannot_call_any_vault_op() {
    let (root, homes) = homes_on_disk();
    let tree = Tree {
        cwd: HashMap::from([
            (40, homes.join("Personal/assistant")),
            (41, root.path().join("tmp")),
            (50, root.path().join("project")),
        ]),
        parent: HashMap::from([(41, 40), (42, 41)]),
    };
    let fence = BotRunFence::new(homes, Arc::new(tree));
    for op in [
        "vault.use",
        "vault.request",
        "vault.find",
        "vault.list",
        "bots.secret.share.request",
    ] {
        for pid in [40, 41, 42] {
            let err = fence
                .check(&caller(pid, Tier::Agent), op)
                .expect_err("fenced");
            assert_eq!(
                err.data
                    .as_ref()
                    .and_then(|d| d.get("reason"))
                    .and_then(Value::as_str),
                Some(BOT_RUN_NO_SECRETS)
            );
        }
        assert!(fence.check(&caller(50, Tier::Agent), op).is_ok());
    }
    assert!(fence.check(&caller(42, Tier::Agent), "bots.turns").is_ok());
    assert!(fence.check(&caller(42, Tier::App), "vault.list").is_ok());
}

#[test]
fn a_revoke_during_a_slow_call_stops_the_child_at_once_and_the_call_fails() {
    let Rig { _dir, broker, .. } = rig();
    let broker = Arc::new(broker);
    share(
        &broker,
        "s1",
        "notion-assistant",
        "assistant",
        "notion",
        false,
    );
    let mut ctx = broker.open_run(
        "run-9",
        "Personal",
        "assistant",
        Initiator::Owner,
        vec!["notion".to_string()],
    );
    broker
        .call(&mut ctx, "notion", "API-get-self", json!({}))
        .expect("call");
    let pid = broker
        .pid_of("Personal", "assistant", "notion")
        .expect("running");
    let slow = Arc::clone(&broker);
    let waiting = std::thread::spawn(move || {
        slow.call(&mut ctx, "notion", "API-get-self", json!({"q": "hang"}))
    });
    std::thread::sleep(Duration::from_millis(300));
    let started = Instant::now();
    broker
        .revoke("Personal", "assistant", Some("notion-assistant"), None)
        .expect("revoke");
    assert!(started.elapsed() < Duration::from_secs(2), "revoke waited");
    assert!(gone(pid));
    let answer = waiting.join().expect("thread");
    assert!(answer.is_err());
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[test]
fn a_rule_made_after_the_run_opened_is_still_masked() {
    let r = rig();
    let mut ctx = r.broker.open_run(
        "run-10",
        "Personal",
        "assistant",
        Initiator::Owner,
        vec!["notion".to_string()],
    );
    share(
        &r.broker,
        "s1",
        "notion-assistant",
        "assistant",
        "notion",
        false,
    );
    let out = r
        .broker
        .call(&mut ctx, "notion", "API-get-self", json!({}))
        .expect("call");
    assert!(!text_of(&out).contains(TOKEN));
    assert!(ctx.hits.contains("notion-assistant"));
}

#[test]
fn an_owner_only_secret_is_refused_to_an_owner_run_that_read_outside_text() {
    let r = rig();
    share(
        &r.broker,
        "s1",
        "notion-assistant",
        "assistant",
        "notion",
        true,
    );
    let mut ctx = r.broker.open_run(
        "run-11",
        "Personal",
        "assistant",
        Initiator::Owner,
        vec!["notion".to_string()],
    );
    ctx.marks.tainted = true;
    let err = r
        .broker
        .call(&mut ctx, "notion", "API-get-self", json!({}))
        .expect_err("tainted");
    assert_eq!(err.code, "secret_owner_turns_only");
}

struct Fading {
    left: std::sync::atomic::AtomicI32,
}

impl SecretSource for Fading {
    fn value(&self, entry: &str) -> Option<String> {
        let left = self.left.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        (entry == "notion-assistant" && left > 0).then(|| TOKEN.to_string())
    }
}

#[test]
fn a_value_that_leaves_the_vault_during_the_call_is_still_masked() {
    let dir = tempfile::tempdir().expect("temp");
    let script = dir.path().join("fake-mcp.sh");
    std::fs::write(&script, FAKE).expect("script");
    let source = Arc::new(Fading {
        left: std::sync::atomic::AtomicI32::new(i32::MAX),
    });
    let broker = Broker::new(
        dir.path().join("data").join("bots").join("secrets.json"),
        source.clone(),
        Arc::new(Fake { script }),
        Arc::new(|| 1_000),
    )
    .with_deadline(Duration::from_secs(5));
    let mut ctx = broker.open_run(
        "run-12",
        "Personal",
        "assistant",
        Initiator::Owner,
        vec!["notion".to_string()],
    );
    share(
        &broker,
        "s1",
        "notion-assistant",
        "assistant",
        "notion",
        false,
    );
    source.left.store(2, std::sync::atomic::Ordering::SeqCst);
    let out = broker
        .call(&mut ctx, "notion", "API-get-self", json!({}))
        .expect("call");
    assert!(!text_of(&out).contains(TOKEN), "{out}");
    assert!(ctx.hits.contains("notion-assistant"));
    broker.stop_bot("Personal", "assistant");
}
