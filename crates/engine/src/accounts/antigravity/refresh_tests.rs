use super::*;
use crate::accounts::antigravity::login::{decode_keyring, fake_login};
use crate::accounts::antigravity::store::{LIVE_ACCOUNT, LIVE_SERVICE, SERVICE};
use crate::accounts::antigravity::store_tests::Rig;
use crate::accounts::procs::{FakeApps, FakeProcs};
use crate::providers::AccountProvider;
use std::os::unix::fs::PermissionsExt;
use std::sync::Mutex as StdMutex;

const PS: &str = "/bin/ps -axo pid=,etime=,command=";

const USAGE: &str = r#"{"status":"SUCCESS","num_turns":0,"conversation_id":"","usage":{"total_tokens":0},"command":{"name":"usage","data":{"groups":[{"display_name":"Gemini","buckets":[{"window":"weekly","remaining_fraction":0.4,"reset_time":"2099-01-01T00:00:00Z"}]}]}}}"#;

type Handler = Box<dyn Fn(&AgyJob, &AtomicBool) -> AgyOutput + Send + Sync>;

struct Seen {
    args: Vec<String>,
    env: Vec<(String, String)>,
    cwd: PathBuf,
    program: PathBuf,
    limit: Duration,
}

struct FakeAgy {
    version: String,
    handler: StdMutex<Handler>,
    bare: StdMutex<Handler>,
    seen: StdMutex<Vec<Seen>>,
}

impl FakeAgy {
    fn new(version: &str, handler: Handler) -> Arc<FakeAgy> {
        Arc::new(FakeAgy {
            version: version.to_string(),
            handler: StdMutex::new(handler),
            bare: StdMutex::new(Box::new(|_, _| signed_out())),
            seen: StdMutex::new(vec![]),
        })
    }

