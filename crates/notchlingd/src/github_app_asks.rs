use crate::cited::Cited;
use crate::consent_ops::{options, retry_of, ConsentOps, Handler, Opening};
use crate::github_app_ops::{Flow, GithubAppOps};
use crate::op_group::OpGroup;
use crate::setup_cards::{fact, finish, forbidden, session_of, shown, Taken};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{State, GITHUB_APP};
use notchling_engine::github::needs;
use notchling_engine::organizations::PERSONAL_ID;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex, Weak};

pub const FLOW_LIFE_MS: i64 = 20 * 60 * 1000;
const USAGE: &str = "github.app.request takes {\"action\": \"create\"|\"link\"|\"forget\", \"args\": {\"org\": text?, \"features\": text?, \"keepKey\": bool?}, \"reason\": text?}";

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;
pub type Refresher = Arc<dyn Fn(Arc<GithubAppOps>) + Send + Sync>;

struct Held {
    taken: Taken,
    org: String,
    until_ms: i64,
}

pub struct GithubAppAsks {
    consent: Arc<ConsentOps>,
    app: Arc<GithubAppOps>,
    clock: Clock,
    refresher: Refresher,
    held: Mutex<Vec<Held>>,
}

fn bad(text: &str) -> ApiError {
    ApiError::bad_request(text)
}

fn failed(text: &str, reason: &str) -> ApiError {
    ApiError::new(notchling_local_api::ErrorCode::Failed, text).with_reason(reason)
}

pub fn background() -> Refresher {
    Arc::new(|app: Arc<GithubAppOps>| {
        std::thread::Builder::new()
            .name("github-app-refresh".into())
            .spawn(move || {
                app.refresh_all();
            })
            .ok();
    })
}

struct Ticks(Weak<GithubAppAsks>);

impl Handler for Ticks {
    fn tick(&self, now_ms: i64) {
        if let Some(asks) = self.0.upgrade() {
            asks.tick(now_ms);
        }
    }
}

impl GithubAppAsks {
    pub fn new(
        consent: Arc<ConsentOps>,
        app: Arc<GithubAppOps>,
        clock: Clock,
        refresher: Refresher,
    ) -> Arc<GithubAppAsks> {
        let asks = Arc::new(GithubAppAsks {
            consent: consent.clone(),
            app,
            clock,
            refresher,
            held: Mutex::default(),
        });
        consent.register(GITHUB_APP, Arc::new(Ticks(Arc::downgrade(&asks))));
        asks.resume();
        asks
    }

    fn resume(&self) {
        let rows = self.consent.store().open_rows().unwrap_or_default();
        let until_ms = (self.clock)() + FLOW_LIFE_MS;
        for row in rows {
            if row.kind != GITHUB_APP || row.state != State::Applying {
                continue;
            }
            let args = row.change["apply"]["args"]
                .as_object()
                .cloned()
                .unwrap_or_default();
            if row.change["apply"]["op"] != json!(ops::GITHUB_APP_FLOW) {
                self.consent
                    .finish_use(&row, Err("interrupted".to_string()));
                continue;
            }
            let org = args
                .get("org")
                .and_then(Value::as_str)
                .unwrap_or(PERSONAL_ID)
                .to_string();
            self.held().push(Held {
                taken: Taken {
                    row,
                    only: Map::new(),
                    after: Map::new(),
                    args,
                },
                org,
                until_ms,
            });
        }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Vec<Held>> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn tick(&self, now_ms: i64) {
        let mut ended = Vec::new();
        self.held().retain_mut(|h| {
            let outcome = match self.app.flow(&h.org) {
                Flow::Linked => Some(Ok(())),
                Flow::Ended => Some(Err("not_finished")),
                Flow::Open if now_ms >= h.until_ms => Some(Err("timed_out")),
                Flow::Open => None,
            };
            match outcome {
                Some(result) => {
                    ended.push((h.taken.row.clone(), result));
                    false
                }
                None => true,
            }
        });
        for (row, result) in ended {
            let stored = json!({"action": row.change["action"], "done": true});
            self.consent
                .finish_use(&row, result.map(|_| stored).map_err(str::to_string));
        }
        if self.app.refresh_due(now_ms) {
            (self.refresher)(self.app.clone());
        }
    }

    fn request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let action = args
            .get("action")
            .and_then(Value::as_str)
            .ok_or_else(|| bad(USAGE))?;
        let inner = match args.get("args") {
            None | Some(Value::Null) => json!({}),
            Some(v) if v.is_object() => v.clone(),
            Some(_) => return Err(bad(USAGE)),
        };
        session_of(&self.consent.who(caller))?;
        let org = inner
            .get("org")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(PERSONAL_ID)
            .to_string();
        let has = self.app.has_app(&org)?;
        let mut apply = Map::new();
        apply.insert("org".into(), json!(org));
        let op = match action {
            "create" | "link" => {
                if has {
                    return Err(failed(
                        "This organization already has a bot: forget it first.",
                        "has_app",
                    ));
                }
                apply.insert("action".into(), json!(action));
                if action == "create" {
                    if let Some(list) = inner.get("features").and_then(Value::as_str) {
                        let picked = needs::parse_features(list).map_err(|e| bad(&e))?;
                        let ids: Vec<&str> = picked.iter().map(|f| f.id()).collect();
                        apply.insert("features".into(), json!(ids.join(",")));
                    }
                }
                ops::GITHUB_APP_FLOW
            }
            "forget" => {
                if !has {
                    return Err(failed("This organization has no bot.", "no_app"));
                }
                let keep = inner
                    .get("keepKey")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                apply.insert("keepKey".into(), json!(keep));
                ops::GITHUB_APP_FORGET
            }
            _ => return Err(bad(USAGE)),
        };
        let facts = json!([fact(
            &format!("consent-github-{action}"),
            Value::Object(apply.clone())
        )]);
        let (reason, expires_in_ms, key) = options(args);
        let digest = sha256_hex(
            json!({"action": action, "args": inner})
                .to_string()
                .as_bytes(),
        );
        let opened = self.consent.open(
            caller,
            Opening {
                kind: GITHUB_APP,
                target: format!("{action}:{org}"),
                change: json!({"action": action, "apply": {"op": op, "args": Value::Object(apply)}}),
                facts,
                request: json!({"op": ops::GITHUB_APP_REQUEST, "action": action, "digest": digest}),
                parts: None,
                reason,
                expires_in_ms,
                key,
                retry_of: retry_of(args),
            },
        )?;
        Ok(shown(&self.consent, opened.row()))
    }

