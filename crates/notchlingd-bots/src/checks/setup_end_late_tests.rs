use super::super::setup_queue_tests::mark_started;
use super::*;
use crate::checks_asks::offers::{offer_item, Mark};
use crate::consent_ops::ConsentOps;
use notchling_engine::consent::ConsentStore;
use notchling_work::checks::upgrades::{JobState, Jobs, FILE};
use std::sync::Condvar;
use std::time::Instant;

const LATER_MS: i64 = 4_000_000_000_000;
const ASKED: &str = "Waiting for your answer on its card.";

struct Named {
    started: Sender<String>,
    released: Mutex<Vec<(&'static str, i32)>>,
    changed: Condvar,
}

impl Named {
    fn release(&self, job_id: &'static str, code: i32) {
        self.released.lock().unwrap().push((job_id, code));
        self.changed.notify_all();
    }
}

impl DelegateRunner for Named {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        let label = word_after(args, "--reason").to_string();
        let folder = PathBuf::from(word_after(args, "--folder"));
        self.started.send(label.clone()).unwrap();
        let mut released = self.released.lock().unwrap();
        let code = loop {
            if let Some(at) = released.iter().position(|(j, _)| label.ends_with(j)) {
                break released.remove(at).1;
            }
            let (next, waited) = self.changed.wait_timeout(released, WITHIN).unwrap();
            assert!(!waited.timed_out(), "never released: {label}");
            released = next;
        };
        drop(released);
        if code != 0 {
            return (code, String::new(), "boom\n".to_string());
        }
        std::fs::write(folder.join("deny.toml"), "[bans]\n").unwrap();
        git(&folder, &["add", "deny.toml"]);
        git(&folder, &["commit", "-q", "-m", "deny"]);
        (0, String::new(), "done\n".to_string())
    }
}

fn named() -> (Arc<Named>, Receiver<String>) {
    let (started, starts) = channel();
    let runner = Arc::new(Named {
        started,
        released: Mutex::default(),
        changed: Condvar::new(),
    });
    (runner, starts)
}

fn next_start(starts: &Receiver<String>, job_id: &str) {
    let label = starts.recv_timeout(WITHIN).unwrap();
    assert!(label.ends_with(job_id), "{label}");
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + WITHIN;
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::yield_now();
    }
}

fn ended(ops: &ChecksOps, at: usize) {
    let launcher = ops.mistakes.launcher.as_ref().unwrap();
    until("builder", || {
        launcher.jobs.lock().unwrap()[at].is_finished()
    });
}

fn forget_setups(r: &Rig) {
    let file = r.data.join(FILE);
    let mut rows: Vec<Value> = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for row in &mut rows {
        row.as_object_mut().unwrap().remove("setup");
    }
    std::fs::write(&file, serde_json::to_vec(&rows).unwrap()).unwrap();
}

fn lose_the_inbox(r: &mut Rig) {
    inbox(&r.checks).flush();
    std::fs::remove_dir_all(&r.inbox_dir).unwrap();
    restart(r, FakeBuilder::new(0, Gate::open()));
    assert!(notices(r).is_empty());
}

fn mark_seen(r: &Rig, id: &str) {
    inbox(&r.checks)
        .call(&app_caller(), ops::INBOX_SEEN, &json!({"ids": [id]}))
        .expect("seen");
}

fn answer(r: &Rig, job_id: &str, with: &str) {
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_UPGRADES_ANSWER,
            &json!({"path": r.path(), "job": job_id, "answer": with}),
        )
        .expect("answer");
}

fn by_hand_while_another_runs(tag: &str, codes: &[i32]) {
    let mut r = rig_of(tag, &FakeBuilder::new(0, Gate::open()), true);
    let (runner, starts) = named();
    let trees = r.trees.clone();
    relink(&mut r, runner.clone(), trees);
    allow(&r, &[FMT, DENY]);
    next_start(&starts, FMT);
    runner.release(FMT, 1);
    next_start(&starts, DENY);
    ended(&r.checks, 0);
    r.checks
        .start_job(&r.path(), job(FMT).unwrap(), None)
        .expect("again by hand");
    runner.release(DENY, 1);
    for (at, code) in codes.iter().enumerate() {
        next_start(&starts, FMT);
        ended(&r.checks, at + 1);
        assert!(notices(&r).is_empty(), "the job started by hand still runs");
        runner.release(FMT, *code);
        wait(&r.checks);
        r.checks.resume_setup_queues();
    }
    the_notice(&r);
}

