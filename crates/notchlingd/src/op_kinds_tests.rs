use crate::acting_ops_tests::FakeRoom;
use crate::commands::{rows, INTERNAL, PLANNED, USER_ONLY};
use crate::daemon::FirstScan;
use crate::daemon_wiring::{Ops, Wired};
use crate::layout::Layout;
use crate::op_kinds::{home, known_ops, Home, HOMES};
use crate::quiet_ops::QUIET_READS;
use notchling_events::registry;
use notchling_local_api::{ops, Handler, OpHome, OpSpec, Tier};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rig(tag: &str) -> (Root, Wired, Ops) {
    let root = std::env::temp_dir().join(format!("nl-kinds-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let sessions = Arc::new(Mutex::new(json!([])));
    let wired = Wired::build(
        &layout,
        sessions.clone(),
        Arc::new(FakeRoom::default()),
        (0, 0),
    );
    let ops = wired.ops(&layout, sessions, FirstScan::open(), Duration::ZERO);
    (Root(root), wired, ops)
}

const READS_BY_AGENTS: &[&str] = &[
    ops::DELEGATE_QUOTA_STATUS,
    ops::GITHUB_APP_GET,
    ops::GITHUB_PERMISSIONS,
    ops::GITHUB_GRANTS,
    ops::BOTS_PUBLISHES,
    ops::BOTS_CHECKS,
    ops::BOTS_MARKS,
    ops::BOTS_PLACEMENT,
    ops::WORK_PROOF,
    ops::WORK_COST,
    ops::BOTS_COST,
    ops::BOTS_REPLAYS,
    ops::BOTS_EVAL_RUN,
    ops::JOBS_MINE,
    ops::JOBS_GET,
    ops::INBOX_MINE,
    ops::ACCOUNTS_SUMMARY,
    ops::LANES_SUMMARY,
    ops::LIMITS_SUMMARY,
    ops::ORGANIZATIONS_MINE,
    ops::CATALOG_ROLES,
    ops::AWAKE_STATE,
    ops::VERSIONS_WORKERS,
    ops::VERSIONS_LATEST,
    ops::BOTS_PERSONAL_LIST,
    ops::BOTS_TURNS,
    ops::BOTS_SOUL_GET,
    ops::BOTS_SOUL_HISTORY,
    ops::BOTS_MEMORY_GET,
    ops::BOTS_JOURNAL,
    ops::BOTS_SECRET_LIST,
    ops::VAULT_USES,
    ops::BOTS_CHANNELS,
    ops::BOTS_CONNECTOR_TOOLS,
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
    ops::BOTS_WHERE,
    ops::BOTS_PAGES,
    ops::BOTS_ACTIONS,
    ops::BOTS_MEMORY_SEARCH,
    ops::BOTS_MEMORY_NOTES,
    ops::BOTS_SKILLS,
    ops::BOTS_SKILL_GET,
    ops::BOTS_LIST,
    ops::BOTS_GET,
    ops::BOTS_TRIGGERS,
    ops::BOTS_RUNS,
    ops::BOTS_TEMPLATES,
    ops::BOTS_REVIEWS,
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
    ops::BOTS_POSTS,
    ops::BOTS_ISSUE_STATUS_GET,
    ops::BOTS_VERIFY_SETTINGS_GET,
    ops::BOTS_REVIEW_SETTINGS_GET,
    ops::PROJECTS_LIST,
    ops::PROJECTS_GET,
    ops::WORK_LIST,
    ops::WORK_GET,
    ops::WORK_OUTPUTS,
    ops::OUTPUTS_LIST,
    ops::OUTPUTS_GET,
];

const OWN_QUIET: &[&str] = &[
    ops::DELEGATE_QUOTA_STATUS,
    ops::GITHUB_APP_GET,
    ops::GITHUB_PERMISSIONS,
    ops::GITHUB_GRANTS,
    ops::BOTS_PUBLISHES,
    ops::BOTS_CHECKS,
    ops::BOTS_MARKS,
    ops::BOTS_PLACEMENT,
    ops::WORK_PROOF,
    ops::WORK_COST,
    ops::BOTS_COST,
    ops::BOTS_REPLAYS,
    ops::BOTS_EVAL_RUN,
    ops::INBOX_MINE,
    ops::ACCOUNTS_SUMMARY,
    ops::LANES_SUMMARY,
    ops::LIMITS_SUMMARY,
    ops::ORGANIZATIONS_MINE,
    ops::ORGANIZATIONS_LIST,
    ops::ORGANIZATIONS_FOLDERS_PREVIEW,
    ops::CATALOG_ROLES,
    ops::GIT_STATUS,
    ops::GIT_DIFF,
    ops::GIT_BRANCH_DIFF_STAT,
    ops::GIT_BRANCH_DIFF_FILE,
    ops::GIT_BRANCHES,
    ops::GIT_WORKTREES,
    ops::GIT_BRANCH_LIST,
    ops::ACTIVITY_LIST,
    ops::CODEX_CHILDREN,
    ops::CONSENT_LIST,
    ops::BOTS_PERSONAL_LIST,
    ops::BOTS_TURNS,
    ops::BOTS_SOUL_GET,
    ops::BOTS_SOUL_HISTORY,
    ops::BOTS_MEMORY_GET,
    ops::BOTS_JOURNAL,
    ops::BOTS_SECRET_LIST,
    ops::VAULT_USES,
    ops::BOTS_CHANNELS,
    ops::BOTS_CONNECTOR_TOOLS,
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
    ops::BOTS_WHERE,
    ops::BOTS_PAGES,
    ops::BOTS_ACTIONS,
    ops::BOTS_MEMORY_SEARCH,
    ops::BOTS_MEMORY_NOTES,
    ops::BOTS_SKILLS,
    ops::BOTS_SKILL_GET,
    ops::BOTS_LIST,
    ops::BOTS_GET,
    ops::BOTS_TRIGGERS,
    ops::BOTS_RUNS,
    ops::BOTS_TEMPLATES,
    ops::BOTS_REVIEWS,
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
    ops::BOTS_POSTS,
    ops::BOTS_ISSUE_STATUS_GET,
    ops::BOTS_VERIFY_SETTINGS_GET,
    ops::BOTS_REVIEW_SETTINGS_GET,
    ops::PROJECTS_LIST,
    ops::PROJECTS_GET,
    ops::WORK_LIST,
    ops::WORK_GET,
    ops::WORK_OUTPUTS,
    ops::OUTPUTS_LIST,
    ops::OUTPUTS_GET,
];

const NEVER_QUIET: &[&str] = &[
    ops::BOTS_PIN,
    ops::BOTS_ACTION_PROPOSE,
    ops::BOTS_ACTION_DECIDE,
    ops::BOTS_ACTION_GRANT_REVOKE,
    ops::BOTS_MEDIA_PIN,
    ops::BOTS_MEDIA_REMOVE,
    ops::BOTS_PAGE_REMOVE,
    ops::BOTS_MEDIA_PUT,
    ops::BOTS_PAGE_MAKE,
    ops::BOTS_PAGE_PUBLISH_REQUEST,
    ops::BOTS_PAGE_PUBLISH,
    ops::BOTS_SKILL_PREVIEW,
    ops::GITHUB_REPOS,
    ops::GITHUB_ENABLE,
    ops::GITHUB_ENABLE_APPLY,
    ops::GITHUB_APP_CHECK,
    ops::GITHUB_APP_CREATE,
    ops::GITHUB_APP_CREATE_PASTE,
    ops::GITHUB_APP_LINK,
    ops::GITHUB_APP_FORGET,
    ops::GITHUB_APP_REQUEST,
    ops::GITHUB_APP_FLOW,
    ops::GITHUB_POLL_NOW,
    ops::BOTS_PUBLISH_PROBE,
    ops::BOTS_CHECKS_PROBE,
    ops::BOTS_MARK_SET,
    ops::BOTS_VERIFY_SETTINGS_REQUEST,
    ops::BOTS_VERIFY_SETTINGS_APPLY,
    ops::BOTS_REVIEW_RUN,
    ops::BOTS_REVIEW_SETTINGS_REQUEST,
    ops::BOTS_REVIEW_SETTINGS_APPLY,
    ops::BOTS_WORK_STATUS_SET,
    ops::BOTS_WORK_STATUS_APPLY,
    ops::BOTS_VERDICT_SEND_REQUEST,
    ops::BOTS_VERDICT_EDIT,
    ops::BOTS_GRANT_REQUEST,
    ops::BOTS_REPLAY,
    ops::BOTS_ISSUE_OPEN,
    ops::CLUSTER_JOB_FILES,
    ops::WORKSPACE_REMOVE,
    ops::EMBED_REFRESH,
    ops::EMBED_STATUS,
    ops::EMBED_SETTINGS,
    ops::EMBED_REMOVE,
    ops::EMBED_FETCH,
    ops::EMBED_FETCH_CANCEL,
    ops::MACHINES_LIST,
    ops::MACHINES_CHECK,
    ops::MACHINES_PLAN,
    ops::MACHINES_PEERS,
    ops::MACHINES_REMOTE,
    ops::MACHINES_REQUEST,
    ops::MACHINES_UPDATE,
    ops::MACHINES_UPDATE_STATUS,
    ops::MACHINES_APPLY,
    ops::NETWORK_LIST,
    ops::INSTALL_REQUEST,
    ops::COST_REQUEST,
    ops::VERSIONS_REQUEST,
    ops::EMBED_REQUEST,
    ops::AGENT_ENDPOINTS,
    ops::AGENT_ENDPOINT_TEST,
    ops::AGENT_ENDPOINT_REQUEST,
    ops::AGENT_ENDPOINT_SAVE,
    ops::AGENT_ENDPOINT_REMOVE,
    ops::AGENT_MCP_LIST,
    ops::AGENT_MCP_REQUEST,
    ops::DELIVERY_TRAIN_ASK,
    ops::CHECKS_APPROVAL_REQUEST,
    ops::FILE_EDIT_REQUEST,
    ops::FILE_EDIT_DONE,
    ops::CHECKS_RUN,
    ops::CHECKS_NIGHTLY_RUN_NOW,
    ops::CHECKS_NIGHTLY_WINDOW,
    ops::CHECKS_EVALS_RUN,
    ops::CHECKS_UPGRADES_START,
    ops::CHECKS_UPGRADES_PULL,
    ops::CHECKS_UPGRADES_ANSWER,
    ops::CHECKS_CONFIG_APPROVE,
    ops::CHECKS_GATE_REQUEST,
    ops::CHECKS_GATE_SET,
    ops::CHECKS_GATE_PAUSE,
    ops::CHECKS_MISTAKES_PROPOSE,
    ops::CHECKS_MISTAKES_RECORD,
    ops::CHECKS_MISTAKES_ANSWER,
    ops::AGENT_MCP_SET,
    ops::AGENT_MCP_REMOVE,
    ops::CLAUDE_MCP_LIST,
    ops::CLAUDE_MCP_REQUEST,
    ops::CLAUDE_MCP_ADD,
    ops::CLAUDE_MCP_REMOVE,
    ops::CLAUDE_MCP_LOGIN,
    ops::AGENT_TRUST,
    ops::CLUSTER_ADMIN_REQUEST,
    ops::CLUSTER_ADD,
    ops::CLUSTER_ADD_STATUS,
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
    ops::ORGANIZATIONS_CREATE,
    ops::ORGANIZATIONS_RENAME,
    ops::ORGANIZATIONS_COLOR_SET,
    ops::ORGANIZATIONS_FOLDERS_SET,
    ops::ORGANIZATIONS_DELETE,
    ops::HELLO,
    ops::LOG_VERIFY,
    ops::LOG_CHAIN_START,
    ops::LOG_AUDIT_DELETE,
    ops::DAEMON_STATUS,
    ops::DAEMON_CAPABILITIES,
    ops::SESSIONS_LIST,
    ops::EVENTS_SUBSCRIBE,
    ops::SESSION_REPLY,
    ops::SESSION_ANSWER,
    ops::SESSION_PERMISSION,
    ops::SESSION_INTERRUPT,
    ops::SESSION_STOP,
    ops::SESSION_REMOVE,
    ops::SESSION_TAKE_BACK,
    ops::SESSION_NEW,
    ops::FOLDER_TRUST,
    ops::SESSION_MOVE,
    ops::SESSION_COMMAND,
    ops::SESSION_HELD_DISCARD,
    ops::SESSION_DIALOG_PICK,
    ops::SESSION_DIALOG_DISMISS,
    ops::SESSION_RELOAD,
    ops::AGY_SIDECAR_TAKE,
    ops::AGY_SIDECAR_REPORT,
    ops::AGY_SIDECAR_SETUP,
    ops::AGY_HOOK,
    ops::SESSION_SEND,
    ops::OUTBOX_LIST,
    ops::OUTBOX_EDIT,
    ops::OUTBOX_REMOVE,
    ops::OUTBOX_HOLD,
    ops::OUTBOX_RESEND,
    ops::OUTBOX_DISCARD,
    ops::SETTINGS_SET_ACTING,
    ops::SETTINGS_GET_ACTING,
    ops::PROMPTS_LIST,
    ops::SESSION_QUESTION,
    ops::HOOK_REQUEST,
    ops::CODEX_SEND,
    ops::CODEX_STOP,
    ops::CODEX_DELETE,
    ops::AGY_SESSIONS,
    ops::AGY_STATE,
    ops::AGENT_STATE,
    ops::AGY_CONVERSATION,
    ops::AGY_OPEN,
    ops::AGY_SEND,
    ops::AGY_CANCEL,
    ops::AGY_SET_OPTION,
    ops::AGENT_SET_OPTION,
    ops::AGY_PERMISSION,
    ops::AGENT_PERMISSION,
    ops::BRIDGE_SET,
    ops::BRIDGE_PAIR_BEGIN,
    ops::BRIDGE_PAIR_ANSWER,
    ops::BRIDGE_REVOKE,
    ops::SEARCH_QUERY,
    ops::SEARCH_FACETS,
    ops::SESSIONS_HISTORY,
    ops::SESSIONS_MESSAGE,
    ops::PAGES_LIST,
    ops::PAGES_FIND,
    ops::INSTALL_PLAN,
    ops::INSTALL_APPLY,
    ops::INSTALL_REMOVE,
    ops::SETTINGS_SET_SWITCH,
    ops::SETTINGS_SWITCHES,
    ops::ACCOUNTS_SWITCH,
    ops::ACCOUNTS_ADD_BEGIN,
    ops::ACCOUNTS_ADD_FINISH,
    ops::ACCOUNTS_REMOVE,
    ops::ACCOUNTS_MOVE_ALL,
    ops::ACCOUNTS_RESULT,
    ops::LANES_CREATE,
    ops::LANES_REMOVE,
    ops::LANES_SWITCH,
    ops::LANES_RESTART_SERVICE,
    ops::PROVIDERS_SWITCH,
    ops::PROVIDERS_ADD_BEGIN,
    ops::PROVIDERS_ADD_CANCEL,
    ops::PROVIDERS_REMOVE,
    ops::PROVIDERS_REFRESH,
    ops::VAULT_FIND,
    ops::VAULT_USE,
    ops::VAULT_REQUEST,
    ops::VAULT_LIST,
    ops::VAULT_SAVE,
    ops::VAULT_REMOVE,
    ops::VAULT_APPROVAL_ANSWER,
    ops::VAULT_REQUEST_CANCEL,
    ops::VAULT_PENDING,
    ops::VAULT_ADMIN,
    ops::CATALOG_GET,
    ops::MODELS_CHECK,
    ops::MODELS_UPDATE,
    ops::COST_PROFILE_GET,
    ops::COST_PROFILE_SET,
    ops::COST_SETUP_PLAN,
    ops::COST_SETUP_APPLY,
    ops::COST_SETUP_UNDO,
    ops::COST_SETUP_CHECK,
    ops::INBOX_LIST,
    ops::INBOX_ANSWER,
    ops::INBOX_SEEN,
    ops::SETTINGS_LIST,
    ops::SETTINGS_GET,
    ops::SETTINGS_SET,
    ops::SETTINGS_ASKED,
    ops::VERSIONS_GET,
    ops::VERSIONS_CHECK,
    ops::VERSIONS_UPDATE_LOCAL,
    ops::CLUSTER_STATUS,
    ops::CLUSTER_CREATE,
    ops::CLUSTER_JOIN_TOKEN,
    ops::CLUSTER_JOIN,
    ops::CLUSTER_MEMBER_SET,
    ops::CLUSTER_REMOVE,
    ops::CLUSTER_MAIN_SET,
    ops::CLUSTER_MOVE_HOME,
    ops::CLUSTER_MOVE_NOW,
    ops::CLUSTER_ALLOW_SET,
    ops::CLUSTER_FOLLOW,
    ops::CLUSTER_DISPATCH,
    ops::SHELL_STOP,
    ops::CLUSTER_RETURN,
    ops::CLUSTER_FAILOVER_SET,
    ops::CLUSTER_PROMOTE,
    ops::CLUSTER_TAKE_BACK,
    ops::CLUSTER_CONTINUE_HERE,
    ops::CLUSTER_SIDE_COPY_HIDE,
    ops::CLUSTER_INVITE,
    ops::ASK_OPEN,
    ops::ASK_WAIT,
    ops::ASK_MINE,
    ops::ASK_ANSWER,
    ops::ASK_DISMISS,
    ops::ASK_LIST,
    ops::TAILSCALE_SWITCH,
    ops::CONSENT_GET,
    ops::CONSENT_MINE,
    ops::OUTBOX_MINE,
    ops::ACTIVITY_MINE,
    ops::PROMPTS_MINE,
    ops::CONSENT_CANCEL,
    ops::CONSENT_ANSWER,
    ops::CONSENT_OPENED,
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
    ops::SHELLS_MINE,
    ops::SHELLS_STUCK,
    ops::SHELLS_STOP,
    ops::CHAT_OPEN_FILE,
    ops::SETTINGS_OPEN,
    ops::BOTS_PERSONAL_INSTALL,
    ops::BOTS_PERSONAL_STOP,
    ops::BOTS_PERSONAL_PAUSE,
    ops::BOTS_PERSONAL_REMOVE,
    ops::BOTS_PERSONAL_RESUME,
    ops::BOTS_SAY,
    ops::BOTS_CHAT_NEW,
    ops::BOTS_SOUL_APPLY,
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
    ops::BOTS_MEMORY_APPLY,
    ops::BOTS_MEMORY_UNDO,
    ops::BOTS_SECRET_SHARE_REQUEST,
    ops::BOTS_SECRET_SHARE,
    ops::BOTS_SECRET_REVOKE,
    ops::BOTS_SECRET_REQUEST,
    ops::BOTS_CHANNEL_REQUEST,
    ops::BOTS_CHANNEL_ADD,
    ops::BOTS_CHANNEL_PAIR_REQUEST,
    ops::BOTS_CHANNEL_PAIR,
    ops::BOTS_CHANNEL_REMOVE,
    ops::BOTS_CONNECTOR_CALL,
    ops::BOTS_SKILL_INSTALL,
    ops::BOTS_STOP,
    ops::BOTS_PR_READY,
    ops::BOTS_VERIFY,
    ops::BOTS_PROPOSE,
    ops::WORK_PROPOSE,
    ops::WORK_TASK_ADD,
    ops::WORK_TASK_UPDATE,
    ops::WORK_NOTE,
    ops::WORK_REPORT,
    ops::BOTS_INSTALL,
    ops::BOTS_FEEDBACK,
    ops::BOTS_TRIGGER_ADD,
    ops::BOTS_TRIGGER_UPDATE,
    ops::BOTS_TRIGGER_REMOVE,
    ops::BOTS_LEVEL_SET,
    ops::DELIVERY_CONFIG_SET,
    ops::DELIVERY_CONFIG_PROPOSE,
    ops::DELIVERY_QUARANTINE_PROPOSE,
    ops::DELIVERY_TRAIN_RUN,
    ops::DELIVERY_TRAIN_HOLD,
    ops::DELIVERY_TRAIN_RESUME,
    ops::PROJECTS_SET,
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
];

const NEVER_QUIET_LIMITS: &[&str] = &["limits.set_mode", "cost.summary", "cost.report"];

fn every_op_name() -> Vec<String> {
    let wire = include_str!("../../local-api/src/wire.rs");
    let start = wire.find("pub mod ops {").unwrap();
    let end = wire[start..].find("\n}\n").unwrap() + start;
    let mut names: Vec<String> = wire[start..end]
        .lines()
        .filter(|l| l.trim_start().starts_with("pub const"))
        .filter_map(|l| l.split('"').nth(1).map(str::to_owned))
        .collect();
    for limits in [
        "limits.status",
        "limits.set_mode",
        "cost.summary",
        "cost.report",
        "limits.usage",
    ] {
        names.push(limits.to_owned());
    }
    names
}

#[test]
fn every_op_has_a_home() {
    let names = every_op_name();
    assert!(names.len() > 70, "{}", names.len());
    for name in &names {
        assert!(
            HOMES.iter().any(|(op, _)| op == name),
            "{name} has no home in HOMES"
        );
    }
    for (op, _) in HOMES {
        assert!(
            names.iter().any(|name| name == op),
            "{op} is in HOMES but not in wire.rs"
        );
    }
    let mut seen: Vec<&str> = HOMES.iter().map(|(op, _)| *op).collect();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), HOMES.len(), "an op is listed twice");
    assert_eq!(known_ops().len(), HOMES.len());
}

