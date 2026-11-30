use super::*;
use crate::bots::{BotStore, ItemEvent, Run, State, WorkItem};
use crate::control::RealLauncher;

struct Fixture {
    root: PathBuf,
    source: PathBuf,
    trees: Worktrees,
    repo: Repo,
}

impl Fixture {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("nl-bot-tree-{}", hex(&random_bytes(10).unwrap())));
        fs::create_dir(&root).unwrap();
        let root = fs::canonicalize(root).unwrap();
        let source = root.join("source");
        fs::create_dir(&source).unwrap();
        let launcher =
            Arc::new(RealLauncher::with_claude(PathBuf::new()).with_temp_dir(root.clone()));
        let mut trees = Worktrees::new(&root.join("data"), launcher);
        trees.fixture = Some(source.clone());
        let fixture = Self {
            root,
            source,
            trees,
            repo: Repo::parse("owner/repo").unwrap(),
        };
        fixture.git(&["init", "--template=", "--initial-branch=main"]);
        fixture
    }

    fn git(&self, args: &[&str]) -> String {
        let git = BotGit {
            home: &self.root,
            launcher: &*self.trees.launcher,
            protocol: "file",
        };
        let mut command = vec![
            "-c",
            "user.name=Test Bot",
            "-c",
            "user.email=bot@example.invalid",
        ];
        command.extend_from_slice(args);
        git.local(&self.source, &command)
            .unwrap_or_else(|| panic!("git {args:?}"))
            .output
            .trim_end_matches(['\r', '\n'])
            .to_string()
    }

    fn commit(&self, text: &str) -> String {
        fs::write(self.source.join("file"), text).unwrap();
        self.git(&["add", "--", "file"]);
        self.git(&["commit", "-m", "fixture"]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn prepare(&self, item: &str, base: Option<&str>) -> Result<Worktree, WorktreeError> {
        self.trees
            .prepare("personal", &self.repo, item, base, |_| true)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn worktrees_fetch_main_and_keep_the_original_base_on_retry() {
    let f = Fixture::new();
    let first = f.commit("one\n");
    let a = f.prepare("w-1", None).unwrap();
    assert_eq!(a.base, first);
    assert_eq!(
        a.clone,
        f.root.join("data/bots/clones/personal/owner-repo.git")
    );
    assert_eq!(a.root, f.root.join("data/bots/worktrees/w-1"));
    assert_eq!(f.trees.tracked(&a), Some(vec!["file".into()]));

    let second = f.commit("two\n");
    assert_eq!(f.prepare("w-2", None).unwrap().base, second);
    assert_eq!(f.prepare("w-1", Some(&first)).unwrap(), a);
    assert_eq!(f.prepare("w-1", None).unwrap(), a);
    assert_eq!(
        f.prepare("w-1", Some(&second)),
        Err(WorktreeError::Checkout)
    );
    let old = f.prepare("w-3", Some(&first)).unwrap();
    assert_eq!(fs::read_to_string(old.root.join("file")).unwrap(), "one\n");
    assert_eq!(fs::read_to_string(f.source.join("file")).unwrap(), "two\n");
}

#[test]
fn worktrees_record_the_base_before_creation_and_can_resume() {
    let f = Fixture::new();
    let first = f.commit("one\n");
    let refused = f.trees.prepare("personal", &f.repo, "w-1", None, |tree| {
        assert_eq!(tree.base, first);
        assert!(!tree.root.exists());
        false
    });
    assert_eq!(refused, Err(WorktreeError::Checkout));
    f.commit("two\n");
    assert_eq!(f.prepare("w-1", Some(&first)).unwrap().base, first);
}

#[test]
fn worktrees_reject_git_options_and_commits_off_main() {
    let f = Fixture::new();
    let first = f.commit("one\n");
    f.git(&["checkout", "-b", "private"]);
    let private = f.commit("private\n");
    f.git(&["checkout", "main"]);
    assert_eq!(f.prepare("w-1", Some("--help")), Err(WorktreeError::Base));
    assert_eq!(f.prepare("../w-1", Some(&first)), Err(WorktreeError::Path));
    assert_eq!(f.prepare("w-1", Some(&private)), Err(WorktreeError::Base));
    assert!(!f.root.join("data/bots/worktrees/w-1").exists());
}

#[test]
fn worktrees_refuse_dirty_and_unmanaged_folders_and_remove_only_the_requested_tree() {
    let f = Fixture::new();
    f.commit("one\n");
    let a = f.prepare("w-1", None).unwrap();
    let b = f.prepare("w-2", None).unwrap();
    fs::write(a.root.join("extra"), "untracked").unwrap();
    assert_eq!(f.prepare("w-1", None), Err(WorktreeError::Checkout));
    assert_eq!(
        f.trees.remove("personal", "w-1", &b.root),
        Err(WorktreeError::Path)
    );
    let unrelated = a.root.with_file_name("w-3");
    fs::create_dir(&unrelated).unwrap();
    fs::copy(a.root.join(".git"), unrelated.join(".git")).unwrap();
    assert_eq!(f.prepare("w-3", None), Err(WorktreeError::Checkout));
    assert_eq!(
        f.trees.remove("personal", "w-3", &unrelated),
        Err(WorktreeError::Checkout)
    );
    assert!(unrelated.exists());
    assert!(b.root.exists());
    f.trees.remove("personal", "w-1", &a.root).unwrap();
    f.trees.remove("personal", "w-1", &a.root).unwrap();
    assert!(!a.root.exists());
    assert!(a.clone.exists());
    assert!(f.source.join("file").exists());
}

#[cfg(unix)]
#[test]
fn worktrees_refuse_links_and_unsafe_clone_configuration() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    f.commit("one\n");
    let a = f.prepare("w-1", None).unwrap();
    let link = a.root.with_file_name("w-2");
    symlink(&f.source, &link).unwrap();
    assert_eq!(f.prepare("w-2", None), Err(WorktreeError::Path));
    assert_eq!(
        f.trees.remove("personal", "w-2", &link),
        Err(WorktreeError::Path)
    );
    let config = a.clone.join("config");
    let contents = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        format!("{contents}\n[include]\npath = /elsewhere\n"),
    )
    .unwrap();
    assert_eq!(f.prepare("w-1", None), Err(WorktreeError::Clone));
}

#[test]
fn worktree_retirement_waits_for_stuck_age_and_open_runs() {
    let store = BotStore::in_memory_for_tests();
    let root = std::env::temp_dir().join("bots/worktrees");
    for id in ["closed", "done", "stuck", "live", "active"] {
        let mut row = WorkItem::new(id, "project", "bug", "title", 1);
        row.state = State::Planning;
        store.insert_item(&row).unwrap();
        let tree = Worktree {
            clone: PathBuf::new(),
            root: root.join(id),
            base: "1".repeat(40),
        };
        assert!(store.record_plan_worktree(id, &tree).unwrap());
    }
    let apply = |id: &str, event: ItemEvent| {
        store.apply(id, event, 10, None).unwrap();
    };
    apply("closed", ItemEvent::Closed);
    apply("live", ItemEvent::Closed);
    apply("stuck", ItemEvent::Stop);
    for event in [
        ItemEvent::PlanReady,
        ItemEvent::PlanApproved,
        ItemEvent::BuildPassed,
        ItemEvent::Merged,
    ] {
        apply("done", event);
    }
    let _ = store
        .start_run(&Run {
            id: "run-live".into(),
            item: Some("live".into()),
            trigger: None,
            machine: "local".into(),
            tool: "claude".into(),
            model: "test".into(),
            idem_key: "run-live".into(),
            started: 1,
            ended: None,
            outcome: None,
        })
        .unwrap();
    let before = store.retired_worktrees(STUCK_KEEP_MS + 9).unwrap();
    assert_eq!(
        before
            .iter()
            .map(|row| row.item.as_str())
            .collect::<Vec<_>>(),
        ["closed", "done"]
    );
    let after = store.retired_worktrees(STUCK_KEEP_MS + 10).unwrap();
    assert_eq!(
        after
            .iter()
            .map(|row| row.item.as_str())
            .collect::<Vec<_>>(),
        ["closed", "done", "stuck"]
    );
    assert!(store
        .worktree_is_retired(&after[0], STUCK_KEEP_MS + 10)
        .unwrap());
    store.clear_worktree(&after[0]).unwrap();
    assert_eq!(
        store.retired_worktrees(STUCK_KEEP_MS + 10).unwrap(),
        after[1..]
    );
    assert_eq!(store.plan_base("closed").unwrap(), Some("1".repeat(40)));
}
