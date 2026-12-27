use super::tests::{methods, rig, rig_with, started};
use super::*;
use crate::tools::acp::fake::{FakeSpawner, Responder};
use serde_json::json;

fn announcing(reply: Value) -> Responder {
    let plain = super::tests::responder();
    Arc::new(
        move |message: &Value, host: &crate::tools::acp::fake::FakeHandle| {
            let (Some(method), Some(id)) = (message["method"].as_str(), message.get("id")) else {
                return;
            };
            let result = match method {
                "initialize" => {
                    json!({"agentCapabilities": {"_meta": {"notchling": {"compact": true}}}})
                }
                "session/compact" => {
                    let mut answer = reply.clone();
                    answer["jsonrpc"] = json!("2.0");
                    answer["id"] = id.clone();
                    host.push(&answer);
                    return;
                }
                _ => return plain(message, host),
            };
            host.push(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
        },
    )
}

#[test]
fn an_agent_that_announces_nothing_has_no_compact() {
    let rig = rig();
    let (id, _host) = started(&rig);
    assert!(!rig.runner.compacts(&id));
    assert!(!rig.runner.compacts("not-open"));
}

#[test]
fn compact_is_asked_of_the_agent_that_announces_it() {
    let rig = rig_with(FakeSpawner::with_responder(announcing(
        json!({"result": {}}),
    )));
    let (id, host) = started(&rig);
    assert!(rig.runner.compacts(&id));
    rig.runner.compact(&id, "keep the tests").unwrap();
    assert_eq!(methods(&host).last().unwrap(), "session/compact");
    assert_eq!(
        host.requests("session/compact")[0]["params"],
        json!({"sessionId": id, "focus": "keep the tests"})
    );
}

#[test]
fn a_compact_the_agent_refuses_says_why() {
    let refusal = json!({"error": {"code": -32000, "message": "nothing to shorten"}});
    let rig = rig_with(FakeSpawner::with_responder(announcing(refusal)));
    let (id, host) = started(&rig);
    let refused = rig.runner.compact(&id, "").unwrap_err();
    assert!(
        refused.to_string().contains("nothing to shorten"),
        "{refused}"
    );
    assert_eq!(
        host.requests("session/compact")[0]["params"],
        json!({"sessionId": id})
    );
}
