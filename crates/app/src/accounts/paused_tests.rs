use super::*;
use crate::accounts::limits::Zone;
use crate::accounts::model::{page, AccountRow, CLAUDE_CODE};
use crate::accounts::renders::{snapshot, Shown, NOW};
use crate::accounts::wire::{parse_claude_usage, Renewal};
use crate::switches::Switches;
use notchling_engine::limits::text::{clock, Zone as TextZone};
use serde_json::json;

fn row(id: &str, paused: Option<Paused>) -> AccountRow {
    let mut s = snapshot(Shown::Claude);
    if let Some(p) = paused {
        s.claude_usage.paused.insert(id.into(), p);
    }
    page(CLAUDE_CODE, &s, &Switches::all_on(), false, NOW, Zone::UTC)
        .rows
        .into_iter()
        .find(|r| r.id == id)
        .expect("the account's row")
}

#[test]
fn a_paused_account_with_no_reading_says_so_in_its_row() {
    let row = row("a4", Some(Paused::login_expired(Some(NOW - 600.0))));
    assert!(row.paused);
    assert_eq!(
        row.content,
        RowContent::Text {
            text: since(NOW - 600.0),
            warning: true,
        }
    );
}

fn since(fetched: f64) -> String {
    let at = clock(fetched, NOW, TextZone::UTC);
    format!("Limits not read since {at} · {RENEWS}")
}

const RENEWS: &str = "Claude Code renews the login the next time it runs";

#[test]
fn a_reading_older_than_six_days_shows_its_date() {
    let old = row(
        "a4",
        Some(Paused::login_expired(Some(NOW - 8.0 * 86_400.0))),
    );
    assert_eq!(
        old.content,
        RowContent::Text {
            text: format!("Limits not read since Jan 7 · {RENEWS}"),
            warning: true,
        }
    );
    let recent = row(
        "a4",
        Some(Paused::login_expired(Some(NOW - 5.0 * 86_400.0))),
    );
    assert_eq!(
        recent.content,
        RowContent::Text {
            text: since(NOW - 5.0 * 86_400.0),
            warning: true,
        }
    );
}

fn lines_of_a2(paused: bool) -> Vec<(String, Option<String>)> {
    let mut s = snapshot(Shown::Claude);
    let report = s.claude_usage.reports.get_mut("a2").expect("a report");
    report.fetched = NOW - 3600.0;
    let bars = &mut report.groups[0].bars;
    bars[0].percent = 100.0;
    bars[0].resets_at = Some(NOW - 60.0);
    bars[1].percent = 58.0;
    bars[1].resets_at = Some(NOW - 2.0 * 3600.0);
    if paused {
        s.claude_usage
            .paused
            .insert("a2".into(), Paused::login_expired(Some(NOW - 3600.0)));
    }
    let row = page(CLAUDE_CODE, &s, &Switches::all_on(), false, NOW, Zone::UTC)
        .rows
        .into_iter()
        .find(|r| r.id == "a2")
        .expect("the account's row");
    assert_eq!(row.login.is_some(), paused);
    let RowContent::Limits(groups) = row.content else {
        panic!("bars");
    };
    groups
        .into_iter()
        .flat_map(|g| g.lines)
        .map(|line| (line.percent_text, line.resets))
        .collect()
}

#[test]
fn a_paused_account_shows_a_window_whose_reset_has_passed_as_empty() {
    let resetting = Some("resetting".to_string());
    assert_eq!(
        lines_of_a2(true),
        [
            ("0%".to_string(), None),
            ("58%".to_string(), resetting.clone())
        ]
    );
    assert_eq!(
        lines_of_a2(false),
        [
            ("100%".to_string(), resetting.clone()),
            ("58%".to_string(), resetting)
        ]
    );
}

#[test]
fn a_paused_account_keeps_its_last_bars_and_adds_the_note() {
    let row = row("a2", Some(Paused::login_expired(Some(NOW - 2.0 * 3600.0))));
    assert!(row.paused);
    let RowContent::Limits(groups) = row.content else {
        panic!("the last bars stay");
    };
    assert!(groups.iter().any(|g| !g.lines.is_empty()));
    let note = &groups.last().expect("a note").notes[0];
    assert_eq!(note.text, since(NOW - 2.0 * 3600.0));
    assert!(note.warning);
}

#[test]
fn a_fresh_login_has_no_paused_note() {
    let row = row("a2", None);
    assert!(!row.paused);
    let RowContent::Limits(groups) = row.content else {
        panic!("bars");
    };
    assert!(groups
        .iter()
        .flat_map(|g| &g.notes)
        .all(|n| !n.text.starts_with("Limits not read")));
}

