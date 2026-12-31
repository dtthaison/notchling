use notchling_engine::limits::report::{Bar, BarKind, Group, UsageReport};
use notchling_locale as t;
use serde_json::json;

use super::*;
use crate::accounts::menu::{account_menu as claude_menu, Entry, Place};
use crate::accounts::model::CODEX;
use crate::accounts::store::Snapshot;
use crate::accounts::wire::{
    ClaudeAccount, ClaudeList, CodexLaneAccount, Lane, Provider, ProviderAccount, ProviderList,
};
use crate::chat::sidebar::RowAccount;

fn report(fetched: f64, five_hour_used: f64, week_used: f64) -> UsageReport {
    UsageReport {
        fetched,
        groups: vec![Group {
            name: Some("Codex".into()),
            bars: vec![
                Bar {
                    label: "5h".into(),
                    kind: BarKind::Session,
                    percent: five_hour_used,
                    resets_at: None,
                    projected: false,
                },
                Bar {
                    label: "Week".into(),
                    kind: BarKind::Week,
                    percent: week_used,
                    resets_at: None,
                    projected: false,
                },
            ],
        }],
    }
}

fn snap() -> Snapshot {
    let mut usage = std::collections::BTreeMap::new();
    let mut codex_usage = std::collections::BTreeMap::new();
    codex_usage.insert("raw-1".into(), report(10.0, 20.0, 40.0));
    codex_usage.insert("raw-2".into(), report(25.0, 60.0, 15.0));
    usage.insert(CODEX.into(), codex_usage);
    Snapshot {
        attached: true,
        providers: ProviderList {
            accounts_on: true,
            providers: vec![Provider {
                id: CODEX.into(),
                active_id: Some("raw-1".into()),
                accounts: vec![
                    ProviderAccount {
                        id: "raw-1".into(),
                        email: "main@example.com".into(),
                        plan: Some("Plus".into()),
                        ..ProviderAccount::default()
                    },
                    ProviderAccount {
                        id: "raw-2".into(),
                        email: "spare@example.com".into(),
                        plan: Some("Pro".into()),
                        ..ProviderAccount::default()
                    },
                    ProviderAccount {
                        id: "raw-3".into(),
                        email: "".into(),
                        plan: Some("Plus".into()),
                        ..ProviderAccount::default()
                    },
                    ProviderAccount {
                        id: "raw-4".into(),
                        email: "out@example.com".into(),
                        ..ProviderAccount::default()
                    },
                    ProviderAccount {
                        id: "raw-5".into(),
                        email: "other-org@example.com".into(),
                        ..ProviderAccount::default()
                    },
                ],
                ..Provider::default()
            }],
            syncing: false,
        },
        usage,
        codex_lanes_supported: true,
        codex_accounts: vec![
            CodexLaneAccount {
                id: "raw-1".into(),
                opaque_id: Some("acct-1111111111111111".into()),
                label: "m***@e***.com".into(),
                organization: Some("personal".into()),
                active: true,
                signed_in: Some(true),
                limits: Some(report(20.0, 30.0, 50.0)),
                sessions: 1,
            },
            CodexLaneAccount {
                id: "raw-2".into(),
                opaque_id: Some("acct-2222222222222222".into()),
                label: "s***@e***.com".into(),
                organization: Some("personal".into()),
                active: false,
                signed_in: None,
                limits: Some(report(15.0, 50.0, 10.0)),
                sessions: 2,
            },
            CodexLaneAccount {
                id: "raw-3".into(),
                opaque_id: Some("acct-3333333333333333".into()),
                label: "n***@e***.com".into(),
                organization: Some("personal".into()),
                active: false,
                signed_in: Some(true),
                limits: None,
                sessions: 0,
            },
            CodexLaneAccount {
                id: "raw-4".into(),
                opaque_id: Some("acct-4444444444444444".into()),
                label: "o***@e***.com".into(),
                organization: Some("personal".into()),
                active: false,
                signed_in: Some(false),
                limits: Some(report(5.0, 90.0, 95.0)),
                sessions: 0,
            },
            CodexLaneAccount {
                id: "raw-5".into(),
                opaque_id: Some("acct-5555555555555555".into()),
                label: "w***@e***.com".into(),
                organization: Some("work".into()),
                active: false,
                signed_in: Some(true),
                limits: None,
                sessions: 0,
            },
        ],
        ..Snapshot::default()
    }
}

