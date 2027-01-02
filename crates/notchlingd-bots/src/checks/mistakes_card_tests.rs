use super::*;
use notchling_locale as t;
use notchling_work::checks::ledger::{BuildState, Builder, Ledger};
use std::path::Path;

#[path = "mistakes_place_tests.rs"]
mod places;

const PRINT: &str = "clippy:needless_borrow";

fn hits(r: &Rig, project: &Path) -> Vec<Value> {
    ["a", "b", "a"]
        .iter()
        .map(|session| {
            r.now.fetch_add(1, Ordering::SeqCst);
            r.call(
                ops::CHECKS_MISTAKES_RECORD,
                json!({"path": project.display().to_string(), "source": "ci", "tool": "clippy", "code": "needless_borrow", "session": session}),
            )
        })
        .collect()
}

fn repo(at: &Path) -> PathBuf {
    std::fs::create_dir_all(at.join(".git")).unwrap();
    at.to_path_buf()
}

fn worktree(main: &Path, tree: &Path) -> PathBuf {
    let gitdir = main.join(".git").join("worktrees").join("w1");
    std::fs::create_dir_all(&gitdir).unwrap();
    std::fs::write(gitdir.join("commondir"), "../..\n").unwrap();
    std::fs::create_dir_all(tree).unwrap();
    std::fs::write(tree.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
    let back = tree.join(".git").display().to_string();
    std::fs::write(gitdir.join("gitdir"), back).unwrap();
    tree.to_path_buf()
}

fn rows(r: &Rig) -> Vec<Value> {
    r.call(ops::CHECKS_MISTAKES_LIST, json!({}))["mistakes"]
        .as_array()
        .unwrap()
        .clone()
}

fn assert_not_offered(r: &Rig, replies: &[Value]) {
    assert!(replies.iter().all(|reply| reply["card"] == Value::Null));
    assert!(r.inbox.items().is_empty(), "{:?}", r.inbox.items());
    let listed = rows(r);
    assert_eq!(listed[0]["state"], "seen", "{listed:?}");
    assert_eq!(listed[0]["total"], 3);
}

fn raised(r: &Rig) -> String {
    hits(r, Path::new(&r.project()));
    let id = card_id(&r.project(), PRINT);
    assert!(open_card(r, &id));
    id
}

fn note_of(r: &Rig, id: &str) -> Option<String> {
    r.inbox.own_item(id).unwrap().note
}

fn lose_the_clone(r: &Rig) {
    std::fs::remove_dir_all(r.dir.join("project").join(".git")).unwrap();
}

#[test]
fn an_offered_card_says_which_clone_it_is_about() {
    let r = rig("card-folder");
    let id = raised(&r);
    let open = r.inbox.own_item(&id).unwrap().open.unwrap();
    assert!(open["folder"]
        .as_str()
        .is_some_and(|folder| folder.ends_with("project")));
}

#[test]
fn a_folder_without_a_git_repository_is_never_offered() {
    let r = rig("card-no-git");
    lose_the_clone(&r);
    let replies = hits(&r, Path::new(&r.project()));
    assert_not_offered(&r, &replies);
}

#[test]
fn a_temporary_folder_is_never_offered() {
    let r = rig("card-temporary");
    r.checks.offers.set_temp_roots(vec![r.dir.join("scratch")]);
    let project = repo(&r.dir.join("scratch").join("repo"));
    let replies = hits(&r, &project);
    assert_not_offered(&r, &replies);
}

#[test]
fn a_job_folder_is_never_offered() {
    let r = rig("card-job");
    let project = repo(&r.dir.join(".claude").join("jobs").join("1a2b").join("repo"));
    let replies = hits(&r, &project);
    assert_not_offered(&r, &replies);
}

#[test]
fn a_job_folder_of_a_lane_is_never_offered() {
    let r = rig("card-lane-job");
    let lane = r.dir.join(".claude-lanes").join("second");
    let project = repo(&lane.join("jobs").join("1a2b").join("tmp").join("repo"));
    let replies = hits(&r, &project);
    assert_not_offered(&r, &replies);
}

#[test]
fn a_folder_of_notchlings_own_data_is_never_offered() {
    let r = rig("card-own-data");
    let project = repo(&r.dir.join("data").join("replays").join("repo"));
    let replies = hits(&r, &project);
    assert_not_offered(&r, &replies);
}

#[test]
fn a_mistake_in_a_worktree_counts_for_its_main_repository() {
    let r = rig("card-tree");
    let main = PathBuf::from(r.project());
    let tree = worktree(&main, &r.dir.join("scratch").join("w1"));
    r.checks.offers.set_temp_roots(vec![r.dir.join("scratch")]);
    hits(&r, &tree);
    let id = card_id(&r.project(), PRINT);
    assert!(open_card(&r, &id), "{:?}", r.inbox.items());
    let listed = r.call(
        ops::CHECKS_MISTAKES_LIST,
        json!({"path": tree.display().to_string()}),
    );
    assert_eq!(listed["mistakes"][0]["project"], json!(r.project()));
    let answered = r.call(
        ops::CHECKS_MISTAKES_ANSWER,
        json!({"path": tree.display().to_string(), "fingerprint": PRINT, "answer": "never"}),
    );
    assert_eq!(answered["mistake"]["state"], "never");
}

#[test]
fn an_open_card_that_can_no_longer_be_built_is_withdrawn_and_can_come_back() {
    let r = rig("card-withdrawn");
    let id = raised(&r);
    lose_the_clone(&r);
    r.checks.sweep();
    assert_eq!(r.inbox.own_item(&id).unwrap().state, State::Withdrawn);
    assert_eq!(rows(&r)[0]["state"], "seen");
    r.checks.sweep();
    assert!(!open_card(&r, &id));
    repo(Path::new(&r.project()));
    r.checks.sweep();
    assert!(open_card(&r, &id));
    assert_eq!(rows(&r)[0]["state"], "proposed");
}

#[test]
fn proposing_by_hand_is_refused_with_the_reason() {
    let r = rig("card-propose");
    r.record("a");
    lose_the_clone(&r);
    let err = r
        .checks
        .call(
            &agent(),
            ops::CHECKS_MISTAKES_PROPOSE,
            &json!({"path": r.project(), "fingerprint": PRINT}),
        )
        .unwrap_err();
    assert_eq!(err.message, t::inbox::refused_not_buildable("project"));
    assert!(r.inbox.items().is_empty());
    assert_eq!(rows(&r)[0]["state"], "seen");
}

#[test]
fn a_repository_without_a_clone_here_is_not_offered() {
    let r = rig("card-no-clone-repo");
    let data = r.dir.join("data");
    for pr in [1, 2, 3] {
        crate::checks_mistakes::note_ejected(
            &data,
            "me/gone",
            1_800_000_000,
            pr,
            "rust-clippy failed",
        );
    }
    r.checks.sweep();
    assert!(r.inbox.items().is_empty());
    assert_eq!(rows(&r)[0]["state"], "seen");
}

#[test]
fn a_refused_write_it_says_why_and_not_now_still_works() {
    let r = rig("card-why");
    let (delegate, _) = builders(&r, 0);
    let id = raised(&r);
    lose_the_clone(&r);
    let reply = r.inbox.decide(&id, ActionId::Choice1, "mac").unwrap();
    assert!(!reply.answered);
    assert!(open_card(&r, &id));
    assert_eq!(
        note_of(&r, &id),
        Some(t::inbox::refused_no_clone("project"))
    );
    assert!(delegate.seen.lock().unwrap().is_empty());
    let reply = r.inbox.decide(&id, ActionId::Choice2, "phone").unwrap();
    assert!(reply.answered);
    assert_eq!(note_of(&r, &id), None);
    assert_eq!(rows(&r)[0]["state"], "declined");
}

#[test]
fn never_works_on_a_refused_card() {
    let r = rig("card-never");
    let _made = builders(&r, 0);
    let id = raised(&r);
    lose_the_clone(&r);
    r.inbox.decide(&id, ActionId::Choice1, "mac").unwrap();
    let reply = r.inbox.decide(&id, ActionId::Choice3, "mac").unwrap();
    assert!(reply.answered);
    assert_eq!(rows(&r)[0]["state"], "never");
}

#[test]
fn write_it_while_a_builder_is_at_work_says_so() {
    let r = rig("card-building");
    let id = raised(&r);
    let ledger = Ledger::new(&r.dir.join("data"));
    ledger.accept(&r.project(), PRINT).unwrap();
    ledger
        .set_builder(
            &r.project(),
            PRINT,
            Builder {
                tool: "codex".to_string(),
                branch: "agent/check-x".to_string(),
                folder: "w".to_string(),
                started_ms: T0,
                state: BuildState::Running,
                model: None,
                code: None,
                error: None,
                head: None,
                pull: None,
            },
        )
        .unwrap();
    let reply = r.inbox.decide(&id, ActionId::Choice1, "mac").unwrap();
    assert!(!reply.answered);
    assert_eq!(note_of(&r, &id), Some(t::inbox::refused_building().into()));
}

#[test]
fn write_it_at_the_builder_limit_names_the_limit() {
    let r = rig("card-busy");
    let (delegate, _) = builders(&r, 0);
    let id = raised(&r);
    let launcher = r.checks.mistakes.launcher.clone().unwrap();
    let held: Vec<_> = (0..16)
        .map(|_| {
            let (hold, until) = std::sync::mpsc::channel::<()>();
            let job = std::thread::spawn(move || {
                let _ = until.recv_timeout(std::time::Duration::from_secs(20));
            });
            launcher.jobs.lock().unwrap().push(job);
            hold
        })
        .collect();
    assert_write_it_says(&r, &id, &t::inbox::refused_builders(16usize));
    assert!(delegate.seen.lock().unwrap().is_empty());
    drop(held);
    wait(&r);
}

fn on_a_disk(r: &Rig) -> (PathBuf, PathBuf) {
    let disk = r.dir.join("disk");
    let project = repo(&disk.join("project"));
    (disk, project)
}

fn row_of(r: &Rig, fingerprint: &str) -> Value {
    rows(r)
        .into_iter()
        .find(|row| row["fingerprint"] == json!(fingerprint))
        .unwrap()
}

#[test]
fn a_card_stays_while_its_disk_is_not_mounted() {
    let r = rig("card-unmounted");
    let (disk, project) = on_a_disk(&r);
    hits(&r, &project);
    let id = card_id(&project.display().to_string(), PRINT);
    assert!(open_card(&r, &id), "{:?}", r.inbox.items());
    std::fs::remove_dir_all(&disk).unwrap();
    r.checks.sweep();
    assert!(open_card(&r, &id), "{:?}", r.inbox.items());
    assert_eq!(row_of(&r, PRINT)["state"], "proposed");
    assert_eq!(row_of(&r, PRINT)["card"], json!(id));
    let reply = r.inbox.decide(&id, ActionId::Choice2, "mac").unwrap();
    assert!(reply.answered);
    assert_eq!(row_of(&r, PRINT)["state"], "declined");
}

#[test]
fn a_repository_card_stays_while_the_disk_of_its_clone_is_not_mounted() {
    let r = rig("card-unmounted-repo");
    let (disk, project) = on_a_disk(&r);
    let origin = "[remote \"origin\"]\n\turl = https://github.com/me/thing.git\n";
    std::fs::write(project.join(".git").join("config"), origin).unwrap();
    r.call(
        ops::CHECKS_MISTAKES_RECORD,
        json!({"path": project.display().to_string(), "source": "ci", "tool": "clippy", "code": "other", "session": "a"}),
    );
    for pr in [1, 2, 3] {
        crate::checks_mistakes::note_ejected(
            &r.dir.join("data"),
            "me/thing",
            1_800_000_000,
            pr,
            "rust-clippy failed",
        );
    }
    r.checks.sweep();
    let id = card_id("me/thing", "ci:rust-clippy failed");
    assert!(open_card(&r, &id), "{:?}", r.inbox.items());
    std::fs::remove_dir_all(&disk).unwrap();
    r.checks.sweep();
    assert!(open_card(&r, &id), "{:?}", r.inbox.items());
}

#[test]
fn proposing_again_after_the_clone_is_gone_leaves_no_card_without_its_row() {
    let r = rig("card-propose-again");
    let id = raised(&r);
    lose_the_clone(&r);
    r.checks
        .call(
            &agent(),
            ops::CHECKS_MISTAKES_PROPOSE,
            &json!({"path": r.project(), "fingerprint": PRINT}),
        )
        .unwrap_err();
    assert_eq!(r.inbox.own_item(&id).unwrap().state, State::Withdrawn);
    assert_eq!(rows(&r)[0]["state"], "seen");
}

struct NoRoom;

impl crate::checks_mistakes_build::Picker for NoRoom {
    fn picks(&self, _role: &str) -> Vec<crate::checks_mistakes_build::Pick> {
        Vec::new()
    }
}

struct NoWorktree;

impl crate::checks_mistakes_build::Worktrees for NoWorktree {
    fn add(
        &self,
        _project: &Path,
        _branch: &str,
        _folder: &Path,
        _base: &str,
    ) -> Result<(), crate::checks_mistakes_build::AddError> {
        Err("git worktree add failed".to_string().into())
    }

    fn head(&self, _folder: &Path) -> Option<String> {
        None
    }
}

fn no_build(
    r: &Rig,
    worktrees: Arc<dyn crate::checks_mistakes_build::Worktrees>,
    picker: Arc<dyn crate::checks_mistakes_build::Picker>,
) -> Arc<FakeDelegate> {
    let delegate = Arc::new(FakeDelegate {
        seen: std::sync::Mutex::new(Vec::new()),
        code: 0,
    });
    r.checks.link_builder(delegate.clone(), worktrees, picker);
    delegate
}

fn assert_write_it_says(r: &Rig, id: &str, why: &str) {
    let reply = r.inbox.decide(id, ActionId::Choice1, "mac").unwrap();
    assert!(!reply.answered);
    assert!(open_card(r, id));
    assert_eq!(note_of(r, id), Some(why.to_string()));
    let row = row_of(r, PRINT);
    assert_eq!(row["state"], "proposed", "{row}");
    assert_eq!(row["card"], json!(id));
    assert_eq!(row["builder"]["state"], "failed");
    let reply = r.inbox.decide(id, ActionId::Choice2, "mac").unwrap();
    assert!(reply.answered);
}

struct TakenOver {
    data: PathBuf,
    project: String,
}

impl crate::checks_mistakes_build::Worktrees for TakenOver {
    fn add(
        &self,
        _project: &Path,
        _branch: &str,
        _folder: &Path,
        _base: &str,
    ) -> Result<(), crate::checks_mistakes_build::AddError> {
        Ledger::new(&self.data)
            .update(&self.project, PRINT, |row| {
                if let Some(builder) = row.builder.as_mut() {
                    builder.branch = "agent/other".to_string();
                }
                Ok(())
            })
            .unwrap();
        Err("git worktree add failed".to_string().into())
    }

    fn head(&self, _folder: &Path) -> Option<String> {
        None
    }
}

#[test]
fn a_start_that_failed_leaves_the_row_of_another_builder_alone() {
    let r = rig("card-taken-over");
    let taken = TakenOver {
        data: r.dir.join("data"),
        project: r.project(),
    };
    let _made = no_build(&r, Arc::new(taken), Arc::new(FakePool));
    let _id = raised(&r);
    let row = write_it(&r)["mistake"].clone();
    assert_eq!(row["builder"]["branch"], "agent/other", "{row}");
    assert_eq!(row["builder"]["state"], "running", "{row}");
    assert_eq!(row["state"], "accepted", "{row}");
}

#[test]
fn write_it_with_no_tool_to_build_keeps_the_card_and_says_so() {
    let r = rig("card-no-tool");
    let delegate = no_build(&r, Arc::new(FakeWorktrees::default()), Arc::new(NoRoom));
    let id = raised(&r);
    assert_write_it_says(&r, &id, t::inbox::refused_no_tool());
    assert!(delegate.seen.lock().unwrap().is_empty());
}

#[test]
fn write_it_when_no_worktree_can_be_made_keeps_the_card_and_says_so() {
    let r = rig("card-no-worktree");
    let delegate = no_build(&r, Arc::new(NoWorktree), Arc::new(FakePool));
    let id = raised(&r);
    assert_write_it_says(&r, &id, &t::inbox::refused_worktree("project"));
    assert!(delegate.seen.lock().unwrap().is_empty());
}

#[test]
fn a_clone_at_the_root_of_a_disk_is_gone_only_while_the_disk_is_there() {
    use crate::checks_mistakes::place::gone_for_good;
    let r = rig("card-disk-root");
    let mounts = r.dir.join("mounts");
    let work = mounts.join("work");
    std::fs::create_dir_all(&mounts).unwrap();
    assert!(!gone_for_good(&work, &mounts));
    assert!(!gone_for_good(&work.join("project"), &mounts));
    std::fs::create_dir_all(&work).unwrap();
    assert!(gone_for_good(&work, &mounts));
    assert!(gone_for_good(&work.join("project"), &mounts));
}

#[test]
fn a_card_stays_while_the_disk_that_is_its_clone_is_not_mounted() {
    use crate::checks_mistakes::{card_item, place::MOUNTS, print_of};
    use notchling_work::checks::ledger::{Example, Hit};
    let r = rig("card-unmounted-root");
    let ledger = Ledger::new(&r.dir.join("data"));
    let project = Path::new(MOUNTS).join("nl-no-such-disk");
    let project = project.display().to_string();
    let (print, source) = print_of(&json!({"tool": "clippy", "code": "needless_borrow"})).unwrap();
    let mut row = None;
    for (at_ms, session) in [(T0, "a"), (T0 + 1, "b"), (T0 + 2, "a")] {
        let hit = Hit {
            at_ms,
            session: session.to_string(),
            source,
            example: Example::default(),
        };
        row = ledger.record(&project, &print, hit, at_ms).unwrap();
    }
    let id = r.inbox.raise(card_item(&row.unwrap(), T0), None);
    ledger.set_card(&project, PRINT, &id).unwrap();
    r.checks.sweep();
    assert!(open_card(&r, &id), "{:?}", r.inbox.items());
    assert_eq!(row_of(&r, PRINT)["state"], "proposed");
}

#[test]
fn write_it_when_the_brief_cannot_be_saved_can_be_pressed_again() {
    let r = rig("card-no-brief");
    let (delegate, _) = builders(&r, 0);
    let id = raised(&r);
    let briefs = r.dir.join("data").join(crate::checks_mistakes::BRIEFS);
    std::fs::write(&briefs, "not a folder").unwrap();
    assert_write_it_says(&r, &id, t::inbox::refused_not_saved());
    assert!(delegate.seen.lock().unwrap().is_empty());
}

fn write_it(r: &Rig) -> Value {
    r.call(
        ops::CHECKS_MISTAKES_ANSWER,
        json!({"path": r.project(), "fingerprint": PRINT, "answer": "write"}),
    )
}

#[test]
fn write_it_by_command_keeps_the_card_when_nothing_started() {
    let r = rig("card-command-no-tool");
    let _made = no_build(&r, Arc::new(FakeWorktrees::default()), Arc::new(NoRoom));
    let id = raised(&r);
    let reply = write_it(&r);
    assert_eq!(reply["mistake"]["state"], "proposed", "{reply}");
    assert_eq!(reply["mistake"]["builder"]["state"], "failed");
    assert_eq!(reply["brief"], Value::Null);
    assert!(open_card(&r, &id));
    assert_says_the_builders_error(&reply);
}

fn assert_says_the_builders_error(reply: &Value) {
    let error = reply["mistake"]["builder"]["error"].as_str().unwrap();
    let shown = crate::checks_mistakes_cli::text_for(reply);
    assert!(shown.contains(error), "{shown}");
}

#[test]
fn write_it_by_command_again_on_an_accepted_mistake_says_why_nothing_started() {
    let r = rig("card-command-again");
    let _made = no_build(&r, Arc::new(FakeWorktrees::default()), Arc::new(NoRoom));
    let _id = raised(&r);
    Ledger::new(&r.dir.join("data"))
        .accept(&r.project(), PRINT)
        .unwrap();
    let reply = write_it(&r);
    assert_eq!(reply["mistake"]["state"], "accepted", "{reply}");
    assert_says_the_builders_error(&reply);
}

#[test]
fn write_it_by_command_on_a_mistake_without_a_card_leaves_it_to_be_offered() {
    let r = rig("card-command-seen");
    let _made = no_build(&r, Arc::new(FakeWorktrees::default()), Arc::new(NoRoom));
    r.record("a");
    assert_eq!(write_it(&r)["mistake"]["state"], "seen");
    r.record("b");
    r.record("a");
    assert!(open_card(&r, &card_id(&r.project(), PRINT)));
}

#[test]
fn a_card_whose_row_is_gone_closes_with_not_now_and_with_never() {
    let file = notchling_work::checks::ledger::FILE;
    for (name, action) in [
        ("card-row-gone-later", ActionId::Choice2),
        ("card-row-gone-never", ActionId::Choice3),
    ] {
        let r = rig(name);
        let id = raised(&r);
        std::fs::remove_file(r.dir.join("data").join(file)).unwrap();
        let write = r.inbox.decide(&id, ActionId::Choice1, "mac").unwrap();
        assert!(!write.answered);
        assert_eq!(note_of(&r, &id), Some(t::inbox::refused_gone().into()));
        assert!(r.inbox.decide(&id, action, "mac").unwrap().answered);
        assert!(!open_card(&r, &id));
    }
    let r = rig("card-rows-unreadable");
    let id = raised(&r);
    std::fs::write(r.dir.join("data").join(file), "not json").unwrap();
    let never = r.inbox.decide(&id, ActionId::Choice3, "mac").unwrap();
    assert!(!never.answered);
    assert!(open_card(&r, &id));
    assert_eq!(note_of(&r, &id), Some(t::inbox::refused_not_saved().into()));
    let reply = r.inbox.decide(&id, ActionId::Choice2, "mac").unwrap();
    assert!(reply.answered);
}
