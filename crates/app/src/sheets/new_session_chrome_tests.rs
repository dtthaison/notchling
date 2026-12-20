use super::new_session::{accounts, NewSession, Plan, Section, Stage};
use crate::accounts::model::{ANTIGRAVITY, CODEX};
use crate::accounts::wire::{Provider, ProviderAccount};
use serde_json::json;

fn sheet() -> NewSession {
    NewSession::new(
        accounts(&[], &[], &[]),
        vec!["/h/work/api".to_owned()],
        "/h",
    )
}

#[test]
fn chrome_is_off_and_sends_no_flag_unless_asked() {
    let mut sheet = sheet();
    assert!(sheet.chrome_offered());
    assert!(!sheet.chrome);
    let request = sheet.start().expect("a request");
    assert_eq!(request.args, json!({"folder": "/h/work/api"}));
}

#[test]
fn the_switch_in_the_sheet_sends_chrome() {
    let mut sheet = sheet();
    sheet.toggle_chrome();
    let request = sheet.start().expect("a request");
    assert_eq!(
        request.args,
        json!({"folder": "/h/work/api", "flags": ["--chrome"]})
    );
}

#[test]
fn the_setting_makes_the_sheet_start_with_chrome_on() {
    let mut sheet = sheet().with_chrome(true);
    assert!(sheet.chrome);
    let request = sheet.start().expect("a request");
    assert_eq!(
        request.args,
        json!({"folder": "/h/work/api", "flags": ["--chrome"]})
    );
}

#[test]
fn turning_it_off_against_the_setting_sends_no_chrome() {
    let mut sheet = sheet().with_chrome(true);
    sheet.toggle_chrome();
    assert!(!sheet.chrome);
    let request = sheet.start().expect("a request");
    assert_eq!(
        request.args,
        json!({"folder": "/h/work/api", "flags": ["--no-chrome"]})
    );
}

#[test]
fn chrome_is_not_offered_where_the_session_is_not_claude_code_here() {
    let none = NewSession::new(Vec::new(), vec!["/h/work".to_owned()], "/h");
    assert!(!none.chrome_offered());
}

fn provider(id: &str, active: &str, email: &str) -> Provider {
    Provider {
        id: id.into(),
        title: id.into(),
        available: true,
        active_id: Some(active.into()),
        accounts: vec![ProviderAccount {
            id: format!("id-{email}"),
            email: email.into(),
            plan: None,
            needs_login: false,
            switchable: true,
        }],
        ..Provider::default()
    }
}

fn every_tool() -> NewSession {
    let providers = [
        provider(CODEX, "id-on@x.com", "on@x.com"),
        provider(ANTIGRAVITY, "id-g@y.com", "g@y.com"),
    ];
    NewSession::new(
        accounts(&[], &[], &providers),
        vec!["/h/w".to_owned()],
        "/h",
    )
}

fn codex_row(sheet: &NewSession) -> usize {
    sheet
        .accounts
        .iter()
        .position(|a| a.section == Section::Codex)
        .expect("a Codex row")
}

fn agy_row(sheet: &NewSession) -> usize {
    sheet
        .accounts
        .iter()
        .position(|a| a.section == Section::Antigravity)
        .expect("an Antigravity row")
}

#[test]
fn the_chrome_tick_is_offered_for_codex_and_goes_with_the_draft() {
    let mut s = every_tool();
    let row = codex_row(&s);
    s.pick_account(row);
    assert!(s.chrome_offered());
    assert!(!s.chrome);
    assert!(matches!(s.plan(), Some(Plan::Draft { chrome: None, .. })));
    s.stage = Stage::Choosing;
    s.toggle_chrome();
    assert!(matches!(
        s.plan(),
        Some(Plan::Draft {
            chrome: Some(true),
            ..
        })
    ));
}

#[test]
fn each_tool_starts_the_tick_from_its_own_setting() {
    let mut s = every_tool().with_chrome_defaults(vec![("codex".into(), true)]);
    let row = codex_row(&s);
    s.pick_account(row);
    assert!(s.chrome);
    s.stage = Stage::Choosing;
    s.toggle_chrome();
    assert!(matches!(
        s.plan(),
        Some(Plan::Draft {
            chrome: Some(false),
            ..
        })
    ));
    s.stage = Stage::Choosing;
    s.pick_account(agy_row(&s));
    assert!(!s.chrome);
}

#[test]
fn antigravity_gets_no_chrome_tick() {
    let mut s = every_tool().with_chrome_defaults(vec![("antigravity".into(), true)]);
    let row = agy_row(&s);
    s.pick_account(row);
    assert!(!s.chrome_offered());
    assert!(matches!(s.plan(), Some(Plan::Draft { chrome: None, .. })));
}
