use super::ended_tests::resend;
use super::untrusted_tests::{listed, Folder, News, NOT_REFUSED, REFUSED};
use crate::acting_ops_tests::{app, PROMPT};
use crate::outbox_courier::JobFiles;
use crate::outbox_testkit::{rig_with, Options, Rig, IDLE, T0};
use notchling_engine::control::{Command, LaunchError, LaunchOutput, Launcher, PtyScript};
use notchling_engine::outbox::{State, DONE_STOPS_AFTER_TRIES};
use notchling_engine::sessions::Roots;
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

struct Claude {
    login: PathBuf,
    session: PathBuf,
    names: PathBuf,
    no_prompt: bool,
    refuses_anyway: bool,
}

fn written_at(folder: &Path) -> Option<PathBuf> {
    let top = folder.ancestors().find(|dir| dir.join(".git").exists())?;
    let link = std::fs::read_to_string(top.join(".git")).unwrap_or_default();
    match link.trim().strip_prefix("gitdir: ").map(Path::new) {
        Some(meta)
            if meta
                .parent()
                .is_some_and(|list| list.ends_with("worktrees")) =>
        {
            meta.ancestors().nth(3).map(Path::to_path_buf)
        }
        _ => Some(top.to_path_buf()),
    }
}

fn said_yes(login: &Path) -> Vec<PathBuf> {
    let file: Value = serde_json::from_str(&std::fs::read_to_string(login).unwrap()).unwrap();
    let projects = file["projects"].as_object().unwrap();
    let yes = projects
        .iter()
        .filter(|(_, entry)| entry["hasTrustDialogAccepted"] == json!(true));
    yes.map(|(folder, _)| PathBuf::from(folder)).collect()
}

fn say_yes(login: &Path, folder: &Path) {
    let mut file: Value = std::fs::read_to_string(login)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({"projects": {}}));
    let key = folder.to_string_lossy().into_owned();
    file["projects"][key] = json!({"hasTrustDialogAccepted": true});
    std::fs::write(login, file.to_string()).unwrap();
}

impl Claude {
    fn trusts(&self, folder: &Path) -> bool {
        let yes = said_yes(&self.login);
        match written_at(folder) {
            Some(repository) => yes.contains(&repository),
            None => folder.ancestors().any(|dir| yes.iter().any(|at| at == dir)),
        }
    }
}

impl Launcher for Claude {
    fn run(&self, _: &Command, _: Duration) -> Result<LaunchOutput, LaunchError> {
        if self.trusts(&self.session) && !self.refuses_anyway {
            return Ok(LaunchOutput::ok(""));
        }
        let words = News::words(&self.names.to_string_lossy());
        Ok(LaunchOutput::failed(1, &words))
    }

    fn run_pty(&self, script: &PtyScript) -> Result<bool, LaunchError> {
        let folder = PathBuf::from(script.command.cwd.as_deref().unwrap_or_default());
        if self.no_prompt || self.trusts(&folder) {
            return Ok(false);
        }
        say_yes(&self.login, &written_at(&folder).unwrap_or(folder));
        Ok(true)
    }
}

struct World {
    r: Rig,
    _keep: Folder,
    parent: PathBuf,
    login: PathBuf,
}

