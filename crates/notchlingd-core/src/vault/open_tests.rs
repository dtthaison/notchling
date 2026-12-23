use super::tests::{agent, app, seed, setup, Setup};
use super::*;
use crate::grant_use::ran_out_note;
use crate::grant_use::tests::{self as grants, Rig, JOB};
use notchling_cluster::grants::GRANT_TTL_MS;
use notchling_engine::vault::exec::STOPPED_RUN;
use std::io::Read;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

const CAP: Duration = Duration::from_secs(20);

type Answered = JoinHandle<Result<Value, ApiError>>;

struct Cli {
    listener: UnixListener,
    path: PathBuf,
}

impl Drop for Cli {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn cli() -> Cli {
    static MADE: AtomicU32 = AtomicU32::new(0);
    let n = MADE.fetch_add(1, Ordering::SeqCst);
    let name = format!("nlo{}-{n}", std::process::id());
    let near = std::env::temp_dir().join(&name);
    let path = if near.as_os_str().len() < 100 {
        near
    } else {
        std::path::Path::new("/tmp").join(name)
    };
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    listener.set_nonblocking(true).unwrap();
    Cli { listener, path }
}

impl Cli {
    fn args(&self, names: &[&str], command: &str) -> Value {
        json!({"names": names, "folder": std::env::temp_dir(), "argv": [command],
               "io": self.path})
    }