fn acct(id: &str, label: &str) -> SessionAccount {
    SessionAccount {
        id: id.into(),
        label: label.into(),
    }
}

#[test]
fn button_label_prefers_session_email_then_lane_label_then_row_label_then_active() {
    let s = snap();
    assert_eq!(account_label(&s, None).as_deref(), Some("main@example.com"));
    let spare = acct("acct-2222222222222222", "s***@e***.com");
    assert_eq!(
        account_label(&s, Some(&spare)).as_deref(),
        Some("spare@example.com")
    );
    let no_email = acct("acct-3333333333333333", "fallback");
    assert_eq!(
        account_label(&s, Some(&no_email)).as_deref(),
        Some("n***@e***.com")
    );
    let removed = acct("acct-9999999999999999", "g***@e***.com");
    assert_eq!(
        account_label(&s, Some(&removed)).as_deref(),
        Some("g***@e***.com")
    );
    let mut empty = s;
    empty.providers.providers[0].active_id = None;
    assert_eq!(account_label(&empty, None), None);
}

#[test]
fn menu_for_unrecorded_session_checks_follow_active_and_filters_org() {
    let s = snap();
    let menu = account_menu(&s, None, None, false).expect("menu");
    let titles: Vec<&str> = menu.targets.iter().map(|x| x.title.as_str()).collect();
    assert_eq!(
        titles,
        vec![
            t::chat::codex_follow_active(),
            "main@example.com",
            "spare@example.com",
            "n***@e***.com",
            "out@example.com",
        ]
    );
    assert_eq!(menu.targets[0].place, Place::Active);
    assert_eq!(
        menu.targets[1].place,
        Place::Account("acct-1111111111111111".into())
    );
    assert!(menu.entries.contains(&Entry::Target {
        index: 0,
        current: true,
    }));
    assert!(!menu.entries.contains(&Entry::MoveAll));
    assert_eq!(menu.entries.last(), Some(&Entry::AddAccount));
    assert_eq!(
        menu.entries.get(menu.entries.len() - 2),
        Some(&Entry::Separator)
    );
    assert_eq!(
        menu.target_detail(1),
        Some("5h 70% left \u{b7} Week 50% left")
    );
    assert_eq!(menu.target_disabled(2), None);
    assert_eq!(
        menu.target_detail(4),
        Some(t::chat::codex_menu_signed_out())
    );
    assert_eq!(
        menu.target_disabled(4),
        Some(t::chat::codex_account_signed_out())
    );
}

#[test]
fn menu_for_pinned_session_checks_its_own_account() {
    let s = snap();
    let own = acct("acct-2222222222222222", "s***@e***.com");
    let menu = account_menu(&s, Some(&own), None, false).expect("menu");
    assert!(menu.entries.contains(&Entry::Target {
        index: 0,
        current: false,
    }));
    assert!(menu.entries.contains(&Entry::Target {
        index: 2,
        current: true,
    }));
}

#[test]
fn menu_is_absent_when_unsupported_or_only_one_saved_account() {
    let mut unsupported = snap();
    unsupported.codex_lanes_supported = false;
    assert_eq!(account_menu(&unsupported, None, None, false), None);

    let mut single = snap();
    single.codex_accounts.truncate(1);
    assert_eq!(account_menu(&single, None, None, false), None);
}

#[test]
fn a_session_pinned_to_a_removed_account_can_go_back_with_one_account_left() {
    let mut single = snap();
    single.codex_accounts.truncate(1);
    let removed = acct("acct-9999999999999999", "g***@e***.com");
    let menu = account_menu(&single, Some(&removed), None, false).expect("menu");
    assert_eq!(menu.targets[0].place, Place::Active);
    assert_eq!(menu.target_disabled(0), None);
}

#[test]
fn running_turn_disables_move_rows_with_wait_note_and_keeps_check() {
    let s = snap();
    let own = acct("acct-2222222222222222", "s***@e***.com");
    let menu = account_menu(&s, Some(&own), None, true).expect("menu");
    for i in 0..menu.targets.len() {
        assert_eq!(
            menu.target_disabled(i),
            Some(t::chat::codex_move_wait_turn()),
            "target {i}"
        );
    }
    assert!(menu.entries.contains(&Entry::Target {
        index: 2,
        current: true,
    }));
    assert!(menu
        .entries
        .contains(&Entry::Note(t::chat::codex_move_wait_turn())));
}

