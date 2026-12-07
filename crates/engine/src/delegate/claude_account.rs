use crate::settings::keys::DELEGATE_CLAUDE_ACCOUNTS;
use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const AUTO: &str = "auto";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub email: String,
    pub used: Option<f64>,
    pub needs_login: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Auto,
    Named(String),
}

impl Request {
    pub fn parse(raw: Option<&str>) -> Request {
        match raw.map(str::trim).filter(|r| !r.is_empty()) {
            None => Request::Auto,
            Some(r) if r.eq_ignore_ascii_case(AUTO) => Request::Auto,
            Some(r) => Request::Named(r.to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    NoneOn,
    NoneOnMore,
    AllOut { earliest: Option<f64>, more: bool },
    Off(Account),
    Unknown(String),
    SignedOut(Account),
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::NoneOn | Refusal::NoneOnMore | Refusal::Off(_) => "switch_off",
            Refusal::AllOut { .. } => "limit_reached",
            Refusal::Unknown(_) => "unknown_account",
            Refusal::SignedOut(_) => "signed_out",
        }
    }

    pub fn ask(&self) -> String {
        match self {
            Refusal::NoneOn | Refusal::NoneOnMore | Refusal::Unknown(_) => {
                notchling_locale::delegate::claude_none_on_ask().to_string()
            }
            Refusal::AllOut { .. } => notchling_locale::delegate::claude_all_out_ask().to_string(),
            Refusal::Off(a) => notchling_locale::delegate::claude_account_ask(&a.email),
            Refusal::SignedOut(a) => {
                notchling_locale::delegate::claude_account_signed_out_ask(&a.email)
            }
        }
    }

    pub fn message(&self) -> String {
        match self {
            Refusal::NoneOn => notchling_locale::delegate::claude_none_on().to_string(),
            Refusal::NoneOnMore => format!(
                "{} {}",
                notchling_locale::delegate::claude_none_on(),
                notchling_locale::delegate::claude_more()
            ),
            Refusal::AllOut { earliest, more } => {
                let base = match earliest {
                    Some(at) => {
                        notchling_locale::delegate::claude_all_out_at(&crate::limits::text::clock(
                            *at,
                            crate::transcript::util::now_secs(),
                            crate::limits::text::Zone::LOCAL,
                        ))
                    }
                    None => notchling_locale::delegate::claude_all_out().to_string(),
                };
                if *more {
                    format!("{base} {}", notchling_locale::delegate::claude_more())
                } else {
                    base
                }
            }
            Refusal::Off(a) => notchling_locale::delegate::claude_account_off(&a.email),
            Refusal::Unknown(name) => notchling_locale::delegate::claude_account_unknown(name),
            Refusal::SignedOut(a) => {
                notchling_locale::delegate::claude_account_signed_out(&a.email)
            }
        }
    }
}

pub fn enabled(file: Option<&Path>) -> Vec<String> {
    file.and_then(|file| Settings::open(file).ok())
        .and_then(|store| store.get(DELEGATE_CLAUDE_ACCOUNTS))
        .and_then(|value| {
            value.as_array().map(|list| {
                list.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
        })
        .unwrap_or_default()
}

fn find<'a>(accounts: &'a [Account], name: &str) -> Option<&'a Account> {
    accounts
        .iter()
        .find(|a| a.id == name)
        .or_else(|| accounts.iter().find(|a| a.email.eq_ignore_ascii_case(name)))
}

fn rank(a: &Account) -> f64 {
    a.used.unwrap_or(f64::MAX)
}

pub fn pick(
    request: &Request,
    accounts: &[Account],
    enabled: &[String],
    caller: Option<&str>,
    out: &[(String, Option<f64>)],
) -> Result<Account, Refusal> {
    let is_out = |id: &str| out.iter().any(|(held, _)| held == id);
    match request {
        Request::Named(name) => {
            let account = find(accounts, name).ok_or_else(|| Refusal::Unknown(name.clone()))?;
            if !enabled.contains(&account.id) {
                return Err(Refusal::Off(account.clone()));
            }
            if account.needs_login {
                return Err(Refusal::SignedOut(account.clone()));
            }
            Ok(account.clone())
        }
        Request::Auto => {
            let mut on: Vec<(usize, &Account)> = enabled
                .iter()
                .enumerate()
                .filter_map(|(order, id)| {
                    accounts
                        .iter()
                        .find(|a| &a.id == id && !a.needs_login)
                        .map(|a| (order, a))
                })
                .collect();
            let more = accounts
                .iter()
                .any(|a| !enabled.contains(&a.id) && !a.needs_login && !is_out(&a.id));
            if on.is_empty() {
                return Err(if more {
                    Refusal::NoneOnMore
                } else {
                    Refusal::NoneOn
                });
            }
            let ready: Vec<(usize, &Account)> =
                on.iter().filter(|(_, a)| !is_out(&a.id)).copied().collect();
            if ready.is_empty() {
                let earliest = on
                    .iter()
                    .filter_map(|(_, a)| {
                        out.iter()
                            .find(|(held, _)| *held == a.id)
                            .and_then(|(_, at)| *at)
                    })
                    .min_by(f64::total_cmp);
                return Err(Refusal::AllOut { earliest, more });
            }
            on = ready;
            let others: Vec<(usize, &Account)> = on
                .iter()
                .filter(|(_, a)| Some(a.id.as_str()) != caller)
                .copied()
                .collect();
            if !others.is_empty() {
                on = others;
            }
            on.sort_by(|(oa, a), (ob, b)| {
                rank(a)
                    .partial_cmp(&rank(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(oa.cmp(ob))
            });
            Ok(on[0].1.clone())
        }
    }
}

#[cfg(test)]
#[path = "claude_account_tests.rs"]
mod tests;
