use notchling_local_api::ops;
use serde_json::{json, Value};

use super::model::Change;
use crate::acting::Request;

pub fn projects() -> Request {
    Request {
        op: ops::PROJECTS_LIST,
        args: json!({}),
    }
}

pub fn config(project: &str) -> Request {
    Request {
        op: ops::DELIVERY_CONFIG_GET,
        args: json!({ "project": project }),
    }
}

pub fn preview(project: &str, changes: &[Change]) -> Request {
    Request {
        op: ops::DELIVERY_CONFIG_SET,
        args: json!({ "project": project, "changes": pairs(changes) }),
    }
}

pub fn tiering(project: &str, changes: &[Change]) -> Request {
    Request {
        op: ops::DELIVERY_CONFIG_PREVIEW,
        args: json!({ "project": project, "changes": pairs(changes) }),
    }
}

pub fn propose(project: &str, changes: &[Change]) -> Request {
    Request {
        op: ops::DELIVERY_CONFIG_PROPOSE,
        args: json!({ "project": project, "changes": pairs(changes) }),
    }
}

pub fn status(project: &str) -> Request {
    Request {
        op: ops::DELIVERY_STATUS,
        args: json!({ "project": project }),
    }
}

pub fn metrics(project: &str) -> Request {
    Request {
        op: ops::DELIVERY_METRICS,
        args: json!({ "project": project }),
    }
}

pub fn train_status(project: &str) -> Request {
    Request {
        op: ops::DELIVERY_TRAIN_STATUS,
        args: json!({ "project": project }),
    }
}

pub fn release_status() -> Request {
    Request {
        op: ops::RELEASE_SMOKE_STATUS,
        args: json!({}),
    }
}

pub fn release_switch(on: bool) -> Request {
    Request {
        op: if on {
            ops::RELEASE_SWITCH_ON
        } else {
            ops::RELEASE_SWITCH_OFF
        },
        args: json!({}),
    }
}

pub fn train_run(project: &str, off: bool) -> Request {
    let mut args = json!({ "project": project });
    if off {
        args["off"] = Value::Bool(true);
    }
    Request {
        op: ops::DELIVERY_TRAIN_RUN,
        args,
    }
}

fn pairs(changes: &[Change]) -> Vec<Value> {
    changes
        .iter()
        .map(|change| json!({ "key": change.key, "value": change.value }))
        .collect()
}