#[test]
fn removed_recorded_account_keeps_follow_active_without_other_org_accounts() {
    let s = snap();
    let removed = acct("acct-9999999999999999", "g***@e***.com");
    let menu = account_menu(&s, Some(&removed), None, false).expect("menu");
    assert_eq!(menu.targets.len(), 1);
    assert_eq!(menu.targets[0].place, Place::Active);
    assert!(menu.entries.contains(&Entry::Target {
        index: 0,
        current: false,
    }));
}

fn follow_row(
    s: &Snapshot,
    pinned: Option<&SessionAccount>,
    recorded: Option<&str>,
) -> Option<&'static str> {
    let menu = account_menu(s, pinned, recorded, false).expect("menu");
    assert_eq!(menu.targets[0].place, Place::Active);
    menu.target_disabled(0)
}

#[test]
fn follow_is_off_when_no_one_knows_the_organization_of_the_active_login() {
    let unknown = Some(t::chat::codex_move_unknown_organization());
    let mut s = snap();
    s.codex_accounts[0].organization = None;
    let own = acct("acct-2222222222222222", "s***@e***.com");
    let removed = acct("acct-9999999999999999", "g***@e***.com");
    assert_eq!(follow_row(&s, Some(&own), None), unknown);
    assert_eq!(follow_row(&s, Some(&removed), Some("personal")), unknown);
    assert_eq!(follow_row(&s, Some(&removed), None), None);
    assert_eq!(follow_row(&s, None, None), None);
    let waiting = account_menu(&s, Some(&own), None, true).expect("menu");
    assert_eq!(
        waiting.target_disabled(0),
        Some(t::chat::codex_move_wait_turn())
    );

    s.providers.providers[0].active_id = None;
    assert_eq!(follow_row(&s, Some(&own), None), None);
}

#[test]
fn follow_is_off_for_a_saved_account_of_no_known_organization() {
    let unknown = Some(t::chat::codex_move_unknown_organization());
    let own = acct("acct-2222222222222222", "s***@e***.com");
    let mut s = snap();
    s.codex_accounts[1].organization = None;
    assert_eq!(follow_row(&s, Some(&own), None), unknown);
    s.codex_accounts[0].organization = None;
    assert_eq!(follow_row(&s, Some(&own), None), unknown);
}

#[test]
fn unavailable_account_without_opaque_id_is_disabled() {
    let mut s = snap();
    s.codex_accounts[2].opaque_id = None;
    let menu = account_menu(&s, None, None, false).expect("menu");
    assert_eq!(
        menu.target_detail(3),
        Some(t::chat::codex_menu_unavailable())
    );
    assert_eq!(
        menu.target_disabled(3),
        Some(t::chat::codex_account_unavailable())
    );
}

#[test]
fn move_request_and_reply_match_daemon_contract() {
    let to_active = move_request("codex:s1", &Place::Active).expect("active");
    assert_eq!(to_active.op, "session.move");
    assert_eq!(
        to_active.args,
        json!({"id": "codex:s1", "tool": "codex", "account": "active"})
    );
    let to_saved =
        move_request("codex:s1", &Place::Account("acct-2222222222222222".into())).expect("saved");
    assert_eq!(
        to_saved.args,
        json!({"id": "codex:s1", "tool": "codex", "account": "acct-2222222222222222"})
    );
    assert_eq!(move_request("codex:s1", &Place::Main), None);

    assert_eq!(
        parse_move_reply(&json!({
            "id": "codex:s1",
            "session": "s1",
            "account": {"id": "acct-2222222222222222", "label": "s***@e***.com"},
            "followingActive": false
        })),
        Ok(Some(acct("acct-2222222222222222", "s***@e***.com")))
    );
    assert_eq!(
        parse_move_reply(&json!({
            "id": "codex:s1",
            "session": "s1",
            "account": null,
            "followingActive": true
        })),
        Ok(None)
    );
    assert!(parse_move_reply(&json!({"id": "codex:s1"})).is_err());
}

