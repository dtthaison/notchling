use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::ask_testkit::until;
use crate::bots_build_notices::Told;
use crate::bots_dispatch::{Dispatcher, Parts};
use crate::bots_plan::{PlanParts, PlanQueue, PlanRecipe, PlanTiming};
use crate::bots_plan_card::{PlanApply, RealPlanCards};
use crate::bots_plan_next::Next;
use crate::bots_plan_notices::{Blocked, FakePlanNotices};
use crate::bots_ports::{FixedJitter, NoCards, NoNotices};
use crate::bots_worktrees::PlanWorktrees;
use crate::consent_ops::ConsentOps;
use crate::inbox_ops::InboxOps;
use crate::switches::Switches;
use notchling_engine::consent::{Consent, ConsentStore, PLAN};
use notchling_work::bots::grants::{default_powers, step_up_pick, writer_pick};
use notchling_work::bots::outputs::{NewOutput, Trust};
use notchling_work::bots::reports::Report;
use notchling_work::bots::worktrees::{Worktree, WorktreeError};
use notchling_work::bots::Detail;
use notchling_work::github::GitHub;
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;

#[path = "level_path_tests.rs"]
mod levels;

const MINUTE: i64 = 60_000;
const WAIT: Duration = Duration::from_secs(30);
const BEFORE: &str = "# Repo\n\nIt shows 2 notches.\n";
const AFTER: &str = "# Repo\n\nIt shows 1 notch.\n";

pub(super) fn docs_plan(size: &str) -> Value {
    json!({"v": 1, "goal": "Say how many notches there are", "kind": "docs",
        "where": ["README.md"], "adds": [], "doneWhen": ["The README says 1 notch"],
        "agentPath": "Nothing to run", "outOfScope": ["The app"], "size": size, "split": []})
}

struct Seeded {
    trees: BotWorktrees,
    base: String,
}

impl PlanWorktrees for Seeded {
    fn prepare(
        &self,
        organization: &str,
        repo: &Repo,
        item: &str,
        base: Option<&str>,
        record: &dyn Fn(&Worktree) -> bool,
    ) -> Result<Worktree, WorktreeError> {
        let base = base.unwrap_or(&self.base);
        self.trees
            .prepare(organization, repo, item, Some(base), record)
    }

    fn tracked(&self, tree: &Worktree) -> Option<Vec<String>> {
        self.trees.tracked(tree)
    }
}

#[derive(Default)]
struct Seat {
    starts: Mutex<Vec<PlanStart>>,
}

impl Seat {
    fn take(&self, start: &PlanStart) -> Opened {
        let mut starts = self.starts.lock().unwrap();
        starts.push(start.clone());
        Opened {
            job: format!("job-{}", starts.len()),
            session: format!("session-{}", starts.len()),
            pid: None,
        }
    }

    fn last(&self) -> PlanStart {
        self.starts.lock().unwrap().last().cloned().expect("opened")
    }

    fn count(&self) -> usize {
        self.starts.lock().unwrap().len()
    }
}

struct PlannerModel {
    seat: Seat,
    store: Arc<BotStore>,
    outputs: Arc<OutputStore>,
    plan: Value,
}

impl PlanSession for PlannerModel {
    fn open(&self, start: &PlanStart, _cancel: &CancelToken) -> Result<Opened, PlanError> {
        Ok(self.seat.take(start))
    }

    fn send(&self, _opened: &Opened, _text: &str) -> Result<(), PlanError> {
        let start = self.seat.last();
        let new = NewOutput {
            kind: "spec",
            mime: "application/json",
            run: &start.run,
            item: Some(&start.item),
            bot: "planner",
            project: "proj",
            trust: Trust::Bot,
            created_ms: 1,
        };
        let sha = self
            .outputs
            .put(&self.store, &new, self.plan.to_string().as_bytes())
            .unwrap();
        let report = Report {
            run: start.run,
            item: start.item,
            outcome: "pass".into(),
            summary: String::new(),
            result_sha: Some(sha),
            question: None,
            choices: None,
            at: 1,
        };
        self.store.put_report(&report, "bot").unwrap();
        Ok(())
    }

    fn alive(&self, _opened: &Opened) -> bool {
        true
    }

    fn stop(&self, _opened: &Opened) {}
}

struct WriterModel {
    seat: Seat,
    store: Arc<BotStore>,
    also: Option<&'static str>,
    then: Mutex<Option<Hook>>,
    read: Mutex<String>,
}

