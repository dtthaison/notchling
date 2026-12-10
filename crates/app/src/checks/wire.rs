use notchling_local_api::ops;
use serde_json::json;

use crate::acting::Request;

pub fn scorecards() -> Request {
    Request {
        op: ops::CHECKS_SCORECARD,
        args: json!({}),
    }
}

pub fn scan(project: &str) -> Request {
    Request {
        op: ops::CHECKS_SCAN,
        args: json!({ "path": project }),
    }
}

pub fn config(project: &str) -> Request {
    Request {
        op: ops::CHECKS_CONFIG_GET,
        args: json!({ "path": project }),
    }
}

pub fn approve(project: &str, set: &str, hash: &str) -> Request {
    Request {
        op: ops::CHECKS_CONFIG_APPROVE,
        args: json!({ "path": project, "set": set, "hash": hash }),
    }
}

pub fn run(project: &str, set: &str) -> Request {
    Request {
        op: ops::CHECKS_RUN,
        args: json!({ "path": project, "set": set }),
    }
}
