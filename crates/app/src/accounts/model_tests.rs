use super::*;
use crate::accounts::flows::AddPanel;
use crate::accounts::renders::{snapshot, Shown, NOW};
use crate::switches::ACCOUNTS_OFF;

fn on() -> Switches {
    Switches::all_on()
}

#[test]
fn the_tabs_are_claude_code_then_the_daemons_providers_in_order() {
    let s = snapshot(Shown::Claude);
    let tabs_of = tabs(&s);
    let titles: Vec<&str> = tabs_of.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Claude Code",
            "Claude Desktop",
            "Codex",
            "Antigravity",
            "Agent"
        ]
    );
    let alone = tabs(&Snapshot::default());
    assert_eq!(
        alone.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        [CLAUDE_CODE, AGENT]
    );
    assert_eq!(Tab::TokenCost.title(), "Token Cost");
    assert_eq!(initial("ops@example.com"), "O");
    assert_eq!(initial(""), "?");
}

#[test]
fn the_claude_page_has_in_use_switch_signed_out_and_lane_rows() {
    let s = snapshot(Shown::Claude);
    let p = page(CLAUDE_CODE, &s, &on(), false, NOW, Zone::UTC);
    assert_eq!(p.title, "Claude Code");
    assert_eq!(p.empty, None);
    assert_eq!(p.off, None);
    let me = &p.rows[0];
    assert!(me.in_use && me.switch.is_none());
    assert_eq!(me.subtitle, "Max 20x");
    let RowContent::Limits(groups) = &me.content else {
        panic!("the account in use shows the watcher's windows");
    };
    assert_eq!(groups[0].lines[0].label, "5 hours");
    assert_eq!(groups[0].lines[1].label, "Week");
    assert_eq!(
        me.cost.as_deref(),
        Some("Today $5.30 · 7 days $17.40 · 30 days $61.90")
    );
    let ops = &p.rows[1];
    assert_eq!(ops.subtitle, "Max 5x · night lane");
    assert!(
        ops.switch.is_some(),
        "an account live in a lane is switched to, and swaps with the main login"
    );
    let RowContent::Limits(groups) = &ops.content else {
        panic!("an account that isn't in use shows its own read");
    };
    assert_eq!(
        (
            groups[0].lines[0].label.as_str(),
            groups[0].lines[0].percent
        ),
        ("5 hours", 12.0)
    );
    assert_eq!(groups[0].lines[1].label, "Week");
    let old = &p.rows[2];
    assert_eq!(
        old.content,
        RowContent::Text {
            text: "Signed out. Add this account again to sign in.".into(),
            warning: true
        }
    );
    assert!(old.switch.is_none());
    let team = &p.rows[3];
    assert!(team.switch.is_some_and(|c| c.enabled));
    assert_eq!(
        team.content,
        RowContent::Text {
            text: "Checking limits…".into(),
            warning: false
        }
    );
    assert_eq!(team.menu[0].title, "Remove…");
    assert_eq!(
        p.add,
        AddPanel::Added {
            line: "Added team@example.com.".into()
        }
    );
    let busy = page(CLAUDE_CODE, &s, &on(), true, NOW, Zone::UTC);
    let c = busy.rows[3].switch.unwrap();
    assert!(!c.enabled && c.tooltip.is_none());
}

