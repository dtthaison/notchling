use notchling_engine::search::query::category::Category;
use notchling_engine::settings::keys::{
    DELEGATE_AGENT, DELEGATE_AGY, DELEGATE_CLAUDE, DELEGATE_CODEX,
};
use notchling_engine::settings::spec;
use notchling_locale::{self as t, Text};
use serde_json::{json, Value};

use super::agents::Tool;
use super::search_rows;
use super::semantic::{self, SemanticModel};
use super::settings_agent;
use super::settings_codex;
use crate::acting::Acting;
use crate::appearance;
use crate::chat::{history, keep_finished};
use crate::dock;
use crate::remembered::Memory;
use crate::search::shortcut::{self, Slot};
use crate::switches::restart::Area;
use crate::welcome::updates;

#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    Toggle {
        on: bool,
        inverted: bool,
    },
    Choice {
        options: Vec<(&'static str, &'static str)>,
        selected: String,
    },
    List {
        options: Vec<(&'static str, &'static str)>,
        selected: String,
    },
    Stepper {
        value: i64,
        min: i64,
        max: i64,
        step: i64,
        unit: Unit,
    },
    ReadOnly {
        value: String,
        note: Option<String>,
    },
    Daemon {
        area: Area,
        on: Option<bool>,
    },
    Shortcut(shortcut::Slot, shortcut::Setting),
    Categories(Vec<(Category, bool)>),
    ClaudeAccounts(Vec<super::delegate_rows::Line>),
    PoolAccounts(Vec<super::delegate_pool_rows::PoolLine>),
    Semantic(SemanticModel),
    Press(Press),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    PlaySound,
    OpenNotificationSettings,
    ManageEndpoints,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Percent,
    Minutes,
    Gigabytes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Daemon {
    pub acting: Acting,
    pub bridge: Option<bool>,
    pub accounts: Option<bool>,
    pub vault: Option<bool>,
    pub install: Option<bool>,
    pub machines: Option<bool>,
    pub bots: Option<bool>,
    pub memory: Memory,
}

impl Daemon {
    pub fn detached() -> Daemon {
        Daemon {
            acting: Acting::Detached,
            bridge: None,
            accounts: None,
            vault: None,
            install: None,
            machines: None,
            bots: None,
            memory: Memory::Kept,
        }
    }

    fn on(&self, area: Area) -> Option<bool> {
        match area {
            Area::Acting => match self.acting {
                Acting::On => Some(true),
                Acting::Off => Some(false),
                Acting::Detached | Acting::Restarting => None,
            },
            Area::Bridge => self.bridge,
            Area::Accounts => self.accounts,
            Area::Vault => self.vault,
            Area::Install => self.install,
            Area::Machines => self.machines,
            Area::Bots => self.bots,
        }
    }
}

const DAEMON_ROWS: [(Area, Text); 7] = [
    (Area::Acting, t::settings::ACT_ON_SESSIONS),
    (Area::Bridge, t::settings::PHONE_BRIDGE),
    (Area::Accounts, t::settings::LOGINS_AND_LANES),
    (Area::Vault, t::settings::SECRET_VAULT),
    (Area::Install, t::settings::INSTALL_HOOKS_AND_SKILLS),
    (Area::Machines, t::settings::MACHINES_FOR_AGENTS),
    (Area::Bots, t::settings::MAINTAINER_BOTS),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: &'static str,
    pub title: &'static str,
    pub field: Field,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub title: &'static str,
    pub rows: Vec<Row>,
    pub footer: Option<&'static str>,
}

const AWAKE_MODES: [(&str, Text); 3] = [
    ("off", t::settings::MODE_OFF),
    ("on", t::settings::MODE_ON),
    ("whileWorking", t::settings::MODE_WHILE_WORKING),
];
const WIDTHS: [(&str, Text); 3] = [
    ("small", t::settings::NOTCH_WIDTH_SMALL),
    ("medium", t::settings::NOTCH_WIDTH_MEDIUM),
    ("large", t::settings::NOTCH_WIDTH_LARGE),
];
const CLAUDE_LIMIT_MODES: [(&str, Text); 3] = [
    ("off", t::settings::LIMIT_MODE_OFF),
    ("notify", t::settings::LIMIT_MODE_NOTIFY),
    ("notifyAndSwitch", t::settings::LIMIT_MODE_NOTIFY_AND_SWITCH),
];
const CODEX_LIMIT_MODES: [(&str, Text); 3] = [
    ("off", t::settings::CODEX_LIMIT_MODE_OFF),
    ("notify", t::settings::CODEX_LIMIT_MODE_NOTIFY),
    (
        "notifyAndSwitch",
        t::settings::CODEX_LIMIT_MODE_NOTIFY_AND_SWITCH,
    ),
];
const ANTIGRAVITY_LIMIT_MODES: [(&str, Text); 3] = [
    ("off", t::settings::ANTIGRAVITY_LIMIT_MODE_OFF),
    ("notify", t::settings::ANTIGRAVITY_LIMIT_MODE_NOTIFY),
    (
        "notifyAndSwitch",
        t::settings::ANTIGRAVITY_LIMIT_MODE_NOTIFY_AND_SWITCH,
    ),
];

