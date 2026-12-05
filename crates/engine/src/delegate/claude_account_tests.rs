use super::*;
use crate::settings::Settings;

fn account(id: &str, used: Option<f64>) -> Account {
    Account {
        id: id.into(),
        email: format!("{id}@example.com"),
        used,
        needs_login: false,
    }
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn all() -> Vec<Account> {
    vec![
        account("a", Some(80.0)),
        account("b", Some(20.0)),
        account("c", Some(50.0)),
    ]
}

#[test]
fn no_name_or_auto_is_auto() {
    assert_eq!(Request::parse(None), Request::Auto);
    assert_eq!(Request::parse(Some(" Auto ")), Request::Auto);
    assert_eq!(Request::parse(Some("")), Request::Auto);
    assert_eq!(Request::parse(Some("b")), Request::Named("b".into()));
}

#[test]
fn auto_takes_the_enabled_account_with_the_most_room() {
    let picked = pick(&Request::Auto, &all(), &ids(&["a", "b", "c"]), None).unwrap();
    assert_eq!(picked.id, "b");
    let picked = pick(&Request::Auto, &all(), &ids(&["a", "c"]), None).unwrap();
    assert_eq!(picked.id, "c");
}

#[test]
fn auto_skips_the_callers_account_unless_it_is_the_only_one_on() {
    let picked = pick(&Request::Auto, &all(), &ids(&["a", "b", "c"]), Some("b")).unwrap();
    assert_eq!(picked.id, "c");
    let picked = pick(&Request::Auto, &all(), &ids(&["b"]), Some("b")).unwrap();
    assert_eq!(picked.id, "b");
}

#[test]
fn auto_ranks_unknown_room_last_and_ties_by_the_order() {
    let list = vec![
        account("a", None),
        account("b", Some(30.0)),
        account("c", Some(30.0)),
    ];
    let picked = pick(&Request::Auto, &list, &ids(&["a", "c", "b"]), None).unwrap();
    assert_eq!(picked.id, "c");
    let picked = pick(&Request::Auto, &list, &ids(&["a"]), None).unwrap();
    assert_eq!(picked.id, "a");
}

#[test]
fn auto_leaves_out_signed_out_accounts_and_refuses_with_none_on() {
    let mut list = all();
    list[1].needs_login = true;
    let picked = pick(&Request::Auto, &list, &ids(&["a", "b", "c"]), None).unwrap();
    assert_eq!(picked.id, "c");
    assert_eq!(
        pick(&Request::Auto, &list, &ids(&[]), None),
        Err(Refusal::NoneOn)
    );
    assert_eq!(
        pick(&Request::Auto, &list, &ids(&["b"]), None),
        Err(Refusal::NoneOn)
    );
}

#[test]
fn a_named_account_is_found_by_id_or_email_and_must_be_on() {
    let on = ids(&["a", "b"]);
    let by_id = pick(&Request::Named("b".into()), &all(), &on, Some("b")).unwrap();
    assert_eq!(by_id.id, "b");
    let by_email = pick(&Request::Named("B@Example.com".into()), &all(), &on, None).unwrap();
    assert_eq!(by_email.id, "b");
    let off = pick(&Request::Named("c".into()), &all(), &on, None).unwrap_err();
    assert_eq!(off, Refusal::Off(account("c", Some(50.0))));
    assert_eq!(off.code(), "switch_off");
    assert_eq!(
        off.message(),
        "c@example.com is not on for delegated work in Settings → Delegation."
    );
    let unknown = pick(&Request::Named("zed".into()), &all(), &on, None).unwrap_err();
    assert_eq!(unknown.code(), "unknown_account");
    let mut list = all();
    list[0].needs_login = true;
    let out = pick(&Request::Named("a".into()), &list, &on, None).unwrap_err();
    assert_eq!(out.code(), "signed_out");
}

#[test]
fn the_enabled_list_is_read_from_the_settings_in_order() {
    let dir = std::env::temp_dir().join(format!("nl-claude-account-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("settings.json");
    assert!(enabled(Some(&file)).is_empty());
    assert!(enabled(None).is_empty());
    let mut store = Settings::open(&file).unwrap();
    store
        .set("delegateClaudeAccounts", serde_json::json!(["z", "a"]))
        .unwrap();
    assert_eq!(enabled(Some(&file)), ids(&["z", "a"]));
    let _ = std::fs::remove_dir_all(&dir);
}
