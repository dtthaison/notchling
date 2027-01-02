use notchling_local_api::ops;
use serde_json::{json, Value};

use crate::acting::Request;

pub fn scorecards() -> Request {
    Request {
        op: ops::CHECKS_SCORECARD,
        args: json!({}),
    }
}

pub fn gate_status() -> Request {
    Request {
        op: ops::CHECKS_GATE_STATUS,
        args: json!({}),
    }
}

pub fn gate_set(project: &str, on: bool) -> Request {
    Request {
        op: ops::CHECKS_GATE_SET,
        args: json!({ "path": project, "on": on }),
    }
}

pub fn rules(project: &str) -> Request {
    Request {
        op: ops::PROJECTS_RULES,
        args: json!({ "project": project }),
    }
}

pub fn rule_set(project: &str, rule: &str, on: bool, was: bool) -> Request {
    Request {
        op: ops::PROJECTS_RULES_SET,
        args: json!({ "project": project, "rule": rule, "on": on, "was": was }),
    }
}

pub fn lessons(project: &str) -> Request {
    Request {
        op: ops::CHECKS_LESSONS_LIST,
        args: json!({ "path": project }),
    }
}

pub fn lesson_set(
    project: &str,
    lesson: &str,
    off_because: Option<&str>,
    expected: Option<&Value>,
) -> Request {
    let mut args = json!({ "path": project, "lesson": lesson, "on": off_because.is_none() });
    if let Some(reason) = off_because {
        args["reason"] = json!(reason);
    }
    if let Some(expected) = expected {
        args["expected"] = expected.clone();
    }
    Request {
        op: ops::CHECKS_LESSONS_SET,
        args,
    }
}

pub fn bot_renew(project: &str, bot: &str) -> Request {
    Request {
        op: ops::BOTS_RENEW_REQUEST,
        args: json!({ "project": project, "bot": bot, "ask": true }),
    }
}

pub fn warm_set(project: &str, on: bool) -> Request {
    Request {
        op: ops::CHECKS_GATE_SET,
        args: json!({ "path": project, "warmStart": on }),
    }
}

pub fn scan(project: &str) -> Request {
    Request {
        op: ops::CHECKS_SCAN,
        args: json!({ "path": project }),
    }
}

pub fn mistakes() -> Request {
    Request {
        op: ops::CHECKS_MISTAKES_LIST,
        args: json!({}),
    }
}

pub fn upgrades(project: &str) -> Request {
    Request {
        op: ops::CHECKS_UPGRADES_LIST,
        args: json!({ "path": project }),
    }
}

pub fn upgrade_start(project: &str, job: &str) -> Request {
    Request {
        op: ops::CHECKS_UPGRADES_ANSWER,
        args: json!({ "path": project, "job": job, "answer": "start" }),
    }
}

pub fn upgrade_open(project: &str, job: &str) -> Request {
    Request {
        op: ops::CHECKS_UPGRADES_ANSWER,
        args: json!({ "path": project, "job": job, "answer": "open" }),
    }
}

pub fn upgrade_not_now(project: &str, job: &str) -> Request {
    Request {
        op: ops::CHECKS_UPGRADES_ANSWER,
        args: json!({ "path": project, "job": job, "answer": "not_now" }),
    }
}

pub fn config(project: &str) -> Request {
    Request {
        op: ops::CHECKS_CONFIG_GET,
        args: json!({ "path": project }),
    }
}

pub fn setup(project: &str, lesson: Option<&str>) -> Request {
    let mut args = json!({ "path": project, "ask": true, "reason": "Settings > Checks" });
    if let Some(lesson) = lesson {
        args["lesson"] = json!(lesson);
    }
    Request {
        op: ops::CHECKS_SETUP_REQUEST,
        args,
    }
}

pub fn undo_plan(project: &str) -> Request {
    Request {
        op: ops::CHECKS_SETUP_UNDO_PLAN,
        args: json!({ "path": project }),
    }
}

pub fn undo_apply(project: &str, setup: &str, plan: &str) -> Request {
    Request {
        op: ops::CHECKS_SETUP_UNDO_APPLY,
        args: json!({ "path": project, "setup": setup, "plan": plan }),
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

pub fn evals(project: &str) -> Request {
    Request {
        op: ops::CHECKS_EVALS_LIST,
        args: json!({ "path": project }),
    }
}

pub fn eval_run(project: &str, eval: &str) -> Request {
    Request {
        op: ops::CHECKS_EVALS_RUN,
        args: json!({ "path": project, "eval": eval }),
    }
}
