use super::*;
use crate::bots_build_ports::Short;
use notchling_work::bots::outputs::OutputQuery;
use notchling_work::bots::Outcome;

fn failed_run(r: &Rig, n: i64) {
    let run = Run {
        id: format!("old-{n}"),
        item: Some(ITEM.into()),
        trigger: None,
        machine: "local".into(),
        tool: "claude".into(),
        model: "sonnet".into(),
        idem_key: build_run_key(ITEM, 100 + n),
        started: 1,
        ended: None,
        outcome: None,
    };
    r.store.start_run(&run).unwrap();
    r.store.end_run(&run.id, 2, Outcome::Failed).unwrap();
}

fn saved_proof(r: &Rig) -> ProofV1 {
    let rows = r
        .store
        .outputs(&OutputQuery {
            item: Some(ITEM.into()),
            kinds: vec![super::super::PROOF_KIND.to_string()],
            limit: 50,
            ..OutputQuery::default()
        })
        .unwrap();
    let row = rows.iter().max_by_key(|row| row.n).unwrap();
    let bytes = OutputStore::new(&r.dir.join("data"))
        .read(&row.sha)
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn over_budget(r: &Rig) {
    r.fakes.budget.enqueue(Ok(BudgetResult {
        five_hour_share: 0.61,
        week_share: 0.2,
        bot_week_share: 0.0,
        resets_at: Some(2_000_000),
    }));
}

#[test]
fn a_mac_short_of_disk_or_memory_parks_with_its_reason_and_tries_again() {
    for (short, detail) in [(Short::Disk, "low_disk"), (Short::Memory, "low_memory")] {
        let r = rig("park-short");
        r.wrote("h1", false);
        r.fakes.checks.enqueue(Ok(ChecksResult::Short(short)));
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
        let parked = r.item();
        assert_eq!(parked.state, State::Parked(Resume::Building));
        assert_eq!(parked.detail.as_deref(), Some(detail));

        r.store.sweep(parked.until.unwrap() + 1).unwrap();
        assert_eq!(r.item().state, State::Building);
        assert_eq!(r.item().detail.as_deref(), Some("checking"));
    }
}

#[test]
fn what_is_this_macs_own_problem_parks_and_costs_no_paid_run() {
    use crate::bots_checks_here::{
        DISK_FULL, FETCH_FAILED, LEFTOVER, NEEDS_NETWORK, RUNNER_ERROR, SLOW_HERE,
    };
    for (reason, detail) in [
        (NEEDS_NETWORK, "needs_network"),
        (SLOW_HERE, "slow_here"),
        (LEFTOVER, "leftover"),
        (RUNNER_ERROR, "no_machine"),
        (DISK_FULL, "low_disk"),
        (FETCH_FAILED, "no_machine"),
    ] {
        let r = rig("park-here");
        r.wrote("h1", false);
        r.fakes.checks.enqueue(Err(BuildFailure { reason }));
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
        let parked = r.item();
        assert_eq!(parked.state, State::Parked(Resume::Building), "{reason}");
        assert_eq!(parked.detail.as_deref(), Some(detail));
        assert_eq!(r.fakes.write.calls().len(), 1);
        assert_eq!(r.store.build_state(ITEM).unwrap().writer_runs, 1);
    }
}

#[test]
fn a_no_machine_park_during_the_checks_wakes_into_the_checks_and_the_writer_does_not_run_again() {
    let r = rig("park-checks");
    r.wrote("h1", false);
    r.fakes.checks.enqueue(Ok(ChecksResult::NoMachine));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    let parked = r.item();
    assert_eq!(parked.state, State::Parked(Resume::Building));
    assert_eq!(parked.detail.as_deref(), Some("no_machine"));
    assert_eq!(r.store.build_state(ITEM).unwrap().writer_runs, 1);

    r.store.sweep(parked.until.unwrap() + 1).unwrap();
    let woke = r.item();
    assert_eq!(woke.state, State::Building);
    assert_eq!(woke.detail.as_deref(), Some("checking"));

    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.fakes.write.calls().len(), 1);
    assert_eq!(r.store.build_state(ITEM).unwrap().writer_runs, 1);
    assert_eq!(r.item().state, State::WaitingForYou(Ask::Merge));
}

