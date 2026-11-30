use super::*;
use crate::contract::Failure;
use notchling_local_api::ClientKind;
use serde_json::json;

fn assert_unavailable(err: ApiError, op: &str) {
    assert_eq!(err.code, ErrorCode::Unavailable, "{op}");
    assert_eq!(
        err.data.as_ref().expect("reason")["reason"],
        "not_built",
        "{op}"
    );
    let failure = Failure::from_api(Some(op), err);
    assert_eq!(failure.code, "unavailable", "{op}");
    assert_eq!(failure.reason, "not_built", "{op}");
}

#[test]
fn phase_three_bot_ops_are_registered_and_return_not_built() {
    let on = Stubs::new(SwitchFlag::in_memory("bots", "Bots are off.", true));
    let off = Stubs::new(SwitchFlag::off("bots", "Bots are off."));
    assert_eq!(SPECS.len(), 4);
    for &(op, spec) in SPECS {
        let caller = Caller {
            tier: spec.tier,
            client: ClientKind::Cli,
            peer: None,
            pid: None,
        };
        assert_eq!(on.spec(op), Some(spec), "{op}");
        assert!(crate::op_kinds::known_ops().contains(&op), "{op}");
        assert!(crate::commands::command_of(op).is_some(), "{op}");
        assert_unavailable(on.call(&caller, op, &json!({})).unwrap_err(), op);
        let err = off.call(&caller, op, &json!({})).unwrap_err();
        if spec.acts || spec.tier == Tier::App {
            assert_eq!(err.code, ErrorCode::Forbidden, "{op}");
            let data = err.data.expect("details");
            assert_eq!(data["reason"], "switch_off", "{op}");
            assert_eq!(data["switch"], "bots", "{op}");
            assert!(data["ask"].is_object(), "{op}");
        } else {
            assert_unavailable(err, op);
        }
    }
}