#[test]
fn named_kinds_exist() {
    for (op, home) in HOMES {
        if let Home::Kind(kind) = home {
            assert!(registry::find(kind).is_some(), "{op} names {kind}");
        }
    }
}

#[test]
fn own_quiet_ops_are_quiet() {
    let (_root, wired, ops) = rig("own");
    for &op in OWN_QUIET {
        assert_eq!(home(op), OpHome::Quiet, "{op}");
        let want = if READS_BY_AGENTS.contains(&op) {
            OpSpec::AGENT_READ
        } else {
            OpSpec::APP_QUIET
        };
        assert_eq!(ops.spec(op), Some(want), "{op}");
    }
    wired.close();
}

#[test]
fn quiet_reads_match_quiet_ops_rs() {
    let (_root, wired, ops) = rig("reads");
    for op in QUIET_READS {
        assert_eq!(home(op), OpHome::Quiet, "{op}");
        let want = if READS_BY_AGENTS.contains(&op) {
            OpSpec::AGENT_READ
        } else {
            OpSpec::APP_QUIET
        };
        assert_eq!(ops.spec(op), Some(want), "{op}");
    }
    wired.close();
}

#[test]
fn never_quiet_ops_are_not_quiet() {
    let (_root, wired, ops) = rig("never");
    for op in NEVER_QUIET.iter().chain(NEVER_QUIET_LIMITS.iter()) {
        assert!(!ops.spec(op).is_some_and(|s| s.quiet_ok), "{op}");
    }
    wired.close();
}

