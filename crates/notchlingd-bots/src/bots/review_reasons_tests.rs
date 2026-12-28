use super::*;
use notchling_work::bots::review_state::ProjectRepo;

fn empty_trust_rig() -> Rig {
    let rig = Rig::new();
    rig.store
        .set_project_repo(&ProjectRepo {
            project: "p1".into(),
            repo: "octo/hello".into(),
            root: rig.dir.to_string_lossy().into_owned(),
            trusted: vec![],
        })
        .unwrap();
    rig
}

#[test]
fn empty_pass_for_bot_drafts_says_why_it_found_nothing_to_review() {
    let rig = empty_trust_rig();
    let mut pr1 = spec(1, SHA_A);
    pr1.author = "notchling-agents[bot]";
    pr1.draft = true;
    let mut pr2 = spec(2, SHA_B);
    pr2.author = "notchling-agents[bot]";
    pr2.draft = true;
    rig.list(&[pr1, pr2], Some("W/\"e1\""));
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let ctx = rig.ctx("r1");
    rig.store.start_run(&ctx.run).unwrap();
    let outcome = rig.recipe(reviewer.clone()).run(ctx, CancelToken::new());
    assert_eq!(outcome, RecipeOutcome::Pass);
    assert!(reviewer.calls().is_empty());
    let poll = rig.store.poll("reviewer", "p1").unwrap();
    assert_eq!(poll.etag.as_deref(), Some("W/\"e1\""));
    assert_eq!(poll.state, "{\"seen\":{}}");
    let note = rig.store.run_note("r1").unwrap().expect("a note");
    assert!(note.contains("Nothing to review"), "{note}");
    assert!(note.contains("bot draft"), "{note}");
}

#[test]
fn empty_pass_for_untrusted_author_says_why_it_found_nothing() {
    let rig = empty_trust_rig();
    let mut pr = spec(1, SHA_A);
    pr.author = "notchling-agents[bot]";
    rig.list(&[pr], Some("W/\"e1\""));
    rig.github.transport().status(
        "repos/octo/hello/contents/.notchling/delivery.json",
        404,
        &[],
    );
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let ctx = rig.ctx("r1");
    rig.store.start_run(&ctx.run).unwrap();
    let outcome = rig.recipe(reviewer.clone()).run(ctx, CancelToken::new());
    assert_eq!(outcome, RecipeOutcome::Pass);
    assert!(reviewer.calls().is_empty());
    let note = rig.store.run_note("r1").unwrap().expect("a note");
    assert!(note.contains("Nothing to review"), "{note}");
    assert!(note.contains("untrusted"), "{note}");
}

#[test]
fn not_modified_pass_says_nothing_changed() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let recipe = rig.recipe(reviewer);
    rig.tick(&recipe, "r1");
    let ctx = rig.ctx("r2");
    rig.store.start_run(&ctx.run).unwrap();
    assert_eq!(recipe.run(ctx, CancelToken::new()), RecipeOutcome::Pass);
    let note = rig.store.run_note("r2").unwrap().expect("a note");
    assert!(note.contains("Nothing"), "{note}");
}

