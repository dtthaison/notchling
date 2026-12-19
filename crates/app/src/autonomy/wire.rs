use notchling_engine::delivery::autonomy::Level;
use notchling_local_api::ops;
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
