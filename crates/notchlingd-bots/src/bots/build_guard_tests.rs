use super::*;
use crate::bots_build_gates::GithubPreflight;
use crate::bots_build_outside::Lasting;
use crate::bots_build_ports::{WriteCtl, WriteRequest};
use notchling_work::bots::commit_split::branch_ok;
use notchling_work::bots::outputs::{Extra, NewOutput, Trust};
use notchling_work::bots::Outcome;
use notchling_work::github::{Error, FakeGitHub};

const HOUR: i64 = 3_600_000;
const DONE: [&str; 5] = [
    "push",
    "draft_pr",
    "ready",
    "label:notchling:ready",
    "comment",
];

impl Rig {
    fn ready_to_publish(&self) {
        self.wrote("h1", false);
        self.full(None);
        self.reviewed(ReviewVerdict::Merge);
        self.published(10);
        self.ci.enqueue(Ok(Ci::Green));
    }

    fn wake_up(&self) {
        self.clock.advance(2 * HOUR);
        self.store.sweep(self.clock.now_ms_for_tests()).unwrap();
    }

    fn run_and_end(&self) -> RecipeOutcome {
        let outcome = self.run(Flavor::Feature);
        let n = *self.runs.lock().unwrap();
        let ended = match outcome {
            RecipeOutcome::Failed => Outcome::Failed,
            _ => Outcome::Pass,
        };
        let now = self.clock.now_ms_for_tests();
        self.store.end_run(&format!("run-{n}"), now, ended).unwrap();
        self.clock.advance(1);
        outcome
    }

    fn told(&self) -> Vec<Told> {
        self.notices.told().into_iter().map(|(_, t)| t).collect()
    }
}

#[test]
fn every_title_gives_a_branch_the_writer_can_use() {
    let long = "The notch shows an old count when a Mac wakes";
    for (n, (title, branch)) in [
        (long, "agent/7-the-notch-shows-an-old-count-when-a-mac"),
        ("\u{6570}\u{304c}\u{53e4}\u{3044}", "agent/7-issue"),
        ("--- ???", "agent/7-issue"),
    ]
    .into_iter()
    .enumerate()
    {
        let r = rig_titled(&format!("branch-{n}"), SPEC, Some(7), title);
        r.ready_to_publish();
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass, "{title}");
        assert_eq!(r.fakes.write.calls()[0].branch, branch, "{title}");
        assert!(branch_ok(branch), "{branch}");
        assert_eq!(r.actions(), DONE, "{title}");
    }
}

#[test]
fn a_saved_branch_that_nobody_can_use_is_named_again() {
    let r = rig("branch-saved");
    let mut bs = r.store.build_state(ITEM).unwrap();
    bs.branch = Some("agent/7-the-notch-".into());
    r.store.save_build_state(ITEM, &bs).unwrap();
    r.ready_to_publish();
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.fakes.write.calls()[0].branch, "agent/7-fix-the-count");
}

#[test]
fn a_title_no_pull_request_can_have_stops_the_build_before_a_paid_run() {
    for (n, title) in [
        "Fix the \u{1f469}\u{200d}\u{1f4bb} names",
        "Fix the zero\u{200b}width name",
    ]
    .into_iter()
    .enumerate()
    {
        let r = rig_titled(&format!("title-{n}"), SPEC, Some(7), title);
        r.ready_to_publish();
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Blocked, "{title}");
        assert!(r.fakes.write.calls().is_empty(), "{title}");
        assert_eq!(r.item().state, State::Blocked(Resume::Building), "{title}");
        assert_eq!(r.item().detail.as_deref(), Some("bad_title"), "{title}");
        assert_eq!(r.store.build_state(ITEM).unwrap().writer_runs, 0);
        assert_eq!(r.told().len(), 1, "{title}");
    }
}

#[test]
fn an_issue_that_is_no_longer_wanted_is_published_no_further() {
    for (reason, state) in [
        (Reason::NotOpen, State::Closed),
        (Reason::NotQueued, State::Closed),
        (Reason::Edited, State::Blocked(Resume::Review)),
    ] {
        for done in 0..DONE.len() {
            let r = rig(&format!("gone-{}-{done}", reason.code()));
            r.ready_to_publish();
            for _ in 0..=done {
                r.pre.enqueue(Gate0::Ready);
            }
            r.pre.enqueue(Gate0::Refused(reason));
            assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Blocked);
            assert_eq!(r.actions(), DONE[..done], "{reason:?}");
            assert_eq!(r.item().state, state, "{reason:?} {done}");
        }
    }
}

