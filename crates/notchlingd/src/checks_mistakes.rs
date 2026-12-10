use crate::checks_ops::{project_path, ChecksOps, Clock};
use crate::inbox_ops::Responder;
use notchling_engine::checks::config::sha256_hex;
use notchling_engine::checks::ledger::{
    brief, card_detail, ci_step, failing_test, from_train, generic, guard_rule, prints_of_run,
    review_finding, row_json, tool_code, Example, Hit, Ledger, Print, Row, Source, State,
};
use notchling_engine::checks::runner::{RunResult, Verdict};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State as CardState};
use notchling_local_api::ApiError;
use notchling_locale as t;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const CARD_PREFIX: &str = "checks-rule:";
pub const BRIEFS: &str = "checks/briefs";
pub const MAP: &str = "docs/feature-map.md";
const CARD_DAYS_MS: i64 = 14 * 86_400_000;
const MAX_FIELD: usize = 400;

#[derive(Default)]
pub struct Mistakes {
    pub(crate) ledger: Option<Arc<Ledger>>,
    pub(crate) data_dir: Option<PathBuf>,
}

impl Mistakes {
    pub fn new(data_dir: Option<&Path>) -> Mistakes {
        Mistakes {
            ledger: data_dir.map(|d| Arc::new(Ledger::new(d))),
            data_dir: data_dir.map(Path::to_path_buf),
        }
    }
}

pub fn card_id(project: &str, fingerprint: &str) -> String {
    let hash = sha256_hex(format!("{project}\u{1f}{fingerprint}").as_bytes());
    format!("{CARD_PREFIX}{}", &hash[..16])
}

pub fn card_item(row: &Row, now_ms: i64) -> Item {
    Item {
        id: card_id(&row.project, &row.fingerprint),
        kind: Kind::Notice,
        title: t::inbox::mistakes_title(&row.fingerprint),
        detail: card_detail(row, now_ms),
        created_ms: now_ms,
        expires_ms: Some(now_ms + CARD_DAYS_MS),
        actions: vec![
            Action {
                id: ActionId::Choice1,
                label: t::inbox::mistakes_write().to_string(),
                primary: true,
            },
            Action {
                id: ActionId::Choice2,
                label: t::inbox::mistakes_not_now().to_string(),
                primary: false,
            },
            Action {
                id: ActionId::Choice3,
                label: t::inbox::mistakes_never().to_string(),
                primary: false,
            },
        ],
        state: CardState::Open,
        ..Default::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Write,
    NotNow,
    Never,
}

impl Answer {
    pub fn parse(text: &str) -> Option<Answer> {
        match text {
            "write" => Some(Answer::Write),
            "not_now" | "not-now" | "decline" => Some(Answer::NotNow),
            "never" => Some(Answer::Never),
            _ => None,
        }
    }

    fn of_action(action: ActionId) -> Option<Answer> {
        match action {
            ActionId::Choice1 => Some(Answer::Write),
            ActionId::Choice2 => Some(Answer::NotNow),
            ActionId::Choice3 => Some(Answer::Never),
            _ => None,
        }
    }
}

pub fn note_ejected(data_dir: &Path, project: &str, at: u64, pr: u64, reason: &str) {
    let event = notchling_engine::delivery::train::history::Event {
        at,
        project: project.to_string(),
        kind: notchling_engine::delivery::train::history::Kind::Ejected,
        prs: vec![pr],
        sha: None,
        reason: Some(reason.to_string()),
        waited: Vec::new(),
    };
    if let Some((print, hit)) = from_train(&event) {
        let _ = Ledger::new(data_dir).record_quiet(project, &print, hit);
    }
}

pub fn map_of(project: &str) -> Option<String> {
    let path = Path::new(project).join(MAP);
    path.is_file().then(|| path.display().to_string())
}

pub fn apply(
    ledger: &Ledger,
    data_dir: Option<&Path>,
    project: &str,
    fingerprint: &str,
    answer: Answer,
    now_ms: i64,
) -> Result<(Row, Option<String>), String> {
    match answer {
        Answer::NotNow => Ok((ledger.decline(project, fingerprint, now_ms)?, None)),
        Answer::Never => Ok((ledger.never(project, fingerprint)?, None)),
        Answer::Write => {
            let row = ledger.accept(project, fingerprint)?;
            let text = brief(&row, map_of(project).as_deref(), now_ms);
            let saved = match data_dir {
                Some(dir) => Some(save_brief(dir, &row, &text)?),
                None => None,
            };
            Ok((row, saved.or(Some(text))))
        }
    }
}

fn save_brief(data_dir: &Path, row: &Row, text: &str) -> Result<String, String> {
    let dir = data_dir.join(BRIEFS);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = card_id(&row.project, &row.fingerprint).replace(':', "-");
    let path = dir.join(format!("{name}.md"));
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

struct CardAnswer {
    ledger: Arc<Ledger>,
    data_dir: Option<PathBuf>,
    project: String,
    fingerprint: String,
    clock: Clock,
}

impl Responder for CardAnswer {
    fn answered(&self, _item: &Item, action: ActionId) -> bool {
        let Some(answer) = Answer::of_action(action) else {
            return false;
        };
        apply(
            &self.ledger,
            self.data_dir.as_deref(),
            &self.project,
            &self.fingerprint,
            answer,
            (self.clock)(),
        )
        .is_ok()
    }
}

fn text_arg<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, ApiError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() && s.len() <= MAX_FIELD => {
            Ok(Some(s.trim()))
        }
        Some(_) => Err(ApiError::bad_request(format!(
            "{key} must be text of at most {MAX_FIELD} characters"
        ))),
    }
}

