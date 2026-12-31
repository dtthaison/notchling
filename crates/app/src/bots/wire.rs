use notchling_local_api::ops;
use serde_json::{json, Value};

use super::model::{list, parked_ids, Raw, BUILDER, RUNS_SHOWN};
use super::reviews::{ReviewRow, REVIEWS_SHOWN};
use super::verdicts::VERDICTS_SHOWN;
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

pub fn triggers_request(project: &str, bot: &str) -> Request {
    Request {
        op: ops::BOTS_TRIGGERS,
        args: json!({"project": project, "bot": bot}),
    }
}

pub fn bot_request(project: &str, bot: &str) -> Request {
    Request {
        op: ops::BOTS_GET,
        args: json!({"project": project, "bot": bot}),
    }
}

pub fn reviews_request(project: &str) -> Request {
    Request {
        op: ops::BOTS_REVIEWS,
        args: json!({"project": project, "limit": REVIEWS_SHOWN}),
    }
}

pub fn verdicts_request(project: &str) -> Request {
    Request {
        op: ops::BOTS_VERDICTS,
        args: json!({"project": project, "limit": VERDICTS_SHOWN}),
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
    for bot in list(bots, "bots") {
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
    for row in list(&bots, "bots") {
        let (Some(project), Some(bot)) = (row["project"].as_str(), row["bot"].as_str()) else {
            continue;
        };
        if let Ok(triggers) = read(&triggers_request(project, bot)) {
            raw.triggers
                .insert((project.to_owned(), bot.to_owned()), triggers);
        }
        if bot == BUILDER {
            if let Ok(builder) = read(&bot_request(project, bot)) {
                raw.builders.push((project.to_owned(), builder));
            }
        }
    }
    for project in projects_of(&bots) {
        if let Ok(runs) = read(&runs_request(&project)) {
            raw.runs.push((project.clone(), runs));
        }
        if let Ok(reviews) = read(&reviews_request(&project)) {
            raw.reviews.push((project.clone(), reviews));
        }
        if let Ok(verdicts) = read(&verdicts_request(&project)) {
            raw.verdicts.push((project.clone(), verdicts));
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
