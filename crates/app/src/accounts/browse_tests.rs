use super::*;
use crate::accounts::limits::Fill;
use crate::accounts::model::{ANTIGRAVITY, CLAUDE_DESKTOP, CODEX};
use crate::accounts::renders::{self, Shown};

fn fixture(shown: Shown) -> (Snapshot, Vec<Entry>) {
    let s = renders::snapshot(shown);
    let switches = renders::switches(shown);
    let pages = pages(&s, &switches, false, renders::NOW, Zone::UTC);
    let entries = entries(&s, &pages);
    (s, entries)
}

fn emails(entries: &[Entry], shown: &[usize]) -> Vec<String> {
    shown
        .iter()
        .map(|i| format!("{}:{}", entries[*i].row.provider, entries[*i].row.email))
        .collect()
}

#[test]
fn every_provider_but_the_agent_gives_its_rows_in_tab_order() {
    let (_, entries) = fixture(Shown::Claude);
    let providers: Vec<&str> = entries.iter().map(|e| e.row.provider.as_str()).collect();
    assert_eq!(
        providers,
        [
            CLAUDE_CODE,
            CLAUDE_CODE,
            CLAUDE_CODE,
            CLAUDE_CODE,
            CLAUDE_DESKTOP,
            CLAUDE_DESKTOP,
            CODEX,
            CODEX,
            ANTIGRAVITY
        ]
    );
}

#[test]
fn counts_cover_all_providers_and_the_three_filters() {
    let (s, entries) = fixture(Shown::Claude);
    let c = counts(&entries, &providers(&s), 2);
    assert_eq!(c.all, 9);
    assert_eq!(
        c.providers,
        vec![
            (CLAUDE_CODE.to_owned(), 4),
            (CLAUDE_DESKTOP.to_owned(), 2),
            (CODEX.to_owned(), 2),
            (ANTIGRAVITY.to_owned(), 1),
            (AGENT.to_owned(), 2),
        ]
    );
    assert_eq!(c.in_use, 4);
    assert_eq!(c.signed_out, 1);
    assert!(c.near_limit >= 1);
}

#[test]
fn signed_out_keeps_only_accounts_that_need_a_login() {
    let (_, entries) = fixture(Shown::Claude);
    let shown = visible(&entries, &Filter::SignedOut, "");
    assert_eq!(emails(&entries, &shown), ["claudeCode:old@example.com"]);
}

#[test]
fn near_limit_means_a_bar_past_the_warm_mark() {
    let (_, entries) = fixture(Shown::Claude);
    for i in visible(&entries, &Filter::NearLimit, "") {
        let worst = mark(&entries[i].row).map(|l| l.fill);
        assert!(matches!(worst, Some(Fill::Warm | Fill::Hot)));
    }
    let me = entries
        .iter()
        .find(|e| e.row.provider == CLAUDE_CODE && e.row.email == "me@example.com")
        .map(|e| e.near_limit);
    assert_eq!(me, Some(true));
}

#[test]
fn nothing_is_near_a_limit_while_accounts_is_off() {
    let (_, entries) = fixture(Shown::Off);
    assert!(visible(&entries, &Filter::NearLimit, "").is_empty());
    assert!(visible(&entries, &Filter::InUse, "").is_empty());
}

#[test]
fn a_provider_filter_keeps_its_own_rows() {
    let (_, entries) = fixture(Shown::Claude);
    let shown = visible(&entries, &Filter::Provider(CODEX.into()), "");
    assert_eq!(
        emails(&entries, &shown),
        ["codex:me@example.com", "codex:work@example.com"]
    );
}

#[test]
fn search_matches_email_plan_and_lane_and_puts_email_starts_first() {
    let (_, entries) = fixture(Shown::Claude);
    let by_lane = visible(&entries, &Filter::All, "night");
    assert_eq!(emails(&entries, &by_lane), ["claudeCode:ops@example.com"]);
    let by_plan = visible(&entries, &Filter::Provider(CLAUDE_CODE.into()), "pro");
    assert_eq!(emails(&entries, &by_plan), ["claudeCode:old@example.com"]);
    let both = visible(&entries, &Filter::All, "te");
    assert_eq!(
        emails(&entries, &both)[..2],
        [
            "claudeCode:team@example.com",
            "claudeDesktop:team@example.com"
        ]
    );
    assert!(visible(&entries, &Filter::All, "nobody").is_empty());
}

#[test]
fn search_words_must_all_match() {
    let (_, entries) = fixture(Shown::Claude);
    let shown = visible(&entries, &Filter::All, "ops max");
    assert_eq!(emails(&entries, &shown), ["claudeCode:ops@example.com"]);
    assert!(visible(&entries, &Filter::All, "ops team").is_empty());
}

#[test]
fn the_pick_stays_while_shown_and_falls_back_to_the_first_row() {
    let (_, entries) = fixture(Shown::Claude);
    let shown = visible(&entries, &Filter::All, "");
    let ops = key(CLAUDE_CODE, "a2");
    let at = picked(&entries, &shown, Some(&ops)).unwrap();
    assert_eq!(entries[at].key(), ops);
    let codex = visible(&entries, &Filter::Provider(CODEX.into()), "");
    let at = picked(&entries, &codex, Some(&ops)).unwrap();
    assert_eq!(entries[at].row.provider, CODEX);
    assert_eq!(picked(&entries, &[], Some(&ops)), None);
}

#[test]
fn lanes_come_from_the_lane_list() {
    let (_, entries) = fixture(Shown::Claude);
    let ops = entries.iter().find(|e| e.key() == key(CLAUDE_CODE, "a2"));
    assert_eq!(ops.map(|e| e.lanes.clone()), Some(vec!["night".to_owned()]));
}

#[test]
fn add_is_held_only_while_a_sign_in_runs() {
    let on = Control {
        enabled: true,
        tooltip: None,
    };
    let idle = AddPanel::Idle { note: "", add: on };
    assert!(add_control(Some(&idle)).enabled);
    let added = AddPanel::Added {
        line: "Added".into(),
    };
    assert!(add_control(Some(&added)).enabled);
    assert!(!add_control(Some(&AddPanel::Saving)).enabled);
    let waiting = AddPanel::Waiting {
        line: "",
        note: "",
        url: None,
        copy_link: false,
    };
    assert!(!add_control(Some(&waiting)).enabled);
    assert!(!add_control(None).enabled);
}

#[test]
fn add_goes_to_the_picked_provider_or_claude_code() {
    let (_, entries) = fixture(Shown::Claude);
    assert_eq!(add_provider(&Filter::Provider(CODEX.into()), None), CODEX);
    assert_eq!(add_provider(&Filter::All, entries.last()), ANTIGRAVITY);
    assert_eq!(add_provider(&Filter::InUse, None), CLAUDE_CODE);
}
