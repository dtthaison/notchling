use crate::delegate_agent_view::name_of;
use notchling_engine::accounts::antigravity::cli_usage::RefreshError;
use notchling_engine::accounts::antigravity::scoped_home::{self, Proc};
use notchling_engine::accounts::antigravity::store::delegate::{Holder, Staged};
use notchling_engine::accounts::antigravity::AntigravityStore;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::pool::{self, PoolAccount};
use notchling_engine::tools::codex::process::start_of;
use notchling_local_api::{ApiError, ErrorCode};
use notchling_locale::delegate as words;
use serde_json::{json, Value};

#[derive(Debug, PartialEq)]
pub(crate) enum Pick {
    Active(String),
    Inactive(String),
}

fn refused(code: &str, message: &str) -> Value {
    json!({"refused": {"code": code, "message": message, "ask": ""}})
}

pub(crate) trait AgyClaims: Send + Sync {
    fn claim(&self, id: &str, holder: Holder) -> Result<Staged, RefreshError>;
    fn release(&self, id: &str, claim: &str) -> Result<Value, RefreshError>;
    fn reading(&self, _id: &str, _claim: &str) -> bool {
        false
    }
    fn claimed(&self) -> Vec<String>;
    fn sweep(&self, now: f64) -> Vec<String>;
}

pub(crate) struct ClaimedLogins(pub(crate) std::sync::Arc<dyn AgyClaims>);

impl pool::HeldLogins for ClaimedLogins {
    fn held(&self) -> Vec<String> {
        self.0.claimed()
    }
}

pub(crate) fn alive(process: &Proc) -> bool {
    scoped_home::running(process)
}

pub(crate) fn holder_of(args: &Value, now: f64, start_of: &dyn Fn(u32) -> Option<u64>) -> Holder {
    let pid = args
        .get("pid")
        .and_then(Value::as_u64)
        .and_then(|p| u32::try_from(p).ok())
        .filter(|p| *p > 0);
    let until = args
        .get("lease")
        .and_then(Value::as_f64)
        .filter(|l| l.is_finite() && *l > 0.0)
        .map(|l| now + l);
    Holder {
        pid,
        start: pid.and_then(start_of),
        until,
    }
}

