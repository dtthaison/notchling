use super::zone::{glob_pattern, protected, ZoneSet};
use regex::Regex;

const ZONES: &str = include_str!("../../tests/fixtures/bots/zones.json");

fn zones() -> ZoneSet {
    ZoneSet::parse(ZONES).unwrap()
}

fn rx(glob: &str) -> Regex {
    Regex::new(&glob_pattern(glob)).unwrap()
}

fn prot(existing: &[&str], adds: &[&str]) -> Vec<String> {
    protected(Some(&zones()), existing, adds)
}

#[test]
fn view_in_zone_and_model_protected() {
    let z = zones();
    assert!(z.in_zone("crates/app/src/chat/view/row.rs"));
    assert!(!z.in_zone("crates/transcript/src/reply/plan.rs"));
    assert!(!z.in_zone("crates/notchlingd/src/main.rs"));
}

#[test]
fn notch_views_and_transcript_readers_are_in_zone() {
    let z = zones();
    for name in ["view", "pet", "perch"] {
        assert!(
            z.in_zone(&format!("crates/app/src/notch/{name}.rs")),
            "{name}"
        );
    }
    assert!(z.in_zone("crates/kit/src/button.rs"));
    assert!(z.in_zone("crates/transcript/src/transcript/reader.rs"));
    assert!(z.in_zone("crates/transcript/src/search/rank.rs"));
}

#[test]
fn docs_in_zone_but_manual_protected() {
    let z = zones();
    assert!(z.in_zone("docs/chat-design.md"));
    for p in [
        "docs/rules.md",
        "docs/goals.md",
        "docs/decisions/0001-gpui-spike.md",
    ] {
        assert!(!z.in_zone(p), "{p}");
    }
}

#[test]
fn phone_features_in_zone_pairing_not() {
    let z = zones();
    assert!(z.in_zone("apps/flutter/lib/features/chat/chat_page.dart"));
    assert!(!z.in_zone("apps/flutter/lib/features/pairing/pair.dart"));
    assert!(!z.in_zone("apps/flutter/lib/core/pairing/keys.dart"));
}

#[test]
fn manifests_and_build_scripts_are_not_in_zone() {
    let z = zones();
    for p in [
        "crates/app/Cargo.toml",
        "crates/kit/build.rs",
        "crates/app/src/build.rs",
        "crates/kit/src/nested/Cargo.toml",
        "crates/engine/Cargo.toml",
    ] {
        assert!(!z.in_zone(p), "{p}");
    }
    assert_eq!(
        prot(&["crates/app/Cargo.toml"], &[]),
        vec!["crates/app/Cargo.toml"]
    );
    assert_eq!(
        prot(&[], &["crates/kit/build.rs"]),
        vec!["crates/kit/build.rs"]
    );
    assert!(prot(&["crates/app/src/view.rs"], &[]).is_empty());
}

#[test]
fn guard_and_github_are_protected() {
    let z = zones();
    for p in [
        "tools/guard/zones.json",
        ".github/workflows/guard.yml",
        ".github/CODEOWNERS",
        "CLAUDE.md",
        "AGENTS.md",
        "crates/app/AGENTS.md",
        ".claude/settings.json",
    ] {
        assert!(!z.in_zone(p), "{p}");
    }
}

#[test]
fn star_does_not_cross_folders() {
    let z = zones();
    assert!(!z.in_zone("locales/en/consent.ftl"));
    assert!(z.in_zone("locales/en/mac/consent.ftl"));
}

#[test]
fn a_new_test_is_fine_and_an_edit_is_not() {
    assert!(prot(&[], &["apps/flutter/test/chat/new_test.dart"]).is_empty());
    assert_eq!(
        prot(&["apps/flutter/test/chat/chat_test.dart"], &[]),
        vec!["apps/flutter/test/chat/chat_test.dart"]
    );
}

#[test]
fn spec_protected_files_in_zone_folders_are_protected() {
    let z = zones();
    for p in [
        "docs/AGENTS.md",
        "docs/CLAUDE.md",
        "crates/app/src/CLAUDE.md",
        "crates/app/src/AGENTS.md",
        "crates/app/src/.claude/skills/x/SKILL.md",
        "docs/.claude/settings.json",
        "crates/app/src/.gitattributes",
        "apps/flutter/lib/features/chat/.gitattributes",
        "docs/.gitattributes",
        "docs/CODEOWNERS",
        "crates/app/src/notch/CODEOWNERS",
    ] {
        assert!(!z.in_zone(p), "{p}");
    }
}

#[test]
fn lookalike_names_stay_in_zone() {
    let z = zones();
    for p in [
        "docs/NOTAGENTS.md",
        "docs/agents-notes.md",
        "docs/claude/x.md",
        "docs/gitattributes.md",
    ] {
        assert!(z.in_zone(p), "{p}");
    }
}

