use super::tests::{agent, app, seed, setup, Setup};
use super::*;
use crate::grant_use::tests::{self as grants, Rig, JOB};
use crate::grant_use::GRANT_RAN_OUT;
use notchling_cluster::grant_files::GrantFile;
use notchling_cluster::grants::GRANT_TTL_MS;
use notchling_engine::control::grant_value::GrantValue;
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
    let env = grants::env_json("API_TOKEN", "NL-MARKER-1");
    rig.store
        .put(&GrantFile {
            job: JOB.to_string(),
            name: "api-key".to_string(),
            expires_ms: grants::real_now() + life_ms,
            value: GrantValue::new(env),
        })
        .unwrap();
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
    assert_eq!(said, GRANT_RAN_OUT);
    let reply = user.join().unwrap().unwrap();
    assert_eq!(reply, json!({"exit": STOPPED_RUN}));
}

#[test]
fn an_open_run_fetches_a_new_grant_once_half_of_its_life_is_gone() {
    let rig = worker();
    put_for(&rig, GRANT_TTL_MS);
    ran_live(&rig).unwrap();
    ran_live(&rig).unwrap();
    assert_eq!(asks(&rig), [true]);
    put_for(&rig, GRANT_TTL_MS / 2 - 60_000);
    ran_plain(&rig).unwrap();
    assert_eq!(asks(&rig), [true]);
    ran_live(&rig).unwrap();
    assert_eq!(asks(&rig), [true, true]);
    refuse_requests(&rig, "The vault machine can't be reached.");
    ran_live(&rig).unwrap();
    assert_eq!(asks(&rig), [true, true, true]);
}

#[test]
fn a_yes_on_a_worker_for_one_kind_of_run_does_not_count_for_the_other() {
    let rig = worker();
    put_for(&rig, GRANT_TTL_MS);
    ran_plain(&rig).unwrap();
    assert_eq!(asks(&rig), [] as [bool; 0]);
    refuse_requests(&rig, "The user didn't allow it.");
    assert!(ran_live(&rig).is_err());
    assert_eq!(asks(&rig), [true]);

    let rig = worker();
    let (store, value) = (
        rig.store.clone(),
        grants::env_json("API_TOKEN", "NL-MARKER-1"),
    );
    *rig.fake.then.lock().unwrap() = Some(Box::new(move || {
        store
            .put(&GrantFile {
                job: JOB.to_string(),
                name: "api-key".to_string(),
                expires_ms: grants::real_now() + GRANT_TTL_MS,
                value: GrantValue::new(value.clone()),
            })
            .unwrap();
    }));
    ran_live(&rig).unwrap();
    assert_eq!(asks(&rig), [true]);
    ran_plain(&rig).unwrap();
    assert_eq!(asks(&rig), [true, false]);
    ran_plain(&rig).unwrap();
    ran_live(&rig).unwrap();
    assert_eq!(asks(&rig), [true, false]);
}