#[test]
fn fast_failure_paths_always_keep_a_plain_reason() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![Err(ReviewError::NoPick)]));
    let ctx = rig.ctx("r-nopick");
    rig.store.start_run(&ctx.run).unwrap();
    let recipe = rig.recipe(reviewer);
    assert_eq!(recipe.run(ctx, CancelToken::new()), RecipeOutcome::Failed);
    let note = rig
        .store
        .run_note("r-nopick")
        .unwrap()
        .expect("no pick note");
    assert!(!note.is_empty());

    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    for _ in 0..REVIEW_DAILY_CAP {
        rig.store
            .take_quota("project:p1", "review.model", REVIEW_DAILY_CAP, 1_000)
            .unwrap();
    }
    let ctx = rig.ctx("r-capped");
    rig.store.start_run(&ctx.run).unwrap();
    let recipe = rig.recipe(Arc::new(FakeReviewer::new(vec![reviewed(&[])])));
    assert_eq!(recipe.run(ctx, CancelToken::new()), RecipeOutcome::Pass);
    let note = rig
        .store
        .run_note("r-capped")
        .unwrap()
        .expect("capped note");
    assert!(
        note.to_lowercase().contains("today's reviews are used up"),
        "{note}"
    );

    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.github.transport().fail(
        &format!("{PULLS}/7"),
        Error::RateLimited(notchling_engine::github::Backoff { not_before: 60 }),
    );
    let ctx = rig.ctx("r-rate");
    rig.store.start_run(&ctx.run).unwrap();
    let recipe = rig.recipe(Arc::new(FakeReviewer::new(vec![reviewed(&[])])));
    assert_eq!(recipe.run(ctx, CancelToken::new()), RecipeOutcome::Failed);
    let note = rig.store.run_note("r-rate").unwrap().expect("rate note");
    assert!(note.to_lowercase().contains("rate"), "{note}");

    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.github
        .transport()
        .fail(&format!("{PULLS}/7"), Error::Timeout);
    let ctx = rig.ctx("r-diff");
    rig.store.start_run(&ctx.run).unwrap();
    let recipe = rig.recipe(Arc::new(FakeReviewer::new(vec![reviewed(&[])])));
    assert_eq!(recipe.run(ctx, CancelToken::new()), RecipeOutcome::Failed);
    let note = rig.store.run_note("r-diff").unwrap().expect("diff note");
    assert!(!note.is_empty());

    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let cancel = CancelToken::new();
    cancel.cancel();
    let ctx = rig.ctx("r-cancel");
    rig.store.start_run(&ctx.run).unwrap();
    let recipe = rig.recipe(Arc::new(FakeReviewer::new(vec![reviewed(&[])])));
    assert_eq!(recipe.run(ctx, cancel), RecipeOutcome::Failed);
    let note = rig
        .store
        .run_note("r-cancel")
        .unwrap()
        .expect("cancel note");
    assert!(note.to_lowercase().contains("cancel"), "{note}");

    let rig = Rig::new();
    let mut ctx = rig.ctx("r-norepo");
    ctx.instance.project = "other".into();
    rig.store.start_run(&ctx.run).unwrap();
    let recipe = rig.recipe(Arc::new(FakeReviewer::new(vec![])));
    assert_eq!(recipe.run(ctx, CancelToken::new()), RecipeOutcome::Blocked);
    let note = rig
        .store
        .run_note("r-norepo")
        .unwrap()
        .expect("blocked note");
    assert!(!note.is_empty());
}

#[test]
fn repeated_failures_notify_once_and_back_off_then_clear_on_success() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![
        Err(ReviewError::NoPick),
        Err(ReviewError::NoPick),
        Err(ReviewError::NoPick),
        Err(ReviewError::NoPick),
        reviewed(&[]),
        Err(ReviewError::NoPick),
    ]));
    let notices = Arc::new(FakeSetupNotices::default());
    let recipe = rig.recipe(reviewer.clone()).with_notices(notices.clone());

    let t0 = 1_000i64;
    let hour = 3_600_000i64;
    rig.clock.set(t0);
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Failed);
    assert_eq!(reviewer.calls().len(), 1);
    assert!(notices.repeated().is_empty());

    rig.clock.set(t0 + 60_000);
    let ctx = rig.ctx("r-wait");
    rig.store.start_run(&ctx.run).unwrap();
    assert_eq!(recipe.run(ctx, CancelToken::new()), RecipeOutcome::Pass);
    assert_eq!(reviewer.calls().len(), 1);
    let wait_note = rig.store.run_note("r-wait").unwrap().expect("wait note");
    assert!(wait_note.contains("waiting"), "{wait_note}");

    rig.clock.set(t0 + hour);
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Failed);
    assert_eq!(reviewer.calls().len(), 2);
    assert!(notices.repeated().is_empty());

    rig.clock.set(t0 + hour + hour);
    assert_eq!(rig.tick(&recipe, "r-wait-2"), RecipeOutcome::Pass);
    assert_eq!(reviewer.calls().len(), 2);

    rig.clock.set(t0 + 3 * hour);
    assert_eq!(rig.tick(&recipe, "r3"), RecipeOutcome::Failed);
    assert_eq!(reviewer.calls().len(), 3);
    assert_eq!(notices.repeated().len(), 1);
    assert_eq!(notices.repeated()[0].0, "p1");
    assert_eq!(notices.repeated()[0].2, 3);

    rig.clock.set(t0 + 7 * hour);
    assert_eq!(rig.tick(&recipe, "r4"), RecipeOutcome::Failed);
    assert_eq!(reviewer.calls().len(), 4);
    assert_eq!(notices.repeated().len(), 1);

    rig.clock.set(t0 + 15 * hour);
    assert!(notices.cleared().is_empty());
    assert_eq!(rig.tick(&recipe, "r5"), RecipeOutcome::Pass);
    assert_eq!(reviewer.calls().len(), 5);
    assert_eq!(notices.cleared(), vec!["p1"]);
    assert!(rig.store.has_review("p1", "octo/hello", 7, SHA_A).unwrap());

    let mut pr2 = spec(8, SHA_B);
    pr2.author = "octo";
    rig.list(&[spec(7, SHA_A), pr2], Some("W/\"e2\""));
    let _ = rig
        .github
        .open_pulls(&Repo::parse("octo/hello").unwrap(), None);
    rig.diff(8, DIFF);
    rig.clock.set(t0 + 20 * hour);
    assert_eq!(rig.tick(&recipe, "f1"), RecipeOutcome::Failed);
    rig.clock.set(t0 + 21 * hour);
    assert_eq!(rig.tick(&recipe, "f2"), RecipeOutcome::Failed);
    rig.clock.set(t0 + 23 * hour);
    assert_eq!(rig.tick(&recipe, "f3"), RecipeOutcome::Failed);
    assert_eq!(notices.repeated().len(), 2);
}