#[test]
fn a_budget_park_during_the_step_up_resumes_the_step_up() {
    let r = rig("park-step-up");
    for head in ["h1", "h2", "h3"] {
        r.wrote(head, false);
        r.full(Some("clippy"));
    }
    over_budget(&r);
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    let parked = r.item();
    assert_eq!(parked.state, State::Parked(Resume::Building));
    assert_eq!(parked.detail.as_deref(), Some("budget"));
    let build = r.store.build_state(ITEM).unwrap();
    assert_eq!((build.writer_runs, build.step_ups), (3, 0));

    r.store.sweep(2_000_001).unwrap();
    assert_eq!(r.item().detail.as_deref(), Some("step_up"));
    r.wrote("h4", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    let writes = r.fakes.write.calls();
    assert_eq!(writes.len(), 4);
    assert_eq!(writes[3].pick.model, "fable");
    assert_eq!(writes[3].step, Detail::StepUp);
    let build = r.store.build_state(ITEM).unwrap();
    assert_eq!((build.writer_runs, build.step_ups), (3, 1));
}

#[test]
fn a_cancelled_writer_run_fails_the_run_and_counts_nothing() {
    let r = rig("write-cancelled");
    r.fakes.write.enqueue(Err(BuildFailure {
        reason: "cancelled",
    }));
    room(&r);
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Failed);
    let build = r.store.build_state(ITEM).unwrap();
    assert_eq!((build.writer_runs, build.fix_rounds), (0, 0));
    assert_eq!(r.item().state, State::Building);
}

fn room(r: &Rig) {
    r.fakes.budget.enqueue(Ok(BudgetResult {
        five_hour_share: 0.1,
        week_share: 0.2,
        bot_week_share: 0.05,
        resets_at: None,
    }));
}

#[test]
fn a_writer_run_that_hit_a_limit_parks_and_gives_the_run_back() {
    let r = rig("write-limit");
    r.fakes.write.enqueue(Err(BuildFailure { reason: "limit" }));
    room(&r);
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    let item = r.item();
    assert_eq!(item.state, State::Parked(Resume::Building));
    assert_eq!(item.detail.as_deref(), Some("limit"));
    assert!(item.until.is_some());
    let build = r.store.build_state(ITEM).unwrap();
    assert_eq!((build.writer_runs, build.fix_rounds), (0, 0));
}