    fn runs(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

impl AgyRunner for FakeAgy {
    fn run(&self, job: &AgyJob, cancel: &AtomicBool) -> AgyOutput {
        self.seen.lock().unwrap().push(Seen {
            args: job.args.clone(),
            env: job.env.clone(),
            cwd: job.cwd.clone(),
            program: job.program.clone(),
            limit: job.limit,
        });
        if job.args == ["--version"] {
            return AgyOutput {
                exit: Some(0),
                stdout: format!("{}\n", self.version).into_bytes(),
                ..AgyOutput::default()
            };
        }
        if !token_path(job).exists() {
            return (self.bare.lock().unwrap())(job, cancel);
        }
        (self.handler.lock().unwrap())(job, cancel)
    }
}

fn signed_out() -> AgyOutput {
    AgyOutput {
        exit: Some(1),
        stderr: b"AGY_ERROR: {\"status\":\"UNAUTHENTICATED\",\"code\":\"not logged in\"}\n"
            .to_vec(),
        ..AgyOutput::default()
    }
}

fn ok(body: &str) -> AgyOutput {
    AgyOutput {
        exit: Some(0),
        stdout: body.as_bytes().to_vec(),
        ..AgyOutput::default()
    }
}

fn home_of(job: &AgyJob) -> PathBuf {
    PathBuf::from(&job.env.iter().find(|(k, _)| k == "HOME").unwrap().1)
}

fn token_path(job: &AgyJob) -> PathBuf {
    home_of(job).join(".gemini/antigravity-cli/antigravity-oauth-token")
}

fn with_refresh_token(login: &str, refresh: &str) -> String {
    let mut json: Value = serde_json::from_str(login).unwrap();
    json["token"]["refresh_token"] = json!(refresh);
    json.to_string()
}

fn a_login() -> String {
    with_refresh_token(&fake_login("1", "a@example.com", "ta"), "ra")
}

fn b_login() -> String {
    with_refresh_token(&fake_login("2", "b@example.com", "tb"), "rb-old")
}

fn setup(tag: &str, agy: &Arc<FakeAgy>) -> Rig {
    let bin = std::env::temp_dir().join("agy-bin-for-tests");
    let mut rig = Rig::with_procs(
        tag,
        FakeProcs::new().binary("agy", &bin).answer(PS, ""),
        FakeApps::new(),
    );
    rig.store.set_refresh(
        agy.clone(),
        Arc::new(|name| (name == "LANG").then(|| "C".to_string())),
    );
    rig.set_live(&b_login());
    rig.store.sync(false);
    rig.set_live(&a_login());
    rig.store.sync(false);
    rig.at(300.0);
    rig
}

fn working(version: &str) -> Arc<FakeAgy> {
    FakeAgy::new(version, Box::new(|_, _| ok(USAGE)))
}

fn saved(rig: &Rig, id: &str) -> Option<String> {
    rig.keychain.get(SERVICE, id)
}

fn live(rig: &Rig) -> Option<String> {
    rig.keychain
        .get(LIVE_SERVICE, LIVE_ACCOUNT)
        .and_then(|v| decode_keyring(&v))
}

fn private_folders(rig: &Rig) -> usize {
    std::fs::read_dir(
        rig.root
            .join(crate::accounts::antigravity::scoped_home::FOLDER),
    )
    .map(|d| d.count())
    .unwrap_or(0)
}

fn code(result: Result<RefreshDone, RefreshFailure>) -> &'static str {
    result.expect_err("a refusal").code
}

#[test]
fn an_inactive_account_gets_its_limits_through_agy() {
    let agy = working("1.5.13");
    let rig = setup("ok", &agy);
    let done = rig.store.refresh_inactive("2").unwrap();
    assert_eq!(done.source, "cli");
    assert_eq!(done.fetched, 300.0);
    let report = rig.store.usage_report("2").unwrap();
    assert_eq!(report.bars().len(), 1);
    assert_eq!(report.bars()[0].percent, 60.0);
    assert_eq!(done.trace["agy_version"], "1.5.13");
    assert_eq!(done.trace["form"], "print");
    assert_eq!(done.trace["identity_ok"], true);
    assert_eq!(done.trace["live_unchanged"], true);
    assert_eq!(done.trace["refresh_token_changed"], false);
    assert_eq!(done.trace["token_files"].as_array().unwrap().len(), 2);
    assert_eq!(saved(&rig, "2").as_deref(), Some(b_login().as_str()));
    assert_eq!(live(&rig).as_deref(), Some(a_login().as_str()));
    assert_eq!(private_folders(&rig), 0);
    assert!(!done.trace.to_string().contains("rb-old"));
}

#[test]
fn a_new_agy_uses_the_usage_subcommand() {
    let agy = working("1.5.22");
    let rig = setup("sub", &agy);
    let done = rig.store.refresh_inactive("2").unwrap();
    assert_eq!(done.trace["form"], "usage");
    let seen = agy.seen.lock().unwrap();
    assert_eq!(seen[2].args, ["usage", "--output-format", "json"]);
}

#[test]
fn an_old_agy_is_refused_and_a_new_form_is_never_guessed() {
    let agy = working("1.0.9");
    let rig = setup("old", &agy);
    assert_eq!(code(rig.store.refresh_inactive("2")), "agy_too_old");
    assert_eq!(agy.runs(), 1);
    assert_eq!(private_folders(&rig), 0);
}

#[test]
fn agy_runs_in_a_private_home_with_a_private_login_and_a_clean_environment() {
    let seen_modes = Arc::new(StdMutex::new(vec![]));
    let sink = seen_modes.clone();
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |job, _| {
            let token = token_path(job);
            let mode = std::fs::metadata(&token).unwrap().permissions().mode() & 0o777;
            let text = std::fs::read_to_string(&token).unwrap();
            sink.lock().unwrap().push((mode, text));
            ok(USAGE)
        }),
    );
    let rig = setup("env", &agy);
    rig.store.refresh_inactive("2").unwrap();
    assert_eq!(*seen_modes.lock().unwrap(), vec![(0o600, b_login())]);
    let seen = agy.seen.lock().unwrap();
    for run in seen.iter() {
        let get = |k: &str| run.env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        let home = get("HOME").unwrap();
        assert!(home.starts_with(rig.root.to_str().unwrap()));
        assert!(home.contains("agy-refresh"));
        assert_eq!(get("SSH_TTY").as_deref(), Some("notchling-refresh"));
        assert_eq!(get("LANG").as_deref(), Some("C"));
        assert!(get("GEMINI_API_KEY").is_none());
        assert!(run.cwd.starts_with(rig.root.join("agy-refresh")));
        assert_eq!(run.program, std::env::temp_dir().join("agy-bin-for-tests"));
    }
    let print = &seen[2].args;
    assert!(print.contains(&"--sandbox".to_string()));
}

