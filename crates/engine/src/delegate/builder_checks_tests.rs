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
            "env PYTHONPATH=tools/guard python3 -m guard lint",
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

fn prefix_of(line: &str) -> Option<String> {
    prefix(&line.split(' ').map(String::from).collect::<Vec<_>>())
}

#[test]
fn a_prefix_keeps_the_script_a_runner_runs() {
    for (line, kept) in [
        ("npm run lint", "npm run lint"),
        ("npm run lint -- --fix", "npm run lint"),
        ("yarn run build --prod", "yarn run build"),
        ("pnpm run test", "pnpm run test"),
        ("bun run check", "bun run check"),
        ("npm exec eslint .", "npm exec eslint"),
        ("npm test", "npm test"),
        ("yarn lint", "yarn lint"),
        ("docker compose build web", "docker compose build"),
    ] {
        assert_eq!(prefix_of(line).as_deref(), Some(kept), "{line}");
    }
}

#[test]
fn a_prefix_without_a_safe_end_keeps_the_whole_command() {
    for line in [
        "pnpm --filter web test",
        "npm --prefix app run lint",
        "npm run --silent lint",
        "yarn workspace web test",
        "docker compose run web pytest",
        "docker compose exec web pytest",
        "docker compose -f ci.yml up",
        "docker run alpine true",
        "python3 -m guard lint",
        "env PYTHONPATH=tools/guard python3 -m guard lint",
        "cargo +nightly test",
    ] {
        assert_eq!(prefix_of(line).as_deref(), Some(line), "{line}");
    }
}

#[test]
fn a_default_list_is_marked_as_from_the_checks_file() {
    let d = from_loaded(&loaded(FIXTURE));
    assert_eq!(d.from, Some(config::CONFIG_PATH));
    let none = from_loaded(&config::load_from(None, &|_| Probe::Missing));
    assert_eq!(none.from, None);
}

#[test]
fn a_folder_outside_git_gets_no_commands_even_with_a_checks_file() {
    let dir = scratch("builder-no-git");
    std::fs::create_dir_all(dir.join(".notchling")).unwrap();
    std::fs::write(dir.join(config::CONFIG_PATH), FIXTURE).unwrap();
    assert_eq!(defaults(&dir), Defaults::default());
    assert!(fast_of(&dir, &words(&["cargo fmt"])).is_empty());
    assert_eq!(source_of(&dir, &words(&["cargo fmt"])), None);
}

#[test]
fn source_of_names_the_checks_file_only_for_the_default_list() {
    let dir = repo_with_checks("builder-source");
    let d = defaults(&dir);
    assert_eq!(source_of(&dir, &d.commands), Some(config::CONFIG_PATH));
    assert_eq!(source_of(&dir, &words(&["cargo test"])), None);
    assert_eq!(source_of(&dir, &[]), None);
    let bare = scratch("builder-source-bare");
    std::fs::create_dir_all(bare.join(".git")).unwrap();
    let only_git = defaults(&bare);
    assert_eq!(only_git.commands, words(&["git status", "git diff"]));
    assert_eq!(source_of(&bare, &only_git.commands), None);
}

fn repo_with_checks(tag: &str) -> std::path::PathBuf {
    let dir = scratch(tag);
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::create_dir_all(dir.join(".notchling")).unwrap();
    std::fs::write(dir.join(config::CONFIG_PATH), FIXTURE).unwrap();
    dir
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
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    assert_eq!(defaults(&dir).commands, words(&["git status", "git diff"]));
    assert!(fast_of(&dir, &words(&["git status"])).is_empty());
}

#[test]
fn fast_of_keeps_only_the_checks_the_list_allows() {
    let dir = repo_with_checks("builder-fast");
    assert_eq!(
        fast_of(&dir, &words(&["cargo fmt", "git diff"])),
        words(&["cargo fmt --all --check"])
    );
    assert!(fast_of(&dir, &[]).is_empty());
}

const WITH_WINDOWS: &str = r#"{
  "version": 1,
  "sets": {
    "fast": { "steps": [ { "id": "fmt", "run": ["cargo", "fmt", "--all", "--check"] } ] },
    "full": {
      "extends": "fast",
      "steps": [
        { "id": "clippy", "run": ["cargo", "clippy", "--workspace", "--", "-D", "warnings"] },
        { "id": "windows", "run": ["tools/check-windows.sh", "--changed"] }
      ]
    }
  },
  "network": false
}"#;

#[test]
fn the_windows_step_of_the_full_set_is_a_default_builder_check() {
    let d = from_loaded(&loaded(WITH_WINDOWS));
    assert!(d
        .commands
        .contains(&"tools/check-windows.sh --changed".to_string()));
    assert_eq!(
        d.fast,
        words(&[
            "cargo fmt --all --check",
            "tools/check-windows.sh --changed"
        ])
    );
    let without = from_loaded(&loaded(FIXTURE));
    assert!(!without.fast.iter().any(|l| l.contains("check-windows")));
}

#[test]
fn a_builder_runs_the_windows_step_in_its_changed_mode_when_the_full_set_runs_it_whole() {
    let text = WITH_WINDOWS.replace(r#", "--changed""#, "");
    let d = from_loaded(&loaded(&text));
    assert_eq!(
        d.fast,
        words(&[
            "cargo fmt --all --check",
            "tools/check-windows.sh --changed"
        ])
    );
}

#[test]
fn the_note_tells_a_builder_the_code_must_build_on_windows_when_it_is_checked() {
    let d = from_loaded(&loaded(WITH_WINDOWS));
    let text = note(&d.fast);
    assert!(text.contains("must build and pass on Windows too"));
    assert!(text.contains("tools/check-windows.sh --changed"));
    assert!(!note(&words(&["cargo fmt --all --check"])).contains("Windows"));
    assert!(!note(&[]).contains("Windows"));
}
