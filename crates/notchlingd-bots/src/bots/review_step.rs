use crate::bots_build_ports::{
    BuildFailure, BuildItem, ModelPick, StepReview, StepReviewRequest, StepReviewResult,
};
use crate::bots_first_asks::{on_job, OnJob};
use crate::bots_ports::Clock;
use crate::bots_recipe::CancelToken;
use crate::bots_review::{MAX_WALLS, QUOTA_KIND, REVIEW_DAILY_CAP};
use crate::bots_review_ports::{held_reason, Delegate, Pick, ReviewError};
use crate::bots_review_real::reply_limit;
use notchling_engine::delegate::review_loop::same_model;
use notchling_engine::delegate::target::may_answer_outside_text;
use notchling_locale as t;
use notchling_work::bots::outputs::{NewOutput, OutputStore, Trust};
use notchling_work::bots::proof::{FindingCounts, ProofCheck, ReviewVerdict};
use notchling_work::bots::publish_text::check_lines;
use notchling_work::bots::review::{
    local_prompt, must_should, parse_local, report, Findings, LocalMeta, ParseError, ReportInput,
    Verdict, REPORT_KIND, REPORT_MIME,
};
use notchling_work::bots::review_state::ReviewRow;
use notchling_work::bots::BotStore;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

pub const BOT: &str = "builder";
pub const ROLES: [&str; 2] = ["review-final", "review"];
pub const PARSE_TRIES: u32 = 2;
const DEFAULT_WAIT_MS: i64 = 60 * 60_000;

pub struct StepReviewer {
    delegate: Arc<dyn Delegate>,
    store: Arc<BotStore>,
    outputs: Arc<OutputStore>,
    clock: Arc<dyn Clock>,
    cancel: CancelToken,
    mistakes: Option<std::path::PathBuf>,
    walls: Mutex<HashMap<Head, u32>>,
}

