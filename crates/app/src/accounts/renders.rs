use std::collections::BTreeMap;

use notchling_engine::cost::summary::{AccountCost, DayCost, ModelStat, NameCost, Summary};
use notchling_engine::limits::report::{Bar, BarKind, Group, UsageReport};
use notchling_engine::providers::usage::{Reached, Standing};

use super::agent::{Endpoint, Probe};
use super::store::Snapshot;
use super::wire::{
    AddProgress, ClaudeAccount, ClaudeList, ClaudeUsage, CostReply, Lane, LimitProvider,
    LimitsStatus, Provider, ProviderAccount, ProviderList, Window,
};
use crate::switches::Switches;
use crate::views::ViewSpec;

pub const NOW: f64 = 1_800_000_000.0;

pub const WINDOW_MIN: (f32, f32) = (800.0, 480.0);

pub const MENU_RENDER: &str = "accounts-window-menu";

pub const SIGNED_OUT_RENDER: &str = "accounts-window-signed-out";

pub const NARROW_RENDER: &str = "accounts-sheet-narrow";

pub const VIEWS: [ViewSpec; 11] = [
    ViewSpec {
        name: "accounts-window",
        size: (960.0, 640.0),
        about: "the Accounts window: providers and filters in the Sidebar, every account as a compact row, the first one's limits and actions in the Details Panel, accounts switch on (made-up data)",
    },
    ViewSpec {
        name: "accounts-sheet",
        size: (960.0, 560.0),
        about: "the Accounts sheet as Chat shows it, with its close button (made-up data)",
    },
    ViewSpec {
        name: NARROW_RENDER,
        size: (600.0, 560.0),
        about: "the Accounts sheet too narrow for its side panes: the filters in a strip over the list and the picked account's details under its row (made-up data)",
    },
    ViewSpec {
        name: MENU_RENDER,
        size: (960.0, 640.0),
        about: "the Accounts window on Claude Desktop with the team account picked: its Remove from List… button in the Details Panel (made-up data)",
    },
    ViewSpec {
        name: "accounts-window-off",
        size: (960.0, 640.0),
        about: "the Accounts window with the accounts switch off: lists show, controls say why (made-up data)",
    },
    ViewSpec {
        name: SIGNED_OUT_RENDER,
        size: (960.0, 640.0),
        about: "the Accounts window on the Signed Out filter: the signed-out account's notice and its Sign In Again button in the Details Panel (made-up data)",
    },
    ViewSpec {
        name: "accounts-window-codex",
        size: (960.0, 640.0),
        about: "the Accounts window with Codex picked in the Sidebar, a sign-in waiting under the list (made-up data)",
    },
    ViewSpec {
        name: "accounts-window-agent",
        size: (960.0, 640.0),
        about: "the Accounts window with Agent picked in the Sidebar: a working, a failed and an untested endpoint (made-up data)",
    },
    ViewSpec {
        name: "accounts-endpoint-form",
        size: (960.0, 640.0),
        about: "Agent picked in the Accounts Sidebar with the Add Endpoint form open on a preset that needs a key (made-up data)",
    },
    ViewSpec {
        name: "limit-bars",
        size: (420.0, 460.0),
        about: "grouped limit bars in every fill, and the Chat header's meters (made-up data)",
    },
    ViewSpec {
        name: "cost",
        size: (960.0, 900.0),
        about: "the Token Cost page in the right two panes, Token Cost picked in the Sidebar, over a made-up summary",
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Claude,
    Off,
    Codex,
    Agent,
    AgentForm,
    LimitBars,
    Cost,
}

pub fn shown(name: &str) -> Option<Shown> {
    Some(match name {
        "accounts-window" | "accounts-sheet" | NARROW_RENDER | MENU_RENDER | SIGNED_OUT_RENDER => {
            Shown::Claude
        }
        "accounts-window-off" => Shown::Off,
        "accounts-window-codex" => Shown::Codex,
        "accounts-window-agent" => Shown::Agent,
        "accounts-endpoint-form" => Shown::AgentForm,
        "limit-bars" => Shown::LimitBars,
        "cost" => Shown::Cost,
        _ => return None,
    })
}

pub fn switches(shown: Shown) -> Switches {
    match shown {
        Shown::Off => Switches::all_off(),
        _ => Switches::all_on(),
    }
}

fn bar(label: &str, kind: BarKind, percent: f64, resets_in: Option<f64>) -> Bar {
    Bar {
        projected: false,
        label: label.into(),
        kind,
        percent,
        resets_at: resets_in.map(|s| NOW + s),
    }
}

pub fn codex_report() -> UsageReport {
    UsageReport {
        groups: vec![Group {
            name: Some("Codex".into()),
            bars: vec![
                bar(
                    "5h",
                    BarKind::Session,
                    41.0,
                    Some(2.0 * 3600.0 + 13.0 * 60.0),
                ),
                bar("Week", BarKind::Week, 73.0, Some(3.0 * 86_400.0)),
            ],
        }],
        fetched: NOW,
    }
}

pub fn codex_standing() -> Standing {
    Standing {
        reached: Some(Reached::Credits),
        credits: None,
    }
}

pub fn claude_report() -> UsageReport {
    UsageReport {
        groups: vec![Group {
            name: None,
            bars: vec![
                bar("5 hours", BarKind::Session, 12.0, Some(4.0 * 3600.0)),
                bar("Week", BarKind::Week, 58.0, Some(2.0 * 86_400.0)),
            ],
        }],
        fetched: NOW,
    }
}

pub fn antigravity_report() -> UsageReport {
    UsageReport {
        groups: vec![
            Group {
                name: Some("Gemini 3 Pro".into()),
                bars: vec![
                    bar("5h", BarKind::Session, 92.0, Some(40.0 * 60.0)),
                    bar("Week", BarKind::Week, 35.0, Some(5.0 * 86_400.0)),
                ],
            },
            Group {
                name: Some("Claude".into()),
                bars: vec![bar("5h", BarKind::Session, 12.0, Some(4.0 * 3600.0))],
            },
        ],
        fetched: NOW,
    }
}

fn cost_reply() -> CostReply {
    let days: Vec<DayCost> = (0..30)
        .map(|i| DayCost {
            day: format!("2026-10-{:02}", 10 + i % 20),
            cost: [1.2, 3.4, 0.6, 4.8, 2.1, 0.0, 5.3][i % 7],
        })
        .collect();
    let summary = Summary {
        days,
        today: 5.3,
        week: 17.4,
        month: 61.9,
        models: vec![],
        model_detail: vec![
            ModelStat {
                name: "Opus 5.5".into(),
                cost: 48.1,
                percent: 77.7,
                input: 812_000.0,
                output: 96_000.0,
                cache_read: 14_200_000.0,
                cache_write: 1_300_000.0,
            },
            ModelStat {
                name: "Sonnet 5.5".into(),
                cost: 11.2,
                percent: 18.1,
                input: 2_100_000.0,
                output: 240_000.0,
                cache_read: 9_800_000.0,
                cache_write: 600_000.0,
            },
            ModelStat {
                name: "gpt-5.3-codex".into(),
                cost: 2.6,
                percent: 4.2,
                input: 400_000.0,
                output: 50_000.0,
                cache_read: 0.0,
                cache_write: 0.0,
            },
        ],
        projects: vec![
            NameCost {
                name: "notchling".into(),
                cost: 40.2,
            },
            NameCost {
                name: "phone-app".into(),
                cost: 21.7,
            },
        ],
        accounts: vec![
            AccountCost {
                id: "a1".into(),
                cost: 44.0,
            },
            AccountCost {
                id: "a2".into(),
                cost: 12.9,
            },
            AccountCost {
                id: String::new(),
                cost: 5.0,
            },
        ],
        channels: vec![
            NameCost {
                name: "Claude Code".into(),
                cost: 59.3,
            },
            NameCost {
                name: "Codex".into(),
                cost: 2.6,
            },
            NameCost {
                name: "Antigravity CLI".into(),
                cost: 0.0,
            },
        ],
        channel_tokens: BTreeMap::from([("Antigravity CLI".to_owned(), 390_700.0)]),
        unpriced: vec![],
        borrowed: vec![],
        self_hosted: vec![],
    };
    let mut small = summary.clone();
    small.today = 0.4;
    small.week = 3.1;
    small.month = 12.9;
    CostReply {
        range: "30".into(),
        scanned: Some(NOW),
        scanning: false,
        by_account: BTreeMap::from([("a1".to_owned(), summary.clone()), ("a2".to_owned(), small)]),
        summary,
    }
}

pub fn endpoints() -> Vec<Endpoint> {
    let probe = |ok: bool| Probe {
        ok,
        reachable: ok,
        model: ok.then(|| "deepseek-chat".to_owned()),
        tools: ok.then(|| "native".to_owned()),
        context: ok.then_some(131_072),
        error: (!ok).then(|| "The endpoint refused the key (401).".to_owned()),
        at: 1,
    };
    vec![
        Endpoint {
            name: "deepseek".into(),
            preset: "deepseek".into(),
            url: "https://api.deepseek.com/v1".into(),
            host: "api.deepseek.com".into(),
            keyless: false,
            entry: Some("agent-deepseek".into()),
            owned: true,
            models: vec!["deepseek-chat".into(), "deepseek-reasoner".into()],
            probe: Some(probe(true)),
            updated: 1,
        },
        Endpoint {
            name: "openrouter".into(),
            preset: "openrouter".into(),
            url: "https://openrouter.ai/api/v1".into(),
            host: "openrouter.ai".into(),
            keyless: false,
            entry: Some("work-openrouter".into()),
            owned: false,
            models: Vec::new(),
            probe: Some(probe(false)),
            updated: 1,
        },
        Endpoint {
            name: "workstation".into(),
            preset: "ollama".into(),
            url: "http://localhost:11434/v1".into(),
            host: "localhost".into(),
            keyless: true,
            entry: None,
            owned: false,
            models: ["llama3.2", "qwen3", "gemma3", "mistral", "phi4", "smollm"]
                .map(String::from)
                .to_vec(),
            probe: None,
            updated: 1,
        },
    ]
}

pub fn snapshot(shown: Shown) -> Snapshot {
    let on = shown != Shown::Off;
    let account = |id: &str, email: &str, plan: Option<&str>| ClaudeAccount {
        id: id.into(),
        email: email.into(),
        plan: plan.map(str::to_owned),
        ..ClaudeAccount::default()
    };
    let mut claude = ClaudeList {
        logins: Default::default(),
        on,
        active: on.then(|| "a1".to_owned()),
        accounts: vec![
            account("a1", "me@example.com", Some("Max 20x")),
            ClaudeAccount {
                lane: Some("night".into()),
                ..account("a2", "ops@example.com", Some("Max 5x"))
            },
            ClaudeAccount {
                needs_login: true,
                ..account("a3", "old@example.com", Some("Pro"))
            },
            account("a4", "team@example.com", Some("Team")),
        ],
    };
    if !on {
        claude.accounts[1].lane = None;
    }
    let provider =
        |id: &str, title: &str, caps: &[&str], accounts: Vec<ProviderAccount>| Provider {
            id: id.into(),
            title: title.into(),
            capabilities: caps.iter().map(|c| (*c).to_owned()).collect(),
            available: true,
            active_id: on.then(|| accounts[0].id.clone()),
            accounts,
            ..Provider::default()
        };
    let pa = |id: &str, email: &str, plan: Option<&str>| ProviderAccount {
        id: id.into(),
        email: email.into(),
        plan: plan.map(str::to_owned),
        needs_login: false,
        switchable: true,
    };
    let mut codex = provider(
        "codex",
        "Codex",
        &["addAccount", "usage", "autoSwitch", "cost"],
        vec![
            pa("u1:o1", "me@example.com", Some("Plus")),
            pa("u2:o2", "work@example.com", None),
        ],
    );
    if shown == Shown::Codex {
        codex.adding = true;
        codex.sign_in_url = Some("https://auth.openai.com/example".into());
    }
    let antigravity = provider(
        "antigravity",
        "Antigravity",
        &["addAccount", "restartsApp", "usage", "cost"],
        vec![pa("g1", "me@gmail.example", None)],
    );
    let mut desktop = provider(
        "claudeDesktop",
        "Claude Desktop",
        &["addAccount", "restartsApp"],
        vec![pa("a1", "me@example.com", Some("Max 20x"))],
    );
    desktop.accounts.push(ProviderAccount {
        switchable: false,
        ..pa("a4", "team@example.com", Some("Team"))
    });
    let mut usage = BTreeMap::new();
    if on {
        usage.insert(
            "codex".to_owned(),
            BTreeMap::from([("u1:o1".to_owned(), codex_report())]),
        );
        usage.insert(
            "antigravity".to_owned(),
            BTreeMap::from([("g1".to_owned(), antigravity_report())]),
        );
    }
    let mut standing = BTreeMap::new();
    if shown == Shown::Codex {
        standing.insert(
            "codex".to_owned(),
            BTreeMap::from([("u1:o1".to_owned(), codex_standing())]),
        );
    }
    Snapshot {
        limit_errors: Default::default(),
        limit_calm: Default::default(),
        attached: true,
        lost: false,
        claude,
        lanes: vec![Lane {
            name: "night".into(),
            path: "/Users/me/.claude-lanes/night".into(),
            account_id: Some("a2".into()),
            email: Some("ops@example.com".into()),
        }],
        codex_lanes_supported: false,
        codex_accounts: Vec::new(),
        codex_sessions: BTreeMap::new(),
        providers: ProviderList {
            accounts_on: on,
            providers: vec![desktop, codex, antigravity],
            syncing: false,
        },
        usage,
        standing,
        claude_usage: ClaudeUsage {
            reports: if on {
                BTreeMap::from([("a2".to_owned(), claude_report())])
            } else {
                BTreeMap::new()
            },
            errors: BTreeMap::new(),
            renewals: BTreeMap::new(),
            paused: BTreeMap::new(),
        },
        limits: LimitsStatus {
            accounts_on: on,
            watching: on,
            switch_at: 95,
            providers: vec![LimitProvider {
                id: "claude".into(),
                label: "Claude Code".into(),
                mode: "notifyAndSwitch".into(),
                modes: vec![],
                registered: on,
                active: on.then(|| "me@example.com".to_owned()),
                active_id: on.then(|| "a1".to_owned()),
                windows: if on {
                    vec![
                        Window {
                            name: "5-hour".into(),
                            percent: 41.0,
                            resets_at: Some(NOW + 2.0 * 3600.0 + 13.0 * 60.0),
                        },
                        Window {
                            name: "Weekly".into(),
                            percent: 78.0,
                            resets_at: Some(NOW + 3.0 * 86_400.0),
                        },
                    ]
                } else {
                    vec![]
                },
                checked: on.then_some(NOW),
            }],
        },
        cost: Some(cost_reply()),
        add: (shown == Shown::Claude).then(|| AddProgress {
            login: "l1".into(),
            state: "added".into(),
            url: None,
            email: Some("team@example.com".into()),
            error: None,
        }),
        endpoints: if matches!(shown, Shown::Agent | Shown::AgentForm) {
            endpoints()
        } else {
            Vec::new()
        },
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::limits::Zone;
    use crate::accounts::model::{page, tabs, CLAUDE_CODE};

    #[test]
    fn every_view_has_its_state() {
        for spec in VIEWS {
            assert!(shown(spec.name).is_some(), "{}", spec.name);
            assert!(crate::views::spec(spec.name).is_some(), "{}", spec.name);
        }
        assert_eq!(shown("chat"), None);
        let s = snapshot(Shown::Claude);
        assert_eq!(tabs(&s).len(), 5);
        let p = page(
            CLAUDE_CODE,
            &s,
            &switches(Shown::Claude),
            false,
            NOW,
            Zone::UTC,
        );
        assert_eq!(p.rows.len(), 4);
        assert!(p.rows[0].in_use);
        let off = page(
            CLAUDE_CODE,
            &snapshot(Shown::Off),
            &switches(Shown::Off),
            false,
            NOW,
            Zone::UTC,
        );
        assert_eq!(off.rows.len(), 4, "the saved names still list while off");
        assert!(off.rows.iter().all(|r| !r.in_use));
        assert!(snapshot(Shown::Codex).providers.providers[1].adding);
    }
}
