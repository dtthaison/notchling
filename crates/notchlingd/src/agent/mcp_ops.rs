use crate::agent_endpoints::{bad, failed, text};
use crate::cited::Cited;
use crate::consent_ops::{options, retry_of, ConsentOps, Handler, Opening};
use crate::op_group::OpGroup;
use crate::setup_cards::{dry_run, fact, forbidden, session_of, shown};
use notchling_agent::mcp::approvals::Approvals;
use notchling_agent::mcp::cache;
use notchling_agent::mcp::config::{self, Server};
use notchling_agent::mcp::gate::{self, Refused, Slot};
use notchling_agent::mcp::names::valid_server;
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{Consent, AGENT_MCP};
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};

pub const USAGE: &str = "agent.mcp.request takes {\"action\": \"set\" | \"remove\", \"name\": the server, \"server\"?: {\"command\", \"args\"?, \"env\"?} or {\"type\": \"http\", \"url\", \"headers\"?, \"headersHelper\"?}, \"replace\"?}";
const KEY_REUSED: &str = "That key was used for a different request. Use a new key.";

pub struct McpOps {
    me: Weak<McpOps>,
    consent: Arc<ConsentOps>,
    home: PathBuf,
    writing: Mutex<()>,
}

pub fn cites(op: &str, args: &Value) -> bool {
    matches!(op, ops::AGENT_MCP_SET | ops::AGENT_MCP_REMOVE) && args.get("consentId").is_some()
}

fn refused(why: Refused) -> ApiError {
    match why {
        Refused::Secret => bad(gate::SECRET).with_reason("secret"),
        Refused::Bad(message) => bad(message),
    }
}

fn name_of(args: &Value) -> Result<String, ApiError> {
    let name = text(args, "name").ok_or_else(|| bad("name is the MCP server's name"))?;
    if !gate::passes(Slot::Name, &name) {
        return Err(refused(Refused::Secret));
    }
    if valid_server(&name) {
        Ok(name)
    } else {
        Err(bad(format!("That {}.", config::BAD_NAME)))
    }
}

pub fn server_of(args: &Value) -> Result<Server, ApiError> {
    let name = name_of(args)?;
    let body = args
        .get("server")
        .filter(|v| v.is_object())
        .ok_or_else(|| bad("server is the MCP server's settings: a command or a url."))?;
    gate::checked(&name, body).map_err(refused)
}

fn replacing(args: &Value) -> bool {
    args.get("replace").and_then(Value::as_bool) == Some(true)
}

fn row_of(server: &Server, approvals: &Approvals) -> Value {
    let mut row = json!({
        "name": server.shown_name(),
        "kind": server.kind(),
        "summary": server.summary(),
        "secrets": server.shown_entries(),
        "approved": approvals.contains(&server.hash()),
    });
    if let Some(helper) = server.helper() {
        row["headersHelper"] = json!(gate::shown_helper(helper));
    }
    row
}

impl McpOps {
    pub fn new(consent: Arc<ConsentOps>, home: PathBuf) -> Arc<McpOps> {
        let mcp = Arc::new_cyclic(|me| McpOps {
            me: me.clone(),
            consent: consent.clone(),
            home,
            writing: Mutex::new(()),
        });
        consent.register(AGENT_MCP, Arc::new(Apply(mcp.me.clone())));
        mcp
    }

    fn servers(&self) -> Vec<Server> {
        config::load(&self.home, None, None).servers
    }

    fn find(&self, name: &str) -> Option<Server> {
        self.servers().into_iter().find(|s| s.name == name)
    }

    fn list(&self) -> Value {
        let approvals = Approvals::at(&self.home);
        let rows: Vec<Value> = self
            .servers()
            .iter()
            .map(|s| row_of(s, &approvals))
            .collect();
        json!({"servers": rows})
    }

    fn set(&self, args: &Value) -> Result<Value, ApiError> {
        let server = server_of(args)?;
        let _held = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        let created = self.find(&server.name).is_none();
        config::save(&self.home, &server, replacing(args)).map_err(|m| {
            if m.contains(config::EXISTS) {
                bad(m).with_reason("exists")
            } else {
                failed(m)
            }
        })?;
        Approvals::at(&self.home)
            .add(
                &server.hash(),
                &server.name,
                notchling_agent::endpoints::now(),
            )
            .map_err(failed)?;
        Ok(json!({
            "saved": true,
            "created": created,
            "server": row_of(&server, &Approvals::at(&self.home)),
        }))
    }

    fn remove(&self, args: &Value) -> Result<Value, ApiError> {
        let name = name_of(args)?;
        let _held = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        let before = self.find(&name);
        if !config::remove(&self.home, &name).map_err(failed)? {
            return Err(bad(format!("There is no MCP server named {name}.")));
        }
        if let Some(server) = before {
            let hash = server.hash();
            let _ = Approvals::at(&self.home).remove(&hash);
            cache::remove(&self.home, &hash);
        }
        Ok(json!({"removed": true, "name": name}))
    }

