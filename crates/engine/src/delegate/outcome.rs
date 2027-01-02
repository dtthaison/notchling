use super::agy_evidence::EditEvidence;
use super::options::Tool;
use serde_json::json;
use std::collections::BTreeMap;

pub const NO_ROOM: &str = "no_room";
pub const LOGIN_NOT_PREPARED: &str = "login_prepare_failed";
pub const NO_ACCOUNT: &str = "no_account";
pub const NO_TURN: &str = "no_turn";

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub tool: Tool,
    pub session: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub reply: String,
    pub media: Vec<String>,
    pub copied: Vec<String>,
    pub declined: Vec<String>,
    pub error: Option<String>,
    pub code: Option<String>,
    pub(super) agy_edit_evidence: Option<EditEvidence>,
    pub(super) api_error: Option<String>,
    pub stderr_only: bool,
    pub timed_out: bool,
    pub seconds: f64,
    pub tokens: Option<u64>,
    pub retried_on: Option<String>,
    pub tried_accounts: Vec<String>,
    pub attempt_accounts: Vec<String>,
    pub skipped_accounts: Vec<String>,
    pub warnings: Vec<String>,
    pub account: Option<String>,
    pub account_label: Option<String>,
    pub reason: Option<String>,
    pub cost_usd: Option<f64>,
    pub wrapped_up: bool,
    pub resumed: bool,
    pub checks: Option<String>,
    pub needs_checks: bool,
    pub review: Option<ReviewNote>,
    pub quiet_secs: Option<u64>,
    pub ended_unclean: bool,
    pub private_seat: bool,
    pub limit_used_up: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewNote {
    pub by: Option<String>,
    pub findings: String,
    pub rounds: u32,
    pub exhausted: bool,
    pub escalated_to: Option<String>,
    pub needs_person: bool,
    pub approved: bool,
    pub log: Vec<RoundNote>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RoundNote {
    pub round: u32,
    pub kind: String,
    pub summary: String,
}

impl ReviewNote {
    fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.rounds > 0 {
            lines.push(crate::words::delegate::review_rounds(
                &self.rounds.to_string(),
            ));
        }
        if !self.findings.trim().is_empty() {
            lines.push(match &self.by {
                Some(by) => crate::words::delegate::review_findings_by(by),
                None => crate::words::delegate::review_findings().to_string(),
            });
            lines.push(self.findings.trim_end().to_string());
        }
        if self.exhausted {
            lines.push(crate::words::delegate::review_exhausted(
                &self.rounds.to_string(),
            ));
        }
        if let Some(model) = &self.escalated_to {
            lines.push(crate::words::delegate::review_escalated(model));
        }
        if self.needs_person {
            lines.push(crate::words::delegate::review_needs_person().to_string());
        }
        lines
    }

    fn to_json(&self) -> serde_json::Value {
        let mut v = json!({
            "findings": self.findings,
            "rounds": self.rounds,
            "exhausted": self.exhausted,
            "needsPerson": self.needs_person,
        });
        if let Some(by) = &self.by {
            v["by"] = json!(by);
        }
        if self.approved {
            v["approved"] = json!(true);
        }
        if let Some(model) = &self.escalated_to {
            v["escalatedTo"] = json!(model);
        }
        if !self.log.is_empty() {
            v["log"] = json!(self.log);
        }
        v
    }

    fn from_json(v: &serde_json::Value) -> Option<ReviewNote> {
        let object = v.as_object()?;
        Some(ReviewNote {
            by: object.get("by").and_then(|b| b.as_str()).map(str::to_owned),
            findings: object
                .get("findings")
                .and_then(|f| f.as_str())
                .unwrap_or_default()
                .to_string(),
            rounds: object
                .get("rounds")
                .and_then(|r| r.as_u64())
                .and_then(|r| u32::try_from(r).ok())
                .unwrap_or(0),
            exhausted: object
                .get("exhausted")
                .and_then(|e| e.as_bool())
                .unwrap_or(false),
            escalated_to: object
                .get("escalatedTo")
                .and_then(|m| m.as_str())
                .map(str::to_owned),
            needs_person: object
                .get("needsPerson")
                .and_then(|n| n.as_bool())
                .unwrap_or(false),
            approved: object
                .get("approved")
                .and_then(|a| a.as_bool())
                .unwrap_or(false),
            log: object
                .get("log")
                .and_then(|l| serde_json::from_value(l.clone()).ok())
                .unwrap_or_default(),
        })
    }
}

