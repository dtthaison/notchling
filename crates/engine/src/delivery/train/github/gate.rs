use super::super::host::{HostError, GONE};
use super::{sha_ok, Api};
use crate::delivery::config::Config;
use crate::github::{timestamp, Error};
use serde_json::Value;
use std::collections::BTreeMap;

pub const GATE: &str = "delivery-gate";
const GATE_PAGES: u32 = 2;
const RULES: [(&str, &str); 3] = [
    (".notchling", "delivery.json"),
    ("tools/guard", "zones.json"),
    ("tools/guard", "guard"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    NoGateApp,
    NoVerdict,
    Unreadable,
    NotPassed,
    OtherPull,
    Stale,
}

impl Why {
    pub fn as_str(&self) -> &'static str {
        match self {
            Why::NoGateApp => "gate_app_not_set",
            Why::NoVerdict => "gate_verdict_missing",
            Why::Unreadable => "gate_verdict_unreadable",
            Why::NotPassed => "gate_verdict_not_passed",
            Why::OtherPull => "gate_verdict_for_another_pull",
            Why::Stale => "gate_rules_changed",
        }
    }
}

pub(super) struct Gate {
    pub t0: bool,
    pub t1: bool,
    pub at: u64,
}

type Fingerprint = Vec<Option<String>>;

pub(super) struct Rules<'a> {
    main: &'a str,
    at_main: Option<Fingerprint>,
}

impl<'a> Rules<'a> {
    pub(super) fn new(main: &'a str) -> Rules<'a> {
        Rules {
            main,
            at_main: None,
        }
    }

    pub(super) fn main(&self) -> &str {
        self.main
    }

    fn stale(&mut self, api: &Api<'_>, judged: &str) -> Result<Option<Why>, HostError> {
        if judged == self.main {
            return Ok(None);
        }
        let at_main = match self.at_main.take() {
            Some(found) => found,
            None => {
                fingerprint(api, self.main)?.ok_or_else(|| HostError::Unavailable(GONE.into()))?
            }
        };
        let at_judged = fingerprint(api, judged);
        let at_main = self.at_main.insert(at_main);
        Ok(match at_judged? {
            None => Some(Why::Unreadable),
            Some(rules) if rules == *at_main => None,
            Some(_) => Some(Why::Stale),
        })
    }
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn exists(api: &Api<'_>, commit: &str) -> Result<bool, HostError> {
    match api.get(&format!("/git/commits/{commit}")) {
        Ok(found) => Ok(text(&found, "sha") == commit),
        Err(Error::NotFound) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn fingerprint(api: &Api<'_>, commit: &str) -> Result<Option<Fingerprint>, HostError> {
    let mut listed: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    let mut known = false;
    let mut out = Vec::new();
    for (folder, name) in RULES {
        if !listed.contains_key(folder) {
            let rows = match api.get(&format!("/contents/{folder}?ref={commit}")) {
                Ok(Value::Array(rows)) => rows,
                Ok(_) => {
                    return Err(HostError::Unavailable(
                        "GitHub's folder listing is unreadable".into(),
                    ))
                }
                Err(Error::NotFound) => {
                    if !known && !exists(api, commit)? {
                        return Ok(None);
                    }
                    Vec::new()
                }
                Err(error) => return Err(error.into()),
            };
            known = true;
            listed.insert(folder, rows);
        }
        let row = listed
            .get(folder)
            .and_then(|rows| rows.iter().find(|row| text(row, "name") == name));
        let sha = match row.map(|row| text(row, "sha")) {
            None => None,
            Some("") => {
                return Err(HostError::Unavailable(
                    "GitHub's folder listing has no object id".into(),
                ))
            }
            Some(sha) => Some(sha.to_string()),
        };
        out.push(sha);
    }
    Ok(Some(out))
}

pub fn gate_app(config: &Config) -> Option<u64> {
    let id: u64 = config.delivery_app_id.as_deref()?.trim().parse().ok()?;
    (id > 0).then_some(id)
}

pub fn verifier_app(config: &Config) -> Option<u64> {
    let id: u64 = config.verifier_app_id.as_deref()?.trim().parse().ok()?;
    (id > 0).then_some(id)
}

fn bound(external_id: &str) -> Option<(u64, &str, &str)> {
    let mut parts = external_id.splitn(3, ':');
    let number: u64 = parts.next()?.parse().ok()?;
    let rules = parts.next()?;
    let branch = parts.next()?;
    let ok = number > 0 && sha_ok(rules).is_ok() && !branch.is_empty();
    ok.then_some((number, rules, branch))
}

fn latest<'v>(
    rows: &'v [Value],
    app: u64,
    number: u64,
    branch: &str,
) -> Result<(Option<&'v Value>, bool), Why> {
    let mut top: Option<(u64, &Value)> = None;
    let mut others = false;
    for row in rows {
        let ours = text(row, "name") == GATE && row["app"]["id"].as_u64() == Some(app);
        if !ours {
            continue;
        }
        let other = bound(text(row, "external_id"))
            .is_some_and(|(judged, _, base)| judged != number || base != branch);
        if other {
            others = true;
            continue;
        }
        let id = row["id"].as_u64().ok_or(Why::Unreadable)?;
        if top.is_none_or(|(best, _)| id > best) {
            top = Some((id, row));
        }
    }
    Ok((top.map(|(_, row)| row), others))
}

pub(super) fn gate(
    api: &Api<'_>,
    config: &Config,
    rules: &mut Rules<'_>,
    number: u64,
    head: &str,
) -> Result<Result<Gate, Why>, HostError> {
    let Some(app) = gate_app(config) else {
        return Ok(Err(Why::NoGateApp));
    };
    let tail = format!("/commits/{head}/check-runs?check_name={GATE}&filter=all");
    let rows = api.pages_all(&tail, Some("check_runs"), GATE_PAGES)?;
    let row = match latest(&rows, app, number, &config.branch) {
        Ok((Some(row), _)) => row,
        Ok((None, true)) => return Ok(Err(Why::OtherPull)),
        Ok((None, false)) => return Ok(Err(Why::NoVerdict)),
        Err(why) => return Ok(Err(why)),
    };
    if text(row, "status") != "completed" {
        return Ok(Err(Why::NoVerdict));
    }
    let Ok(at) = timestamp(text(row, "completed_at")) else {
        return Ok(Err(Why::Unreadable));
    };
    if text(row, "head_sha") != head {
        return Ok(Err(Why::Unreadable));
    }
    if text(row, "conclusion") != "success" {
        return Ok(Err(Why::NotPassed));
    }
    let Some((judged, judged_rules, judged_base)) = bound(text(row, "external_id")) else {
        return Ok(Err(Why::Unreadable));
    };
    if judged != number || judged_base != config.branch {
        return Ok(Err(Why::OtherPull));
    }
    if let Some(why) = rules.stale(api, judged_rules)? {
        return Ok(Err(why));
    }
    Ok(Ok(Gate {
        t0: text(&row["output"], "title").starts_with("T0"),
        t1: text(&row["output"], "title").starts_with("T1"),
        at,
    }))
}