#[test]
fn a_job_run_again_by_hand_beside_another_still_ends_the_setup() {
    by_hand_while_another_runs("late-hand", &[1]);
}

#[test]
fn a_job_that_waited_by_hand_and_is_turned_away_waits_on() {
    by_hand_while_another_runs("late-turned-away", &[crate::contract::BUSY, 1]);
}

#[test]
fn a_job_run_again_by_hand_and_turned_away_still_ends_the_setup() {
    let mut r = rig_of("late-alone", &FakeBuilder::new(0, Gate::open()), true);
    let (runner, starts) = named();
    let trees = r.trees.clone();
    relink(&mut r, runner.clone(), trees);
    allow(&r, &[FMT]);
    next_start(&starts, FMT);
    runner.release(FMT, 1);
    wait(&r.checks);
    let told = the_notice(&r);
    inbox(&r.checks).remove(&told.id);
    r.checks
        .start_job(&r.path(), job(FMT).unwrap(), None)
        .expect("again by hand");
    next_start(&starts, FMT);
    assert!(notices(&r).is_empty(), "the job started by hand still runs");
    runner.release(FMT, crate::contract::BUSY);
    wait(&r.checks);
    the_notice(&r);
}

#[test]
fn a_notice_a_crash_lost_comes_back_with_the_sweep() {
    let builder = FakeBuilder::new(0, Gate::open());
    let mut r = rig_of("late-lost", &builder, true);
    let (id, _) = allow(&r, &[FMT]);
    r.wait_builder();
    the_notice(&r);
    lose_the_inbox(&mut r);
    r.checks.sweep_upgrades();
    assert_eq!(the_notice(&r).id, format!("{PREFIX}{id}"));
}

fn a_setup_with_one_job_asked(tag: &str) -> (Rig, Arc<Named>, Receiver<String>) {
    let mut r = real_rig(tag, &[], &FakeBuilder::new(0, Gate::open()), false);
    let (runner, starts) = named();
    relink(&mut r, runner.clone(), Arc::new(GitWorktrees));
    allow(&r, &[FMT, POLICY]);
    r.acting.store(true, Ordering::SeqCst);
    r.checks.resume_setup_queues();
    next_start(&starts, FMT);
    runner.release(FMT, 1);
    next_start(&starts, POLICY);
    r.checks
        .call(
            &agent_caller(),
            ops::CHECKS_UPGRADES_START,
            &json!({"path": r.path(), "job": FMT}),
        )
        .expect("its own card");
    runner.release(POLICY, 0);
    wait(&r.checks);
    (r, runner, starts)
}

#[test]
fn not_now_on_the_asked_job_updates_the_open_notice_quietly() {
    let (r, _runner, _starts) = a_setup_with_one_job_asked("late-not-now");
    let before = the_notice(&r);
    assert!(before.needs_user(), "{}", before.detail);
    mark_seen(&r, &before.id);
    r.clock.fetch_add(60_000, Ordering::SeqCst);
    r.checks.sweep_upgrades();
    assert!(the_notice(&r).seen, "an unchanged notice stays as it was");

    answer(&r, FMT, "not_now");
    let after = the_notice(&r);
    assert_eq!(after.state, State::Open);
    assert!(!after.detail.contains(ASKED), "{}", after.detail);
    assert!(after.detail.contains("Not now"), "{}", after.detail);
    assert_eq!(after.needs_you, Some(false));
    assert!(after.seen, "it must not alert again");
    assert_eq!(after.created_ms, before.created_ms);
}

#[test]
fn the_asked_job_you_start_is_told_on_the_open_notice() {
    let (r, runner, starts) = a_setup_with_one_job_asked("late-start");
    let before = the_notice(&r);
    mark_seen(&r, &before.id);
    r.clock.fetch_add(60_000, Ordering::SeqCst);
    answer(&r, FMT, "start");
    next_start(&starts, FMT);
    runner.release(FMT, 1);
    wait(&r.checks);
    let after = the_notice(&r);
    assert!(!after.detail.contains(ASKED), "{}", after.detail);
    assert!(after.detail.contains("boom"), "{}", after.detail);
    assert_eq!(after.needs_you, Some(false));
    assert!(after.seen, "it must not alert again");
    assert_eq!(after.created_ms, before.created_ms);
}