    fn take(&self, caller: &Caller, op: &str, args: &Value) -> Result<Taken, ApiError> {
        ConsentOps::app_only(caller)?;
        let id = args
            .get("consentId")
            .and_then(Value::as_str)
            .ok_or_else(|| bad("consentId is the card's id"))?;
        let mut given = args.as_object().cloned().unwrap_or_default();
        given.remove("consentId");
        let stored = self
            .consent
            .get_row(id)
            .map_err(|_| forbidden("That request is gone.", "needs_consent"))?;
        if stored.kind != GITHUB_APP
            || stored.change["apply"] != json!({"op": op, "args": Value::Object(given.clone())})
        {
            return Err(forbidden(
                "That request is for something else.",
                "needs_consent",
            ));
        }
        let row = self
            .consent
            .take_for_app(caller, id, GITHUB_APP, Some(&stored.target))?;
        Ok(Taken {
            row,
            only: Map::new(),
            after: Map::new(),
            args: given,
        })
    }

    fn hold(&self, taken: Taken) -> Result<Value, ApiError> {
        let org = taken
            .args
            .get("org")
            .and_then(Value::as_str)
            .unwrap_or(PERSONAL_ID)
            .to_string();
        let reply = json!({
            "org": org,
            "action": taken.args.get("action").cloned().unwrap_or(Value::Null),
            "features": taken.args.get("features").cloned().unwrap_or(Value::Null),
            "open": "github",
        });
        let until_ms = (self.clock)() + FLOW_LIFE_MS;
        self.held().push(Held {
            taken,
            org,
            until_ms,
        });
        Ok(reply)
    }
}

impl Cited for GithubAppAsks {
    fn claims(&self, op: &str, args: &Value) -> bool {
        [ops::GITHUB_APP_FLOW, ops::GITHUB_APP_FORGET].contains(&op)
            && args.get("consentId").is_some()
    }

    fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        let taken = self.take(caller, op, args)?;
        if op == ops::GITHUB_APP_FLOW {
            return self.hold(taken);
        }
        let outcome = run(&Value::Object(taken.args.clone()));
        finish(&self.consent, &taken, outcome)
    }
}

impl OpGroup for GithubAppAsks {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::GITHUB_APP_REQUEST => Some(OpSpec::AGENT_ACTS),
            ops::GITHUB_APP_FLOW => Some(OpSpec::APP),
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::GITHUB_APP_REQUEST => self.request(caller, args),
            ops::GITHUB_APP_FLOW => Ok(json!({
                "org": args.get("org").cloned().unwrap_or(json!(PERSONAL_ID)),
                "action": args.get("action").cloned().unwrap_or(Value::Null),
                "features": args.get("features").cloned().unwrap_or(Value::Null),
                "open": "github",
            })),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "github_app_asks_tests.rs"]
mod tests;
