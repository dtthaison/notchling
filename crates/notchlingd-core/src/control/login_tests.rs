use crate::accounts_login::{Check, LoginDesk, Logins, Place, SignInPage, SignedIn, Why};
use crate::acting_ops::ActingOps;
use crate::acting_ops_tests::{app, sessions, setup_in, PROMPT};
use crate::control_ops::login::ActingSessions;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use crate::outbox_ops::OutboxOps;
use notchling_engine::control::{
    Call, Command, FakeLauncher, LaunchError, LaunchOutput, Launcher, PtyScript,
};
use notchling_engine::limits::renew::{Claim, Claims};
use notchling_engine::outbox::OutboxStore;
use notchling_engine::sessions::Roots;
use notchling_local_api::{ops, ApiError};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const JOB: &str = "6ce4c19c";
const SESSION: &str = "be50d36a-4348-4ba6-ab58-96959399a893";
const URL: &str = "https://claude.com/cai/oauth/authorize?x=1";
const NEEDS_PROMPT: &str = "send a prompt to start";
const TYPED: &str = "{\"type\":\"user\",\"message\":{\"content\":\"/login\"}}\n";
const UNTYPED: &str = "{\"type\":\"user\",\"isMeta\":true}\n";
const STATE: &str = r#"{"state":"idle","tempo":"idle","detail":"x","template":"bg","name":"main",
"inFlight":{"tasks":0,"queued":0,"kinds":[],"drainableMonitors":0},
"sessionId":"be50d36a-4348-4ba6-ab58-96959399a893","linkScanPath":"/nonexistent/x.jsonl",
"cwd":"/w/api","updatedAt":"2026-11-14T22:54:49.559Z"}"#;

type AtPage = Box<dyn FnOnce() + Send>;
type OnRun = Box<dyn Fn(&str, &Command) + Send + Sync>;

#[derive(Default)]
struct Desk {
    at_page: Mutex<Option<AtPage>>,
    log: Mutex<Vec<&'static str>>,
    checked: Mutex<Vec<Option<String>>>,
    good: Mutex<Option<String>>,
}

impl Desk {
    fn count(&self, what: &str) -> usize {
        let log = self.log.lock().unwrap();
        log.iter().filter(|l| **l == what).count()
    }
}

impl LoginDesk for Desk {
    fn check(&self, place: &Place) -> Check {
        self.checked.lock().unwrap().push(place.lane.clone());
        let good = self.good.lock().unwrap();
        match good.as_deref() == Some(place.lane.as_deref().unwrap_or("main")) {
            true => Check::Good,
            false => Check::Expired,
        }
    }

    fn changed(&self) {}

    fn claim(&self, config_dir: Option<&str>) -> Option<Claim> {
        Claims::default().take(config_dir)
    }

    fn busy(&self, _config_dir: Option<&str>) -> bool {
        false
    }

    fn renew(&self, _config_dir: Option<&str>) {}

    fn sign_in(&self, _place: &Place) -> Result<SignInPage, Why> {
        let at_page = self.at_page.lock().unwrap().take();
        let at_page = at_page.ok_or_else(|| Why::plain("No browser here."))?;
        Ok(SignInPage {
            url: URL.into(),
            wait: Box::new(move || {
                at_page();
                SignedIn::Cancelled
            }),
        })
    }

    fn open(&self, _url: &str) -> bool {
        self.log.lock().unwrap().push("open");
        true
    }

    fn cancel(&self) {
        self.log.lock().unwrap().push("cancel");
    }
}

#[derive(Default)]
struct Watched {
    fake: Arc<FakeLauncher>,
    on_run: Arc<Mutex<Option<OnRun>>>,
}

impl Launcher for Watched {
    fn run(&self, command: &Command, timeout: Duration) -> Result<LaunchOutput, LaunchError> {
        let word = command.argv.get(1).cloned().unwrap_or_default();
        if let Some(on_run) = self.on_run.lock().unwrap().as_ref() {
            on_run(&word, command);
        }
        self.fake.run(command, timeout)
    }

    fn run_pty(&self, script: &PtyScript) -> Result<bool, LaunchError> {
        self.fake.run_pty(script)
    }
}

struct Rig {
    pub dir: TempDir,
    ops: Arc<ActingOps>,
    outbox: Arc<OutboxOps>,
    fake: Arc<FakeLauncher>,
    on_run: Arc<Mutex<Option<OnRun>>>,
    desk: Arc<Desk>,
    logins: Arc<Logins>,
    lane: PathBuf,
}

