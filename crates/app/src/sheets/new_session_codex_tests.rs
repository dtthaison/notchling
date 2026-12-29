use super::new_session::{accounts_with, NewSession, Pick, Plan, Section, ToolLanes};
use crate::accounts::model::{ANTIGRAVITY, CODEX};
use crate::accounts::wire::{Provider, ProviderAccount};
use notchling_locale as t;
use std::collections::BTreeMap;

fn provider(id: &str, active: &str, rows: &[(&str, &str)]) -> Provider {
    Provider {
        id: id.into(),
        title: id.into(),
        available: true,
        active_id: Some(active.into()),
        accounts: rows
            .iter()
            .map(|(acc_id, email)| ProviderAccount {
                id: (*acc_id).into(),
                email: (*email).into(),
                plan: None,
                needs_login: false,
                switchable: true,
            })
            .collect(),
        ..Provider::default()
    }
}

fn lanes(supported: bool, opaque: &[(&str, &str)]) -> BTreeMap<String, ToolLanes> {
    let mut map = BTreeMap::new();
    map.insert(
        CODEX.to_owned(),
        ToolLanes {
            supported,
            opaque: opaque
                .iter()
                .map(|(raw, slug)| ((*raw).into(), (*slug).into()))
                .collect(),
        },
    );
    map
}

#[test]
fn non_active_codex_account_opens_a_lane_when_supported() {
    let providers = [
        provider(
            CODEX,
            "raw-1",
            &[
                ("raw-1", "alice@acme.invalid"),
                ("raw-2", "bob@acme.invalid"),
            ],
        ),
        provider(
            ANTIGRAVITY,
            "g-1",
            &[("g-1", "on@acme.invalid"), ("g-2", "off@acme.invalid")],
        ),
    ];
    let list = accounts_with(
        &[],
        &[],
        &providers,
        &lanes(true, &[("raw-1", "acct-1"), ("raw-2", "acct-2")]),
    );
    let mut s = NewSession::new(list, vec!["work/app".into()], "home");

    let active_idx = s
        .accounts
        .iter()
        .position(|a| a.section == Section::Codex && a.title == "alice@acme.invalid")
        .unwrap();
    let spare_idx = s
        .accounts
        .iter()
        .position(|a| a.section == Section::Codex && a.title == "bob@acme.invalid")
        .unwrap();
    let agy_off_idx = s
        .accounts
        .iter()
        .position(|a| a.section == Section::Antigravity && a.title == "off@acme.invalid")
        .unwrap();

    assert_eq!(s.accounts[active_idx].detail, t::chat::sheet_in_use());
    assert_eq!(s.accounts[spare_idx].detail, t::chat::sheet_opens_lane());
    assert_eq!(
        s.accounts[spare_idx].pick,
        Pick::Tool {
            provider: CODEX.into(),
            account: "raw-2".into(),
            switch: false,
            lane: Some("acct-2".into()),
        }
    );
    assert_eq!(
        s.accounts[agy_off_idx].detail,
        t::chat::sheet_switches(Section::Antigravity.title())
    );
    assert_eq!(
        s.accounts[agy_off_idx].pick,
        Pick::Tool {
            provider: ANTIGRAVITY.into(),
            account: "g-2".into(),
            switch: true,
            lane: None,
        }
    );

    s.pick_account(spare_idx);
    assert_eq!(
        s.plan(),
        Some(Plan::Draft {
            provider: CODEX.into(),
            account: "raw-2".into(),
            switch: false,
            folder: "work/app".into(),
            chrome: None,
            lane: Some("acct-2".into()),
        })
    );
}

#[test]
fn non_active_codex_account_switches_when_separate_accounts_are_unsupported() {
    let providers = [provider(
        CODEX,
        "raw-1",
        &[
            ("raw-1", "alice@acme.invalid"),
            ("raw-2", "bob@acme.invalid"),
        ],
    )];
    let list = accounts_with(
        &[],
        &[],
        &providers,
        &lanes(false, &[("raw-1", "acct-1"), ("raw-2", "acct-2")]),
    );
    let mut s = NewSession::new(list, vec!["work/app".into()], "home");
    let spare_idx = s
        .accounts
        .iter()
        .position(|a| a.section == Section::Codex && a.title == "bob@acme.invalid")
        .unwrap();
    assert_eq!(
        s.accounts[spare_idx].detail,
        t::chat::sheet_switches(Section::Codex.title())
    );
    s.pick_account(spare_idx);
    assert_eq!(
        s.plan(),
        Some(Plan::Draft {
            provider: CODEX.into(),
            account: "raw-2".into(),
            switch: true,
            folder: "work/app".into(),
            chrome: None,
            lane: None,
        })
    );
}
