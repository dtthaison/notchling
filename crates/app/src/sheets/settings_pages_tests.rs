use serde_json::{json, Value};

use super::*;
use crate::sheets::agents::Page;
use crate::sheets::settings::{sections, Daemon};

fn none(_: &str) -> Option<Value> {
    None
}

fn every(read: &dyn Fn(&str) -> Option<Value>) -> Vec<(Page, Section)> {
    index(
        sections(read, &Daemon::detached()),
        read,
        &crate::accounts::agent::parse_endpoints(
            &json!({"endpoints": [{"name": "work", "url": "http://127.0.0.1:8000/v1", "models": []}]}),
        ),
    )
}

#[test]
fn the_general_sections_land_on_their_own_pages() {
    let titles: Vec<&str> = sections(&none, &Daemon::detached())
        .iter()
        .map(|s| s.title)
        .collect();
    let pairs: Vec<(Page, &str)> = GENERAL_PAGES.into_iter().zip(titles).collect();
    assert_eq!(
        pairs,
        [
            (Page::General, t::settings::section_general()),
            (Page::Search, t::settings::section_search()),
            (Page::Permissions, t::settings::section_daemon()),
            (Page::Delegation, t::settings::section_delegation()),
            (Page::KeepAwake, t::settings::section_keep_mac_awake()),
            (Page::Notch, t::settings::section_notch()),
            (Page::Notch, t::settings::section_attention()),
            (Page::Chat, t::settings::section_chat()),
        ]
    );
}

#[test]
fn every_row_has_a_description_and_a_page() {
    let all = every(&none);
    assert!(all.iter().map(|(_, s)| s.rows.len()).sum::<usize>() > 40);
    for (page, section) in &all {
        assert!(Page::ALL.contains(page), "{page:?}");
        for row in &section.rows {
            let text = about(row)
                .unwrap_or_else(|| panic!("no description {} for {}", about_key(row), row.title));
            assert!(text.ends_with('.') && !text.contains('\n'), "{text}");
            assert!(text.len() < 110, "{text}");
        }
    }
}

#[test]
fn every_page_but_changed_is_reached_from_the_sidebar_with_a_unique_id() {
    let mut ids: Vec<&str> = Page::ALL.iter().map(|p| p.id()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), Page::ALL.len());
    for page in Page::ALL {
        assert_eq!(Page::from_id(page.id()), Some(page));
    }
}

#[test]
fn the_limit_rows_are_on_limits_and_the_delegation_switches_on_delegation() {
    let all = every(&none);
    assert_eq!(page_of(&all, "limitMode"), Some(Page::Limits));
    assert_eq!(page_of(&all, "antigravityLimitMode"), Some(Page::Limits));
    assert_eq!(page_of(&all, "delegateCodex"), Some(Page::Delegation));
    assert_eq!(page_of(&all, "delegateClaude"), Some(Page::Delegation));
    assert_eq!(
        page_of(&all, "codexNetwork"),
        Some(Page::Agent(crate::sheets::agents::Tool::Codex))
    );
    assert_eq!(page_of(&all, "skillsAutoUpdate"), Some(Page::Costs));
    assert_eq!(page_of(&all, "showPet"), Some(Page::Notch));
}

#[test]
fn search_finds_a_row_by_its_title_or_its_description() {
    let all = every(&none);
    let hits = |q: &str| -> Vec<&'static str> {
        found(all.clone(), &|page, section, row| {
            matches(page, section, row, q)
        })
        .into_iter()
        .flat_map(|(_, s)| s.rows)
        .map(|r| r.key)
        .collect()
    };
    assert!(hits("pet").contains(&"showPet"));
    assert!(hits("sleeping").contains(&"mode"));
    assert!(hits("NOTCH width").contains(&"notchWidth"));
    assert!(hits("zzzz nothing").is_empty());
}

#[test]
fn changed_lists_only_rows_that_left_their_default() {
    let read = |key: &str| match key {
        "showPet" => Some(json!(false)),
        "notchWidth" => Some(json!("medium")),
        "codexLimitMode" => Some(json!("notify")),
        _ => None,
    };
    let all = index(sections(&read, &Daemon::detached()), &read, &[]);
    let keys: Vec<&str> = found(all, &|_, _, row| changed(row, &read))
        .into_iter()
        .flat_map(|(_, s)| s.rows)
        .map(|r| r.key)
        .collect();
    assert!(keys.contains(&"showPet"));
    assert!(!keys.contains(&"notchWidth"));
    assert!(keys.iter().all(|k| !k.is_empty()));
}

#[test]
fn counts_are_the_rows_of_a_page() {
    let all = every(&none);
    assert_eq!(count(&all, Page::Chat), Some(2));
    assert!(count(&all, Page::Notch).is_some_and(|n| n >= 7));
    assert_eq!(count(&all, Page::Organizations), None);
}

