use super::*;
use crate::acting_ops::ActingOps;
use crate::acting_ops_tests::{app, setup_in};
use crate::agent_runner::tests::{home, responder, until, work, Dir, Keys, Rig};
use crate::agent_runner::{AgentHosts, HostSetup};
use crate::ask_testkit::{rig as ask_rig, Rig as AskRig};
use notchling_engine::sessions::Roots;
use notchling_engine::tools::acp::fake::{FakeHandle, FakeSpawner};
use notchling_engine::tools::notchling_agent::Timing;
use notchling_local_api::{ops, topics, OpSpec};

pub(crate) struct World {
    pub ops: ActingOps,
    pub rig: Rig,
    pub ask: AskRig,
    pub id: String,
    pub tmp: Dir,
}

pub(crate) fn world() -> World {
    world_with(Timing {
        kill_after: 0.05,
        ..Timing::default()
    })
}

fn world_with_timeout() -> World {
    world_with(Timing {
        permission: 0.05,
        kill_after: 0.05,
        ..Timing::default()
    })
}

fn world_with(timing: Timing) -> World {
    let guard = Dir::new("cards");
    let tmp = guard.0.clone();
    let roots = Roots {
        main_dir: tmp.join("claude"),
        lanes_file: tmp.join("lanes.json"),
    };
    let ops = setup_in(true, &[], json!([]), roots, None).ops;
    let rig = timed_rig(ops.acting_switch(), timing);
    ops.attach_agents(rig.hosts.clone());
    let ask = ask_rig();
    ask.ops.attach_agents(&rig.hosts);
    rig.hosts.attach_asks(ask.ops.clone());
    let id = rig
        .hosts
        .start("/work", &crate::agent_runner::tests::pick())
        .unwrap();
    work(&rig, &id);
    World {
        ops,
        rig,
        ask,
        id: format!("notchling:{id}"),
        tmp: guard,
    }
}

fn timed_rig(acting: Arc<crate::acting::Acting>, timing: Timing) -> Rig {
    let dir = home();
    let room = Arc::new(crate::acting_ops_tests::FakeRoom::default());
    let spawner = Arc::new(FakeSpawner::with_responder(responder()));
    let keys = Arc::new(Keys {
        calls: std::sync::Mutex::new(Vec::new()),
        give: false,
    });
    let hosts = AgentHosts::new(
        acting.clone(),
        room.clone(),
        spawner.clone(),
        keys.clone(),
        HostSetup {
            home: dir.0.join("agent"),
            trash: dir.0.join("trash"),
            binary: Some("/fake/notchling".into()),
            timing,
        },
    );
    Rig {
        hosts,
        acting,
        spawner,
        keys,
        room,
        dir,
    }
}

impl World {
    pub fn host(&self) -> FakeHandle {
        self.rig.spawner.spawned().pop().unwrap()
    }

    pub fn call(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        self.ops.call(&app(), op, &args)
    }

    pub fn permission(&self, rpc: i64) {
        self.permission_with(
            rpc,
            json!([
                {"optionId": "yes", "name": "Allow once", "kind": "allow_once"},
                {"optionId": "always", "name": "Always", "kind": "allow_always"},
                {"optionId": "no", "name": "Reject", "kind": "reject_once"}]),
        );
    }

    pub fn permission_with(&self, rpc: i64, options: Value) {
        let before = self.rig.room.named(topics::PROMPT_PENDING).len();
        self.host().push(
            &json!({"jsonrpc": "2.0", "id": rpc, "method": "session/request_permission",
            "params": {"toolCall": {"toolCallId": "t1", "title": "Edit a.rs", "kind": "edit",
                    "rawInput": {"path": "a.rs"}},
                "options": options}}),
        );
        until("prompt.pending", || {
            self.rig.room.named(topics::PROMPT_PENDING).len() > before
        });
    }