#[test]
fn an_op_with_its_own_kind_is_never_quiet_or_called() {
    for (op, kind) in HOMES {
        if matches!(kind, Home::Kind(_)) {
            assert_eq!(home(op), OpHome::Kind, "{op}");
        }
    }
    assert_eq!(home("not.an.op"), OpHome::Called);
}

#[test]
fn every_op_is_classified_once_by_the_old_lists() {
    let names = every_op_name();
    for name in &names {
        let op = name.as_str();
        let in_quiet = QUIET_READS.contains(&op);
        let in_own = OWN_QUIET.contains(&op);
        let in_never = NEVER_QUIET.contains(&op) || NEVER_QUIET_LIMITS.contains(&op);
        assert_eq!(
            [in_quiet, in_own, in_never].iter().filter(|x| **x).count(),
            1,
            "{op} must be in exactly one of QUIET_READS, OWN_QUIET and NEVER_QUIET"
        );
    }
}

#[test]
fn a_quiet_read_poll_that_syncs_is_recorded_when_it_asks_for_the_sync() {
    let (_root, wired, ops) = rig("loud");
    for op in ["accounts.list", "providers.list"] {
        assert!(!ops.loud(op, &json!({"sync": false})), "{op}");
        assert!(ops.loud(op, &json!({"sync": true})), "{op}");
    }
    for op in ["providers.usage", "limits.usage"] {
        assert!(!ops.loud(op, &json!({})), "{op}");
        assert!(ops.loud(op, &json!({"refresh": true})), "{op}");
    }
    assert!(!ops.loud("lanes.list", &json!({"sync": true})));
    assert!(!ops.loud("bridge.status", &Value::Null));
    wired.close();
}

