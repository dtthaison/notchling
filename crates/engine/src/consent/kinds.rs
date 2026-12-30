use super::model::{AnswerOn, AppliedBy, DEFAULT_EXPIRY_MS, MAX_EXPIRY_MS};
use crate::inbox::Kind as ItemKind;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    None,
    Stored,
    Handover,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opener {
    Anyone,
    Daemon,
}

pub struct KindSpec {
    pub name: &'static str,
    pub title: &'static str,
    pub answer_on: AnswerOn,
    pub applied_by: AppliedBy,
    pub result: Outcome,
    pub item: ItemKind,
    pub default_expiry_ms: i64,
    pub max_expiry_ms: i64,
    pub parts: bool,
    pub opener: Opener,
}

pub const SETTING: &str = "setting";
pub const SECRET_REQUEST: &str = "secret_request";
pub const SWITCH: &str = "switch";
pub const SESSION: &str = "session";
pub const SESSION_STOP: &str = "session_stop";
pub const DISPATCH: &str = "dispatch";
pub const JOB: &str = "job";
pub const JOB_STOP: &str = "job_stop";
pub const CLUSTER: &str = "cluster";
pub const ACCOUNT: &str = "account";
pub const MACHINE: &str = "machine";
pub const UPDATE: &str = "update";
pub const INSTALL: &str = "install";
pub const COST_PROFILE: &str = "cost_profile";
pub const MODEL: &str = "model";
pub const BOT_CHANGE: &str = "bot_change";
pub const WORK_APPROVE: &str = "work_approve";
pub const WORK_REJECT: &str = "work_reject";
pub const WORK_RETRY: &str = "work_retry";
pub const WORK_PRIORITY: &str = "work_priority";
pub const WORK_STEER: &str = "work_steer";
pub const PLAN: &str = "plan";
pub const OUTPUT_CHANGE: &str = "output_change";
pub const ENDPOINT: &str = "endpoint";
pub const AGENT_MCP: &str = "agent_mcp";
pub const CLAUDE_MCP: &str = "claude_mcp";
pub const DELIVERY_TRAIN: &str = "delivery_train";
pub const CHECKS_APPROVE: &str = "checks_approve";
pub const CHECKS_SETUP: &str = "checks_setup";
pub const FILE_EDIT: &str = "file_edit";
pub const GITHUB_APP: &str = "github_app";
pub const OUTBOX: &str = "outbox";
pub const APP_UPDATE: &str = "app_update";
pub const AUTONOMY: &str = "autonomy";
pub const DISK_CLEAN: &str = "disk_clean";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotChangeAction {
    Install,
    Repository,
    Grant,
    Mark,
    Shortcut,
    Replay,
    Say,
    Remember,
    Remove,
    Skill,
    Soul,
    Personal,
    SkillRemove,
    RoutineOn,
    ForgetEpisode,
    SecretShare,
    ForgetAbout,
    ForgetAll,
    Notes,
    MediaRemove,
    MediaPin,
    VerifySettings,
    MachinePin,
    ReviewSettings,
    WorkStatus,
    PagePublish,
    Enable,
    Disable,
    BotSettings,
    Renew,
}

