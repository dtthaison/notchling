use super::*;
use crate::bots_verify::Repro;
use notchling_engine::bots::notes::DAY_MS;
use notchling_engine::bots::verify_settings::VerifySettings;
use std::sync::atomic::AtomicI64;
use std::sync::mpsc::Receiver;

const LONG: Duration = Duration::from_secs(5);

struct Hold {
    entered: Mutex<Option<Sender<()>>>,
}

impl Hold {
    fn new() -> (Arc<Hold>, Receiver<()>) {
        let (tx, rx) = channel();
        (
            Arc::new(Hold {
                entered: Mutex::new(Some(tx)),
            }),
            rx,
        )
    }

    fn quick() -> Arc<Hold> {
        Arc::new(Hold {
            entered: Mutex::new(None),
        })
    }
}

impl Reproducer for Hold {
    fn reproduce(&self, _request: &ReproRequest, cancel: &CancelToken) -> Result<Ran, ReproError> {
        let entered = self.entered.lock().unwrap().clone();
        let Some(entered) = entered else {
            return Ok(Ran {
                base: None,
                repro: Repro::NotReproduced {
                    why: "passes".into(),
                },
                on: "mac".into(),
            });
        };
        let _ = entered.send(());
        if cancel.wait(LONG) {
            return Err(ReproError::Cancelled);
        }
        Err(ReproError::Failed)
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    store: Arc<BotStore>,
    now: Arc<AtomicI64>,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(BotStore::open(dir.path()).unwrap());
    Fixture {
        _dir: dir,
        store,
        now: Arc::new(AtomicI64::new(10 * DAY_MS + 1_000)),
    }
}

impl Fixture {
    fn capped(&self, inner: Arc<dyn Reproducer>) -> Arc<CappedReproducer> {
        let now = self.now.clone();
        let clock: Clock = Arc::new(move || now.load(Ordering::SeqCst));
        Arc::new(CappedReproducer::new(inner, self.store.clone(), clock))
    }
}

fn request(project: &str) -> ReproRequest {
    ReproRequest {
        pinned: false,
        project: project.into(),
        repo: "o/r".into(),
        root: "/nl-fixture/root".into(),
        number: 7,
        title: "t".into(),
        body: "b".into(),
        on: "mac".into(),
    }
}

fn ok(capped: &CappedReproducer, project: &str) -> bool {
    capped
        .reproduce(&request(project), &CancelToken::new())
        .is_ok()
}

#[test]
fn ten_a_day_per_project_then_the_next_day_again() {
    let f = fixture();
    let capped = f.capped(Hold::quick());
    for _ in 0..10 {
        assert!(ok(&capped, "p1"));
    }
    assert_eq!(
        capped.reproduce(&request("p1"), &CancelToken::new()),
        Err(ReproError::Unavailable)
    );
    assert!(ok(&capped, "p2"));
    f.now.fetch_add(DAY_MS, Ordering::SeqCst);
    assert!(ok(&capped, "p1"));
}

#[test]
fn the_project_cap_setting_wins() {
    let f = fixture();
    let mut settings = VerifySettings::default();
    settings.caps.insert(QUOTA_KIND.into(), 2);
    f.store.put_verify_settings("p1", &settings).unwrap();
    let capped = f.capped(Hold::quick());
    assert!(ok(&capped, "p1"));
    assert!(ok(&capped, "p1"));
    assert!(!ok(&capped, "p1"));
}

fn start(
    capped: &Arc<CappedReproducer>,
    project: &str,
    entered: &Receiver<()>,
) -> (
    CancelToken,
    std::thread::JoinHandle<Result<Ran, ReproError>>,
) {
    let parent = CancelToken::new();
    let (c, p, r) = (capped.clone(), parent.clone(), request(project));
    let handle = std::thread::spawn(move || c.reproduce(&r, &p));
    entered.recv_timeout(LONG).expect("inner started");
    (parent, handle)
}

#[test]
fn one_at_a_time_per_project_and_two_overall() {
    let f = fixture();
    let (hold, entered) = Hold::new();
    let capped = f.capped(hold);
    let (first, one) = start(&capped, "p1", &entered);
    assert_eq!(
        capped.reproduce(&request("p1"), &CancelToken::new()),
        Err(ReproError::Unavailable)
    );
    let (second, two) = start(&capped, "p2", &entered);
    assert_eq!(
        capped.reproduce(&request("p3"), &CancelToken::new()),
        Err(ReproError::Unavailable)
    );
    first.cancel();
    second.cancel();
    assert_eq!(one.join().unwrap(), Err(ReproError::Cancelled));
    assert_eq!(two.join().unwrap(), Err(ReproError::Cancelled));
    assert!(capped.running.lock().unwrap().is_empty());
    assert!(f
        .store
        .take_quota(
            &quota_key("p3"),
            QUOTA_KIND,
            1,
            f.now.load(Ordering::SeqCst)
        )
        .unwrap());
}

#[test]
fn a_run_past_the_wall_clock_is_stopped_and_failed() {
    let f = fixture();
    let (hold, _entered) = Hold::new();
    let capped = CappedReproducer::new(hold, f.store.clone(), Arc::new(|| 10 * DAY_MS))
        .with_wall(Duration::from_millis(50));
    let started = Instant::now();
    assert_eq!(
        capped.reproduce(&request("p1"), &CancelToken::new()),
        Err(ReproError::Failed)
    );
    assert!(started.elapsed() < LONG);
    assert!(capped.running.lock().unwrap().is_empty());
}

#[test]
fn the_wall_clock_is_twenty_minutes() {
    assert_eq!(WALL, Duration::from_secs(1_200));
    assert_eq!((PER_PROJECT, AT_ONCE), (1, 2));
}