const SERVED_ELSEWHERE: &[&str] = &[
    ops::CLUSTER_JOB_FILES,
    ops::WORKSPACE_REMOVE,
    ops::LOG_CHAIN_START,
    ops::HELLO,
    ops::DAEMON_STATUS,
    ops::EVENTS_SUBSCRIBE,
    ops::LOG_VERIFY,
    ops::LOG_AUDIT_DELETE,
];

#[test]
fn the_registry_and_the_tiers_agree() {
    let (_root, wired, ops) = rig("tiers");
    let mut wrong: Vec<String> = Vec::new();
    let mut check = |op: &str, want: Option<Tier>, what: &str| {
        let Some(spec) = ops.spec(op) else {
            if !SERVED_ELSEWHERE.contains(&op) {
                wrong.push(format!("{op} ({what}) has no spec"));
            }
            return;
        };
        if want.is_some_and(|tier| spec.tier != tier) {
            wrong.push(format!("{op} ({what}) is {:?}", spec.tier));
        }
    };
    for row in rows() {
        for used in row.ops {
            let want = if used.tier == "app" {
                Tier::App
            } else {
                Tier::Agent
            };
            check(used.op, Some(want), &format!("command {}", row.command));
        }
    }
    for user in USER_ONLY {
        check(user.op, Some(Tier::App), "user only");
    }
    for planned in PLANNED {
        check(planned.op, None, "planned");
    }
    for internal in INTERNAL {
        let want = match internal.why {
            "app_ui" => Some(Tier::App),
            _ => None,
        };
        check(internal.op, want, internal.why);
    }
    wired.close();
    assert!(wrong.is_empty(), "{wrong:#?}");
}