#[test]
fn log_in_shows_only_for_a_paused_account() {
    let paused = Paused::login_expired(Some(NOW - 600.0));
    assert!(row("a2", Some(paused)).login.is_some());
    assert!(row("a4", Some(paused)).login.is_some());
    assert!(row("a2", None).login.is_none());
    assert!(row("a1", None).login.is_none());
}

#[test]
fn a_paused_account_never_read_says_the_next_job_renews_its_login() {
    let row = row("a4", Some(Paused::login_expired(None)));
    assert_eq!(
        row.content,
        RowContent::Text {
            text: format!("Limits not read yet · {RENEWS}"),
            warning: true,
        }
    );
}

#[test]
fn a_paused_account_whose_renewal_failed_still_asks_for_sign_in() {
    let mut s = snapshot(Shown::Claude);
    s.claude_usage
        .paused
        .insert("a2".into(), Paused::login_expired(Some(NOW - 600.0)));
    s.claude_usage.renewals.insert("a2".into(), Renewal::Failed);
    let row = page(CLAUDE_CODE, &s, &Switches::all_on(), false, NOW, Zone::UTC)
        .rows
        .into_iter()
        .find(|r| r.id == "a2")
        .expect("the account's row");
    let RowContent::Limits(groups) = row.content else {
        panic!("the last bars stay");
    };
    let note = &groups.last().expect("a note").notes[0];
    assert_eq!(
        note.text,
        "Claude Code couldn't renew this login. Use Add to sign in again."
    );
}

#[test]
fn the_paused_words_say_how_long_ago_the_limits_were_read() {
    let paused = |ago: Option<f64>| text(&Paused::login_expired(ago.map(|a| NOW - a)), NOW);
    assert_eq!(paused(None), "Stats paused: login expired");
    assert_eq!(
        paused(Some(5.0)),
        "Stats paused: login expired · read 1 min ago"
    );
    assert_eq!(
        paused(Some(3.0 * 86_400.0)),
        "Stats paused: login expired · read 3 d ago"
    );
}

#[test]
fn the_paused_words_name_another_account_signed_in_there() {
    let paused = Paused {
        other_account: true,
        ..Paused::login_expired(Some(NOW - 600.0))
    };
    let said = text(&paused, NOW);
    assert_eq!(said, row_text(&paused, NOW, Zone::UTC));
    assert!(
        said.starts_with("Another account is signed in there"),
        "{said}"
    );
}

#[test]
fn the_usage_reply_names_the_paused_accounts() {
    let usage = parse_claude_usage(&json!({
        "reports": {},
        "errors": {},
        "paused": {
            "a": {"reason": "login_expired", "fetched": 1_800_000_000.0},
            "b": {"reason": "login_expired"},
            "c": {"reason": "other"},
            "d": 3
        }
    }));
    assert_eq!(usage.paused.len(), 2);
    assert_eq!(
        usage.paused["a"],
        Paused::login_expired(Some(1_800_000_000.0))
    );
    assert_eq!(usage.paused["b"], Paused::login_expired(None));
    assert!(parse_claude_usage(&json!({"reports": {}}))
        .paused
        .is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn open_session_picks_the_accounts_own_place() {
    use crate::accounts::wire::Lane;
    let mut s = Snapshot {
        lanes: vec![Lane {
            name: "two".into(),
            path: "/lanes/two".into(),
            account_id: Some("x".into()),
            email: None,
        }],
        ..Snapshot::default()
    };
    s.claude.active = Some("y".into());
    assert_eq!(pick(&s, "x"), Pick::Claude(Some("/lanes/two".into())));
    assert_eq!(pick(&s, "y"), Pick::Claude(None));
    assert_eq!(pick(&s, "z"), Pick::ClaudeSaved("z".into()));
}

#[test]
fn log_in_needs_both_accounts_and_acting() {
    use crate::acting::{Acting, Control};
    let on = Control {
        enabled: true,
        tooltip: None,
    };
    assert!(crate::accounts::model::login_control(on, Acting::On).enabled);
    let off = crate::accounts::model::login_control(on, Acting::Off);
    assert!(!off.enabled);
    assert_eq!(off.tooltip, Acting::Off.message());
    let detached = crate::accounts::model::login_control(on, Acting::Detached);
    assert_eq!(detached.tooltip, Acting::Detached.message());
    let accounts_off = Control {
        enabled: false,
        tooltip: Some("Accounts is off."),
    };
    let both = crate::accounts::model::login_control(accounts_off, Acting::Off);
    assert_eq!(both.tooltip, Some("Accounts is off."));
}