struct StopsAt {
    fakes: Arc<BuildFakes>,
    cancel: CancelToken,
    at: usize,
}

impl Publish for StopsAt {
    fn publish(&self, request: PublishRequest) -> Result<PublishResult, BuildFailure> {
        let done = self.fakes.publish(request);
        if self.fakes.publish.calls().len() == self.at {
            self.cancel.cancel();
        }
        done
    }
}

#[test]
fn a_stop_between_two_publish_actions_sends_no_more_of_them() {
    for at in 1..DONE.len() {
        let r = rig(&format!("stop-publish-{at}"));
        r.ready_to_publish();
        let cancel = CancelToken::new();
        let stops = Arc::new(StopsAt {
            fakes: r.fakes.clone(),
            cancel: cancel.clone(),
            at,
        });
        let parts = r.parts(Some(stops));
        assert_eq!(
            r.run_on(Flavor::Feature, parts, cancel),
            RecipeOutcome::Failed
        );
        assert_eq!(r.actions(), DONE[..at]);
        assert_eq!(r.item().state, State::Review, "{at}");
        r.ci.enqueue(Ok(Ci::Green));
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass, "{at}");
        assert_eq!(r.item().state, State::WaitingForYou(Ask::Merge), "{at}");
        assert_eq!(r.fakes.write.calls().len(), 1, "{at}");
    }
}

struct StopsInside {
    fakes: Arc<BuildFakes>,
    cancel: CancelToken,
    until: Mutex<u32>,
}

impl Checks for StopsInside {
    fn check(&self, request: CheckRequest) -> Result<ChecksResult, BuildFailure> {
        self.cancel.cancel();
        self.fakes.check(request)
    }

    fn check_until(
        &self,
        request: CheckRequest,
        cancel: &CancelToken,
    ) -> Result<ChecksResult, BuildFailure> {
        *self.until.lock().unwrap() += 1;
        assert!(!cancel.is_cancelled());
        self.check(request)
    }
}

impl Write for StopsInside {
    fn write(&self, request: WriteRequest) -> Result<WriteResult, BuildFailure> {
        self.cancel.cancel();
        self.fakes.write(request)
    }

    fn write_run(
        &self,
        request: WriteRequest,
        _ctl: &WriteCtl<'_>,
    ) -> Result<WriteResult, BuildFailure> {
        self.write(request)
    }
}

fn inside(r: &Rig) -> (Arc<StopsInside>, CancelToken) {
    let cancel = CancelToken::new();
    let stops = StopsInside {
        fakes: r.fakes.clone(),
        cancel: cancel.clone(),
        until: Mutex::new(0),
    };
    (Arc::new(stops), cancel)
}

#[test]
fn a_check_that_was_stopped_applies_nothing() {
    let r = rig("stop-check");
    r.wrote("h1", false);
    r.full(Some("clippy"));
    let (stops, cancel) = inside(&r);
    let mut parts = r.parts(None);
    Arc::get_mut(&mut parts).unwrap().checks = stops.clone();
    assert_eq!(
        r.run_on(Flavor::Feature, parts, cancel),
        RecipeOutcome::Failed
    );
    assert_eq!(*stops.until.lock().unwrap(), 1);
    assert_eq!(r.item().state, State::Building);
    assert_eq!(r.item().detail.as_deref(), Some("checking"));
    let bs = r.store.build_state(ITEM).unwrap();
    assert_eq!((bs.check_ms, bs.fix_rounds), (0, 0));

    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.fakes.write.calls().len(), 1);
    assert_eq!(r.item().state, State::WaitingForYou(Ask::Merge));
}

#[test]
fn a_writer_that_was_stopped_applies_nothing_and_its_run_is_given_back() {
    let r = rig("stop-writer");
    r.wrote("h1", false);
    let (stops, cancel) = inside(&r);
    let mut parts = r.parts(None);
    Arc::get_mut(&mut parts).unwrap().write = stops;
    assert_eq!(
        r.run_on(Flavor::Feature, parts, cancel),
        RecipeOutcome::Failed
    );
    assert_eq!(r.item().state, State::Building);
    assert_eq!(r.item().detail, None);
    assert_eq!(r.store.build_state(ITEM).unwrap().head_sha, None);

    r.ready_to_publish();
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.store.build_state(ITEM).unwrap().writer_runs, 1);
    assert_eq!(r.item().state, State::WaitingForYou(Ask::Merge));
}

