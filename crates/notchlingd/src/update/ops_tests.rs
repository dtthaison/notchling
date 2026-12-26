use super::*;
use notchling_engine::app_update::download::zip_name;
use notchling_engine::app_update::sums;
use notchling_engine::app_update::{SwapHost, SwapPlan};
use notchling_engine::machines::runner::CommandResult;
use notchling_local_api::ClientKind;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

const FROM: &str = "2.9.0";
const TO: &str = "2.10.0";
const APP_PID: u32 = 4242;

#[test]
fn the_bundle_is_the_app_folder_above_the_binary() {
    let app = std::env::temp_dir().join("Notchling.app");
    let exe = app.join("Contents").join("MacOS").join("notchling");
    assert_eq!(bundle_of(&exe), Some(app));
}

#[test]
fn a_binary_outside_an_app_has_no_bundle() {
    let exe = std::env::temp_dir().join("target").join("notchling");
    assert_eq!(bundle_of(&exe), None);
}

#[test]
fn only_a_higher_version_is_newer() {
    assert!(newer("2.10.0", "2.9.0"));
    assert!(!newer("2.9.0", "2.9.0"));
    assert!(!newer("2.8.1", "2.9.0"));
}

fn scratch() -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let leaf = format!("nl-update-ops-{}-{n}", std::process::id());
    let dir = std::env::temp_dir().join(leaf);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn manifest() -> String {
    let sha = "a".repeat(64);
    let file = format!("{{\"sha256\": \"{sha}\", \"size\": 1}}");
    let files = format!("{{\"notchling-linux-x86_64\": {file}}}");
    format!("{{\"build\": \"0123456789ab\", \"files\": {files}}}")
}

struct Release(BTreeMap<String, Vec<u8>>);

fn teamed() -> String {
    let plain = manifest();
    let head = plain.strip_suffix('}').unwrap();
    format!("{head}, \"team\": \"{TEAM}\"}}")
}

const TEAM: &str = "RELEASE123";

impl Release {
    fn new() -> Release {
        Release::with(manifest())
    }

    fn with(manifest: String) -> Release {
        let zip = b"zip bytes".to_vec();
        let m = sums::sha256_bytes(manifest.as_bytes());
        let z = sums::sha256_bytes(&zip);
        let sums = format!("{m}  manifest.json\n{z}  {}\n", zip_name(TO));
        let item = format!("<sparkle:shortVersionString>{TO}</sparkle:shortVersionString>");
        let feed = format!("<rss><item>{item}</item></rss>");
        let mut files = BTreeMap::new();
        files.insert("manifest.json".to_string(), manifest.into_bytes());
        files.insert(zip_name(TO), zip);
        files.insert("SHA256SUMS".to_string(), sums.into_bytes());
        files.insert("appcast.xml".to_string(), feed.into_bytes());
        Release(files)
    }
}

impl ReleaseDownloads for Release {
    fn fetch(&self, url: &str, dest: &Path, _max_bytes: u64) -> Result<(), String> {
        let name = url.rsplit('/').next().unwrap_or_default();
        let bytes = self.0.get(name).ok_or("404")?;
        std::fs::write(dest, bytes).map_err(|e| e.to_string())
    }
}

struct FakeUnzip;

impl Unzip for FakeUnzip {
    fn unzip(&self, _zip: &Path, into: &Path) -> Result<(), String> {
        let contents = into.join("Notchling.app").join("Contents");
        std::fs::create_dir_all(&contents).map_err(|e| e.to_string())?;
        let key = "<key>CFBundleShortVersionString</key>";
        let plist = format!("<plist><dict>\n{key}<string>{TO}</string>\n</dict></plist>");
        std::fs::write(contents.join("Info.plist"), plist).map_err(|e| e.to_string())
    }
}

struct Unsigned;

const STARTED: &str = "Fri Dec 18 10:00:00 2026";

impl Runner for Unsigned {
    fn run(&self, call: &Call) -> CommandResult {
        if call.argv.iter().any(|a| a == "lstart=") {
            return CommandResult::ok(&format!("{STARTED}\n"));
        }
        CommandResult::new(1, "", "")
    }
}

fn app_caller() -> Caller {
    Caller {
        tier: Tier::App,
        client: ClientKind::App,
        peer: None,
        pid: Some(APP_PID),
    }
}

struct Rig {
    root: PathBuf,
    group: Shared,
    launched: Arc<Mutex<Vec<PathBuf>>>,
}

fn rig() -> Rig {
    rig_with(Arc::new(|| Ok(0)))
}

fn rig_with(held: Held) -> Rig {
    rig_of(held, Release::new())
}

