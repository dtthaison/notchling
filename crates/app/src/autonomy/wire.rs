use notchling_engine::delivery::autonomy_level::Level;
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::json;

use crate::acting::Request;

pub fn projects() -> Request {
    Request {
        op: ops::PROJECTS_LIST,
        args: json!({}),
    }
}

pub fn read(project: &str) -> Request {
    Request {
        op: ops::PROJECTS_AUTONOMY,
        args: json!({ "project": project }),
    }
}

pub fn set(project: &str, level: Level, was: Level) -> Request {
    Request {
        op: ops::PROJECTS_AUTONOMY_SET,
        args: json!({ "project": project, "level": level, "was": was }),
    }
}

pub fn merge_status(project: &str) -> Request {
    Request {
        op: ops::DELIVERY_MERGE_STATUS,
        args: json!({ "project": project }),
    }
}

pub fn merge_ask(project: &str) -> Request {
    Request {
        op: ops::DELIVERY_MERGE_ASK,
        args: json!({ "project": project, "reason": t::settings::autonomy_merge_reason() }),
    }
}

pub fn permissions(project: &str) -> Request {
    Request {
        op: ops::DELIVERY_PERMISSION_LIST,
        args: json!({ "project": project }),
    }
}

pub fn permission_ask(project: &str, name: &str) -> Request {
    Request {
        op: ops::DELIVERY_PERMISSION_ASK,
        args: json!({ "project": project, "name": name, "reason": t::settings::github_switch_reason() }),
    }
}

pub fn permission_off(project: &str, name: &str) -> Request {
    Request {
        op: ops::DELIVERY_PERMISSION_OFF,
        args: json!({ "project": project, "name": name }),
    }
}

pub fn merge_off(project: &str) -> Request {
    Request {
        op: ops::DELIVERY_MERGE_OFF,
        args: json!({ "project": project }),
    }
}