#[test]
fn unreadable_pull_list_counts_toward_repeated_failure_notice_with_plain_reason() {
    let rig = Rig::new();
    rig.github.transport().fail(PULLS, Error::Forbidden);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let notices = Arc::new(FakeSetupNotices::default());
    let recipe = rig.recipe(reviewer).with_notices(notices.clone());

    let run = |id: &str| {
        let ctx = rig.ctx(id);
        rig.store.start_run(&ctx.run).unwrap();
        recipe.run(ctx, CancelToken::new())
    };
    assert_eq!(run("p1"), RecipeOutcome::Failed);
    let note = rig.store.run_note("p1").unwrap().expect("note");
    assert_eq!(note, "GitHub refused the App's login.");
    assert!(notices.repeated().is_empty());

    assert_eq!(run("p2"), RecipeOutcome::Failed);
    assert!(notices.repeated().is_empty());

    assert_eq!(run("p3"), RecipeOutcome::Failed);
    assert_eq!(notices.repeated().len(), 1);
    assert_eq!(notices.repeated()[0].0, "p1");
    assert_eq!(notices.repeated()[0].1, "GitHub refused the App's login.");
    assert_eq!(notices.repeated()[0].2, 3);

    let net_rig = Rig::new();
    net_rig
        .github
        .transport()
        .fail(PULLS, Error::Unavailable("no network"));
    let net_recipe = net_rig.recipe(Arc::new(FakeReviewer::new(vec![reviewed(&[])])));
    let net_ctx = net_rig.ctx("p4");
    net_rig.store.start_run(&net_ctx.run).unwrap();
    assert_eq!(
        net_recipe.run(net_ctx, CancelToken::new()),
        RecipeOutcome::Failed
    );
    let net_note = net_rig.store.run_note("p4").unwrap().expect("net note");
    assert_eq!(net_note, "GitHub can't be reached.");
}

#[test]
fn daily_review_cap_is_not_a_failure_and_raises_no_notice() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    for _ in 0..REVIEW_DAILY_CAP {
        rig.store
            .take_quota("project:p1", "review.model", REVIEW_DAILY_CAP, 1_000)
            .unwrap();
    }
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let notices = Arc::new(FakeSetupNotices::default());
    let recipe = rig.recipe(reviewer).with_notices(notices.clone());
    for i in 1..=4 {
        let id = format!("cap-{i}");
        let ctx = rig.ctx(&id);
        rig.store.start_run(&ctx.run).unwrap();
        assert_eq!(recipe.run(ctx, CancelToken::new()), RecipeOutcome::Pass);
        let note = rig.store.run_note(&id).unwrap().expect("cap note");
        assert!(
            note.to_lowercase().contains("today's reviews are used up"),
            "{note}"
        );
    }
    assert!(notices.repeated().is_empty());
}

#[test]
fn waiting_heads_do_not_consume_run_slots() {
    let rig = Rig::new();
    let specs = [
        spec(1, SHA_A),
        spec(2, SHA_A),
        spec(3, SHA_A),
        spec(4, SHA_A),
        spec(5, SHA_A),
        spec(6, SHA_B),
    ];
    rig.list(&specs, Some("W/\"e1\""));
    for n in 1..=6 {
        rig.diff(n, DIFF);
    }
    let reviewer = Arc::new(FakeReviewer::new(vec![
        Err(ReviewError::NoPick),
        Err(ReviewError::NoPick),
        Err(ReviewError::NoPick),
        Err(ReviewError::NoPick),
        Err(ReviewError::NoPick),
        reviewed(&[]),
    ]));
    let recipe = rig.recipe(reviewer.clone());
    rig.clock.set(1_000);
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Failed);
    assert_eq!(reviewer.calls().len(), 5);

    rig.clock.set(1_000 + 60_000);
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Pass);
    assert_eq!(reviewer.calls().last(), Some(&(6, SHA_B.to_string())));
    assert!(rig.store.has_review("p1", "octo/hello", 6, SHA_B).unwrap());
}

