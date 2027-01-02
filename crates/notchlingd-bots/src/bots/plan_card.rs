use crate::bots_build::BUILT_SIZE;
use crate::bots_plan::{needs_key, TOO_BIG};
use crate::bots_plan_card_port::{PlanCardInput, PlanCards};
use crate::bots_plan_next::{after_allow, Next};
use crate::bots_plan_notices::{Blocked, PlanNotices};
use crate::bots_verify::post::queue::{QueuedIssue, StoreUnread};
use crate::consent_ops::{Clock, ConsentOps, Handler, Opening};
use crate::setup_cards::fact;
use crate::switches::SwitchFlag;
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{Consent, MAX_EXPIRY_MS, PLAN};
use notchling_events::kinds::choices::{Answerer, ConsentThen};
use notchling_work::bots::notes::STEER_CHARS;
use notchling_work::bots::outputs::Trust;
use notchling_work::bots::preflight::{Preflight, Reason};
use notchling_work::bots::propose::{Proposal, Proposed};
use notchling_work::bots::{Actor, Ask, BotStore, ItemEvent, State, WorkItem};
use notchling_work::github::{GitHub, Repo};
use serde_json::{json, Value};
use std::sync::Arc;

const KEY_HASH_CHARS: usize = 32;
const HIDDEN_FROM_AGENTS: [&str; 7] = [
    "goal",
    "doneWhen",
    "agentPath",
    "outOfScope",
    "split",
    "spec",
    "where",
];

pub fn spec_hash(spec: &Value) -> String {
    sha256_hex(spec.to_string().as_bytes())
}

pub fn card_key(item: &str, spec: &Value) -> String {
    let hash = spec_hash(spec);
    format!("plan:{item}:{}", &hash[..KEY_HASH_CHARS])
}

pub(crate) fn is_split(plan: &Value) -> bool {
    plan["split"].as_array().map_or(0, Vec::len) >= 2
}

fn pick(spec: &Value, key: &str, empty: Value) -> Value {
    spec.get(key).cloned().unwrap_or(empty)
}

pub fn change_of(item: &WorkItem, plan: &PlanCardInput) -> Value {
    let spec = &plan.spec;
    json!({
        "action": "plan",
        "item": item.id,
        "project": plan.project,
        "issue": {"number": plan.issue, "sha256": plan.issue_sha},
        "kind": pick(spec, "kind", Value::Null),
        "size": pick(spec, "size", Value::Null),
        "where": pick(spec, "where", json!([])),
        "adds": pick(spec, "adds", json!([])),
        "protected": spec.get("protected").filter(|p| p.is_array()).cloned().unwrap_or(json!(true)),
        "goal": pick(spec, "goal", Value::Null),
        "doneWhen": pick(spec, "doneWhen", json!([])),
        "agentPath": pick(spec, "agentPath", Value::Null),
        "outOfScope": pick(spec, "outOfScope", json!([])),
        "split": pick(spec, "split", json!([])),
        "outside": plan.outside,
        "spec": spec,
    })
}

pub struct RealPlanCards {
    consent: Arc<ConsentOps>,
}

impl RealPlanCards {
    pub fn new(consent: Arc<ConsentOps>) -> RealPlanCards {
        RealPlanCards { consent }
    }
}

impl PlanCards for RealPlanCards {
    fn open(&self, item: &WorkItem, plan: &PlanCardInput) -> Result<String, String> {
        PlanApply::waiting(item)?;
        let stored: Option<Value> = item
            .spec
            .as_deref()
            .and_then(|text| serde_json::from_str(text).ok());
        if stored.as_ref().map(spec_hash) != Some(spec_hash(&plan.spec)) {
            return Err("That plan has changed.".to_string());
        }
        let opening = Opening {
            parts: None,
            kind: PLAN,
            target: item.id.clone(),
            request: json!({"op": "plan", "item": item.id, "spec": spec_hash(&plan.spec)}),
            change: change_of(item, plan),
            facts: json!([fact(
                "consent-bots-plan",
                json!({"project": plan.project, "issue": plan.issue})
            )]),
            reason: None,
            expires_in_ms: Some(MAX_EXPIRY_MS),
            key: Some(card_key(&item.id, &plan.spec)),
            retry_of: None,
        };
        if let Some(key) = &opening.key {
            self.consent.withdraw_others(PLAN, &item.id, key);
        }
        self.consent
            .open_own(opening)
            .map_err(|e| e.message)
            .and_then(|opened| {
                let row = opened.row();
                if row.state.closed() {
                    Err("The plan card has closed.".to_string())
                } else {
                    Ok(row.id.clone())
                }
            })
    }

    fn withdraw(&self, item: &str) {
        self.consent.withdraw_others(PLAN, item, "");
    }
}