#[test]
fn a_rotated_refresh_token_is_written_back_once() {
    let rotated = with_refresh_token(&fake_login("2", "b@example.com", "tb2"), "rb-new");
    let text = rotated.clone();
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |job, _| {
            std::fs::write(token_path(job), &text).unwrap();
            ok(USAGE)
        }),
    );
    let rig = setup("rotated", &agy);
    let done = rig.store.refresh_inactive("2").unwrap();
    assert_eq!(saved(&rig, "2").as_deref(), Some(rotated.as_str()));
    assert_eq!(done.trace["refresh_token_changed"], true);
    assert_eq!(done.trace["rotation_saved"], true);
    assert_eq!(live(&rig).as_deref(), Some(a_login().as_str()));
}

#[test]
fn a_new_access_token_alone_is_not_written_back() {
    let renewed = with_refresh_token(&fake_login("2", "b@example.com", "tb-renewed"), "rb-old");
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |job, _| {
            std::fs::write(token_path(job), &renewed).unwrap();
            ok(USAGE)
        }),
    );
    let rig = setup("access", &agy);
    let done = rig.store.refresh_inactive("2").unwrap();
    assert_eq!(done.trace["access_token_changed"], true);
    assert_eq!(done.trace["rotation_saved"], false);
    assert_eq!(saved(&rig, "2").as_deref(), Some(b_login().as_str()));
}

#[test]
fn a_rotation_is_dropped_when_the_saved_copy_changed_during_the_run() {
    let rotated = with_refresh_token(&fake_login("2", "b@example.com", "tb2"), "rb-new");
    let keychain: Arc<StdMutex<Option<Arc<crate::accounts::generic_password::FakeKeychain>>>> =
        Arc::new(StdMutex::new(None));
    let handle = keychain.clone();
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |job, _| {
            std::fs::write(token_path(job), &rotated).unwrap();
            let kc = handle.lock().unwrap().clone().unwrap();
            let newer = with_refresh_token(&fake_login("2", "b@example.com", "tb3"), "rb-newer");
            crate::accounts::generic_password::Keychain::write(kc.as_ref(), SERVICE, "2", &newer)
                .unwrap();
            ok(USAGE)
        }),
    );
    let rig = setup("cas", &agy);
    *keychain.lock().unwrap() = Some(rig.keychain.clone());
    let done = rig.store.refresh_inactive("2").unwrap();
    assert_eq!(done.trace["refresh_token_changed"], true);
    assert_eq!(done.trace["rotation_saved"], false);
    assert!(saved(&rig, "2").unwrap().contains("rb-newer"));
}

#[test]
fn a_login_for_another_account_is_never_stored() {
    let other = with_refresh_token(&fake_login("9", "x@example.com", "tx"), "rx");
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |job, _| {
            std::fs::write(token_path(job), &other).unwrap();
            ok(USAGE)
        }),
    );
    let rig = setup("wrong", &agy);
    let failure = rig.store.refresh_inactive("2").unwrap_err();
    assert_eq!(failure.code, "wrong_account");
    assert_eq!(failure.trace["identity_ok"], false);
    assert_eq!(saved(&rig, "2").as_deref(), Some(b_login().as_str()));
    assert!(rig.store.usage_report("2").is_none());
    assert_eq!(private_folders(&rig), 0);
}

#[test]
fn a_started_turn_stops_refresh_until_restart() {
    let body = USAGE.replace("\"num_turns\":0", "\"num_turns\":1");
    let agy = FakeAgy::new("1.5.13", Box::new(move |_, _| ok(&body)));
    let rig = setup("turn", &agy);
    assert_eq!(code(rig.store.refresh_inactive("2")), "turn_started");
    rig.at(1000.0);
    assert_eq!(rig.store.refresh_check("2"), Err("turn_started"));
    assert_eq!(agy.runs(), 3);
    assert!(rig.store.usage_report("2").is_none());
}

#[test]
fn the_active_account_is_never_refreshed() {
    let agy = working("1.5.13");
    let rig = setup("active", &agy);
    assert_eq!(code(rig.store.refresh_inactive("1")), "active");
    assert_eq!(rig.store.refresh_check("1"), Err("active"));
    assert_eq!(code(rig.store.refresh_inactive("nobody")), "no_account");
    assert_eq!(agy.runs(), 0);
}

