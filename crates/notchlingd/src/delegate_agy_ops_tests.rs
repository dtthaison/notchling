use super::*;

fn row(id: &str, email: &str, active: bool, used: f64) -> (String, PoolAccount) {
    (
        format!("raw-{id}"),
        PoolAccount {
            id: id.to_string(),
            label: email.to_string(),
            active,
            reachable: active,
            session: Some(used),
            week: Some(used),
            ..PoolAccount::default()
        },
    )
}

#[test]
fn auto_takes_an_inactive_login_with_more_room() {
    let rows = vec![
        row("a", "a@example.com", true, 90.0),
        row("b", "b@example.com", false, 10.0),
    ];
    assert_eq!(
        pick(&rows, Some("auto"), "gemini-3.8-flash", 0.0),
        Ok(Pick::Inactive("raw-b".to_string()))
    );
    assert_eq!(
        pick(&rows, None, "gemini-3.8-flash", 0.0),
        Ok(Pick::Inactive("raw-b".to_string()))
    );
}

#[test]
fn auto_keeps_the_active_login_when_it_has_the_most_room() {
    let rows = vec![
        row("a", "a@example.com", true, 5.0),
        row("b", "b@example.com", false, 70.0),
    ];
    assert_eq!(
        pick(&rows, Some("auto"), "gemini-3.8-flash", 0.0),
        Ok(Pick::Active("a@example.com".to_string()))
    );
}

#[test]
fn a_named_login_is_found_by_email_and_off_or_full_ones_are_refused() {
    let mut rows = vec![
        row("a", "a@example.com", true, 100.0),
        row("b", "b@example.com", false, 100.0),
    ];
    assert_eq!(
        pick(&rows, Some("B@example.com"), "m", 0.0),
        Ok(Pick::Inactive("raw-b".to_string()))
    );
    let none = pick(&rows, Some("auto"), "m", 0.0).unwrap_err();
    assert_eq!(none["refused"]["code"], "limit_reached");
    let unknown = pick(&rows, Some("c@example.com"), "m", 0.0).unwrap_err();
    assert_eq!(unknown["refused"]["code"], "unknown_account");
    rows[1].1.off = true;
    let off = pick(&rows, Some("b@example.com"), "m", 0.0).unwrap_err();
    assert_eq!(off["refused"]["code"], "account_off");
}

#[test]
fn without_a_store_an_inactive_pick_is_refused_and_done_fails() {
    let rows = vec![
        row("a", "a@example.com", true, 90.0),
        row("b", "b@example.com", false, 10.0),
    ];
    let reply = account(None, &rows, &json!({"account": "auto"}), 0.0).unwrap();
    assert_eq!(reply["refused"]["code"], "failed");
    assert!(done(None, &json!({})).is_err());
}
