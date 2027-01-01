use notchling_engine::bots::machine::Detail;
use notchling_engine::forge::links;
use notchling_kit::Ink;
use notchling_locale as t;
use serde_json::Value;

use super::reviews::plain;

pub const COMMITS_SHOWN: usize = 12;
pub const CHECKS_SHOWN: usize = 12;
const EXCUSED_SHOWN: usize = 20;
pub const PROTECTED_SHOWN: usize = 10;
const HEAD_CHARS: usize = 10;
const SPEC_CHARS: usize = 12;

pub fn step_of(text: &str) -> Option<Detail> {
    Detail::parse(text)
}

pub fn step_word(step: Detail) -> &'static str {
    match step {
        Detail::Writing => t::bots::board_step_writing(),
        Detail::CheckingRepro => t::bots::board_step_checking_repro(),
        Detail::Checking => t::bots::board_step_checking(),
        Detail::Preparing => t::bots::board_step_preparing(),
        Detail::Fixing => t::bots::board_step_fixing(),
        Detail::StepUp => t::bots::board_step_step_up(),
        Detail::Reviewing => t::bots::board_step_reviewing(),
        Detail::ReReviewing => t::bots::board_step_re_reviewing(),
        Detail::Publishing => t::bots::board_step_publishing(),
        Detail::Ci => t::bots::board_step_ci(),
        Detail::Ready => t::bots::board_step_ready(),
        Detail::Limit => t::bots::board_step_limit(),
        Detail::Budget => t::bots::board_step_budget(),
        Detail::Wip => t::bots::board_step_wip(),
        Detail::NoMachine => t::bots::board_step_no_machine(),
        Detail::LowDisk => t::bots::board_step_low_disk(),
        Detail::LowMemory => t::bots::board_step_low_memory(),
        Detail::SlowHere => t::bots::board_step_slow_here(),
        Detail::Leftover => t::bots::board_step_leftover(),
        Detail::VaultOff => t::bots::board_step_vault_off(),
        Detail::NeedsNetwork => t::bots::board_step_needs_network(),
        Detail::Unsaved => t::bots::board_step_unsaved(),
        Detail::CiRed => t::bots::board_step_ci_red(),
        Detail::TooBig => t::bots::board_step_too_big(),
        Detail::Protected => t::bots::board_step_protected(),
        Detail::ReproUnclear => t::bots::board_step_repro_unclear(),
        Detail::ReviewSplit => t::bots::board_step_review_split(),
    }
}

pub fn step_ink(step: Detail) -> Ink {
    match step {
        Detail::Ready
        | Detail::CiRed
        | Detail::TooBig
        | Detail::Protected
        | Detail::ReproUnclear
        | Detail::ReviewSplit => Ink::Needs,
        _ => Ink::Working,
    }
}

pub fn row_step(detail: Option<&str>) -> Option<Detail> {
    detail.and_then(step_of).filter(|d| *d != Detail::Limit)
}

pub fn parked_reason(step: Option<Detail>) -> Option<&'static str> {
    Some(match step? {
        Detail::Limit => t::bots::room_parked_limit(),
        Detail::Budget => t::bots::room_parked_budget(),
        Detail::Wip => t::bots::room_parked_wip(),
        Detail::NoMachine => t::bots::room_parked_no_machine(),
        Detail::LowDisk => t::bots::room_parked_low_disk(),
        Detail::LowMemory => t::bots::room_parked_low_memory(),
        Detail::SlowHere => t::bots::room_parked_slow_here(),
        Detail::Leftover => t::bots::room_parked_leftover(),
        Detail::VaultOff => t::bots::room_parked_vault_off(),
        Detail::NeedsNetwork => t::bots::room_parked_needs_network(),
        Detail::Unsaved => t::bots::room_parked_unsaved(),
        _ => return None,
    })
}

