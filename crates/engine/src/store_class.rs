pub const GITHUB_INSTALLS_DOC: &str = "github/installations";
pub const DELIVERY_METRICS_DOC: &str = "daemon/delivery-metrics";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Node,
    Cluster,
}

pub fn table_class(name: &str) -> Option<Class> {
    match name {
        "meta"
        | "settings"
        | "drafts"
        | "docs"
        | "outbox"
        | "checks_runs"
        | "checks_windows"
        | "asks"
        | "consents"
        | "say_grants"
        | "bot_instances"
        | "bot_personal"
        | "bot_souls"
        | "bot_skills"
        | "bot_grants"
        | "bot_triggers"
        | "bot_runs"
        | "work_items"
        | "work_tasks"
        | "work_leases"
        | "work_events"
        | "work_notes"
        | "bot_quota"
        | "bot_priority"
        | "bot_projects"
        | "bot_poll"
        | "bot_reviews"
        | "bot_review_feedback"
        | "bot_outputs"
        | "bot_run_sessions"
        | "bot_publishes"
        | "bot_checks"
        | "bot_marks"
        | "bot_issue_policy"
        | "bot_issues"
        | "bot_verdicts"
        | "work_links"
        | "work_reports"
        | "work_requests" => Some(Class::Node),
        "inbox" => Some(Class::Cluster),
        _ => None,
    }
}

pub fn doc_class(name: &str) -> Option<Class> {
    match name {
        "daemon/limits"
        | crate::limits::delegate_quota::CODEX_DOC
        | crate::limits::delegate_quota::AGY_DOC
        | "daemon/cost-cache"
        | "accounts/codex"
        | "accounts/antigravity"
        | "accounts/ids"
        | "app/second-opinions"
        | "daemon/accounts"
        | "accounts/antigravity-usage"
        | "machines/pending-updates"
        | "machines/registry"
        | "organizations"
        | GITHUB_INSTALLS_DOC
        | DELIVERY_METRICS_DOC
        | "daemon/vault" => Some(Class::Node),
        _ => None,
    }
}

#[cfg(test)]
#[path = "store_class_tests.rs"]
mod store_class_tests;