    fn request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        session_of(&who)?;
        let action = match args.get("action").and_then(Value::as_str) {
            Some(a @ ("set" | "remove")) => a,
            _ => return Err(bad(USAGE)),
        };
        let name = name_of(args)?;
        let before = self.find(&name);
        let (op, inner, fact_line, vars, helper) = if action == "remove" {
            if before.is_none() {
                return Err(bad(format!("There is no MCP server named {name}.")));
            }
            (
                ops::AGENT_MCP_REMOVE,
                json!({"name": name}),
                "consent-endpoint-mcp-remove",
                json!({"name": name}),
                None,
            )
        } else {
            let server = server_of(args)?;
            if before.is_some() && !replacing(args) {
                return Err(bad(format!(
                    "There is already an MCP server named {name}: give replace to change it."
                ))
                .with_reason("exists"));
            }
            let mut inner = json!({"name": name, "server": server.to_json()});
            if replacing(args) {
                inner["replace"] = json!(true);
            }
            let entries: Vec<String> = server.vault_entries().into_iter().collect();
            let vars = json!({
                "name": name,
                "kind": server.kind(),
                "summary": server.summary(),
                "secrets": if entries.is_empty() { "none".to_string() } else { entries.join(", ") },
            });
            let helper = server
                .helper()
                .map(|h| gate::shown_helper(h).replace('\n', " \u{21b5} "));
            (
                ops::AGENT_MCP_SET,
                inner,
                "consent-endpoint-mcp-set",
                vars,
                helper,
            )
        };
        let mut facts = vec![fact(fact_line, vars)];
        if let Some(command) = helper {
            facts.push(fact(
                "consent-endpoint-mcp-helper",
                json!({"command": command}),
            ));
        }
        let (reason, expires_in_ms, key) = options(args);
        let digest = sha256_hex(inner.to_string().as_bytes());
        let request = json!({"op": ops::AGENT_MCP_REQUEST, "action": action, "digest": digest});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, AGENT_MCP, key)? {
                    Some(first) if first.request == request => {
                        return Ok(shown(&self.consent, &first))
                    }
                    Some(_) => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                    None => {}
                }
            }
        }
        let opening = Opening {
            parts: None,
            kind: AGENT_MCP,
            target: name.clone(),
            request,
            change: json!({
                "action": action,
                "name": name,
                "before": before.as_ref().map(Server::hash),
                "apply": {"op": op, "args": inner},
            }),
            facts: json!(facts),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            return Ok(json!({"dryRun": true, "op": ops::AGENT_MCP_REQUEST,
                "would": "ask", "change": opening.change, "request": would, "error": null}));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    fn still_fits(&self, row: &Consent) -> Result<(), String> {
        let name = row.change["name"].as_str().unwrap_or_default();
        let now = self.find(name).map(|s| s.hash());
        match row.change["action"].as_str() {
            Some("set") => {
                let replace = row.change["apply"]["args"]["replace"] == json!(true);
                if now.is_some() && !replace {
                    return Err(format!("{name} was added already"));
                }
            }
            Some("remove") if now.is_none() => return Err(format!("{name} is gone")),
            Some("remove") => {}
            _ => return Err("that is not an MCP server change".to_string()),
        }
        if now.as_ref().map(|h| json!(h)).unwrap_or(Value::Null) != row.change["before"] {
            return Err(format!("{name} was changed meanwhile"));
        }
        Ok(())
    }

    fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        ConsentOps::app_only(caller)?;
        let id = args
            .get("consentId")
            .and_then(Value::as_str)
            .ok_or_else(|| bad(USAGE))?;
        let mut given = args.clone();
        if let Some(map) = given.as_object_mut() {
            map.remove("consentId");
        }
        let stored = self
            .consent
            .get_row(id)
            .map_err(|_| forbidden("That request is gone.", "needs_consent"))?;
        if stored.change["apply"] != json!({"op": op, "args": given}) {
            return Err(forbidden(
                "That request is for something else.",
                "needs_consent",
            ));
        }
        let row = self
            .consent
            .take_for_app(caller, id, AGENT_MCP, Some(&stored.target))?;
        if let Err(why) = self.still_fits(&row) {
            self.consent.withdraw_use(&row);
            return Err(forbidden(&format!("It no longer fits: {why}."), "stale"));
        }
        match run(&given) {
            Ok(result) => {
                self.consent.finish_use(
                    &row,
                    Ok(json!({"action": row.change["action"], "name": row.change["name"], "done": true})),
                );
                Ok(result)
            }
            Err(e) => {
                self.consent.finish_use(&row, Err(e.message.clone()));
                Err(e)
            }
        }
    }
}

struct Apply(Weak<McpOps>);

impl Handler for Apply {
    fn recheck(&self, row: &Consent) -> Result<(), String> {
        match self.0.upgrade() {
            Some(mcp) => mcp.still_fits(row),
            None => Err("stopping".to_string()),
        }
    }
}

impl OpGroup for McpOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::AGENT_MCP_LIST => Some(OpSpec::AGENT_READ),
            ops::AGENT_MCP_REQUEST => Some(OpSpec::AGENT_ACTS),
            ops::AGENT_MCP_SET | ops::AGENT_MCP_REMOVE => Some(OpSpec::APP),
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::AGENT_MCP_LIST => Ok(self.list()),
            ops::AGENT_MCP_REQUEST => self.request(caller, args),
            ops::AGENT_MCP_SET => self.set(args),
            ops::AGENT_MCP_REMOVE => self.remove(args),
            _ => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }
}

impl Cited for McpOps {
    fn claims(&self, op: &str, args: &Value) -> bool {
        cites(op, args)
    }

    fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        McpOps::apply(self, caller, op, args, run)
    }
}

#[cfg(test)]
#[path = "mcp_ops_tests.rs"]
mod tests;