fn rig_of(held: Held, release: Release) -> Rig {
    let root = scratch();
    let installed = root.join("Applications").join("Notchling.app");
    std::fs::create_dir_all(&installed).unwrap();
    let launched: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let seen = launched.clone();
    let launch: Launch = Arc::new(move |plan: &Path| {
        seen.lock().unwrap().push(plan.to_path_buf());
        Ok(())
    });
    let ops = UpdateOps::new(
        root.join("updates"),
        FROM.to_string(),
        Some(installed),
        Arc::new(release),
        Arc::new(FakeUnzip),
        Arc::new(Unsigned),
        held,
        launch,
    );
    Rig {
        root,
        group: Shared(Arc::new(ops)),
        launched,
    }
}

fn launched_plan(rig: &Rig) -> Option<PathBuf> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Some(plan) = rig.launched.lock().unwrap().first().cloned() {
            return Some(plan);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

struct NeverAnswers(RefCell<BTreeSet<PathBuf>>);

impl SwapHost for NeverAnswers {
    fn run(&self, _argv: &[String]) -> Result<(), String> {
        Ok(())
    }

    fn redeem(&self, _token: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn verify(&self, _plan: &SwapPlan) -> Result<(), String> {
        Ok(())
    }

    fn quiet(&self) -> Result<(), String> {
        Ok(())
    }

    fn stop_app(&self) -> Result<(), String> {
        Ok(())
    }

    fn stop_daemon(&self) -> Result<(), String> {
        Ok(())
    }

    fn stop_new(&self, _installed: &Path) -> Result<(), String> {
        Ok(())
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), String> {
        let mut paths = self.0.borrow_mut();
        if !paths.remove(from) {
            return Err("missing".into());
        }
        paths.insert(to.to_path_buf());
        Ok(())
    }

    fn exists(&self, path: &Path) -> bool {
        self.0.borrow().contains(path)
    }

    fn daemon_answers(&self, _within: Duration) -> bool {
        false
    }

    fn remove(&self, path: &Path) -> Result<(), String> {
        self.0.borrow_mut().remove(path);
        Ok(())
    }
}

fn call(rig: &Rig, op: &str, args: Value) -> Result<Value, ApiError> {
    rig.group.call(&app_caller(), op, &args)
}

#[test]
fn ready_then_install_writes_a_plan_that_stops_only_this_app_and_daemon() {
    let rig = rig();
    let got = call(&rig, ops::UPDATE_DOWNLOAD, json!({"wait": true}));
    let status = got.unwrap();
    assert_eq!(status["phase"]["state"], "ready", "{status}");
    assert_eq!(status["phase"]["version"], TO, "{status}");
    let reply = call(&rig, ops::UPDATE_INSTALL, json!({}));
    assert_eq!(reply.unwrap()["state"], "installing");
    let file = launched_plan(&rig).expect("the helper was launched");
    assert_eq!(file, rig.root.join("updates").join(TO).join("plan.json"));
    let text = std::fs::read_to_string(&file).unwrap();
    let plan: SwapPlan = serde_json::from_str(&text).unwrap();
    assert_eq!((plan.from.as_str(), plan.to.as_str()), (FROM, TO));
    assert_eq!(plan.app_pid, Some(APP_PID));
    assert_eq!(plan.daemon_pid, Some(std::process::id()));
    assert_eq!(plan.app_started.as_deref(), Some(STARTED));
    assert_eq!(plan.daemon_started.as_deref(), Some(STARTED));
    assert_eq!(
        crate::update_helper::stop_list(&plan),
        vec![APP_PID, std::process::id()]
    );
    assert_eq!(plan.identity, None);
    let _ = std::fs::remove_dir_all(&rig.root);
}

#[test]
fn the_written_plan_rolls_back_when_the_new_daemon_never_answers() {
    let rig = rig();
    call(&rig, ops::UPDATE_DOWNLOAD, json!({"wait": true})).unwrap();
    call(&rig, ops::UPDATE_INSTALL, json!({})).unwrap();
    let file = launched_plan(&rig).expect("the helper was launched");
    let text = std::fs::read_to_string(&file).unwrap();
    let plan: SwapPlan = serde_json::from_str(&text).unwrap();
    let paths = [plan.installed.clone(), plan.staged.clone()];
    let host = NeverAnswers(RefCell::new(paths.into_iter().collect()));
    let outcome = swap::apply(&plan, &host);
    assert!(
        matches!(outcome, swap::Outcome::RolledBack { .. }),
        "{outcome:?}"
    );
    assert!(host.exists(&plan.installed));
    assert!(!host.exists(&plan.aside));
    let _ = std::fs::remove_dir_all(&rig.root);
}

#[test]
fn install_with_nothing_downloaded_is_refused() {
    let rig = rig();
    let reply = call(&rig, ops::UPDATE_INSTALL, json!({}));
    assert!(reply.is_err());
    assert!(rig.launched.lock().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&rig.root);
}

#[test]
fn the_plan_carries_a_one_use_approval_the_daemon_burns() {
    let rig = rig();
    call(&rig, ops::UPDATE_DOWNLOAD, json!({"wait": true})).unwrap();
    call(&rig, ops::UPDATE_INSTALL, json!({})).unwrap();
    let file = launched_plan(&rig).expect("the helper was launched");
    let text = std::fs::read_to_string(&file).unwrap();
    let plan: SwapPlan = serde_json::from_str(&text).unwrap();
    assert!(plan.token.len() >= 32, "{}", plan.token);
    let wrong = json!({"token": "guess"});
    assert!(call(&rig, ops::UPDATE_REDEEM, wrong).is_err());
    let empty = json!({"token": ""});
    assert!(call(&rig, ops::UPDATE_REDEEM, empty).is_err());
    let right = json!({"token": plan.token});
    let reply = call(&rig, ops::UPDATE_REDEEM, right.clone()).unwrap();
    assert_eq!(reply.get("releaseTeam"), Some(&Value::Null), "{reply}");
    assert!(call(&rig, ops::UPDATE_REDEEM, right).is_err(), "used once");
    let _ = std::fs::remove_dir_all(&rig.root);
}

fn teamed_rig() -> Rig {
    rig_of(Arc::new(|| Ok(0)), Release::with(teamed()))
}

fn failed_why(rig: &Rig) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let status = call(rig, ops::UPDATE_STATUS, json!({})).unwrap();
        if status["phase"]["state"] == "failed" {
            return status["phase"]["why"].as_str().map(str::to_string);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

fn edit_marker(rig: &Rig, edit: impl FnOnce(&mut Value)) {
    let file = rig.root.join("updates").join(TO).join("ready.json");
    let mut marker: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    edit(&mut marker);
    std::fs::write(&file, marker.to_string()).unwrap();
}

type Edit = (&'static str, fn(&Rig));

#[test]
fn a_release_team_that_cant_be_checked_refuses_the_install() {
    let edits: [Edit; 3] = [
        ("team removed", |rig| {
            edit_marker(rig, |m| {
                m.as_object_mut().unwrap().remove("team");
            })
        }),
        ("odd team", |rig| {
            edit_marker(rig, |m| m["team"] = "not a team".into())
        }),
        ("sums gone", |rig| {
            let sums = rig.root.join("updates").join(TO).join("SHA256SUMS");
            std::fs::remove_file(sums).unwrap();
        }),
    ];
    for (name, edit) in edits {
        let rig = teamed_rig();
        call(&rig, ops::UPDATE_DOWNLOAD, json!({"wait": true})).unwrap();
        edit(&rig);
        call(&rig, ops::UPDATE_INSTALL, json!({})).unwrap();
        let why = failed_why(&rig);
        let plain = notchling_locale::update::release_unchecked();
        assert_eq!(why.as_deref(), Some(plain), "{name}");
        assert!(rig.launched.lock().unwrap().is_empty(), "{name}");
        let _ = std::fs::remove_dir_all(&rig.root);
    }
}

#[test]
fn redeem_answers_the_verified_team_not_the_one_in_the_plan_file() {
    let rig = teamed_rig();
    call(&rig, ops::UPDATE_DOWNLOAD, json!({"wait": true})).unwrap();
    call(&rig, ops::UPDATE_INSTALL, json!({})).unwrap();
    let file = launched_plan(&rig).expect("the helper was launched");
    let mut plan: SwapPlan = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(plan.release_team.as_deref(), Some(TEAM));
    plan.release_team = None;
    std::fs::write(&file, serde_json::to_vec(&plan).unwrap()).unwrap();
    let reply = call(&rig, ops::UPDATE_REDEEM, json!({"token": plan.token})).unwrap();
    let team = crate::update_helper::redeemed_team(&reply);
    assert_eq!(team, Ok(Some(TEAM.to_string())), "{reply}");
    let _ = std::fs::remove_dir_all(&rig.root);
}

#[test]
fn a_second_install_while_installing_is_refused() {
    let rig = rig();
    call(&rig, ops::UPDATE_DOWNLOAD, json!({"wait": true})).unwrap();
    call(&rig, ops::UPDATE_INSTALL, json!({})).unwrap();
    assert!(call(&rig, ops::UPDATE_INSTALL, json!({})).is_err());
    let _ = std::fs::remove_dir_all(&rig.root);
}

#[test]
fn a_store_error_is_never_quiet() {
    let rig = rig_with(Arc::new(|| Err("store".to_string())));
    assert!(!rig.group.0.quiet());
    let status = call(&rig, ops::UPDATE_STATUS, json!({})).unwrap();
    assert!(status["held"].is_null(), "{status}");
    let rig = rig_with(Arc::new(|| Ok(2)));
    assert!(!rig.group.0.quiet());
    let rig = rig_with(Arc::new(|| Ok(0)));
    assert!(rig.group.0.quiet());
}

fn fake_app(app: &Path, version: &str) {
    let contents = app.join("Contents");
    std::fs::create_dir_all(&contents).unwrap();
    let key = "<key>CFBundleShortVersionString</key>";
    let plist = format!("<plist><dict>\n{key}<string>{version}</string>\n</dict></plist>");
    std::fs::write(contents.join("Info.plist"), plist).unwrap();
}

#[test]
fn an_old_copy_moves_back_when_the_installed_app_is_missing() {
    let root = scratch();
    let installed = root.join("Applications").join("Notchling.app");
    let aside = swap::aside_path(&installed, FROM);
    fake_app(&aside, FROM);
    recover(&installed, &root.join("updates"));
    assert_eq!(
        app_update::download::app_version(&installed).as_deref(),
        Some(FROM)
    );
    assert!(!aside.exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_old_copy_beside_a_healthy_app_is_deleted() {
    let root = scratch();
    let installed = root.join("Applications").join("Notchling.app");
    fake_app(&installed, TO);
    let aside = swap::aside_path(&installed, FROM);
    fake_app(&aside, FROM);
    recover(&installed, &root.join("updates"));
    assert!(!aside.exists());
    assert_eq!(
        app_update::download::app_version(&installed).as_deref(),
        Some(TO)
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn nothing_is_recovered_while_the_updater_runs() {
    let root = scratch();
    let updates = root.join("updates");
    std::fs::create_dir_all(updates.join(TO)).unwrap();
    std::fs::write(updates.join(TO).join("plan.json"), "{}").unwrap();
    let installed = root.join("Applications").join("Notchling.app");
    fake_app(&installed, TO);
    let aside = swap::aside_path(&installed, FROM);
    fake_app(&aside, FROM);
    recover(&installed, &updates);
    assert!(aside.exists(), "a rollback may still need it");
    let outcome = updates.join(TO).join(crate::update_helper::OUTCOME);
    std::fs::write(outcome, "{}").unwrap();
    recover(&installed, &updates);
    assert!(!aside.exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_newest_old_copy_comes_first() {
    let root = scratch();
    let installed = root.join("Applications").join("Notchling.app");
    fake_app(&swap::aside_path(&installed, "2.8.0"), "2.8.0");
    fake_app(&swap::aside_path(&installed, FROM), FROM);
    let found: Vec<String> = asides(&installed).into_iter().map(|(v, _)| v).collect();
    assert_eq!(found, [FROM, "2.8.0"]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_older_ready_download_does_not_block_a_newer_release() {
    let rig = rig();
    let stale = Phase::Ready {
        version: "2.9.5".to_string(),
        path: rig.root.join("updates").join("2.9.5").join("Notchling.app"),
    };
    *rig.group.0.phase.lock().unwrap() = stale;
    let status = call(&rig, ops::UPDATE_DOWNLOAD, json!({"wait": true})).unwrap();
    assert_eq!(status["phase"]["state"], "ready", "{status}");
    assert_eq!(status["phase"]["version"], TO, "{status}");
    let _ = std::fs::remove_dir_all(&rig.root);
}

#[test]
fn only_one_download_holds_the_lock_at_a_time() {
    let root = scratch();
    let lock = root.join("updates").join(".download.lock");
    let alive = |_: u32| true;
    assert!(take_lock(&lock, 4242, &alive).is_ok());
    assert!(take_lock(&lock, 4243, &alive).is_err());
    std::fs::remove_file(&lock).unwrap();
    assert!(take_lock(&lock, 4242, &alive).is_ok());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_lock_whose_owner_is_gone_is_free() {
    let root = scratch();
    let lock = root.join("updates").join(".download.lock");
    let alive = |pid: u32| pid != 4242;
    assert!(take_lock(&lock, 4242, &alive).is_ok());
    assert_eq!(std::fs::read_to_string(&lock).unwrap(), "4242");
    assert!(take_lock(&lock, 5000, &alive).is_ok());
    assert_eq!(std::fs::read_to_string(&lock).unwrap(), "5000");
    assert!(take_lock(&lock, 6000, &alive).is_err());
    let fresh = Some(Duration::from_secs(5));
    let old = Some(Duration::from_secs(7200));
    assert!(lock_abandoned("4242", fresh, &alive));
    assert!(!lock_abandoned("5000", fresh, &alive));
    assert!(!lock_abandoned("", fresh, &alive));
    assert!(lock_abandoned("", old, &alive));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn only_messages_still_to_send_hold_an_install() {
    let parked = [State::Box, State::Stopped, State::Gone];
    assert_eq!(pending(parked), 0);
    assert_eq!(pending([State::Queued, State::Sending, State::Gone]), 2);
}

#[test]
fn only_a_release_build_at_the_canonical_path_installs() {
    let canonical = PathBuf::from(swap::INSTALLED);
    assert_eq!(
        installable(Some(canonical.clone()), false),
        Some(canonical.clone())
    );
    assert_eq!(installable(Some(canonical), true), None);
    let elsewhere = std::env::temp_dir().join("Notchling.app");
    assert_eq!(installable(Some(elsewhere), false), None);
    assert_eq!(installable(None, false), None);
}

#[test]
fn a_failed_install_left_behind_shows_its_reason_at_start() {
    let root = scratch();
    let updates = root.join("updates");
    let dir = updates.join(TO);
    std::fs::create_dir_all(&dir).unwrap();
    let outcome = dir.join(crate::update_helper::OUTCOME);
    let body = json!({"result": "rolledBack", "why": "no answer"});
    std::fs::write(&outcome, body.to_string()).unwrap();
    let ops = UpdateOps::new(
        updates,
        FROM.to_string(),
        None,
        Arc::new(Release::new()),
        Arc::new(FakeUnzip),
        Arc::new(Unsigned),
        Arc::new(|| Ok(0)),
        Arc::new(|_: &Path| Ok(())),
    );
    let status = ops.status();
    assert_eq!(status["phase"]["state"], "failed", "{status}");
    assert_eq!(status["phase"]["why"], "no answer", "{status}");
    assert!(!outcome.exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn what_an_install_cuts_off_is_listed_before_it_starts() {
    let root = scratch();
    let ops = UpdateOps::new(
        root.join("updates"),
        FROM.to_string(),
        None,
        Arc::new(Release::new()),
        Arc::new(FakeUnzip),
        Arc::new(Unsigned),
        Arc::new(|| Ok(0)),
        Arc::new(|_| Ok(())),
    );
    assert_eq!(
        ops.status()["running"],
        json!({"pauses": [], "jobs": 0, "shells": []})
    );
    assert_eq!(ops.facts().as_array().map(Vec::len), Some(1));
    ops.set_runs(Arc::new(|| Running {
        pauses: vec!["notchling:n1".into(), "codex:c1".into()],
        jobs: 1,
        shells: vec!["shell:j-1".into(), "shell:j-2".into()],
    }));
    let shown = json!({
        "pauses": ["notchling:n1", "codex:c1"],
        "jobs": 1,
        "shells": ["shell:j-1", "shell:j-2"],
    });
    assert_eq!(ops.status()["running"], shown);
    let facts = ops.facts();
    assert_eq!(facts[1]["line"], "consent-update-app-pauses");
    assert_eq!(facts[1]["args"], json!({"count": 2}));
    assert_eq!(facts[2]["line"], "consent-update-app-jobs");
    assert_eq!(facts[3]["line"], "consent-update-app-shells");
    assert_eq!(facts[3]["args"], json!({"count": 2}));
}

#[test]
fn shell_jobs_an_install_ends_are_counted_on_the_card() {
    for count in 0..3 {
        let root = scratch();
        let ops = UpdateOps::new(
            root.join("updates"),
            FROM.to_string(),
            None,
            Arc::new(Release::new()),
            Arc::new(FakeUnzip),
            Arc::new(Unsigned),
            Arc::new(|| Ok(0)),
            Arc::new(|_| Ok(())),
        );
        let shells: Vec<String> = (0..count).map(|n| format!("shell:j-{n}")).collect();
        let named = shells.clone();
        ops.set_runs(Arc::new(move || Running {
            shells: named.clone(),
            ..Running::default()
        }));
        assert_eq!(ops.status()["running"]["shells"], json!(shells));
        let facts = ops.facts();
        let line = facts.as_array().and_then(|facts| {
            facts
                .iter()
                .find(|f| f["line"] == "consent-update-app-shells")
        });
        match count {
            0 => assert!(line.is_none(), "{facts}"),
            _ => assert_eq!(line.unwrap()["args"], json!({"count": count})),
        }
    }
}