impl Outcome {
    pub fn new(tool: Tool) -> Outcome {
        Outcome {
            tool,
            session: None,
            model: None,
            effort: None,
            reply: String::new(),
            media: Vec::new(),
            copied: Vec::new(),
            declined: Vec::new(),
            error: None,
            code: None,
            agy_edit_evidence: None,
            api_error: None,
            stderr_only: false,
            timed_out: false,
            seconds: 0.0,
            tokens: None,
            retried_on: None,
            tried_accounts: Vec::new(),
            attempt_accounts: Vec::new(),
            skipped_accounts: Vec::new(),
            warnings: Vec::new(),
            account: None,
            account_label: None,
            reason: None,
            cost_usd: None,
            wrapped_up: false,
            resumed: false,
            checks: None,
            needs_checks: false,
            review: None,
            quiet_secs: None,
            ended_unclean: false,
            private_seat: false,
            limit_used_up: false,
        }
    }

    pub fn leave_checks(&mut self, summary: String) {
        if self.reply.trim().is_empty() {
            self.error = Some(summary);
        } else {
            self.checks = Some(summary);
            self.needs_checks = true;
        }
    }

    pub fn never_started(&self) -> bool {
        let refused = [NO_ROOM, LOGIN_NOT_PREPARED, NO_ACCOUNT, NO_TURN];
        self.attempt_accounts.is_empty()
            && self.quiet_secs.is_none()
            && self.code.as_deref().is_some_and(|c| refused.contains(&c))
    }

    pub fn exit_code(&self) -> i32 {
        if self.timed_out {
            124
        } else if self.error.is_none() {
            0
        } else {
            1
        }
    }
}

pub fn render(o: &Outcome) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut head = o.tool.title().to_string();
    let pick: Vec<&str> = [o.model.as_deref(), o.effort.as_deref()]
        .into_iter()
        .flatten()
        .collect();
    if !pick.is_empty() {
        head.push_str(&format!(" ({})", pick.join(", ")));
    }
    head.push_str(if o.timed_out {
        ": timed out"
    } else if o.error.is_none() {
        ": done"
    } else {
        ": failed"
    });
    head.push_str(&format!(" in {:.0}s", o.seconds));
    if let Some(t) = o.tokens {
        head.push_str(&format!(", {t} tokens"));
    }
    lines.push(head);
    if let Some(account) = &o.retried_on {
        lines.push(if o.resumed {
            crate::words::delegate::quota_resumed(account)
        } else {
            crate::words::delegate::quota_retried(account)
        });
    }
    if let Some(account) = &o.account {
        lines.push(match &o.account_label {
            Some(label) => format!("Account: {label} ({account})"),
            None => format!("Account: {account}"),
        });
    }
    if let Some(reason) = &o.reason {
        lines.push(format!("Why: {reason}"));
    }
    if let Some(s) = &o.session {
        lines.push(format!("Session: {s}"));
    }
    if let Some(base) = super::followup::line(o) {
        lines.push(crate::words::delegate::followup(&format!(
            "{base} \"<text>\""
        )));
    }
    if o.wrapped_up {
        lines.push(crate::words::delegate::wrapped_up().to_string());
    }
    if let Some(e) = &o.error {
        lines.push(format!("Error: {e}"));
        if let Some(code) = &o.code {
            lines.push(crate::words::delegate::error_code(code));
        }
    }
    if o.needs_checks {
        if let Some(checks) = &o.checks {
            lines.push(checks.clone());
        }
        if let Some(code) = &o.code {
            lines.push(crate::words::delegate::error_code(code));
        }
    }
    if !o.tried_accounts.is_empty() {
        lines.push(crate::words::delegate::quota_tried(
            &o.tried_accounts.join(", "),
        ));
    }
    if !o.attempt_accounts.is_empty() {
        lines.push(crate::words::delegate::seat_attempts(
            &o.attempt_accounts.join(", "),
        ));
    }
    for why in &o.skipped_accounts {
        lines.push(crate::words::delegate::seat_skipped(why));
    }
    lines.extend(o.warnings.iter().cloned());
    for (title, list) in [
        ("Generated:", &o.media),
        ("Copied to:", &o.copied),
        ("Declined (not allowed in a delegated run):", &o.declined),
    ] {
        if !list.is_empty() {
            lines.push(title.to_string());
            lines.extend(list.iter().map(|p| format!("  {p}")));
        }
    }
    if let Some(review) = &o.review {
        lines.extend(review.lines());
    }
    if !o.reply.is_empty() {
        lines.push(String::new());
        lines.push(o.reply.clone());
    }
    if o.needs_checks {
        lines.push(String::new());
        lines.push(crate::words::delegate::needs_checks().to_string());
    }
    lines.join("\n")
}

