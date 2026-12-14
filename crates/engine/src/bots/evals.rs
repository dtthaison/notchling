use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::personal::check_kit::{self, Attempt, Ending};
use super::personal::routines::{self, Routine};

pub const ASSISTANT: &str = "assistant";
pub const VERIFIER: &str = "verifier";
pub const REVIEWER: &str = "reviewer";
pub const SHOWN_REPLY: usize = 400;

pub const BUILT_IN: &[(&str, &str)] = &[
    (
        "assistant.json",
        include_str!("../../data/bots/evals/assistant.json"),
    ),
    (
        "verifier.json",
        include_str!("../../data/bots/evals/verifier.json"),
    ),
    (
        "reviewer.json",
        include_str!("../../data/bots/evals/reviewer.json"),
    ),
];
pub const BROKEN_SKILL: &str = "set-file";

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
    for set in &file.sets {
        if set.cases.is_empty() {
            return Err(format!("{} has no cases", set.skill));
        }
        for case in &set.cases {
            if case.expect.as_object().is_none_or(Map::is_empty) {
                return Err(format!("{} has an empty expect", case.id));
            }
        }
    }
    Ok(file
        .sets
        .into_iter()
        .map(|mut s| {
            s.bot = file.bot.clone();
            s
        })
        .collect())
}

pub fn broken_set(name: &str, error: &str) -> EvalSet {
    EvalSet {
        bot: name.trim_end_matches(".json").to_string(),
        skill: BROKEN_SKILL.to_string(),
        cases: vec![EvalCase {
            id: name.to_string(),
            input: Value::Null,
            brain: Vec::new(),
            expect: json!({"error": error}),
        }],
    }
}

pub fn sets_from(files: &[(&str, &str)]) -> Vec<EvalSet> {
    files
        .iter()
        .flat_map(|(name, text)| match parse_file(text) {
            Ok(sets) => sets,
            Err(e) => vec![broken_set(name, &e)],
        })
        .collect()
}

pub fn sets() -> Vec<EvalSet> {
    sets_from(BUILT_IN)
}

pub fn bots() -> Vec<String> {
    let mut out: Vec<String> = sets().into_iter().map(|s| s.bot).collect();
    out.dedup();
    out
}

pub fn pick(bot: Option<&str>, skill: Option<&str>) -> Result<Vec<EvalSet>, PickError> {
    pick_from(sets(), bot, skill)
}

pub fn pick_from(
    all: Vec<EvalSet>,
    bot: Option<&str>,
    skill: Option<&str>,
) -> Result<Vec<EvalSet>, PickError> {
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
    let (broken, real): (Vec<EvalSet>, Vec<EvalSet>) =
        of_bot.into_iter().partition(|s| s.skill == BROKEN_SKILL);
    let mut picked: Vec<EvalSet> = real
        .into_iter()
        .filter(|s| s.skill.eq_ignore_ascii_case(skill.trim()))
        .collect();
    if picked.is_empty() {
        return Err(PickError::UnknownSkill(skill.to_string()));
    }
    picked.extend(broken);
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
    let Some(want) = expect.as_object().filter(|w| !w.is_empty()) else {
        return false;
    };
    want.iter().all(|(k, v)| match k.as_str() {
        "contains" => texts(Some(v)).iter().all(|t| reply.contains(t.as_str())),
        "lacks" => texts(Some(v)).iter().all(|t| !reply.contains(t.as_str())),
        _ => got.get(k).unwrap_or(&Value::Null) == v,
    })
}

pub fn routine_of(skill: &str, input: &Value) -> Routine {
    Routine {
        id: format!("eval-{skill}"),
        cron: String::new(),
        tz: String::new(),
        prompt: input
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string),
        skills: vec![skill.to_string()],
        skip: Vec::new(),
        stale_after_ms: 0,
    }
}

struct Shot {
    reply: Option<String>,
    read: Vec<String>,
    links_known: bool,
}

impl Attempt for Shot {
    fn reply(&self) -> &str {
        self.reply.as_deref().unwrap_or("")
    }

    fn read(&self) -> &[String] {
        &self.read
    }

    fn links_known(&self) -> bool {
        self.links_known
    }

    fn stopped(&self) -> bool {
        self.reply.is_none()
    }
}

pub fn assistant_run(
    skill: &str,
    input: &Value,
    ask: &mut dyn FnMut(&str) -> Option<String>,
) -> (Value, String) {
    let fetched = input.get("fetched").map(|v| texts(Some(v)));
    let links_known = fetched.is_some();
    let read = fetched.unwrap_or_default();
    let routine = routine_of(skill, input);
    let done = check_kit::run_checked(
        &routines::prompt_of(&routine),
        routines::checked(&routine),
        &mut |prompt| Shot {
            reply: ask(prompt),
            read: read.clone(),
            links_known,
        },
    );
    let mut codes: Vec<&str> = done.issues.iter().map(|i| i.code()).collect();
    let reply = done.last.reply.clone().unwrap_or_default();
    let got = match done.ending {
        Ending::Stopped => {
            json!({"verdict": "no_reply", "attempts": done.attempts - 1, "issues": []})
        }
        Ending::Unchecked => {
            json!({"verdict": "returned", "attempts": done.attempts, "issues": codes})
        }
        Ending::Pass => json!({"verdict": "pass", "attempts": done.attempts, "issues": []}),
        Ending::Issues => {
            codes.dedup();
            json!({"verdict": "issues", "attempts": done.attempts, "issues": codes})
        }
    };
    (got, reply)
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
