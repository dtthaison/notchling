use crate::acting_ops_tests::FakeRoom;
use crate::cost_report_ops::COST_REPORT;
use crate::daemon::FirstScan;
use crate::daemon_wiring::{Ops, Wired};
use crate::layout::Layout;
use crate::limits_ops::COST_SUMMARY;
use crate::log_audit_tests::rig as rig_log;
use crate::log_checks_tests::wire;
use crate::log_ops::LogOps;
use crate::op_kinds::known_ops;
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

const READS: &[&str] = &[
    ops::BOTS_WHERE,
    ops::BOTS_ACTIONS,
    ops::GITHUB_APP_GET,
    ops::GITHUB_PERMISSIONS,
    ops::GITHUB_REPOS,
    ops::GITHUB_GRANTS,
    ops::DELEGATE_QUOTA_STATUS,
    ops::BOTS_PUBLISHES,
    ops::BOTS_CHECKS,
    ops::BOTS_MARKS,
    ops::BOTS_PLACEMENT,
    ops::WORK_PROOF,
    ops::WORK_COST,
    ops::BOTS_COST,
    ops::BOTS_REPLAYS,
    ops::BOTS_EVAL_RUN,
    ops::MACHINES_UPDATE_STATUS,
    ops::CLUSTER_ADD_STATUS,
    ops::MACHINES_LIST,
    ops::MACHINES_CHECK,
    ops::MACHINES_PLAN,
    ops::MACHINES_PEERS,
    ops::MACHINES_REMOTE,
    ops::NETWORK_LIST,
    ops::JOBS_MINE,
    ops::JOBS_GET,
    ops::SESSIONS_LIST,
    ops::SETTINGS_LIST,
    ops::SETTINGS_GET,
    ops::SETTINGS_ASKED,
    ops::SETTINGS_SWITCHES,
    ops::SETTINGS_GET_ACTING,
    ops::CATALOG_GET,
    ops::MODELS_CHECK,
    ops::COST_PROFILE_GET,
    ops::INSTALL_PLAN,
    ops::COST_SETUP_PLAN,
    ops::COST_SETUP_CHECK,
    ops::VERSIONS_GET,
    ops::CLUSTER_STATUS,
    ops::PAGES_LIST,
    ops::PAGES_FIND,
    ops::SEARCH_QUERY,
    ops::SEARCH_FACETS,
    ops::SESSIONS_HISTORY,
    ops::SESSIONS_MESSAGE,
    ops::EMBED_STATUS,
    ops::AGENT_ENDPOINTS,
    ops::AGENT_MCP_LIST,
    ops::CLAUDE_MCP_LIST,
    ops::AGY_SESSIONS,
    ops::ASK_WAIT,
    ops::ASK_MINE,
    ops::VAULT_FIND,
    ops::LOG_VERIFY,
    ops::DAEMON_CAPABILITIES,
    ops::CONSENT_GET,
    ops::CONSENT_MINE,
    ops::INBOX_MINE,
    ops::ACCOUNTS_SUMMARY,
    ops::LANES_SUMMARY,
    ops::LIMITS_SUMMARY,
    ops::ORGANIZATIONS_MINE,
    ops::AWAKE_STATE,
    ops::CATALOG_ROLES,
    ops::VERSIONS_LATEST,
    ops::VERSIONS_WORKERS,
    ops::OUTBOX_MINE,
    ops::ACTIVITY_MINE,
    ops::PROMPTS_MINE,
    ops::SHELLS_MINE,
    ops::SHELLS_STUCK,
    COST_SUMMARY,
    COST_REPORT,
    ops::BOTS_LIST,
    ops::BOTS_GET,
    ops::BOTS_TRIGGERS,
    ops::BOTS_RUNS,
    ops::BOTS_TEMPLATES,
    ops::BOTS_REVIEWS,
    ops::BOTS_PERSONAL_LIST,
    ops::BOTS_TURNS,
    ops::BOTS_SOUL_GET,
    ops::BOTS_SOUL_HISTORY,
    ops::BOTS_MEMORY_GET,
    ops::BOTS_JOURNAL,
    ops::BOTS_ROUTINES,
    ops::BOTS_DIGEST,
    ops::BOTS_REMINDERS,
    ops::BOTS_MEMORY_EPISODES,
    ops::BOTS_MEMORY_EPISODE_GET,
    ops::BOTS_MEDIA_LIST,
    ops::BOTS_MEDIA_GET,
    ops::BOTS_MEDIA_READ,
    ops::BOTS_MEDIA_THUMB,
    ops::BOTS_GENERATORS,
    ops::BOTS_PAGES,
    ops::BOTS_MEMORY_SEARCH,
    ops::BOTS_MEMORY_NOTES,
    ops::BOTS_SKILLS,
    ops::BOTS_SKILL_GET,
    ops::DELIVERY_METRICS,
    ops::DELIVERY_STATUS,
    ops::CHECKS_SCAN,
    ops::CHECKS_SCORECARD,
    ops::CHECKS_CONFIG_GET,
    ops::CHECKS_GATE_STATUS,
    ops::CHECKS_UPGRADES_LIST,
    ops::CHECKS_MISTAKES_LIST,
    ops::CHECKS_NIGHTLY_STATUS,
    ops::CHECKS_EVALS_LIST,
    ops::CHECKS_EVALS_SHOW,
    ops::DELIVERY_CONFIG_GET,
    ops::DELIVERY_CONFIG_PREVIEW,
    ops::DELIVERY_QUARANTINE_LIST,
    ops::DELIVERY_TRAIN_STATUS,
    ops::DELIVERY_TRAIN_LOG,
    ops::DELIVERY_GATE_STATUS,
    ops::BOTS_VERDICTS,
    ops::BOTS_VERIFY_SETTINGS_GET,
    ops::BOTS_REVIEW_SETTINGS_GET,
    ops::BOTS_POSTS,
    ops::BOTS_ISSUE_STATUS_GET,
    ops::PROJECTS_LIST,
    ops::PROJECTS_GET,
    ops::WORK_LIST,
    ops::WORK_GET,
    ops::WORK_OUTPUTS,
    ops::OUTPUTS_LIST,
    ops::OUTPUTS_GET,
    ops::BOTS_SECRET_LIST,
    ops::VAULT_USES,
    ops::BOTS_CONNECTOR_TOOLS,
    ops::BOTS_CONNECTOR_CALL,
    ops::BOTS_CHANNELS,
];

