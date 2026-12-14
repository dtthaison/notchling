use crate::bots_ops::refuse;
use crate::bots_recipe::CancelToken;
use crate::bots_review_ports::{Delegate, FakeDelegate, ReviewError, ReviewRequest, Reviewer};
use crate::bots_review_real::{interpret, RealReviewer, ROLE};
use crate::bots_verify::{FakeReproducer, Repro, ReproError, Target, Verifier};
use crate::op_group::OpGroup;
use notchling_engine::bots::evals::{self, BrainReply, CaseResult, EvalCase, EvalSet, SetResult};
use notchling_engine::bots::review::{changed_lines, Severity, MAX_CHANGED_LINES};
use notchling_engine::bots::review_state::ProjectRepo;
use notchling_engine::bots::verify::Candidate;
use notchling_engine::bots::BotStore;
use notchling_engine::github::{FakeGitHub, Issue, Untrusted};
use notchling_local_api::{ops, ApiError, Caller, OpSpec, Tier};
use notchling_locale as t;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

const PROJECT: &str = "eval/project";
const NOW_MS: i64 = 1_800_000_000_000;
const RECORDED_MODEL: &str = "recorded";
const USAGE: &str = "bots.eval.run takes {\"bot\": text?, \"skill\": text?, \"live\": bool?}";
static SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
pub struct BotsEval {
    live: OnceLock<Arc<RealReviewer>>,
}

