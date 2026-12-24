use super::model::{FileChange, PullChanges};
use super::source::Source;
use super::tier::{glob_regex, preview, Rules, Tally, Tier, ALWAYS, DEFAULT_T2, FLOOR};
use crate::github::{Error, FakeGitHub, Repo};

fn file(path: &str, lines: u64) -> FileChange {
    FileChange {
        path: path.to_string(),
        previous: None,
        added: false,
        removed: false,
        weakened: false,
        lines,
    }
}

fn added(path: &str, lines: u64) -> FileChange {
    FileChange {
        added: true,
        ..file(path, lines)
    }
}

fn built_in() -> Rules {
    Rules::from_text(None)
}

fn with(json: &str) -> Rules {
    Rules::from_text(Some(json))
}

const OWN: &str = r#"{"version":1,"approvers":["a"],"tiers":{"t0":["notes/**"],"t2":["secret/**"]},"size":{"t0Lines":10,"t1Lines":50,"t1Files":2,"t1Commits":2}}"#;

#[test]
fn docs_alone_are_t0_and_code_is_t1() {
    let rules = built_in();
    assert_eq!(rules.classify(&[file("docs/a.md", 5)], 1), Tier::T0);
    assert_eq!(rules.classify(&[file("crates/x/src/a.rs", 5)], 1), Tier::T1);
    assert_eq!(rules.classify(&[], 1), Tier::T0);
}

#[test]
fn a_floor_path_or_a_default_t2_path_is_t2() {
    let rules = built_in();
    assert_eq!(
        rules.classify(&[file(".github/workflows/a.yml", 1)], 1),
        Tier::T2
    );
    assert_eq!(rules.classify(&[file("Cargo.lock", 1)], 1), Tier::T2);
    assert_eq!(
        rules.classify(&[file("docs/policies/a.md", 1)], 1),
        Tier::T2
    );
    assert_eq!(rules.classify(&[file("GOVERNANCE.MD", 1)], 1), Tier::T2);
}

#[test]
fn a_rename_out_of_a_t2_path_is_t2() {
    let moved = FileChange {
        previous: Some("docs/policies/a.md".into()),
        ..file("docs/a.md", 0)
    };
    assert_eq!(built_in().classify(&[moved], 1), Tier::T2);
}

#[test]
fn new_notes_and_new_tests_are_t0_and_do_not_count_in_size() {
    let rules = built_in();
    assert_eq!(rules.classify(&[added("changes/x.md", 900)], 1), Tier::T0);
    assert_eq!(
        rules.classify(&[added("crates/x/src/a_tests.rs", 900)], 1),
        Tier::T0
    );
    assert_eq!(rules.classify(&[file("changes/x.md", 3)], 1), Tier::T1);
    assert_eq!(
        rules.classify(&[file("crates/x/src/a_tests.rs", 3)], 1),
        Tier::T0
    );
}

#[test]
fn size_pushes_a_change_up_a_tier() {
    let rules = built_in();
    assert_eq!(rules.classify(&[file("docs/a.md", 301)], 1), Tier::T1);
    assert_eq!(rules.classify(&[file("crates/a.rs", 401)], 1), Tier::T2);
    let many: Vec<FileChange> = (0..21)
        .map(|n| file(&format!("crates/{n}.rs"), 1))
        .collect();
    assert_eq!(rules.classify(&many, 1), Tier::T2);
    assert_eq!(rules.classify(&[file("crates/a.rs", 1)], 4), Tier::T2);
    assert_eq!(rules.classify(&[file("crates/a.rs", 1)], 3), Tier::T1);
}

#[test]
fn generated_files_do_not_count_in_size() {
    let rules = built_in();
    let files = [
        file("crates/a.rs", 10),
        file("crates/locale/src/generated/x.rs", 5000),
    ];
    assert_eq!(rules.classify(&files, 1), Tier::T1);
}