fn world(tag: &str, screen: &'static [&'static str]) -> World {
    let base = std::env::temp_dir().join(format!("nl-trust-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let base = std::fs::canonicalize(&base).unwrap();
    let (home, parent) = (base.join("home"), base.join("w"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&parent).unwrap();
    let login = home.join(".claude.json");
    say_yes(&login, &parent);
    let r = rig_with(Options {
        screen,
        roots: Some(Roots {
            main_dir: home.join(".claude"),
            lanes_file: base.join("lanes.json"),
        }),
        ..Options::default()
    });
    World {
        r,
        _keep: Folder(base),
        parent,
        login,
    }
}

impl World {
    fn repository(&self, name: &str) -> PathBuf {
        let repo = self.parent.join(name);
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        repo
    }

    fn worktree(&self, repo: &Path) -> PathBuf {
        let tree = repo.join(".claude").join("worktrees").join("server");
        let meta = repo.join(".git").join("worktrees").join("server");
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::create_dir_all(&meta).unwrap();
        let link = format!("gitdir: {}\n", meta.display());
        std::fs::write(tree.join(".git"), link).unwrap();
        let back = format!("{}\n", tree.join(".git").display());
        std::fs::write(meta.join("gitdir"), back).unwrap();
        std::fs::write(meta.join("commondir"), "../..\n").unwrap();
        tree
    }

    fn submodule(&self) -> (PathBuf, PathBuf) {
        let top = self.repository("super");
        std::fs::create_dir_all(top.join(".git").join("modules").join("lib")).unwrap();
        let lib = top.join("lib");
        let src = lib.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(lib.join(".git"), "gitdir: ../.git/modules/lib\n").unwrap();
        (lib, src)
    }

    fn claude(&self, session: &Path, names: &Path) -> Claude {
        Claude {
            login: self.login.clone(),
            session: session.to_path_buf(),
            names: names.to_path_buf(),
            no_prompt: false,
            refuses_anyway: false,
        }
    }

    fn runs(&self, cwd: &Path, worktree: Option<&Path>, claude: Claude) {
        let mut agent = self.r.files.row(IDLE).unwrap();
        agent.cwd = cwd.to_string_lossy().into_owned();
        agent.worktree_path = worktree.map(|tree| tree.to_string_lossy().into_owned());
        agent.config_dir = None;
        self.r.files.put(IDLE, agent);
        *self.r.launched.claude.lock().unwrap() = Some(Arc::new(claude));
    }
}

fn press_trust(r: &Rig, folder: &Path) -> Result<Value, ApiError> {
    let args = json!({ "folder": folder });
    r.acting.control(&app(), "folder.trust", &args)
}

fn held_then_sent_after_the_yes(w: &World, folder: &Path) {
    let r = &w.r;
    r.files.set_state(IDLE, "done");
    let row = r.send("job-idle", "is it green?");
    let mut p = r.postmen.postman(IDLE);
    for at in [T0, T0 + 60_000] {
        p.pass(r.at(at));
        let wire = listed(r, &row.id);
        assert_eq!(wire["why"], "untrusted", "{folder:?}");
        assert_eq!(wire["folder"], json!(folder));
    }
    assert_eq!((r.attaches(), r.typed()), (0, String::new()));
    assert_eq!(press_trust(r, folder).unwrap(), json!({"trusted": true}));
    assert!(said_yes(&w.login).iter().any(|at| at == folder));
    p.pass(r.at(T0 + 70_000));
    assert_eq!(r.typed().matches("is it green?").count(), 1, "{folder:?}");
    assert_eq!(r.row(&row.id), None, "the message went out");
}

#[test]
fn trust_folder_trusts_a_nested_repository_under_a_trusted_parent() {
    let w = world("nested", PROMPT);
    let repo = w.repository("news");
    w.runs(&repo, None, w.claude(&repo, &repo));
    held_then_sent_after_the_yes(&w, &repo);
}

#[test]
fn a_named_worktree_is_trusted_as_its_repository() {
    let w = world("worktree", PROMPT);
    let repo = w.repository("news");
    let tree = w.worktree(&repo);
    w.runs(&repo, Some(&tree), w.claude(&tree, &tree));
    held_then_sent_after_the_yes(&w, &repo);
}

#[test]
fn a_session_in_a_subfolder_is_trusted_as_its_repository() {
    let w = world("subfolder", PROMPT);
    let repo = w.repository("news");
    let inside = repo.join("app");
    std::fs::create_dir_all(&inside).unwrap();
    w.runs(&inside, None, w.claude(&inside, &inside));
    held_then_sent_after_the_yes(&w, &repo);
}

#[test]
fn a_session_in_a_subfolder_of_a_submodule_is_trusted_as_the_submodule() {
    let w = world("submodule", PROMPT);
    let (lib, src) = w.submodule();
    w.runs(&src, None, w.claude(&src, &src));
    held_then_sent_after_the_yes(&w, &lib);
}

#[test]
fn an_inherited_trust_offers_no_trust_folder() {
    let plain = world("plain", REFUSED);
    let folder = plain.parent.join("notes").join("today");
    std::fs::create_dir_all(&folder).unwrap();
    let module = world("trusted-module", REFUSED);
    let (lib, src) = module.submodule();
    say_yes(&module.login, &lib);
    for (w, cwd) in [(plain, folder), (module, src)] {
        let claude = Claude {
            refuses_anyway: true,
            ..w.claude(&cwd, &cwd)
        };
        w.runs(&cwd, None, claude);
        w.r.files.set_state(IDLE, "done");
        let row = w.r.send("job-idle", "hi");
        w.r.postmen.postman(IDLE).pass(w.r.at(T0));
        let wire = listed(&w.r, &row.id);
        assert_eq!(wire["why"], "wake", "{cwd:?}");
        assert_eq!(wire.get("folder"), None);
        let refused = press_trust(&w.r, &cwd).unwrap_err().message;
        assert!(refused.contains(NOT_REFUSED), "{refused}");
    }
}

#[test]
fn resume_and_send_shows_trust_folder_and_sends_by_itself_after_the_yes() {
    let w = world("resume-send", PROMPT);
    let repo = w.repository("news");
    w.runs(&repo, None, w.claude(&repo, &repo));
    let r = &w.r;
    r.files.set_state(IDLE, "stopped");
    let row = r.send("job-idle", "is it green?");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert_eq!(r.row(&row.id).unwrap().state, State::Stopped);
    resend(r, &row.id).unwrap();
    for at in [T0 + 10_000, T0 + 70_000] {
        p.pass(r.at(at));
        let wire = listed(r, &row.id);
        assert_eq!(wire["why"], "untrusted", "{at}");
        assert_eq!(wire["folder"], json!(repo));
    }
    assert_eq!((r.attaches(), r.typed()), (0, String::new()));
    press_trust(r, &repo).unwrap();
    p.pass(r.at(T0 + 80_000));
    assert_eq!(r.typed().matches("is it green?").count(), 1);
    assert_eq!(r.row(&row.id), None, "the message went out");
}

#[test]
fn trust_folder_that_finds_no_prompt_gives_the_message_back_to_the_ordinary_retry() {
    let w = world("no-prompt", REFUSED);
    let repo = w.repository("news");
    let claude = Claude {
        no_prompt: true,
        ..w.claude(&repo, &repo)
    };
    w.runs(&repo, None, claude);
    let r = &w.r;
    r.files.set_state(IDLE, "done");
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert_eq!(listed(r, &row.id)["why"], "untrusted");
    let failed = press_trust(r, &repo).unwrap_err().message;
    assert!(failed.starts_with("Couldn't trust the folder"), "{failed}");
    let mut at = T0;
    for _ in 0..DONE_STOPS_AFTER_TRIES + 2 {
        at += 600_000;
        p.pass(r.at(at));
        assert_ne!(listed(r, &row.id)["why"], "untrusted", "{at}");
    }
    assert_eq!(r.row(&row.id).unwrap().state, State::Stopped);
    resend(r, &row.id).unwrap();
    p.pass(r.at(at + 10_000));
    assert_eq!(listed(r, &row.id)["why"], "untrusted", "asked again");
}