#[test]
fn the_same_person_under_another_id_is_in_use() {
    let agy = working("1.5.13");
    let rig = setup("sameemail", &agy);
    rig.set_live(&b_login());
    rig.store.sync(false);
    let twin = with_refresh_token(&fake_login("22", "B@example.com", "tw"), "rw");
    rig.set_live(&twin);
    rig.store.sync(false);
    assert_eq!(rig.store.state().active_id.as_deref(), Some("22"));
    assert_eq!(code(rig.store.refresh_inactive("2")), "in_use");
    assert_eq!(agy.runs(), 0);
}

#[test]
fn an_agy_that_started_while_the_account_was_active_blocks_it() {
    let agy = working("1.5.13");
    let blocked = FakeProcs::new()
        .binary("agy", &std::env::temp_dir().join("agy-bin-for-tests"))
        .answer(PS, "  101 02:00:00 /Users/me/.local/bin/agy -p hi\n");
    let mut rig = Rig::with_procs("inuse3", blocked, FakeApps::new());
    rig.store.set_refresh(agy.clone(), Arc::new(|_| None));
    rig.set_live(&b_login());
    rig.store.sync(false);
    rig.set_live(&a_login());
    rig.store.sync(false);
    rig.at(300.0);
    assert_eq!(code(rig.store.refresh_inactive("2")), "in_use");
    assert_eq!(agy.runs(), 0);
}

#[test]
fn an_agy_started_after_the_account_left_does_not_block_it() {
    let agy = working("1.5.13");
    let procs = FakeProcs::new()
        .binary("agy", &std::env::temp_dir().join("agy-bin-for-tests"))
        .answer(
            PS,
            "  102 00:05 /Users/me/.local/bin/agy chat\n  103 00:01 /usr/bin/other\n",
        );
    let mut rig = Rig::with_procs("started-after", procs, FakeApps::new());
    rig.store.set_refresh(agy.clone(), Arc::new(|_| None));
    rig.set_live(&b_login());
    rig.store.sync(false);
    rig.set_live(&a_login());
    rig.store.sync(false);
    rig.at(300.0);
    assert!(rig.store.refresh_inactive("2").is_ok());
}

#[test]
fn an_account_with_no_known_leave_time_is_blocked_by_any_agy_and_by_a_failed_ps() {
    let agy = working("1.5.13");
    let bin = std::env::temp_dir().join("agy-bin-for-tests");
    for (tag, ps) in [("anyagy", Some("  104 00:05 /x/agy\n")), ("nops", None)] {
        let mut procs = FakeProcs::new().binary("agy", &bin);
        if let Some(text) = ps {
            procs = procs.answer(PS, text);
        }
        let mut rig = Rig::with_procs(tag, procs, FakeApps::new());
        rig.store.set_refresh(agy.clone(), Arc::new(|_| None));
        rig.set_live(&b_login());
        rig.store.sync(false);
        rig.set_live(&a_login());
        rig.store.sync(false);
        rig.at(300.0);
        lock(&rig.store.inner).left_at.clear();
        let left_known = rig.store.refresh_check("2");
        assert_eq!(left_known, Err("in_use"), "{tag}");
    }
}

#[test]
fn a_missing_agy_is_told_before_anything_is_staged() {
    let agy = working("1.5.13");
    let mut rig = Rig::with_procs("noagy", FakeProcs::new().answer(PS, ""), FakeApps::new());
    rig.store.set_refresh(agy.clone(), Arc::new(|_| None));
    rig.set_live(&b_login());
    rig.store.sync(false);
    rig.set_live(&a_login());
    rig.store.sync(false);
    rig.at(300.0);
    assert_eq!(code(rig.store.refresh_inactive("2")), "no_agy");
    assert_eq!(private_folders(&rig), 0);
    assert_eq!(agy.runs(), 0);
}

#[test]
fn an_account_can_be_refreshed_once_a_minute() {
    let agy = working("1.5.13");
    let rig = setup("cooldown", &agy);
    rig.store.refresh_inactive("2").unwrap();
    rig.at(330.0);
    assert_eq!(code(rig.store.refresh_inactive("2")), "cooldown");
    assert_eq!(rig.store.refresh_check("2"), Err("cooldown"));
    rig.at(361.0);
    assert!(rig.store.refresh_inactive("2").is_ok());
}