#[test]
fn the_files_own_lists_replace_the_built_in_ones_and_t2_adds() {
    let rules = with(OWN);
    assert_eq!(rules.classify(&[file("notes/a.md", 5)], 1), Tier::T0);
    assert_eq!(rules.classify(&[file("docs/a.md", 5)], 1), Tier::T1);
    assert_eq!(rules.classify(&[file("secret/a", 1)], 1), Tier::T2);
    assert_eq!(
        rules.classify(&[file("docs/policies/a.md", 1)], 1),
        Tier::T2
    );
}

#[test]
fn size_caps_in_the_file_can_only_lower_the_built_in_ones() {
    let rules = with(OWN);
    assert_eq!(rules.classify(&[file("notes/a.md", 11)], 1), Tier::T1);
    assert_eq!(rules.classify(&[file("x/a.rs", 51)], 1), Tier::T2);
    assert_eq!(rules.classify(&[file("x/a.rs", 1)], 3), Tier::T2);
    let raised = with(r#"{"version":1,"approvers":["a"],"size":{"t0Lines":9000,"t1Lines":9000}}"#);
    assert_eq!(raised.classify(&[file("docs/a.md", 301)], 1), Tier::T1);
}

#[test]
fn a_broken_file_makes_everything_t2() {
    let rules = with(r#"{"version":1,"nonsense":true"#);
    assert_eq!(rules.classify(&[file("docs/a.md", 1)], 1), Tier::T2);
}

const FILES: &str = r#"[{"filename":"docs/a.md","status":"added","additions":4,"deletions":1},{"filename":"crates/b.rs","status":"renamed","previous_filename":"crates/a.rs","additions":2,"deletions":0}]"#;

fn repo() -> Repo {
    Repo::parse("octo/hello").expect("repo")
}

fn pull(number: u64, merged: &str, base: &str) -> String {
    format!(
        r#"{{"number":{number},"title":"T{number}","body":null,"created_at":"2026-11-01T08:00:00Z","updated_at":"{merged}","merged_at":"{merged}","base":{{"ref":"{base}"}}}}"#
    )
}

#[test]
fn recent_changes_lists_the_newest_merged_pulls_of_the_branch_with_their_files() {
    let gh = FakeGitHub::fake();
    let rows = [
        pull(1, "2026-11-02T08:00:00Z", "main"),
        pull(2, "2026-11-03T08:00:00Z", "main"),
        pull(3, "2026-11-04T08:00:00Z", "other"),
    ];
    gh.transport().ok(
        "repos/octo/hello/pulls",
        &format!("[{}]", rows.join(",")),
        None,
    );
    gh.transport().ok(
        "repos/octo/hello/pulls/2",
        r#"{"title":"Newer","commits":2}"#,
        None,
    );
    gh.transport()
        .ok("repos/octo/hello/pulls/2/files", FILES, None);
    let got = gh.recent_changes(&repo(), "main", 1).expect("changes");
    assert!(got.truncated);
    assert_eq!(got.value.len(), 1);
    let one = &got.value[0];
    assert_eq!(
        (one.number, one.title.as_str(), one.commits),
        (2, "Newer", 2)
    );
    assert_eq!(one.files.len(), 2);
    assert!(one.files[0].added);
    assert_eq!(one.files[0].lines, 5);
    assert_eq!(one.files[1].previous.as_deref(), Some("crates/a.rs"));
}

struct Plain;

impl Source for Plain {
    fn default_branch(&self, _: &Repo) -> Result<String, Error> {
        Ok("main".into())
    }
    fn config_text(&self, _: &Repo, _: &str) -> Result<Option<String>, Error> {
        Ok(None)
    }
    fn merged_pulls(
        &self,
        _: &Repo,
        _: &str,
        _: u64,
    ) -> Result<super::model::Fetched<Vec<super::model::MergedPull>>, Error> {
        Err(Error::NotFound)
    }
    fn runs(
        &self,
        _: &Repo,
        _: u64,
    ) -> Result<super::model::Fetched<Vec<super::model::Run>>, Error> {
        Err(Error::NotFound)
    }
    fn issue_created(&self, _: &Repo, _: u64) -> Result<Option<u64>, Error> {
        Ok(None)
    }
}

#[test]
fn a_source_that_cannot_list_changes_says_so() {
    assert!(Plain.recent_changes(&repo(), "main", 5).is_err());
}

fn pull_of(number: u64, files: Vec<FileChange>) -> PullChanges {
    PullChanges {
        number,
        title: format!("T{number}"),
        commits: 1,
        files,
        files_cut: false,
    }
}

#[test]
fn a_preview_counts_each_tier_before_and_after_and_lists_the_pulls_that_moved() {
    let pulls = [
        pull_of(1, vec![file("docs/a.md", 5)]),
        pull_of(2, vec![file("notes/a.md", 5)]),
        pull_of(3, vec![file("crates/a.rs", 5)]),
    ];
    let got = preview(&built_in(), &with(OWN), &pulls);
    assert_eq!(got.count, 3);
    assert_eq!(
        got.before,
        Tally {
            t0: 1,
            t1: 2,
            t2: 0
        }
    );
    assert_eq!(
        got.after,
        Tally {
            t0: 1,
            t1: 2,
            t2: 0
        }
    );
    assert_eq!(got.moved.len(), 2);
    assert_eq!(
        (got.moved[0].number, got.moved[0].from, got.moved[0].to),
        (1, Tier::T0, Tier::T1)
    );
    assert_eq!(
        (got.moved[1].number, got.moved[1].from, got.moved[1].to),
        (2, Tier::T1, Tier::T0)
    );
    assert_eq!((got.moved[0].lines, got.moved[0].files), (5, 1));
}

#[test]
fn a_preview_of_no_change_moves_nothing() {
    let pulls = [pull_of(1, vec![file("docs/a.md", 5)])];
    let got = preview(&built_in(), &built_in(), &pulls);
    assert!(got.moved.is_empty());
    assert_eq!(got.before, got.after);
}

const OVERRIDE: &str = r#"{"version":1,"approvers":["a"],"tiers":{"t0":["**"],"t1":["**"],"t2":["**"],"tests":["**"],"t0NewOnly":["**"],"generated":["**"]}}"#;

const FLOOR_PATHS: [&str; 28] = [
    "docs/notes/x.md",
    "docs/decisions/0001-a.md",
    "protocol/agentconsole.v1.json",
    "crates/engine/src/app_update/feed.rs",
    "crates/app/src/welcome/updates.rs",
    "crates/app/src/accounts/flows.rs",
    "crates/engine/src/checks/gate.rs",
    "crates/notchlingd/src/delivery_gate.rs",
    "crates/notchlingd/src/delivery/gate.rs",
    "crates/notchlingd-core/src/vault/ops.rs",
    "crates/notchlingd-bots/src/bots/ops_tests.rs",
    "crates/notchlingd/src/daemon/routes_tests.rs",
    "crates/notchlingd/src/daemon/wiring_checks.rs",
    ".github/rulesets/main.json",
    ".github/workflows/ci.yml",
    ".notchling/delivery.json",
    "AGENTS.md",
    "CLAUDE.md",
    ".claude/settings.json",
    "crates/x/src/keychain.rs",
    "crates/x/src/token_store.rs",
    ".notchling/checks.json",
    "tools/guard/zones.json",
    "docs/goals.md",
    "docs/rules.md",
    "tools/flaky-tests.txt",
    "crates/cluster/src/worker_switch.rs",
    "crates/cluster/src/worker_switch_tests.rs",
];

#[test]
fn delivery_json_can_never_move_a_floor_path_out_of_t2() {
    let rules = with(OVERRIDE);
    for path in FLOOR_PATHS {
        assert!(super::tier::hard_t2(path), "{path}");
        assert_eq!(rules.classify(&[file(path, 1)], 1), Tier::T2, "{path}");
        assert_eq!(rules.classify(&[added(path, 1)], 1), Tier::T2, "{path}");
    }
    assert_eq!(
        rules.classify(&[file("crates/engine/src/x.rs", 1)], 1),
        Tier::T0
    );
    assert!(!super::tier::hard_t2("crates/engine/src/x.rs"));
}

#[test]
fn a_catch_all_t2_leaves_only_t0_and_t1_paths_lower() {
    let rules = with(include_str!("../../../../.notchling/delivery.json"));
    for (path, want) in [
        ("docs/a.md", Tier::T0),
        ("locales/en/mac/chat.ftl", Tier::T0),
        ("crates/locale/src/generated/mac_chat.rs", Tier::T0),
        ("crates/engine/src/x_tests.rs", Tier::T0),
        ("apps/flutter/test/a_test.dart", Tier::T0),
        ("tools/guard/tests/test_tier.py", Tier::T2),
        ("crates/app/src/chat/view.rs", Tier::T1),
        ("crates/kit/src/button.rs", Tier::T1),
        ("crates/engine/src/x.rs", Tier::T2),
        ("README.md", Tier::T2),
        ("docs/notes/a.md", Tier::T2),
        ("docs/decisions/0001-a.md", Tier::T2),
        ("crates/app/src/welcome/updates.rs", Tier::T2),
        ("crates/kit/Cargo.toml", Tier::T2),
        ("crates/engine/src/delivery/tier_tests.rs", Tier::T2),
    ] {
        assert_eq!(rules.classify(&[file(path, 1)], 1), want, "{path}");
    }
    let mixed = [
        file("crates/app/src/chat/view.rs", 1),
        file("crates/engine/src/x.rs", 1),
    ];
    assert_eq!(rules.classify(&mixed, 1), Tier::T2);
}

#[test]
fn without_a_catch_all_new_tests_stay_t0() {
    let rules = with(r#"{"version":1,"approvers":["a"],"tiers":{"t1":["crates/app/src/**"]}}"#);
    assert_eq!(
        rules.classify(&[added("crates/x/src/a_tests.rs", 900)], 1),
        Tier::T0
    );
    assert_eq!(
        rules.classify(&[file("crates/engine/src/x.rs", 1)], 1),
        Tier::T1
    );
}

#[test]
fn tier_names_parse() {
    assert_eq!(Tier::parse(" t1 "), Some(Tier::T1));
    assert_eq!(Tier::parse("T0"), Some(Tier::T0));
    assert_eq!(Tier::parse("T2"), Some(Tier::T2));
    assert_eq!(Tier::parse("t3"), None);
}

#[test]
fn rewriting_a_golden_is_t2_and_adding_one_is_not() {
    let rules = with(include_str!("../../../../.notchling/delivery.json"));
    for path in [
        "crates/notchlingd/tests/golden/agent-paths.json",
        "crates/app/tests/goldens/chat.png",
    ] {
        assert!(super::tier::rewrites_golden(path), "{path}");
        assert_eq!(rules.classify(&[file(path, 1)], 1), Tier::T2, "{path}");
        assert_eq!(with(OVERRIDE).classify(&[file(path, 1)], 1), Tier::T2);
        assert_eq!(rules.classify(&[added(path, 1)], 1), Tier::T0, "{path}");
    }
    let renamed = FileChange {
        previous: Some("crates/app/tests/goldens/old.png".to_string()),
        ..file("crates/app/tests/shots/new.png", 1)
    };
    assert_eq!(rules.classify(&[renamed], 1), Tier::T2);
    assert!(!super::tier::rewrites_golden(
        "crates/app/src/golden_ratio.rs"
    ));
}

#[test]
fn deleting_or_weakening_a_test_is_t2_even_when_the_config_lists_tests_t0() {
    let rules = with(include_str!("../../../../.notchling/delivery.json"));
    let path = "crates/transcript/src/search/hybrid_tests.rs";
    let removed = FileChange {
        removed: true,
        ..file(path, 40)
    };
    assert_eq!(rules.classify(&[removed], 1), Tier::T2);
    let ignored = FileChange {
        weakened: true,
        ..file(path, 2)
    };
    assert_eq!(rules.classify(&[ignored], 1), Tier::T2);
    assert_eq!(rules.classify(&[file(path, 2)], 1), Tier::T0);
}

#[test]
fn a_patch_that_ignores_a_test_or_loses_assertions_weakens() {
    use super::tier::weakens;
    assert!(weakens("@@\n+#[ignore]\n #[test]\n"));
    assert!(weakens("@@\n-    assert_eq!(1, 1);\n+    let _ = 1;\n"));
    assert!(weakens("@@\n+  test('a', () {}, skip: true);\n"));
    assert!(!weakens(
        "@@\n-    assert_eq!(1, 1);\n+    assert_eq!(1, 2);\n"
    ));
    assert!(!weakens("@@\n+    assert_eq!(1, 1);\n"));
}

#[test]
fn a_golden_file_outside_a_golden_folder_is_t2_when_rewritten() {
    let rules = with(r#"{"version":1,"approvers":["a"],"tiers":{"t1":["crates/**"]}}"#);
    for path in [
        "crates/transcript/src/search/hybrid_golden.json",
        "crates/transcript/src/search/filter_golden.json",
        "crates/transcript/src/search/parse_facets_golden.json",
    ] {
        assert!(super::tier::rewrites_golden(path), "{path}");
        assert_eq!(rules.classify(&[file(path, 1)], 1), Tier::T2, "{path}");
        assert_eq!(rules.classify(&[added(path, 1)], 1), Tier::T1, "{path}");
    }
}

#[test]
fn a_path_needs_a_person_when_the_floor_or_the_t2_list_names_it() {
    let rules = Rules::from_text(None);
    assert!(rules.needs_person("Cargo.lock"));
    assert!(rules.needs_person("crates/app/Cargo.toml"));
    assert!(rules.needs_person("crates/engine/src/vault/store.rs"));
    assert!(!rules.needs_person("crates/app/src/chat/view.rs"));
    assert!(!rules.needs_person("crates/app/src/chat/view_tests.rs"));
    assert!(Rules::from_text(Some("not json")).needs_person("src/a.rs"));
}

const REPOSITORY_FOLDERS: [&str; 7] = [
    "crates/",
    "tools/",
    "docs/",
    "apps/",
    "protocol/",
    "locales/",
    "vendor/",
];
const UNWALKED: [&str; 6] = [
    "target",
    ".git",
    "build",
    ".dart_tool",
    "node_modules",
    ".claude",
];

fn repository() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn walk(folder: &std::path::Path, prefix: &str, into: &mut Vec<String>) {
    for entry in std::fs::read_dir(folder).expect("a folder of the repository") {
        let entry = entry.expect("an entry");
        let name = entry.file_name().to_string_lossy().into_owned();
        if UNWALKED.contains(&name.as_str()) {
            continue;
        }
        if entry.file_type().expect("its type").is_dir() {
            walk(&entry.path(), &format!("{prefix}{name}/"), into);
        } else {
            into.push(format!("{prefix}{name}"));
        }
    }
}

#[test]
fn every_built_in_glob_of_this_repository_matches_a_file() {
    let mut files = Vec::new();
    walk(&repository(), "", &mut files);
    let mut dead: Vec<&str> = FLOOR
        .split_whitespace()
        .chain(DEFAULT_T2.split_whitespace())
        .filter(|glob| REPOSITORY_FOLDERS.iter().any(|f| glob.starts_with(f)))
        .filter(|glob| {
            let rx = glob_regex(glob).expect("a glob");
            !files.iter().any(|file| rx.is_match(file))
        })
        .collect();
    dead.sort_unstable();
    dead.dedup();
    assert!(dead.is_empty(), "globs that match no file: {dead:?}");
}

#[test]
fn the_code_that_decides_merging_is_t2_under_this_repositorys_own_file() {
    let text = std::fs::read_to_string(repository().join(".notchling").join("delivery.json"))
        .expect("the repository's delivery.json");
    let rules = with(&text);
    for path in [
        "crates/work/src/delivery/tier_tests.rs",
        "crates/work/src/delivery/evidence.rs",
        "crates/work/src/bots/verify.rs",
        "crates/notchlingd-bots/src/delivery/gate.rs",
    ] {
        assert_eq!(rules.classify(&[file(path, 3)], 1), Tier::T2, "{path}");
    }
}

#[test]
fn every_path_that_always_waits_is_on_the_floor() {
    let mut files = Vec::new();
    walk(&repository(), "", &mut files);
    let folded = |glob: &str| glob_regex(&glob.to_lowercase()).expect("a glob");
    let floor: Vec<_> = FLOOR.split_whitespace().map(folded).collect();
    let on_floor = |path: &str| {
        let path = path.to_lowercase();
        floor.iter().any(|rx| rx.is_match(&path))
    };
    for glob in ALWAYS.split_whitespace() {
        let sample = glob
            .replace("**/", "deep/er/")
            .replace("**", "deep/er.rs")
            .replace('*', "x");
        assert!(on_floor(&sample), "{glob}: {sample}");
        let rx = glob_regex(glob).expect("a glob");
        for found in files.iter().filter(|file| rx.is_match(file)) {
            assert!(on_floor(found), "{glob}: {found}");
        }
    }
}

#[test]
fn a_change_always_waits_for_the_paths_and_the_weakened_proof() {
    let rules = built_in();
    for path in [
        "crates/work/src/delivery/gate.rs",
        "crates/work/src/bots/verify.rs",
        "crates/notchlingd-bots/src/bots/review_post.rs",
        "crates/notchlingd-bots/src/autonomy_ops.rs",
        "crates/engine/src/delegate/record.rs",
        "crates/engine/src/delivery/autonomy_level.rs",
        "crates/notchlingd-core/src/switches.rs",
        "crates/app/AGENTS.md",
    ] {
        assert!(rules.always_waits(&[file(path, 1)]), "{path}");
    }
    assert!(!rules.always_waits(&[file("crates/engine/src/vault/a.rs", 1)]));
    assert!(!rules.always_waits(&[added("crates/x/tests/goldens/a.json", 1)]));
    assert!(rules.always_waits(&[file("crates/x/tests/goldens/a.json", 1)]));
    let moved = FileChange {
        previous: Some("docs/policies/a.md".into()),
        ..file("docs/a.md", 0)
    };
    assert!(rules.always_waits(&[moved]));
    for gone in [
        FileChange {
            removed: true,
            ..file("crates/x/src/a_tests.rs", 1)
        },
        FileChange {
            weakened: true,
            ..file("crates/x/src/a_tests.rs", 1)
        },
    ] {
        assert!(rules.always_waits(&[gone]));
    }
    assert!(with("{").always_waits(&[]));
}

const GATE_WIRING: [&str; 22] = [
    "crates/notchlingd/src/daemon/wiring_bots.rs",
    "crates/notchlingd-bots/src/bots/tool_free.rs",
    "crates/notchlingd-bots/src/delivery/facts.rs",
    "crates/notchlingd-bots/src/delivery/shadow_sweep.rs",
    "crates/notchlingd-bots/src/delivery/host.rs",
    "crates/notchlingd-core/src/delegate/claude_seat.rs",
    "crates/engine/src/delegate/target.rs",
    "crates/engine/src/delegate/agent_target.rs",
    "crates/engine/src/delegate/agy_target.rs",
    "crates/engine/src/delegate/build_target.rs",
    "crates/engine/src/delegate/claude_target.rs",
    "crates/engine/src/delegate/codex_target.rs",
    "crates/engine/src/delegate/claude_bare.rs",
    "crates/engine/src/delegate/claude_network.rs",
    "crates/engine/src/delegate/claude_run.rs",
    "crates/engine/src/delegate/agy_run.rs",
    "crates/engine/src/delegate/codex_run.rs",
    "crates/engine/src/delegate/command.rs",
    "crates/engine/src/delegate/command_quota.rs",
    "crates/engine/src/delegate/escalate.rs",
    "crates/engine/src/code_host/mod.rs",
    "crates/engine/src/code_host/url.rs",
];

#[test]
fn the_files_that_wire_the_gate_or_keep_the_bots_tool_less_exist_and_always_wait() {
    let rules = built_in();
    for path in GATE_WIRING {
        assert!(
            repository().join(path).is_file(),
            "{path} is gone: change ALWAYS and FLOOR with it"
        );
        assert!(rules.always_waits(&[file(path, 1)]), "{path}");
        assert_eq!(rules.classify(&[file(path, 1)], 1), Tier::T2, "{path}");
    }
}