impl PlanSession for WriterModel {
    fn open(&self, start: &PlanStart, _cancel: &CancelToken) -> Result<Opened, PlanError> {
        Ok(self.seat.take(start))
    }

    fn send(&self, _opened: &Opened, text: &str) -> Result<(), PlanError> {
        let start = self.seat.last();
        let marker = text
            .split(&format!("notchling work task add {} \"", start.item))
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .expect("the brief names the marker")
            .to_string();
        *self.read.lock().unwrap() = text.to_string();
        std::fs::write(start.folder.join("README.md"), AFTER).unwrap();
        if let Some(path) = self.also {
            std::fs::write(start.folder.join(path), "more\n").unwrap();
        }
        self.store
            .add_task(&Task {
                item: start.item.clone(),
                id: format!("t{}", self.seat.count()),
                title: marker,
                status: TaskStatus::Done,
                order: 1,
            })
            .unwrap();
        if let Some(then) = &*self.then.lock().unwrap() {
            then();
        }
        Ok(())
    }

    fn alive(&self, _opened: &Opened) -> bool {
        true
    }

    fn stop(&self, _opened: &Opened) {}
}

struct Office {
    _dir: tempfile::TempDir,
    seed: PathBuf,
    base: String,
    store: Arc<BotStore>,
    clock: Arc<FakeClock>,
    consent: Arc<ConsentOps>,
    planner: Arc<PlannerModel>,
    writer: Arc<WriterModel>,
    machine: Arc<Machine>,
    delegate: Arc<FakeDelegate>,
    wire: Arc<Wire>,
    write: Arc<FakeWrite>,
    plan_notices: Arc<FakePlanNotices>,
    build_notices: Arc<FakeBuildNotices>,
    dispatcher: Arc<Dispatcher>,
}

impl Drop for Office {
    fn drop(&mut self) {
        self.dispatcher.close();
        self.consent.close();
    }
}

