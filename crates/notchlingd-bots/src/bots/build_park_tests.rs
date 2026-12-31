use super::*;

const HOUR: i64 = 3_600_000;

fn refused(reason: &'static str) -> Result<PublishResult, BuildFailure> {
    Err(BuildFailure { reason })
}

fn note(r: &Rig, run: &str) -> Option<String> {
    r.store.run_note(run).unwrap()
}

impl Rig {
    fn built(&self) {
        self.wrote("h1", false);
        self.full(None);
        self.reviewed(ReviewVerdict::Merge);
    }

    fn wake(&self) {
        self.clock.advance(2 * HOUR);
        self.store.sweep(self.clock.now_ms_for_tests()).unwrap();
    }

    fn resumed(&self, name: &str) -> serde_json::Value {
        let outputs = OutputStore::new(&self.dir.join("data"));
        let rows = self
            .store
            .outputs(&notchling_work::bots::outputs::OutputQuery {
                item: Some(ITEM.into()),
                kinds: vec![super::super::RESUME_KIND.to_string()],
                limit: 50,
                ..Default::default()
            })
            .unwrap();
        let row = rows.iter().max_by_key(|row| row.n).unwrap();
        let bytes = outputs.read(&row.sha).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        value[name].clone()
    }
}

#[test]
fn an_outside_cause_parks_with_its_reason_and_never_counts() {
    for (reason, detail, told) in [
        ("vault_off", "vault_off", Detail::VaultOff),
        ("key_not_released", "vault_off", Detail::VaultOff),
        ("github_down", "needs_network", Detail::NeedsNetwork),
        ("github_rate", "needs_network", Detail::NeedsNetwork),
        ("git_offline", "needs_network", Detail::NeedsNetwork),
    ] {
        let r = rig(&format!("outside-{reason}"));
        r.built();
        for n in 1..=5 {
            r.fakes.publish.enqueue(refused(reason));
            assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass, "{reason}");
            assert_eq!(r.item().state, State::Parked(Resume::Review), "{reason}");
            assert_eq!(r.item().detail.as_deref(), Some(detail), "{reason}");
            assert_eq!(note(&r, &format!("run-{n}")).as_deref(), Some(reason));
            r.wake();
        }
        assert_eq!(r.notices.told(), [(ITEM.to_string(), Told::Parked(told))]);
        r.published(5);
        r.ci.enqueue(Ok(Ci::Green));
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
        assert_eq!(r.item().state, State::WaitingForYou(Ask::Merge), "{reason}");
        assert_eq!(r.fakes.write.calls().len(), 1);
    }
}

#[test]
fn a_second_kind_of_outside_cause_is_told_too() {
    let r = rig("outside-both");
    r.built();
    for reason in ["vault_off", "vault_off", "github_down", "github_down"] {
        r.fakes.publish.enqueue(refused(reason));
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
        r.wake();
    }
    let told: Vec<Told> = r.notices.told().into_iter().map(|(_, t)| t).collect();
    let want = [Detail::VaultOff, Detail::NeedsNetwork].map(Told::Parked);
    assert_eq!(told, want);
}

#[test]
fn an_issue_that_cannot_be_read_parks_the_build_before_the_writer() {
    let r = rig("outside-preflight");
    r.pre.enqueue(Gate0::Outside("github_down"));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.item().state, State::Parked(Resume::Building));
    assert_eq!(r.item().detail.as_deref(), Some("needs_network"));
    assert!(r.fakes.write.calls().is_empty());

    let r = rig("inside-preflight");
    r.pre.enqueue(Gate0::Failed);
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Failed);
    assert_eq!(note(&r, "run-1").as_deref(), Some("github_read"));
}

#[test]
fn bots_switched_off_in_the_middle_leave_the_item_where_it_is() {
    let r = rig("switched-off");
    r.built();
    r.fakes.publish.enqueue(refused("switch_off"));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.item().state, State::Review);
    assert_eq!(r.item().detail.as_deref(), Some("publishing"));
    assert!(r.notices.told().is_empty());
}

#[test]
fn checks_that_could_not_be_read_until_the_deadline_park_the_build() {
    let r = rig("outside-ci");
    r.built();
    r.published(2);
    for _ in 0..500 {
        r.ci.enqueue(Err(BuildFailure {
            reason: "github_down",
        }));
    }
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.item().state, State::Parked(Resume::Review));
    assert_eq!(r.item().detail.as_deref(), Some("needs_network"));

    let r = rig("late-ci");
    r.built();
    r.published(2);
    for _ in 0..500 {
        r.ci.enqueue(Ok(Ci::Pending));
    }
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Failed);
    assert_eq!(note(&r, "run-1").as_deref(), Some("ci_timeout"));
}

#[test]
fn a_writer_run_cut_off_by_a_restart_is_given_back_three_times() {
    let r = rig("cut");
    r.built();
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    let outputs = OutputStore::new(&r.dir.join("data"));
    for (cut, runs) in [(0, 0), (2, 0), (3, 1)] {
        let mut bs = r.store.build_state(ITEM).unwrap();
        bs.writer_runs = 1;
        r.store.save_build_state(ITEM, &bs).unwrap();
        let saved = serde_json::json!({"feedback": [], "test": null, "writing": false, "cut": cut});
        let run = format!("cut-{cut}");
        let new = notchling_work::bots::outputs::NewOutput {
            kind: super::super::RESUME_KIND,
            mime: "application/json",
            run: &run,
            item: Some(ITEM),
            bot: "builder",
            project: "proj",
            trust: notchling_work::bots::outputs::Trust::Code,
            created_ms: 1,
        };
        outputs
            .put(&r.store, &new, saved.to_string().as_bytes())
            .unwrap();
        r.pre.enqueue(Gate0::Outside("github_down"));
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
        assert_eq!(
            r.store.build_state(ITEM).unwrap().writer_runs,
            runs,
            "{cut}"
        );
        assert!(r.resumed("writing").is_null(), "{cut}");
        r.wake();
    }
}
