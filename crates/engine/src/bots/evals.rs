use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::personal::check_kit::{self, Verdict};
use super::personal::skills;

pub const ASSISTANT: &str = "assistant";
pub const VERIFIER: &str = "verifier";
pub const REVIEWER: &str = "reviewer";
pub const SHOWN_REPLY: usize = 400;

const BUILT_IN: &[&str] = &[
    include_str!("../../data/bots/evals/assistant.json"),
    include_str!("../../data/bots/evals/verifier.json"),
    include_str!("../../data/bots/evals/reviewer.json"),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BrainReply {
    Text(String),
    Full {
        #[serde(default)]
        reply: String,
        #[serde(default)]
        error: Option<String>,
    },
}

impl BrainReply {
    pub fn reply(&self) -> &str {
        match self {
            BrainReply::Text(t) => t,
            BrainReply::Full { reply, .. } => reply,
        }
    }

    pub fn error(&self) -> Option<&str> {
        match self {
            BrainReply::Text(_) => None,
            BrainReply::Full { error, .. } => error.as_deref(),
        }
    }

    pub fn line(&self) -> String {
        json!({"reply": self.reply(), "error": self.error()}).to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EvalCase {
    pub id: String,
    #[serde(default)]
    pub input: Value,
    #[serde(default)]
    pub brain: Vec<BrainReply>,
    pub expect: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EvalSet {
    #[serde(default)]
    pub bot: String,
    pub skill: String,
    pub cases: Vec<EvalCase>,
}

#[derive(Deserialize)]
struct SetFile {
    bot: String,
    sets: Vec<EvalSet>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickError {
    UnknownBot(String),
    UnknownSkill(String),
}

impl PickError {
    pub fn reason(&self) -> &'static str {
        match self {
            PickError::UnknownBot(_) => "unknown_bot",
            PickError::UnknownSkill(_) => "unknown_skill",
        }
    }
}

pub fn parse_file(text: &str) -> Result<Vec<EvalSet>, String> {
    let file: SetFile = serde_json::from_str(text).map_err(|e| e.to_string())?;
    Ok(file
        .sets
        .into_iter()
        .map(|mut s| {
            s.bot = file.bot.clone();
            s
        })
        .collect())
}

pub fn sets() -> Vec<EvalSet> {
    BUILT_IN
        .iter()
        .filter_map(|text| parse_file(text).ok())
        .flatten()
        .collect()
}

pub fn bots() -> Vec<String> {
    let mut out: Vec<String> = sets().into_iter().map(|s| s.bot).collect();
    out.dedup();
    out
}

pub fn pick(bot: Option<&str>, skill: Option<&str>) -> Result<Vec<EvalSet>, PickError> {
    let all = sets();
    let of_bot: Vec<EvalSet> = match bot {
        Some(b) => all
            .into_iter()
            .filter(|s| s.bot.eq_ignore_ascii_case(b.trim()))
            .collect(),
        None => all,
    };
    if of_bot.is_empty() {
        return Err(PickError::UnknownBot(bot.unwrap_or_default().to_string()));
    }
    let Some(skill) = skill else {
        return Ok(of_bot);
    };
    let picked: Vec<EvalSet> = of_bot
        .into_iter()
        .filter(|s| s.skill.eq_ignore_ascii_case(skill.trim()))
        .collect();
    if picked.is_empty() {
        return Err(PickError::UnknownSkill(skill.to_string()));
    }
    Ok(picked)
}

fn texts(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub fn matches(expect: &Value, got: &Value, reply: &str) -> bool {
    let Some(want) = expect.as_object() else {
        return false;
    };
    want.iter().all(|(k, v)| match k.as_str() {
        "contains" => texts(Some(v)).iter().all(|t| reply.contains(t.as_str())),
        "lacks" => texts(Some(v)).iter().all(|t| !reply.contains(t.as_str())),
        _ => got.get(k).unwrap_or(&Value::Null) == v,
    })
}

pub fn skill_prompt(skill: &str, input: &Value) -> String {
    let body = skills::builtin(skill)
        .map(|b| b.skill_md().to_string())
        .unwrap_or_default();
    let message = input.get("message").and_then(Value::as_str).unwrap_or("");
    format!("{body}\n\n{message}")
}

pub fn assistant_run(
    skill: &str,
    input: &Value,
    ask: &mut dyn FnMut(&str) -> Option<String>,
) -> (Value, String) {
    let fetched = input.get("fetched").map(|v| texts(Some(v)));
    let links_known = fetched.is_some();
    let read = fetched.unwrap_or_default();
    let checked = check_kit::checked_skill(skill);
    let base = skill_prompt(skill, input);
    let mut prompt = base.clone();
    let mut attempt = 0u32;
    loop {
        let Some(reply) = ask(&prompt) else {
            return (
                json!({"verdict": "no_reply", "attempts": attempt, "issues": []}),
                String::new(),
            );
        };
        let issues = check_kit::brief_issues(&reply, &read, links_known);
        let codes: Vec<&str> = issues.iter().map(|i| i.code()).collect();
        if !checked {
            return (
                json!({"verdict": "returned", "attempts": attempt + 1, "issues": codes}),
                reply,
            );
        }
        match check_kit::verdict(&issues, attempt) {
            Verdict::Pass => {
                return (
                    json!({"verdict": "pass", "attempts": attempt + 1, "issues": []}),
                    reply,
                )
            }
            Verdict::EndWithIssues => {
                let mut codes = codes;
                codes.dedup();
                return (
                    json!({"verdict": "issues", "attempts": attempt + 1, "issues": codes}),
                    reply,
                );
            }
            Verdict::Again { .. } => {
                attempt += 1;
                prompt = format!("{base}\n\n{}", check_kit::feedback(&issues));
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CaseResult {
    pub id: String,
    pub passed: bool,
    pub expected: Value,
    pub got: Value,
}

impl CaseResult {
    pub fn graded(case: &EvalCase, mut got: Value, reply: &str) -> CaseResult {
        let passed = matches(&case.expect, &got, reply);
        if !reply.is_empty() {
            if let Some(map) = got.as_object_mut() {
                map.insert(
                    "reply".to_string(),
                    json!(reply.chars().take(SHOWN_REPLY).collect::<String>()),
                );
            }
        }
        CaseResult {
            id: case.id.clone(),
            passed,
            expected: case.expect.clone(),
            got,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SetResult {
    pub bot: String,
    pub skill: String,
    pub cases: Vec<CaseResult>,
}

pub fn report(sets: &[SetResult], live: bool) -> Value {
    let total: usize = sets.iter().map(|s| s.cases.len()).sum();
    let passed: usize = sets
        .iter()
        .map(|s| s.cases.iter().filter(|c| c.passed).count())
        .sum();
    let shown: Vec<Value> = sets
        .iter()
        .map(|s| {
            let mut m = Map::new();
            m.insert("bot".into(), json!(s.bot));
            m.insert("skill".into(), json!(s.skill));
            m.insert(
                "passed".into(),
                json!(s.cases.iter().filter(|c| c.passed).count()),
            );
            m.insert("total".into(), json!(s.cases.len()));
            m.insert("cases".into(), json!(s.cases));
            Value::Object(m)
        })
        .collect();
    json!({
        "brain": if live { "live" } else { "recorded" },
        "live": live,
        "total": total,
        "passed": passed,
        "failed": total - passed,
        "ok": passed == total,
        "sets": shown,
    })
}