#[test]
fn a_key_with_no_default_resets_to_none_and_is_changed_only_when_set() {
    let blank = |key: &str| (key == "agentDefaultEndpoint").then(|| json!(""));
    let named = |key: &str| (key == "agentDefaultEndpoint").then(|| json!("work"));
    let all = every(&named);
    let row = all
        .iter()
        .flat_map(|(_, s)| s.rows.iter())
        .find(|r| r.key == "agentDefaultEndpoint")
        .expect("the endpoint row")
        .clone();
    assert!(!changed(&row, &blank));
    assert!(changed(&row, &named));
    assert_eq!(reset_value("agentDefaultEndpoint"), Some(json!("")));
    assert_eq!(reset_value("showPet"), Some(json!(true)));
}

#[test]
fn every_key_the_daemon_opens_lands_on_a_page() {
    let all = every(&none);
    assert_eq!(target(&all, "semanticPaused"), Some(Page::Search));
    assert_eq!(target(&all, "searchCategoryOrder"), Some(Page::Search));
    assert_eq!(target(&all, "costPreset"), Some(Page::Costs));
    assert_eq!(target(&all, "clusterFailover"), Some(Page::Permissions));
    assert_eq!(target(&all, "limitSwitchAt"), Some(Page::Limits));
    assert_eq!(target(&all, "delegateAgy"), Some(Page::Delegation));
    assert_eq!(target(&all, "limits"), Some(Page::Limits));
    assert_eq!(target(&all, "chatWindowFrame"), None);
    for (page, keys) in notchling_engine::settings::pages::PAGES {
        assert!(Page::from_id(page).is_some(), "{page}");
        for key in *keys {
            assert!(target(&all, key).is_some(), "{key}");
        }
    }
}

#[test]
fn every_row_sits_on_the_page_the_engine_names_for_its_key() {
    let on = |_: &str| Some(json!("notifyAndSwitch"));
    for (page, section) in every(&on) {
        for row in section.rows.iter().filter(|r| {
            !r.key.is_empty() && !CHECKS_ROWS.contains(&r.key) && !AUTONOMY_ROWS.contains(&r.key)
        }) {
            assert_eq!(
                notchling_engine::settings::page_of(row.key),
                Some(page.id()),
                "{}",
                row.key
            );
        }
    }
}

#[test]
fn the_checks_rows_are_on_checks_and_search_finds_them() {
    let all = every(&none);
    for key in CHECKS_ROWS {
        assert_eq!(target(&all, key), Some(Page::Checks), "{key}");
    }
    let section = checks_section();
    assert_eq!(section.title, t::settings::page_checks());
    let titles: Vec<&str> = section.rows.iter().map(|r| r.title).collect();
    let shown = ["Scorecard", "Check Sets", "Approval", "Last Run", "Lessons"];
    assert_eq!(titles, shown);
    let hits: Vec<&str> = found(all, &|page, section, row| {
        matches(page, section, row, "approved")
    })
    .into_iter()
    .flat_map(|(_, s)| s.rows)
    .map(|r| r.key)
    .collect();
    assert!(hits.contains(&"checksApproval"), "{hits:?}");
    assert_eq!(Page::Checks.title(), "Checks");
    assert_eq!(Page::from_id("checks"), Some(Page::Checks));
}

#[test]
fn the_autonomy_rows_are_on_autonomy_and_search_finds_them() {
    let all = every(&none);
    for key in AUTONOMY_ROWS {
        assert_eq!(target(&all, key), Some(Page::Autonomy), "{key}");
    }
    let section = autonomy_section();
    assert_eq!(section.title, "Autonomy");
    let titles: Vec<&str> = section.rows.iter().map(|r| r.title).collect();
    assert_eq!(
        titles,
        [
            "Ask",
            "Tiered",
            "Full",
            "Always Wait",
            "Open Issues",
            "Comment",
            "Push Branches",
            "Open Pull Requests",
            "Merge",
            "Release"
        ]
    );
    let pushed: Vec<&str> = found(every(&none), &|page, section, row| {
        matches(page, section, row, "branch push")
    })
    .into_iter()
    .flat_map(|(_, s)| s.rows)
    .map(|r| r.key)
    .collect();
    assert!(pushed.contains(&"githubPush"), "{pushed:?}");
    let hits: Vec<&str> = found(all, &|page, section, row| {
        matches(page, section, row, "autonomy")
    })
    .into_iter()
    .flat_map(|(_, s)| s.rows)
    .map(|r| r.key)
    .collect();
    assert!(hits.contains(&"autonomyFull"), "{hits:?}");
    assert_eq!(Page::from_id("autonomy"), Some(Page::Autonomy));
}

#[test]
fn reveal_moves_a_hidden_row_to_the_top_and_leaves_a_shown_one() {
    assert_eq!(
        reveal_offset(0.0, (100.0, 500.0), (150.0, 200.0), 2000.0),
        None
    );
    assert_eq!(
        reveal_offset(0.0, (100.0, 500.0), (900.0, 950.0), 2000.0),
        Some(-788.0)
    );
    assert_eq!(
        reveal_offset(-800.0, (100.0, 500.0), (40.0, 80.0), 2000.0),
        Some(-728.0)
    );
    assert_eq!(
        reveal_offset(0.0, (100.0, 500.0), (900.0, 950.0), 300.0),
        Some(-300.0)
    );
}
