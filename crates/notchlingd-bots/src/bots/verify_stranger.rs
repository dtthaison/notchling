use crate::bots_verify::{StrangerAsk, Target, Verifier};
use crate::bots_verify_repro::remote::project_organization;
use crate::inbox_ops::{InboxOps, Responder};
use notchling_engine::forge::links;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State};
use notchling_locale as t;
use notchling_work::bots::verify::issue_hash;
use notchling_work::github::Issue;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

pub const STRANGER_PREFIX: &str = "verify-stranger:";
const MAY_ALLOW: [&str; 2] = ["mac", "phone"];

pub type Now = Arc<dyn Fn() -> i64 + Send + Sync>;

pub fn stranger_id(repo: &str, number: u64) -> String {
    format!("{STRANGER_PREFIX}{}#{number}", repo.to_ascii_lowercase())
}

pub fn stranger_item(repo: &str, number: u64, title: &str, created_ms: i64) -> Item {
    Item {
        id: stranger_id(repo, number),
        kind: Kind::Notice,
        title: t::inbox::github_verify_stranger_title(&number.to_string(), repo),
        detail: t::inbox::github_verify_stranger_detail(title),
        created_ms,
        actions: vec![
            Action {
                id: ActionId::Allow,
                label: t::inbox::github_verify_stranger_allow().to_string(),
                primary: true,
            },
            Action {
                id: ActionId::Deny,
                label: t::inbox::github_verify_stranger_deny().to_string(),
                primary: false,
            },
        ],
        state: State::Open,
        open: Some(json!({"url": links::issue_page(repo, number)})),
        ..Default::default()
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Ticket {
    project: String,
    root: String,
    repo: String,
    organization: String,
    number: u64,
    revision: String,
    on: String,
    title: String,
    nonce: String,
    #[serde(default)]
    asked_ms: i64,
}

const TICKET_DAYS: i64 = 7;
const TICKET_MS: i64 = TICKET_DAYS * 24 * 3600 * 1000;

type Enabled = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Clone)]
pub(super) struct Approval {
    target: Target,
    organization: String,
    number: u64,
    revision: String,
    pub(super) on: String,
    pub(super) ticket: Option<(String, String)>,
    asked_ms: i64,
    enabled: Enabled,
}

impl Approval {
    fn active(&self, verifier: &Verifier) -> bool {
        (self.enabled)()
            && verifier.now().saturating_sub(self.asked_ms) <= TICKET_MS
            && verifier.targets().contains(&self.target)
            && project_organization(&verifier.store, &self.target.project) == self.organization
            && verifier
                .store
                .verify_settings(&self.target.project)
                .is_ok_and(|s| s.reproduce_on == self.on)
    }

    pub(super) fn valid(&self, verifier: &Verifier, target: &Target, issue: &Issue) -> bool {
        self.target == *target
            && self.number == issue.number
            && self.revision == issue_hash(&issue.title_hash, &issue.body_hash)
            && self.active(verifier)
    }
}

pub struct Answer {
    verifier: Weak<Verifier>,
    grant: Approval,
    used: AtomicBool,
    why: std::sync::Mutex<Option<String>>,
}

impl Answer {
    fn new(
        verifier: &Arc<Verifier>,
        target: Target,
        issue: &Issue,
        on: &str,
        enabled: Enabled,
    ) -> Answer {
        Answer {
            verifier: Arc::downgrade(verifier),
            grant: Approval {
                organization: project_organization(&verifier.store, &target.project),
                target,
                number: issue.number,
                revision: issue_hash(&issue.title_hash, &issue.body_hash),
                on: on.to_string(),
                ticket: None,
                asked_ms: verifier.now(),
                enabled,
            },
            used: AtomicBool::new(false),
            why: std::sync::Mutex::new(None),
        }
    }
}

impl Responder for Answer {
    fn answered(&self, _item: &Item, _action: ActionId) -> bool {
        false
    }

