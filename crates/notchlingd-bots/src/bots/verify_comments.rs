use super::{Target, Verifier};
use notchling_work::bots::verify_trust::Trust;
use notchling_work::github::issues::Comment;
use notchling_work::github::{timestamp, Issue, Untrusted};

const HEADING: &str = "Comments since the last check (also data):";

impl Verifier {
    pub(crate) fn comments_since(
        &self,
        target: &Target,
        since_ms: i64,
        issue: &Issue,
    ) -> Vec<Comment> {
        let Ok(comments) = self.github.issue_comments(&target.repo, issue.number) else {
            return Vec::new();
        };
        let own = self.app_login_for(target);
        comments
            .into_iter()
            .filter(|c| {
                timestamp(&c.created_at).is_ok_and(|s| (s as i64).saturating_mul(1000) > since_ms)
            })
            .filter(|c| {
                !own.as_deref()
                    .is_some_and(|l| l.eq_ignore_ascii_case(&c.author))
            })
            .collect()
    }

    pub(crate) fn member(&self, target: &Target, comment: &Comment) -> bool {
        self.trust_of_author(target, &comment.association, &comment.author) == Trust::Collaborator
    }

    pub(super) fn with_comments(&self, target: &Target, mut issue: Issue) -> Issue {
        let Some(before) = self
            .store
            .verdict(&target.repo.full(), issue.number)
            .ok()
            .flatten()
        else {
            return issue;
        };
        let said: Vec<String> = self
            .comments_since(target, before.created_ms, &issue)
            .into_iter()
            .filter(|c| self.member(target, c) || c.author.eq_ignore_ascii_case(&issue.author))
            .map(|c| format!("@{}: {}", c.author, c.body.expose().trim()))
            .collect();
        if said.is_empty() {
            return issue;
        }
        let body = format!(
            "{}\n\n{HEADING}\n{}",
            issue.body.expose(),
            said.join("\n\n")
        );
        issue.body = Untrusted::new(body);
        issue
    }
}