#[test]
fn every_claude_account_shows_its_own_limits_a_pending_read_or_why_it_failed() {
    use crate::accounts::renders::claude_report;
    let mut s = snapshot(Shown::Claude);
    let team = |s: &Snapshot| page(CLAUDE_CODE, s, &on(), false, NOW, Zone::UTC).rows[3].clone();
    assert_eq!(
        team(&s).content,
        RowContent::Text {
            text: "Checking limits…".into(),
            warning: false
        }
    );
    s.claude_usage.errors.insert(
        "a4".into(),
        "The saved login has expired. Add the account again to sign in.".into(),
    );
    assert_eq!(
        team(&s).content,
        RowContent::Text {
            text: "Couldn't read limits. The saved login has expired. Add the account again to sign in."
                .into(),
            warning: true
        }
    );
    s.claude_usage.reports.insert("a4".into(), claude_report());
    let RowContent::Limits(groups) = team(&s).content else {
        panic!("its own read");
    };
    assert_eq!(groups[0].lines.len(), 2);
    assert_eq!(groups[0].lines[1].percent_text, "58%");
    s.claude_usage.reports.insert(
        "a4".into(),
        notchling_engine::limits::report::UsageReport {
            groups: vec![],
            fetched: NOW,
        },
    );
    assert_eq!(
        team(&s).content,
        RowContent::Text {
            text: "This account reports no limits.".into(),
            warning: false
        }
    );
    let in_use = |s: &Snapshot| page(CLAUDE_CODE, s, &on(), false, NOW, Zone::UTC).rows[0].clone();
    s.claude_usage.reports.insert("a1".into(), claude_report());
    let RowContent::Limits(own) = in_use(&s).content else {
        panic!("its read, the same age as the watcher's check");
    };
    assert_eq!(own[0].lines[0].percent, 12.0, "equal ages: its own read");
    s.limits.providers[0].checked = Some(NOW + 10.0);
    let RowContent::Limits(watched) = in_use(&s).content else {
        panic!("the watcher's windows");
    };
    assert_eq!(watched[0].lines[0].percent, 41.0);
    s.claude_usage.reports.insert("a3".into(), claude_report());
    let signed_out = page(CLAUDE_CODE, &s, &on(), false, NOW, Zone::UTC).rows[2].clone();
    assert!(matches!(
        signed_out.content,
        RowContent::Text { warning: true, .. }
    ));
}

fn weekly_report(percent: f64, fetched: f64) -> notchling_engine::limits::report::UsageReport {
    use notchling_engine::limits::report::{Bar, BarKind, Group, UsageReport};
    UsageReport {
        groups: vec![Group {
            name: None,
            bars: vec![Bar {
                projected: false,
                label: "Week".into(),
                kind: BarKind::Week,
                percent,
                resets_at: None,
            }],
        }],
        fetched,
    }
}

fn watched_weekly(s: &mut Snapshot, of: Option<&str>, percent: f64, checked: f64) {
    let p = &mut s.limits.providers[0];
    p.active_id = of.map(str::to_owned);
    p.windows = vec![crate::accounts::wire::Window {
        name: "weekly".into(),
        percent,
        resets_at: None,
    }];
    p.checked = Some(checked);
}

fn in_use_percent(s: &Snapshot) -> Option<f64> {
    let row = page(CLAUDE_CODE, s, &on(), false, NOW, Zone::UTC).rows[0].clone();
    match row.content {
        RowContent::Limits(groups) => Some(groups[0].lines[0].percent),
        _ => None,
    }
}

#[test]
fn the_in_use_row_never_shows_numbers_the_watcher_read_for_another_account() {
    let mut s = snapshot(Shown::Claude);
    s.claude_usage
        .reports
        .insert("a1".into(), weekly_report(51.0, NOW));
    watched_weekly(&mut s, Some("a4"), 100.0, NOW + 10.0);
    assert_eq!(in_use_percent(&s), Some(51.0), "a4's numbers, a1 in use");
    watched_weekly(&mut s, Some("a1"), 100.0, NOW + 10.0);
    assert_eq!(in_use_percent(&s), Some(100.0), "its own, and newer");
    watched_weekly(&mut s, None, 100.0, NOW + 10.0);
    assert_eq!(in_use_percent(&s), Some(51.0), "numbers naming no account");
}

#[test]
fn another_accounts_watched_numbers_are_no_stand_in_for_a_read_that_has_not_come() {
    let mut s = snapshot(Shown::Claude);
    s.claude_usage.reports.remove("a1");
    watched_weekly(&mut s, Some("a4"), 100.0, NOW + 10.0);
    let row = page(CLAUDE_CODE, &s, &on(), false, NOW, Zone::UTC).rows[0].clone();
    assert_eq!(
        row.content,
        RowContent::Text {
            text: "Checking limits…".into(),
            warning: false
        }
    );
}

