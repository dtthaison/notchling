use super::*;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::organizations::PERSONAL_ID;
use notchling_local_api::{ops, Caller, ClientKind, Tier};
use notchling_work::bots::model::{Follow, Instance, TemplateRef};
use notchling_work::bots::review_state::ProjectRepo;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;

const BOT: &str = crate::bots_review::BOT;
const FOLDER: &str = if cfg!(windows) {
    "C:/work/demo"
} else {
    "/work/demo"
};

fn work(name: &str) -> String {
    let root = if cfg!(windows) { "C:/work" } else { "/work" };
    format!("{root}/{name}")
}

fn instance(bot: &str, project: &str, level: Level) -> Instance {
    Instance {
        bot: bot.to_string(),
        project: project.to_string(),
        organization: PERSONAL_ID.to_string(),
        level,
        follow: Follow::Pin,
        template: TemplateRef {
            id: "review".to_string(),
            version: 1,
            hash: "h".to_string(),
        },
    }
}

fn store_with(rows: &[Instance]) -> BotStore {
    let store = BotStore::in_memory_for_tests();
    for row in rows {
        store
            .upsert_instance(row)
            .unwrap_or_else(|e| panic!("{e:?}"));
    }
    store
}

fn known(store: &BotStore, project: &str, repo: &str, root: &str) {
    store
        .set_project_repo(&ProjectRepo {
            project: project.to_string(),
            repo: repo.to_string(),
            root: root.to_string(),
            trusted: Vec::new(),
        })
        .unwrap_or_else(|e| panic!("{e:?}"));
}

fn on(store: &BotStore, folder: &Path) -> Reviewer {
    reviewer_for(store, folder, true)
}

struct Repos {
    _tmp: TempDir,
    main: PathBuf,
    tree: PathBuf,
    clone: PathBuf,
    other: PathBuf,
}

fn repo_at(dir: &Path, origin: &str) {
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::write(
        dir.join(".git/config"),
        format!("[core]\n\tbare = false\n[remote \"origin\"]\n\turl = {origin}\n"),
    )
    .unwrap();
}