#[test]
fn limits_follow_the_sessions_account_and_prefer_newer_report() {
    let s = snap();
    let (active, active_plan) = limits_for_session(&s, None).expect("active");
    assert_eq!(active.fetched, 20.0);
    assert_eq!(active_plan.as_deref(), Some("Plus"));

    let spare = acct("acct-2222222222222222", "s***@e***.com");
    let (own, own_plan) = limits_for_session(&s, Some(&spare)).expect("spare");
    assert_eq!(own.fetched, 25.0);
    assert_eq!(own_plan.as_deref(), Some("Pro"));

    let removed = acct("acct-9999999999999999", "g***@e***.com");
    assert!(limits_for_session(&s, Some(&removed)).is_none());
}

#[test]
fn listed_limits_are_ignored_while_accounts_are_off() {
    let mut s = snap();
    s.providers.accounts_on = false;
    s.usage.clear();
    let spare = acct("acct-2222222222222222", "s***@e***.com");
    assert!(limits_for_session(&s, None).is_none());
    assert!(limits_for_session(&s, Some(&spare)).is_none());
}

#[test]
fn sidebar_row_marks_only_non_active_codex_accounts_as_extra() {
    let s = snap();
    assert_eq!(
        row_account(&s, None),
        Some(RowAccount {
            text: "main@example.com".into(),
            lane: false,
        })
    );
    let pinned_active = acct("acct-1111111111111111", "m***@e***.com");
    assert_eq!(
        row_account(&s, Some(&pinned_active)),
        Some(RowAccount {
            text: "main@example.com".into(),
            lane: false,
        })
    );
    let spare = acct("acct-2222222222222222", "s***@e***.com");
    assert_eq!(
        row_account(&s, Some(&spare)),
        Some(RowAccount {
            text: "spare@example.com".into(),
            lane: true,
        })
    );
    let removed = acct("acct-9999999999999999", "g***@e***.com");
    assert_eq!(
        row_account(&s, Some(&removed)),
        Some(RowAccount {
            text: "g***@e***.com".into(),
            lane: true,
        })
    );
}

#[test]
fn claude_menu_stays_unchanged() {
    let s = Snapshot {
        attached: true,
        claude: ClaudeList {
            logins: Default::default(),
            on: true,
            active: Some("a1".into()),
            accounts: vec![
                ClaudeAccount {
                    id: "a1".into(),
                    email: "me@example.com".into(),
                    ..ClaudeAccount::default()
                },
                ClaudeAccount {
                    id: "a2".into(),
                    email: "ops@example.com".into(),
                    lane: Some("night".into()),
                    ..ClaudeAccount::default()
                },
            ],
        },
        lanes: vec![Lane {
            name: "night".into(),
            path: "lanes/night".into(),
            account_id: Some("a2".into()),
            email: Some("ops@example.com".into()),
        }],
        ..Snapshot::default()
    };
    let menu = claude_menu(&s, None, true);
    assert_eq!(menu.label, "me@example.com");
    assert!(menu.details.is_empty());
    assert!(menu.disabled.is_empty());
    assert!(menu.entries.contains(&Entry::MoveAll));
    assert_eq!(menu.entries.last(), Some(&Entry::AddAccount));
}

#[test]
fn a_draft_menu_holds_the_accounts_its_folder_refuses() {
    let mut s = snap();
    s.codex_lanes_supported = true;
    s.codex_accounts[0].organization = Some("acme".into());
    s.codex_accounts[1].organization = Some("globex".into());
    let held = |s: &Snapshot, owner: Option<&FolderOwner>| {
        let menu = draft_account_menu(s, None, owner).unwrap();
        assert_eq!(menu.targets[0].place, Place::Active);
        menu.disabled[..3].to_vec()
    };
    let other = Some(t::chat::codex_start_other_organization());
    let unknown = Some(t::chat::codex_start_unknown_organization());
    let acme = FolderOwner::Organization("acme".into());
    assert_eq!(held(&s, None), vec![None, None, None]);
    assert_eq!(held(&s, Some(&FolderOwner::Anyone)), vec![None, None, None]);
    assert_eq!(held(&s, Some(&acme)), vec![None, None, other]);
    s.codex_accounts[1].organization = None;
    assert_eq!(held(&s, Some(&acme)), vec![None, None, unknown]);
    assert_eq!(
        held(&s, Some(&FolderOwner::Unknown)),
        vec![None, unknown, unknown]
    );
}
