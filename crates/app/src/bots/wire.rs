use notchling_local_api::ops;
use serde_json::{json, Value};

use super::model::{parked_ids, Raw, RUNS_SHOWN};
use super::reviews::{ReviewRow, REVIEWS_SHOWN};
use crate::acting::Request;

pub fn list_request() -> Request {
    Request {
        op: ops::BOTS_LIST,
        args: json!({}),
    }
}

pub fn runs_request(project: &str) -> Request {
    Request {
        op: ops::BOTS_RUNS,
        args: json!({"project": project, "limit": RUNS_SHOWN}),
    }
}

pub fn reviews_request(project: &str) -> Request {
    Request {
        op: ops::BOTS_REVIEWS,
        args: json!({"project": project, "limit": REVIEWS_SHOWN}),
    }
}

pub fn feedback_request(project: &str, row: &ReviewRow, useful: bool) -> Request {
    Request {
        op: ops::BOTS_FEEDBACK,
        args: json!({"project": project, "repo": row.repo, "pull": row.pull,
                     "head": row.head, "useful": useful}),
    }
}

pub fn items_request(project: &str) -> Request {
    Request {
        op: ops::WORK_LIST,
        args: json!({"project": project}),
    }
}

pub fn item_request(id: &str) -> Request {
    Request {
        op: ops::WORK_GET,
        args: json!({"id": id}),
    }
}

pub fn stop_all_request() -> Request {
    Request {
        op: ops::BOTS_STOP,
        args: json!({"all": true}),
    }
}

pub fn stop_request(project: &str) -> Request {
    Request {
        op: ops::BOTS_STOP,
        args: json!({"project": project}),
    }
}

pub fn resume_request(project: &str) -> Request {
    Request {
        op: ops::PROJECTS_SET,
        args: json!({"project": project, "paused": false}),
    }
}

pub fn projects_of(bots: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for bot in bots
        .get("bots")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(project) = bot.get("project").and_then(Value::as_str) {
            if !out.iter().any(|p| p == project) {
                out.push(project.to_owned());
            }
        }
    }
    out
}

pub fn fetch(read: &dyn Fn(&Request) -> Result<Value, String>) -> Result<Raw, String> {
    let bots = read(&list_request())?;
    let mut raw = Raw {
        on: bots.get("on").and_then(Value::as_bool) == Some(true),
        ..Raw::default()
    };
    for project in projects_of(&bots) {
        if let Ok(runs) = read(&runs_request(&project)) {
            raw.runs.push((project.clone(), runs));
        }
        if let Ok(reviews) = read(&reviews_request(&project)) {
            raw.reviews.push((project.clone(), reviews));
        }
        let Ok(items) = read(&items_request(&project)) else {
            continue;
        };
        for id in parked_ids(&items) {
            if let Ok(detail) = read(&item_request(&id)) {
                raw.details.push((id, detail));
            }
        }
        raw.items.push((project, items));
    }
    raw.work = read(&super::items::list_request()).ok();
    raw.bots = bots;
    Ok(raw)
}
