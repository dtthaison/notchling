use crate::acting_ops_tests::FakeRoom;
use crate::daemon::FirstScan;
use crate::daemon_wiring::{Ops, Wired};
use crate::layout::Layout;
use crate::log_audit_tests::rig as rig_log;
use crate::log_checks_tests::wire;
use crate::log_ops::LogOps;
use crate::op_kinds::{family_lists, known_ops};
use notchling_local_api::{ops, Handler, OpSpec, Tier};
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rig() -> (Root, Ops) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("nl-classes-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let sessions = Arc::new(Mutex::new(json!([])));
    let wired = Wired::build(
        &layout,
        sessions.clone(),
        Arc::new(FakeRoom::default()),
        (0, 0),
    );
    let logged = wire(rig_log("classes-log"));
    let log = LogOps::new(logged.audit.clone(), logged.checker.clone());
    let ops = wired
        .ops(&layout, sessions, FirstScan::open(), Duration::ZERO)
        .with_group(Arc::new(log));
    (Root(root), ops)
}

const HOOKS: &[&str] = &[
    ops::HOOK_REQUEST,
    ops::CHECKS_GATE_REQUEST,
    ops::AGY_HOOK,
    ops::AGY_SIDECAR_TAKE,
    ops::AGY_SIDECAR_REPORT,
];

#[test]
fn agent_classes_rigs_have_independent_roots() {
    let (first, _first_ops) = rig();
    let (second, _second_ops) = rig();
    assert_ne!(first.0, second.0);
    drop(first);
    assert!(second.0.is_dir());
}

#[test]
fn every_agent_tier_op_is_a_read_an_acting_op_or_a_hook_op() {
    let (_root, handler) = rig();
    let mut agent_ops = Vec::new();
    for op in known_ops() {
        let Some(spec) = handler.spec(op) else {
            continue;
        };
        if spec.tier != Tier::Agent {
            assert!(!spec.acts && !spec.hook, "{op}");
            continue;
        }
        agent_ops.push(*op);
        let classes = [
            spec == OpSpec::AGENT_READ,
            spec == OpSpec::AGENT_ACTS,
            spec == OpSpec::AGENT_HOOK,
        ];
        assert_eq!(classes.iter().filter(|c| **c).count(), 1, "{op}");
    }
    assert!(agent_ops.len() >= 30, "{agent_ops:?}");
    let reads = family_lists(|f| f.reads);
    let acts = family_lists(|f| f.acts);
    for &op in &reads {
        assert_eq!(handler.spec(op), Some(OpSpec::AGENT_READ), "{op}");
    }
    for &op in &acts {
        assert_eq!(handler.spec(op), Some(OpSpec::AGENT_ACTS), "{op}");
    }
    for &op in HOOKS {
        assert_eq!(handler.spec(op), Some(OpSpec::AGENT_HOOK), "{op}");
    }
    for op in &agent_ops {
        let listed = reads.contains(op) || acts.contains(op) || HOOKS.contains(op);
        assert!(listed, "{op} is an agent op in no list");
    }
}

#[test]
fn no_op_that_writes_runs_or_touches_the_vault_is_an_agent_read() {
    let (_root, handler) = rig();
    for op in [
        ops::SETTINGS_SET,
        ops::AGENT_REVIEWED,
        ops::MODELS_UPDATE,
        ops::CLUSTER_JOIN,
        ops::CLUSTER_DISPATCH,
        ops::CLUSTER_ADMIN_REQUEST,
        ops::CLUSTER_ADD,
        ops::ACCOUNTS_REQUEST,
        ops::JOBS_TAIL,
        ops::JOBS_RETURN,
        ops::JOBS_STOP,
        ops::DELEGATE_BEGIN,
        ops::DELEGATE_END,
        ops::DELEGATE_ESCALATE,
        ops::DELEGATE_FOLLOWUP,
        ops::DELEGATE_QUOTA,
        ops::DELEGATE_CLAUDE_ACCOUNT,
        ops::DELEGATE_CLAUDE_DONE,
        ops::DELEGATE_CLAUDE_STARTED,
        ops::DELEGATE_AGY_ACCOUNT,
        ops::DELEGATE_AGY_DONE,
        ops::SESSION_RELOAD,
        ops::SESSION_QUESTION,
        ops::ASK_OPEN,
        ops::ASK_ANSWER,
        ops::VAULT_USE,
        ops::VAULT_REQUEST,
        ops::CONSENT_CANCEL,
        ops::SWITCH_REQUEST,
        ops::SWITCH_OFF,
        ops::SESSION_START,
        ops::SESSION_SAY,
        ops::SESSION_HALT,
        ops::SESSION_DISCARD,
        ops::SESSION_RESUME,
        ops::SESSION_CONTINUE,
        ops::SESSION_CHOOSE,
        ops::SESSION_RUN,
        ops::SESSION_PICK,
        ops::SESSION_BROWSE,
        ops::SESSION_TUNE,
        ops::SESSION_UNSAY,
    ] {
        let spec = handler.spec(op).expect(op);
        assert!(spec.records_agent_call(), "{op}");
    }
}