    pub fn asked(&self) -> String {
        let pending = self.rig.room.named(topics::PROMPT_PENDING);
        pending.last().unwrap()["rpcId"]
            .as_str()
            .unwrap()
            .to_string()
    }

    pub fn reply_to(&self, rpc: i64) -> Vec<Value> {
        self.host()
            .written()
            .into_iter()
            .filter(|m| m["id"] == rpc && m.get("method").is_none())
            .collect()
    }
}

#[test]
fn a_permission_request_publishes_prompt_pending_for_notchling_with_its_options() {
    let w = world();
    w.permission(7);
    let pending = w.rig.room.named(topics::PROMPT_PENDING);
    assert_eq!(pending.len(), 1);
    let p = &pending[0];
    assert_eq!(p["tool"], "notchling");
    assert_eq!(p["kind"], "permission");
    assert_eq!(p["sessionId"], w.id);
    assert!(w.asked().starts_with("7~"));
    assert_eq!(p["rpcId"], w.asked());
    assert_eq!(p["id"], format!("notchling-perm:{}:{}", w.id, w.asked()));
    assert_eq!(p["title"], "Edit a.rs");
    assert_eq!(p["canAlwaysAllow"], true);
    let options: Vec<&str> = p["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap())
        .collect();
    assert_eq!(options, ["yes", "always", "no"]);
    assert!(p["detail"].is_string() && p["diff"].is_array());
}

#[test]
fn agent_permission_answers_the_rpc_id_and_resolves_the_prompt() {
    let w = world();
    w.permission(7);
    let out = w
        .call(
            ops::AGENT_PERMISSION,
            json!({"id": w.id, "rpcId": w.asked(), "optionId": "yes", "reason": "fine"}),
        )
        .unwrap();
    assert_eq!(out["outcome"], "allow_once");
    until("the host's answer", || !w.reply_to(7).is_empty());
    assert_eq!(
        w.reply_to(7)[0]["result"]["outcome"],
        json!({"outcome": "selected", "optionId": "yes"})
    );
    until("prompt.resolved", || {
        !w.rig.room.named(topics::PROMPT_RESOLVED).is_empty()
    });
    let resolved = &w.rig.room.named(topics::PROMPT_RESOLVED)[0];
    assert_eq!(resolved["tool"], "notchling");
    assert_eq!(
        resolved["id"],
        format!("notchling-perm:{}:{}", w.id, w.asked())
    );
    assert_eq!(resolved["outcome"], "allow_once");
    assert_eq!(resolved["by"], "app");
}

#[test]
fn a_second_answer_says_already_answered() {
    let w = world();
    w.permission(7);
    let args = json!({"id": w.id, "rpcId": w.asked(), "optionId": "yes"});
    w.call(ops::AGENT_PERMISSION, args.clone()).unwrap();
    let e = w.call(ops::AGENT_PERMISSION, args).unwrap_err();
    assert_eq!(e.message, ALREADY);
    assert_eq!(w.reply_to(7).len(), 1);
}

#[test]
fn an_option_the_prompt_does_not_have_and_a_wrong_id_are_refused_and_it_stays_pending() {
    let w = world();
    w.permission(7);
    let e = w
        .call(
            ops::AGENT_PERMISSION,
            json!({"id": w.id, "optionId": "nope"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    let e = w
        .call(
            ops::AGENT_PERMISSION,
            json!({"id": w.id, "rpcId": "8", "optionId": "yes"}),
        )
        .unwrap_err();
    assert_eq!(e.message, ALREADY);
    let e = w
        .call(
            ops::AGENT_PERMISSION,
            json!({"id": "claude-1", "optionId": "yes"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(w.reply_to(7).is_empty());
    assert!(w
        .rig
        .hosts
        .runner
        .permission(w.id.trim_start_matches("notchling:"))
        .is_some());
}

#[test]
fn agent_permission_without_an_option_cancels() {
    let w = world();
    w.permission(7);
    let out = w.call(ops::AGENT_PERMISSION, json!({"id": w.id})).unwrap();
    assert_eq!(out["outcome"], "cancelled");
    until("the host's answer", || !w.reply_to(7).is_empty());
    assert_eq!(
        w.reply_to(7)[0]["result"]["outcome"],
        json!({"outcome": "cancelled"})
    );
}

#[test]
fn session_permission_routes_a_notchling_row_by_decision_or_prompt_id() {
    let w = world();
    w.permission(7);
    let prompt = w.rig.room.named(topics::PROMPT_PENDING)[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let out = w
        .call(
            ops::SESSION_PERMISSION,
            json!({"id": prompt, "decision": "deny"}),
        )
        .unwrap();
    assert_eq!(out["outcome"], "reject_once");
    until("the host's answer", || !w.reply_to(7).is_empty());
    assert_eq!(
        w.reply_to(7)[0]["result"]["outcome"]["optionId"],
        json!("no")
    );
    w.permission(9);
    let out = w
        .call(
            ops::SESSION_PERMISSION,
            json!({"id": w.id, "rpcId": w.asked(), "decision": "always"}),
        )
        .unwrap();
    assert_eq!(out["outcome"], "allow_always");
    let e = w
        .call(
            ops::SESSION_PERMISSION,
            json!({"id": w.id, "decision": "allow"}),
        )
        .unwrap_err();
    assert_eq!(e.message, ALREADY);
}

#[test]
fn a_permission_that_times_out_is_denied_and_resolved() {
    let w = world_with_timeout();
    w.permission(7);
    std::thread::sleep(std::time::Duration::from_millis(80));
    until("the timeout", || {
        w.rig.hosts.reap();
        !w.rig.room.named(topics::PROMPT_RESOLVED).is_empty()
    });
    let resolved = &w.rig.room.named(topics::PROMPT_RESOLVED)[0];
    assert_eq!(resolved["outcome"], "timeout");
    assert_eq!(resolved["by"], "timeout");
    until("the host's denial", || !w.reply_to(7).is_empty());
    assert_eq!(
        w.reply_to(7)[0]["result"]["outcome"]["optionId"],
        json!("no")
    );
}

#[test]
fn prompts_list_holds_the_pending_notchling_prompt_and_the_bridge_reads_its_id() {
    let w = world();
    w.permission(7);
    let list = w.call(ops::PROMPTS_LIST, json!({})).unwrap();
    let rows = list.as_array().unwrap();
    assert!(rows
        .iter()
        .any(|p| p["tool"] == "notchling" && p["rpcId"] == w.asked()));
    assert!(w.ops.prompts().list().is_empty());
    let id = rows[0]["id"].as_str().unwrap();
    let (row, rpc) = notchling_engine::bridge::foreign::parse_prompt(id).unwrap();
    assert_eq!(rows[0]["sessionId"], json!(row));
    assert_eq!(rpc, w.asked());
    let held = w.ops.agent_waiting(&row).expect("the bridge sees it");
    assert_eq!(held.rpc_id, w.asked());
    assert!(w.ops.agent_waiting("codex:x").is_none());
}

#[test]
fn agent_permission_is_an_app_op_and_an_agent_cannot_call_it() {
    let w = world();
    assert_eq!(w.ops.spec(ops::AGENT_PERMISSION), Some(OpSpec::APP));
    assert!(crate::commands::USER_ONLY
        .iter()
        .any(|u| u.op == "agent.permission"));
}

#[test]
fn agent_permission_is_refused_while_acting_is_off() {
    let w = world();
    w.permission(7);
    w.ops.acting_switch().set(false);
    let e = w
        .call(
            ops::AGENT_PERMISSION,
            json!({"id": w.id, "rpcId": w.asked(), "optionId": "yes"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert!(crate::acting_ops::ACTING_OPS.contains(&ops::AGENT_PERMISSION));
}

#[test]
fn a_stale_prompt_id_says_already_answered_even_when_the_new_prompt_lacks_the_choice() {
    let w = world();
    w.permission(7);
    let stale = w.rig.room.named(topics::PROMPT_PENDING)[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    w.call(
        ops::SESSION_PERMISSION,
        json!({"id": stale, "decision": "allow"}),
    )
    .unwrap();
    w.permission_with(
        9,
        json!([{"optionId": "yes", "name": "Allow once", "kind": "allow_once"},
               {"optionId": "no", "name": "Reject", "kind": "reject_once"}]),
    );
    let e = w
        .call(
            ops::SESSION_PERMISSION,
            json!({"id": stale, "decision": "always"}),
        )
        .unwrap_err();
    assert_eq!(e.message, ALREADY);
    assert!(w.reply_to(9).is_empty());
}

#[test]
fn allow_picks_allow_session_when_the_host_offers_no_allow_once() {
    let w = world();
    w.permission_with(
        7,
        json!([{"optionId": "sess", "name": "For this session", "kind": "allow_session"},
               {"optionId": "no", "name": "Reject", "kind": "reject_once"}]),
    );
    let out = w
        .call(
            ops::SESSION_PERMISSION,
            json!({"id": w.id, "rpcId": w.asked(), "decision": "allow"}),
        )
        .unwrap();
    assert_eq!(out["kind"], "allow_session");
    until("the host's answer", || !w.reply_to(7).is_empty());
    assert_eq!(
        w.reply_to(7)[0]["result"]["outcome"]["optionId"],
        json!("sess")
    );
}

#[test]
fn a_yes_without_the_prompts_id_is_refused_and_a_no_is_not() {
    let w = world();
    w.permission(7);
    for (op, args) in [
        (
            ops::SESSION_PERMISSION,
            json!({"id": w.id, "decision": "allow"}),
        ),
        (
            ops::SESSION_PERMISSION,
            json!({"id": w.id, "decision": "always"}),
        ),
        (
            ops::AGENT_PERMISSION,
            json!({"id": w.id, "optionId": "yes"}),
        ),
        (
            ops::AGENT_PERMISSION,
            json!({"id": w.id, "optionId": "always"}),
        ),
    ] {
        let e = w.call(op, args.clone()).unwrap_err();
        assert_eq!(
            e.data.as_ref().unwrap()["reason"],
            "no_prompt_id",
            "{op} {args}"
        );
    }
    assert!(w.reply_to(7).is_empty());
    let out = w
        .call(ops::AGENT_PERMISSION, json!({"id": w.id, "optionId": "no"}))
        .unwrap();
    assert_eq!(out["outcome"], "reject_once");
    w.permission(9);
    let out = w
        .call(
            ops::SESSION_PERMISSION,
            json!({"id": w.id, "decision": "deny"}),
        )
        .unwrap();
    assert_eq!(out["outcome"], "reject_once");
}

#[test]
fn always_is_not_given_for_the_session_only_when_both_are_offered() {
    let w = world();
    w.permission_with(
        7,
        json!([
            {"optionId": "allow_once", "name": "Allow Once", "kind": "allow_once"},
            {"optionId": "allow_session", "name": "Allow for Session", "kind": "allow_always"},
            {"optionId": "allow_always", "name": "Always Allow", "kind": "allow_always"},
            {"optionId": "reject_once", "name": "Deny", "kind": "reject_once"}]),
    );
    w.call(
        ops::SESSION_PERMISSION,
        json!({"id": w.id, "decision": "always", "rpcId": w.asked()}),
    )
    .unwrap();
    until("the host's answer", || !w.reply_to(7).is_empty());
    assert_eq!(
        w.reply_to(7)[0]["result"]["outcome"]["optionId"],
        json!("allow_always")
    );
}

#[test]
fn a_decision_names_the_prompt_it_read() {
    let w = world();
    w.permission(7);
    let waiting = w
        .rig
        .hosts
        .runner
        .permission(w.id.trim_start_matches("notchling:"))
        .unwrap();
    let (rpc, option) = pick(&waiting, Some(&w.asked()), "allow").unwrap();
    assert_eq!(rpc, w.asked());
    assert_eq!(option.as_deref(), Some("yes"));
    let e = pick(&waiting, Some("6"), "allow").unwrap_err();
    assert_eq!(e.message, ALREADY);
}

#[test]
fn the_world_removes_its_temp_dirs_when_it_is_dropped() {
    for w in [world(), world_with_timeout()] {
        let dirs = [w.tmp.0.clone(), w.rig.dir.0.clone()];
        assert!(dirs.iter().all(|d| d.is_dir()));
        drop(w);
        assert!(dirs.iter().all(|d| !d.exists()));
    }
}

#[test]
fn a_world_with_a_short_timeout_wires_its_own_hosts() {
    let w = world_with_timeout();
    let hosts = w.ops.agents.get().expect("the hosts");
    assert!(Arc::ptr_eq(hosts, &w.rig.hosts));
    let asked = w
        .ask
        .ops
        .agents
        .get()
        .and_then(std::sync::Weak::upgrade)
        .expect("the ask desk's hosts");
    assert!(Arc::ptr_eq(&asked, &w.rig.hosts));
}

#[test]
fn an_answer_once_acting_is_off_is_refused_and_never_reaches_the_host() {
    let w = world();
    w.permission(7);
    w.rig.acting.set(false);
    let e = w
        .rig
        .hosts
        .permission_answer(&w.id, Some(&w.asked()), Some("yes"))
        .unwrap_err();
    assert_eq!(e.message, crate::acting::ACTING_OFF);
    assert_eq!(e.data.as_ref().unwrap()["reason"], "switch_off");
    assert!(w.reply_to(7).is_empty());
    let gate = w
        .call(
            ops::AGENT_PERMISSION,
            json!({"id": w.id, "rpcId": w.asked(), "optionId": "yes"}),
        )
        .unwrap_err();
    assert_eq!(gate.message, e.message);
    assert_eq!(gate.code, e.code);
    w.rig.acting.set(true);
    let out = w
        .rig
        .hosts
        .permission_answer(&w.id, Some(&w.asked()), Some("yes"))
        .unwrap();
    assert_eq!(out["outcome"], "allow_once");
}

#[test]
fn a_restarted_process_reusing_an_rpc_id_gets_a_prompt_of_its_own() {
    let w = world();
    let session = w.id.strip_prefix("notchling:").unwrap().to_string();
    let pending = |n: usize| {
        let id = &w.rig.room.named(topics::PROMPT_PENDING)[n]["id"];
        id.as_str().unwrap().to_string()
    };
    w.permission(7);
    let first = pending(0);
    w.call(
        ops::SESSION_PERMISSION,
        json!({"id": first, "decision": "allow"}),
    )
    .unwrap();
    w.host().die(None);
    until("the process to end", || {
        !w.rig.hosts.runner.is_open(&session)
    });
    work(&w.rig, &session);
    w.permission(7);
    let second = pending(1);
    assert_ne!(second, first);
    let list = w.call(ops::PROMPTS_LIST, json!({})).unwrap();
    assert_eq!(list[0]["id"], second.as_str());
    let old = w
        .call(
            ops::SESSION_PERMISSION,
            json!({"id": first, "decision": "allow"}),
        )
        .unwrap_err();
    assert_eq!(old.message, ALREADY);
    assert!(w.reply_to(7).is_empty());
    w.call(
        ops::SESSION_PERMISSION,
        json!({"id": second, "decision": "allow"}),
    )
    .unwrap();
    until("the new process's answer", || !w.reply_to(7).is_empty());
}