#[test]
fn a_refused_key_goes_to_the_user_after_three_tries_and_costs_nothing() {
    let r = rig("key-denied");
    r.ready_to_publish();
    r.pre.enqueue(Gate0::Outside("key_denied"));
    for n in 0..3 {
        assert_eq!(r.run_and_end(), RecipeOutcome::Failed, "{n}");
        assert_eq!(r.item().state, State::Building, "{n}");
        assert!(r.told().is_empty(), "{n}");
    }
    assert_eq!(r.run_and_end(), RecipeOutcome::Blocked);
    assert_eq!(r.item().state, State::Stuck);
    assert_eq!(r.told(), [Told::StuckOn(Lasting::Key)]);
    assert!(r.fakes.write.calls().is_empty());
    assert!(r.actions().is_empty());
}

#[test]
fn a_repository_that_refuses_the_bot_goes_to_the_user_after_three_tries() {
    let r = rig("git-denied");
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    for _ in 0..3 {
        r.fakes.publish.enqueue(Err(BuildFailure {
            reason: "git_denied",
        }));
    }
    for n in 0..3 {
        assert_eq!(r.run_and_end(), RecipeOutcome::Failed, "{n}");
        assert_eq!(r.item().state, State::Review, "{n}");
    }
    assert_eq!(r.run_and_end(), RecipeOutcome::Blocked);
    assert_eq!(r.item().state, State::Stuck);
    assert_eq!(r.told(), [Told::StuckOn(Lasting::Access)]);
    assert_eq!(
        r.actions(),
        ["push", "push", "push", "label:notchling:stuck"]
    );
    assert_eq!(r.fakes.write.calls().len(), 1);
}

#[test]
fn a_stuck_issue_nobody_wants_any_more_gets_no_label() {
    let r = rig("stuck-gone");
    r.wrote("h1", false);
    for n in 0..3 {
        assert_eq!(r.run_and_end(), RecipeOutcome::Failed, "{n}");
        assert_eq!(r.item().state, State::Building, "{n}");
    }
    r.pre.enqueue(Gate0::Refused(Reason::NotOpen));
    assert_eq!(r.run_and_end(), RecipeOutcome::Blocked);
    assert_eq!(r.item().state, State::Stuck);
    assert_eq!(r.told(), [Told::Stuck]);
    assert!(r.actions().is_empty());
}

#[test]
fn an_issue_github_does_not_show_the_bot_names_the_access_after_three_tries() {
    for (error, reason) in [
        (Error::Forbidden, "github_forbidden"),
        (Error::NotFound, "github_not_found"),
    ] {
        let r = rig(reason);
        r.ready_to_publish();
        let github = Arc::new(FakeGitHub::fake());
        let issue = "repos/owner/repo/issues/7";
        github.transport().fail(issue, error);
        let run = |outcome: Outcome| {
            let mut parts = r.parts(None);
            Arc::get_mut(&mut parts).unwrap().preflight =
                Arc::new(GithubPreflight(github.clone(), r.store.clone()));
            let ran = r.run_on(Flavor::Feature, parts, CancelToken::new());
            let run = format!("run-{}", r.runs.lock().unwrap());
            let now = r.clock.now_ms_for_tests();
            r.store.end_run(&run, now, outcome).unwrap();
            r.clock.advance(1);
            (ran, r.store.run_note(&run).unwrap())
        };
        for n in 0..3 {
            let (ran, note) = run(Outcome::Failed);
            assert_eq!(ran, RecipeOutcome::Failed, "{reason} {n}");
            assert_eq!(note.as_deref(), Some(reason), "{n}");
        }
        assert_eq!(run(Outcome::Pass).0, RecipeOutcome::Blocked, "{reason}");
        assert_eq!(r.told(), [Told::StuckOn(Lasting::Access)], "{reason}");
        assert!(r.fakes.write.calls().is_empty(), "{reason}");
    }
}

struct Logged {
    fakes: Arc<BuildFakes>,
    store: Arc<BotStore>,
    outputs: Arc<OutputStore>,
}

impl Checks for Logged {
    fn check(&self, request: CheckRequest) -> Result<ChecksResult, BuildFailure> {
        for (name, text) in [
            ("clippy.log", "error: the count is off\nerror: aborting\n"),
            ("fmt.log", "nothing to see\n"),
        ] {
            let new = NewOutput {
                kind: crate::bots_checks::LOG_KIND,
                mime: "text/plain",
                run: request.item.run.as_deref().unwrap(),
                item: Some(ITEM),
                bot: "builder",
                project: "proj",
                trust: Trust::Bot,
                created_ms: 1,
            };
            let extra = Extra {
                name: Some(name),
                ..Extra::default()
            };
            self.outputs
                .save(&self.store, &new, &extra, text.as_bytes())
                .unwrap();
        }
        self.fakes.check(request)
    }
}

