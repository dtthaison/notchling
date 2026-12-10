use notchling_engine::accounts::antigravity::cli_usage::RefreshError;
use notchling_engine::accounts::antigravity::AntigravityStore;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::pool::{self, PoolAccount};
use notchling_local_api::ApiError;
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

pub(crate) fn pick(
    rows: &[(String, PoolAccount)],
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
        return Ok(seat(raw, row));
    }
    let reachable: Vec<PoolAccount> = rows
        .iter()
        .map(|(_, row)| PoolAccount {
            reachable: !row.signed_out,
            ..row.clone()
        })
        .collect();
    let ranking = pool::rank(Tool::Agy, model, &reachable, None, true, now);
    let Some(best) = ranking.best else {
        return Err(refused("limit_reached", words::agy_no_room()));
    };
    rows.iter()
        .find(|(_, row)| row.id == best.id)
        .map(|(raw, row)| seat(raw, row))
        .ok_or_else(|| refused("unknown_account", words::agy_gone()))
}

fn store_refusal(error: RefreshError) -> Value {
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
    store: Option<&AntigravityStore>,
    rows: &[(String, PoolAccount)],
    args: &Value,
    now: f64,
) -> Result<Value, ApiError> {
    let wanted = args.get("account").and_then(Value::as_str);
    let model = args.get("model").and_then(Value::as_str).unwrap_or("");
    let raw = match pick(rows, wanted, model, now) {
        Ok(Pick::Active(email)) => return Ok(json!({"active": true, "email": email})),
        Ok(Pick::Inactive(raw)) => raw,
        Err(refusal) => return Ok(refusal),
    };
    let Some(store) = store else {
        return Ok(store_refusal(RefreshError::Failed));
    };
    match store.delegate_claim(&raw) {
        Ok(staged) => Ok(json!({
            "active": false,
            "id": staged.id,
            "email": staged.email,
            "home": staged.home.to_string_lossy(),
        })),
        Err(error) => Ok(store_refusal(error)),
    }
}

pub(crate) fn done(store: Option<&AntigravityStore>, args: &Value) -> Result<Value, ApiError> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad_request("id is missing."))?;
    let Some(store) = store else {
        return Err(ApiError::internal("no antigravity store"));
    };
    match store.delegate_release(id) {
        Ok(report) => Ok(json!({"ok": true, "trace": report})),
        Err(error) => Ok(json!({"ok": false, "code": error.code()})),
    }
}

#[cfg(test)]
#[path = "delegate_agy_ops_tests.rs"]
mod tests;