#[test]
fn leading_double_star_matches_at_the_root_too() {
    let r = rx("**/AGENTS.md");
    assert!(r.is_match("AGENTS.md"));
    assert!(r.is_match("crates/x/AGENTS.md"));
    assert!(!r.is_match("XAGENTS.md"));
    assert!(!r.is_match("docs/NOTAGENTS.md"));
    let r = rx("**/.claude/**");
    assert!(r.is_match(".claude/settings.json"));
    assert!(r.is_match("a/b/.claude/skills/x"));
    assert!(!r.is_match("a/claude/x"));
}

#[test]
fn middle_double_star_matches_zero_or_more_folders() {
    let r = rx("apps/flutter/**/dart_test.yaml");
    assert!(r.is_match("apps/flutter/dart_test.yaml"));
    assert!(r.is_match("apps/flutter/test/a/dart_test.yaml"));
}

#[test]
fn a_root_exclusion_applies() {
    let z = ZoneSet::parse(r#"{"auto": ["**", "!**/AGENTS.md"]}"#).unwrap();
    assert!(!z.in_zone("AGENTS.md"));
    assert!(!z.in_zone("a/b/AGENTS.md"));
    assert!(z.in_zone("a/b.md"));
}

#[test]
fn a_new_file_cannot_be_a_spec_protected_file() {
    for p in [
        "apps/flutter/test/AGENTS.md",
        "apps/flutter/test/CLAUDE.md",
        "apps/flutter/test/.claude/x.md",
        "apps/flutter/test/chat/.gitattributes",
        "apps/flutter/test/.gitattributes",
        "apps/flutter/test/CODEOWNERS",
        "apps/flutter/test/flutter_test_config.dart",
        "apps/flutter/test/chat/flutter_test_config.dart",
        "apps/flutter/test/dart_test.yaml",
        "apps/flutter/test/goldens/dart_test.yaml",
    ] {
        assert_eq!(prot(&[], &[p]), vec![p.to_string()], "{p}");
    }
    assert!(prot(&[], &["apps/flutter/test/goldens/new.png"]).is_empty());
}

#[test]
fn a_new_file_in_a_normal_zone_folder_is_fine() {
    assert!(prot(&[], &["crates/app/src/inbox/new.rs"]).is_empty());
}

#[test]
fn case_shadowed_zone_folders_are_protected() {
    for p in [
        "docs/Decisions/x.md",
        "docs/DECISIONS/x.md",
        "apps/flutter/lib/features/Pairing/pair.dart",
        "docs/Rules.md",
        "docs/Goals.md",
        "docs/Agents.md",
        "docs/claude.md",
        "crates/app/src/.GitAttributes",
        "docs/.CLAUDE/x",
    ] {
        assert_eq!(prot(&[], &[p]), vec![p.to_string()], "{p}");
    }
}

#[test]
fn case_shadowing_leaves_ordinary_paths_alone() {
    for p in [
        "docs/chat-design.md",
        "crates/app/src/chat/view/row.rs",
        "apps/flutter/lib/features/chat/a.dart",
        "docs/Chat-Design.md",
    ] {
        assert!(prot(&[p], &[]).is_empty(), "{p}");
    }
}

#[test]
fn a_missing_or_unreadable_zone_file_means_everything_is_protected() {
    let got = protected(None, &["docs/a.md"], &["docs/b.md"]);
    assert_eq!(got, vec!["docs/a.md", "docs/b.md"]);
    let dir = std::env::temp_dir().join(format!("nl-zone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ZoneSet::load(&dir).is_none());
    std::fs::create_dir_all(dir.join("tools/guard")).unwrap();
    std::fs::write(dir.join("tools/guard/zones.json"), "not json").unwrap();
    assert!(ZoneSet::load(&dir).is_none());
    std::fs::write(dir.join("tools/guard/zones.json"), ZONES).unwrap();
    assert!(ZoneSet::load(&dir).unwrap().in_zone("docs/a.md"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_zone_file_with_a_bad_shape_or_too_many_globs_is_unreadable() {
    assert!(ZoneSet::parse("{}").is_none());
    assert!(ZoneSet::parse(r#"{"auto": "docs/**"}"#).is_none());
    let many: Vec<String> = (0..501).map(|i| format!("\"d{i}/**\"")).collect();
    assert!(ZoneSet::parse(&format!("{{\"auto\": [{}]}}", many.join(","))).is_none());
}

#[test]
fn non_ascii_paths_are_protected() {
    assert_eq!(prot(&["docs/caf\u{e9}.md"], &[]), vec!["docs/caf\u{e9}.md"]);
}

#[test]
fn a_path_listed_twice_shows_once() {
    let got = prot(&["docs/rules.md", "docs/rules.md"], &["docs/rules.md"]);
    assert_eq!(got, vec!["docs/rules.md"]);
}

#[test]
fn the_repository_zone_file_still_parses() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let z = ZoneSet::load(&root).unwrap();
    assert!(z.in_zone("crates/app/src/view.rs"));
    assert!(!z.in_zone("AGENTS.md"));
}
