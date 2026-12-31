use super::tests::{dir, gate_over, link_with, maker, open_gate, why, within};
use super::*;

#[test]
fn a_gate_whose_switch_is_gone_answers_bots_off() {
    let d = dir();
    let (gate, switch) = gate_over(&d, &[]);
    assert_eq!(gate.check("personal", "mac"), Ok(()));
    drop(switch);
    assert_eq!(gate.check("personal", "mac"), Err("bots_off"));
}

#[test]
fn a_gate_whose_node_is_gone_answers_no_machine() {
    let d = dir();
    let switch = SwitchFlag::in_memory("bots", "Bots are off.", true);
    let node: Weak<crate::cluster_node::ClusterNode> = Weak::new();
    assert_eq!(status_of(&node), json!({"me": null, "members": []}));
    let gate = ClusterGate {
        cluster: Arc::new(move || status_of(&node)),
        registry: RegistryFiles::single(&d.0.join("registry")),
        switch: Arc::downgrade(&switch),
    };
    assert_eq!(gate.check("personal", "mac"), Err("no_machine"));
}

#[test]
fn a_member_run_with_a_dead_brain_answers_no_brain() {
    let d = dir();
    let dead: Weak<dyn Spawner> = Arc::downgrade(&(maker() as Arc<dyn Spawner>));
    let runs = MemberRuns::new(d.0.clone(), Arc::new(move || dead.upgrade()), open_gate());
    let e = runs
        .call(
            NODE_BOT_START,
            &json!({"organization": "personal", "bot": "assistant", "prompt": "x"}),
            "mac",
        )
        .expect_err("dead brain");
    assert_eq!(why(&e), Some("no_brain"));
}

#[derive(Default)]
struct Marked(Mutex<Vec<RunMarks>>);

impl Spawner for Marked {
    fn start(&self, req: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        lock(&self.0).push(req.guard.marks);
        Err("seen".into())
    }
}

#[test]
fn a_run_on_another_machine_takes_its_sessions_mark_along() {
    let d = dir();
    let data = d.0.join("data");
    let home = BotHome::new(&data, "personal", "assistant").expect("home");
    home.lay_out().expect("lay out");
    let brain = Arc::new(Marked::default());
    let fleet = link_with(&d.0, brain.clone());
    let spawner =
        NodeSpawner::new(fleet.clone(), "m1", "personal", data).with_poll(Duration::from_millis(1));
    let run = |marks: RunMarks| {
        let guard = RunGuard {
            turn: Some("t1"),
            marks,
        };
        let mut run = spawner
            .start(&TurnRequest {
                bot: "assistant",
                home: home.root(),
                prompt: "x",
                resume: Some("s1"),
                config_hash: "h",
                pick: None,
                owner: true,
                guard,
            })
            .expect("start");
        while run.next().is_some() {}
    };
    let page = RunMarks {
        private: false,
        tainted: true,
    };
    for marks in [RunMarks::default(), page, RunMarks::GUARDED] {
        run(marks);
    }
    let mut args =
        json!({"organization": "personal", "bot": "assistant", "prompt": "x", "files": []});
    for (job, marks) in [("b-1", None), ("b-2", Some(json!("odd")))] {
        args["job"] = json!(job);
        if let Some(marks) = marks {
            args["marks"] = marks;
        }
        fleet
            .member
            .call(NODE_BOT_START, &args, "mac")
            .expect("start");
    }
    let (clean, guarded) = (RunMarks::default(), RunMarks::GUARDED);
    let seen = within(20, move || loop {
        let seen = lock(&brain.0).clone();
        if seen.len() == 5 {
            return seen;
        }
        std::thread::yield_now();
    });
    assert_eq!(seen[..3], [clean, page, guarded]);
    let mut last = seen[3..].to_vec();
    last.sort_by_key(|marks| marks.tainted);
    assert_eq!(last, [clean, guarded]);
}

#[test]
fn a_bots_run_for_another_machine_is_no_session_of_the_users() {
    use notchling_engine::sessions::own_runs::{is_own_run, member_root};
    let d = dir();
    std::fs::write(d.0.join(notchling_engine::store::DB_NAME), "").expect("data folder");
    let brain = maker();
    let runs = brain.clone();
    let member = MemberRuns::new(
        member_root(&d.0),
        Arc::new(move || Some(runs.clone() as Arc<dyn Spawner>)),
        open_gate(),
    );
    let mut args =
        json!({"organization": "personal", "bot": "assistant", "prompt": "x", "files": []});
    member.call(NODE_BOT_START, &args, "mac").expect("start");
    args["job"] = json!("rmac-1800000000000-7-0");
    member.call(NODE_BOT_START, &args, "mac").expect("start");
    let homes = within(20, move || loop {
        let homes = lock(&brain.homes).clone();
        if homes.len() == 2 {
            return homes;
        }
        std::thread::sleep(Duration::from_millis(5));
    });
    for home in homes {
        assert!(is_own_run(&home.to_string_lossy()), "{}", home.display());
    }
}
