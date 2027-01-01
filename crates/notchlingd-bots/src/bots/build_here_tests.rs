use super::*;
use crate::bots_build_outside::Lasting;
use crate::bots_build_ports::Short;
use crate::bots_checks_here::{
    slow_here, DISK_FULL, FETCH_FAILED, NEEDS_NETWORK, OLD_CACHE, RUNNER_ERROR, SLOW_HERE,
    TOO_BIG_HERE,
};
use notchling_work::bots::proof::CheckPart;

impl Rig {
    fn wait_out(&self) {
        self.clock.advance(7 * HOUR);
        self.store.sweep(self.clock.now_ms_for_tests()).unwrap();
    }
}

fn trouble(reason: &'static str) -> Result<ChecksResult, BuildFailure> {
    Err(BuildFailure { reason })
}

fn ended_with(name: &str) -> Result<ChecksResult, BuildFailure> {
    Ok(ChecksResult::Completed {
        node: "m1".into(),
        result: ResultV1 {
            job: "j".into(),
            sha: "h".into(),
            steps: vec![step(name, CheckResult::Fail)],
            repro: None,
        },
        outputs: Vec::new(),
    })
}

fn parks_until_stuck(
    r: &Rig,
    answers: &[fn() -> Result<ChecksResult, BuildFailure>],
    detail: &str,
    why: Lasting,
) {
    let (last, parks) = answers.split_last().unwrap();
    for answer in parks {
        r.fakes.checks.enqueue(answer());
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
        assert_eq!(r.item().state, State::Parked(Resume::Building), "{detail}");
        assert_eq!(r.item().detail.as_deref(), Some(detail));
        r.wait_out();
    }
    r.fakes.checks.enqueue(last());
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Blocked, "{detail}");
    assert_eq!(r.item().state, State::Stuck, "{detail}");
    assert_eq!(r.told().last(), Some(&Told::StuckOn(why)));
    assert_eq!(r.fakes.write.calls().len(), 1);
    assert_eq!(r.store.build_state(ITEM).unwrap().writer_runs, 1);
}

#[test]
fn checks_that_never_finish_here_park_twice_and_then_end_with_the_step() {
    let r = rig("here-slow");
    r.wrote("h1", false);
    let answers: [fn() -> _; 3] = [
        || trouble(slow_here("base")),
        || trouble(slow_here("full")),
        || trouble(slow_here("repro_branch")),
    ];
    let step = slow_here("repro_branch");
    parks_until_stuck(&r, &answers, "slow_here", Lasting::SlowHere(step));
    assert!(step.starts_with(SLOW_HERE) && step != SLOW_HERE);
}

#[test]
fn the_macs_own_trouble_parks_three_times_and_never_pays_a_writer() {
    let r = rig("here-runner");
    r.wrote("h1", false);
    let answers: [fn() -> _; 4] = [
        || trouble(RUNNER_ERROR),
        || ended_with("runner_error"),
        || trouble(RUNNER_ERROR),
        || ended_with("runner_error"),
    ];
    parks_until_stuck(&r, &answers, "no_machine", Lasting::Runner);

    let r = rig("here-disk");
    r.wrote("h1", false);
    let answers: [fn() -> _; 4] = [
        || trouble(DISK_FULL),
        || ended_with("disk_full"),
        || Ok(ChecksResult::Short(Short::Disk)),
        || ended_with("disk_full"),
    ];
    parks_until_stuck(&r, &answers, "low_disk", Lasting::Disk);
}

#[test]
fn a_fetch_that_can_never_pass_ends_after_three_tries_and_no_network_waits_on() {
    let r = rig("here-fetch");
    r.wrote("h1", false);
    let failed: fn() -> _ = || trouble(FETCH_FAILED);
    parks_until_stuck(&r, &[failed; 3], "no_machine", Lasting::Fetch);

    let r = rig("here-offline");
    r.wrote("h1", false);
    for _ in 0..6 {
        r.fakes.checks.enqueue(trouble(NEEDS_NETWORK));
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
        assert_eq!(r.item().detail.as_deref(), Some("needs_network"));
        r.wait_out();
    }
}

#[test]
fn a_project_too_big_for_this_mac_ends_at_once() {
    let r = rig("here-big");
    r.wrote("h1", false);
    parks_until_stuck(&r, &[|| trouble(TOO_BIG_HERE)], "", Lasting::TooBigHere);
}

#[test]
fn a_change_whose_packages_are_not_here_ends_at_once_and_pays_nothing() {
    let r = rig("here-packages");
    r.wrote("h1", false);
    let answers: [fn() -> _; 1] = [|| ended_with("needs_network")];
    parks_until_stuck(&r, &answers, "", Lasting::Packages);
}

#[test]
fn a_machines_old_package_cache_waits_on_and_is_told_once_as_what_it_is() {
    let r = rig("here-old-cache");
    r.wrote("h1", false);
    let none: fn() -> _ = || Ok(ChecksResult::NoMachine);
    let old: fn() -> _ = || trouble(OLD_CACHE);
    for answer in [none, old, old, old, old, old] {
        r.fakes.checks.enqueue(answer());
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
        assert_eq!(r.item().state, State::Parked(Resume::Building));
        r.wait_out();
    }
    let told = [Told::Parked(Detail::NoMachine), Told::OldCache];
    assert_eq!(r.told(), told);
    assert_eq!(r.fakes.write.calls().len(), 1);
}

fn that_ran(crates: &[&str]) -> Option<CheckPart> {
    Some(CheckPart {
        crates: crates.iter().map(|name| name.to_string()).collect(),
        wide: false,
        all: false,
    })
}

#[test]
fn the_proof_says_which_tests_ran_and_only_for_the_last_check() {
    let r = rig("here-part");
    r.wrote("h1", false);
    r.wrote("h2", false);
    for (result, crates) in [
        (CheckResult::Fail, &["notchling-work", "notchling"][..]),
        (CheckResult::Pass, &["notchling-work"]),
    ] {
        let mut full = step("full", result);
        full.part = that_ran(crates);
        r.fakes.checks.enqueue(Ok(ChecksResult::Completed {
            node: "this Mac".into(),
            result: ResultV1 {
                job: "j".into(),
                sha: "h".into(),
                steps: vec![full],
                repro: None,
            },
            outputs: Vec::new(),
        }));
    }
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    let draft = r.fakes.publish.calls().remove(1);
    let PublishAction::DraftPr { proof, .. } = draft.action else {
        panic!("not a draft")
    };
    let parts: Vec<_> = proof.checks.iter().map(|c| c.part.clone()).collect();
    assert_eq!(parts, [None, that_ran(&["notchling-work"])]);
}

#[test]
fn parks_for_one_reason_do_not_use_up_those_of_another() {
    let r = rig("here-mixed");
    r.wrote("h1", false);
    for reason in [
        slow_here("full"),
        RUNNER_ERROR,
        DISK_FULL,
        FETCH_FAILED,
        slow_here("base"),
        RUNNER_ERROR,
        DISK_FULL,
        FETCH_FAILED,
    ] {
        r.fakes.checks.enqueue(trouble(reason));
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass, "{reason}");
        r.wait_out();
    }
    assert_eq!(r.item().state, State::Building);
}
