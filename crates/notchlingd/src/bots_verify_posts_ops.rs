use super::{refusal, VerifyOps, LIMIT_DEFAULT, LIMIT_MAX};
use crate::bots_ops::{bad, refuse, store_error, text_of};
use crate::bots_verify::post::Poster;
use crate::bots_verify::Target;
use notchling_engine::bots::publish_ledger::{Query, Row};
use notchling_local_api::{ApiError, Caller};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Arc;

const POSTS_USAGE: &str =
    "bots.posts takes {\"project\": text?, \"kind\": \"comment\"|\"status\"|\"label\"|\"review\"?, \"limit\": number?}";
const NUMBER_USAGE: &str = "takes {\"number\": number, \"project\": text?}";
const EDIT_USAGE: &str =
    "bots.verdict.edit takes {\"number\": number, \"project\": text?, \"text\": text}";
const LEDGER_ROWS: u32 = 200;
const KINDS: [(&str, &str); 4] = [
    ("comment_verdict", "comment"),
    ("set_status", "status"),
    ("add_label", "label"),
    ("review", "review"),
];

fn kind_of(action: &str) -> Option<&'static str> {
    KINDS.iter().find(|(a, _)| *a == action).map(|(_, k)| *k)
}

fn post_json(project: &str, row: &Row) -> Option<Value> {
    Some(json!({
        "project": project,
        "kind": kind_of(&row.action)?,
        "item": row.item,
        "target": row.target,
        "state": row.state,
        "number": row.number,
        "url": row.url,
        "at": row.at,
        "error": row.error,
    }))
}

fn number(args: &Value, usage: &'static str) -> Result<u64, ApiError> {
    args.get("number")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0)
        .ok_or_else(|| bad(usage))
}

pub(crate) fn post_refusal(why: &'static str) -> ApiError {
    let text = match why {
        "no_verdict" => "That issue has no verdict yet.",
        "not_held" => "That verdict was already posted, skipped or is waiting on a card.",
        "no_card" => "That verdict has no open card.",
        "no_app" => "The project has no GitHub App.",
        "no_draft" | "bad_text" => "That text can't go into the comment.",
        "cards" => "Too many cards are open for this project.",
        _ => "The verdict changed; try again.",
    };
    refuse(text, why)
}

impl VerifyOps {
    fn poster(&self) -> Result<&Arc<Poster>, ApiError> {
        self.poster
            .get()
            .ok_or_else(|| refuse("Posting is not set up on this Mac.", "no_poster"))
    }

    fn target(&self, caller: &Caller, args: &Value) -> Result<Target, ApiError> {
        let target = self
            .verifier
            .pick(text_of(args, "project"))
            .map_err(refusal)?;
        self.bots.visible(caller, &target.project)?;
        Ok(target)
    }

    pub(super) fn posts(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let limit = match args.get("limit") {
            None | Some(Value::Null) => LIMIT_DEFAULT,
            Some(found) => found
                .as_u64()
                .filter(|n| *n > 0)
                .ok_or_else(|| bad(POSTS_USAGE))?
                .min(LIMIT_MAX),
        } as usize;
        let kind = match text_of(args, "kind") {
            None => None,
            Some(k) if KINDS.iter().any(|(_, name)| *name == k) => Some(k),
            Some(_) => return Err(bad(POSTS_USAGE)),
        };
        let project = text_of(args, "project");
        let store = &self.bots.store;
        let names: Vec<String> = match project {
            Some(name) => {
                self.bots.visible(caller, name)?;
                vec![name.to_string()]
            }
            None => {
                let all: BTreeSet<String> = store
                    .list_instances(None, None)
                    .map_err(store_error)?
                    .into_iter()
                    .map(|instance| instance.project)
                    .collect();
                let mut seen = Vec::new();
                for name in all {
                    if self.bots.sees(caller, &name)? {
                        seen.push(name);
                    }
                }
                seen
            }
        };
        let mut posts = Vec::new();
        for name in &names {
            let rows = store
                .publishes(Query {
                    organization: None,
                    item: None,
                    project: Some(name),
                    limit: LEDGER_ROWS,
                    before: None,
                })
                .map_err(store_error)?;
            posts.extend(
                rows.iter()
                    .filter(|r| kind.is_none_or(|k| kind_of(&r.action) == Some(k)))
                    .filter_map(|r| post_json(name, r)),
            );
        }
        posts.sort_by(|a, b| b["at"].as_i64().cmp(&a["at"].as_i64()));
        posts.truncate(limit);
        Ok(json!({"project": project, "posts": posts}))
    }

    pub(super) fn issue_status(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.bots.gate()?;
        let number = number(args, NUMBER_USAGE)?;
        let target = self.target(caller, args)?;
        let found = self
            .poster()?
            .issue_status(&target, number)
            .map_err(|_| refusal(crate::bots_verify::Refusal::Github))?;
        Ok(json!({
            "project": target.project,
            "repo": target.repo.full(),
            "number": number,
            "open": found.open,
            "status": found.name,
            "category": found.category,
            "workStatus": self.work_status_json(&target.project, &target.repo.full(), (self.poster()?.ports().now)())?,
        }))
    }

    pub(super) fn send_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.bots.gate()?;
        let number = number(args, NUMBER_USAGE)?;
        let target = self.target(caller, args)?;
        let posting = self
            .poster()?
            .request(&target, number)
            .map_err(post_refusal)?;
        Ok(json!({
            "project": target.project,
            "number": number,
            "state": posting.state,
            "card": posting.card.map(|c| c.id),
        }))
    }

    pub(super) fn edit(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let number = number(args, EDIT_USAGE)?;
        let text = text_of(args, "text").ok_or_else(|| bad(EDIT_USAGE))?;
        let target = self.target(caller, args)?;
        let posting = self
            .poster()?
            .edit(&target.repo.full(), number, text)
            .map_err(post_refusal)?;
        Ok(json!({
            "project": target.project,
            "number": number,
            "body": posting.card.map(|c| c.draft.body),
        }))
    }
}
