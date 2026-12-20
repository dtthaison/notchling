use super::*;
use crate::acting_ops_tests::code;
use crate::ask_ops::AskOps;
use crate::ask_testkit::{asker_at, person, rig, Rig, ASKER, CLAUDE, STRANGER};
use crate::op_group::OpGroup;
use notchling_engine::ask::AskState;
use notchling_local_api::ErrorCode;
use std::sync::Arc;

struct OpsLink {
    ops: Arc<AskOps>,
    pid: u32,
}

impl CardLink for OpsLink {
    fn call(&self, op: &str, args: Value, _timeout: Duration) -> Result<Value, String> {
        self.ops
            .call(&asker_at(self.pid), op, &args)
            .map_err(|e| format!("{e:?}"))
    }
}

fn cards_as(r: &Rig, pid: u32) -> DaemonCards {
    DaemonCards::over(Box::new(OpsLink {
        ops: r.ops.clone(),
        pid,
    }))
}

fn card() -> Card {
    Card {
        key: "agent-card-7-0".into(),
        tool: "Bash".into(),
        summary: "git push origin main".into(),
        folder: "/work".into(),
        reason: Some("Pushes are kept for you.".into()),
        from_reviewer: false,
        limit: Duration::from_secs(600),
    }
}

#[test]
fn an_agent_or_the_main_session_cannot_answer_the_card() {
    let r = rig();
    let cards = cards_as(&r, ASKER);
    let id = cards.open(&card()).unwrap();
    for pid in [ASKER, CLAUDE, STRANGER] {
        let answered = r.ops.call(
            &asker_at(pid),
            ops::ASK_ANSWER,
            &json!({"id": id, "choice": ALLOW_CHOICE}),
        );
        assert_eq!(code(answered).0, ErrorCode::Forbidden, "{pid}");
    }
    let row = r.store.get(&id).unwrap().unwrap();
    assert_eq!(row.state, AskState::Open);
    assert!(!row.main_may_answer);
    person(
        &r,
        ops::ASK_ANSWER,
        json!({"id": id, "choice": ALLOW_CHOICE}),
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    assert_eq!(
        cards.wait(&id, Duration::from_secs(5), &cancel),
        Ok(Reply::Allow)
    );
}

#[test]
fn a_person_picking_deny_or_typing_denies() {
    for answer in [json!({"choice": 2}), json!({"text": "Allow"})] {
        let r = rig();
        let cards = cards_as(&r, ASKER);
        let id = cards.open(&card()).unwrap();
        let mut args = answer.clone();
        args["id"] = json!(id);
        person(&r, ops::ASK_ANSWER, args).unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(
            cards.wait(&id, Duration::from_secs(5), &cancel),
            Ok(Reply::Deny),
            "{answer}"
        );
    }
}

#[test]
fn a_run_outside_a_known_session_cannot_ask_and_is_refused() {
    let r = rig();
    let refused = r
        .ops
        .call(&asker_at(STRANGER), ops::ASK_OPEN, &open_args(&card(), 0));
    assert_eq!(code(refused).0, ErrorCode::Forbidden);
    assert!(cards_as(&r, STRANGER).open(&card()).is_err());
    assert!(r.store.list(None).unwrap().is_empty());
}

#[test]
fn only_the_asker_can_withdraw_its_card() {
    let r = rig();
    let cards = cards_as(&r, ASKER);
    let id = cards.open(&card()).unwrap();
    let stranger = r
        .ops
        .call(&asker_at(STRANGER), ops::ASK_WITHDRAW, &json!({"id": id}));
    assert_eq!(code(stranger).0, ErrorCode::Forbidden);
    let main = r
        .ops
        .call(&asker_at(CLAUDE), ops::ASK_WITHDRAW, &json!({"id": id}));
    assert_eq!(code(main).0, ErrorCode::Forbidden);
    assert_eq!(r.store.get(&id).unwrap().unwrap().state, AskState::Open);
    cards.withdraw(&id);
    assert_eq!(r.store.get(&id).unwrap().unwrap().state, AskState::Gone);
    let late = person(
        &r,
        ops::ASK_ANSWER,
        json!({"id": id, "choice": ALLOW_CHOICE}),
    )
    .unwrap();
    assert_eq!(late["answered"], json!(false));
    let again = r
        .ops
        .call(&asker_at(ASKER), ops::ASK_WITHDRAW, &json!({"id": id}))
        .unwrap();
    assert_eq!(again, json!({"withdrawn": false, "state": "gone"}));
    let cancel = AtomicBool::new(false);
    assert_eq!(
        cards.wait(&id, Duration::from_secs(5), &cancel),
        Ok(Reply::Deny)
    );
}

#[test]
fn withdraw_is_an_agent_read_op() {
    assert!(rig().ops.spec(ops::ASK_WITHDRAW).is_some());
}
