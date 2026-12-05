use notchling_engine::whatsnew::{builtin, Group, Kind, Release};
use notchling_locale as t;

use super::whats_new::{heading, sections, Model, Section, CHANGELOG_URL};

fn release(version: &str) -> Release {
    Release {
        version: version.to_owned(),
        date: "2026-12-05".to_owned(),
        groups: vec![Group {
            kind: Kind::Added,
            items: vec![format!("Thing in {version}.")],
        }],
    }
}

fn releases() -> Vec<Release> {
    ["2.4.0", "2.3.0", "2.2.1", "2.0.0"]
        .iter()
        .map(|v| release(v))
        .collect()
}

fn versions(releases: &[Release]) -> Vec<&str> {
    releases.iter().map(|r| r.version.as_str()).collect()
}

#[test]
fn the_top_is_the_current_release_and_the_older_follow_in_file_order() {
    let model = Model::new(releases(), "2.3.0");
    assert_eq!(model.top().map(|r| r.version.as_str()), Some("2.3.0"));
    assert_eq!(versions(model.older()), ["2.2.1", "2.0.0"]);
    assert!(!model.is_empty());
}

#[test]
fn newer_releases_than_current_are_not_shown() {
    let model = Model::new(releases(), "2.2.1");
    assert_eq!(model.top().map(|r| r.version.as_str()), Some("2.2.1"));
    assert_eq!(versions(model.older()), ["2.0.0"]);
}

#[test]
fn the_newest_current_has_every_older_release_below() {
    let model = Model::new(releases(), "2.4.0");
    assert_eq!(model.top().map(|r| r.version.as_str()), Some("2.4.0"));
    assert_eq!(versions(model.older()), ["2.3.0", "2.2.1", "2.0.0"]);
}

#[test]
fn older_releases_start_folded_and_the_top_is_always_open() {
    let model = Model::new(releases(), "2.4.0");
    assert!(model.is_open("2.4.0"));
    for r in model.older() {
        assert!(!model.is_open(&r.version), "{}", r.version);
    }
}

#[test]
fn toggle_opens_and_folds_an_older_release() {
    let mut model = Model::new(releases(), "2.4.0");
    model.toggle("2.3.0");
    assert!(model.is_open("2.3.0"));
    assert!(!model.is_open("2.2.1"));
    model.toggle("2.3.0");
    assert!(!model.is_open("2.3.0"));
}

#[test]
fn the_top_cannot_be_folded_and_an_unknown_version_changes_nothing() {
    let mut model = Model::new(releases(), "2.4.0");
    model.toggle("2.4.0");
    assert!(model.is_open("2.4.0"));
    model.toggle("9.9.9");
    assert!(!model.is_open("9.9.9"));
}

#[test]
fn a_current_version_missing_from_the_changelog_uses_the_newest_before_it() {
    let model = Model::new(releases(), "2.3.5");
    assert_eq!(model.top().map(|r| r.version.as_str()), Some("2.3.0"));
    assert_eq!(versions(model.older()), ["2.2.1", "2.0.0"]);
}

#[test]
fn a_current_version_older_than_the_changelog_falls_back_to_the_first() {
    let model = Model::new(releases(), "1.0.0");
    assert_eq!(model.top().map(|r| r.version.as_str()), Some("2.4.0"));
    assert!(model.older().is_empty());
}

#[test]
fn an_empty_changelog_gives_an_empty_model_with_a_word_to_show() {
    let model = Model::new(Vec::new(), "2.4.0");
    assert!(model.is_empty());
    assert!(model.top().is_none());
    assert!(model.older().is_empty());
    assert!(!model.is_open("2.4.0"));
    assert_eq!(t::chat::whats_new_none(), "No notes yet.");
}

#[test]
fn the_built_in_changelog_makes_a_model_for_this_build() {
    let model = Model::new(builtin(), env!("CARGO_PKG_VERSION"));
    assert!(!model.is_empty());
    assert!(model.top().is_some_and(|r| !sections(r).is_empty()));
}

#[test]
fn headings_show_version_and_date() {
    assert_eq!(heading(&release("2.4.0")), "2.4.0 · 2026-12-05");
    let mut dateless = release("2.4.0");
    dateless.date.clear();
    assert_eq!(heading(&dateless), "2.4.0");
}

#[test]
fn sections_use_the_words_and_plain_items() {
    let r = Release {
        version: "2.4.0".to_owned(),
        date: "2026-12-05".to_owned(),
        groups: vec![
            Group {
                kind: Kind::Added,
                items: vec!["Run `notchling agent mcp list|add` now.".to_owned()],
            },
            Group {
                kind: Kind::Changed,
                items: vec!["A **bold** [link](https://x.y).".to_owned()],
            },
            Group {
                kind: Kind::Fixed,
                items: vec!["A fix.".to_owned()],
            },
            Group {
                kind: Kind::Removed,
                items: vec!["Gone.".to_owned()],
            },
            Group {
                kind: Kind::Deprecated,
                items: vec!["Old.".to_owned()],
            },
            Group {
                kind: Kind::Security,
                items: vec!["Safe.".to_owned()],
            },
            Group {
                kind: Kind::Other(String::new()),
                items: vec!["Loose.".to_owned()],
            },
            Group {
                kind: Kind::Other("Notes".to_owned()),
                items: vec!["Custom.".to_owned()],
            },
        ],
    };
    let shown = sections(&r);
    let titles: Vec<&str> = shown.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "New",
            "Improved",
            "Fixed",
            "Removed",
            "Deprecated",
            "Security",
            "More",
            "Notes"
        ]
    );
    assert_eq!(
        shown[0],
        Section {
            title: "New".to_owned(),
            items: vec!["Run notchling agent mcp list|add now.".to_owned()],
        }
    );
    assert_eq!(shown[1].items, ["A bold link."]);
}

#[test]
fn the_full_changelog_is_on_github() {
    assert!(CHANGELOG_URL.starts_with("https://github.com/"));
    assert!(CHANGELOG_URL.ends_with("/CHANGELOG.md"));
}
