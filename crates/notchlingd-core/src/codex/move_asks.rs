use super::lanes::masked_label;
use super::{OwnerRefusal, Owners};
use crate::account_asks::{bad_why, forbidden, unknown_owner, Book, Plan, ACCOUNT_MOVING_BUSY};
use notchling_engine::organizations::Kind;
use notchling_engine::providers::{ProviderId, ProviderState};
use notchling_engine::sessions::Agent;
use notchling_local_api::{ops, ApiError};
use notchling_locale::chat;
use serde_json::{json, Value};

const SESSION_PREFIX: &str = "codex:";
const ACTIVE: &str = "active";
const REMOVED: &str = "removed";

pub(crate) fn handles(session: &str, to: &str) -> bool {
    session.starts_with(SESSION_PREFIX)
        || to == ACTIVE
        || notchling_engine::accounts::ids::is_hex_id(to, "acct-")
}

fn tilde(folder: &str, home: &str) -> String {
    match folder.strip_prefix(home) {
        Some(rest) if !home.is_empty() && (rest.is_empty() || rest.starts_with('/')) => {
            format!("~{rest}")
        }
        _ => folder.to_string(),
    }
}

fn fact(line: &str, args: Value) -> Value {
    json!({"line": line, "args": args})
}

fn owner_of(book: &dyn Book, raw: &str) -> Option<String> {
    if book.closed() {
        return None;
    }
    let wanted = Kind::Codex.normal(raw);
    let (_, field) = book
        .listing(Kind::Codex)?
        .into_iter()
        .find(|(key, _)| *key == wanted)?;
    let resolved = book.resolve(Kind::Codex, raw, field.as_deref());
    resolved.known.then_some(resolved.id)
}

fn account_view(book: &dyn Book, state: &ProviderState, raw: &str) -> Option<(String, String)> {
    let opaque = book.id(ProviderId::CODEX, raw)?;
    let email = state
        .accounts
        .iter()
        .find(|a| a.id == raw)
        .map(|a| a.email.as_str())
        .unwrap_or("");
    Some((opaque.clone(), masked_label(email, Some(&opaque))))
}

pub(crate) struct MoveArgs<'a> {
    pub book: &'a dyn Book,
    pub state: Option<&'a ProviderState>,
    pub home: &'a str,
    pub session: &'a str,
    pub to: &'a str,
    pub raw_args: &'a Value,
    pub mine: &'a str,
    pub check_gate: &'a dyn Fn() -> Result<(), ApiError>,
    pub refuse_other_org: &'a dyn Fn() -> ApiError,
}

