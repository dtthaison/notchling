use super::*;
use crate::whatsnew::builtin;

const SAMPLE: &str = "# Changelog

Notable changes.

## [Unreleased]

- Not out yet.

## [2.4.0] - 2026-12-05

### Added

- First new thing with `code`.
- Second new thing that wraps
  onto a second line
  and a third.

### Changed

- A change.

### Fixed

- A fix.

### Removed

- Something gone.

### Deprecated

- Something old.

### Security

- Something safe.

### Notes

- A custom heading item.

## [2.3.0] - 2026-12-04

### Added

## [2.2.0] - 2026-12-03

### Fixed

- Older fix.
- Another older fix.

[Unreleased]: https://example.com/compare/v2.4.0...HEAD
[2.4.0]: https://example.com/compare/v2.3.0...v2.4.0
";

#[test]
fn parses_every_kind_in_file_order() {
    let releases = parse(SAMPLE);
    let versions: Vec<&str> = releases.iter().map(|r| r.version.as_str()).collect();
    assert_eq!(versions, ["2.4.0", "2.2.0"]);
    let top = &releases[0];
    assert_eq!(top.date, "2026-12-05");
    let kinds: Vec<Kind> = top.groups.iter().map(|g| g.kind.clone()).collect();
    assert_eq!(
        kinds,
        [
            Kind::Added,
            Kind::Changed,
            Kind::Fixed,
            Kind::Removed,
            Kind::Deprecated,
            Kind::Security,
            Kind::Other("Notes".to_string()),
        ]
    );
}

#[test]
fn a_wrapped_bullet_is_joined_with_single_spaces() {
    let releases = parse(SAMPLE);
    let added = &releases[0].groups[0];
    assert_eq!(
        added.items,
        [
            "First new thing with `code`.",
            "Second new thing that wraps onto a second line and a third."
        ]
    );
}

#[test]
fn unreleased_and_empty_releases_are_skipped() {
    let releases = parse(SAMPLE);
    assert!(releases.iter().all(|r| r.version != "Unreleased"));
    assert!(releases.iter().all(|r| r.version != "2.3.0"));
    assert!(releases
        .iter()
        .all(|r| r.groups.iter().all(|g| !g.items.is_empty())));
    assert_eq!(releases[1].groups[0].items.len(), 2);
}

#[test]
fn link_reference_lines_are_not_items() {
    let releases = parse(SAMPLE);
    let last = releases.last().unwrap();
    assert_eq!(last.groups[0].items, ["Older fix.", "Another older fix."]);
}

#[test]
fn odd_input_never_panics() {
    assert!(parse("").is_empty());
    assert!(parse("\n\n   \n").is_empty());
    assert!(parse("## [").is_empty());
    assert!(parse("## []\n### Added\n- x").is_empty());
    assert!(parse("### Added\n- orphan").is_empty());
    assert!(parse("- orphan").is_empty());
    assert!(parse("  continuation with no bullet").is_empty());
}

#[test]
fn a_release_heading_without_a_date_has_an_empty_date() {
    let releases = parse("## [1.0.0]\n### Added\n- x\n");
    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].version, "1.0.0");
    assert_eq!(releases[0].date, "");
    let releases = parse("## [1.0.1\n### Fixed\n- y\n");
    assert_eq!(releases[0].version, "1.0.1");
    assert_eq!(releases[0].date, "");
}

#[test]
fn a_bullet_before_any_heading_goes_to_other() {
    let releases = parse("## [1.0.0] - 2026-01-01\n\n- intro bullet\n\n### Added\n\n- x\n");
    assert_eq!(releases[0].groups.len(), 2);
    assert_eq!(releases[0].groups[0].kind, Kind::Other(String::new()));
    assert_eq!(releases[0].groups[0].items, ["intro bullet"]);
    assert_eq!(releases[0].groups[0].kind.title(), "More");
}

#[test]
fn a_repeated_heading_joins_the_first_group() {
    let releases =
        parse("## [1.0.0] - 2026-01-01\n### Added\n- a\n### Fixed\n- b\n### Added\n- c\n");
    assert_eq!(releases[0].groups.len(), 2);
    assert_eq!(releases[0].groups[0].items, ["a", "c"]);
}

#[test]
fn kind_keys_and_titles() {
    assert_eq!(Kind::Added.key(), "added");
    assert_eq!(Kind::Changed.key(), "changed");
    assert_eq!(Kind::Fixed.key(), "fixed");
    assert_eq!(Kind::Removed.key(), "removed");
    assert_eq!(Kind::Deprecated.key(), "deprecated");
    assert_eq!(Kind::Security.key(), "security");
    assert_eq!(Kind::Other("Notes".into()).key(), "other");
    assert_eq!(Kind::Added.title(), "New");
    assert_eq!(Kind::Changed.title(), "Improved");
    assert_eq!(Kind::Fixed.title(), "Fixed");
    assert_eq!(Kind::Other("Notes".into()).title(), "Notes");
}

#[test]
fn builtin_changelog_is_well_formed() {
    let releases = builtin();
    assert!(!releases.is_empty());
    for release in &releases {
        let numbers: Vec<&str> = release.version.split('.').collect();
        assert_eq!(numbers.len(), 3, "{}", release.version);
        assert!(
            numbers
                .iter()
                .all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())),
            "{}",
            release.version
        );
        let date: Vec<&str> = release.date.split('-').collect();
        assert_eq!(date.len(), 3, "{}", release.date);
        assert_eq!(
            date.iter().map(|d| d.len()).collect::<Vec<_>>(),
            [4, 2, 2],
            "{}",
            release.date
        );
        assert!(
            date.iter().all(|d| d.chars().all(|c| c.is_ascii_digit())),
            "{}",
            release.date
        );
        assert!(
            release.groups.iter().any(|g| !g.items.is_empty()),
            "{} has no items",
            release.version
        );
    }
}

#[test]
fn plain_strips_backticks_bold_and_links() {
    assert_eq!(
        plain("`notchling agent mcp list|add|remove|import` manages the list"),
        "notchling agent mcp list|add|remove|import manages the list"
    );
    assert_eq!(plain("a **bold** word"), "a bold word");
    assert_eq!(
        plain("See [docs/cluster-failover.md](docs/cluster-failover.md) now."),
        "See docs/cluster-failover.md now."
    );
    assert_eq!(plain("[`code` link](https://x.y/z) end"), "code link end");
    assert_eq!(plain("[not a link] and [one](u)"), "[not a link] and one");
    assert_eq!(plain("a [broken](link"), "a [broken](link");
    assert_eq!(plain("no markup"), "no markup");
    assert_eq!(plain(""), "");
}
