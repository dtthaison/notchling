use super::*;
use crate::bots_plan_notices::blocked_item;
use crate::github_watch::read::{KEY_DENIED, VAULT_OFF};
use notchling_work::bots::preflight::{Reason, STUCK};

struct NoTree(WorktreeError);

impl PlanWorktrees for NoTree {
    fn prepare(
        &self,
        _organization: &str,
        _repo: &Repo,
        _item: &str,
        _base: Option<&str>,
        _record: &dyn Fn(&Worktree) -> bool,
    ) -> Result<Worktree, WorktreeError> {
        Err(self.0)
    }

    fn tracked(&self, _tree: &Worktree) -> Option<Vec<String>> {
        None
    }
}

fn look(r: &Rig, run: &str) -> Option<String> {
    look_at(r, run, r.gh.clone())
}

fn look_at(r: &Rig, run: &str, github: Arc<FakeGitHub>) -> Option<String> {
    let mut ctx = ctx(r);
    ctx.run.id = run.to_string();
    ctx.run.idem_key = run.to_string();
    r.store.start_run(&ctx.run).unwrap();
    let queue = PlanQueue::new(github).with_notices(r.notices.clone());
    assert_eq!(queue.run(ctx, CancelToken::new()), RecipeOutcome::Pass);
    assert!(r.store.list_items(Some("p"), None).unwrap().is_empty());
    r.store.run_note(run).unwrap()
}

fn plan_once(r: &Rig, recipe: PlanRecipe) -> Option<String> {
    let mut ctx = ctx(r);
    ctx.run.item = Some("w-1".to_string());
    r.store.start_run(&ctx.run).unwrap();
    assert_eq!(recipe.run(ctx, CancelToken::new()), RecipeOutcome::Failed);
    r.store.run_note("run-q").unwrap()
}

fn recipe_over(r: &Rig, worktrees: Arc<dyn PlanWorktrees>) -> PlanRecipe {
    PlanRecipe::new(PlanParts {
        github: r.gh.clone(),
        session: r.session.clone(),
        fences: r.fences.clone(),
        outputs: r.outputs.clone(),
        cards: r.cards.clone(),
        notices: r.notices.clone(),
        worktrees,
        hook_command: "notchling hook".to_string(),
    })
    .with_timing(setup().timing)
}

#[test]
fn the_queue_says_why_it_leaves_a_labelled_issue_alone() {
    let cases = [
        (
            "edited",
            Reason::Edited,
            Setup {
                edited: true,
                ..setup()
            },
        ),
        (
            "not_maintainer",
            Reason::NotMaintainer,
            Setup {
                labeler: "somebody",
                ..setup()
            },
        ),
        (
            "not_filed",
            Reason::NotFiled,
            Setup {
                author: "notchling-agents[bot]",
                ..setup()
            },
        ),
    ];
    for (code, reason, s) in cases {
        let r = rig(&format!("silent-{code}"), s);
        assert_eq!(look(&r, "run-1").as_deref(), Some(&*format!("#5 {code}")));
        r.clock.advance(5 * 60_000);
        look(&r, "run-2");
        let told = r.notices.told();
        assert_eq!(told.len(), 2, "{code}");
        assert_eq!(told[0], told[1], "{code}");
        assert_eq!(told[0].1, Blocked::Refused(5, reason), "{code}");
    }
}

#[test]
fn a_stuck_issue_is_left_alone_without_a_second_notice() {
    let r = rig("silent-stuck", setup());
    let gh = Arc::new(FakeGitHub::fake());
    gh.transport().ok(
        "repos/dtthaison/r/issues/5",
        &json!({"number": 5, "state": "open", "updated_at": T3,
            "labels": [{"name": QUEUED}, {"name": STUCK}], "title": TITLE, "body": BODY,
            "user": {"login": OWNER}})
        .to_string(),
        None,
    );
    serve(&gh, &setup());
    assert_eq!(look_at(&r, "run-1", gh).as_deref(), Some("#5 stuck"));
    assert!(r.notices.told().is_empty());
}

