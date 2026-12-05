use super::*;
use serde_json::json;

fn accounts() -> Vec<(String, String)> {
    ["a", "b", "c"]
        .iter()
        .map(|id| (id.to_string(), format!("{id}@example.com")))
        .collect()
}

fn ids(lines: &[Line]) -> Vec<&str> {
    lines.iter().map(|l| l.id.as_str()).collect()
}

fn list(on: &[&str]) -> Vec<String> {
    on.iter().map(|s| s.to_string()).collect()
}

#[test]
fn nothing_is_on_until_the_user_turns_an_account_on() {
    let rows = lines(&accounts(), &[]);
    assert_eq!(ids(&rows), ["a", "b", "c"]);
    assert!(rows.iter().all(|l| !l.on));
}

#[test]
fn accounts_that_are_on_come_first_in_the_saved_order() {
    let rows = lines(&accounts(), &list(&["c", "a"]));
    assert_eq!(ids(&rows), ["c", "a", "b"]);
    assert_eq!(
        rows.iter().map(|l| l.on).collect::<Vec<_>>(),
        [true, true, false]
    );
    assert!(rows[0].first && !rows[0].last);
    assert!(!rows[1].first && rows[1].last);
    assert!(rows[2].first && rows[2].last);
}

#[test]
fn a_saved_id_with_no_account_is_not_shown() {
    let rows = lines(&accounts(), &list(&["gone", "b", "b"]));
    assert_eq!(ids(&rows), ["b", "a", "c"]);
    assert_eq!(rows.iter().filter(|l| l.on).count(), 1);
}

#[test]
fn no_row_without_accounts() {
    assert!(row(&|_| None, &[]).is_none());
    let row = row(&|_| None, &accounts()).unwrap();
    assert_eq!(row.key, "delegateClaudeAccounts");
    assert_eq!(row.title, "Use for delegated work");
}

#[test]
fn the_row_reads_the_saved_list() {
    let saved = |key: &str| (key == KEY).then_some(json!(["b"]));
    let row = row(&saved, &accounts()).unwrap();
    let Field::ClaudeAccounts(rows) = &row.field else {
        panic!("not the accounts field");
    };
    assert_eq!(ids(rows), ["b", "a", "c"]);
    assert!(rows[0].on);
}

#[test]
fn toggling_adds_at_the_end_and_removes_in_place() {
    let rows = lines(&accounts(), &list(&["b"]));
    assert_eq!(change(&rows, "toggle:a"), Some((KEY, json!(["b", "a"]))));
    assert_eq!(change(&rows, "toggle:b"), Some((KEY, json!([]))));
    let two = lines(&accounts(), &list(&["a", "b", "c"]));
    assert_eq!(change(&two, "toggle:b"), Some((KEY, json!(["a", "c"]))));
}

#[test]
fn the_arrows_move_an_account_that_is_on() {
    let rows = lines(&accounts(), &list(&["a", "b", "c"]));
    assert_eq!(change(&rows, "up:c"), Some((KEY, json!(["a", "c", "b"]))));
    assert_eq!(change(&rows, "down:a"), Some((KEY, json!(["b", "a", "c"]))));
    assert_eq!(change(&rows, "up:a"), Some((KEY, json!(["a", "b", "c"]))));
}

#[test]
fn an_account_that_is_off_and_odd_options_do_nothing() {
    let rows = lines(&accounts(), &list(&["a"]));
    assert_eq!(change(&rows, "up:b"), None);
    assert_eq!(change(&rows, "down:b"), None);
    assert_eq!(change(&rows, "toggle:zzz"), None);
    assert_eq!(change(&rows, "sideways:a"), None);
    assert_eq!(change(&rows, "a"), None);
}

#[test]
fn the_field_goes_through_the_settings_change() {
    let saved = |key: &str| (key == KEY).then_some(json!(["a"]));
    let row = row(&saved, &accounts()).unwrap();
    assert_eq!(
        super::super::settings::change(&row, "toggle:b"),
        Some((KEY, json!(["a", "b"])))
    );
}