impl BotChangeAction {
    pub fn line(self) -> &'static str {
        match self {
            Self::Install => "consent-bots-install",
            Self::Repository => "consent-bots-repository",
            Self::Grant => "consent-bots-build-grant",
            Self::Mark => "consent-bots-mark",
            Self::Shortcut => "consent-bots-shortcut",
            Self::Replay => "consent-bots-replay",
            Self::Say => "consent-bots-say",
            Self::Remember => "consent-bots-remember",
            Self::Remove => "consent-bots-remove",
            Self::Skill => "consent-bots-skill",
            Self::Soul => "consent-bots-soul",
            Self::Personal => "consent-bots-personal",
            Self::SkillRemove => "consent-bots-skill-remove",
            Self::RoutineOn => "consent-bots-routine-on",
            Self::ForgetEpisode => "consent-bots-forget-episode",
            Self::SecretShare => "consent-bots-secret-share",
            Self::ForgetAbout => "consent-bots-forget-about",
            Self::ForgetAll => "consent-bots-forget-all",
            Self::Notes => "consent-bots-notes",
            Self::MediaRemove => "consent-bots-media-remove",
            Self::MediaPin => "consent-bots-media-pin",
            Self::VerifySettings => "consent-bots-verify-settings",
            Self::MachinePin => "consent-bots-machine-pin",
            Self::ReviewSettings => "consent-bots-review-settings",
            Self::WorkStatus => "consent-bots-work-status",
            Self::PagePublish => "consent-bots-page-publish",
            Self::Enable => "consent-bots-enable",
            Self::Disable => "consent-bots-disable",
            Self::BotSettings => "consent-bots-bot-settings",
            Self::Renew => "consent-bots-renew",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotGrantChange {
    pub action: BotChangeAction,
    pub bot: String,
    pub project: String,
    pub tools: Vec<String>,
    pub paths: Vec<String>,
    pub commands: Vec<String>,
    pub network: bool,
    pub powers: BotPowers,
    pub expires_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotPowers {
    pub publish: Vec<String>,
    pub checks: bool,
    pub writer: BotModelPick,
    pub step_up: BotModelPick,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotModelPick {
    pub tool: String,
    pub model: String,
    pub effort: String,
}

pub const KINDS: &[KindSpec] = &[
    KindSpec {
        name: SETTING,
        title: "Change a setting",
        answer_on: AnswerOn::MacOrPhone,
        applied_by: AppliedBy::Daemon,
        result: Outcome::Stored,
        item: ItemKind::SettingChange,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: SECRET_REQUEST,
        title: "Add a secret",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::SecretRequest,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: SWITCH,
        title: "Turn a switch on",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::None,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: SESSION,
        title: "Start or drive a session",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::Daemon,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: SESSION_STOP,
        title: "Stop a session",
        answer_on: AnswerOn::MacOrPhone,
        applied_by: AppliedBy::Daemon,
        result: Outcome::None,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: DISPATCH,
        title: "Run a job on another machine",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::Daemon,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: JOB,
        title: "Read or return a job",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::Daemon,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: JOB_STOP,
        title: "Stop a job",
        answer_on: AnswerOn::MacOrPhone,
        applied_by: AppliedBy::Daemon,
        result: Outcome::None,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: CLUSTER,
        title: "Change the cluster",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Handover,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: ACCOUNT,
        title: "Change accounts",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: MACHINE,
        title: "Change a machine",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: UPDATE,
        title: "Update a tool",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: INSTALL,
        title: "Set up Notchling",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: true,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: COST_PROFILE,
        title: "Change the Cost Profile",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: true,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: MODEL,
        title: "Download a model",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: BOT_CHANGE,
        title: "Set up a bot",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: WORK_APPROVE,
        title: "Start a work item",
        answer_on: AnswerOn::MacOrPhone,
        applied_by: AppliedBy::Daemon,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: WORK_REJECT,
        title: "Close a work item",
        answer_on: AnswerOn::MacOrPhone,
        applied_by: AppliedBy::Daemon,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: WORK_RETRY,
        title: "Retry a work item",
        answer_on: AnswerOn::MacOrPhone,
        applied_by: AppliedBy::Daemon,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: WORK_PRIORITY,
        title: "Raise a work item's priority",
        answer_on: AnswerOn::MacOrPhone,
        applied_by: AppliedBy::Daemon,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: WORK_STEER,
        title: "Steer a work item",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::Daemon,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: PLAN,
        title: "Approve a plan",
        answer_on: AnswerOn::MacOrPhone,
        applied_by: AppliedBy::Daemon,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Daemon,
    },
    KindSpec {
        name: OUTPUT_CHANGE,
        title: "Change an output",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::Daemon,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: ENDPOINT,
        title: "Change a Notchling Agent endpoint",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: AGENT_MCP,
        title: "Change a Notchling Agent MCP server",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: CLAUDE_MCP,
        title: "Change a Claude Code MCP server",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: DELIVERY_TRAIN,
        title: "Turn on the delivery train",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: CHECKS_APPROVE,
        title: "Approve a check set",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: CHECKS_SETUP,
        title: "Set up a project",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: true,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: FILE_EDIT,
        title: "Edit a file",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::None,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: GITHUB_APP,
        title: "Change the GitHub bot",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: OUTBOX,
        title: "Change a queued message",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::Daemon,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: APP_UPDATE,
        title: "Install a Notchling update",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::Daemon,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: AUTONOMY,
        title: "Raise a project's Autonomy",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::App,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
    KindSpec {
        name: DISK_CLEAN,
        title: "Delete old build folders",
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::Daemon,
        result: Outcome::Stored,
        item: ItemKind::Consent,
        default_expiry_ms: DEFAULT_EXPIRY_MS,
        max_expiry_ms: MAX_EXPIRY_MS,
        parts: false,
        opener: Opener::Anyone,
    },
];

pub fn daemon_only(name: &str) -> bool {
    spec(name).is_some_and(|k| k.opener == Opener::Daemon)
}

pub fn phone_may_allow(kind: &str, change: &serde_json::Value) -> bool {
    if kind == BOT_CHANGE
        && (change["action"] == "secret_share" || change["apply"]["op"] == "bots.channel.pair")
    {
        return false;
    }
    kind != PLAN
        || (change["outside"] != true && change["protected"].as_array().is_some_and(Vec::is_empty))
}

pub fn spec(name: &str) -> Option<&'static KindSpec> {
    KINDS.iter().find(|k| k.name == name)
}