pub fn print_of(args: &Value) -> Result<(Print, Source), ApiError> {
    let source = match text_arg(args, "source")? {
        Some(s) => Source::parse(s)
            .ok_or_else(|| ApiError::bad_request("source is one of gate, ci, review, guard"))?,
        None => Source::Review,
    };
    let tool = text_arg(args, "tool")?;
    let print = if let (Some(tool), Some(code)) = (tool, text_arg(args, "code")?) {
        tool_code(tool, code)
    } else if let Some(test) = text_arg(args, "test")? {
        failing_test(tool.unwrap_or("test"), test)
    } else if let Some(job) = text_arg(args, "job")? {
        ci_step(job, text_arg(args, "step")?)
    } else if let Some(rule) = text_arg(args, "guardRule")? {
        guard_rule(rule)
    } else if let Some(category) = text_arg(args, "category")? {
        review_finding(category, text_arg(args, "rule")?, text_arg(args, "file")?)
    } else if let Some(line) = text_arg(args, "line")? {
        generic(text_arg(args, "step")?.unwrap_or("check"), line)
    } else {
        return Err(ApiError::bad_request(
            "checks.mistakes.record takes {tool, code}, {test}, {job, step?}, {guardRule}, {category, rule?, file?} or {line}",
        ));
    };
    Ok((print, source))
}

fn example_of(args: &Value) -> Result<Example, ApiError> {
    Ok(Example {
        run: text_arg(args, "run")?.map(str::to_string),
        file: text_arg(args, "file")?.map(str::to_string),
        line: args
            .get("fileLine")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok()),
    })
}

fn required_project(args: &Value, op: &str) -> Result<String, ApiError> {
    project_path(args)?
        .map(|p| p.display().to_string())
        .ok_or_else(|| {
            ApiError::bad_request(format!(
                "{op} takes {{\"path\": an absolute project folder}}"
            ))
        })
}

fn fingerprint_arg(args: &Value, op: &str) -> Result<String, ApiError> {
    text_arg(args, "fingerprint")?
        .map(str::to_string)
        .ok_or_else(|| ApiError::bad_request(format!("{op} takes a fingerprint")))
}

impl ChecksOps {
    fn ledger(&self) -> Result<&Arc<Ledger>, ApiError> {
        self.mistakes
            .ledger
            .as_ref()
            .ok_or_else(|| ApiError::internal("checks has no data folder"))
    }

    fn raise_rule(&self, row: &Row) -> Option<String> {
        let ledger = self.mistakes.ledger.clone()?;
        let now = (self.clock)();
        let item = card_item(row, now);
        let id = item.id.clone();
        if let Some(inbox) = self.gate.inbox.get() {
            inbox.raise(
                item,
                Some(Arc::new(CardAnswer {
                    ledger: ledger.clone(),
                    data_dir: self.mistakes.data_dir.clone(),
                    project: row.project.clone(),
                    fingerprint: row.fingerprint.clone(),
                    clock: self.clock.clone(),
                })),
            );
        }
        ledger.set_card(&row.project, &row.fingerprint, &id).ok();
        Some(id)
    }

    pub(crate) fn sweep(&self) {
        let Some(ledger) = self.mistakes.ledger.clone() else {
            return;
        };
        for row in ledger.sweep((self.clock)()).unwrap_or_default() {
            self.raise_rule(&row);
        }
    }