#[test]
fn the_writer_that_fixes_a_failed_check_reads_the_end_of_its_log() {
    let r = rig("log-end");
    r.wrote("h1", false);
    r.full(Some("clippy"));
    r.wrote("h2", false);
    r.full(Some("deny"));
    r.wrote("h3", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    let mut parts = r.parts(None);
    let outputs = parts.outputs.clone();
    Arc::get_mut(&mut parts).unwrap().checks = Arc::new(Logged {
        fakes: r.fakes.clone(),
        store: r.store.clone(),
        outputs,
    });
    assert_eq!(
        r.run_on(Flavor::Feature, parts, CancelToken::new()),
        RecipeOutcome::Pass
    );
    let calls = r.fakes.write.calls();
    assert_eq!(calls[1].feedback.len(), 1);
    let note = &calls[1].feedback[0];
    assert!(note.starts_with("clippy\n"), "{note}");
    assert!(note.ends_with("error: the count is off\nerror: aborting"));
    assert!(!note.contains("nothing to see"));
    assert_eq!(calls[2].feedback, ["deny"]);
}

fn paid_until_stuck(r: &Rig) -> usize {
    for _ in 0..30 {
        r.fakes.budget.enqueue(Ok(BudgetResult {
            five_hour_share: 0.1,
            week_share: 0.2,
            bot_week_share: 0.05,
            resets_at: None,
        }));
        r.fakes.write.enqueue(Err(BuildFailure { reason: "limit" }));
        r.run_and_end();
        if r.item().state == State::Stuck {
            return r.fakes.write.calls().len();
        }
        assert_eq!(r.item().state, State::Parked(Resume::Building));
        assert_eq!(r.item().detail.as_deref(), Some("limit"));
        r.wake_up();
    }
    panic!("paid without an end");
}

#[test]
fn a_task_that_always_ends_on_the_usage_limit_is_not_paid_without_an_end() {
    let r = rig("limit-writer");
    assert_eq!(paid_until_stuck(&r), 6);

    let r = rig("limit-step-up");
    for head in ["h1", "h2", "h3"] {
        r.wrote(head, false);
        r.full(Some("clippy"));
    }
    assert_eq!(paid_until_stuck(&r), 3 + 4);
    let calls = r.fakes.write.calls();
    assert!(calls[3..].iter().all(|w| w.step == Detail::StepUp));
}

#[path = "build_stop_tests.rs"]
mod stop_tests;

#[path = "build_here_tests.rs"]
mod here_tests;

struct Finds(Arc<BuildFakes>);

impl Publish for Finds {
    fn publish(&self, request: PublishRequest) -> Result<PublishResult, BuildFailure> {
        self.0.publish(request)
    }

    fn secret_found(&self, item: &str) -> Option<String> {
        (item == ITEM).then(|| "mail-login".to_string())
    }
}

#[test]
fn a_secret_in_the_change_is_told_with_the_name_of_its_entry() {
    for named in [true, false] {
        let r = rig(&format!("secret-{named}"));
        r.wrote("h1", false);
        r.full(None);
        r.reviewed(ReviewVerdict::Merge);
        r.fakes.publish.enqueue(Err(BuildFailure {
            reason: "secret_in_change",
        }));
        let finds = named.then(|| Arc::new(Finds(r.fakes.clone())) as Arc<dyn Publish>);
        let parts = r.parts(finds);
        let outcome = r.run_on(Flavor::Feature, parts, CancelToken::new());
        assert_eq!(outcome, RecipeOutcome::Blocked);
        assert_eq!(r.item().state, State::Stuck);
        let told = match named {
            true => Told::StuckOnEntry("mail-login".to_string()),
            false => Told::StuckOn(Lasting::Secret),
        };
        assert_eq!(r.told(), [told]);
    }
}

#[test]
fn a_ci_that_never_reports_is_told_as_that() {
    let r = rig("ci-silent");
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    for n in 0..3 {
        r.published(2);
        for _ in 0..500 {
            r.ci.enqueue(Ok(Ci::Pending));
        }
        assert_eq!(r.run_and_end(), RecipeOutcome::Failed, "{n}");
        assert!(r.told().is_empty(), "{n}");
    }
    assert_eq!(r.run_and_end(), RecipeOutcome::Blocked);
    assert_eq!(r.item().state, State::Stuck);
    assert_eq!(r.told(), [Told::StuckOn(Lasting::Ci)]);
}