#[test]
fn off_lists_the_names_and_every_control_says_why() {
    let s = snapshot(Shown::Off);
    let p = page(CLAUDE_CODE, &s, &Switches::all_off(), false, NOW, Zone::UTC);
    assert_eq!(p.off, Some(ACCOUNTS_OFF));
    assert_eq!(p.rows.len(), 4);
    for row in &p.rows {
        assert!(!row.in_use);
        if let Some(c) = row.switch {
            assert_eq!(c.tooltip, Some(ACCOUNTS_OFF));
        }
        assert_eq!(
            row.menu[0].control,
            Control {
                enabled: false,
                tooltip: Some(ACCOUNTS_OFF)
            }
        );
        assert!(matches!(
            row.content,
            RowContent::Text { .. } | RowContent::None
        ));
    }
    let AddPanel::Idle { add, .. } = p.add else {
        panic!()
    };
    assert_eq!(add.tooltip, Some(ACCOUNTS_OFF));
    let codex = page(CODEX, &s, &Switches::all_off(), false, NOW, Zone::UTC);
    assert_eq!(codex.rows.len(), 2, "saved Codex names list while off");
    assert!(codex.rows.iter().all(|r| !r.menu[0].control.enabled));
    let live = page(CLAUDE_CODE, &s, &on(), false, NOW, Zone::UTC);
    assert!(live.rows.iter().all(|r| r.menu[0].control.enabled));
    assert!(codex.rows.iter().all(|r| !r.in_use));
    let d = page(
        CLAUDE_CODE,
        &s,
        &Switches::detached(),
        false,
        NOW,
        Zone::UTC,
    );
    assert_eq!(d.off, Some(crate::acting::DETACHED_MESSAGE));
}

#[test]
fn provider_pages_show_their_reports_defaults_and_remove_words() {
    let s = snapshot(Shown::Claude);
    let codex = page(CODEX, &s, &on(), false, NOW, Zone::UTC);
    assert_eq!(codex.title, "Codex");
    let me = &codex.rows[0];
    assert!(me.in_use);
    assert_eq!(me.subtitle, "Plus");
    let RowContent::Limits(groups) = &me.content else {
        panic!("the report");
    };
    assert_eq!(groups[0].name.as_deref(), Some("Codex"));
    assert_eq!(groups[0].lines[0].label, "5 hours");
    let work = &codex.rows[1];
    assert_eq!(work.subtitle, "ChatGPT");
    assert!(work.switch.is_some_and(|c| c.enabled));
    assert_eq!(
        work.content,
        RowContent::Text {
            text: "Limits show again once you switch to it.".into(),
            warning: false
        }
    );
    let agy = page(ANTIGRAVITY, &s, &on(), false, NOW, Zone::UTC);
    assert!(matches!(&agy.rows[0].content, RowContent::Limits(g) if g.len() == 2));
    assert_eq!(agy.rows[0].subtitle, "Google Account");
    let desktop = page(CLAUDE_DESKTOP, &s, &on(), false, NOW, Zone::UTC);
    assert_eq!(desktop.rows[0].content, RowContent::None);
    assert!(
        desktop.rows[1].switch.is_none(),
        "not saved in Desktop: no Switch"
    );
    assert_eq!(desktop.rows[1].menu[0].title, "Remove from List…");
    let waiting = snapshot(Shown::Codex);
    let codex = page(CODEX, &waiting, &on(), false, NOW, Zone::UTC);
    assert!(codex.rows[1].switch.is_some_and(|c| !c.enabled));
    assert!(matches!(
        codex.add,
        AddPanel::Waiting {
            url: Some(_),
            copy_link: false,
            ..
        }
    ));
    let none = page("gemini", &s, &on(), false, NOW, Zone::UTC);
    assert!(none.rows.is_empty() && none.empty.is_some());
}