#[test]
fn a_failure_still_counts_for_the_cooldown_and_leaves_no_folder() {
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(|_, _| AgyOutput {
            exit: Some(1),
            stderr:
                b"AGY_ERROR: {\"status\":\"ERROR\",\"code\":\"authentication failed or timed out\"}"
                    .to_vec(),
            ..AgyOutput::default()
        }),
    );
    let rig = setup("signin", &agy);
    assert_eq!(code(rig.store.refresh_inactive("2")), "sign_in");
    assert_eq!(code(rig.store.refresh_inactive("2")), "cooldown");
    assert_eq!(private_folders(&rig), 0);
    assert_eq!(saved(&rig, "2").as_deref(), Some(b_login().as_str()));
}

#[test]
fn a_timeout_is_reported_and_cleaned_up() {
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(|_, _| AgyOutput {
            timed_out: true,
            ..AgyOutput::default()
        }),
    );
    let rig = setup("timeout", &agy);
    assert_eq!(code(rig.store.refresh_inactive("2")), "timeout");
    assert_eq!(private_folders(&rig), 0);
}

#[test]
fn a_call_to_the_browser_means_the_login_was_not_accepted() {
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(|job, _| {
            let root = job.cwd.parent().unwrap();
            std::fs::write(root.join("browser-called"), "called").unwrap();
            ok(USAGE)
        }),
    );
    let rig = setup("browser", &agy);
    assert_eq!(code(rig.store.refresh_inactive("2")), "sign_in");
    assert!(rig.store.usage_report("2").is_none());
}

#[test]
fn only_one_refresh_runs_at_a_time() {
    let gate = Arc::new((StdMutex::new(false), std::sync::Condvar::new()));
    let hold = gate.clone();
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |_, _| {
            let (flag, cv) = &*hold;
            let mut open = flag.lock().unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while !*open && Instant::now() < deadline {
                open = cv.wait_timeout(open, Duration::from_millis(50)).unwrap().0;
            }
            ok(USAGE)
        }),
    );
    let rig = Arc::new(setup("one", &agy));
    let first = {
        let rig = rig.clone();
        std::thread::spawn(move || rig.store.refresh_inactive("2").is_ok())
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while agy.runs() < 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(code(rig.store.refresh_inactive("2")), "busy");
    assert_eq!(rig.store.refresh_check("2"), Err("busy"));
    {
        let (flag, cv) = &*gate;
        *flag.lock().unwrap() = true;
        cv.notify_all();
    }
    assert!(first.join().unwrap());
    assert_eq!(private_folders(&rig), 0);
}

#[test]
fn a_switch_during_a_refresh_stops_it_before_the_login_changes() {
    let seen_live = Arc::new(StdMutex::new(vec![]));
    let sink = seen_live.clone();
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |_, cancel| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !cancel.load(Ordering::SeqCst) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            sink.lock().unwrap().push(cancel.load(Ordering::SeqCst));
            AgyOutput {
                cancelled: cancel.load(Ordering::SeqCst),
                ..AgyOutput::default()
            }
        }),
    );
    let rig = Arc::new(setup("switch", &agy));
    let refresher = {
        let rig = rig.clone();
        std::thread::spawn(move || rig.store.refresh_inactive("2"))
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while agy.runs() < 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    rig.store.switch_to("2").unwrap();
    let failure = refresher.join().unwrap().unwrap_err();
    assert_eq!(failure.code, "cancelled");
    assert_eq!(*seen_live.lock().unwrap(), vec![true]);
    assert_eq!(rig.store.state().active_id.as_deref(), Some("2"));
    assert_eq!(live(&rig).as_deref(), Some(b_login().as_str()));
    assert_eq!(private_folders(&rig), 0);
}