fn repos(tag: &str) -> Repos {
    let tmp = TempDir::new(tag);
    let main = tmp.path("main");
    repo_at(&main, "git@github.com:owner/demo.git");
    let gitdir = main.join(".git/worktrees/w1");
    std::fs::create_dir_all(&gitdir).unwrap();
    std::fs::write(gitdir.join("commondir"), "../..\n").unwrap();
    let tree = tmp.path("trees/w1");
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::write(tree.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
    let clone = tmp.path("clone");
    repo_at(&clone, "https://github.com/Owner/Demo");
    let other = tmp.path("other");
    repo_at(&other, "https://github.com/owner/else.git");
    Repos {
        main: main.canonicalize().unwrap(),
        tree: tree.canonicalize().unwrap(),
        clone: clone.canonicalize().unwrap(),
        other: other.canonicalize().unwrap(),
        _tmp: tmp,
    }
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

#[test]
fn a_reviewer_on_at_any_level_above_off_is_found_for_its_folder() {
    for level in [Level::Active, Level::ReviewOnly, Level::Watch] {
        let store = store_with(&[instance(BOT, FOLDER, level)]);
        assert_eq!(on(&store, Path::new(FOLDER)), Reviewer::On(level));
    }
}

#[test]
fn a_reviewer_that_is_off_another_bot_or_another_folder_is_not_found() {
    let store = store_with(&[
        instance(BOT, FOLDER, Level::Off),
        instance("builder", FOLDER, Level::Active),
        instance(BOT, &work("other"), Level::Active),
    ]);
    assert_eq!(on(&store, Path::new(FOLDER)), Reviewer::None);
}

#[test]
fn a_named_project_is_found_through_its_repository_root() {
    let store = store_with(&[instance(BOT, "demo", Level::ReviewOnly)]);
    known(&store, "demo", "", &format!("{FOLDER}/"));
    assert_eq!(
        on(&store, Path::new(FOLDER)),
        Reviewer::On(Level::ReviewOnly)
    );
    assert_eq!(on(&store, Path::new(&work("else"))), Reviewer::None);
}

#[test]
fn with_the_bots_switch_off_the_reviewer_does_not_run() {
    let store = store_with(&[instance(BOT, FOLDER, Level::Active)]);
    assert_eq!(
        reviewer_for(&store, Path::new(FOLDER), false),
        Reviewer::BotsOff(Level::Active)
    );
    let lookup = from_store(Arc::new(store), Arc::new(|| false));
    assert_eq!(lookup(Path::new(FOLDER)), Reviewer::BotsOff(Level::Active));
}

#[test]
fn the_most_active_matching_reviewer_wins() {
    let store = store_with(&[
        instance(BOT, FOLDER, Level::Watch),
        instance(BOT, "demo", Level::Active),
    ]);
    known(&store, "demo", "", FOLDER);
    assert_eq!(on(&store, Path::new(FOLDER)), Reviewer::On(Level::Active));
}

#[test]
fn a_worktree_and_its_main_checkout_share_the_reviewer() {
    let r = repos("reviewer-worktree");
    let store = store_with(&[instance(BOT, &text(&r.main), Level::ReviewOnly)]);
    assert_eq!(on(&store, &r.tree), Reviewer::On(Level::ReviewOnly));
    assert_eq!(on(&store, &r.main), Reviewer::On(Level::ReviewOnly));
    let store = store_with(&[instance(BOT, &text(&r.tree), Level::Watch)]);
    assert_eq!(on(&store, &r.main), Reviewer::On(Level::Watch));
    assert_eq!(on(&store, &r.other), Reviewer::None);
}

#[test]
fn a_project_known_by_its_repository_matches_any_checkout_with_that_origin() {
    let r = repos("reviewer-slug");
    let store = store_with(&[instance(BOT, "OWNER/demo", Level::Active)]);
    for folder in [&r.main, &r.tree, &r.clone] {
        assert_eq!(
            on(&store, folder),
            Reviewer::On(Level::Active),
            "{folder:?}"
        );
    }
    assert_eq!(on(&store, &r.other), Reviewer::None);
    let store = store_with(&[instance(BOT, "demo", Level::ReviewOnly)]);
    known(&store, "demo", "owner/DEMO", "");
    assert_eq!(on(&store, &r.clone), Reviewer::On(Level::ReviewOnly));
    assert_eq!(on(&store, &r.other), Reviewer::None);
}

fn agent() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: None,
    }
}

fn rust_fixture() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../work/tests/fixtures/checks/rust/repo")
        .canonicalize()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

