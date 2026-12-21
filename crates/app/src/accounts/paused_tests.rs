use super::*;
use crate::accounts::limits::Zone;
use crate::accounts::model::{page, AccountRow, CLAUDE_CODE};
use crate::accounts::renders::{snapshot, Shown, NOW};
use crate::accounts::wire::parse_claude_usage;
use crate::switches::Switches;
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
            text: "Stats paused: login expired · read 10 min ago · Sign in again in the main login"
                .into(),
            warning: true,
        }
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
    assert_eq!(
        note.text,
        "Stats paused: login expired · read 2 h ago · Sign in again in the night lane"
    );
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
        .all(|n| !n.text.starts_with("Stats paused")));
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
fn the_paused_line_names_the_lane_to_sign_in_to() {
    let lane = text_in(&Paused::login_expired(None), NOW, Some("son-dtt"));
    assert_eq!(
        lane,
        "Stats paused: login expired · Sign in again in the son-dtt lane"
    );
    let main = text_in(&Paused::login_expired(None), NOW, None);
    assert_eq!(
        main,
        "Stats paused: login expired · Sign in again in the main login"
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