#[test]
fn a_provider_row_says_why_its_limits_cannot_be_read() {
    let mut s = snapshot(Shown::Claude);
    let ids: Vec<String> = page(CODEX, &s, &on(), false, NOW, Zone::UTC)
        .rows
        .iter()
        .map(|row| row.id.clone())
        .collect();
    let why = ids
        .iter()
        .map(|id| (id.clone(), "Codex refused it.".to_string()))
        .collect();
    s.limit_errors.insert(CODEX.into(), why);
    let codex = page(CODEX, &s, &on(), false, NOW, Zone::UTC);
    assert!(
        matches!(codex.rows[0].content, RowContent::Limits(_)),
        "a report that was read stays"
    );
    assert_eq!(
        codex.rows[1].content,
        RowContent::Text {
            text: "Couldn't read limits. Codex refused it.".into(),
            warning: true
        }
    );
}

#[test]
fn a_calm_note_about_limits_is_shown_as_it_is_and_is_no_warning() {
    let mut s = snapshot(Shown::Claude);
    let id = page(CODEX, &s, &on(), false, NOW, Zone::UTC).rows[1]
        .id
        .clone();
    let reply = serde_json::json!({"errors": {id.clone(): "Use it once in Codex."},
        "calm": [id.clone()]});
    s.limit_errors
        .insert(CODEX.into(), crate::accounts::wire::parse_errors(&reply));
    s.limit_calm
        .insert(CODEX.into(), crate::accounts::wire::parse_calm(&reply));
    assert_eq!(
        page(CODEX, &s, &on(), false, NOW, Zone::UTC).rows[1].content,
        RowContent::Text {
            text: "Use it once in Codex.".into(),
            warning: false
        }
    );
}

#[test]
fn a_closed_antigravity_is_a_plain_hint_and_no_warning() {
    let mut s = snapshot(Shown::Claude);
    s.usage.remove(ANTIGRAVITY);
    let p = s.providers.providers.iter().find(|p| p.id == ANTIGRAVITY);
    let id = p.and_then(|p| p.active_id.clone()).unwrap();
    let why = [(id.clone(), "No answer from Antigravity.".to_string())];
    s.limit_errors.insert(ANTIGRAVITY.into(), why.into());
    let shown = page(ANTIGRAVITY, &s, &on(), false, NOW, Zone::UTC);
    let row = shown.rows.iter().find(|row| row.id == id).unwrap();
    assert_eq!(
        row.content,
        RowContent::Text {
            text: "Open Antigravity or an Antigravity chat to read its limits.".into(),
            warning: false
        }
    );
}

#[test]
fn a_claude_desktop_row_shows_the_limits_of_the_same_claude_code_account() {
    use crate::accounts::renders::claude_report;
    let mut s = snapshot(Shown::Claude);
    let uuid = page(CLAUDE_DESKTOP, &s, &on(), false, NOW, Zone::UTC).rows[0]
        .id
        .clone();
    let code_id = format!("{uuid}:org-1");
    s.claude.accounts[0].id = code_id.clone();
    s.claude_usage.reports.insert(code_id, claude_report());
    let desktop = page(CLAUDE_DESKTOP, &s, &on(), false, NOW, Zone::UTC);
    let RowContent::Limits(groups) = &desktop.rows[0].content else {
        panic!("the Claude Code account's limits");
    };
    assert_eq!(groups[0].lines.len(), 2);
    assert_eq!(
        desktop.rows[1].content,
        RowContent::None,
        "another account's limits never show"
    );
}

#[test]
fn the_codex_page_shows_what_is_left_and_the_credit_note_but_claude_still_shows_used() {
    use notchling_engine::providers::usage::{Reached, Standing};
    let mut s = snapshot(Shown::Claude);
    let me = |s: &Snapshot| page(CODEX, s, &on(), false, NOW, Zone::UTC).rows[0].clone();
    let RowContent::Limits(groups) = me(&s).content else {
        panic!("the report");
    };
    assert_eq!(groups.len(), 1, "no standing, no note");
    assert_eq!(groups[0].lines[0].percent_text, "59% left");
    assert_eq!(groups[0].lines[1].percent_text, "27% left");
    s.standing.insert(
        CODEX.into(),
        std::collections::BTreeMap::from([(
            "u1:o1".to_owned(),
            Standing {
                reached: Some(Reached::Credits),
                credits: None,
            },
        )]),
    );
    let RowContent::Limits(groups) = me(&s).content else {
        panic!("the report and the note");
    };
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[1].notes[0].text, "Workspace is out of credits");
    let claude = page(CLAUDE_CODE, &s, &on(), false, NOW, Zone::UTC);
    let RowContent::Limits(own) = &claude.rows[1].content else {
        panic!("a lane's own report");
    };
    assert_eq!(own[0].lines[1].percent_text, "58%", "Claude is still used");
    let agy = page(ANTIGRAVITY, &s, &on(), false, NOW, Zone::UTC);
    let RowContent::Limits(agy) = &agy.rows[0].content else {
        panic!("the report");
    };
    assert_eq!(
        agy[0].lines[0].percent_text, "92%",
        "Antigravity is still used"
    );
}

