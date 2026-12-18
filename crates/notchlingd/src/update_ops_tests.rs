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

impl Release {
    fn new() -> Release {
        let zip = b"zip bytes".to_vec();
        let manifest = manifest();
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

impl Runner for Unsigned {
    fn run(&self, _call: &Call) -> CommandResult {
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
        Arc::new(Release::new()),
        Arc::new(FakeUnzip),
        Arc::new(Unsigned),
        Arc::new(|| 0),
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

    fn stop_app(&self) -> Result<(), String> {
        Ok(())
    }

    fn stop_daemon(&self) -> Result<(), String> {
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
