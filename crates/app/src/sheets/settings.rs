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
use crate::acting::Acting;
use crate::appearance;
use crate::chat::{history, keep_finished};
use crate::dock;
use crate::search::shortcut;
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
    Shortcut(shortcut::Setting),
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
        }
    }

    fn on(&self, area: Area) -> Option<bool> {
        match area {
            Area::Acting => match self.acting {
                Acting::On => Some(true),
                Acting::Off => Some(false),
                Acting::Detached => None,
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

fn toggle(read: &dyn Fn(&str) -> Option<Value>, key: &'static str, title: &'static str) -> Row {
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
    endpoints: &[String],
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
        Tool::Codex => vec![Section {
            title: t::settings::section_codex(),
            rows: vec![
                toggle(read, "codexNetwork", t::settings::codex_network()),
                toggle(read, "codexUseChrome", t::settings::codex_use_chrome()),
            ],
            footer: None,
        }],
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
                vec![Row {
                    key: shortcut::KEY,
                    title: t::settings::search_shortcut(),
                    field: Field::Shortcut(
                        value(read, shortcut::KEY)
                            .map(|v| shortcut::Setting::from_value(&v))
                            .unwrap_or(shortcut::Setting::DEFAULT),
                    ),
                }],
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
            footer: Some(t::settings::footer_daemon()),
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
        Field::ReadOnly { .. } | Field::Daemon { .. } | Field::Shortcut(_) | Field::Press(_) => {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn with(acting: Acting) -> Daemon {
        Daemon {
            acting,
            ..Daemon::detached()
        }
    }

    fn rows_of(read: &dyn Fn(&str) -> Option<Value>, acting: Acting) -> Vec<Row> {
        every_section(read, &with(acting))
            .into_iter()
            .flat_map(|s| s.rows)
            .collect()
    }

    fn row(rows: &[Row], key: &str) -> Row {
        rows.iter()
            .find(|r| r.key == key)
            .cloned()
            .unwrap_or_else(|| panic!("{key}"))
    }

    #[test]
    fn the_delegation_section_has_one_switch_per_tool_on_until_turned_off() {
        let section = delegation_section(&|_| None);
        assert_eq!(section.title, "Delegation");
        assert!(section.footer.is_some());
        let titles: Vec<&str> = section.rows.iter().take(4).map(|r| r.title).collect();
        assert_eq!(
            titles,
            [
                "Delegate to Codex",
                "Delegate to Antigravity",
                "Delegate to Claude",
                "Delegate to Notchling Agent"
            ]
        );
        for (row, key) in section.rows.iter().zip([
            "delegateCodex",
            "delegateAgy",
            "delegateClaude",
            "delegateAgent",
        ]) {
            assert_eq!(row.key, key);
            assert_eq!(
                row.field,
                Field::Toggle {
                    on: true,
                    inverted: false
                }
            );
            assert_eq!(change(row, ""), Some((key, json!(false))));
        }
        let saved = |key: &str| (key == "delegateAgy").then_some(json!(false));
        let rows = delegation_section(&saved).rows;
        assert_eq!(
            rows[0].field,
            Field::Toggle {
                on: true,
                inverted: false
            }
        );
        assert_eq!(
            rows[1].field,
            Field::Toggle {
                on: false,
                inverted: false
            }
        );
        assert_eq!(change(&rows[1], ""), Some(("delegateAgy", json!(true))));
    }

    #[test]
    fn the_agent_skills_toggle_defaults_on_and_can_be_turned_off() {
        let row = agent_share_skills_row(&|_| None);
        assert_eq!(row.title, "Let Notchling Agent use Claude Code's skills");
        assert_eq!(
            change(&row, ""),
            Some(("agentShareClaudeSkills", json!(false)))
        );
        let saved = agent_share_skills_row(&|_| Some(json!(false)));
        assert_eq!(
            change(&saved, ""),
            Some(("agentShareClaudeSkills", json!(true)))
        );
    }

    #[test]
    fn the_startup_update_toggle_defaults_on_and_can_be_turned_off() {
        let row = skills_auto_update_row(&|_| None);
        assert_eq!(row.title, "Keep Notchling's skills up to date");
        assert_eq!(change(&row, ""), Some(("skillsAutoUpdate", json!(false))));
        let saved = skills_auto_update_row(&|_| Some(json!(false)));
        assert_eq!(change(&saved, ""), Some(("skillsAutoUpdate", json!(true))));
    }

    #[test]
    fn an_empty_store_shows_the_defaults() {
        let rows = rows_of(&|_| None, Acting::Off);
        assert_eq!(
            row(&rows, "showPet").field,
            Field::Toggle {
                on: true,
                inverted: false
            }
        );
        assert_eq!(
            row(&rows, "hideNotch").field,
            Field::Toggle {
                on: true,
                inverted: true
            },
            "hideNotch false shows the notch"
        );
        let Field::Choice { selected, .. } = row(&rows, "notchWidth").field else {
            panic!()
        };
        assert_eq!(selected, "medium");
        assert_eq!(
            row(&rows, "limitSwitchAt").field,
            Field::Stepper {
                value: 95,
                min: 80,
                max: 99,
                step: 1,
                unit: Unit::Percent
            }
        );
        for r in rows.iter().filter(|r| !r.key.is_empty()) {
            assert!(spec(r.key).is_some(), "{}", r.key);
        }
    }

    #[test]
    fn stored_values_win_and_the_stepper_hides_without_switching() {
        let store: HashMap<&str, Value> = [
            ("limitMode", json!("notify")),
            ("codexLimitMode", json!("off")),
            ("showPet", json!(false)),
            ("mode", json!("whileWorking")),
        ]
        .into_iter()
        .collect();
        let read = |k: &str| store.get(k).cloned();
        let rows = rows_of(&read, Acting::On);
        assert!(rows.iter().all(|r| r.key != "limitSwitchAt"));
        assert_eq!(
            row(&rows, "showPet").field,
            Field::Toggle {
                on: false,
                inverted: false
            }
        );
        let Field::Choice { selected, options } = row(&rows, "antigravityLimitMode").field else {
            panic!()
        };
        assert_eq!(selected, "notify");
        assert_eq!(options.len(), 3, "Antigravity switches too");
    }

    #[test]
    fn the_daemons_switches_follow_the_app_wide_sections_with_what_it_said() {
        let daemon = Daemon {
            acting: Acting::On,
            bridge: Some(false),
            accounts: Some(true),
            vault: None,
            install: Some(false),
            machines: Some(true),
            bots: Some(false),
        };
        let first = sections(&|_| None, &daemon).remove(2);
        assert_eq!(first.title, "Permissions");
        let fields: Vec<Field> = first.rows.iter().map(|r| r.field.clone()).collect();
        assert_eq!(
            fields,
            [
                Field::Daemon {
                    area: Area::Acting,
                    on: Some(true)
                },
                Field::Daemon {
                    area: Area::Bridge,
                    on: Some(false)
                },
                Field::Daemon {
                    area: Area::Accounts,
                    on: Some(true)
                },
                Field::Daemon {
                    area: Area::Vault,
                    on: None
                },
                Field::Daemon {
                    area: Area::Install,
                    on: Some(false)
                },
                Field::Daemon {
                    area: Area::Machines,
                    on: Some(true)
                },
                Field::Daemon {
                    area: Area::Bots,
                    on: Some(false)
                },
            ]
        );
        assert_eq!(change(&first.rows[0], ""), None, "not a settings key");
        let off = sections(&|_| None, &with(Acting::Off)).remove(2);
        assert_eq!(
            off.rows[0].field,
            Field::Daemon {
                area: Area::Acting,
                on: Some(false)
            }
        );
        let none = sections(&|_| None, &Daemon::detached()).remove(2);
        assert!(none
            .rows
            .iter()
            .all(|r| matches!(r.field, Field::Daemon { on: None, .. })));
    }

    #[test]
    fn the_general_section_offers_appearance_with_system_the_default() {
        let general = sections(&|_| None, &with(Acting::Off)).remove(0);
        assert_eq!(general.title, "General");
        assert_eq!(general.rows.len(), 6);
        let row = &general.rows[0];
        assert_eq!(row.title, "Appearance");
        let Field::Choice { selected, options } = row.field.clone() else {
            panic!("a choice");
        };
        assert_eq!(selected, "system");
        let names: Vec<&str> = options.iter().map(|(_, label)| *label).collect();
        assert_eq!(names, ["System", "Light", "Dark"]);
        assert_eq!(change(row, "dark"), Some(("appearance", json!("dark"))));
        assert_eq!(change(row, "sepia"), None);
    }

    #[test]
    fn check_github_every_is_a_general_stepper_from_two_to_sixty_starting_at_five() {
        let general = sections(&|_| None, &with(Acting::Off)).remove(0);
        let row = &general.rows[5];
        assert_eq!(row.key, "githubPollMinutes");
        assert_eq!(row.title, "Check GitHub Every");
        assert!(matches!(
            row.field,
            Field::Stepper {
                value: 5,
                min: 2,
                max: 60,
                step: 1,
                unit: Unit::Minutes
            }
        ));
        assert_eq!(change(row, "+1"), Some(("githubPollMinutes", json!(6))));
        let low = |k: &str| (k == "githubPollMinutes").then_some(json!(2));
        let bottom = sections(&low, &with(Acting::Off)).remove(0).rows.remove(5);
        assert_eq!(change(&bottom, "-1"), Some(("githubPollMinutes", json!(2))));
        let high = |k: &str| (k == "githubPollMinutes").then_some(json!(99));
        let top = sections(&high, &with(Acting::Off)).remove(0).rows.remove(5);
        assert!(matches!(top.field, Field::Stepper { value: 60, .. }));
    }

    #[test]
    fn checking_for_updates_is_a_general_toggle_that_starts_on() {
        let general = sections(&|_| None, &with(Acting::Off)).remove(0);
        let row = &general.rows[1];
        assert_eq!(row.key, "checkForUpdates");
        assert_eq!(row.title, "Check for updates automatically");
        assert!(matches!(
            row.field,
            Field::Toggle {
                on: true,
                inverted: false
            }
        ));
        assert_eq!(change(row, ""), Some(("checkForUpdates", json!(false))));
        let off = sections(
            &|k| (k == "checkForUpdates").then_some(json!(false)),
            &with(Acting::Off),
        )
        .remove(0);
        assert!(matches!(off.rows[1].field, Field::Toggle { on: false, .. }));
    }

    #[test]
    fn show_whats_new_is_a_general_toggle_that_starts_on() {
        let general = sections(&|_| None, &with(Acting::Off)).remove(0);
        let row = &general.rows[3];
        assert_eq!(row.key, "showWhatsNew");
        assert_eq!(row.title, "Show What's New After Updates");
        assert!(matches!(
            row.field,
            Field::Toggle {
                on: true,
                inverted: false
            }
        ));
        assert_eq!(change(row, ""), Some(("showWhatsNew", json!(false))));
    }

    #[test]
    fn show_in_dock_is_a_general_toggle_that_starts_on() {
        let general = sections(&|_| None, &with(Acting::Off)).remove(0);
        let row = &general.rows[4];
        assert_eq!(row.key, "showInDock");
        assert_eq!(row.title, "Show in Dock");
        assert!(matches!(
            row.field,
            Field::Toggle {
                on: true,
                inverted: false
            }
        ));
        assert_eq!(change(row, ""), Some(("showInDock", json!(false))));
        let off = sections(
            &|k| (k == "showInDock").then_some(json!(false)),
            &with(Acting::Off),
        )
        .remove(0);
        assert!(matches!(off.rows[4].field, Field::Toggle { on: false, .. }));
    }

    #[test]
    fn the_app_wide_sections_come_first_and_chat_is_last() {
        let titles: Vec<&str> = sections(&|_| None, &with(Acting::Off))
            .iter()
            .map(|s| s.title)
            .collect();
        assert_eq!(
            titles,
            [
                "General",
                "Search",
                "Permissions",
                "Delegation",
                "Keep Mac Awake",
                "Notch",
                "Attention",
                "Chat"
            ]
        );
        let rows = rows_of(&|_| None, Acting::Off);
        let history = row(&rows, "chatHistory");
        assert_eq!(history.title, "Conversation history to load");
        let Field::Choice { selected, options } = history.field.clone() else {
            panic!()
        };
        assert_eq!(selected, "4mb", "four megabytes until chosen");
        let values: Vec<&str> = options.iter().map(|(v, _)| *v).collect();
        assert_eq!(values, ["2mb", "4mb", "8mb", "16mb"]);
        assert_eq!(
            change(&history, "16mb"),
            Some(("chatHistory", json!("16mb")))
        );
        assert_eq!(change(&history, "1gb"), None);
        let keep = row(&rows, "keepFinishedSessions");
        assert_eq!(keep.title, "Keep Finished Sessions");
        let Field::Choice { selected, options } = keep.field.clone() else {
            panic!()
        };
        assert_eq!(selected, "1d", "one day until chosen");
        let values: Vec<&str> = options.iter().map(|(v, _)| *v).collect();
        assert_eq!(values, ["1d", "7d", "30d"]);
        assert_eq!(
            change(&keep, "7d"),
            Some(("keepFinishedSessions", json!("7d")))
        );
        assert_eq!(change(&keep, "90d"), None);
    }

    #[test]
    fn the_search_shortcut_shows_control_option_p_until_chosen() {
        let rows = rows_of(&|_| None, Acting::Off);
        let shown = row(&rows, "searchShortcut");
        assert_eq!(shown.title, "Search Shortcut");
        assert_eq!(shown.field, Field::Shortcut(shortcut::Setting::DEFAULT));
        assert_eq!(change(&shown, "alt+space"), None, "the recorder writes it");
        let store: HashMap<&str, Value> = [("searchShortcut", json!("off"))].into_iter().collect();
        let read = |k: &str| store.get(k).cloned();
        let off = row(&rows_of(&read, Acting::Off), "searchShortcut");
        assert_eq!(off.field, Field::Shortcut(shortcut::Setting::Off));
        let store: HashMap<&str, Value> = [("searchShortcut", json!("alt+space"))]
            .into_iter()
            .collect();
        let read = |k: &str| store.get(k).cloned();
        let Field::Shortcut(set) = row(&rows_of(&read, Acting::Off), "searchShortcut").field else {
            panic!()
        };
        assert_eq!(set.label(), "⌥Space");
    }

    #[test]
    fn changes_write_the_stored_value() {
        let rows = rows_of(&|_| None, Acting::Off);
        assert_eq!(
            change(&row(&rows, "showPet"), ""),
            Some(("showPet", json!(false)))
        );
        assert_eq!(
            change(&row(&rows, "hideNotch"), ""),
            Some(("hideNotch", json!(true)))
        );
        assert_eq!(
            change(&row(&rows, "notchWidth"), "large"),
            Some(("notchWidth", json!("large")))
        );
        assert_eq!(change(&row(&rows, "notchWidth"), "huge"), None);
        let step = row(&rows, "limitSwitchAt");
        assert_eq!(change(&step, "+1"), Some(("limitSwitchAt", json!(96))));
        assert_eq!(change(&step, "-1"), Some(("limitSwitchAt", json!(94))));
        assert_eq!(change(&step, "x"), None);
        let top = Row {
            field: Field::Stepper {
                value: 99,
                min: 80,
                max: 99,
                step: 1,
                unit: Unit::Percent,
            },
            ..step
        };
        assert_eq!(change(&top, "+1"), Some(("limitSwitchAt", json!(99))));
    }
}