const ACTS: &[&str] = &[
    ops::BOTS_PIN,
    ops::GITHUB_APP_CHECK,
    ops::GITHUB_POLL_NOW,
    ops::GITHUB_ENABLE,
    ops::GITHUB_APP_REQUEST,
    ops::BOTS_SKILL_PREVIEW,
    ops::PROJECTS_SET,
    ops::BOTS_SAY,
    ops::BOTS_CHAT_NEW,
    ops::BOTS_PERSONAL_STOP,
    ops::BOTS_PERSONAL_PAUSE,
    ops::BOTS_PERSONAL_REMOVE,
    ops::BOTS_MEMORY_PROPOSE,
    ops::BOTS_SKILL_REQUEST,
    ops::BOTS_SKILL_REMOVE,
    ops::BOTS_SKILL_OFF,
    ops::BOTS_SOUL_PROPOSE,
    ops::BOTS_SOUL_REVERT_REQUEST,
    ops::BOTS_PERSONAL_INSTALL_REQUEST,
    ops::BOTS_ROUTINE_SET,
    ops::BOTS_MEMORY_EPISODE_FORGET,
    ops::BOTS_MEMORY_REBUILD,
    ops::BOTS_MEMORY_NOTES_SET,
    ops::BOTS_MEMORY_FORGET,
    ops::BOTS_REMINDER_ADD,
    ops::BOTS_REMINDER_CANCEL,
    ops::BOTS_MEDIA_PIN,
    ops::BOTS_MEDIA_REMOVE,
    ops::BOTS_PAGE_MAKE,
    ops::BOTS_PAGE_REMOVE,
    ops::BOTS_PAGE_PUBLISH_REQUEST,
    ops::BOTS_ACTION_PROPOSE,
    ops::BOTS_ACTION_GRANT_REVOKE,
    ops::DELIVERY_TRAIN_HOLD,
    ops::DELIVERY_CONFIG_PROPOSE,
    ops::DELIVERY_QUARANTINE_PROPOSE,
    ops::BOTS_MARK_SET,
    ops::BOTS_VERIFY_SETTINGS_REQUEST,
    ops::BOTS_REVIEW_RUN,
    ops::BOTS_REVIEW_SETTINGS_REQUEST,
    ops::BOTS_WORK_STATUS_SET,
    ops::BOTS_VERDICT_SEND_REQUEST,
    ops::BOTS_GRANT_REQUEST,
    ops::BOTS_REPLAY,
    ops::BOTS_ISSUE_OPEN,
    ops::MACHINES_UPDATE,
    ops::CLUSTER_ADD,
    ops::MACHINES_REQUEST,
    ops::INSTALL_REQUEST,
    ops::COST_REQUEST,
    ops::VERSIONS_REQUEST,
    ops::EMBED_REQUEST,
    ops::AGENT_ENDPOINT_TEST,
    ops::AGENT_ENDPOINT_REQUEST,
    ops::AGENT_MCP_REQUEST,
    ops::CLAUDE_MCP_REQUEST,
    ops::DELIVERY_TRAIN_ASK,
    ops::CHECKS_APPROVAL_REQUEST,
    ops::FILE_EDIT_REQUEST,
    ops::CHECKS_RUN,
    ops::CHECKS_NIGHTLY_RUN_NOW,
    ops::CHECKS_NIGHTLY_WINDOW,
    ops::CHECKS_EVALS_RUN,
    ops::CHECKS_UPGRADES_START,
    ops::CHECKS_UPGRADES_PULL,
    ops::CHECKS_MISTAKES_PROPOSE,
    ops::CHECKS_MISTAKES_RECORD,
    ops::CLUSTER_ADMIN_REQUEST,
    ops::ACCOUNTS_REQUEST,
    ops::JOBS_TAIL,
    ops::JOBS_RETURN,
    ops::JOBS_STOP,
    ops::DELEGATE_BEGIN,
    ops::DELEGATE_END,
    ops::DELEGATE_FOLLOWUP,
    ops::DELEGATE_QUOTA,
    ops::LIMITS_RECHECK,
    ops::DELEGATE_CLAUDE_ACCOUNT,
    ops::DELEGATE_CLAUDE_DONE,
    ops::DELEGATE_CLAUDE_STARTED,
    ops::DELEGATE_AGY_ACCOUNT,
    ops::DELEGATE_AGY_DONE,
    ops::SETTINGS_SET,
    ops::MODELS_UPDATE,
    ops::CLUSTER_JOIN,
    ops::CLUSTER_DISPATCH,
    ops::SESSION_RELOAD,
    ops::SESSION_QUESTION,
    ops::ASK_OPEN,
    ops::ASK_ANSWER,
    ops::VAULT_USE,
    ops::VAULT_REQUEST,
    ops::CONSENT_CANCEL,
    ops::SWITCH_REQUEST,
    ops::SWITCH_OFF,
    ops::SHELLS_STOP,
    ops::CHAT_OPEN_FILE,
    ops::SETTINGS_OPEN,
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
    ops::BOTS_STOP,
    ops::BOTS_PR_READY,
    ops::BOTS_VERIFY,
    ops::BOTS_PROPOSE,
    ops::WORK_PROPOSE,
    ops::WORK_TASK_ADD,
    ops::WORK_TASK_UPDATE,
    ops::WORK_NOTE,
    ops::WORK_REPORT,
    ops::WORK_APPROVE,
    ops::WORK_REJECT,
    ops::WORK_PARK,
    ops::WORK_STOP,
    ops::WORK_RETRY,
    ops::WORK_PRIORITY_SET,
    ops::WORK_STEER,
    ops::WORK_OUTPUT_ADD,
    ops::OUTPUTS_PIN,
    ops::OUTPUTS_REMOVE,
    ops::BOTS_SECRET_SHARE_REQUEST,
    ops::BOTS_SECRET_REVOKE,
    ops::BOTS_SECRET_REQUEST,
    ops::BOTS_CHANNEL_REQUEST,
    ops::BOTS_CHANNEL_PAIR_REQUEST,
    ops::BOTS_CHANNEL_REMOVE,
];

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
    for &op in READS {
        assert_eq!(handler.spec(op), Some(OpSpec::AGENT_READ), "{op}");
    }
    for &op in ACTS {
        assert_eq!(handler.spec(op), Some(OpSpec::AGENT_ACTS), "{op}");
    }
    for &op in HOOKS {
        assert_eq!(handler.spec(op), Some(OpSpec::AGENT_HOOK), "{op}");
    }
    for op in &agent_ops {
        let listed = READS.contains(op) || ACTS.contains(op) || HOOKS.contains(op);
        assert!(listed, "{op} is an agent op in no list");
    }
}

#[test]
fn no_op_that_writes_runs_or_touches_the_vault_is_an_agent_read() {
    let (_root, handler) = rig();
    for op in [
        ops::SETTINGS_SET,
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
