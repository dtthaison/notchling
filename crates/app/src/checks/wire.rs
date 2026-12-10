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
