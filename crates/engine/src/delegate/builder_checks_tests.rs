use super::*;
use crate::checks::files::Probe;
use crate::delegate::test_support::scratch;

const FIXTURE: &str = r#"{
  "version": 1,
  "sets": {
    "fast": {
      "steps": [
        { "id": "fmt", "run": ["cargo", "fmt", "--all", "--check"] },
        { "id": "no-comments", "run": ["python3", "tools/strip_comments.py", "--check"] },
        { "id": "guard", "run": ["env", "PYTHONPATH=tools/guard", "python3", "-m", "guard", "lint"] }
      ]
    },
    "full": {
      "extends": "fast",
      "steps": [
        { "id": "clippy", "run": ["cargo", "clippy", "--workspace", "--", "-D", "warnings"] },
        { "id": "tests", "run": ["cargo", "test", "--workspace", "--locked"] },
        { "id": "python", "run": ["tools/test-python.sh"] },
        { "id": "colon", "run": ["make", "a:b"] }
      ]
    }
  },
  "network": false
}"#;

fn loaded(text: &str) -> Loaded {
    config::load_from(Some(text.as_bytes().to_vec()), &|_| Probe::Missing)
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn the_default_list_is_the_fast_and_full_commands_then_git() {
    let d = from_loaded(&loaded(FIXTURE));
    assert_eq!(
        d.commands,
        words(&[
            "cargo fmt",
            "python3 tools/strip_comments.py",
            "env PYTHONPATH=tools/guard python3 -m guard",
            "cargo clippy",
            "cargo test",
            "tools/test-python.sh",
            "git status",
            "git diff",
        ])
    );
}

#[test]
fn the_fast_lines_are_the_fast_steps_it_may_run() {
    let d = from_loaded(&loaded(FIXTURE));
    assert_eq!(
        d.fast,
        words(&[
            "cargo fmt --all --check",
            "python3 tools/strip_comments.py --check",
            "env PYTHONPATH=tools/guard python3 -m guard lint",
        ])
    );
}

#[test]
fn no_checks_file_gives_only_git() {
    let d = from_loaded(&config::load_from(None, &|_| Probe::Missing));
    assert_eq!(d.commands, words(&["git status", "git diff"]));
    assert!(d.fast.is_empty());
    let broken = from_loaded(&loaded("{ not json"));
    assert_eq!(broken.commands, words(&["git status", "git diff"]));
}

#[test]
fn a_prefix_stops_at_the_first_word_that_is_not_a_flag() {
    assert_eq!(
        prefix(&words(&["cargo", "test", "--locked"])).as_deref(),
        Some("cargo test")
    );
    assert_eq!(
        prefix(&words(&["tools/run.sh"])).as_deref(),
        Some("tools/run.sh")
    );
    assert_eq!(prefix(&words(&["bash", "-c", "make"])), None);
    assert_eq!(prefix(&words(&["make", "$HOME"])), None);
    assert_eq!(prefix(&words(&["make", "two words"])), None);
    assert_eq!(prefix(&[]), None);
}

#[test]
fn starts_with_words_matches_whole_words() {
    assert!(starts_with_words("cargo test --locked", "cargo test"));
    assert!(!starts_with_words("cargo testing", "cargo test"));
    assert!(!starts_with_words("cargo", "cargo test"));
}

#[test]
fn the_note_names_the_fast_checks_and_the_rules() {
    let text = note(&words(&["cargo fmt --all --check", "cargo test"]));
    assert!(text.contains("cargo fmt --all --check; cargo test"));
    assert!(text.contains("fast checks"));
    assert!(text.contains("one build or test command at a time"));
    assert!(text.contains("Never git stash, commit or push."));
    let bare = note(&[]);
    assert!(!bare.contains("fast checks"));
    assert!(bare.contains("Never git stash, commit or push."));
}

#[test]
fn defaults_of_a_folder_without_checks_is_git_only() {
    let dir = scratch("builder-none");
    assert_eq!(defaults(&dir).commands, words(&["git status", "git diff"]));
    assert!(fast_of(&dir, &words(&["git status"])).is_empty());
}

#[test]
fn fast_of_keeps_only_the_checks_the_list_allows() {
    let dir = scratch("builder-fast");
    std::fs::create_dir_all(dir.join(".notchling")).unwrap();
    std::fs::write(dir.join(config::CONFIG_PATH), FIXTURE).unwrap();
    assert_eq!(
        fast_of(&dir, &words(&["cargo fmt", "git diff"])),
        words(&["cargo fmt --all --check"])
    );
    assert!(fast_of(&dir, &[]).is_empty());
}