#[test]
fn a_dismissed_notice_is_not_brought_back_by_the_asked_job() {
    let (r, _runner, _starts) = a_setup_with_one_job_asked("late-dismissed");
    let before = the_notice(&r);
    inbox(&r.checks)
        .decide(&before.id, ActionId::Done, "mac")
        .expect("done");
    answer(&r, FMT, "not_now");
    r.checks.sweep_upgrades();
    let after = the_notice(&r);
    assert_ne!(after.state, State::Open);
    assert!(after.detail.contains(ASKED), "{}", after.detail);
}

#[test]
fn jobs_finished_by_the_version_before_still_count_for_their_setup() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let r = rig_of("late-old", &builder, true);
    r.clock.store(LATER_MS, Ordering::SeqCst);
    allow(&r, &[FMT, DENY]);
    builder.gate.wait_entered(1);
    r.acting.store(false, Ordering::SeqCst);
    builder.gate.release();
    r.wait_builder();
    forget_setups(&r);
    let listed = setups(&r);
    assert_eq!(listed[0]["jobs"][0]["state"], "unfilled", "{listed}");

    r.acting.store(true, Ordering::SeqCst);
    r.checks.resume_setup_queues();
    r.wait_builder();
    let notice = the_notice(&r);
    assert_eq!(
        notice.title,
        "project: setup is finished. 0 of 2 jobs are ready."
    );
    assert!(
        !notice.detail.contains("It didn't run."),
        "{}",
        notice.detail
    );
}

#[test]
fn a_setup_the_version_before_finished_raises_nothing() {
    let builder = FakeBuilder::new(0, Gate::open());
    let mut r = rig_of("late-old-done", &builder, true);
    r.clock.store(LATER_MS, Ordering::SeqCst);
    allow(&r, &[FMT]);
    r.wait_builder();
    forget_setups(&r);
    lose_the_inbox(&mut r);
    r.checks.sweep_upgrades();
    assert!(notices(&r).is_empty());
    let listed = setups(&r);
    assert_eq!(listed[0]["jobs"][0]["state"], "unfilled", "{listed}");
}

#[test]
fn a_run_from_before_the_card_is_not_the_setups() {
    let r = rig_of("late-before", &FakeBuilder::new(0, Gate::open()), true);
    allow(&r, &[FMT]);
    r.wait_builder();
    forget_setups(&r);
    let listed = setups(&r);
    assert_eq!(listed[0]["jobs"][0]["state"], "skipped", "{listed}");
}

fn end_before_the_pump_reads_again<T: Send>(
    r: &Rig,
    pump: impl FnOnce() -> T + Send,
    builder_is_done: impl FnMut() -> bool,
) -> T {
    let launcher = r.checks.mistakes.launcher.clone().unwrap();
    std::thread::scope(|scope| {
        let held = launcher.jobs.lock().unwrap();
        let pumping = scope.spawn(pump);
        until("the builder's end", builder_is_done);
        drop(held);
        pumping.join().unwrap()
    })
}

#[test]
fn a_job_that_ends_at_once_was_still_started() {
    let r = rig_of("late-fast", &FakeBuilder::new(1, Gate::open()), true);
    let jobs = Jobs::new(&r.data);
    let (_, applied) = end_before_the_pump_reads_again(
        &r,
        || allow(&r, &[FMT]),
        || {
            jobs.get(&r.path(), FMT)
                .is_some_and(|row| row.state != JobState::Running)
        },
    );
    assert_eq!(applied["parts"][0]["state"], "started", "{applied}");
}

#[test]
fn a_busy_builder_leaves_the_job_waiting() {
    let builder = FakeBuilder::new(crate::contract::BUSY, Gate::open());
    let r = rig_of("late-busy", &builder, false);
    let jobs = Jobs::new(&r.data);
    jobs.refuse(&r.path(), job(FMT).unwrap(), "earlier", 1)
        .unwrap();
    allow(&r, &[FMT]);
    r.acting.store(true, Ordering::SeqCst);
    let queue = r.checks.upgrades.setup_queue.clone().unwrap();
    let path = r.path();
    end_before_the_pump_reads_again(
        &r,
        || r.checks.resume_setup_queues(),
        || {
            builder.jobs().len() == 1
                && queue.pending_projects().unwrap() == std::slice::from_ref(&path)
        },
    );
    assert!(queue.queued_jobs(&path).unwrap().contains(FMT));
}