fn skipped(args: &Value) -> Vec<String> {
    args.get("skip")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

impl AgyClaims for AntigravityStore {
    fn claim(&self, id: &str, holder: Holder) -> Result<Staged, RefreshError> {
        self.delegate_claim_held(id, holder)
    }

    fn release(&self, id: &str, claim: &str) -> Result<Value, RefreshError> {
        self.delegate_release_with(id, claim, &alive)
    }

    fn reading(&self, id: &str, claim: &str) -> bool {
        self.delegate_reading(id, claim, &alive)
    }
    fn claimed(&self) -> Vec<String> {
        self.delegated()
    }

    fn sweep(&self, now: f64) -> Vec<String> {
        self.delegate_sweep(&alive, now)
    }
}

pub(crate) fn pick(
    rows: &[(String, PoolAccount)],
    busy: &[String],
    wanted: Option<&str>,
    model: &str,
    now: f64,
) -> Result<Pick, Value> {
    let wanted = wanted
        .map(str::trim)
        .filter(|w| !w.is_empty() && *w != "auto");
    let seat = |raw: &str, row: &PoolAccount| {
        if row.active {
            Pick::Active(row.label.clone())
        } else {
            Pick::Inactive(raw.to_string())
        }
    };
    if let Some(name) = wanted {
        let Some((raw, row)) = rows.iter().find(|(raw, row)| {
            raw == name || row.id == name || row.label.eq_ignore_ascii_case(name)
        }) else {
            return Err(refused("unknown_account", &words::agy_unknown(name)));
        };
        if row.off {
            return Err(refused("account_off", &words::agy_off(&row.label)));
        }
        if row.signed_out {
            return Err(refused("signed_out", &words::agy_signed_out(&row.label)));
        }
        if busy.contains(raw) {
            return Err(store_refusal(RefreshError::Busy));
        }
        return Ok(seat(raw, row));
    }
    let free: Vec<&(String, PoolAccount)> =
        rows.iter().filter(|(raw, _)| !busy.contains(raw)).collect();
    let reachable: Vec<PoolAccount> = free
        .iter()
        .map(|(_, row)| PoolAccount {
            reachable: !row.signed_out && !row.off,
            ..row.clone()
        })
        .collect();
    let ranking = pool::rank(Tool::Agy, model, &reachable, None, true, now);
    let Some(best) = ranking.best else {
        return Err(refused("limit_reached", words::agy_no_room()));
    };
    free.iter()
        .find(|(_, row)| row.id == best.id)
        .map(|(raw, row)| seat(raw, row))
        .ok_or_else(|| refused("unknown_account", words::agy_gone()))
}

pub(crate) fn store_refusal(error: RefreshError) -> Value {
    let message = match error {
        RefreshError::Active => words::agy_active(),
        RefreshError::InUse => words::agy_in_use(),
        RefreshError::Busy => words::agy_busy(),
        RefreshError::NotIsolated => words::agy_not_isolated(),
        RefreshError::SignIn => words::agy_sign_in(),
        RefreshError::NoAgy => words::agy_no_agy(),
        _ => words::agy_not_prepared(),
    };
    refused(error.code(), message)
}

pub(crate) fn account(
    claims: Option<&dyn AgyClaims>,
    rows: &[(String, PoolAccount)],
    args: &Value,
    now: f64,
) -> Result<Value, ApiError> {
    let wanted = args.get("account").and_then(Value::as_str);
    let model = args.get("model").and_then(Value::as_str).unwrap_or("");
    if let Some(claims) = claims {
        claims.sweep(now);
    }
    let busy = claims.map(|c| c.claimed()).unwrap_or_default();
    let skip = skipped(args);
    let rows: Vec<(String, PoolAccount)> = rows
        .iter()
        .filter(|(raw, row)| {
            !skip
                .iter()
                .any(|s| s == raw || *s == row.id || row.label.eq_ignore_ascii_case(s))
        })
        .cloned()
        .collect();
    let raw = match pick(&rows, &busy, wanted, model, now) {
        Ok(Pick::Active(email)) => {
            let active = rows.iter().find(|(_, row)| row.active);
            let id = active.map(|(_, row)| row.id.as_str());
            return Ok(json!({"active": true, "id": id, "email": email}));
        }
        Ok(Pick::Inactive(raw)) => raw,
        Err(refusal) => return Ok(refusal),
    };
    let Some(claims) = claims else {
        return Ok(store_refusal(RefreshError::Failed));
    };
    match claims.claim(&raw, holder_of(args, now, &start_of)) {
        Ok(staged) => Ok(json!({
            "active": false,
            "program": staged.program,
            "id": staged.id,
            "email": staged.email,
            "home": staged.home.to_string_lossy(),
            "claim": staged.claim,
        })),
        Err(error) => Ok(store_refusal(error)),
    }
}

pub(crate) fn account_for_agent(
    claims: Option<&dyn AgyClaims>,
    rows: &[(String, PoolAccount)],
    args: &Value,
    now: f64,
) -> Result<Value, ApiError> {
    let on: Vec<&(String, PoolAccount)> = rows.iter().filter(|(_, row)| !row.off).collect();
    let mut args = args.clone();
    let wanted = args
        .get("account")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|w| !w.is_empty() && *w != "auto")
        .map(str::to_string);
    if let Some(name) = wanted {
        let found = on.iter().find(|(raw, row)| {
            *raw == name || row.id == name || row.label.eq_ignore_ascii_case(&name)
        });
        match found {
            Some((_, row)) => args["account"] = json!(row.id),
            None => return Ok(refused("unknown_account", &words::agy_unknown(&name))),
        }
    }
    let shown: Vec<(String, PoolAccount)> = on
        .into_iter()
        .map(|(raw, row)| {
            let row = PoolAccount {
                label: name_of(&row.id, &row.label),
                ..row.clone()
            };
            (raw.clone(), row)
        })
        .collect();
    let active = shown.iter().find(|(_, row)| row.active);
    if let (Some((_, active)), true) = (active, args.get("skip").is_some()) {
        let skip: Vec<String> = skipped(&args)
            .into_iter()
            .map(|s| {
                if s == active.label {
                    active.id.clone()
                } else {
                    s
                }
            })
            .collect();
        args["skip"] = json!(skip);
    }
    let mut reply = account(claims, &shown, &args, now)?;
    let picked = if reply["active"] == true {
        active
    } else {
        shown.iter().find(|(raw, _)| reply["id"] == json!(raw))
    };
    if let Some((_, row)) = picked {
        reply["id"] = json!(row.id);
        reply["email"] = json!(row.label);
    }
    Ok(reply)
}

pub(crate) fn done(
    claims: Option<&dyn AgyClaims>,
    args: &Value,
    now: f64,
) -> Result<Value, ApiError> {
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    let (Some(id), Some(claim)) = (text("id"), text("claim")) else {
        return Err(ApiError::bad_request("id and claim are needed."));
    };
    let Some(claims) = claims else {
        return Err(ApiError::internal("no antigravity store"));
    };
    if args["reading"] == true {
        return Ok(json!({"ok": claims.reading(id, claim)}));
    }
    let result = claims.release(id, claim);
    claims.sweep(now);
    match result {
        Ok(report) => Ok(json!({"ok": true, "trace": report})),
        Err(RefreshError::InUse) => Err(ApiError::new(ErrorCode::Forbidden, words::agy_in_use())),
        Err(error) => Ok(json!({"ok": false, "code": error.code()})),
    }
}

#[cfg(test)]
#[path = "agy_ops_tests.rs"]
pub(crate) mod tests;