#[test]
fn list_failures_count_apart_from_review_failures_and_clear_on_readable_list() {
    let rig = Rig::new();
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let notices = Arc::new(FakeSetupNotices::default());
    let recipe = rig.recipe(reviewer).with_notices(notices.clone());

    rig.github
        .transport()
        .fail(PULLS, Error::Unavailable("no network"));
    rig.list(&[], Some("W/\"e0\""));
    rig.github
        .transport()
        .fail(PULLS, Error::Unavailable("no network"));
    rig.list(&[], Some("W/\"e0\""));
    rig.github
        .transport()
        .fail(PULLS, Error::Unavailable("no network"));
    rig.github
        .transport()
        .fail(PULLS, Error::Unavailable("no network"));
    rig.github
        .transport()
        .fail(PULLS, Error::Unavailable("no network"));
    rig.list(&[], Some("W/\"e0\""));

    assert_eq!(rig.tick(&recipe, "blip-1"), RecipeOutcome::Failed);
    assert_eq!(rig.tick(&recipe, "empty-1"), RecipeOutcome::Pass);
    assert_eq!(rig.tick(&recipe, "blip-2"), RecipeOutcome::Failed);
    assert_eq!(rig.tick(&recipe, "not-mod-1"), RecipeOutcome::Pass);
    assert_eq!(rig.tick(&recipe, "blip-3"), RecipeOutcome::Failed);
    assert!(notices.repeated().is_empty(), "{:?}", notices.repeated());

    assert_eq!(rig.tick(&recipe, "blip-4"), RecipeOutcome::Failed);
    assert_eq!(rig.tick(&recipe, "blip-5"), RecipeOutcome::Failed);
    assert_eq!(notices.repeated().len(), 1);
    assert_eq!(notices.repeated()[0].2, 3);
    assert!(notices.cleared().is_empty());

    assert_eq!(rig.tick(&recipe, "not-mod-clear"), RecipeOutcome::Pass);
    assert_eq!(notices.cleared(), vec!["p1"]);

    let mix_rig = Rig::new();
    let mix_reviewer = Arc::new(FakeReviewer::new(vec![
        Err(ReviewError::NoPick),
        Err(ReviewError::NoPick),
        Err(ReviewError::NoPick),
    ]));
    let mix_notices = Arc::new(FakeSetupNotices::default());
    let mix_recipe = mix_rig
        .recipe(mix_reviewer)
        .with_notices(mix_notices.clone());
    mix_rig
        .github
        .transport()
        .fail(PULLS, Error::Unavailable("no network"));
    mix_rig
        .github
        .transport()
        .fail(PULLS, Error::Unavailable("no network"));
    mix_rig.list(&[spec(7, SHA_A)], Some("W/\"m1\""));
    mix_rig.list(&[spec(7, SHA_A)], Some("W/\"m1\""));
    mix_rig.list(&[spec(7, SHA_A)], Some("W/\"m1\""));
    mix_rig.list(&[], Some("W/\"m2\""));
    mix_rig.diff(7, DIFF);

    assert_eq!(mix_rig.tick(&mix_recipe, "l1"), RecipeOutcome::Failed);
    assert_eq!(mix_rig.tick(&mix_recipe, "l2"), RecipeOutcome::Failed);
    mix_rig.clock.set(1_000);
    assert_eq!(mix_rig.tick(&mix_recipe, "rf1"), RecipeOutcome::Failed);
    mix_rig.clock.set(1_000 + 3_600_000);
    assert_eq!(mix_rig.tick(&mix_recipe, "rf2"), RecipeOutcome::Failed);
    assert!(
        mix_notices.repeated().is_empty(),
        "{:?}",
        mix_notices.repeated()
    );
    mix_rig.clock.set(1_000 + 3 * 3_600_000);
    assert_eq!(mix_rig.tick(&mix_recipe, "rf3"), RecipeOutcome::Failed);
    assert_eq!(mix_notices.repeated().len(), 1);
    assert_eq!(mix_notices.repeated()[0].2, 3);
    assert_eq!(
        mix_rig.tick(&mix_recipe, "empty-after-rf"),
        RecipeOutcome::Pass
    );
    assert!(
        mix_notices.cleared().is_empty(),
        "{:?}",
        mix_notices.cleared()
    );
}