fn serve(gh: &FakeGitHub) {
    let t = gh.transport();
    let issue = json!({"number": 7, "state": "open", "updated_at": "2026-11-08T12:00:00Z",
        "labels": [{"name": "notchling:queued"}, {"name": "documentation"}],
        "title": "Fix the count", "body": "text", "user": {"login": "owner"}});
    let empty: [(&str, &str); 3] = [
        (
            "repos/owner/repo/issues/7/timeline?per_page=100&page=2",
            "[]",
        ),
        ("repos/owner/repo/pulls?", "[]"),
        (STATUS_ROUTE, r#"{"statuses":[]}"#),
    ];
    for (route, body) in empty {
        t.ok(route, body, None);
    }
    t.ok("repos/owner/repo/issues/7", &issue.to_string(), None);
    t.ok(
        "repos/owner/repo/issues?labels=notchling:queued",
        &json!([issue]).to_string(),
        None,
    );
    let queued = json!([{"event": "labeled", "created_at": "2026-11-08T10:00:00Z",
        "label": {"name": "notchling:queued", "color": "ededed"},
        "actor": {"login": "owner", "type": "User"}}]);
    t.ok(
        "repos/owner/repo/issues/7/timeline?per_page=100&page=1",
        &queued.to_string(),
        None,
    );
    let edits = json!({"data": {"repository": {"issue": {"lastEditedAt": null,
        "userContentEdits": {"nodes": [], "pageInfo": {"hasNextPage": false}}}}}});
    t.ok("graphql", &edits.to_string(), None);
    t.ok("repos/owner/repo/commits/", GREEN, None);
}

fn repository(root: &Path) -> (PathBuf, PathBuf, String) {
    let seed = root.join("seed");
    std::fs::create_dir_all(seed.join("tools/guard")).unwrap();
    std::fs::write(
        seed.join("tools/guard/zones.json"),
        r#"{"auto":["crates/**"],"new_files_only":[]}"#,
    )
    .unwrap();
    std::fs::write(seed.join("README.md"), BEFORE).unwrap();
    git(root, &["init", "-q", "-b", "main", "seed"]);
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-q", "-m", "base"]);
    let base = git(&seed, &["rev-parse", "HEAD"]);
    let remote = root.join("remote.git");
    git(root, &["init", "-q", "--bare", "remote.git"]);
    git(&seed, &["push", "-q", remote.to_str().unwrap(), "main"]);
    let org = root.join("data/bots/clones/org");
    std::fs::create_dir_all(&org).unwrap();
    git(
        &org,
        &[
            "init",
            "-q",
            "--bare",
            "--template=",
            "-b",
            "main",
            "owner-repo.git",
        ],
    );
    let clone = org.join("owner-repo.git");
    let address = notchling_engine::forge::github::links::clone_address("owner/repo");
    git(
        &clone,
        &["config", "--local", "remote.origin.url", &address],
    );
    git(
        &clone,
        &[
            "fetch",
            "-q",
            "--no-tags",
            remote.to_str().unwrap(),
            "+refs/heads/main:refs/remotes/origin/main",
        ],
    );
    (seed, remote, base)
}

fn installed_by_an_older_version(store: &BotStore) {
    let chosen = ["planner".to_string(), "builder".to_string()];
    for (instance, mut grant) in templates::find("maintainer")
        .unwrap()
        .instances("proj", "org", &chosen)
    {
        grant.card_id = "c1".into();
        grant.expires_at = i64::MAX;
        store.upsert_instance(&instance).unwrap();
        store.upsert_grant(&grant).unwrap();
    }
    let powers = default_powers(writer_pick(), step_up_pick());
    assert!(store
        .set_grant_powers("builder", "proj", "c1", &powers, 1)
        .unwrap());
}

fn office(plan: Value, also: Option<&'static str>) -> Office {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let data = root.join("data");
    let (seed, remote, base) = repository(&root);
    std::fs::create_dir_all(root.join("publish")).unwrap();

    let store = Arc::new(BotStore::in_memory_for_tests());
    store
        .set_project_repo(&ProjectRepo {
            project: "proj".into(),
            repo: "owner/repo".into(),
            root: seed.to_string_lossy().into_owned(),
            trusted: vec![],
        })
        .unwrap();
    installed_by_an_older_version(&store);

    let github = Arc::new(FakeGitHub::fake());
    serve(&github);
    let write = Arc::new(FakeWrite::new("owner/repo"));
    write.add_issue(7, "text", "owner");
    let wire = Arc::new(Wire {
        write: write.clone(),
        remote,
        sent: Mutex::new(Vec::new()),
        ends: Mutex::new(None),
        pushed: Mutex::new(None),
    });
    let clock = FakeClock::at(36_000_000);
    let ticking = clock.clone();
    let now: crate::bots_ops::Clock = Arc::new(move || ticking.now_ms());
    let room = Arc::new(FakeRoom::default());
    let consent = ConsentOps::with_clock(
        Arc::new(ConsentStore::in_memory_for_tests()),
        room.clone(),
        Some(InboxOps::new(root.join("inbox"), room)),
        None,
        now.clone(),
    );
    consent.start();
    let plan_notices = FakePlanNotices::new();
    let bots_on = SwitchFlag::in_memory("bots", "Bots are off.", true);
    let allowed = PlanApply::new(
        store.clone(),
        github.clone(),
        plan_notices.clone(),
        [bots_on.clone(), bots_on.clone()],
        now.clone(),
    );
    consent.register(PLAN, allowed);
    let cards = Arc::new(RealPlanCards::new(consent.clone()));

    let outputs = Arc::new(OutputStore::new(&data));
    let fences = Arc::new(FenceDir::new(&data));
    let planner = Arc::new(PlannerModel {
        seat: Seat::default(),
        store: store.clone(),
        outputs: outputs.clone(),
        plan,
    });
    let writer = Arc::new(WriterModel {
        seat: Seat::default(),
        store: store.clone(),
        also,
        then: Mutex::new(None),
        read: Mutex::new(String::new()),
    });
    let build_notices = FakeBuildNotices::new();
    let machine = Arc::new(Machine::default());
    let delegate = Arc::new(FakeDelegate::default().with_picks(
        "review-final",
        &[("claude".into(), "opus-x".into(), "high".into())],
    ));
    delegate.reply(Ok(MERGE.into()));

    let trees = Arc::new(BotWorktrees::new(&data));
    let publish = RealPublish::new(
        store.clone(),
        AppClient::new(wire.clone()),
        Arc::new(FakeKeys),
        [
            bots_on,
            SwitchFlag::in_memory("vault", "The vault is off.", true),
        ],
        root.join("publish"),
        now,
    )
    .with_remote(format!("file://{}", wire.remote.display()));
    let builders = parts(BuildEdges {
        store: store.clone(),
        outputs: outputs.clone(),
        github: github.clone(),
        publish: Arc::new(publish),
        checks: machine.clone(),
        commits: Arc::new(RealCommits {
            trees: trees.clone(),
            store: store.clone(),
        }),
        trees,
        session: writer.clone(),
        fences: fences.clone(),
        delegate: delegate.clone(),
        limits: Arc::new(Usable),
        usage: Arc::new(NoUsage),
        notices: build_notices.clone(),
        clock: clock.clone(),
        hook_command: "hook".to_string(),
        clones: data.join("bots/clones"),
        timing: BuildTiming {
            ci_poll: Duration::from_millis(1),
            ci_limit: Duration::from_secs(5),
        },
    });
    let reads: Arc<dyn GitHub> = github;
    let plans = PlanRecipe::new(PlanParts {
        github: reads.clone(),
        session: planner.clone(),
        fences,
        outputs,
        cards: cards.clone(),
        notices: plan_notices.clone(),
        worktrees: Arc::new(Seeded {
            trees: BotWorktrees::new(&data),
            base: base.clone(),
        }),
        hook_command: "hook".to_string(),
    })
    .with_timing(PlanTiming {
        limit: Duration::from_secs(5),
        poll: Duration::from_millis(5),
    });
    let recipes = Recipes::new()
        .with(Arc::new(
            PlanQueue::new(reads).with_notices(plan_notices.clone()),
        ))
        .with(Arc::new(plans));
    let switches = Arc::new(Switches::off());
    switches.bots.set(true);
    let dispatcher = Dispatcher::new(Parts {
        store: store.clone(),
        clock: clock.clone(),
        limits: Arc::new(Usable),
        recipes: Arc::new(with_builders(recipes, &builders)),
        notices: Arc::new(NoNotices),
        cards: Arc::new(NoCards),
        plans: cards,
        jitter: Arc::new(FixedJitter(MINUTE)),
        switches,
        events: None,
    });
    dispatcher.bind_bot_filter(Arc::new(templates::bot_runs));
    dispatcher.listen();
    Office {
        _dir: dir,
        seed,
        base,
        store,
        clock,
        consent,
        planner,
        writer,
        machine,
        delegate,
        wire,
        write,
        plan_notices,
        build_notices,
        dispatcher,
    }
}

impl Office {
    fn go(&self, later: i64) -> u32 {
        self.clock.advance(later);
        let fired = self.dispatcher.tick().fired;
        assert!(self.dispatcher.wait_idle(WAIT));
        fired
    }

    fn item(&self) -> WorkItem {
        let mut items = self.store.list_items(Some("proj"), None).unwrap();
        assert_eq!(items.len(), 1);
        items.remove(0)
    }

    fn card(&self) -> Consent {
        let mut rows = self.consent.store().open_rows().unwrap();
        assert_eq!(rows.len(), 1);
        rows.remove(0)
    }

    fn planned(&self) -> Consent {
        self.dispatcher.reconcile();
        assert_eq!(self.go(0), 0);
        assert!(self.go(5 * MINUTE) >= 1);
        if self.item().state == State::Queued {
            assert_eq!(self.go(MINUTE / 2), 1);
        }
        let item = self.item();
        assert_eq!(
            item.state,
            State::WaitingForYou(Ask::Plan),
            "{:?}",
            item.detail
        );
        self.card()
    }

    fn allow(&self, card: &Consent) {
        self.consent
            .decide(&card.id, true, None, "mac", None)
            .unwrap();
        until("the allowed plan starts the build", || {
            self.item().state == State::Building
        });
    }

    fn untouched(&self) -> bool {
        self.wire.sent.lock().unwrap().is_empty() && branch_at(&self.wire.remote).is_none()
    }

    fn main_in_remote(&self) -> String {
        git(&self.wire.remote, &["rev-parse", "refs/heads/main"])
    }
}

#[test]
fn a_labelled_docs_issue_becomes_one_changed_line_in_a_ready_pull_request() {
    let o = office(docs_plan("S"), None);
    assert!(o.store.list_triggers("planner", "proj").unwrap().is_empty());
    assert!(o.store.list_triggers("builder", "proj").unwrap().is_empty());
    let card = o.planned();
    assert_eq!(card.change["kind"], "docs");
    assert_eq!(card.change["where"], json!(["README.md"]));
    assert_eq!(card.change["protected"], json!(["README.md"]));
    let plan = o.planner.seat.last();
    assert!(!plan.write);

    assert_eq!(o.go(MINUTE), 0);
    assert_eq!(o.writer.seat.count(), 0);
    assert!(o.untouched());

    o.allow(&card);
    assert_eq!(o.go(MINUTE / 2), 1);
    let item = o.item();
    assert_eq!(item.state, State::WaitingForYou(Ask::Merge), "{item:?}");
    assert_eq!(item.detail.as_deref(), Some("ready"));
    assert_eq!(item.kind, "docs");

    let start = o.writer.seat.last();
    assert!(start.write);
    assert!(start
        .folder
        .ends_with(format!("bots/worktrees/{}", item.id)));
    let head = branch_at(&o.wire.remote).expect("pushed");
    let changed = git(&o.wire.remote, &["diff", "--numstat", &o.base, &head, "--"]);
    assert_eq!(changed, "1\t1\tREADME.md");
    assert_eq!(o.main_in_remote(), o.base);
    assert_eq!(
        std::fs::read_to_string(o.seed.join("README.md")).unwrap(),
        BEFORE
    );

    let pulls = o.write.pulls();
    assert_eq!(pulls.len(), 1);
    assert_eq!(pulls[0]["head"]["ref"], BRANCH);
    assert_eq!(pulls[0]["draft"], false);
    assert!(pulls[0]["merged_at"].is_null());
    let number = pulls[0]["number"].as_u64().unwrap();
    assert!(o
        .write
        .labels(number)
        .contains(&"notchling:ready".to_string()));
    assert_eq!(o.delegate.asked().len(), 1);
    assert!(o.machine.seen.lock().unwrap().is_empty());
    let acts = o.write.acts();
    assert!(
        acts.iter().all(|(_, route)| !route.contains("merge")),
        "{acts:?}"
    );
    assert_eq!(
        o.plan_notices.told(),
        [(item.id.clone(), Blocked::Allowed(Next::Starts))]
    );
    assert!(o.build_notices.told().is_empty());

    assert_eq!(o.go(5 * MINUTE), 1);
    assert_eq!(o.planner.seat.count(), 1);
    assert_eq!(o.writer.seat.count(), 1);
}

#[test]
fn a_plan_too_large_for_the_builder_is_told_before_anyone_is_asked_to_allow_it() {
    let o = office(docs_plan("M"), None);
    o.dispatcher.reconcile();
    o.go(0);
    for _ in 0..3 {
        o.go(5 * MINUTE);
    }
    let item = o.item();
    assert_eq!(item.state.as_text(), "blocked:planning", "{item:?}");
    assert_eq!(item.detail.as_deref(), Some("too_big"));
    assert!(o.consent.store().open_rows().unwrap().is_empty());
    assert_eq!(
        o.plan_notices.told(),
        [(item.id.clone(), Blocked::TooBig(7))]
    );
    assert_eq!(o.planner.seat.count(), 1);
    assert_eq!(o.writer.seat.count(), 0);
    assert!(o.untouched());
}

#[test]
fn a_larger_plan_allowed_before_this_version_is_still_never_built() {
    let o = office(docs_plan("S"), None);
    let card = o.planned();
    o.allow(&card);
    let item = o.item();
    let large = docs_plan("M").to_string();
    o.store
        .set_spec(&item.id, Some(&large), Some("M"), 2)
        .unwrap();
    o.go(MINUTE / 2);
    let item = o.item();
    assert_eq!(item.state, State::WaitingForYou(Ask::Plan), "{item:?}");
    assert_eq!(item.detail.as_deref(), Some("too_big"));
    assert_eq!(
        o.build_notices.told(),
        vec![(item.id.clone(), Told::Waiting(Detail::TooBig))]
    );
    assert_eq!(o.writer.seat.count(), 0);
    assert!(o.untouched());
}

#[test]
fn a_docs_change_that_reaches_another_file_is_refused_at_the_commit_and_never_pushed() {
    for path in ["LICENSE", "AGENTS.md"] {
        let o = office(docs_plan("S"), Some(path));
        let card = o.planned();
        o.allow(&card);
        o.go(MINUTE / 2);
        let item = o.item();
        assert_eq!(item.state, State::Stuck, "{path} {item:?}");
        let told = o.build_notices.told();
        assert_eq!(told, [(item.id.clone(), Told::Stuck)], "{path}");
        assert_eq!(o.writer.seat.count(), 4, "{path}");
        let again = o.writer.read.lock().unwrap().clone();
        let refused = format!("{path}: the Builder may not change this file");
        assert!(again.contains(&refused), "{path} {again}");
        assert!(o.delegate.asked().is_empty(), "{path}");
        assert!(branch_at(&o.wire.remote).is_none(), "{path}");
        assert!(o.write.pulls().is_empty(), "{path}");
        assert_eq!(o.main_in_remote(), o.base);
    }
}
