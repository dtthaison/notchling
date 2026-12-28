use crate::acting_ops_tests::{app, PROMPT};
use crate::op_group::OpGroup;
use crate::outbox_courier::JobFiles;
use crate::outbox_ops::Press;
use crate::outbox_testkit::{rig_with, Options, Rig, IDLE, T0};
use notchling_engine::outbox::{State, Why, DONE_STOPS_AFTER_TRIES, WAKE_AFTER_MS};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

pub(super) const REFUSED: &[&str] = &[
    "Waking session 5de74ffd…",
    "Couldn't wake 5de74ffd — Workspace not trusted. Run `claude` in /w/app once and accept the trust prompt, then retry.",
];

const REASON: &str =
    "Workspace not trusted. Run `claude` in /w/app once and accept the trust prompt, then retry.";

pub(super) const NOT_REFUSED: &str = "only a folder a new session was just refused";

pub(super) struct Folder(pub(super) PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder(r: &Rig, tag: &str) -> (Folder, String, String) {
    let base = std::env::temp_dir().join(format!("nl-untrusted-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let work = base.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let mut agent = r.files.row(IDLE).unwrap();
    agent.cwd = work.to_string_lossy().into_owned();
    agent.config_dir = Some(base.to_string_lossy().into_owned());
    let (cwd, dir) = (agent.cwd.clone(), base.to_string_lossy().into_owned());
    r.files.put(IDLE, agent);
    (Folder(base), cwd, dir)
}

fn trust_in(dir: &str, cwd: &str) {
    let real = std::fs::canonicalize(cwd).unwrap();
    let key = real.to_string_lossy().into_owned();
    let mut projects = serde_json::Map::new();
    projects.insert(key, json!({ "hasTrustDialogAccepted": true }));
    let file = json!({ "projects": projects });
    std::fs::write(PathBuf::from(dir).join(".claude.json"), file.to_string()).unwrap();
}

pub(super) fn listed(r: &Rig, id: &str) -> Value {
    let list = r
        .ops
        .call(&app(), "outbox.list", &json!({"session": "job-idle"}))
        .unwrap();
    list.as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(id))
        .expect("the row is listed")
        .clone()
}

fn trust_refusal(r: &Rig, cwd: &str) -> String {
    r.acting
        .control(&app(), "folder.trust", &json!({"folder": cwd}))
        .unwrap_err()
        .message
}

#[test]
fn a_wake_refused_for_trust_waits_shows_the_folder_and_makes_it_trustable() {
    let r = rig_with(Options {
        screen: REFUSED,
        ..Options::default()
    });
    let (_keep, cwd, _dir) = folder(&r, "wait");
    assert!(trust_refusal(&r, &cwd).contains(NOT_REFUSED));
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    let now = r.row(&row.id).expect("the message is kept");
    assert_eq!((now.state, now.why), (State::Waiting, None::<Why>));
    let wire = listed(&r, &row.id);
    assert_eq!(wire["why"], "untrusted");
    assert_eq!(wire["error"], REASON);
    assert_eq!(wire["folder"], cwd.as_str());
    assert!(
        !trust_refusal(&r, &cwd).contains(NOT_REFUSED),
        "the trust op accepts the folder the wake was refused in"
    );
    let tried = r.attaches();
    for later in [1_000, 5_000, 6_000, 60_000, 600_000] {
        p.pass(r.at(T0 + later));
        assert_eq!(listed(&r, &row.id)["why"], "untrusted", "{later}ms in");
    }
    assert_eq!(
        r.attaches(),
        tried,
        "no new wake while the folder is untrusted"
    );
    assert_eq!(r.typed(), "");
}

#[test]
fn the_wake_runs_again_by_itself_once_the_folder_is_trusted() {
    let r = rig_with(Options {
        screen: REFUSED,
        ..Options::default()
    });
    let (_keep, cwd, dir) = folder(&r, "again");
    let row = r.send("job-idle", "is it green?");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert_eq!(listed(&r, &row.id)["why"], "untrusted");
    trust_in(&dir, &cwd);
    r.show(PROMPT);
    p.pass(r.at(T0 + 6_000));
    assert!(r.typed().contains("is it green?"));
    assert_eq!(r.row(&row.id), None, "the reply went in");
}

#[test]
fn an_ended_job_refused_for_trust_waits_instead_of_counting_tries_to_a_stop() {
    let r = rig_with(Options::default());
    let (_keep, cwd, dir) = folder(&r, "ended");
    r.launched.refuses.store(true, Ordering::SeqCst);
    *r.launched.says.lock().unwrap() = REASON.to_string();
    r.files.set_state(IDLE, "done");
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    let wire = listed(&r, &row.id);
    assert_eq!(wire["why"], "untrusted");
    assert_eq!(wire["folder"], cwd.as_str());
    let runs = r.launched.runs.lock().unwrap().len();
    for n in 1..=10 {
        p.pass(r.at(T0 + n * 60_000));
    }
    assert_eq!(
        r.launched.runs.lock().unwrap().len(),
        runs,
        "no second respawn"
    );
    assert_eq!(r.row(&row.id).unwrap().state, State::Waiting);
    trust_in(&dir, &cwd);
    r.launched.refuses.store(false, Ordering::SeqCst);
    p.pass(r.at(T0 + 700_000));
    assert!(r.launched.runs.lock().unwrap().len() > runs);
}

#[test]
fn a_dead_session_refused_for_trust_keeps_the_trust_button() {
    let r = rig_with(Options::default());
    let (_keep, cwd, dir) = folder(&r, "dead");
    r.launched.refuses.store(true, Ordering::SeqCst);
    *r.launched.says.lock().unwrap() = REASON.to_string();
    r.files.set_state(IDLE, "working");
    r.files.processes.lock().unwrap().remove(IDLE);
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    let runs = || r.launched.runs.lock().unwrap().len();
    let mut pass = |ms: i64| p.pass(r.at(T0 + ms));
    for at in (0..=WAKE_AFTER_MS).step_by(1_000) {
        pass(at);
    }
    for at in (WAKE_AFTER_MS..3 * WAKE_AFTER_MS).step_by(1_000) {
        pass(at);
        let wire = listed(&r, &row.id);
        assert_eq!(wire["why"], "untrusted", "{at}");
        assert_eq!(wire["folder"], cwd.as_str());
    }
    assert_eq!(runs(), 1, "no second respawn");
    trust_in(&dir, &cwd);
    r.launched.refuses.store(false, Ordering::SeqCst);
    for at in (3 * WAKE_AFTER_MS..5 * WAKE_AFTER_MS).step_by(1_000) {
        pass(at);
    }
    assert_eq!(runs(), 2);
    assert_eq!(r.row(&row.id), None, "the reply went in");
}

pub(super) struct News {
    _keep: Folder,
    base: PathBuf,
    repo: String,
    tree: String,
}

impl News {
    pub(super) fn words(folder: &str) -> String {
        format!("Workspace not trusted. Run `claude` in {folder} once and accept the trust prompt, then retry.")
    }

    fn trust_repo(&self, repo: bool) {
        let parent = self.base.join("w").to_string_lossy().into_owned();
        let mut projects = serde_json::Map::new();
        projects.insert(parent, json!({ "hasTrustDialogAccepted": true }));
        projects.insert(self.repo.clone(), json!({ "hasTrustDialogAccepted": repo }));
        let file = json!({ "projects": projects });
        std::fs::write(self.base.join(".claude.json"), file.to_string()).unwrap();
    }
}

fn news(r: &Rig, tag: &str) -> News {
    let base = std::env::temp_dir().join(format!("nl-untrusted-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let base = std::fs::canonicalize(&base).unwrap();
    let repo = base.join("w").join("news");
    let tree = repo.join(".claude").join("worktrees").join("server");
    let meta = repo.join(".git").join("worktrees").join("server");
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::create_dir_all(&meta).unwrap();
    std::fs::write(tree.join(".git"), format!("gitdir: {}\n", meta.display())).unwrap();
    let back = tree.join(".git");
    std::fs::write(meta.join("gitdir"), format!("{}\n", back.display())).unwrap();
    std::fs::write(meta.join("commondir"), "../..\n").unwrap();
    let news = News {
        _keep: Folder(base.clone()),
        repo: repo.to_string_lossy().into_owned(),
        tree: tree.to_string_lossy().into_owned(),
        base,
    };
    let mut agent = r.files.row(IDLE).unwrap();
    agent.cwd = news.repo.clone();
    agent.worktree_path = Some(news.tree.clone());
    agent.config_dir = Some(news.base.to_string_lossy().into_owned());
    r.files.put(IDLE, agent);
    news.trust_repo(false);
    news
}

#[test]
fn claude_codes_refusal_is_believed_under_a_trusted_parent() {
    let r = rig_with(Options {
        screen: REFUSED,
        ..Options::default()
    });
    let news = news(&r, "parent");
    let words = News::words(&news.repo);
    r.launched.refuses.store(true, Ordering::SeqCst);
    *r.launched.says.lock().unwrap() = words.clone();
    r.files.set_state(IDLE, "done");
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    let wire = listed(&r, &row.id);
    assert_eq!(wire["why"], "untrusted");
    assert_eq!(wire["folder"], news.repo.as_str());
    assert_eq!(wire["error"], words.as_str());
    assert!(!trust_refusal(&r, &news.repo).contains(NOT_REFUSED));
    let runs = || r.launched.runs.lock().unwrap().len();
    let tried = runs();
    for n in 1..=10 {
        p.pass(r.at(T0 + n * 60_000));
        assert_eq!(listed(&r, &row.id)["why"], "untrusted", "{n}");
    }
    assert_eq!(runs(), tried, "no retry while the folder is untrusted");
    news.trust_repo(true);
    r.launched.refuses.store(false, Ordering::SeqCst);
    r.show(PROMPT);
    p.pass(r.at(T0 + 700_000));
    assert!(runs() > tried, "the wake runs again by itself");
    assert!(r.typed().contains("hi"));
    assert_eq!(r.row(&row.id), None, "the message went out");
}

#[test]
fn the_named_folder_counts_only_when_it_is_the_sessions_own() {
    let r = rig_with(Options::default());
    let news = news(&r, "named");
    let agent = r.files.row(IDLE).unwrap();
    let login = agent.config_dir.as_deref();
    let chosen = |words: &str| r.acting.claude_refused(words, &agent, login);
    assert_eq!(chosen(&News::words(&news.tree)), Some(news.repo.clone()));
    assert_eq!(chosen(&News::words(&news.repo)), Some(news.repo.clone()));
    let parent = news.base.join("w").to_string_lossy().into_owned();
    let elsewhere = news.base.to_string_lossy().into_owned();
    for other in [parent.as_str(), elsewhere.as_str(), "/nowhere"] {
        assert_eq!(chosen(&News::words(other)), Some(news.repo.clone()));
        assert_eq!(r.acting.refused_at(other), None, "{other}");
    }
    assert_eq!(chosen("Workspace not trusted"), Some(news.repo.clone()));
    news.trust_repo(true);
    assert_eq!(chosen(&News::words(&news.repo)), None);
}

#[test]
fn a_session_in_a_worktree_falls_back_to_its_repository() {
    let r = rig_with(Options::default());
    let news = news(&r, "tree");
    let mut agent = r.files.row(IDLE).unwrap();
    agent.cwd = news.tree.clone();
    agent.worktree_path = None;
    let login = agent.config_dir.as_deref();
    let chosen = r
        .acting
        .claude_refused("Workspace not trusted", &agent, login);
    assert_eq!(chosen, Some(news.repo.clone()));
}

#[test]
fn another_wake_reason_is_still_retried_on_the_backoff() {
    let r = rig_with(Options {
        screen: &[
            "Waking session 5de74ffd…",
            "Couldn't wake 5de74ffd — Can't open — this session is running in another terminal",
        ],
        ..Options::default()
    });
    let (_keep, _cwd, _dir) = folder(&r, "other");
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert_eq!(listed(&r, &row.id)["why"], "wake");
    assert_eq!(listed(&r, &row.id).get("folder"), None);
}

#[test]
fn the_trust_window_is_not_extended_while_the_row_waits() {
    let r = rig_with(Options {
        screen: REFUSED,
        ..Options::default()
    });
    let (_keep, cwd, _dir) = folder(&r, "window");
    r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    let first = r.acting.refused_at(&cwd).expect("the refusal is recorded");
    std::thread::sleep(std::time::Duration::from_millis(30));
    for later in [6_000, 12_000, 18_000] {
        p.pass(r.at(T0 + later));
    }
    assert_eq!(r.acting.refused_at(&cwd), Some(first));
}

#[test]
fn a_not_trusted_text_for_a_folder_that_is_trusted_is_only_a_wake_retry() {
    let r = rig_with(Options {
        screen: REFUSED,
        ..Options::default()
    });
    let (_keep, cwd, dir) = folder(&r, "trusted");
    trust_in(&dir, &cwd);
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    let wire = listed(&r, &row.id);
    assert_eq!(wire["why"], "wake");
    assert_eq!(wire.get("folder"), None);
    assert_eq!(
        r.acting.refused_at(&cwd),
        None,
        "no window for a trusted folder"
    );
}

fn ended_and_refused_for_trust(tag: &str) -> (Rig, Folder, String, String) {
    let r = rig_with(Options::default());
    let (keep, cwd, dir) = folder(&r, tag);
    r.launched.refuses.store(true, Ordering::SeqCst);
    *r.launched.says.lock().unwrap() = REASON.to_string();
    r.files.set_state(IDLE, "done");
    (r, keep, cwd, dir)
}

#[test]
fn an_ended_job_refused_for_trust_is_not_attached_and_noted_as_untrusted() {
    let (r, _keep, _cwd, _dir) = ended_and_refused_for_trust("noted");
    let row = r.send("job-idle", "hi");
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!((r.attaches(), r.typed()), (0, String::new()));
    assert_eq!(listed(&r, &row.id)["error"], REASON);
    let why: Vec<_> = crate::event_assert::of(&r.sink, "session.reply")
        .iter()
        .map(|e| crate::event_assert::text(e, "why"))
        .collect();
    assert_eq!(why, [Some("untrusted".to_string())]);
}

#[test]
fn resume_of_a_job_refused_for_trust_holds_the_row_and_starts_nothing() {
    let (r, _keep, cwd, _dir) = ended_and_refused_for_trust("resume");
    let row = r.send("job-idle", "hi");
    r.courier.resume(&row, Press::Button).unwrap();
    assert_eq!(r.attaches(), 0);
    r.postmen.postman(IDLE).pass(r.at(T0));
    let wire = listed(&r, &row.id);
    assert_eq!(wire["why"], "untrusted");
    assert_eq!(wire["folder"], cwd.as_str());
    assert_eq!((r.attaches(), r.typed()), (0, String::new()));
}

#[test]
fn a_not_trusted_respawn_in_a_trusted_folder_goes_on_to_the_attach() {
    let (r, _keep, cwd, dir) = ended_and_refused_for_trust("wrong");
    trust_in(&dir, &cwd);
    let row = r.send("job-idle", "is it green?");
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!(r.typed().matches("is it green?").count(), 1);
    assert_eq!(r.row(&row.id), None);
}

#[test]
fn a_refusal_on_the_last_counted_try_still_waits_for_the_trust() {
    let r = rig_with(Options::default());
    let (_keep, _cwd, _dir) = folder(&r, "last");
    r.launched.refuses.store(true, Ordering::SeqCst);
    r.refuse.store(true, Ordering::SeqCst);
    r.files.set_state(IDLE, "done");
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    let mut at = T0;
    for _ in 1..DONE_STOPS_AFTER_TRIES {
        p.pass(r.at(at));
        at = r.row(&row.id).unwrap().next_ms.unwrap();
    }
    *r.launched.says.lock().unwrap() = REASON.to_string();
    p.pass(r.at(at));
    for later in [5_000, 10_000, 15_000, 600_000] {
        p.pass(r.at(at + later));
        assert_eq!(r.row(&row.id).unwrap().state, State::Waiting, "{later}ms");
        assert_eq!(listed(&r, &row.id)["why"], "untrusted", "{later}ms");
    }
}

#[test]
fn leaving_the_wait_clears_the_note_and_the_folder() {
    let r = rig_with(Options::default());
    let row = r.send("job-idle", "hi");
    r.ops
        .set_note(&row.id, Some("Workspace not trusted".into()));
    r.ops.set_shown(&row.id, Some(Why::Untrusted));
    r.ops.set_folder(&row.id, Some("/w/app".into()));
    r.ops.publish_changed(&row);
    assert_eq!(r.ops.note(&row.id), None);
    assert_eq!(r.ops.shown(&row.id), None);
    assert_eq!(r.ops.folder(&row.id), None);
}

#[test]
fn a_removed_or_joined_row_forgets_its_folder() {
    let r = rig_with(Options::default());
    for why in ["removed", "joined"] {
        r.ops.set_folder("m1", Some("/w/app".into()));
        match why {
            "joined" => r.ops.publish_joined("m1", IDLE, "m2"),
            _ => r.ops.publish_removed("m1", IDLE, why),
        }
        assert_eq!(r.ops.folder("m1"), None, "{why}");
    }
}

fn held_row(r: &Rig, tag: &str) -> (Folder, String, String, String) {
    let (keep, cwd, dir) = folder(r, tag);
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert_eq!(listed(r, &row.id)["why"], "untrusted");
    r.acting.forget_refusals();
    (keep, cwd, dir, row.id)
}

fn refused_screen() -> Options {
    Options {
        screen: REFUSED,
        ..Options::default()
    }
}

#[test]
fn trust_is_accepted_long_after_the_refusal_while_the_row_is_held() {
    let r = rig_with(refused_screen());
    let (_keep, cwd, _dir, _id) = held_row(&r, "hour");
    assert!(
        !trust_refusal(&r, &cwd).contains(NOT_REFUSED),
        "the held row's folder can be trusted with no fresh window"
    );
    assert_eq!(r.acting.refused_at(&cwd), None, "the check opens no window");
}

#[test]
fn trust_is_refused_for_another_folder_while_a_row_is_held() {
    let r = rig_with(refused_screen());
    let (_keep, _cwd, _dir, _id) = held_row(&r, "other-folder");
    let elsewhere = std::env::temp_dir().join(format!("nl-untrusted-else-{}", std::process::id()));
    std::fs::create_dir_all(&elsewhere).unwrap();
    let said = trust_refusal(&r, elsewhere.to_str().unwrap());
    let _ = std::fs::remove_dir_all(&elsewhere);
    assert!(said.contains(NOT_REFUSED), "{said}");
}

#[test]
fn trust_is_refused_once_the_held_row_is_removed_joined_or_sent() {
    for how in ["removed", "joined", "sent"] {
        let r = rig_with(refused_screen());
        let (_keep, cwd, dir, id) = held_row(&r, how);
        match how {
            "removed" => r.ops.publish_removed(&id, IDLE, "removed"),
            "joined" => r.ops.publish_joined(&id, IDLE, "m2"),
            _ => {
                trust_in(&dir, &cwd);
                r.show(PROMPT);
                let mut p = r.postmen.postman(IDLE);
                p.pass(r.at(T0 + 6_000));
                assert_eq!(r.row(&id), None, "the reply went in");
                r.acting.forget_refusals();
            }
        }
        let said = trust_refusal(&r, &cwd);
        assert!(said.contains(NOT_REFUSED), "{how}: {said}");
    }
}
