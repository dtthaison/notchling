use super::{limit_word, Poster, Target};
use notchling_work::bots::preflight::{check_filed, Adders, Preflight, QUEUED};
use notchling_work::bots::publish::Failure;
use notchling_work::bots::publish_verdict::{github_failure, VerdictPublisher, MISSING};
use notchling_work::bots::verdict_state::VerdictRow;
use notchling_work::bots::verify::{issue_hash, Outcome};
use notchling_work::bots::verify_post::{auto_queue, small_issue, Card};
use notchling_work::bots::verify_settings::VerifySettings;
use notchling_work::bots::verify_trust::{Confidence, Trust};
use notchling_work::bots::{BotStore, StoreError};
use notchling_work::github::{GitHub, Repo};
use std::cell::Cell;

pub const ADDED: &str = "added";
pub const HELD: &str = "held";
pub const TEXT_CHANGED: &str = "text_changed";

struct Facts {
    small: bool,
    labeled: bool,
    same_text: bool,
}

fn eligible(settings: &VerifySettings, row: &VerdictRow, small: bool) -> bool {
    let trust = row.trust.as_deref().and_then(Trust::parse);
    let confidence = row.confidence.as_deref().and_then(Confidence::parse);
    let outcome = Outcome::parse(&row.outcome);
    match (trust, confidence, outcome) {
        (Some(trust), Some(confidence), Some(outcome)) => {
            auto_queue(settings.auto_queue, trust, confidence, outcome, small)
        }
        _ => false,
    }
}

fn turned_on(settings: &VerifySettings) -> VerifySettings {
    VerifySettings {
        auto_queue: true,
        ..settings.clone()
    }
}

fn same_app(login: &str, actor: &str) -> bool {
    let app = login.trim_end_matches("[bot]");
    !app.is_empty() && actor.eq_ignore_ascii_case(&format!("{app}[bot]"))
}

impl Poster {
    fn issue_facts(&self, target: &Target, row: &VerdictRow) -> Result<Option<Facts>, String> {
        let issue = match self.ports.reads.issue(&target.repo, row.number, None) {
            Ok(page) => page.fresh(),
            Err(error) => return Err(github_failure(error).reason().to_string()),
        };
        Ok(issue.map(|issue| Facts {
            small: small_issue(issue.title.expose(), issue.body.expose()),
            labeled: issue.has_label(QUEUED),
            same_text: issue_hash(&issue.title_hash, &issue.body_hash) == row.issue_hash,
        }))
    }

    pub(super) fn card_queueable(&self, target: &Target, row: &VerdictRow) -> Option<bool> {
        let settings = turned_on(&self.settings(&target.project));
        if !eligible(&settings, row, true) {
            return Some(false);
        }
        match self.issue_facts(target, row) {
            Ok(Some(f)) => Some(f.small && f.same_text && !f.labeled),
            _ => None,
        }
    }

    pub(super) fn label_hint(&self, row: &VerdictRow, card: &Card) -> Option<String> {
        let settings = self.settings(&row.project);
        (card.queueable == Some(true) && eligible(&settings, row, true)).then(|| QUEUED.into())
    }

    pub(super) fn queue_label(
        &self,
        target: &Target,
        publisher: &VerdictPublisher<'_>,
        row: &VerdictRow,
        settings: &VerifySettings,
    ) -> Option<String> {
        if !eligible(settings, row, true) {
            return None;
        }
        let facts = match self.issue_facts(target, row) {
            Ok(Some(facts)) => facts,
            Ok(None) => return None,
            Err(reason) => return Some(reason),
        };
        if facts.labeled {
            return None;
        }
        if !facts.same_text {
            return Some(TEXT_CHANGED.into());
        }
        if !eligible(settings, row, facts.small) {
            return None;
        }
        match publisher.add_label() {
            Ok(_) => Some(ADDED.into()),
            Err(failure) if failure == MISSING => {
                self.tell_missing(target);
                Some(failure.reason().into())
            }
            Err(Failure::Refused(reason)) if limit_word(reason).is_some() => {
                self.tell_limit(target, reason);
                Some(HELD.into())
            }
            Err(failure) => Some(failure.reason().into()),
        }
    }
}

#[derive(Default)]
struct Unread(Cell<bool>);

impl Unread {
    fn or_false(&self, read: Result<bool, StoreError>) -> bool {
        self.0.set(self.0.get() || read.is_err());
        read.unwrap_or(false)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreUnread;

pub struct QueuedIssue<'a> {
    pub store: &'a BotStore,
    pub organization: &'a str,
    pub project: &'a str,
    pub repo: &'a Repo,
    pub number: u64,
}

impl QueuedIssue<'_> {
    pub fn check(
        &self,
        github: &dyn GitHub,
        pinned: Option<&str>,
    ) -> Result<Preflight, StoreUnread> {
        let missed = Unread::default();
        let (store, repo) = (self.store, self.repo);
        let filed = |n: u64| {
            let found = store.filed_issue(self.organization, self.project, repo, n, None);
            missed.or_false(found.map(|id| id.is_some()))
        };
        let by_policy = |n: u64| missed.or_false(store.issue_queued_by_policy(&repo.full(), n));
        let auto_queued =
            |actor: &str, n: u64| missed.or_false(auto_queued(store, self.project, repo, actor, n));
        let adders = Adders {
            filed: &filed,
            by_policy: &by_policy,
            auto_queued: &auto_queued,
        };
        match check_filed(github, repo, self.number, pinned, &adders) {
            Preflight::Refused(_) if missed.0.get() => Err(StoreUnread),
            checked => Ok(checked),
        }
    }
}

pub(crate) fn auto_queued(
    store: &BotStore,
    project: &str,
    repo: &Repo,
    actor: &str,
    number: u64,
) -> Result<bool, StoreError> {
    let full = repo.full();
    let Some(row) = store.verdict(&full, number)? else {
        return Ok(false);
    };
    Ok(row.project == project
        && row.posting.label.as_deref() == Some(ADDED)
        && row
            .posting
            .label_by
            .as_deref()
            .is_some_and(|login| same_app(login, actor))
        && store.verify_settings(project)?.auto_queue
        && store.label_added(&full, number, &row.issue_hash, &row.outcome)?)
}