#[test]
fn a_codex_account_with_no_bars_but_a_standing_still_says_so() {
    use notchling_engine::providers::usage::{Reached, Standing};
    let mut s = snapshot(Shown::Claude);
    let work = |s: &Snapshot| page(CODEX, s, &on(), false, NOW, Zone::UTC).rows[1].clone();
    assert!(matches!(work(&s).content, RowContent::Text { .. }));
    s.standing.insert(
        CODEX.into(),
        std::collections::BTreeMap::from([(
            "u2:o2".to_owned(),
            Standing {
                reached: Some(Reached::Limit),
                credits: None,
            },
        )]),
    );
    let RowContent::Limits(groups) = work(&s).content else {
        panic!("the note");
    };
    assert_eq!(groups[0].notes[0].text, "Usage limit reached");
}

#[test]
fn a_provider_still_starting_or_ending_an_add_offers_no_switch_or_remove() {
    let mut s = snapshot(Shown::Claude);
    let codex = page(CODEX, &s, &on(), false, NOW, Zone::UTC);
    assert!(codex.rows[1].switch.is_some_and(|c| c.enabled));
    assert!(codex.rows[1].menu[0].control.enabled);
    let listed = s.providers.providers.iter_mut().find(|p| p.id == CODEX);
    listed.unwrap().add_attempt = Some(7);
    let codex = page(CODEX, &s, &on(), false, NOW, Zone::UTC);
    assert!(codex.rows[1].switch.is_some_and(|c| !c.enabled));
    assert!(codex.rows.iter().all(|r| !r.menu[0].control.enabled));
    let AddPanel::Idle { add, .. } = codex.add else {
        panic!()
    };
    assert!(!add.enabled);
}

fn notes_of(content: &RowContent) -> Vec<(String, bool)> {
    match content {
        RowContent::None => Vec::new(),
        RowContent::Text { text, warning } => vec![(text.clone(), *warning)],
        RowContent::Limits(groups) => groups
            .iter()
            .flat_map(|g| g.notes.iter().map(|n| (n.text.clone(), n.warning)))
            .collect(),
    }
}

fn logging_in(state: &str, message: &str) -> Snapshot {
    let mut s = snapshot(Shown::Claude);
    let reply = serde_json::json!({"account": "a2", "state": state, "message": message});
    let (account, login) = crate::accounts::wire::parse_login(&reply).unwrap();
    s.claude.logins.insert(account, login);
    s
}

#[test]
fn a_log_in_under_way_keeps_the_button_off_and_says_so() {
    let s = logging_in("working", "Under way");
    let p = page(CLAUDE_CODE, &s, &on(), false, NOW, Zone::UTC);
    let row = &p.rows[1];
    assert!(!row.login.as_ref().unwrap().enabled);
    assert!(!row.at_page);
    assert!(notes_of(&row.content).contains(&("Under way".to_owned(), false)));
    assert!(p.rows[0].login.is_none());
}

#[test]
fn a_log_in_waiting_for_the_browser_can_open_the_page_again_or_be_cancelled() {
    let s = logging_in("sign_in", "Sign in there");
    let p = page(CLAUDE_CODE, &s, &on(), false, NOW, Zone::UTC);
    let row = &p.rows[1];
    assert!(row.login.as_ref().unwrap().enabled);
    assert!(row.at_page && !p.rows[0].at_page);
    assert!(notes_of(&row.content).contains(&("Sign in there".to_owned(), false)));
}