const ANTIGRAVITY_CHANNELS: [(&str, Text); 4] = [
    ("acp", t::settings::ANTIGRAVITY_CHANNEL_ACP),
    ("app", t::settings::ANTIGRAVITY_CHANNEL_APP),
    ("remote", t::settings::ANTIGRAVITY_CHANNEL_REMOTE),
    ("sidecar", t::settings::ANTIGRAVITY_CHANNEL_SIDECAR),
];

const REMOTE_PLACES: [(&str, Text); 2] = [
    ("panel", t::settings::ANTIGRAVITY_REMOTE_IN_PANEL),
    ("browser", t::settings::ANTIGRAVITY_REMOTE_IN_BROWSER),
];

pub(super) fn kebab(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out.split('-')
        .map(|word| match word.chars().next() {
            Some(c) if c.is_ascii_digit() => format!("v{word}"),
            _ => word.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("-")
}

pub fn title_key(setting: &str) -> String {
    format!("settings-{}", kebab(setting))
}

pub fn choice_key(setting: &str, value: &str) -> String {
    format!("settings-{}-{}", kebab(setting), kebab(value))
}

pub(super) fn value(read: &dyn Fn(&str) -> Option<Value>, key: &str) -> Option<Value> {
    read(key).or_else(|| spec(key).and_then(|s| s.default_value()))
}

pub fn chrome_row(read: &dyn Fn(&str) -> Option<Value>) -> Row {
    toggle(read, "claudeUseChrome", t::settings::claude_use_chrome())
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn skills_auto_update_row(read: &dyn Fn(&str) -> Option<Value>) -> Row {
    toggle(
        read,
        notchling_engine::settings::keys::SKILLS_AUTO_UPDATE,
        t::settings::skills_auto_update(),
    )
}

pub(super) fn agent_share_skills_row(read: &dyn Fn(&str) -> Option<Value>) -> Row {
    toggle(
        read,
        "agentShareClaudeSkills",
        t::settings::agent_share_claude_skills(),
    )
}

pub(super) fn toggle(
    read: &dyn Fn(&str) -> Option<Value>,
    key: &'static str,
    title: &'static str,
) -> Row {
    Row {
        key,
        title,
        field: Field::Toggle {
            on: value(read, key).and_then(|v| v.as_bool()).unwrap_or(false),
            inverted: false,
        },
    }
}

pub(super) fn choice(
    read: &dyn Fn(&str) -> Option<Value>,
    key: &'static str,
    title: &'static str,
    options: &[(&'static str, Text)],
) -> Row {
    let selected = value(read, key)
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    Row {
        key,
        title,
        field: Field::Choice {
            options: options
                .iter()
                .map(|(value, label)| (*value, label.get()))
                .collect(),
            selected,
        },
    }
}

fn shortcut_row(read: &dyn Fn(&str) -> Option<Value>, slot: Slot, title: &'static str) -> Row {
    let setting = slot.setting(value(read, slot.key()).as_ref());
    Row {
        key: slot.key(),
        title,
        field: Field::Shortcut(slot, setting),
    }
}

fn semantic_row(read: &dyn Fn(&str) -> Option<Value>) -> Row {
    let flag = |key: &str| value(read, key).and_then(|v| v.as_bool()).unwrap_or(false);
    Row {
        key: semantic::KEY,
        title: t::settings::semantic_search(),
        field: Field::Semantic(semantic::model(
            flag(semantic::KEY),
            flag(semantic::PAUSED_KEY),
            &Value::Null,
        )),
    }
}

fn delegation_section(read: &dyn Fn(&str) -> Option<Value>) -> Section {
    Section {
        title: t::settings::section_delegation(),
        rows: [
            vec![
                toggle(read, DELEGATE_CODEX, t::settings::delegate_codex()),
                toggle(read, DELEGATE_AGY, t::settings::delegate_agy()),
                toggle(read, DELEGATE_CLAUDE, t::settings::delegate_claude()),
                toggle(read, DELEGATE_AGENT, t::settings::delegate_agent()),
            ],
            super::settings_disk::rows(read),
        ]
        .concat(),
        footer: Some(t::settings::footer_delegation()),
    }
}

pub(super) fn limit_section(read: &dyn Fn(&str) -> Option<Value>) -> Section {
    let switching = ["limitMode", "codexLimitMode", "antigravityLimitMode"]
        .iter()
        .any(|k| {
            value(read, k).and_then(|v| v.as_str().map(str::to_owned))
                == Some("notifyAndSwitch".into())
        });
    let mut limits = vec![
        choice(
            read,
            "limitMode",
            t::settings::limit_mode(),
            &CLAUDE_LIMIT_MODES,
        ),
        choice(
            read,
            "codexLimitMode",
            t::settings::codex_limit_mode(),
            &CODEX_LIMIT_MODES,
        ),
        choice(
            read,
            "antigravityLimitMode",
            t::settings::antigravity_limit_mode(),
            &ANTIGRAVITY_LIMIT_MODES,
        ),
    ];
    if switching {
        let (min, max) = spec("limitSwitchAt")
            .and_then(|s| s.range)
            .unwrap_or((80, 99));
        limits.push(Row {
            key: "limitSwitchAt",
            title: t::settings::limit_switch_at(),
            field: Field::Stepper {
                value: value(read, "limitSwitchAt")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(95)
                    .clamp(min, max),
                min,
                max,
                step: 1,
                unit: Unit::Percent,
            },
        });
    }
    Section {
        title: t::settings::section_account_limit(),
        rows: limits,
        footer: Some(t::settings::footer_account_limit()),
    }
}

pub fn shared_agent_sections(read: &dyn Fn(&str) -> Option<Value>) -> Vec<Section> {
    vec![limit_section(read)]
}

pub fn tool_sections(tool: Tool, read: &dyn Fn(&str) -> Option<Value>) -> Vec<Section> {
    tool_sections_with(tool, read, &[])
}

pub fn tool_sections_with(
    tool: Tool,
    read: &dyn Fn(&str) -> Option<Value>,
    endpoints: &[crate::accounts::agent::Endpoint],
) -> Vec<Section> {
    match tool {
        Tool::NotchlingAgent => vec![settings_agent::section(read, endpoints)],
        Tool::ClaudeCode => vec![Section {
            title: t::settings::section_claude_code(),
            rows: vec![
                toggle(read, "answerFromNotch", t::settings::answer_from_notch()),
                toggle(read, "keepPages", t::settings::keep_pages()),
            ],
            footer: None,
        }],
        Tool::Codex => vec![settings_codex::section(read)],
        Tool::Antigravity => vec![Section {
            title: t::settings::section_antigravity(),
            rows: vec![
                list(
                    read,
                    "antigravityChannel",
                    t::settings::antigravity_channel(),
                    &ANTIGRAVITY_CHANNELS,
                ),
                choice(
                    read,
                    "antigravityRemoteIn",
                    t::settings::antigravity_remote_in(),
                    &REMOTE_PLACES,
                ),
            ],
            footer: Some(t::settings::footer_antigravity()),
        }],
    }
}

#[cfg(test)]
pub fn every_section(read: &dyn Fn(&str) -> Option<Value>, daemon: &Daemon) -> Vec<Section> {
    let mut all = sections(read, daemon);
    all.extend(shared_agent_sections(read));
    for tool in Tool::ALL {
        all.extend(tool_sections(tool, read));
    }
    all
}

fn list(
    read: &dyn Fn(&str) -> Option<Value>,
    key: &'static str,
    title: &'static str,
    options: &[(&'static str, Text)],
) -> Row {
    let mut row = choice(read, key, title, options);
    if let Field::Choice { options, selected } = row.field {
        row.field = Field::List { options, selected };
    }
    row
}

pub fn sections(read: &dyn Fn(&str) -> Option<Value>, daemon: &Daemon) -> Vec<Section> {
    let mut show_notch = toggle(read, "hideNotch", t::settings::hide_notch());
    if let Field::Toggle { on, inverted } = &mut show_notch.field {
        *on = !*on;
        *inverted = true;
    }
    vec![
        Section {
            title: t::settings::section_general(),
            rows: vec![
                choice(
                    read,
                    appearance::KEY,
                    t::settings::appearance(),
                    &appearance::CHOICES,
                ),
                toggle(read, updates::SETTING_KEY, t::settings::check_for_updates()),
                toggle(
                    read,
                    updates::DOWNLOAD_KEY,
                    t::settings::download_updates_automatically(),
                ),
                toggle(read, "showWhatsNew", t::settings::show_whats_new()),
                toggle(read, dock::KEY, t::settings::show_in_dock()),
                super::settings_github::poll_row(read),
            ],
            footer: None,
        },
        Section {
            title: t::settings::section_search(),
            rows: [
                vec![
                    shortcut_row(read, Slot::Search, t::settings::search_shortcut()),
                    shortcut_row(read, Slot::Inbox, t::settings::inbox_shortcut()),
                ],
                vec![semantic_row(read)],
                search_rows::rows(read),
            ]
            .concat(),
            footer: Some(t::settings::footer_search()),
        },
        Section {
            title: t::settings::section_daemon(),
            rows: DAEMON_ROWS
                .iter()
                .map(|(area, title)| Row {
                    key: "",
                    title: title.get(),
                    field: Field::Daemon {
                        area: *area,
                        on: daemon.on(*area),
                    },
                })
                .collect(),
            footer: Some(match daemon.memory {
                Memory::Kept => t::settings::footer_daemon(),
                Memory::NotKept => t::settings::switches_unsaved(),
                Memory::OffMayReturn => t::settings::switches_off_may_return(),
            }),
        },
        delegation_section(read),
        Section {
            title: t::settings::section_keep_mac_awake(),
            rows: vec![
                choice(read, "mode", t::settings::mode(), &AWAKE_MODES),
                toggle(read, "keepDisplayOn", t::settings::keep_display_on()),
                toggle(
                    read,
                    "continueAfterSleep",
                    t::settings::continue_after_sleep(),
                ),
                toggle(
                    read,
                    "continueAfterNetworkLoss",
                    t::settings::continue_after_network_loss(),
                ),
                toggle(
                    read,
                    "continueAfterRestart",
                    t::settings::continue_after_restart(),
                ),
            ],
            footer: Some(t::settings::footer_keep_mac_awake()),
        },
        Section {
            title: t::settings::section_notch(),
            rows: vec![
                show_notch,
                choice(read, "notchWidth", t::settings::notch_width(), &WIDTHS),
                toggle(read, "showPet", t::settings::show_pet()),
                toggle(read, "showLastReply", t::settings::show_last_reply()),
                toggle(read, "replyFromNotch", t::settings::reply_from_notch()),
            ],
            footer: None,
        },
        super::settings_attention::section(
            read,
            super::settings_attention::notch_shown(read),
            super::settings_attention::denied(),
        ),
        Section {
            title: t::settings::section_chat(),
            rows: vec![
                choice(
                    read,
                    history::KEY,
                    t::settings::chat_history(),
                    &history::CHOICES,
                ),
                choice(
                    read,
                    keep_finished::KEY,
                    t::settings::keep_finished_sessions(),
                    &keep_finished::CHOICES,
                ),
            ],
            footer: Some(t::settings::footer_chat()),
        },
    ]
}

pub fn change(row: &Row, option: &str) -> Option<(&'static str, Value)> {
    match &row.field {
        Field::Toggle { on, inverted } => {
            let shown = !*on;
            Some((row.key, json!(if *inverted { !shown } else { shown })))
        }
        Field::Choice { options, .. } | Field::List { options, .. } => options
            .iter()
            .find(|(v, _)| *v == option)
            .map(|(v, _)| (row.key, json!(v))),
        Field::Stepper {
            value,
            min,
            max,
            step,
            ..
        } => {
            let step = match option {
                "+1" => *step,
                "-1" => -*step,
                _ => return None,
            };
            Some((row.key, json!((value + step).clamp(*min, *max))))
        }
        Field::Categories(rows) => search_rows::change(rows, option),
        Field::ClaudeAccounts(rows) => super::delegate_rows::change(rows, option),
        Field::PoolAccounts(rows) => super::delegate_pool_rows::change(row.key, rows, option),
        Field::Semantic(model) => semantic::change(model, option),
        Field::ReadOnly { .. } | Field::Daemon { .. } | Field::Shortcut(..) | Field::Press(_) => {
            None
        }
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
