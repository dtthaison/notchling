use super::{limit_word, Poster, Target};
use notchling_engine::bots::issue_policy::touches_protected;
use notchling_engine::bots::preflight::QUEUED;
use notchling_engine::bots::publish::Failure;
use notchling_engine::bots::publish_verdict::{github_failure, VerdictPublisher, MISSING};
use notchling_engine::bots::verdict_state::VerdictRow;
use notchling_engine::bots::verify::Outcome;
use notchling_engine::bots::verify_post::auto_queue;
use notchling_engine::bots::verify_settings::VerifySettings;
use notchling_engine::bots::verify_trust::{Confidence, Trust};
use notchling_engine::bots::BotStore;
use notchling_engine::github::Repo;

pub const ADDED: &str = "added";
pub const HELD: &str = "held";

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

impl Poster {
    fn issue_facts(&self, target: &Target, number: u64) -> Result<Option<(bool, bool)>, String> {
        let issue = match self.ports.reads.issue(&target.repo, number, None) {
            Ok(page) => page.fresh(),
            Err(error) => return Err(github_failure(error).reason().to_string()),
        };
        Ok(issue.map(|issue| {
            (
                !touches_protected(&[issue.title.expose(), issue.body.expose()]),
                issue.has_label(QUEUED),
            )
        }))
    }

    pub(super) fn card_label(&self, target: &Target, row: &VerdictRow) -> Option<String> {
        let settings = self.settings(&target.project);
        if !eligible(&settings, row, true) {
            return None;
        }
        match self.issue_facts(target, row.number) {
            Ok(Some((small, false))) if eligible(&settings, row, small) => Some(QUEUED.into()),
            _ => None,
        }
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
        let (small, labeled) = match self.issue_facts(target, row.number) {
            Ok(Some(facts)) => facts,
            Ok(None) => return None,
            Err(reason) => return Some(reason),
        };
        if !eligible(settings, row, small) || labeled {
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

pub fn auto_queued(store: &BotStore, project: &str, repo: &Repo, actor: &str, number: u64) -> bool {
    actor.to_ascii_lowercase().ends_with("[bot]")
        && store
            .verify_settings(project)
            .is_ok_and(|settings| settings.auto_queue)
        && store.label_added(&repo.full(), number).unwrap_or(false)
}