pub fn wait_note(step: Option<Detail>) -> Option<&'static str> {
    Some(match step? {
        Detail::CiRed => t::bots::room_wait_ci_red(),
        Detail::TooBig => t::bots::room_wait_too_big(),
        Detail::Protected => t::bots::room_wait_protected(),
        Detail::ReproUnclear => t::bots::room_wait_repro_unclear(),
        Detail::ReviewSplit => t::bots::room_wait_review_split(),
        Detail::Ready => t::bots::room_wait_ready(),
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pr {
    pub number: u64,
    pub url: Option<String>,
    pub draft: bool,
}

impl Pr {
    pub fn line(&self) -> String {
        let number = self.number.to_string();
        if self.draft {
            t::bots::room_pr_draft(&number)
        } else {
            t::bots::room_pr_ready(&number)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Checks {
    pub passed: i64,
    pub failed: i64,
    pub running: i64,
}

impl Checks {
    pub fn any(&self) -> bool {
        self.passed + self.failed + self.running > 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub attempt: i64,
    pub writer_runs: i64,
    pub step_ups: i64,
    pub fix_rounds: i64,
    pub review_rounds: i64,
    pub ci_rounds: i64,
    pub check_ms: i64,
    pub head: Option<String>,
    pub pr: Option<Pr>,
    pub checks: Checks,
    pub parked_until_ms: Option<i64>,
    pub week_percent: Option<i64>,
    pub step: Option<Detail>,
}

fn count(value: &Value, key: &str) -> i64 {
    value
        .get(key)
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .clamp(0, 1_000_000)
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn github_url(value: &Value) -> Option<String> {
    text(value, "url").filter(|url| links::is_page(url))
}

fn pr_of(progress: &Value) -> Option<Pr> {
    let pr = progress.get("pr").filter(|p| p.is_object())?;
    Some(Pr {
        number: pr.get("number").and_then(Value::as_u64)?,
        url: github_url(pr),
        draft: pr.get("draft").and_then(Value::as_bool) != Some(false),
    })
}

fn checks_of(progress: &Value) -> Checks {
    let Some(checks) = progress.get("checks").filter(|c| c.is_object()) else {
        return Checks::default();
    };
    Checks {
        passed: count(checks, "passed"),
        failed: count(checks, "failed"),
        running: count(checks, "running"),
    }
}

impl Progress {
    pub fn from_reply(progress: &Value, detail: Option<&str>) -> Option<Progress> {
        if !progress.is_object() {
            return None;
        }
        let step = text(progress, "detail")
            .as_deref()
            .and_then(step_of)
            .or_else(|| detail.and_then(step_of));
        Some(Progress {
            attempt: count(progress, "attempt"),
            writer_runs: count(progress, "writerRuns"),
            step_ups: count(progress, "stepUps"),
            fix_rounds: count(progress, "fixRounds"),
            review_rounds: count(progress, "reviewRounds"),
            ci_rounds: count(progress, "ciRounds"),
            check_ms: count(progress, "checkMs"),
            head: text(progress, "head").map(|h| short(&h, HEAD_CHARS)),
            pr: pr_of(progress),
            checks: checks_of(progress),
            parked_until_ms: progress
                .get("parkedUntil")
                .and_then(Value::as_i64)
                .filter(|ms| *ms > 0),
            week_percent: progress
                .get("weekShare")
                .and_then(Value::as_f64)
                .filter(|share| share.is_finite() && *share >= 0.0)
                .map(|share| (share * 100.0).round().min(999.0) as i64),
            step,
        })
    }

    pub fn facts(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.attempt > 0 {
            out.push(t::bots::room_attempt(&self.attempt.to_string()));
        }
        if self.fix_rounds + self.review_rounds + self.ci_rounds > 0 {
            out.push(t::bots::room_rounds(
                &self.fix_rounds.to_string(),
                &self.review_rounds.to_string(),
                &self.ci_rounds.to_string(),
            ));
        }
        if self.writer_runs > 0 {
            out.push(t::bots::room_writer_runs(
                self.writer_runs,
                &self.step_ups.to_string(),
            ));
        }
        if let Some(pr) = &self.pr {
            out.push(pr.line());
        }
        if let Some(head) = self.head.as_ref().filter(|h| !h.is_empty()) {
            out.push(t::bots::room_head(head));
        }
        if self.check_ms > 0 {
            out.push(t::bots::room_check_time(&crate::chat::format::duration(
                self.check_ms as f64 / 1000.0,
            )));
        }
        if let Some(percent) = self.week_percent {
            out.push(t::bots::room_week_share(&percent.to_string()));
        }
        out
    }

    pub fn shows(&self) -> bool {
        self.step.is_some() || self.pr.is_some() || self.checks.any() || !self.facts().is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProofLine {
    pub text: String,
    pub ink: Ink,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    pub lines: Vec<ProofLine>,
}

fn result_word(result: &str) -> &'static str {
    match result {
        "pass" => t::bots::room_result_pass(),
        "fail" => t::bots::room_result_fail(),
        "skip" => t::bots::room_result_skip(),
        "timeout" => t::bots::room_result_timeout(),
        _ => t::bots::room_result_other(),
    }
}

fn result_ink(result: &str) -> Ink {
    match result {
        "pass" => Ink::Done,
        "fail" | "timeout" => Ink::Expired,
        "skip" => Ink::TextFaint,
        _ => Ink::TextMuted,
    }
}

fn verdict_word(verdict: &str) -> &'static str {
    match verdict {
        "approve" => t::bots::room_verdict_approve(),
        "changes" => t::bots::room_verdict_changes(),
        _ => t::bots::room_verdict_other(),
    }
}

fn role_word(role: &str) -> Option<&'static str> {
    Some(match role {
        "test" => t::bots::room_proof_role_test(),
        "fix" => t::bots::room_proof_role_fix(),
        "review_fix" => t::bots::room_proof_role_review_fix(),
        "ci_fix" => t::bots::room_proof_role_ci_fix(),
        _ => return None,
    })
}

fn muted(text: String) -> ProofLine {
    ProofLine {
        text,
        ink: Ink::TextMuted,
    }
}

fn word_of(value: &Value, key: &str, max: usize) -> String {
    plain(&text(value, key).unwrap_or_default(), max)
}

fn commit_lines(proof: &Value, out: &mut Vec<ProofLine>) {
    let commits: Vec<String> = proof
        .get("commits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let role = role_word(&word_of(c, "role", 12))?;
            let sha = short(&word_of(c, "sha", 64), 7);
            (!sha.is_empty()).then(|| format!("{role} {sha}"))
        })
        .take(COMMITS_SHOWN)
        .collect();
    if !commits.is_empty() {
        out.push(muted(t::bots::room_proof_commits(&commits.join(", "))));
    }
}

fn repro_line(proof: &Value, out: &mut Vec<ProofLine>) {
    let Some(repro) = proof.get("repro").filter(|r| r.is_object()) else {
        return;
    };
    let side = |key: &str| {
        repro
            .get(key)
            .map(|s| word_of(s, "result", 12))
            .unwrap_or_default()
    };
    let (main, branch) = (side("main"), side("branch"));
    let ink = if main == "fail" && branch == "pass" {
        Ink::Done
    } else {
        Ink::Expired
    };
    out.push(ProofLine {
        text: t::bots::room_proof_repro(result_word(&main), result_word(&branch)),
        ink,
    });
}

fn part_lines(part: Option<&Value>, node: &str, out: &mut Vec<ProofLine>) {
    let list = part.and_then(|part| part.get("crates")?.as_array());
    let (Some(part), Some(crates)) = (part, list) else {
        return;
    };
    let says = |key: &str| part.get(key).and_then(Value::as_bool) == Some(true);
    out.push(muted(match crates.len() {
        0 => t::bots::publish_part_none(node),
        count if says("all") => t::bots::publish_part(count, node),
        count => format!(
            "{} {}",
            t::bots::publish_part(count, node),
            t::bots::publish_part_others()
        ),
    }));
    if says("wide") {
        out.push(muted(t::bots::publish_part_wide().to_string()));
    }
}

fn check_lines(proof: &Value, out: &mut Vec<ProofLine>) {
    for check in proof
        .get("checks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(CHECKS_SHOWN)
    {
        let result = word_of(check, "result", 12);
        let ms = check.get("ms").and_then(Value::as_i64).unwrap_or(0).max(0);
        let node = word_of(check, "node", 24);
        out.push(ProofLine {
            text: t::bots::room_proof_check(
                &word_of(check, "kind", 24),
                &node,
                &crate::chat::format::duration(ms as f64 / 1000.0),
            ),
            ink: result_ink(&result),
        });
        part_lines(check.get("part"), &node, out);
        let named = |key: &str| -> Vec<&str> {
            let all = check.get(key).and_then(Value::as_array).into_iter();
            let mut names: Vec<_> = all.flatten().filter_map(Value::as_str).collect();
            if names.len() > EXCUSED_SHOWN {
                names.truncate(EXCUSED_SHOWN);
                names.push("…");
            }
            names
        };
        let (excused, again, missing) = (named("excused"), named("again"), named("missing"));
        if !excused.is_empty() {
            out.push(muted(t::bots::room_proof_excused(&excused.join(", "))));
        }
        if !again.is_empty() {
            out.push(muted(t::bots::room_proof_again(&again.join(", "))));
        }
        if !missing.is_empty() {
            out.push(muted(t::bots::room_proof_missing(&missing.join(", "))));
        }
    }
}

fn zone_lines(proof: &Value, out: &mut Vec<ProofLine>) {
    if let Some(zone) = proof.get("zone").filter(|z| z.is_object()) {
        let result = word_of(zone, "result", 12);
        out.push(ProofLine {
            text: t::bots::room_proof_zone(result_word(&result)),
            ink: result_ink(&result),
        });
        let files: Vec<String> = zone
            .get("protected")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|p| plain(p, 120))
            .filter(|p| !p.is_empty())
            .take(PROTECTED_SHOWN)
            .collect();
        if !files.is_empty() {
            out.push(ProofLine {
                text: t::bots::room_proof_protected(&files.join(", ")),
                ink: Ink::Needs,
            });
        }
    }
    if let Some(scope) = proof.get("scope").filter(|s| s.is_object()) {
        out.push(muted(t::bots::room_proof_scope(
            &count(scope, "files").to_string(),
            &count(scope, "lines").to_string(),
        )));
    }
}

fn review_lines(proof: &Value, out: &mut Vec<ProofLine>) {
    let Some(review) = proof.get("review").filter(|r| r.is_object()) else {
        return;
    };
    let verdict = word_of(review, "verdict", 12);
    let ink = match verdict.as_str() {
        "approve" => Ink::Done,
        "changes" => Ink::Needs,
        _ => Ink::TextMuted,
    };
    out.push(ProofLine {
        text: t::bots::room_proof_review(
            count(review, "rounds"),
            &word_of(review, "model", 40),
            verdict_word(&verdict),
        ),
        ink,
    });
    if let Some(findings) = review.get("findings").filter(|f| f.is_object()) {
        out.push(muted(t::bots::room_proof_findings(
            &count(findings, "must").to_string(),
            &count(findings, "should").to_string(),
        )));
    }
}

fn short(text: &str, max: usize) -> String {
    plain(text, 64).chars().take(max).collect()
}

fn author_lines(proof: &Value, out: &mut Vec<ProofLine>) {
    if let Some(writer) = proof.get("writer").filter(|w| w.is_object()) {
        out.push(muted(t::bots::room_proof_writer(
            &word_of(writer, "model", 40),
            &word_of(writer, "tool", 24),
            &word_of(writer, "effort", 12),
        )));
    }
    if let Some(cost) = proof.get("cost").filter(|c| c.is_object()) {
        out.push(muted(t::bots::room_proof_cost(
            &count(cost, "units").to_string(),
            &count(cost, "tokens").to_string(),
        )));
    }
}

impl Proof {
    pub fn from_reply(proof: &Value) -> Option<Proof> {
        if !proof.is_object() {
            return None;
        }
        let mut lines = Vec::new();
        if let Some(sha) = proof
            .get("spec")
            .and_then(|s| text(s, "sha256"))
            .map(|s| short(&s, SPEC_CHARS))
            .filter(|s| !s.is_empty())
        {
            lines.push(muted(t::bots::room_proof_spec(&sha)));
        }
        commit_lines(proof, &mut lines);
        repro_line(proof, &mut lines);
        check_lines(proof, &mut lines);
        zone_lines(proof, &mut lines);
        review_lines(proof, &mut lines);
        author_lines(proof, &mut lines);
        (!lines.is_empty()).then_some(Proof { lines })
    }
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
