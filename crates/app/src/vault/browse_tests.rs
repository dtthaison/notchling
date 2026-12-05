use notchling_engine::vault::entry::{Kind, VaultEntry};

use super::*;

const TODAY: i64 = 20_765;

fn named(name: &str) -> VaultEntry {
    VaultEntry::new(name, Kind::Token)
}

fn with_url(name: &str, url: &str) -> VaultEntry {
    let mut entry = named(name);
    entry.url = Some(url.into());
    entry
}

fn with_note(name: &str, note: &str) -> VaultEntry {
    let mut entry = named(name);
    entry.note = note.into();
    entry
}

fn names(entries: &[VaultEntry], at: &[usize]) -> Vec<String> {
    at.iter().map(|i| entries[*i].name.clone()).collect()
}

fn sample() -> Vec<VaultEntry> {
    let mut github = with_url("github", "https://api.github.com");
    github.expires = Some("2026-11-12".into());
    github.organization = Some("workflow".into());
    let mut registry = VaultEntry::new("registry", Kind::Login);
    registry.url = Some("https://registry.example.com".into());
    registry.ask = Some(true);
    registry.expires = Some("2026-11-01".into());
    let mut weather = with_note("weather-api", "reads from the git mirror");
    weather.expires = Some("2027-01-01".into());
    weather.organization = Some("personal".into());
    let mut deploy = VaultEntry::new("deploy-key", Kind::Login);
    deploy.ask = Some(true);
    deploy.organization = Some("workflow".into());
    vec![github, registry, weather, deploy]
}

#[test]
fn an_empty_query_keeps_everything_in_order() {
    let entries = sample();
    assert_eq!(visible(&entries, &Filter::All, "", TODAY), vec![0, 1, 2, 3]);
    assert_eq!(
        visible(&entries, &Filter::All, "   ", TODAY),
        vec![0, 1, 2, 3]
    );
}

#[test]
fn a_name_that_starts_with_the_word_comes_before_one_that_contains_it_then_host_then_note() {
    let entries = vec![
        with_note("zeta", "uses the git mirror"),
        with_url("mirror", "https://git.example.com"),
        named("my-git"),
        named("git-hub"),
    ];
    let found = visible(&entries, &Filter::All, "git", TODAY);
    assert_eq!(
        names(&entries, &found),
        vec!["git-hub", "my-git", "mirror", "zeta"]
    );
}

#[test]
fn equal_ranks_keep_their_original_order() {
    let entries = vec![named("git-b"), named("git-a"), named("git-c")];
    let found = visible(&entries, &Filter::All, "git", TODAY);
    assert_eq!(names(&entries, &found), vec!["git-b", "git-a", "git-c"]);
}

#[test]
fn every_word_must_match_and_the_worst_word_sets_the_rank() {
    let entries = vec![
        with_note("alpha", "git mirror"),
        with_url("git-alpha", "https://mirror.example.com"),
        named("git-only"),
    ];
    let found = visible(&entries, &Filter::All, "git mirror", TODAY);
    assert_eq!(names(&entries, &found), vec!["git-alpha", "alpha"]);
}

#[test]
fn the_search_ignores_case() {
    let entries = sample();
    let found = visible(&entries, &Filter::All, "  GitHub ", TODAY);
    assert_eq!(names(&entries, &found), vec!["github"]);
    let host = visible(&entries, &Filter::All, "API.GITHUB", TODAY);
    assert_eq!(names(&entries, &host), vec!["github"]);
}

#[test]
fn a_query_that_matches_nothing_returns_nothing() {
    let entries = sample();
    assert!(visible(&entries, &Filter::All, "zzz", TODAY).is_empty());
    assert!(visible(&[], &Filter::All, "", TODAY).is_empty());
}

#[test]
fn a_note_only_match_is_found() {
    let entries = sample();
    let found = visible(&entries, &Filter::All, "mirror", TODAY);
    assert_eq!(names(&entries, &found), vec!["weather-api"]);
}

#[test]
fn a_host_only_match_is_found() {
    let entries = sample();
    let found = visible(&entries, &Filter::All, "registry.example", TODAY);
    assert_eq!(names(&entries, &found), vec!["registry"]);
}

#[test]
fn the_filter_applies_before_the_search() {
    let entries = sample();
    let found = visible(&entries, &Filter::Logins, "git", TODAY);
    assert!(found.is_empty());
    let found = visible(&entries, &Filter::Tokens, "git", TODAY);
    assert_eq!(names(&entries, &found), vec!["github", "weather-api"]);
}

#[test]
fn each_filter_keeps_what_it_names() {
    let entries = sample();
    let of = |filter: Filter| names(&entries, &visible(&entries, &filter, "", TODAY));
    assert_eq!(of(Filter::All).len(), 4);
    assert_eq!(of(Filter::Logins), vec!["registry", "deploy-key"]);
    assert_eq!(of(Filter::Tokens), vec!["github", "weather-api"]);
    assert_eq!(of(Filter::RenewSoon), vec!["github", "registry"]);
    assert_eq!(of(Filter::AsksEachTime), vec!["registry", "deploy-key"]);
    assert_eq!(
        of(Filter::Organization("workflow".into())),
        vec!["github", "deploy-key"]
    );
    assert!(of(Filter::Organization("nobody".into())).is_empty());
}

#[test]
fn renew_soon_counts_expired_today_and_the_coming_week_only() {
    let mut entry = named("x");
    for (day, soon) in [
        ("2026-11-01", true),
        ("2026-11-08", true),
        ("2026-11-15", true),
        ("2026-11-16", false),
        ("someday", false),
    ] {
        entry.expires = Some(day.into());
        assert_eq!(keeps(&entry, &Filter::RenewSoon, TODAY), soon, "{day}");
    }
    entry.expires = None;
    assert!(!keeps(&entry, &Filter::RenewSoon, TODAY));
}

#[test]
fn counts_say_how_many_each_filter_keeps() {
    let c = counts(&sample(), TODAY);
    assert_eq!(
        (c.all, c.logins, c.tokens, c.renew_soon, c.asks),
        (4, 2, 2, 2, 2)
    );
    assert_eq!(counts(&[], TODAY), Counts::default());
}

#[test]
fn organizations_are_distinct_sorted_and_counted() {
    let entries = sample();
    assert_eq!(
        organizations(&entries),
        vec![("personal".to_owned(), 1), ("workflow".to_owned(), 2)]
    );
    assert!(organizations(&[named("a"), named("b")]).is_empty());
}

#[test]
fn an_organization_is_named_with_a_capital() {
    assert_eq!(organization_label("personal"), "Personal");
    assert_eq!(organization_label("workflow"), "Workflow");
    assert_eq!(organization_label("Acme"), "Acme");
    assert_eq!(organization_label(""), "");
}

#[test]
fn the_subtitle_is_the_host_or_else_the_kind() {
    assert_eq!(
        subtitle(&with_url("a", "https://www.api.github.com/x")),
        "api.github.com"
    );
    assert_eq!(subtitle(&named("b")), "Token");
    assert_eq!(subtitle(&VaultEntry::new("c", Kind::Login)), "Login");
    assert_eq!(subtitle(&with_url("d", "")), "Token");
}

#[test]
fn a_blank_organization_makes_no_sidebar_item() {
    let mut blank = named("a");
    blank.organization = Some("  ".into());
    let mut empty = named("b");
    empty.organization = Some(String::new());
    assert!(organizations(&[blank, empty]).is_empty());
}