pub struct PlanApply {
    store: Arc<BotStore>,
    github: Arc<dyn GitHub>,
    notices: Arc<dyn PlanNotices>,
    switches: [Arc<SwitchFlag>; 2],
    now: Clock,
}

impl PlanApply {
    pub fn new(
        store: Arc<BotStore>,
        github: Arc<dyn GitHub>,
        notices: Arc<dyn PlanNotices>,
        switches: [Arc<SwitchFlag>; 2],
        now: Clock,
    ) -> Arc<PlanApply> {
        Arc::new(PlanApply {
            store,
            github,
            notices,
            switches,
            now,
        })
    }

    fn tell(&self, row: &Consent, why: Blocked) {
        let text = |key: &str| row.change[key].as_str().unwrap_or_default();
        let kept = self.store.get_item(text("item")).ok().flatten();
        let item =
            kept.unwrap_or_else(|| WorkItem::new(text("item"), text("project"), "feature", "", 0));
        self.notices.answered(&item, why, &row.id);
    }

    fn checked(&self, row: &Consent) -> Result<(), (String, Blocked)> {
        let not_yet = |why: String| (why, Blocked::Allowed(Next::NotYet));
        let item = self.item_of(row).map_err(not_yet)?;
        let number = row.change["issue"]["number"].as_u64().unwrap_or_default();
        if item.state.is_terminal() {
            let gone = Blocked::Allowed(Next::Gone(number));
            return Err(("That item is closed.".to_string(), gone));
        }
        Self::fits(&item, row).map_err(not_yet)?;
        let project = row.change["project"].as_str().unwrap_or_default();
        let sha = row.change["issue"]["sha256"].as_str().unwrap_or_default();
        let mapped = self
            .store
            .project_repo(project)
            .map_err(|_| not_yet("the project can't be read".to_string()))?;
        let repo = mapped
            .and_then(|m| Repo::parse(&m.repo).ok())
            .ok_or_else(|| not_yet("no_repository".to_string()))?;
        let queued = QueuedIssue {
            store: &self.store,
            organization: &item.organization,
            project,
            repo: &repo,
            number,
        };
        match queued.check(self.github.as_ref(), Some(sha)) {
            Ok(Preflight::Ready(_))
                if !is_split(&row.change) && row.change["size"] != BUILT_SIZE =>
            {
                self.refuse(row, ItemEvent::Refused, TOO_BIG);
                Err((TOO_BIG.to_string(), Blocked::TooBig(number)))
            }
            Ok(Preflight::Ready(_)) => Ok(()),
            Ok(Preflight::Refused(reason)) => {
                let event = if reason.closes() {
                    ItemEvent::Closed
                } else {
                    ItemEvent::Refused
                };
                self.refuse(row, event, reason.code());
                let told = match reason {
                    Reason::Stuck => Blocked::Allowed(Next::Stuck),
                    _ if reason.closes() => Blocked::Allowed(Next::Gone(number)),
                    _ => Blocked::Refused(number, reason),
                };
                Err((reason.code().to_string(), told))
            }
            Ok(Preflight::Failed(error)) if needs_key(&error) => {
                Err(("unreadable".to_string(), Blocked::Allowed(Next::NoKey)))
            }
            Ok(Preflight::Failed(_)) | Err(StoreUnread) => Err(not_yet("unreadable".to_string())),
        }
    }

    fn item_of(&self, row: &Consent) -> Result<WorkItem, String> {
        let id = row.change["item"].as_str().unwrap_or_default();
        self.store
            .get_item(id)
            .map_err(|_| "the items can't be read".to_string())?
            .ok_or_else(|| "There is no such item.".to_string())
    }

    fn waiting(item: &WorkItem) -> Result<(), String> {
        if item.state == State::WaitingForYou(Ask::Plan) {
            Ok(())
        } else {
            Err("That plan is not waiting for you.".to_string())
        }
    }

    fn fits(item: &WorkItem, row: &Consent) -> Result<(), String> {
        Self::waiting(item)?;
        let spec: Value = item
            .spec
            .as_deref()
            .and_then(|text| serde_json::from_str(text).ok())
            .ok_or_else(|| "That plan has changed.".to_string())?;
        let same_spec = row.request["spec"].as_str() == Some(spec_hash(&spec).as_str());
        let same_issue = item
            .pinned_sha
            .as_deref()
            .is_some_and(|sha| row.change["issue"]["sha256"].as_str() == Some(sha));
        if same_spec && same_issue {
            Ok(())
        } else {
            Err("That plan has changed.".to_string())
        }
    }

    fn actor(row: &Consent, by: &str, device: Option<&str>) -> Actor {
        Actor::by(by).card(Some(&row.id)).device(device)
    }

    fn refuse(&self, row: &Consent, event: ItemEvent, why: &'static str) {
        let Ok(item) = self.item_of(row) else {
            return;
        };
        if Self::waiting(&item).is_err() {
            return;
        }
        let actor = Actor::code().card(Some(&row.id)).detail(why);
        let _ = self
            .store
            .apply_by(&item.id, event, (self.now)(), None, &actor);
    }