type Head = (String, String, String, u32);
type Candidate = (&'static str, Pick);

fn fail(reason: &'static str) -> BuildFailure {
    BuildFailure { reason }
}

fn word<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

pub fn checks_summary(checks: &[ProofCheck]) -> String {
    checks
        .iter()
        .map(|c| {
            let mut line = format!("{} {} on {}", word(&c.kind), word(&c.result), c.node);
            for said in check_lines(c) {
                line.push_str(&format!("; {}", said.trim_end_matches('.')));
            }
            if !c.missing.is_empty() {
                let missing = c.missing.join(", ");
                line.push_str(&format!("; not on that machine, so not run: {missing}"));
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn on_item(project: &str, item: &str) -> OnJob {
    on_job(format!("item {project} {item}"))
}

enum Failed {
    Unparsable,
    Other(ReviewError),
}

impl StepReviewer {
    pub fn new(
        delegate: Arc<dyn Delegate>,
        store: Arc<BotStore>,
        outputs: Arc<OutputStore>,
        clock: Arc<dyn Clock>,
        cancel: CancelToken,
    ) -> StepReviewer {
        StepReviewer {
            delegate,
            store,
            outputs,
            clock,
            cancel,
            mistakes: None,
            walls: Mutex::default(),
        }
    }

    pub fn with_mistakes(mut self, data_dir: Option<std::path::PathBuf>) -> StepReviewer {
        self.mistakes = data_dir;
        self
    }

    fn candidates(&self, writer: &ModelPick) -> Vec<Candidate> {
        let mut found: Vec<Candidate> = Vec::new();
        for role in ROLES {
            for pick in self.delegate.kept_picks(role) {
                if may_answer_outside_text(&pick.0)
                    && !same_model(&pick.1, &writer.model)
                    && !found.iter().any(|(_, own)| *own == pick)
                {
                    found.push((role, pick));
                }
            }
        }
        found
    }

    fn take(&self, project: &str) -> Result<(), BuildFailure> {
        let who = format!("project:{project}");
        match self
            .store
            .take_quota(&who, QUOTA_KIND, REVIEW_DAILY_CAP, self.clock.now_ms())
        {
            Ok(true) => Ok(()),
            Ok(false) => Err(fail("capped")),
            Err(_) => Err(fail("store")),
        }
    }

    fn give_back(&self, project: &str) {
        let who = format!("project:{project}");
        let _ = self.store.give_quota(&who, QUOTA_KIND, self.clock.now_ms());
    }

    fn walls(&self) -> MutexGuard<'_, HashMap<Head, u32>> {
        self.walls.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn spent(&self, head: &Head) -> bool {
        self.walls().get(head).is_some_and(|n| *n >= MAX_WALLS)
    }

    fn once(
        &self,
        (role, pick): &Candidate,
        prompt: &str,
        cancel: &CancelToken,
    ) -> Result<Findings, Failed> {
        let reply = self
            .delegate
            .ask_as(role, pick, prompt, cancel)
            .map_err(Failed::Other)?;
        match parse_local(&reply) {
            Ok(found) => Ok(found),
            Err(ParseError::NotJson) if reply_limit(&reply).is_some() => {
                Err(Failed::Other(ReviewError::ReplyLimit {
                    resets_at: self.clock.now_ms() + DEFAULT_WAIT_MS,
                }))
            }
            Err(_) => Err(Failed::Unparsable),
        }
    }

    fn turn(
        &self,
        head: &Head,
        pick: &Candidate,
        prompt: &str,
        cancel: &CancelToken,
    ) -> Result<Findings, &'static str> {
        let project = &head.0;
        let mut tries = 0;
        loop {
            if cancel.is_cancelled() {
                return Err("cancelled");
            }
            if self.spent(head) {
                return Err("walled");
            }
            self.take(project).map_err(|failure| failure.reason)?;
            tries += 1;
            match self.once(pick, prompt, cancel) {
                Ok(found) => return Ok(found),
                Err(Failed::Unparsable) if tries < PARSE_TRIES => {}
                Err(Failed::Unparsable) => return Err("unparsable"),
                Err(Failed::Other(ReviewError::ReplyLimit { .. })) => {
                    *self.walls().entry(head.clone()).or_default() += 1;
                    let spent = self.spent(head);
                    return Err(if spent { "walled" } else { "limit" });
                }
                Err(Failed::Other(ReviewError::Limit { .. })) => {
                    self.give_back(project);
                    return Err(if tries > 1 { "unparsable" } else { "limit" });
                }
                Err(Failed::Other(ReviewError::Cancelled)) => return Err("cancelled"),
                Err(Failed::Other(ReviewError::NoPick)) => return Err("no_pick"),
                Err(Failed::Other(_)) => return Err("failed"),
            }
        }
    }

    fn first_reviewed(
        &self,
        head: &Head,
        picks: Vec<Candidate>,
        prompt: &str,
        cancel: &CancelToken,
    ) -> Result<(Pick, Findings), &'static str> {
        let mut broke = false;
        let mut unread = false;
        for pick in picks {
            if self.delegate.allowed(&pick.1).is_err() {
                continue;
            }
            match self.turn(head, &pick, prompt, cancel) {
                Ok(found) => {
                    self.walls().remove(head);
                    return Ok((pick.1, found));
                }
                Err("failed") => broke = true,
                Err("unparsable") => unread = true,
                Err("limit" | "no_pick") => {}
                Err("capped" | "store") if broke => return Err("failed"),
                Err("capped" | "store") if unread => return Err("unparsable"),
                Err(reason) => return Err(reason),
            }
        }
        Err(match (broke, unread) {
            (true, _) => "failed",
            (false, true) => "unparsable",
            (false, false) => "limit",
        })
    }

    fn save(&self, request: &StepReviewRequest, pick: &Pick, found: &Findings) -> Option<String> {
        let now = self.clock.now_ms();
        let input = ReportInput {
            repo: "",
            number: 0,
            head_sha: &request.head,
            model: &pick.1,
            truncated: false,
        };
        let bytes = report(&input, found);
        let run = request.item.run.clone().unwrap_or_default();
        let new = NewOutput {
            kind: REPORT_KIND,
            mime: REPORT_MIME,
            run: &run,
            item: Some(&request.item.item),
            bot: BOT,
            project: &request.item.project,
            trust: Trust::Bot,
            created_ms: now,
        };
        self.outputs.put(&self.store, &new, &bytes).ok()
    }

    fn record(
        &self,
        request: &StepReviewRequest,
        pick: &Pick,
        found: &Findings,
        output: &Option<String>,
    ) -> Result<(), BuildFailure> {
        let row = ReviewRow {
            project: request.item.project.clone(),
            repo: String::new(),
            pull: 0,
            head_sha: request.head.clone(),
            run: request.item.run.clone().unwrap_or_default(),
            output: output.clone().unwrap_or_default(),
            verdict: found.verdict.as_str().to_string(),
            total: found.findings.len() as u32,
            high: found.count(notchling_work::bots::review::Severity::High),
            medium: found.count(notchling_work::bots::review::Severity::Medium),
            low: found.count(notchling_work::bots::review::Severity::Low),
            too_large: false,
            created_ms: self.clock.now_ms(),
            model: Some(pick.1.clone()),
        };
        self.store
            .add_pipeline_review(&row)
            .map(|_| ())
            .map_err(|_| fail("store"))
    }
}

const NOTES_MAX: usize = 10;

fn notes_of(found: &Findings) -> Vec<String> {
    found
        .findings
        .iter()
        .take(NOTES_MAX)
        .map(|f| format!("{}:{} {} ({})", f.file, f.line, f.claim, f.evidence))
        .collect()
}

impl StepReview for StepReviewer {
    fn held(&self, writer: &ModelPick) -> Option<String> {
        let found = self.candidates(writer).into_iter();
        let picks: Vec<Pick> = found.map(|(_, pick)| pick).collect();
        if !picks.is_empty() {
            return held_reason(self.delegate.as_ref(), &picks);
        }
        let why = self.delegate.refusals_of(&picks);
        Some(why.unwrap_or_else(|| t::bots::review_held_no_model().to_string()))
    }

    fn handed_over(&self, item: &BuildItem) {
        self.walls()
            .retain(|head, _| head.0 != item.project || head.1 != item.item);
    }

    fn review(&self, request: StepReviewRequest) -> Result<StepReviewResult, BuildFailure> {
        self.review_run(request, &self.cancel)
    }

    fn review_run(
        &self,
        request: StepReviewRequest,
        cancel: &CancelToken,
    ) -> Result<StepReviewResult, BuildFailure> {
        let _job = on_item(&request.item.project, &request.item.item);
        let picks = self.candidates(&request.writer);
        if picks.is_empty() {
            return Err(fail("no_pick"));
        }
        let checks = checks_summary(&request.checks);
        let meta = LocalMeta {
            item: &request.item.item,
            base: &request.base,
            head: &request.head,
            spec: &request.spec,
            checks: &checks,
        };
        let Some(prompt) = local_prompt(&meta, &request.diff) else {
            return Err(fail("failed"));
        };
        let head = (
            request.item.project.clone(),
            request.item.item.clone(),
            request.head.clone(),
            self.store
                .times_queued_again(&request.item.item)
                .unwrap_or_default(),
        );
        let (pick, found) = self
            .first_reviewed(&head, picks, &prompt, cancel)
            .map_err(fail)?;
        let output = self.save(&request, &pick, &found);
        self.record(&request, &pick, &found, &output)?;
        if let Some(data_dir) = &self.mistakes {
            crate::checks_mistakes::note_review_at(
                data_dir,
                &crate::checks_mistakes::bot_place(&self.store, &request.item.project),
                &request.item.project,
                &request.head,
                request.item.run.as_deref().unwrap_or_default(),
                self.clock.now_ms(),
                &found,
            );
        }
        let (must, should) = must_should(&found);
        Ok(StepReviewResult {
            pick: ModelPick {
                tool: pick.0,
                model: pick.1,
                effort: pick.2,
            },
            verdict: match found.verdict {
                Verdict::Merge => ReviewVerdict::Merge,
                _ => ReviewVerdict::Changes,
            },
            findings: FindingCounts { must, should },
            output,
            notes: notes_of(&found),
        })
    }
}

#[cfg(test)]
#[path = "review_step_tests.rs"]
mod tests;
