use super::tests::{dir, gate_over, maker, open_gate, why};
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