    fn make_children(
        &self,
        item: &WorkItem,
        row: &Consent,
        now: i64,
    ) -> Result<Vec<String>, String> {
        let parts = row.change["split"].as_array().cloned().unwrap_or_default();
        let mut made: Vec<String> = Vec::new();
        for part in &parts {
            let title = part["title"].as_str().unwrap_or_default();
            if title.is_empty() {
                continue;
            }
            let paths: Vec<String> = part["where"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            let proposal = Proposal {
                project: &item.project,
                organization: &item.organization,
                kind: &item.kind,
                title,
                why: part["why"].as_str().filter(|w| !w.is_empty()),
                paths: &paths,
                links: &[],
                subject: None,
                parent: Some(&item.id),
                by: "code",
                origin: "split",
                run: None,
                bot: None,
                session: None,
                unverified: false,
                now,
            };
            match self.store.propose(&proposal) {
                Ok(Proposed::Created { id, .. }) => made.push(id),
                Ok(Proposed::Duplicate { id, .. })
                    if self.store.get_item(&id).is_ok_and(|child| {
                        child.is_some_and(|c| c.parent.as_deref() == Some(item.id.as_str()))
                    }) =>
                {
                    if !made.contains(&id) {
                        made.push(id);
                    }
                }
                _ => {
                    self.close_children(&made, now);
                    return Err("The parts can't all be made now.".to_string());
                }
            }
        }
        Ok(made)
    }

    fn close_children(&self, made: &[String], now: i64) {
        for id in made {
            let _ = self.store.apply_by(
                id,
                ItemEvent::Closed,
                now,
                None,
                &Actor::code().detail("split_failed"),
            );
        }
    }

    fn edit_or_reject(&self, row: &Consent, device: Option<&str>) {
        let Ok(item) = self.item_of(row) else {
            return;
        };
        if Self::waiting(&item).is_err() {
            return;
        }
        let now = (self.now)();
        let by = row.by.as_deref().unwrap_or("app");
        let actor = Self::actor(row, by, device);
        let note: String = row
            .note
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .chars()
            .take(STEER_CHARS)
            .collect();
        if note.is_empty() {
            let _ = self.store.apply_by(
                &item.id,
                ItemEvent::Closed,
                now,
                None,
                &actor.detail("rejected"),
            );
            return;
        }
        let _ = self.store.add_steer(&item.id, by, device, None, &note, now);
        let _ = self
            .store
            .apply_by(&item.id, ItemEvent::PlanEdited, now, None, &actor);
    }
}

impl Handler for PlanApply {
    fn recheck(&self, row: &Consent) -> Result<(), String> {
        self.checked(row).map_err(|(why, told)| {
            self.tell(row, told);
            why
        })
    }

    fn apply(
        &self,
        row: &Consent,
        by: Option<Answerer>,
        device: Option<&str>,
    ) -> Result<Value, String> {
        let item = self.item_of(row)?;
        Self::fits(&item, row)?;
        let now = (self.now)();
        let actor = Self::actor(row, by.map_or("app", |a| a.name()), device);
        let parts = is_split(&row.change);
        let (event, made) = if parts {
            (
                ItemEvent::SplitApproved,
                self.make_children(&item, row, now)?,
            )
        } else {
            (ItemEvent::PlanApproved, Vec::new())
        };
        let state = self
            .store
            .apply_by(&item.id, event, now, None, &actor)
            .map_err(|_| {
                self.close_children(&made, now);
                "That plan can't be approved now.".to_string()
            })?;
        let _ =
            self.store
                .set_latest_item_outputs_trust(&item.id, &["spec", "report"], Trust::Owner);
        let next = if parts {
            Next::Split
        } else {
            let on = self.switches.each_ref().map(|flag| flag.is_on());
            after_allow(&self.store, on, &item, now)
        };
        self.tell(row, Blocked::Allowed(next));
        Ok(
            json!({"done": true, "result": {"id": item.id, "state": state.as_text(),
            "shown": state.shown()}}),
        )
    }

    fn ended(&self, row: &Consent, then: ConsentThen, device: Option<&str>) {
        match then {
            ConsentThen::Denied => self.edit_or_reject(row, device),
            ConsentThen::Failed => self.tell(row, Blocked::Allowed(Next::NotYet)),
            _ => {}
        }
    }

    fn shape(&self, _row: &Consent, view: &mut Value, agent: bool) {
        if !agent {
            return;
        }
        if let Some(change) = view.get_mut("change").and_then(Value::as_object_mut) {
            for key in HIDDEN_FROM_AGENTS {
                change.remove(key);
            }
        }
    }
}

#[cfg(test)]
#[path = "plan_card_tests.rs"]
mod tests;
