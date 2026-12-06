use notchling_local_api::ops;
use serde_json::json;

use super::model::Change;
use super::wire;

fn changes() -> Vec<Change> {
    vec![Change {
        key: "tiers.t0".into(),
        value: json!(["docs/**"]),
    }]
}

#[test]
fn reads_name_the_project() {
    for (request, op) in [
        (wire::config("octo/hello"), ops::DELIVERY_CONFIG_GET),
        (wire::status("octo/hello"), ops::DELIVERY_STATUS),
        (wire::metrics("octo/hello"), ops::DELIVERY_METRICS),
        (wire::train_status("octo/hello"), ops::DELIVERY_TRAIN_STATUS),
    ] {
        assert_eq!(request.op, op);
        assert_eq!(request.args, json!({"project": "octo/hello"}));
    }
    assert_eq!(wire::projects().op, ops::PROJECTS_LIST);
}

#[test]
fn saving_sends_the_changes_to_the_propose_op_and_the_preview_to_the_read_op() {
    let propose = wire::propose("octo/hello", &changes());
    assert_eq!(propose.op, ops::DELIVERY_CONFIG_PROPOSE);
    assert_eq!(
        propose.args,
        json!({"project": "octo/hello", "changes": [{"key": "tiers.t0", "value": ["docs/**"]}]})
    );
    let preview = wire::preview("octo/hello", &changes());
    assert_eq!(preview.op, ops::DELIVERY_CONFIG_SET);
    assert_eq!(preview.args, propose.args);
}

#[test]
fn the_train_switch_turns_off_only_when_asked() {
    assert_eq!(
        wire::train_run("octo/hello", false).args,
        json!({"project": "octo/hello"})
    );
    assert_eq!(
        wire::train_run("octo/hello", true).args,
        json!({"project": "octo/hello", "off": true})
    );
    assert_eq!(wire::train_run("a/b", true).op, ops::DELIVERY_TRAIN_RUN);
}
