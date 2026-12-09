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
        &["work".to_owned()],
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