pub enum Brain<'a> {
    Recorded(&'a [BrainReply]),
    Live(&'a Arc<RealReviewer>),
}

fn text_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn recorded_delegate(replies: &[BrainReply]) -> Arc<FakeDelegate> {
    let fake = FakeDelegate::default().with_picks(
        ROLE,
        &[(
            "agy".to_string(),
            RECORDED_MODEL.to_string(),
            "high".to_string(),
        )],
    );
    for r in replies {
        fake.reply(match r.error() {
            Some(_) => Err(ReviewError::Failed),
            None => Ok(r.reply().to_string()),
        });
    }
    Arc::new(fake)
}

fn scratch_root() -> PathBuf {
    std::env::temp_dir().join(format!(
        "notchling-bot-eval-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::SeqCst)
    ))
}

fn repro_of(input: &Value) -> Vec<Result<Repro, ReproError>> {
    match input.get("repro") {
        Some(Value::String(s)) if s == "unavailable" => vec![Err(ReproError::Unavailable)],
        Some(Value::String(s)) if s == "failed" => vec![Err(ReproError::Failed)],
        Some(Value::Object(o)) => {
            if let Some(r) = o.get("reproduced") {
                vec![Ok(Repro::Reproduced {
                    test: text_of(r, "test").unwrap_or("").to_string(),
                    how: text_of(r, "how").unwrap_or("").to_string(),
                })]
            } else {
                let why = o.get("notReproduced").and_then(Value::as_str).unwrap_or("");
                vec![Ok(Repro::NotReproduced {
                    why: why.to_string(),
                })]
            }
        }
        _ => Vec::new(),
    }
}

fn issue_of(input: &Value) -> Issue {
    Issue {
        number: input.get("number").and_then(Value::as_u64).unwrap_or(1),
        is_pull_request: false,
        state: "open".into(),
        author: text_of(input, "author").unwrap_or("someone").into(),
        association: text_of(input, "association").unwrap_or("MEMBER").into(),
        labels: Vec::new(),
        updated_at: "2027-01-15T08:00:00Z".into(),
        title_hash: "title-hash".into(),
        body_hash: "body-hash".into(),
        title: Untrusted::new(text_of(input, "title").unwrap_or("").into()),
        body: Untrusted::new(text_of(input, "body").unwrap_or("").into()),
    }
}

fn others_of(input: &Value) -> Vec<Candidate> {
    input
        .get("others")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|o| Candidate {
                    number: o.get("number").and_then(Value::as_u64).unwrap_or(0),
                    title: text_of(o, "title").unwrap_or("").into(),
                    at_secs: o.get("atSecs").and_then(Value::as_u64).unwrap_or(0),
                    outside: o.get("outside").and_then(Value::as_bool).unwrap_or(false),
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn verifier_case(input: &Value, judge: Arc<dyn Delegate>) -> Value {
    let root = scratch_root();
    let _ = std::fs::create_dir_all(root.join("docs"));
    if let Some(goals) = text_of(input, "goals") {
        let _ = std::fs::write(root.join("docs/goals.md"), goals);
    }
    let store = Arc::new(BotStore::in_memory_for_tests());
    let _ = store.set_project_repo(&ProjectRepo {
        project: PROJECT.into(),
        repo: PROJECT.into(),
        root: root.to_string_lossy().into_owned(),
        trusted: Vec::new(),
    });
    let verifier = Verifier::new(
        store,
        Arc::new(FakeGitHub::fake()),
        judge,
        Arc::new(FakeReproducer::new(repro_of(input))),
        Arc::new(|job| job()),
        Arc::new(|| NOW_MS),
    );
    let got = match verifier.pick(Some(PROJECT)) {
        Ok(target) => verdict_of(&verifier, &target, input),
        Err(_) => json!({"outcome": "no_target"}),
    };
    let _ = std::fs::remove_dir_all(&root);
    got
}

fn verdict_of(verifier: &Verifier, target: &Target, input: &Value) -> Value {
    let row = verifier.verify_issue(target, &issue_of(input), &others_of(input));
    json!({
        "class": row.class,
        "outcome": row.outcome,
        "confidence": row.confidence,
        "duplicateOf": row.duplicate_of,
        "missing": row.missing,
        "test": row.test,
    })
}

pub fn reviewer_case(input: &Value, brain: &Brain<'_>) -> Value {
    let diff = text_of(input, "diff").unwrap_or("");
    let truncated = input
        .get("truncated")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if truncated || changed_lines(diff) > MAX_CHANGED_LINES {
        return json!({"outcome": "too_large"});
    }
    let done = match brain {
        Brain::Recorded(replies) => match replies.first() {
            Some(r) => interpret(&r.line(), RECORDED_MODEL.into(), NOW_MS),
            None => Err(ReviewError::Failed),
        },
        Brain::Live(real) => real.review(
            &ReviewRequest {
                repo: PROJECT.into(),
                number: input.get("number").and_then(Value::as_u64).unwrap_or(1),
                head_sha: "0".repeat(40),
                base_ref: "main".into(),
                title: text_of(input, "title").unwrap_or("").into(),
                body: text_of(input, "body").unwrap_or("").into(),
                diff: diff.into(),
                truncated,
            },
            &CancelToken::new(),
        ),
    };
    match done {
        Ok(done) => json!({
            "outcome": "reviewed",
            "verdict": done.findings.verdict.as_str(),
            "high": done.findings.count(Severity::High),
            "medium": done.findings.count(Severity::Medium),
            "low": done.findings.count(Severity::Low),
        }),
        Err(ReviewError::Limit { .. } | ReviewError::ReplyLimit { .. }) => {
            json!({"outcome": "limit"})
        }
        Err(ReviewError::Unparsable) => json!({"outcome": "unparsable"}),
        Err(ReviewError::NoPick) => json!({"outcome": "no_pick"}),
        Err(ReviewError::Cancelled | ReviewError::Failed) => json!({"outcome": "failed"}),
    }
}

fn assistant_case(skill: &str, case: &EvalCase, brain: &Brain<'_>) -> (Value, String) {
    match brain {
        Brain::Recorded(replies) => {
            let mut at = 0;
            evals::assistant_run(skill, &case.input, &mut |_| {
                let r = replies.get(at).map(|r| r.reply().to_string());
                at += 1;
                r
            })
        }
        Brain::Live(real) => {
            let pick = real.picks(ROLE).into_iter().next();
            evals::assistant_run(skill, &case.input, &mut |prompt| {
                let pick = pick.as_ref()?;
                real.ask(pick, prompt, &CancelToken::new()).ok()
            })
        }
    }
}

pub fn run_case(set: &EvalSet, case: &EvalCase, brain: &Brain<'_>) -> CaseResult {
    let (got, reply) = match set.bot.as_str() {
        evals::VERIFIER => {
            let judge: Arc<dyn Delegate> = match brain {
                Brain::Recorded(replies) => recorded_delegate(replies),
                Brain::Live(real) => (*real).clone(),
            };
            (verifier_case(&case.input, judge), String::new())
        }
        evals::REVIEWER => (reviewer_case(&case.input, brain), String::new()),
        _ => assistant_case(&set.skill, case, brain),
    };
    CaseResult::graded(case, got, &reply)
}

pub fn run_sets(sets: &[EvalSet], live: Option<&Arc<RealReviewer>>) -> Value {
    let results: Vec<SetResult> = sets
        .iter()
        .map(|set| SetResult {
            bot: set.bot.clone(),
            skill: set.skill.clone(),
            cases: set
                .cases
                .iter()
                .map(|case| {
                    let brain = match live {
                        Some(real) => Brain::Live(real),
                        None => Brain::Recorded(&case.brain),
                    };
                    run_case(set, case, &brain)
                })
                .collect(),
        })
        .collect();
    evals::report(&results, live.is_some())
}

impl BotsEval {
    pub fn new() -> Arc<BotsEval> {
        Arc::new(BotsEval::default())
    }

    pub fn bind_live(&self, real: Arc<RealReviewer>) {
        let _ = self.live.set(real);
    }

    fn run(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let word = |key: &str| match args.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.as_str())),
            Some(_) => Err(ApiError::bad_request(USAGE)),
        };
        let (bot, skill) = (word("bot")?, word("skill")?);
        let live = match args.get("live") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(ApiError::bad_request(USAGE)),
        };
        let sets = evals::pick(bot, skill).map_err(|e| {
            let text = match &e {
                evals::PickError::UnknownBot(b) => {
                    t::bots::assistant_eval_unknown_bot(b, &evals::bots().join(", "))
                }
                evals::PickError::UnknownSkill(s) => t::bots::assistant_eval_unknown_skill(s),
            };
            ApiError::bad_request(text).with_reason(e.reason())
        })?;
        if !live {
            return Ok(run_sets(&sets, None));
        }
        if caller.tier != Tier::App {
            return Err(refuse(t::bots::assistant_eval_live_user_only(), "app_only"));
        }
        let real = self
            .live
            .get()
            .ok_or_else(|| refuse(t::bots::assistant_eval_no_live_brain(), "not_yet"))?;
        Ok(run_sets(&sets, Some(real)))
    }
}

impl OpGroup for BotsEval {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::BOTS_EVAL_RUN => Some(OpSpec::AGENT_READ),
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_EVAL_RUN => self.run(caller, args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "bots_eval_tests.rs"]
mod tests;