#[test]
fn a_refused_issue_is_named_with_what_to_do() {
    let item = WorkItem::new("w-1", "p", "docs", TITLE, 1);
    let said = |reason| blocked_item(&item, Blocked::Refused(5, reason), 1);
    for reason in [Reason::Edited, Reason::NotMaintainer, Reason::NotFiled] {
        let card = said(reason);
        assert!(card.title.contains("#5"), "{}", card.title);
        assert!(card.id.contains(reason.code()), "{}", card.id);
    }
    assert!(said(Reason::Edited).detail.contains(QUEUED));
    assert_eq!(said(Reason::Renamed).detail, said(Reason::Edited).detail);
    assert_ne!(
        said(Reason::NotMaintainer).detail,
        said(Reason::Edited).detail
    );
    assert_ne!(said(Reason::NotFiled).detail, said(Reason::Edited).detail);
}

fn no_answer(r: &Rig, run: &str, why: &'static str) {
    let gh = FakeGitHub::fake();
    gh.transport().fail(
        "repos/dtthaison/r/issues?labels=notchling:queued",
        Error::Unavailable(why),
    );
    let mut ctx = ctx(r);
    ctx.run.id = run.to_string();
    ctx.run.idem_key = run.to_string();
    r.store.start_run(&ctx.run).unwrap();
    let queue = PlanQueue::new(Arc::new(gh)).with_notices(r.notices.clone());
    assert_eq!(queue.run(ctx, CancelToken::new()), RecipeOutcome::Failed);
}

#[test]
fn a_queue_without_the_bots_key_is_told_once_a_day() {
    let r = rig("silent-key", setup());
    no_answer(&r, "run-1", VAULT_OFF);
    r.clock.advance(5 * 60_000);
    no_answer(&r, "run-2", VAULT_OFF);
    r.clock.advance(24 * HOUR);
    no_answer(&r, "run-3", KEY_DENIED);
    let told = r.notices.told();
    assert_eq!(told.len(), 3);
    assert!(told.iter().all(|(_, why)| *why == Blocked::Key));
    assert_eq!(told[0].0, told[1].0);
    assert_ne!(told[1].0, told[2].0);
    no_answer(&r, "run-4", "the network");
    assert_eq!(r.notices.told().len(), 3);
    let card = blocked_item(&WorkItem::new("w-1", "p", "docs", "", 1), Blocked::Key, 1);
    assert!(card.detail.contains("Secret Vault"), "{}", card.detail);
}

#[test]
fn a_project_without_a_repository_leaves_its_reason_with_the_run() {
    let r = rig("silent-repo", setup());
    let mut queued = ctx(&r);
    queued.instance.project = "no-repo".to_string();
    r.store.start_run(&queued.run).unwrap();
    let outcome = PlanQueue::new(r.gh.clone()).run(queued, CancelToken::new());
    assert_eq!(outcome, RecipeOutcome::Blocked);
    assert_eq!(
        r.store.run_note("run-q").unwrap().as_deref(),
        Some("no_repository")
    );
}

#[test]
fn a_plan_that_could_not_start_says_what_stopped_it() {
    let r = rig("silent-tree", setup());
    seed(&r, "w-1", State::Queued);
    let recipe = recipe_over(&r, Arc::new(NoTree(WorktreeError::Fetch)));
    assert_eq!(plan_once(&r, recipe).as_deref(), Some("worktree_fetch"));
}

#[test]
fn a_plan_that_can_not_be_read_says_which_part() {
    let mut bad = good();
    bad["where"] = json!(["not/tracked.rs"]);
    let r = rig(
        "silent-spec",
        Setup {
            script: vec![Step::Pass(bad)],
            ..setup()
        },
    );
    seed(&r, "w-1", State::Queued);
    let trees = Arc::new(FakeWorktrees(r._dir.0.join("data")));
    let recipe = recipe_over(&r, trees);
    assert_eq!(plan_once(&r, recipe).as_deref(), Some("bad_plan: where"));
}

#[test]
fn a_session_that_ends_without_a_plan_says_so() {
    let r = rig(
        "silent-session",
        Setup {
            script: vec![Step::Silent],
            ..setup()
        },
    );
    seed(&r, "w-1", State::Queued);
    let trees = Arc::new(FakeWorktrees(r._dir.0.join("data")));
    let recipe = recipe_over(&r, trees);
    let note = plan_once(&r, recipe).unwrap();
    assert!(["no_report", "out_of_time"].contains(&&*note), "{note}");
}