    fn connection(&self) -> UnixStream {
        let end = Instant::now() + CAP;
        loop {
            if let Ok((stream, _)) = self.listener.accept() {
                stream.set_nonblocking(false).unwrap();
                let _ = stream.set_read_timeout(Some(CAP));
                return stream;
            }
            assert!(Instant::now() < end, "the daemon never connected");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn streams(&self) -> (UnixStream, UnixStream) {
        let (io, err) = (self.connection(), self.connection());
        let _ = io.shutdown(std::net::Shutdown::Write);
        (io, err)
    }

    fn untouched(&self) -> bool {
        self.listener.accept().is_err()
    }
}

fn rest(mut from: UnixStream) -> String {
    let mut text = String::new();
    from.read_to_string(&mut text).unwrap();
    text
}

fn up(io: &mut UnixStream) {
    let mut said = [0u8; 3];
    io.read_exact(&mut said).unwrap();
    assert_eq!(&said, b"up\n");
}

fn open_on_vault(s: &Setup, args: Value) -> Answered {
    let ops = s.ops.clone();
    std::thread::spawn(move || ops.call(&agent(), ops::VAULT_OPEN, &args))
}

fn asked_live(s: &Setup) -> Value {
    s.room.follows.store(true, Ordering::SeqCst);
    let end = Instant::now() + CAP;
    loop {
        if let Some(event) = s.room.pending(topics::VAULT_APPROVAL_PENDING) {
            return event;
        }
        assert!(Instant::now() < end, "no approval asked");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_denied_open_runs_nothing_on_the_vault() {
    let s = setup("open-deny", true);
    seed(&s, true);
    s.room.follows.store(true, Ordering::SeqCst);
    let cli = cli();
    let user = open_on_vault(&s, cli.args(&["gh"], "echo ran"));
    let event = asked_live(&s);
    assert_eq!(event["live"], true);
    let answer = json!({"id": event["id"], "decision": "deny"});
    s.ops
        .call(&app(), ops::VAULT_APPROVAL_ANSWER, &answer)
        .unwrap();
    let refused = user.join().unwrap().unwrap_err();
    assert_eq!(refused.code, ErrorCode::NeedsApproval);
    let (io, err) = cli.streams();
    assert_eq!((rest(io), rest(err)), (String::new(), String::new()));
}

#[test]
fn open_with_the_vault_off_touches_nothing() {
    let s = setup("open-off", true);
    seed(&s, false);
    s.switch.set(false);
    let reads = *s.item.reads.lock().unwrap();
    let cli = cli();
    let user = open_on_vault(&s, cli.args(&["gh"], "echo ran"));
    assert!(user.join().unwrap().is_err());
    assert!(cli.untouched());
    assert_eq!(*s.item.reads.lock().unwrap(), reads);
}

#[test]
fn turning_the_vault_off_ends_an_open_run() {
    let s = setup("open-off-during", true);
    seed(&s, false);
    let cli = cli();
    let user = open_on_vault(&s, cli.args(&["gh"], "echo up; sleep 30"));
    let (mut io, _err) = cli.streams();
    up(&mut io);
    s.switch.set(false);
    let reply = user.join().unwrap().unwrap();
    assert_eq!(reply, json!({"exit": STOPPED_RUN}));
}

fn worker() -> Rig {
    let rig = grants::rig();
    rig.roots.set(JOB, std::process::id());
    rig
}

fn put_for(rig: &Rig, life_ms: i64) {
    deliver_yes(rig, false, life_ms);
    deliver_yes(rig, true, life_ms);
}

fn open_on_worker(rig: &Rig, cli: &Cli, command: &str) -> Answered {
    let uses = rig.uses.clone();
    let args = cli.args(&["api-key"], command);
    std::thread::spawn(move || {
        uses.open(&grants::caller(std::process::id()), &args)
            .expect("the worker path answers")
    })
}

fn ran_live(rig: &Rig) -> Result<Value, ApiError> {
    let cli = cli();
    let user = open_on_worker(rig, &cli, "true");
    let got = user.join().unwrap();
    if got.is_ok() {
        let (io, err) = cli.streams();
        drop((rest(io), rest(err)));
    }
    got
}

fn ran_plain(rig: &Rig) -> Result<Value, ApiError> {
    let args = json!({"names": ["api-key"], "folder": std::env::temp_dir(), "argv": ["true"]});
    rig.uses
        .use_secrets(&grants::caller(std::process::id()), &args)
        .expect("the worker path answers")
}

fn asks(rig: &Rig) -> Vec<bool> {
    let asked = rig.fake.asked.lock().unwrap();
    asked
        .iter()
        .map(|(_, args)| args.get("live") == Some(&json!(true)))
        .collect()
}

fn refuse_requests(rig: &Rig, why: &str) {
    *rig.fake.reply.lock().unwrap() = Some(Err(ApiError::new(ErrorCode::Forbidden, why)));
}

#[test]
fn a_refused_open_runs_nothing_on_a_worker() {
    for why in ["The user didn't allow it.", VAULT_OFF] {
        let rig = worker();
        refuse_requests(&rig, why);
        let cli = cli();
        let refused = open_on_worker(&rig, &cli, "echo ran")
            .join()
            .unwrap()
            .unwrap_err();
        assert_eq!(refused.message, why);
        assert_eq!(asks(&rig), [true]);
        let (io, err) = cli.streams();
        assert_eq!((rest(io), rest(err)), (String::new(), String::new()));
    }
}

#[test]
fn revoking_the_grant_ends_an_open_run_on_a_worker() {
    let rig = worker();
    put_for(&rig, GRANT_TTL_MS);
    let cli = cli();
    let user = open_on_worker(&rig, &cli, "echo up; sleep 30");
    let (mut io, err) = cli.streams();
    up(&mut io);
    rig.uses
        .revoke(&grants::from_vault(), &json!({"job": JOB}))
        .unwrap();
    let reply = user.join().unwrap().unwrap();
    assert_eq!(reply, json!({"exit": STOPPED_RUN}));
    assert_eq!(rest(err), "");
}

#[test]
fn a_run_stopped_because_the_grant_ran_out_says_so_on_stderr() {
    let skew = Arc::new(AtomicI64::new(0));
    let ahead = skew.clone();
    let rig = grants::rig_at(
        Arc::new(move || grants::real_now() + ahead.load(Ordering::SeqCst)),
        "worker",
    );
    rig.roots.set(JOB, std::process::id());
    put_for(&rig, GRANT_TTL_MS);
    let cli = cli();
    let user = open_on_worker(&rig, &cli, "echo up; sleep 30");
    let (mut io, mut err) = cli.streams();
    up(&mut io);
    skew.store(GRANT_TTL_MS * 2, Ordering::SeqCst);
    let mut said = String::new();
    err.read_to_string(&mut said).unwrap();
    assert_eq!(said, ran_out_note());
    let reply = user.join().unwrap().unwrap();
    assert_eq!(reply, json!({"exit": STOPPED_RUN}));
}

#[test]
fn an_open_run_fetches_a_new_grant_once_half_of_its_life_is_gone() {
    let rig = worker();
    put_for(&rig, GRANT_TTL_MS);
    ran_live(&rig).unwrap();
    assert_eq!(asks(&rig), [] as [bool; 0]);
    put_for(&rig, GRANT_TTL_MS / 2 - MINUTE);
    ran_plain(&rig).unwrap();
    assert_eq!(asks(&rig), [] as [bool; 0]);
    ran_live(&rig).unwrap();
    assert_eq!(asks(&rig), [true]);
    answers(&rig, says(ErrorCode::Failed, "unreachable"));
    ran_live(&rig).unwrap();
    assert_eq!(asks(&rig), [true, true]);
}

#[test]
fn a_yes_on_a_worker_for_one_kind_of_run_does_not_count_for_the_other() {
    let rig = worker();
    deliver_yes(&rig, false, GRANT_TTL_MS);
    ran_plain(&rig).unwrap();
    assert_eq!(asks(&rig), [] as [bool; 0]);
    refuse_requests(&rig, "The user didn't allow it.");
    assert!(ran_live(&rig).is_err());
    assert_eq!(asks(&rig), [true]);

    let rig = worker();
    vault_says_yes(&rig, GRANT_TTL_MS);
    ran_live(&rig).unwrap();
    assert_eq!(asks(&rig), [true]);
    ran_plain(&rig).unwrap();
    assert_eq!(asks(&rig), [true, false]);
    ran_plain(&rig).unwrap();
    ran_live(&rig).unwrap();
    assert_eq!(asks(&rig), [true, false]);
}

const MINUTE: i64 = 60_000;

fn skewed_worker() -> (Rig, Arc<AtomicI64>) {
    let skew = Arc::new(AtomicI64::new(0));
    let ahead = skew.clone();
    let rig = grants::rig_at(
        Arc::new(move || grants::real_now() + ahead.load(Ordering::SeqCst)),
        "worker",
    );
    rig.roots.set(JOB, std::process::id());
    (rig, skew)
}

fn yes_args(live: bool, life_ms: i64) -> Value {
    let mut args = grants::deliver_args(JOB, "api-key", "API_TOKEN", "NL-MARKER-1");
    args["expiresMs"] = json!(grants::real_now() + life_ms);
    if live {
        args["live"] = json!(true);
    }
    args
}

fn deliver_yes(rig: &Rig, live: bool, life_ms: i64) {
    rig.uses
        .deliver(&grants::from_vault(), &yes_args(live, life_ms))
        .unwrap();
}

fn vault_says_yes(rig: &Rig, live_life_ms: i64) {
    let (uses, fake) = (rig.uses.clone(), rig.fake.clone());
    *rig.fake.then.lock().unwrap() = Some(Box::new(move || {
        let live = fake.asked.lock().unwrap().last().unwrap().1["live"] == json!(true);
        uses.deliver(&grants::from_vault(), &yes_args(live, live_life_ms))
            .unwrap();
    }));
}

fn answers(rig: &Rig, reply: Result<Value, ApiError>) {
    *rig.fake.then.lock().unwrap() = None;
    *rig.fake.reply.lock().unwrap() = Some(reply);
}

fn says(code: ErrorCode, reason: &'static str) -> Result<Value, ApiError> {
    Err(ApiError::new(code, "The user didn't allow it.").with_reason(reason))
}

#[test]
fn a_normal_yes_on_a_worker_never_makes_a_live_one_last_longer() {
    let (rig, skew) = skewed_worker();
    vault_says_yes(&rig, 10 * MINUTE);
    ran_live(&rig).unwrap();
    assert_eq!(asks(&rig), [true]);
    *rig.fake.then.lock().unwrap() = None;
    deliver_yes(&rig, false, GRANT_TTL_MS);
    skew.store(11 * MINUTE, Ordering::SeqCst);
    answers(&rig, says(ErrorCode::Forbidden, "denied"));
    assert!(ran_live(&rig).is_err(), "the live yes had ended");
    assert_eq!(asks(&rig), [true, true]);
    ran_plain(&rig).unwrap();
    assert_eq!(asks(&rig), [true, true]);
}

#[test]
fn a_live_yes_on_a_worker_never_makes_a_normal_one_last_longer() {
    let (rig, skew) = skewed_worker();
    deliver_yes(&rig, false, 10 * MINUTE);
    deliver_yes(&rig, true, GRANT_TTL_MS);
    skew.store(11 * MINUTE, Ordering::SeqCst);
    answers(&rig, says(ErrorCode::Forbidden, "denied"));
    assert!(ran_plain(&rig).is_err(), "the normal yes had ended");
    assert_eq!(asks(&rig), [false]);
}

#[test]
fn a_live_run_ends_with_its_live_yes_however_long_a_normal_one_lasts() {
    let (rig, skew) = skewed_worker();
    vault_says_yes(&rig, 40 * MINUTE);
    let cli = cli();
    let user = open_on_worker(&rig, &cli, "echo up; sleep 8");
    let (mut io, mut err) = cli.streams();
    up(&mut io);
    *rig.fake.then.lock().unwrap() = None;
    deliver_yes(&rig, false, GRANT_TTL_MS);
    skew.store(41 * MINUTE, Ordering::SeqCst);
    let mut said = String::new();
    err.read_to_string(&mut said).unwrap();
    assert_eq!(said, ran_out_note());
    let reply = user.join().unwrap().unwrap();
    assert_eq!(reply, json!({"exit": STOPPED_RUN}));
}

#[test]
fn a_delivered_grant_says_what_its_yes_was_for_without_the_reply() {
    let rig = worker();
    deliver_yes(&rig, true, GRANT_TTL_MS);
    answers(&rig, says(ErrorCode::Failed, "unreachable"));
    assert!(
        ran_plain(&rig).is_err(),
        "a live yes counted as a normal one"
    );
    assert_eq!(asks(&rig), [false]);
    ran_live(&rig).unwrap();
    assert_eq!(asks(&rig), [false]);
}

#[test]
fn a_refresh_that_is_refused_stops_the_run() {
    let off = Err(ApiError::new(ErrorCode::Forbidden, VAULT_OFF));
    let refusals = [
        says(ErrorCode::NeedsApproval, "denied"),
        says(ErrorCode::NeedsApproval, "expired"),
        says(ErrorCode::NeedsApproval, "cancelled"),
        off,
    ];
    for refusal in refusals {
        let rig = worker();
        deliver_yes(&rig, true, GRANT_TTL_MS / 2 - MINUTE);
        let told = format!("{refusal:?}");
        answers(&rig, refusal);
        assert!(ran_live(&rig).is_err(), "{told}");
        assert_eq!(asks(&rig), [true]);
    }
    for reason in ["would_ask", "unreachable"] {
        let rig = worker();
        deliver_yes(&rig, true, GRANT_TTL_MS / 2 - MINUTE);
        answers(&rig, says(ErrorCode::Failed, reason));
        ran_live(&rig).unwrap();
        let asked = rig.fake.asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].1["quiet"], json!(true), "a refresh shows no card");
    }
}

#[test]
fn a_deny_takes_the_yes_of_its_kind_away_and_leaves_the_other() {
    let rig = worker();
    deliver_yes(&rig, false, GRANT_TTL_MS);
    deliver_yes(&rig, true, GRANT_TTL_MS / 2 - MINUTE);
    answers(&rig, says(ErrorCode::NeedsApproval, "denied"));
    assert!(ran_live(&rig).is_err());
    answers(&rig, says(ErrorCode::Failed, "unreachable"));
    assert!(ran_live(&rig).is_err(), "the denied yes was still used");
    ran_plain(&rig).unwrap();
    assert_eq!(asks(&rig), [true, true]);
}

#[test]
fn a_yes_from_a_vault_that_does_not_know_live_runs_is_refused() {
    let rig = worker();
    let uses = rig.uses.clone();
    *rig.fake.then.lock().unwrap() = Some(Box::new(move || {
        uses.deliver(&grants::from_vault(), &yes_args(false, GRANT_TTL_MS))
            .unwrap();
    }));
    *rig.fake.reply.lock().unwrap() = Some(Ok(json!({"delivered": ["api-key"]})));
    let refused = ran_live(&rig).unwrap_err();
    assert!(
        refused.message.contains("newer Notchling"),
        "{}",
        refused.message
    );
    assert_eq!(asks(&rig), [true]);
}