#[test]
fn an_old_sign_in_never_says_signed_in_on_a_row_that_is_paused_or_signed_out() {
    let said = ("Signed in.".to_owned(), false);
    let shows = |s: &Snapshot| {
        let p = page(CLAUDE_CODE, s, &on(), false, NOW, Zone::UTC);
        notes_of(&p.rows[1].content).contains(&said)
    };
    let s = logging_in("signed_in", "Signed in.");
    assert!(shows(&s));
    let mut paused = s.clone();
    let expired = notchling_engine::limits::paused::Paused::login_expired(None);
    paused.claude_usage.paused.insert("a2".into(), expired);
    assert!(!shows(&paused));
    let mut signed_out = s;
    signed_out.claude.accounts[1].needs_login = true;
    assert!(!shows(&signed_out));
}

#[test]
fn a_log_in_that_ended_says_what_happened() {
    let s = logging_in("signed_in", "Signed in.");
    let p = page(CLAUDE_CODE, &s, &on(), false, NOW, Zone::UTC);
    assert!(p.rows[1].login.is_none());
    assert!(notes_of(&p.rows[1].content).contains(&("Signed in.".to_owned(), false)));

    let mut s = logging_in("failed", "It did not work.");
    let p = page(CLAUDE_CODE, &s, &on(), false, NOW, Zone::UTC);
    let said = ("It did not work.".to_owned(), true);
    assert!(
        !notes_of(&p.rows[1].content).contains(&said),
        "an old failure is not shown once the login is good"
    );
    s.claude.accounts[1].needs_login = true;
    let p = page(CLAUDE_CODE, &s, &on(), false, NOW, Zone::UTC);
    assert!(p.rows[1].login.as_ref().unwrap().enabled);
    assert!(notes_of(&p.rows[1].content).contains(&said));
}

#[test]
fn a_row_whose_place_holds_another_accounts_login_says_so_and_what_helps() {
    let reason = "Another account is signed in there · open a session and sign in with /login in its terminal";
    let paused = serde_json::json!({"reason": "login_expired", "fetched": NOW - 600.0,
        "other_account": true});
    let notes = |s: &Snapshot| {
        let p = page(CLAUDE_CODE, s, &on(), false, NOW, Zone::UTC);
        assert!(p.rows[1].paused && p.rows[1].login.is_some());
        notes_of(&p.rows[1].content)
    };
    let who = "one@example.com is signed in there";
    for renewal in [None, Some(crate::accounts::wire::Renewal::Failed)] {
        for read in [true, false] {
            let mut s = logging_in("failed", who);
            let paused = serde_json::from_value(paused.clone()).unwrap();
            s.claude_usage.paused.insert("a2".into(), paused);
            if let Some(state) = renewal {
                s.claude_usage.renewals.insert("a2".into(), state);
            }
            if !read {
                s.claude_usage.reports.remove("a2");
            }
            assert!(notes(&s).contains(&(who.to_owned(), true)));
            s.claude.logins.clear();
            assert_eq!(notes(&s), [(reason.to_owned(), true)], "{renewal:?} {read}");
        }
    }
}

#[test]
fn a_used_up_limit_says_when_it_resets() {
    let mut s = snapshot(Shown::Claude);
    let report = s.claude_usage.reports.get_mut("a2").unwrap();
    let mut model = report.groups[0].bars[1].clone();
    model.label = "Opus".into();
    for bar in &mut report.groups[0].bars {
        bar.percent = 100.0;
        bar.resets_at = Some(NOW + 2.0 * 3600.0);
    }
    report.groups[0].bars.push(model);
    let p = page(CLAUDE_CODE, &s, &on(), false, NOW, Zone::UTC);
    let notes: Vec<String> = notes_of(&p.rows[1].content)
        .into_iter()
        .map(|n| n.0)
        .collect();
    assert_eq!(
        notes,
        [
            "Weekly limit used up · resets in 2h 0m",
            "5-hour limit used up · resets in 2h 0m"
        ]
    );
}