#[test]
fn a_real_writer_failure_still_counts_as_a_fix_round() {
    let r = rig("write-failed");
    r.fakes
        .write
        .enqueue(Err(BuildFailure { reason: "session" }));
    room(&r);
    r.wrote("h2", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    let build = r.store.build_state(ITEM).unwrap();
    assert_eq!((build.writer_runs, build.fix_rounds), (2, 1));
}

#[test]
fn a_fix_after_red_ci_is_reviewed_again_before_the_pull_request_is_ready() {
    let r = rig("rereview");
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(2);
    r.ci.enqueue(Ok(Ci::Red(vec!["test".into()])));
    r.wrote("h2", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    let heads: Vec<String> = r
        .fakes
        .review
        .calls()
        .iter()
        .map(|c| c.head.clone())
        .collect();
    assert_eq!(heads, ["h1", "h2"]);
    assert_eq!(
        r.actions(),
        [
            "push",
            "draft_pr",
            "push",
            "draft_pr",
            "ready",
            "label:notchling:ready",
            "comment"
        ]
    );
    let proof = saved_proof(&r);
    assert_eq!(proof.head, "h2");
    assert_eq!(proof.review.head, "h2");
}

#[test]
fn a_re_review_that_wants_changes_goes_back_to_the_writer_once() {
    let r = rig("rereview-changes");
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(2);
    r.ci.enqueue(Ok(Ci::Red(vec!["test".into()])));
    r.wrote("h2", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Changes);
    r.wrote("h3", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.item().state, State::WaitingForYou(Ask::Merge));
    assert_eq!(saved_proof(&r).review.head, "h3");
}

#[test]
fn the_review_findings_text_and_not_the_report_hash_reaches_the_writer() {
    let r = rig("findings");
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Changes);
    r.wrote("h2", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    let writes = r.fakes.write.calls();
    assert_eq!(writes[1].feedback, vec!["rename the helper".to_string()]);
    assert!(!writes[1].feedback[0].contains(&sha_of(b"saved report")));
}

#[test]
fn a_writer_limit_after_review_changes_keeps_the_notes_when_the_item_wakes() {
    let r = rig("findings-limit");
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Changes);
    r.fakes.write.enqueue(Err(BuildFailure { reason: "limit" }));
    room(&r);
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    let parked = r.item();
    assert_eq!(parked.state, State::Parked(Resume::Building));
    assert_eq!(parked.detail.as_deref(), Some("limit"));

    r.store.sweep(parked.until.unwrap() + 1).unwrap();
    r.wrote("h2", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    let writes = r.fakes.write.calls();
    assert_eq!(writes.len(), 3);
    assert_eq!(writes[2].feedback, vec!["rename the helper".to_string()]);
    assert_eq!(r.item().state, State::WaitingForYou(Ask::Merge));
}

#[test]
fn an_item_with_no_issue_number_goes_to_you_with_a_reason() {
    let r = rig_issue("no-issue", SPEC, None);
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Blocked);
    let item = r.item();
    assert_eq!(item.state, State::Blocked(Resume::Building));
    assert_eq!(item.detail.as_deref(), Some("no_issue"));
    assert!(r.fakes.write.calls().is_empty());
}

#[test]
fn an_item_with_an_unreadable_spec_goes_to_you_with_a_reason() {
    let r = rig_with("bad-spec", "not json");
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Blocked);
    let item = r.item();
    assert_eq!(item.state, State::Blocked(Resume::Building));
    assert_eq!(item.detail.as_deref(), Some("bad_spec"));
}

#[test]
fn three_failed_build_runs_make_the_item_stuck_with_one_notice() {
    let r = rig("run-cap");
    for n in 1..=3 {
        failed_run(&r, n);
    }
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Blocked);
    assert_eq!(r.item().state, State::Stuck);
    assert!(r.fakes.write.calls().is_empty());
    assert_eq!(r.notices.told().len(), 1);
}

#[test]
fn two_failed_build_runs_still_run() {
    let r = rig("run-below-cap");
    for n in 1..=2 {
        failed_run(&r, n);
    }
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
}

fn granted(r: &Rig, writer: ModelPick, step_up: ModelPick) {
    use notchling_work::bots::grants::default_powers;
    r.store
        .upsert_grant(&notchling_work::bots::Grant {
            bot: "builder".into(),
            project: "proj".into(),
            tools: Vec::new(),
            paths: Vec::new(),
            network: Vec::new(),
            commands: Vec::new(),
            card_id: "c1".into(),
            expires_at: 1 << 50,
        })
        .unwrap();
    r.store
        .set_grant_powers("builder", "proj", "c1", &default_powers(writer, step_up), 1)
        .unwrap();
}

fn claude(model: &str) -> ModelPick {
    ModelPick {
        tool: "claude".into(),
        model: model.into(),
        effort: "high".into(),
    }
}

#[test]
fn the_run_writes_with_the_picks_of_the_stored_grant() {
    let r = rig("grant-picks");
    granted(&r, claude("opus"), claude("fable"));
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.fakes.write.calls()[0].pick, claude("opus"));
}

#[test]
fn a_stored_grant_with_a_writer_the_builder_cannot_run_is_no_grant_at_run_time() {
    let r = rig("grant-unrunnable");
    granted(&r, pick("gemini-4-carbon"), claude("fable"));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert!(r.fakes.write.calls().is_empty());
    assert_eq!(r.item().state, State::Building);
}