    pub(crate) fn feed_gate(&self, project: &str, session: &str, result: &RunResult) {
        if result.verdict != Verdict::Fail {
            return;
        }
        let Some(ledger) = self.mistakes.ledger.clone() else {
            return;
        };
        let now = (self.clock)();
        for (print, example) in prints_of_run(result) {
            let hit = Hit {
                at_ms: now,
                session: session.to_string(),
                source: Source::Gate,
                example,
            };
            if let Ok(Some(row)) = ledger.record(project, &print, hit, now) {
                self.raise_rule(&row);
            }
        }
        self.sweep();
    }

    pub(crate) fn mistakes_list(&self, args: &Value) -> Result<Value, ApiError> {
        let ledger = self.ledger()?;
        self.sweep();
        let now = (self.clock)();
        let project = project_path(args)?.map(|p| p.display().to_string());
        if let Some(fingerprint) = text_arg(args, "fingerprint")? {
            let project = project
                .ok_or_else(|| ApiError::bad_request("a fingerprint needs the project's path"))?;
            let row = ledger
                .get(&project, fingerprint)
                .ok_or_else(|| ApiError::bad_request("no such fingerprint in the ledger"))?;
            let mut out = row_json(&row, now);
            out["brief"] = json!(brief(&row, map_of(&project).as_deref(), now));
            return Ok(json!({"mistakes": [out]}));
        }
        let mut rows = ledger.rows(project.as_deref());
        rows.sort_by_key(|r| std::cmp::Reverse(r.tally(now).count));
        let list: Vec<Value> = rows.iter().map(|r| row_json(r, now)).collect();
        Ok(json!({"mistakes": list}))
    }

    pub(crate) fn mistakes_propose(&self, args: &Value) -> Result<Value, ApiError> {
        let op = "checks.mistakes.propose";
        let project = required_project(args, op)?;
        let fingerprint = fingerprint_arg(args, op)?;
        let row = self
            .ledger()?
            .propose(&project, &fingerprint)
            .map_err(ApiError::bad_request)?;
        let card = self.raise_rule(&row);
        Ok(json!({"mistake": row_json(&row, (self.clock)()), "card": card}))
    }

    pub(crate) fn mistakes_record(&self, args: &Value) -> Result<Value, ApiError> {
        let project = required_project(args, "checks.mistakes.record")?;
        let (print, source) = print_of(args)?;
        let session = text_arg(args, "session")?
            .unwrap_or(source.as_str())
            .to_string();
        let now = (self.clock)();
        let hit = Hit {
            at_ms: now,
            session,
            source,
            example: example_of(args)?,
        };
        let ledger = self.ledger()?;
        let raised = ledger
            .record(&project, &print, hit, now)
            .map_err(ApiError::internal)?;
        let card = raised.as_ref().and_then(|row| self.raise_rule(row));
        let row = ledger
            .get(&project, &print.key)
            .ok_or_else(|| ApiError::internal("the ledger lost the row"))?;
        Ok(json!({"mistake": row_json(&row, now), "card": card}))
    }

    pub(crate) fn mistakes_answer(&self, args: &Value) -> Result<Value, ApiError> {
        let op = "checks.mistakes.answer";
        let project = required_project(args, op)?;
        let fingerprint = fingerprint_arg(args, op)?;
        let ledger = self.ledger()?;
        let now = (self.clock)();
        let answer = text_arg(args, "answer")?.unwrap_or("");
        if answer == "ruled" {
            let rule = text_arg(args, "rule")?
                .ok_or_else(|| ApiError::bad_request("ruled takes the rule id"))?;
            let row = ledger
                .ruled(&project, &fingerprint, rule)
                .map_err(ApiError::bad_request)?;
            return Ok(json!({"mistake": row_json(&row, now)}));
        }
        let answer = Answer::parse(answer).ok_or_else(|| {
            ApiError::bad_request("answer is one of write, not_now, never, ruled")
        })?;
        let (row, brief) = apply(
            ledger,
            self.mistakes.data_dir.as_deref(),
            &project,
            &fingerprint,
            answer,
            now,
        )
        .map_err(ApiError::bad_request)?;
        if let (Some(inbox), Some(card)) = (self.gate.inbox.get(), row.card.as_deref()) {
            inbox.withdraw(card);
        }
        let mut out = json!({"mistake": row_json(&row, now)});
        if row.state == State::Accepted {
            out["brief"] = json!(brief);
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "checks_mistakes_tests.rs"]
mod checks_mistakes_tests;
