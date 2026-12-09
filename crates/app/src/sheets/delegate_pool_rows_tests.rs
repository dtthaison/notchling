use super::*;

fn accounts() -> Vec<(String, String)> {
    ["a", "b", "c"]
        .iter()
        .map(|id| (id.to_string(), format!("{id}@example.com")))
        .collect()
}

fn list(on: &[&str]) -> Vec<String> {
    on.iter().map(|s| s.to_string()).collect()
}

fn on(rows: &[PoolLine]) -> Vec<bool> {
    rows.iter().map(|l| l.on).collect()
}

#[test]
fn with_no_saved_list_every_account_is_on() {
    assert_eq!(on(&lines(&accounts(), &[])), [true, true, true]);
}

#[test]
fn a_saved_list_turns_on_only_its_accounts_in_account_order() {
    let rows = lines(&accounts(), &list(&["c", "a"]));
    assert_eq!(
        rows.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(),
        ["a", "b", "c"]
    );
    assert_eq!(on(&rows), [true, false, true]);
}

#[test]
fn a_list_of_accounts_that_are_gone_leaves_every_account_off() {
    assert_eq!(
        on(&lines(&accounts(), &list(&["gone"]))),
        [false, false, false]
    );
}

#[test]
fn turning_one_off_saves_the_others() {
    let rows = lines(&accounts(), &[]);
    assert_eq!(
        change(CODEX, &rows, "toggle:b"),
        Some((CODEX, json!(["a", "c"])))
    );
}

#[test]
fn turning_the_last_one_on_off_does_nothing() {
    let rows = lines(&accounts(), &list(&["b"]));
    assert_eq!(change(AGY, &rows, "toggle:b"), None);
}

#[test]
fn turning_the_last_one_back_on_saves_an_empty_list_so_new_accounts_count() {
    let rows = lines(&accounts(), &list(&["a", "b"]));
    assert_eq!(change(AGY, &rows, "toggle:c"), Some((AGY, json!([]))));
}

#[test]
fn odd_options_do_nothing() {
    let rows = lines(&accounts(), &[]);
    assert_eq!(change(CODEX, &rows, "toggle:zzz"), None);
    assert_eq!(change(CODEX, &rows, "up:a"), None);
    assert_eq!(change(CODEX, &rows, "a"), None);
}

#[test]
fn there_is_no_row_without_accounts_and_each_key_has_its_own_title() {
    assert!(row(&|_| None, &[], CODEX).is_none());
    let codex = row(&|_| None, &accounts(), CODEX).unwrap();
    let agy = row(&|_| None, &accounts(), AGY).unwrap();
    assert_eq!(codex.key, "delegateCodexAccounts");
    assert_eq!(agy.key, "delegateAgyAccounts");
    assert_eq!(codex.title, "Codex accounts for delegated work");
    assert_eq!(agy.title, "Antigravity accounts for delegated work");
    assert!(row(&|_| None, &accounts(), "other").is_none());
}

#[test]
fn the_row_reads_the_saved_list_and_goes_through_the_settings_change() {
    let saved = |key: &str| (key == AGY).then_some(json!(["a", "b"]));
    let row = row(&saved, &accounts(), AGY).unwrap();
    let Field::PoolAccounts(rows) = &row.field else {
        panic!("not the pool field");
    };
    assert_eq!(on(rows), [true, true, false]);
    assert_eq!(
        super::super::settings::change(&row, "toggle:a"),
        Some((AGY, json!(["b"])))
    );
}