fn review_in(card: &Value) -> Value {
    card["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|l| l["items"].as_array().cloned().unwrap_or_default())
        .find(|i| i["item"] == json!("review"))
        .unwrap_or_default()
}

fn scan_review(checks: &ChecksOps) -> Value {
    let reply = checks
        .call(&agent(), ops::CHECKS_SCAN, &json!({"path": rust_fixture()}))
        .unwrap_or_default();
    review_in(&reply["scorecard"])
}

fn read_review(checks: &ChecksOps, args: Value) -> Value {
    let reply = checks
        .call(&agent(), ops::CHECKS_SCORECARD, &args)
        .unwrap_or_default();
    review_in(&reply["scorecards"][0])
}

fn switchable(checks: &ChecksOps) -> Arc<Mutex<Reviewer>> {
    let now = Arc::new(Mutex::new(Reviewer::None));
    let read = now.clone();
    checks.link_reviewer(Arc::new(move |_: &Path| {
        *read.lock().unwrap_or_else(|e| e.into_inner())
    }));
    now
}

fn set(now: &Mutex<Reviewer>, reviewer: Reviewer) {
    *now.lock().unwrap_or_else(|e| e.into_inner()) = reviewer;
}

#[test]
fn checks_scan_counts_the_linked_reviewer_bot() {
    let linked = ChecksOps::new(Arc::new(|| 0));
    let asked = rust_fixture();
    linked.link_reviewer(Arc::new(move |folder: &Path| {
        if text(folder) == asked {
            Reviewer::On(Level::ReviewOnly)
        } else {
            Reviewer::None
        }
    }));
    let with = scan_review(&linked);
    assert_eq!(with["state"], json!("present"));
    assert_eq!(with["evidence"][0]["file"], json!("Notchling Reviewer"));
    assert_eq!(with["evidence"][0]["text"], json!("Review only"));
    let off = ChecksOps::new(Arc::new(|| 0));
    off.link_reviewer(Arc::new(|_: &Path| Reviewer::None));
    let none = scan_review(&off);
    assert_eq!(none["state"], json!("missing"));
    assert_eq!(none["evidence"], json!([]));
}

#[test]
fn before_the_bots_are_linked_the_review_item_says_it_is_not_known() {
    let plain = ChecksOps::new(Arc::new(|| 0));
    let review = scan_review(&plain);
    assert_eq!(review["state"], json!("missing"));
    assert_eq!(review["evidence"][0]["file"], json!("Notchling Reviewer"));
    assert_eq!(review["evidence"][0]["text"], json!("Not known yet"));
    plain.link_reviewer(Arc::new(|_: &Path| Reviewer::On(Level::Active)));
    let path = json!({"path": rust_fixture()});
    assert_eq!(read_review(&plain, path)["state"], json!("present"));
}

#[test]
fn a_kept_scorecard_follows_the_reviewer_without_a_rescan() {
    let tmp = TempDir::new("checks-reviewer-kept");
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).unwrap();
    let checks = ChecksOps::with_data(Arc::new(|| 0), Some(&data), None);
    let now = switchable(&checks);
    assert_eq!(scan_review(&checks)["state"], json!("missing"));
    set(&now, Reviewer::On(Level::ReviewOnly));
    let path = json!({"path": rust_fixture()});
    let one = read_review(&checks, path.clone());
    assert_eq!(one["state"], json!("present"));
    assert_eq!(one["evidence"][0]["text"], json!("Review only"));
    assert_eq!(read_review(&checks, json!({}))["state"], json!("present"));
    set(&now, Reviewer::On(Level::Watch));
    let watching = read_review(&checks, path.clone());
    assert_eq!(watching["state"], json!("missing"));
    assert_eq!(
        watching["evidence"][0]["text"],
        json!("Watch, doesn't review pull requests")
    );
    set(&now, Reviewer::BotsOff(Level::ReviewOnly));
    let paused = read_review(&checks, path.clone());
    assert_eq!(paused["state"], json!("missing"));
    assert_eq!(
        paused["evidence"][0]["text"],
        json!("Review only, but bots are off")
    );
    set(&now, Reviewer::None);
    let gone = read_review(&checks, path);
    assert_eq!(gone["state"], json!("missing"));
    assert_eq!(gone["evidence"], json!([]));
    let saved: Value = serde_json::from_slice(
        &std::fs::read(data.join(crate::checks_ops::SCORECARDS_FILE)).unwrap(),
    )
    .unwrap();
    assert_eq!(review_in(&saved[rust_fixture()])["evidence"], json!([]));
}

fn base_review(checks: &ChecksOps, root: &Path) -> Value {
    let card = serde_json::to_value(checks.base_card(root).expect("a card")).unwrap_or_default();
    review_in(&card)["state"].clone()
}