    fn answered_by(&self, _item: &Item, action: ActionId, by: &str) -> bool {
        let refuse = |why: &str| {
            *self.why.lock().unwrap_or_else(|e| e.into_inner()) = Some(why.to_string());
            false
        };
        if action == ActionId::Deny {
            let dismissed = self.grant.ticket.as_ref().is_none_or(|(id, value)| {
                self.verifier
                    .upgrade()
                    .is_some_and(|v| v.store.dismiss_ask(id, value).unwrap_or(false))
            });
            return dismissed || refuse(t::inbox::refused_not_saved());
        }
        if action != ActionId::Allow {
            return false;
        }
        if !MAY_ALLOW.contains(&by) {
            return refuse(t::inbox::refused_mac_only());
        }
        match self.try_it() {
            Ok(()) => true,
            Err(why) => refuse(why),
        }
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

impl Answer {
    fn try_it(&self) -> Result<(), &'static str> {
        let Some(verifier) = self.verifier.upgrade() else {
            return Err(t::inbox::github_verify_stranger_unavailable());
        };
        let grant = &self.grant;
        if self.used.load(Ordering::Acquire) {
            return Err(t::inbox::github_verify_stranger_busy());
        }
        if !grant.active(&verifier) {
            return Err(t::inbox::github_verify_stranger_changed());
        }
        let Ok(issue) = verifier.fetch(&grant.target, grant.number) else {
            return Err(t::inbox::github_verify_stranger_unavailable());
        };
        if !grant.valid(&verifier, &grant.target, &issue) {
            return Err(t::inbox::github_verify_stranger_changed());
        }
        if self.used.swap(true, Ordering::AcqRel) {
            return Err(t::inbox::github_verify_stranger_busy());
        }
        if verifier
            .dispatch(&grant.target, issue, Some(grant.clone()), None)
            .is_err()
        {
            self.used.store(false, Ordering::Release);
            return Err(t::inbox::github_verify_stranger_busy());
        }
        Ok(())
    }
}

pub struct InboxStrangerAsk {
    inbox: Weak<InboxOps>,
    enabled: Enabled,
    verifier: Weak<Verifier>,
    now: Now,
    restored: AtomicBool,
}

impl InboxStrangerAsk {
    pub fn new(
        inbox: Arc<InboxOps>,
        enabled: Enabled,
        verifier: &Arc<Verifier>,
        now: Now,
    ) -> InboxStrangerAsk {
        InboxStrangerAsk {
            inbox: Arc::downgrade(&inbox),
            enabled,
            verifier: Arc::downgrade(verifier),
            now,
            restored: AtomicBool::new(false),
        }
    }
}

impl InboxStrangerAsk {
    fn raise(&self, inbox: &InboxOps, answer: Answer, title: &str) {
        let grant = &answer.grant;
        let mut item = stranger_item(&grant.target.repo.full(), grant.number, title, (self.now)());
        let Ok(id) = notchling_engine::bridge::net::crypto::uuid_v4() else {
            return;
        };
        item.id = format!("{}:{id}", item.id);
        inbox.raise(item, Some(Arc::new(answer)));
    }

    fn reissue_on(&self, inbox: &InboxOps, verifier: &Verifier, id: String, value: String) {
        let Ok(t) = serde_json::from_str::<Ticket>(&value) else {
            return;
        };
        if (self.now)().saturating_sub(t.asked_ms) > TICKET_DAYS * 24 * 3600 * 1000 {
            let _ = verifier.store.dismiss_ask(&id, &value);
            return;
        }
        let Ok(repo) = notchling_work::github::Repo::parse(&t.repo) else {
            return;
        };
        let grant = Approval {
            target: Target {
                project: t.project,
                repo,
                root: t.root,
            },
            organization: t.organization,
            number: t.number,
            revision: t.revision,
            on: t.on,
            asked_ms: t.asked_ms,
            enabled: self.enabled.clone(),
            ticket: Some((id, value)),
        };
        let answer = Answer {
            verifier: self.verifier.clone(),
            grant,
            used: AtomicBool::new(false),
            why: std::sync::Mutex::new(None),
        };
        self.raise(inbox, answer, &t.title);
    }
}

impl StrangerAsk for InboxStrangerAsk {
    fn restore(&self) {
        if self.restored.load(Ordering::Acquire) || !(self.enabled)() {
            return;
        }
        let (Some(inbox), Some(verifier)) = (self.inbox.upgrade(), self.verifier.upgrade()) else {
            return;
        };
        let Ok(rows) = verifier.store.open_asks() else {
            return;
        };
        if self.restored.swap(true, Ordering::AcqRel) {
            return;
        }
        for (id, value) in rows {
            self.reissue_on(&inbox, &verifier, id, value);
        }
    }

    fn reissue(&self, id: &str, value: &str) {
        let (Some(inbox), Some(verifier)) = (self.inbox.upgrade(), self.verifier.upgrade()) else {
            return;
        };
        self.reissue_on(&inbox, &verifier, id.to_string(), value.to_string());
    }

    fn ask(&self, target: &Target, issue: &Issue, on: &str, cards: u32) {
        let (Some(inbox), Some(verifier)) = (self.inbox.upgrade(), self.verifier.upgrade()) else {
            return;
        };
        let Ok(nonce) = notchling_engine::bridge::net::crypto::uuid_v4() else {
            return;
        };
        let mut answer = Answer::new(&verifier, target.clone(), issue, on, self.enabled.clone());
        let id = issue_hash(
            &target.project,
            &stranger_id(&target.repo.full(), issue.number),
        );
        let ticket = Ticket {
            project: target.project.clone(),
            root: target.root.clone(),
            repo: target.repo.full(),
            organization: answer.grant.organization.clone(),
            number: issue.number,
            revision: answer.grant.revision.clone(),
            on: on.into(),
            title: notchling_work::github::scrub(issue.title.expose(), 160, None),
            nonce,
            asked_ms: (self.now)(),
        };
        let Ok(value) = serde_json::to_string(&ticket) else {
            return;
        };
        let who = format!("cards:{}", target.project);
        if !verifier
            .store
            .remember_ask_within(&id, &value, (&who, "cards", cards), ticket.asked_ms)
            .unwrap_or(false)
        {
            return;
        }
        answer.grant.asked_ms = ticket.asked_ms;
        answer.grant.ticket = Some((id, value));
        self.raise(&inbox, answer, &ticket.title);
    }
}

#[cfg(test)]
#[path = "verify_stranger_tests.rs"]
mod tests;