#[test]
fn the_offer_says_that_set_up_also_starts_agents() {
    for draft in [false, true] {
        let mark = Mark {
            hash: "h".to_string(),
            item: "checks-offer:x:y:1".to_string(),
            at: 0,
            draft,
            folder: None,
        };
        let detail = offer_item("shop", "work/shop", &mark).detail;
        assert!(
            detail.ends_with(
                "It also lists upgrade jobs: up to three small ones are ticked, and each one \
                 left ticked starts an agent."
            ),
            "{detail}"
        );
        assert!(detail.chars().count() < 400, "{detail}");
    }
}

#[test]
fn a_consent_store_that_cannot_be_read_only_leaves_the_setups_out() {
    let r = rig_of("late-store", &FakeBuilder::new(0, Gate::open()), false);
    allow(&r, &[FMT]);
    let checks = ChecksOps::build(Arc::new(|| 1), Some(&r.data), None, Some(&r.home));
    let broken = ConsentOps::new(
        Arc::new(ConsentStore::unavailable()),
        r.room.clone(),
        None,
        None,
    );
    let _ = checks.upgrades.consent.set(Arc::downgrade(&broken));
    let reply = checks
        .call(&agent_caller(), ops::CHECKS_UPGRADES_LIST, &json!({}))
        .expect("list");
    assert_eq!(reply["waiting"][0]["job"], FMT, "{reply}");
    assert!(reply.get("setups").is_none(), "{reply}");
}

#[test]
fn a_job_a_restart_stopped_ends_its_setup_with_the_switch_off() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let mut r = rig_of("late-off", &builder, true);
    allow(&r, &[FMT]);
    builder.gate.wait_entered(1);
    let before = r.checks.clone();
    r.acting.store(false, Ordering::SeqCst);
    restart(&mut r, FakeBuilder::new(0, Gate::open()));
    r.checks.resume_setup_queues();
    let listed = setups(&r);
    assert_eq!(listed[0]["jobs"][0]["state"], "failed", "{listed}");
    the_notice(&r);
    builder.gate.release();
    wait(&before);
}

#[test]
fn a_reason_names_folders_shortly_and_keeps_branch_names() {
    let r = rig_of("late-paths", &FakeBuilder::new(0, Gate::open()), false);
    allow(&r, &[FMT]);
    mark_started(&r);
    let why = format!(
        "no room in {}/src or {}/.cargo for agent/checks-rust-rustfmt-1767225600000 key {}",
        r.path(),
        r.home.display(),
        "a1".repeat(20),
    );
    let queue = r.checks.upgrades.setup_queue.as_ref().unwrap();
    queue.put_back(&r.path(), FMT, Some(why), None).unwrap();
    let listed = setups(&r);
    assert_eq!(
        listed[0]["jobs"][0]["error"],
        "no room in project/src or ~/.cargo for agent/checks-rust-rustfmt-1767225600000 key ***",
        "{listed}"
    );
}

#[test]
fn set_up_does_not_reuse_a_narrowed_or_old_card() {
    let narrowed = json!({"parts": ["checks"]});
    let no_jobs = json!({"noJobs": true});
    let old = json!({});
    for (tag, args) in [
        ("late-parts", narrowed),
        ("late-no-jobs", no_jobs),
        ("late-old-card", old),
    ] {
        let r = rig_of(tag, &FakeBuilder::new(0, Gate::open()), false);
        let theirs = r.request(args).expect("request")["request"]["id"].clone();
        let mine = press(&r)["request"]["id"].clone();
        assert_ne!(mine, theirs, "{tag}");
        let card = r.consent.get_row(mine.as_str().unwrap()).unwrap();
        assert!(ticked_jobs(&card) > 0, "{tag}: {:?}", card.parts);
        assert_eq!(press(&r)["request"]["id"], mine, "{tag}");
    }
}