pub(crate) fn plan(input: MoveArgs<'_>) -> Result<Plan, ApiError> {
    let MoveArgs {
        book,
        state,
        home,
        session,
        to,
        raw_args,
        mine,
        check_gate,
        refuse_other_org,
    } = input;
    let Some(raw_session) = session.strip_prefix(SESSION_PREFIX) else {
        return Err(bad_why("That isn't a Codex session id.", "bad_value"));
    };
    if to != ACTIVE && !notchling_engine::accounts::ids::is_hex_id(to, "acct-") {
        return Err(bad_why(
            "Use an account id or active for a Codex session.",
            "bad_value",
        ));
    }
    let sessions = book.codex_sessions();
    let agent: &Agent = sessions
        .iter()
        .find(|a| a.id == session)
        .ok_or_else(|| bad_why("No session here has that id.", "no_agent"))?;
    let Some(state) = state else {
        return Err(bad_why("No account here has that id.", "no_account"));
    };
    let recorded = book
        .codex_session_account(raw_session)
        .map_err(|_| bad_why(chat::codex_account_unavailable(), "unavailable"))?;
    let dest_raw = if to == ACTIVE {
        state.active_id.as_deref()
    } else {
        let Some(found) = state
            .accounts
            .iter()
            .find(|a| book.id(ProviderId::CODEX, &a.id).as_deref() == Some(to))
        else {
            return Err(bad_why("No account here has that id.", "no_account"));
        };
        Some(found.id.as_str())
    };
    let from_raw = recorded.as_deref().or(state.active_id.as_deref());

    if book.closed() {
        return Err(unknown_owner());
    }
    let is_saved = |raw: &str| state.accounts.iter().any(|a| a.id == raw);
    let mut orgs = vec![book.folder_org(&agent.cwd)];
    let from_removed = recorded.as_deref().is_some_and(|raw| !is_saved(raw));
    let from_org = match from_raw.filter(|raw| is_saved(raw)) {
        Some(raw) => Some(owner_of(book, raw).ok_or_else(unknown_owner)?),
        None => book.codex_session_org(raw_session),
    };
    let dest_org = match dest_raw {
        Some(raw) => Some(owner_of(book, raw).ok_or_else(unknown_owner)?),
        None => None,
    };
    if dest_raw.is_some() {
        let owners = Owners {
            session: from_org.as_deref(),
            target: dest_org.as_deref(),
            following_active: to == ACTIVE,
            account_gone: from_removed,
        };
        owners.check().map_err(|refusal| match refusal {
            OwnerRefusal::Unknown => unknown_owner(),
            OwnerRefusal::Other => refuse_other_org(),
        })?;
    }
    orgs.extend(from_org);
    orgs.extend(dest_org);
    if !orgs.iter().all(|org| org == mine) {
        return Err(refuse_other_org());
    }

    check_gate()?;

    if to != ACTIVE && !book.codex_move_supported() {
        return Err(bad_why(chat::codex_move_unsupported(), "unsupported"));
    }
    if to == ACTIVE && recorded.is_none() {
        return Err(bad_why(
            "That session already follows the active account.",
            "already_set",
        ));
    }
    if to != ACTIVE && recorded.as_deref() == dest_raw {
        return Err(bad_why(
            "That session already uses that account.",
            "already_set",
        ));
    }
    if let Some(why) = book.codex_session_busy(raw_session) {
        return match why.as_str() {
            ACCOUNT_MOVING_BUSY => Err(bad_why(chat::codex_move_running(), "turn_running")),
            _ => Err(bad_why(chat::codex_open_elsewhere(), "open_elsewhere")),
        };
    }
    if to != ACTIVE {
        if let Some(raw) = dest_raw {
            if let Some(issue) = book.codex_account_issue(raw) {
                return match issue.as_str() {
                    "removed" => Err(bad_why(chat::codex_account_removed(), "no_account")),
                    "signed_out" => Err(forbidden(chat::codex_account_signed_out(), "signed_out")),
                    _ => Err(bad_why(chat::codex_account_unavailable(), "unavailable")),
                };
            }
        }
    }

    let gone = || {
        let shown = chat::codex_removed_account();
        (REMOVED.to_string(), shown.to_string())
    };
    let (from_id, from_shown) = match from_raw.filter(|raw| is_saved(raw)) {
        Some(raw) => account_view(book, state, raw),
        None => from_removed.then(gone),
    }
    .unwrap_or_else(|| (ACTIVE.to_string(), ACTIVE.to_string()));
    let from_record_id = match recorded.as_deref() {
        Some(_) if from_removed => Some(REMOVED.to_string()),
        Some(raw) => book.id(ProviderId::CODEX, raw),
        None => None,
    };
    let (to_id, to_shown) = if to == ACTIVE {
        let shown = dest_raw
            .and_then(|raw| account_view(book, state, raw))
            .map(|(_, label)| format!("{ACTIVE} ({label})"))
            .unwrap_or_else(|| ACTIVE.to_string());
        (ACTIVE.to_string(), shown)
    } else {
        let Some(raw) = dest_raw else {
            return Err(bad_why("No account here has that id.", "no_account"));
        };
        let Some((id, label)) = account_view(book, state, raw) else {
            return Err(bad_why(chat::codex_account_unavailable(), "unavailable"));
        };
        (id, label)
    };
    let dest_opaque = dest_raw.and_then(|raw| book.id(ProviderId::CODEX, raw));
    let change = json!({
        "action": "move",
        "tool": "codex",
        "organization": mine,
        "args": raw_args,
        "session": session,
        "from": from_id,
        "fromRecord": from_record_id,
        "to": to_id,
        "account": dest_opaque,
        "apply": {
            "op": ops::SESSION_MOVE,
            "args": {"id": session, "tool": "codex", "account": to_id},
        },
    });
    let facts = json!([
        fact(
            "consent-account-move-codex",
            json!({
                "name": agent.name,
                "folder": tilde(&agent.cwd, home),
                "before": from_shown,
                "account": to_shown,
            }),
        ),
        fact(
            "consent-account",
            json!({"tool": "codex", "account": to_shown, "organization": mine}),
        ),
    ]);
    Ok(Plan {
        target: format!("move:{session}"),
        change,
        facts,
    })
}

pub(crate) fn summary(book: &dyn Book, org: &str, state: Option<&ProviderState>) -> Vec<Value> {
    let Some(state) = state else {
        return Vec::new();
    };
    book.codex_accounts_summary(org, state).unwrap_or_default()
}

pub(crate) fn keep_raw_arg(op: &str, key: &str, out: &Value) -> bool {
    op == ops::SESSION_MOVE
        && ((key == "id")
            || (key == "account" && out.get(key).and_then(Value::as_str) == Some(ACTIVE)))
}