fn rig(tag: &str, job_file: bool, lane_folder: Option<&str>) -> Rig {
    let started = LaunchOutput::ok(&format!("backgrounded · {JOB} · api (idle)\n"));
    rig_starting(tag, job_file, lane_folder, Ok(started))
}

fn rig_starting(
    tag: &str,
    job_file: bool,
    lane_folder: Option<&str>,
    started: Result<LaunchOutput, LaunchError>,
) -> Rig {
    let dir = TempDir::new(tag);
    if job_file {
        dir.write(&format!("claude/jobs/{JOB}/state.json"), STATE);
    }
    let lane = dir.path("lanes/work");
    std::fs::create_dir_all(&lane).unwrap();
    dir.write(
        "data/lanes.json",
        &json!([{"name": "work", "path": lane, "accountID": "acc-w", "email": "w@example.com", "folder": lane_folder}])
            .to_string(),
    );
    let roots = Roots {
        main_dir: dir.path("claude"),
        lanes_file: dir.path("data/lanes.json"),
    };
    let watched = Watched::default();
    let (fake, on_run) = (watched.fake.clone(), watched.on_run.clone());
    fake.push_output(started);
    let launcher: Arc<dyn Launcher> = Arc::new(watched);
    let s = setup_in(true, PROMPT, sessions(), roots.clone(), Some(launcher));
    let room = s.room.clone();
    let ops = Arc::new(s.ops);
    let desk = Arc::new(Desk::default());
    let logins = Logins::new(
        desk.clone(),
        Arc::new(ActingSessions(Arc::downgrade(&ops))),
        room.clone(),
        dir.path("data/login-sessions"),
    )
    .with_spawn(Arc::new(|job| {
        job();
        true
    }))
    .with_pause(Arc::new(|_| {}));
    let logins = Arc::new(logins);
    ops.attach_logins(logins.clone());
    let outbox = Arc::new(OutboxOps::new(
        Arc::new(OutboxStore::in_memory_for_tests()),
        Arc::new(Mutex::new(json!([]))),
        roots,
        ops.acting_switch(),
        room,
        None,
    ));
    ops.attach_outbox(outbox.clone());
    Rig {
        dir,
        ops,
        outbox,
        fake,
        on_run,
        desk,
        logins,
        lane,
    }
}

fn login(r: &Rig, account: &str) -> Result<Value, ApiError> {
    r.ops
        .call(&app(), ops::ACCOUNTS_LOGIN, &json!({"account": account}))
}