#[test]
fn the_upgrade_base_card_counts_the_reviewer() {
    let checks = ChecksOps::new(Arc::new(|| 0));
    let now = switchable(&checks);
    let root = PathBuf::from(rust_fixture());
    assert_eq!(base_review(&checks, &root), json!("missing"));
    set(&now, Reviewer::On(Level::ReviewOnly));
    assert_eq!(base_review(&checks, &root), json!("present"));
}

#[test]
fn a_card_saved_by_the_earlier_code_with_the_reviewer_in_it_reads_missing_once_it_is_off() {
    use notchling_work::checks::files::DiskFiles;
    use notchling_work::checks::{scan_with, NoSpawn};
    let tmp = TempDir::new("checks-reviewer-baked");
    let data = tmp.path("data");
    let label = rust_fixture();
    let baked = scan_with(
        &label,
        &DiskFiles::new(Path::new(&label)),
        &NoSpawn,
        &Inputs::with(Reviewer::On(Level::Active)),
    );
    assert_eq!(
        review_in(&serde_json::to_value(&baked).unwrap())["state"],
        json!("present")
    );
    let file = data.join(crate::checks_ops::SCORECARDS_FILE);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let saved: std::collections::BTreeMap<String, Scorecard> =
        [(label.clone(), baked)].into_iter().collect();
    std::fs::write(&file, serde_json::to_vec(&saved).unwrap()).unwrap();
    let checks = ChecksOps::with_data(Arc::new(|| 0), Some(&data), None);
    let now = switchable(&checks);
    let path = json!({"path": label});
    let off = read_review(&checks, path.clone());
    assert_eq!(off["state"], json!("missing"));
    assert_eq!(off["evidence"], json!([]));
    set(&now, Reviewer::BotsOff(Level::Active));
    let paused = read_review(&checks, path);
    assert_eq!(paused["state"], json!("missing"));
    assert_eq!(
        paused["evidence"][0]["text"],
        json!("Active, but bots are off")
    );
}

#[cfg(unix)]
#[test]
fn a_folder_reached_through_a_link_is_resolved_before_its_repository_is_found() {
    let tmp = TempDir::new("reviewer-link");
    let main = tmp.path("main");
    repo_at(&main, "git@github.com:owner/demo.git");
    std::fs::create_dir_all(main.join("pkg")).unwrap();
    let alias = tmp.path("alias");
    std::os::unix::fs::symlink(main.join("pkg"), &alias).unwrap();
    let store = store_with(&[instance(
        BOT,
        &text(&main.canonicalize().unwrap()),
        Level::Active,
    )]);
    assert_eq!(on(&store, &alias), Reviewer::On(Level::Active));
    let slug_only = store_with(&[instance(BOT, "owner/demo", Level::ReviewOnly)]);
    assert_eq!(on(&slug_only, &alias), Reviewer::On(Level::ReviewOnly));
}

#[test]
fn folders_that_only_share_an_ancestor_repository_do_not_share_a_reviewer() {
    let tmp = TempDir::new("reviewer-home");
    let home = tmp.path("home");
    repo_at(&home, "https://github.com/me/dotfiles.git");
    for dir in ["a/src", "b"] {
        std::fs::create_dir_all(home.join(dir)).unwrap();
    }
    let home = home.canonicalize().unwrap();
    let a = home.join("a");
    let b = home.join("b");
    let store = store_with(&[instance(BOT, &text(&a), Level::Active)]);
    assert_eq!(on(&store, &b), Reviewer::None);
    assert_eq!(on(&store, &home), Reviewer::None);
    assert_eq!(on(&store, &a), Reviewer::On(Level::Active));
    assert_eq!(on(&store, &a.join("src")), Reviewer::On(Level::Active));
    let named = store_with(&[instance(BOT, "a", Level::ReviewOnly)]);
    known(&named, "a", "", &text(&a));
    assert_eq!(on(&named, &b), Reviewer::None);
    let top = store_with(&[instance(BOT, &text(&home), Level::Active)]);
    assert_eq!(on(&top, &b), Reviewer::On(Level::Active));
}
