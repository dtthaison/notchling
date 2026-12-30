use super::new_session::{accounts_with, LaneOwners, NewSession, Pick, Plan, Section, ToolLanes};
use crate::accounts::codex_folder::FolderOwner;
use crate::accounts::model::{ANTIGRAVITY, CODEX};
use crate::accounts::wire::{Provider, ProviderAccount};
use crate::acting::Acting;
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

#[test]
fn an_account_of_another_organization_than_the_folder_is_held_with_the_reason() {
    let rows = [
        ("raw-1", "alice@acme.invalid"),
        ("raw-2", "bob@acme.invalid"),
    ];
    let list = accounts_with(
        &[],
        &[],
        &[provider(CODEX, "raw-1", &rows)],
        &lanes(true, &[("raw-1", "acct-1"), ("raw-2", "acct-2")]),
    );
    let at = |email: &str| list.iter().position(|a| a.title == email).unwrap();
    let (active, spare) = (at("alice@acme.invalid"), at("bob@acme.invalid"));
    let folders = vec!["work/globex".to_owned(), "work/app".to_owned()];
    let owners = LaneOwners {
        place: None,
        organizations: BTreeMap::from([
            ("acct-1".to_owned(), Some("globex".to_owned())),
            ("acct-2".to_owned(), Some("acme".to_owned())),
        ]),
        folders: BTreeMap::from([
            (
                folders[0].clone(),
                FolderOwner::Organization("globex".into()),
            ),
            (folders[1].clone(), FolderOwner::Anyone),
        ]),
    };
    let mut s = NewSession::new(list, folders, "home").with_lane_owners(owners);
    let why = t::chat::codex_start_other_organization();
    assert_eq!(s.account_refused(spare), Some(why));
    assert_eq!(s.account_refused(active), None);
    s.pick_account(spare);
    assert_ne!(s.account, Some(spare));

    s.pick_folder(1);
    assert_eq!(s.account_refused(spare), None);
    s.pick_account(spare);
    assert_eq!(s.account, Some(spare));
    assert!(s.start_control(Acting::On).enabled);
    s.pick_folder(0);
    let control = s.start_control(Acting::On);
    assert_eq!((control.enabled, control.tooltip), (false, Some(why)));
}
