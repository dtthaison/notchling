use super::budgets::{self, Budgets};
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const RESULTS: &str = "perf/results.json";
pub const DETAIL: &str = "perf/results.json.detail.json";

pub fn results_path(data_dir: &Path) -> PathBuf {
    data_dir.join(RESULTS)
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn modified_ms(path: &Path) -> Option<u64> {
    std::fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis() as u64)
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

pub fn evaluate(results: &Value, limits: &Budgets) -> Value {
    let (mut over, mut ok, mut skipped) = (Vec::new(), Vec::new(), Vec::new());
    for (name, limit) in limits {
        match results.get(name).and_then(Value::as_f64) {
            None => skipped.push(json!({"name": name, "why": "not_run"})),
            Some(measured) => {
                let row = json!({"name": name, "limit": limit, "measured": round2(measured)});
                if measured > *limit {
                    over.push(row)
                } else {
                    ok.push(row)
                }
            }
        }
    }
    json!({"over": over, "ok": ok, "skipped": skipped})
}

pub fn check(data_dir: &Path, now_ms: u64, args: &Value) -> Result<Value, ApiError> {
    let limits = match args["budgets"].as_str() {
        Some(text) => budgets::parse(text).map_err(ApiError::bad_request)?,
        None => budgets::built_in(),
    };
    let given = match args.get("results") {
        None | Some(Value::Null) => None,
        Some(v) if v.is_object() => Some(v.clone()),
        Some(_) => return Err(ApiError::bad_request("results is not a JSON object")),
    };
    let path = results_path(data_dir);
    let (results, age) = match given {
        Some(results) => (Some(results), Some(0)),
        None => (
            read_json(&path),
            modified_ms(&path).map(|at| now_ms.saturating_sub(at) / 1000),
        ),
    };
    let Some(results) = results else {
        return Ok(json!({"found": false, "check": evaluate(&json!({}), &limits)}));
    };
    let detail = read_json(&data_dir.join(DETAIL));
    let leveled = detail.as_ref().and_then(|d| d["soak"]["leveled"].as_bool());
    let mut report = json!({
        "found": true,
        "results": results,
        "check": evaluate(&results, &limits),
    });
    if let Some(age) = age {
        report["ageSecs"] = json!(age);
    }
    if let Some(leveled) = leveled {
        report["leveled"] = json!(leveled);
    }
    if let Some(detail) = detail {
        report["detail"] = detail;
    }
    Ok(report)
}

pub fn failed(report: &Value) -> bool {
    report["found"].as_bool() == Some(true)
        && (budgets::is_over(&report["check"]) || report["leveled"].as_bool() == Some(false))
}