fn queued(r: &Rig) -> Vec<Value> {
    r.outbox
        .call(&app(), ops::OUTBOX_LIST, &json!({}))
        .unwrap()
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn trusted(folder: &Path) -> String {
    json!({"projects": {folder.to_string_lossy(): {"hasTrustDialogAccepted": true}}}).to_string()
}

fn ptys(r: &Rig) -> usize {
    r.fake
        .calls()
        .iter()
        .filter(|c| matches!(c, Call::Pty(_)))
        .count()
}

fn shown(r: &Rig) -> String {
    format!("{:?}", r.fake.calls())
}

fn debug_has(text: &str, path: &Path) -> bool {
    let quoted = format!("{:?}", path.to_string_lossy());
    text.contains(&quoted[1..quoted.len() - 1])
}

fn shows(r: &Rig, path: &Path) -> bool {
    debug_has(&shown(r), path)
}

fn ran(r: &Rig, word: &str) -> usize {
    r.fake
        .calls()
        .iter()
        .filter(|c| matches!(c, Call::Run(command, _) if command.argv.get(1).is_some_and(|a| a == word)))
        .count()
}

fn on_run(r: &Rig, does: impl Fn(&str, &Command) + Send + Sync + 'static) {
    *r.on_run.lock().unwrap() = Some(Box::new(does));
}

fn left(r: &Rig) -> Vec<Value> {
    std::fs::read_to_string(r.dir.path("data/login-sessions/started.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn job_state(transcript: &Path, state: &str, needs: Option<&str>, name: &str) -> String {
    json!({"state": state, "needs": needs, "name": name, "sessionId": SESSION,
           "linkScanPath": transcript, "updatedAt": "2026-11-14T22:54:49.559Z"})
    .to_string()
}

fn unprompted(r: &Rig, lines: &str) {
    r.dir.write("transcript.jsonl", lines);
    let transcript = r.dir.path("transcript.jsonl");
    r.dir.write(
        &format!("claude/jobs/{JOB}/state.json"),
        &job_state(&transcript, "working", Some(NEEDS_PROMPT), "x"),
    );
}

#[test]
fn a_lane_login_starts_in_the_lanes_last_folder_and_queues_slash_login() {
    let work = TempDir::new("login-work");
    let folder = work.root().to_path_buf();
    let r = rig("login-lane-folder", true, folder.to_str());
    r.dir.write("lanes/work/.claude.json", &trusted(&folder));
    let reply = login(&r, "acc-w").unwrap();
    assert_eq!(reply["jobId"], JOB);
    assert_eq!(reply["lane"], "work");
    assert_eq!(reply["folder"], json!(folder));
    assert_eq!(ptys(&r), 0, "a trusted folder needs no trust step");
    assert_eq!(reply["account"], "acc-w");
    assert_eq!(reply["state"], "failed", "{reply}");
    assert_eq!(
        reply["next"],
        json!(notchling_locale::accounts::login_next())
    );
    assert!(
        queued(&r).is_empty(),
        "a menu command is never queued for a background session"
    );
    assert!(shows(&r, &folder));
    assert!(shows(&r, &r.lane));
}

#[test]
fn a_lane_login_without_a_last_folder_uses_a_trusted_project_of_that_lane() {
    let work = TempDir::new("login-project");
    let r = rig("login-lane-project", true, None);
    r.dir
        .write("lanes/work/.claude.json", &trusted(work.root()));
    let reply = login(&r, "acc-w").unwrap();
    assert_eq!(reply["folder"], json!(work.root()));
    assert_eq!(ptys(&r), 0);
}

#[test]
fn a_lane_login_with_no_folder_uses_its_own_folder_and_trusts_it_in_that_lane_only() {
    let r = rig("login-own", true, None);
    let reply = login(&r, "acc-w").unwrap();
    let own = r.dir.path("data").join("login-sessions").join("work");
    assert_eq!(reply["folder"], json!(own));
    assert!(own.is_dir());
    assert_ne!(own, r.dir.root());
    assert_eq!(ptys(&r), 1, "the trust step runs once");
    let calls = r.fake.calls();
    let Some(Call::Pty(script)) = calls.first() else {
        panic!("the trust step comes first: {calls:?}");
    };
    let text = format!("{script:?}");
    assert!(debug_has(&text, &own), "{text}");
    assert!(debug_has(&text, &r.lane), "{text}");
}

#[test]
fn a_lane_folder_that_is_the_home_folder_is_not_used() {
    let r = rig("login-home", true, None);
    let home = r.dir.root().to_path_buf();
    r.dir.write(
        "data/lanes.json",
        &json!([{"name": "work", "path": r.lane, "accountID": "acc-w", "email": "w@example.com", "folder": home}])
            .to_string(),
    );
    r.dir.write("lanes/work/.claude.json", &trusted(&home));
    let reply = login(&r, "acc-w").unwrap();
    assert_eq!(
        reply["folder"],
        json!(r.dir.path("data").join("login-sessions").join("work"))
    );
}

#[test]
fn the_main_login_signs_in_from_a_trusted_project_or_its_own_folder() {
    let r = rig("login-main", true, None);
    r.ops
        .attach_main_holds(Arc::new(|id| id == "acc-main"), Arc::new(|_| false));
    let reply = login(&r, "acc-main").unwrap();
    let own = r.dir.path("data").join("login-sessions").join("main");
    assert_eq!(reply["folder"], json!(own));
    assert_eq!(reply["lane"], Value::Null);
    assert!(!shows(&r, &r.lane));
    assert!(queued(&r).is_empty());
}

#[test]
fn a_login_for_an_account_nothing_holds_is_refused_and_starts_nothing() {
    let r = rig("login-nobody", true, None);
    for attached in [false, true] {
        if attached {
            r.ops
                .attach_main_holds(Arc::new(|id| id == "acc-main"), Arc::new(|_| false));
        }
        let e = login(&r, "acc-other").unwrap_err();
        assert_eq!(e.message, crate::account_asks::LOGIN_NOT_IN_USE);
        assert!(format!("{e:?}").contains("not_in_use"), "{e:?}");
    }
    assert!(r.fake.calls().is_empty());
    assert!(queued(&r).is_empty());
}

#[test]
fn a_login_session_nobody_typed_in_is_stopped_and_removed() {
    let r = rig("login-unused", false, None);
    unprompted(&r, UNTYPED);
    let reply = login(&r, "acc-w").unwrap();
    assert_eq!(ran(&r, "stop"), 1, "{}", shown(&r));
    assert_eq!(ran(&r, "rm"), 1, "{}", shown(&r));
    assert_eq!(reply["jobId"], Value::Null);
}

#[test]
fn a_login_session_someone_typed_in_is_left_running() {
    let r = rig("login-typed", false, None);
    unprompted(&r, TYPED);
    let reply = login(&r, "acc-w").unwrap();
    assert_eq!(ran(&r, "stop") + ran(&r, "rm"), 0, "{}", shown(&r));
    assert_eq!(reply["jobId"], JOB);
}

#[test]
fn a_login_session_typed_in_while_it_stops_is_not_removed() {
    let r = rig("login-typed-late", false, None);
    unprompted(&r, UNTYPED);
    let transcript = r.dir.path("transcript.jsonl");
    on_run(&r, move |word, _| {
        if word == "stop" {
            std::fs::write(&transcript, TYPED).unwrap();
        }
    });
    let reply = login(&r, "acc-w").unwrap();
    assert_eq!(ran(&r, "stop"), 1, "{}", shown(&r));
    assert_eq!(ran(&r, "rm"), 0, "{}", shown(&r));
    assert_eq!(reply["jobId"], JOB);
    r.logins.sweep();
    assert_eq!(ran(&r, "rm"), 0);
    assert!(left(&r).is_empty(), "it is the person's session now");
}

fn runs(r: &Rig) -> PathBuf {
    let pid = std::process::id();
    let file = format!("claude/sessions/{pid}.json");
    let session = json!({"pid": pid, "jobId": JOB, "sessionId": SESSION});
    r.dir.write(&file, &session.to_string());
    r.dir.path(&file)
}

#[test]
fn a_login_session_is_removed_only_once_its_process_is_gone() {
    for first in [Err(LaunchError::Timeout(60)), Ok(LaunchOutput::ok(""))] {
        let r = rig("login-no-stop", false, None);
        unprompted(&r, UNTYPED);
        let (running, stops) = (runs(&r), Mutex::new(0));
        on_run(&r, move |word, _| {
            assert!(word != "rm" || !running.exists(), "removed while it ran");
            if word == "stop" {
                *stops.lock().unwrap() += 1;
                if *stops.lock().unwrap() == 2 {
                    std::fs::remove_file(&running).unwrap();
                }
            }
        });
        r.fake.push_output(first);
        login(&r, "acc-w").unwrap();
        assert_eq!(ran(&r, "stop"), 2, "{}", shown(&r));
        assert_eq!(ran(&r, "rm"), 1, "{}", shown(&r));
        assert!(left(&r).is_empty());
    }
}

#[test]
fn a_login_session_that_keeps_running_stays_on_record() {
    let r = rig("login-keeps-running", false, None);
    unprompted(&r, UNTYPED);
    let running = runs(&r);
    login(&r, "acc-w").unwrap();
    assert_eq!(ran(&r, "rm"), 0, "{}", shown(&r));
    assert_eq!(left(&r)[0]["job"], JOB);
    std::fs::remove_file(&running).unwrap();
    r.logins.sweep();
    assert_eq!(ran(&r, "rm"), 1, "{}", shown(&r));
    assert!(left(&r).is_empty());
}

#[test]
fn a_login_session_that_stopped_but_was_not_removed_is_removed_by_the_next_try() {
    let r = rig("login-no-rm", false, None);
    unprompted(&r, UNTYPED);
    let job = r.dir.path(&format!("claude/jobs/{JOB}/state.json"));
    let transcript = r.dir.path("transcript.jsonl");
    on_run(&r, move |word, _| {
        if word == "stop" {
            std::fs::write(&job, job_state(&transcript, "stopped", None, "x")).unwrap();
        }
    });
    r.fake.push_output(Ok(LaunchOutput::ok("")));
    r.fake.push_output(Err(LaunchError::Timeout(60)));
    login(&r, "acc-w").unwrap();
    assert_eq!(ran(&r, "rm"), 2, "{}", shown(&r));
    assert!(left(&r).is_empty());
}

fn unlinked(r: &Rig, state: Value) {
    let mut job = json!({"state": "working", "needs": NEEDS_PROMPT, "name": "x",
        "sessionId": SESSION, "updatedAt": "2026-11-14T22:54:49.559Z"});
    for (key, value) in state.as_object().unwrap() {
        job[key] = value.clone();
    }
    r.dir
        .write(&format!("claude/jobs/{JOB}/state.json"), &job.to_string());
}

#[test]
fn a_login_session_without_a_link_typed_in_while_it_stops_is_not_removed() {
    let r = rig("login-unlinked-typed", false, None);
    unlinked(&r, json!({}));
    let folder = r.dir.path("claude/projects/w");
    on_run(&r, move |word, _| {
        if word == "stop" {
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(format!("{SESSION}.jsonl")), TYPED).unwrap();
        }
    });
    let reply = login(&r, "acc-w").unwrap();
    assert_eq!(ran(&r, "stop"), 1, "{}", shown(&r));
    assert_eq!(ran(&r, "rm"), 0, "{}", shown(&r));
    assert_eq!(reply["jobId"], JOB);
    assert!(left(&r).is_empty(), "it is the person's session now");
}

#[test]
fn a_login_session_without_a_link_and_with_nothing_written_is_removed() {
    let r = rig("login-unlinked", false, None);
    unlinked(&r, json!({}));
    r.dir.write("claude/projects/.DS_Store", "x");
    r.dir.write("claude/projects/w/another.jsonl", TYPED);
    login(&r, "acc-w").unwrap();
    assert_eq!(ran(&r, "rm"), 1, "{}", shown(&r));
    assert!(left(&r).is_empty());
}

#[test]
fn a_login_session_whose_transcript_nobody_can_name_is_not_even_stopped() {
    let r = rig("login-nameless", false, None);
    unlinked(&r, json!({"sessionId": null}));
    login(&r, "acc-w").unwrap();
    assert_eq!(ran(&r, "stop") + ran(&r, "rm"), 0, "{}", shown(&r));
    assert_eq!(left(&r)[0]["job"], JOB);
}

#[test]
fn a_login_session_that_went_on_under_a_new_id_is_someones() {
    let r = rig("login-cleared", false, None);
    let next = "0b1d36a0-4348-4ba6-ab58-96959399a894";
    r.dir.write("transcript.jsonl", UNTYPED);
    let link = r.dir.path("transcript.jsonl");
    r.dir
        .write(&format!("claude/projects/w/{next}.jsonl"), TYPED);
    unlinked(
        &r,
        json!({"state": "stopped", "needs": null, "linkScanPath": link, "resumeSessionId": next}),
    );
    login(&r, "acc-w").unwrap();
    assert_eq!(ran(&r, "stop") + ran(&r, "rm"), 0, "{}", shown(&r));
    assert!(left(&r).is_empty());
}

#[test]
fn a_login_session_whose_start_timed_out_is_found_by_the_name_it_was_given() {
    let late = Err(LaunchError::Timeout(60));
    let r = rig_starting("login-timed-out", false, None, late);
    r.dir.write("transcript.jsonl", UNTYPED);
    let state = r.dir.path(&format!("lanes/work/jobs/{JOB}/state.json"));
    std::fs::create_dir_all(state.parent().unwrap()).unwrap();
    let transcript = r.dir.path("transcript.jsonl");
    on_run(&r, move |_, command| {
        let mut argv = command.argv.iter();
        if argv.any(|a| a == "--name") {
            let name = argv.next().unwrap();
            assert!(name.starts_with("notchling-log-in-"), "{name}");
            let text = job_state(&transcript, "working", Some(NEEDS_PROMPT), name);
            std::fs::write(&state, text).unwrap();
        }
    });
    login(&r, "acc-w").unwrap();
    assert_eq!(ran(&r, "stop"), 1, "{}", shown(&r));
    assert_eq!(ran(&r, "rm"), 1, "{}", shown(&r));
    assert!(left(&r).is_empty());
}

#[test]
fn a_login_session_that_never_got_ready_stays_on_record_for_the_next_sweep() {
    let r = rig("login-not-ready", true, None);
    login(&r, "acc-w").unwrap();
    assert_eq!(ran(&r, "stop") + ran(&r, "rm"), 0, "{}", shown(&r));
    assert_eq!(left(&r).len(), 1);
    unprompted(&r, UNTYPED);
    r.logins.sweep();
    assert_eq!(ran(&r, "rm"), 1, "{}", shown(&r));
    assert!(left(&r).is_empty());
}

#[test]
fn log_in_again_opens_the_waiting_page_and_cancel_ends_it() {
    let r = rig("login-again", true, None);
    let cancel = json!({"account": "acc-w", "cancel": true});
    assert!(r.ops.call(&app(), ops::ACCOUNTS_LOGIN, &cancel).is_err());
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let (acting, tell) = (Arc::downgrade(&r.ops), seen.clone());
    *r.desk.at_page.lock().unwrap() = Some(Box::new(move || {
        let acting = acting.upgrade().unwrap();
        for args in [json!({"account": "acc-w"}), cancel] {
            let reply = acting.call(&app(), ops::ACCOUNTS_LOGIN, &args).unwrap();
            tell.lock().unwrap().push(reply["state"].clone());
        }
    }));
    login(&r, "acc-w").unwrap();
    assert_eq!(*seen.lock().unwrap(), ["sign_in", "sign_in"]);
    assert_eq!(r.desk.count("open"), 2);
    assert_eq!(r.desk.count("cancel"), 1);
}

#[test]
fn a_run_goes_on_when_the_main_login_is_lost_under_it() {
    let r = rig("login-main-lost", true, None);
    let holds = Arc::new(AtomicBool::new(true));
    let held = holds.clone();
    let holds_main = move |id: &str| id == "acc-main" && held.load(Ordering::SeqCst);
    r.ops
        .attach_main_holds(Arc::new(holds_main), Arc::new(|_| false));
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let again = |acting: std::sync::Weak<ActingOps>, seen: Arc<Mutex<Vec<Value>>>| {
        move || {
            let args = json!({"account": "acc-main"});
            let acting = acting.upgrade().unwrap();
            let reply = acting.call(&app(), ops::ACCOUNTS_LOGIN, &args).unwrap();
            seen.lock().unwrap().push(reply["state"].clone());
        }
    };
    let working = again(Arc::downgrade(&r.ops), seen.clone());
    on_run(&r, move |_, command| {
        if command.argv.iter().any(|a| a == "--name") {
            holds.store(false, Ordering::SeqCst);
            working();
        }
    });
    let page = again(Arc::downgrade(&r.ops), seen.clone());
    *r.desk.at_page.lock().unwrap() = Some(Box::new(page));
    login(&r, "acc-main").unwrap();
    assert_eq!(*seen.lock().unwrap(), ["working", "sign_in"]);
    assert_eq!(r.desk.count("open"), 2, "the waiting page opens again");
    assert!(login(&r, "acc-main").is_err(), "a new run is refused");
}

#[test]
fn an_account_in_main_and_a_lane_is_looked_at_in_both() {
    for (good, first, signed_in) in [
        ("main", vec![None, Some("work".to_string())], "work"),
        ("work", vec![None], "main"),
    ] {
        let r = rig(&format!("login-both-{good}"), true, None);
        r.ops
            .attach_main_holds(Arc::new(|id| id == "acc-w"), Arc::new(|_| false));
        *r.desk.good.lock().unwrap() = Some(good.to_string());
        let reply = login(&r, "acc-w").unwrap();
        let checked = r.desk.checked.lock().unwrap().clone();
        assert_eq!(checked[..first.len()], first, "{good}");
        assert_eq!(reply["lane"].as_str().unwrap_or("main"), signed_in);
        let own = r.dir.path("data").join("login-sessions").join(signed_in);
        assert_eq!(reply["folder"], json!(own));
    }
}

#[test]
fn a_lane_is_looked_at_before_a_main_login_claude_code_emptied() {
    let r = rig("login-main-emptied", true, None);
    let both = |id: &str| id == "acc-w";
    r.ops.attach_main_holds(Arc::new(both), Arc::new(both));
    let reply = login(&r, "acc-w").unwrap();
    let checked = r.desk.checked.lock().unwrap().clone();
    assert_eq!(checked.first(), Some(&Some("work".to_string())));
    assert_eq!(reply["lane"], "work", "{reply}");
}