pub fn from_json(text: &str) -> Option<Outcome> {
    let value: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    let object = value.as_object()?;
    let tool = Tool::from_name(object.get("tool")?.as_str()?)?;
    object.get("ok")?.as_bool()?;
    let word = |key: &str| object.get(key).and_then(|v| v.as_str()).map(str::to_owned);
    let list = |key: &str| -> Vec<String> {
        object
            .get(key)
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    let flag = |key: &str| object.get(key).and_then(|v| v.as_bool()).unwrap_or(false);
    let mut o = Outcome::new(tool);
    o.session = word("session");
    o.model = word("model");
    o.effort = word("effort");
    o.error = word("error");
    o.code = word("code");
    o.checks = word("checks");
    o.account = word("account");
    o.account_label = word("accountLabel");
    o.reason = word("reason");
    o.retried_on = word("retriedOn");
    o.reply = word("reply").unwrap_or_default();
    o.media = list("media");
    o.copied = list("copied");
    o.declined = list("declined");
    o.tried_accounts = list("triedAccounts");
    o.attempt_accounts = list("attemptAccounts");
    o.skipped_accounts = list("skippedAccounts");
    o.warnings = list("warnings");
    o.seconds = object
        .get("seconds")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    o.tokens = object.get("tokens").and_then(|v| v.as_u64());
    o.quiet_secs = object.get("quietSeconds").and_then(|v| v.as_u64());
    o.cost_usd = object.get("costUsd").and_then(|v| v.as_f64());
    o.ended_unclean = flag("endedUnclean");
    o.limit_used_up = flag("limitUsedUp");
    o.timed_out = flag("timedOut");
    o.wrapped_up = flag("wrappedUp");
    o.resumed = flag("resumed");
    o.needs_checks = flag("needsChecks");
    o.review = object.get("review").and_then(ReviewNote::from_json);
    Some(o)
}

pub fn plain_from_json(text: &str) -> Option<String> {
    from_json(text).map(|o| format!("{}\n", render(&o)))
}

pub fn to_json(o: &Outcome) -> String {
    let mut d: BTreeMap<&str, serde_json::Value> = BTreeMap::new();
    d.insert("tool", json!(o.tool.raw()));
    d.insert("ok", json!(o.exit_code() == 0));
    d.insert("seconds", json!(o.seconds.round() as i64));
    d.insert("reply", json!(o.reply));
    d.insert("media", json!(o.media));
    d.insert("copied", json!(o.copied));
    d.insert("declined", json!(o.declined));
    for (key, value) in [
        ("session", &o.session),
        ("model", &o.model),
        ("effort", &o.effort),
        ("error", &o.error),
        ("code", &o.code),
        ("checks", &o.checks),
    ] {
        if let Some(v) = value {
            d.insert(key, json!(v));
        }
    }
    if let Some(base) = super::followup::line(o) {
        d.insert("followup", json!(base));
    }
    if let Some(t) = o.tokens {
        d.insert("tokens", json!(t));
    }
    if let Some(account) = &o.retried_on {
        d.insert("retriedOn", json!(account));
    }
    if let Some(quiet) = o.quiet_secs {
        d.insert("quietSeconds", json!(quiet));
    }
    if o.ended_unclean {
        d.insert("endedUnclean", json!(true));
    }
    if o.limit_used_up {
        d.insert("limitUsedUp", json!(true));
    }
    if let Some(account) = &o.account {
        d.insert("account", json!(account));
    }
    if let Some(label) = &o.account_label {
        d.insert("accountLabel", json!(label));
    }
    if let Some(reason) = &o.reason {
        d.insert("reason", json!(reason));
    }
    if let Some(cost) = o.cost_usd {
        d.insert("costUsd", json!(cost));
    }
    if !o.tried_accounts.is_empty() {
        d.insert("triedAccounts", json!(o.tried_accounts));
    }
    if !o.attempt_accounts.is_empty() {
        d.insert("attemptAccounts", json!(o.attempt_accounts));
    }
    if !o.skipped_accounts.is_empty() {
        d.insert("skippedAccounts", json!(o.skipped_accounts));
    }
    if !o.warnings.is_empty() {
        d.insert("warnings", json!(o.warnings));
    }
    if o.timed_out {
        d.insert("timedOut", json!(true));
    }
    if o.wrapped_up {
        d.insert("wrappedUp", json!(true));
    }
    if o.resumed {
        d.insert("resumed", json!(true));
    }
    if o.needs_checks {
        d.insert("needsChecks", json!(true));
    }
    if let Some(review) = &o.review {
        d.insert("review", review.to_json());
    }
    serde_json::to_string(&d).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_typed_refusal_before_any_run_never_started() {
        let mut o = Outcome::new(Tool::Codex);
        o.error = Some("no_room".into());
        assert!(!o.never_started(), "the words of an error are not typed");
        for code in [NO_ROOM, LOGIN_NOT_PREPARED, NO_ACCOUNT, NO_TURN] {
            o.code = Some(code.into());
            o.attempt_accounts.clear();
            assert!(from_json(&to_json(&o)).unwrap().never_started(), "{code}");
            o.attempt_accounts.push("a".into());
            assert!(!from_json(&to_json(&o)).unwrap().never_started(), "{code}");
            o.attempt_accounts.clear();
            o.quiet_secs = Some(1260);
            let stalled = from_json(&to_json(&o)).unwrap();
            assert!(!stalled.never_started(), "{code} after a stalled run");
            o.quiet_secs = None;
        }
        o.code = Some("checks_failed".into());
        assert!(!o.never_started());
    }

    #[test]
    fn what_to_json_says_renders_to_the_same_plain_text() {
        let mut o = Outcome::new(Tool::Claude);
        o.model = Some("opus".into());
        o.effort = Some("high".into());
        o.account = Some("me@x.test".into());
        o.session = Some("s1".into());
        o.tokens = Some(900);
        o.seconds = 12.0;
        o.retried_on = Some("other".into());
        o.tried_accounts = vec!["first".into()];
        o.media = vec!["/a.png".into()];
        o.reason = Some("why".into());
        o.reply = "done".into();
        let back = from_json(&to_json(&o)).unwrap();
        assert_eq!(render(&back), render(&o));
        o.error = Some("boom".into());
        o.code = Some("failed".into());
        let back = from_json(&to_json(&o)).unwrap();
        assert_eq!(render(&back), render(&o));
        assert_eq!(back.exit_code(), 1);
        assert!(from_json("plain text").is_none());
        assert!(from_json("{\"error\":{\"exit\":1}}").is_none());
    }
    use serde_json::Value;

    fn done() -> Outcome {
        let mut o = Outcome::new(Tool::Codex);
        o.session = Some("s1".into());
        o.model = Some("m".into());
        o.effort = Some("high".into());
        o.reply = "Done.".into();
        o.media = vec!["/a.png".into()];
        o.seconds = 42.0;
        o
    }

    fn follow_line(o: &Outcome) -> String {
        crate::words::delegate::followup(&format!(
            "{} \"<text>\"",
            crate::delegate::followup::line(o).unwrap()
        ))
    }

    #[test]
    fn it_renders_the_swift_text_and_exit_codes() {
        let mut o = done();
        let text = render(&o);
        assert!(text.starts_with("Codex (m, high): done in 42s"));
        assert!(text.contains(&format!(
            "Session: s1\n{}\nGenerated:\n  /a.png",
            follow_line(&o)
        )));
        assert!(text.ends_with("\n\nDone."));
        assert_eq!(o.exit_code(), 0);
        o.error = Some("x".into());
        assert_eq!(o.exit_code(), 1);
        assert!(render(&o).contains("failed in 42s"));
        assert!(render(&o).contains(&format!(
            "Session: s1\n{}\nError: x\nGenerated:",
            follow_line(&o)
        )));
        o.timed_out = true;
        assert_eq!(o.exit_code(), 124);
        assert!(render(&o).starts_with("Codex (m, high): timed out in 42s"));
        assert!(to_json(&o).contains("\"media\":[\"/a.png\"]"));
    }

    #[test]
    fn every_section_has_its_title_and_the_header_has_tokens() {
        let mut o = Outcome::new(Tool::Agy);
        o.tokens = Some(900);
        o.seconds = 1.5;
        o.copied = vec!["/o/a.png".into()];
        o.declined = vec!["Run ls".into()];
        let text = render(&o);
        assert_eq!(
            text,
            "Antigravity CLI: done in 2s, 900 tokens\nCopied to:\n  /o/a.png\nDeclined (not allowed in a delegated run):\n  Run ls"
        );
    }

    #[test]
    fn a_failure_with_a_code_names_it_in_both_outputs() {
        let mut o = Outcome::new(Tool::Agy);
        o.error = Some("ended without changes after a declined command".into());
        o.code = Some("declined_no_edits".into());
        assert!(render(&o).contains(
            "Error: ended without changes after a declined command\nCode: declined_no_edits"
        ));
        let v: Value = serde_json::from_str(&to_json(&o)).unwrap();
        assert_eq!(v["code"], "declined_no_edits");
        assert_eq!(v["ok"], false);
        o.code = None;
        assert!(!to_json(&o).contains("code"));
    }

    #[test]
    fn a_job_with_a_reply_whose_checks_failed_is_done_and_leaves_them_to_the_caller() {
        let mut o = done();
        o.code = Some("checks_failed".into());
        o.leave_checks("Checks failed: unit failed: 2 failed".into());
        assert!(o.needs_checks);
        assert_eq!(o.error, None);
        assert_eq!(o.exit_code(), 0);
        let text = render(&o);
        assert!(text.starts_with("Codex (m, high): done in 42s"), "{text}");
        assert!(text.contains("Checks failed: unit failed: 2 failed\nCode: checks_failed"));
        assert!(text.ends_with(&format!(
            "\n\nDone.\n\n{}",
            crate::words::delegate::needs_checks()
        )));
        let v: Value = serde_json::from_str(&to_json(&o)).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["needsChecks"], true);
        assert_eq!(v["code"], "checks_failed");
        assert_eq!(v["checks"], "Checks failed: unit failed: 2 failed");
        assert!(v.get("error").is_none());
        let back = from_json(&to_json(&o)).unwrap();
        assert_eq!(render(&back), text);
    }

    #[test]
    fn a_job_without_a_reply_whose_checks_failed_stays_failed() {
        let mut o = Outcome::new(Tool::Claude);
        o.leave_checks("Checks failed: unit failed".into());
        assert!(!o.needs_checks);
        assert_eq!(o.error.as_deref(), Some("Checks failed: unit failed"));
        assert_eq!(o.exit_code(), 1);
        assert!(render(&o).contains(": failed in "));
        assert!(!render(&o).contains(crate::words::delegate::needs_checks()));
        assert!(!to_json(&o).contains("needsChecks"));
    }

    #[test]
    fn a_wrapped_up_job_says_so_after_its_session() {
        let mut o = done();
        assert!(!render(&o).contains(crate::words::delegate::wrapped_up()));
        assert!(!to_json(&o).contains("wrappedUp"));
        o.wrapped_up = true;
        let text = render(&o);
        assert!(text.contains(&format!(
            "Session: s1\n{}\n{}\nGenerated:",
            follow_line(&o),
            crate::words::delegate::wrapped_up()
        )));
        let v: Value = serde_json::from_str(&to_json(&o)).unwrap();
        assert_eq!(v["wrappedUp"], true);
        assert_eq!(v["ok"], true);
    }

    #[test]
    fn a_masked_account_is_followed_up_by_its_id() {
        let mut o = done();
        o.tool = Tool::Claude;
        o.account = Some("acct-1".into());
        o.account_label = Some("a***@e***.com".into());
        let text = render(&o);
        assert!(text.contains("Account: a***@e***.com (acct-1)"), "{text}");
        let v: Value = serde_json::from_str(&to_json(&o)).unwrap();
        assert_eq!(v["account"], "acct-1");
        assert_eq!(v["accountLabel"], "a***@e***.com");
        assert_eq!(
            v["followup"],
            "notchling delegate followup s1 --tool claude --account acct-1 --"
        );
    }

    #[test]
    fn a_job_with_a_session_says_how_to_follow_it_up() {
        let mut o = done();
        let text = render(&o);
        assert!(text
            .contains("Follow up with: notchling delegate followup s1 --tool codex -- \"<text>\""));
        let v: Value = serde_json::from_str(&to_json(&o)).unwrap();
        assert_eq!(
            v["followup"],
            "notchling delegate followup s1 --tool codex --"
        );
        o.tool = Tool::Claude;
        o.account = Some("a@b.c".into());
        let v: Value = serde_json::from_str(&to_json(&o)).unwrap();
        assert_eq!(
            v["followup"],
            "notchling delegate followup s1 --tool claude --account a@b.c --"
        );
        o.session = None;
        assert!(!render(&o).contains("Follow up with"));
        assert!(!to_json(&o).contains("followup"));
    }

    #[test]
    fn json_has_sorted_keys_and_only_what_is_set() {
        let mut o = Outcome::new(Tool::Agy);
        o.reply = "a/b é".into();
        o.seconds = 12.4;
        assert_eq!(
            to_json(&o),
            r#"{"copied":[],"declined":[],"media":[],"ok":true,"reply":"a/b é","seconds":12,"tool":"agy"}"#
        );
        o.error = Some("boom".into());
        o.timed_out = true;
        o.session = Some("c".into());
        o.model = Some("m".into());
        o.effort = Some("low".into());
        o.tokens = Some(7);
        let v: Value = serde_json::from_str(&to_json(&o)).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["timedOut"], true);
        assert_eq!(v["error"], "boom");
        assert_eq!(v["tokens"], 7);
        assert_eq!(v["session"], "c");
        assert_eq!(v["model"], "m");
        assert_eq!(v["effort"], "low");
        assert!(!to_json(&o).contains('\n'));
    }
}