#[test]
fn an_auto_switch_waits_for_a_refresh_to_stop() {
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(|_, cancel| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !cancel.load(Ordering::SeqCst) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            AgyOutput {
                cancelled: true,
                ..AgyOutput::default()
            }
        }),
    );
    let rig = Arc::new(setup("autoswitch", &agy));
    let refresher = {
        let rig = rig.clone();
        std::thread::spawn(move || rig.store.refresh_inactive("2"))
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while agy.runs() < 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    rig.store.stop_refresh_and_wait();
    assert_eq!(refresher.join().unwrap().unwrap_err().code, "cancelled");
}

#[test]
fn removing_the_account_during_a_refresh_stops_it() {
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(|_, cancel| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !cancel.load(Ordering::SeqCst) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            AgyOutput {
                cancelled: cancel.load(Ordering::SeqCst),
                ..AgyOutput::default()
            }
        }),
    );
    let rig = Arc::new(setup("remove", &agy));
    let refresher = {
        let rig = rig.clone();
        std::thread::spawn(move || rig.store.refresh_inactive("2"))
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while agy.runs() < 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    rig.store.remove("2").unwrap();
    assert_eq!(refresher.join().unwrap().unwrap_err().code, "cancelled");
    assert!(saved(&rig, "2").is_none());
}

#[test]
fn the_left_at_time_is_set_when_an_account_stops_being_active() {
    let mut inner = Inner::default();
    inner.set_active(Some("a".to_string()), 10.0);
    inner.set_active(Some("a".to_string()), 20.0);
    assert!(inner.left_at.is_empty());
    inner.set_active(Some("b".to_string()), 30.0);
    assert_eq!(inner.left_at.get("a"), Some(&30.0));
    inner.set_active(None, 40.0);
    assert_eq!(inner.left_at.get("b"), Some(&40.0));
}

#[test]
fn ps_lines_give_agy_start_times() {
    let ps =
        "  11 00:05 /usr/local/bin/agy -p x\n 12 1-02:00:00 agy\n 13 00:09 /bin/agyx\n 14 03:00 /bin/zsh\n";
    let mut started = agy_started(ps, 100_000.0);
    started.sort_by(f64::total_cmp);
    assert_eq!(started, vec![100_000.0 - 93_600.0, 100_000.0 - 5.0]);
    assert_eq!(parse_etime("1:02:03"), Some(3723.0));
    assert_eq!(parse_etime("nope"), None);
}

fn no_secret_in(trace: &serde_json::Value, rig: &Rig) {
    let text = trace.to_string();
    let root = rig.root.to_string_lossy().to_string();
    for needle in [
        "rb-old",
        "rb-new",
        "rb-newer",
        "tb2",
        "tx",
        "rx",
        "example.com",
        "@",
        "/tmp",
        "/Users",
        root.as_str(),
    ] {
        assert!(!text.contains(needle), "{needle} in {text}");
    }
}

const TRACE_KEYS: [&str; 19] = [
    "access_token_changed",
    "agy_version",
    "cleanup_retried",
    "conversation_empty",
    "detail",
    "error",
    "exit",
    "expiry_changed",
    "form",
    "identity_ok",
    "isolation",
    "left_behind",
    "live_unchanged",
    "millis",
    "refresh_token_changed",
    "rotation_saved",
    "token_files",
    "tokens",
    "turns",
];

fn keys_of(trace: &serde_json::Value) -> Vec<String> {
    let mut keys: Vec<String> = trace.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    keys
}

#[test]
fn a_done_trace_answers_the_rotation_question_without_a_secret() {
    let rotated = with_refresh_token(&fake_login("2", "b@example.com", "tb2"), "rb-new");
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |job, _| {
            std::fs::write(token_path(job), &rotated).unwrap();
            ok(USAGE)
        }),
    );
    let rig = setup("trace-done", &agy);
    let done = rig.store.refresh_inactive("2").unwrap();
    assert_eq!(keys_of(&done.trace), TRACE_KEYS);
    assert_eq!(done.trace["refresh_token_changed"], true);
    assert_eq!(done.trace["rotation_saved"], true);
    assert_eq!(done.trace["agy_version"], "1.5.13");
    assert_eq!(done.trace["error"], serde_json::Value::Null);
    assert_eq!(done.trace["detail"], serde_json::Value::Null);
    assert!(done.trace["millis"].is_u64());
    no_secret_in(&done.trace, &rig);
}

#[test]
fn a_failed_trace_names_the_code_and_holds_no_secret() {
    let other = with_refresh_token(&fake_login("9", "x@example.com", "tx"), "rx");
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |job, _| {
            std::fs::write(token_path(job), &other).unwrap();
            ok(USAGE)
        }),
    );
    let rig = setup("trace-failed", &agy);
    let failure = rig.store.refresh_inactive("2").unwrap_err();
    assert_eq!(keys_of(&failure.trace), TRACE_KEYS);
    assert_eq!(failure.trace["error"], "wrong_account");
    assert_eq!(failure.trace["rotation_saved"], false);
    assert_eq!(failure.trace["agy_version"], "1.5.13");
    no_secret_in(&failure.trace, &rig);
}

#[test]
fn a_not_eligible_trace_carries_the_agy_line_without_a_secret() {
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(|job, _| {
            let stderr = format!(
                "starting\nerror: a@example.com is not eligible, see {} ya29.a0AfH6SMBxxxxxxxxxxxxxxxxxxxx\n",
                home_of(job).display()
            );
            AgyOutput {
                exit: Some(1),
                stderr: stderr.into_bytes(),
                ..AgyOutput::default()
            }
        }),
    );
    let rig = setup("trace-detail", &agy);
    let failure = rig.store.refresh_inactive("2").unwrap_err();
    assert_eq!(failure.trace["error"], "not_eligible");
    assert_eq!(
        failure.trace["detail"],
        "error: <email> is not eligible, see <path> <redacted>"
    );
    no_secret_in(&failure.trace, &rig);
}

#[test]
fn a_refusal_before_the_run_still_carries_a_trace_with_its_code() {
    let agy = working("1.5.13");
    let rig = setup("trace-refused", &agy);
    let failure = rig.store.refresh_inactive("77").unwrap_err();
    assert_eq!(keys_of(&failure.trace), TRACE_KEYS);
    assert_eq!(failure.trace["error"], failure.code);
}

#[path = "refresh_safety_tests.rs"]
mod safety;

#[test]
fn an_open_app_blocks_the_limits_check_only_while_it_is_on_that_login() {
    let ls = "/Applications/Antigravity.app/bin/language_server_macos_arm --csrf_token tok_1";
    let procs = FakeProcs::new()
        .binary("agy", &std::env::temp_dir().join("agy-bin-for-tests"))
        .answer(PS, &format!("  6161 00:05 {ls}\n"))
        .answer(
            "/usr/sbin/lsof -nP -a -p 6161 -iTCP -sTCP:LISTEN",
            "TCP 127.0.0.1:5002 (LISTEN)",
        )
        .answer("/bin/ps -o command= -p 6161", ls);
    let apps = FakeApps::new().running(crate::accounts::antigravity::store::BUNDLE_IDS[0]);
    let mut rig = Rig::with_procs("app-open", procs, apps);
    rig.store.set_refresh(working("1.5.13"), Arc::new(|_| None));
    rig.set_live(&b_login());
    rig.store.sync(false);
    rig.set_live(&a_login());
    rig.store.sync(false);
    rig.at(300.0);
    rig.http
        .ok(200, r#"{"userStatus":{"email":"a@example.com"}}"#);
    assert_eq!(rig.store.refresh_check("2"), Ok(()));
    rig.http
        .ok(200, r#"{"userStatus":{"email":"b@example.com"}}"#);
    assert_eq!(rig.store.refresh_check("2"), Err("in_use"));
}

#[test]
fn a_keychain_error_never_promotes_a_stale_token_file_beside_a_keychain_login() {
    let rig = Rig::new("stale-file", FakeApps::new());
    rig.set_live(&b_login());
    rig.store.sync(false);
    rig.set_live(&a_login());
    rig.store.sync(false);
    assert_eq!(rig.store.state().active_id.as_deref(), Some("1"));
    let file = rig.root.join("gemini/jetski-standalone-oauth-token");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let stale = with_refresh_token(&fake_login("2", "b@example.com", "tb"), "rb-stale");
    std::fs::write(&file, &stale).unwrap();
    rig.keychain.fail_reads(true);
    rig.store.sync(false);
    rig.keychain.fail_reads(false);
    assert_eq!(rig.store.state().active_id.as_deref(), Some("1"));
    assert_eq!(
        rig.keychain.get(SERVICE, "2").as_deref(),
        Some(b_login().as_str())
    );
}
