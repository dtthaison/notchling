use super::options::Tool;
use super::pool::{self, Asker, Caps, PoolAccount};
use crate::settings::keys::DELEGATE_CLAUDE_ACCOUNTS;
use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const AUTO: &str = "auto";

pub fn auto_args(tool: &str) -> Vec<String> {
    if Tool::from_name(tool) == Some(Tool::Claude) {
        vec!["--account".to_string(), AUTO.to_string()]
    } else {
        Vec::new()
    }
}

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
    Busy { more: bool },
    Off(Account),
    Unknown(String),
    SignedOut(Account),
    NoRoomForBots(Account),
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::NoneOn | Refusal::NoneOnMore | Refusal::Off(_) => "switch_off",
            Refusal::AllOut { .. } | Refusal::Busy { .. } | Refusal::NoRoomForBots(_) => {
                "limit_reached"
            }
            Refusal::Unknown(_) => "unknown_account",
            Refusal::SignedOut(_) => "signed_out",
        }
    }

    pub fn ask(&self) -> String {
        match self {
            Refusal::NoneOn | Refusal::NoneOnMore | Refusal::Unknown(_) => {
                crate::words::delegate::claude_none_on_ask().to_string()
            }
            Refusal::AllOut { .. } | Refusal::Busy { .. } | Refusal::NoRoomForBots(_) => {
                crate::words::delegate::claude_all_out_ask().to_string()
            }
            Refusal::Off(a) => crate::words::delegate::claude_account_ask(&a.email),
            Refusal::SignedOut(a) => {
                crate::words::delegate::claude_account_signed_out_ask(&a.email)
            }
        }
    }

    pub fn ask_by_choice(&self) -> String {
        match self {
            Refusal::Busy { .. } => crate::words::delegate::choice_busy_ask().to_string(),
            Refusal::NoRoomForBots(_) => {
                crate::words::delegate::choice_bot_no_room_ask().to_string()
            }
            _ => self.ask(),
        }
    }

    pub fn message_by_choice(&self) -> String {
        match self {
            Refusal::NoRoomForBots(a) => crate::words::delegate::choice_bot_no_room(&a.email),
            _ => self.message(),
        }
    }

    pub fn message(&self) -> String {
        match self {
            Refusal::NoneOn => crate::words::delegate::claude_none_on().to_string(),
            Refusal::NoneOnMore => format!(
                "{} {}",
                crate::words::delegate::claude_none_on(),
                crate::words::delegate::claude_more()
            ),
            Refusal::AllOut { earliest, more } => {
                let base = match earliest {
                    Some(at) => {
                        crate::words::delegate::claude_all_out_at(&crate::limits::text::clock(
                            *at,
                            crate::transcript::util::now_secs(),
                            crate::limits::text::Zone::LOCAL,
                        ))
                    }
                    None => crate::words::delegate::claude_all_out().to_string(),
                };
                if *more {
                    format!("{base} {}", crate::words::delegate::claude_more())
                } else {
                    base
                }
            }
            Refusal::Busy { more } => {
                let base = crate::words::delegate::pool_all_busy().to_string();
                if *more {
                    format!("{base} {}", crate::words::delegate::claude_more())
                } else {
                    base
                }
            }
            Refusal::Off(a) => crate::words::delegate::claude_account_off(&a.email),
            Refusal::Unknown(name) => crate::words::delegate::claude_account_unknown(name),
            Refusal::SignedOut(a) => crate::words::delegate::claude_account_signed_out(&a.email),
            Refusal::NoRoomForBots(a) => crate::words::delegate::claude_account_bots_full(
                &a.email,
                &Caps::BOTS.session.to_string(),
                &Caps::BOTS.week.to_string(),
            ),
        }
    }
}

pub fn enabled(file: Option<&Path>) -> Vec<String> {
    enabled_in(file, DELEGATE_CLAUDE_ACCOUNTS)
}

pub fn enabled_in(file: Option<&Path>, key: &str) -> Vec<String> {
    file.and_then(|file| Settings::open(file).ok())
        .and_then(|store| store.get(key))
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

pub fn in_settings_order<T>(
    mut rows: Vec<T>,
    enabled: &[String],
    id_of: impl Fn(&T) -> &str,
) -> Vec<T> {
    rows.sort_by_key(|row| {
        let at = enabled.iter().position(|id| id == id_of(row));
        at.unwrap_or(enabled.len())
    });
    rows
}

fn seat_of(account: &Account, pool: &[PoolAccount]) -> PoolAccount {
    pool.iter()
        .find(|seat| seat.id == account.id)
        .cloned()
        .map_or_else(
            || PoolAccount {
                id: account.id.clone(),
                label: account.email.clone(),
                reachable: true,
                session: account.used,
                ..PoolAccount::default()
            },
            |seat| PoolAccount {
                reachable: true,
                ..seat
            },
        )
}

pub fn pick(
    request: &Request,
    accounts: &[Account],
    enabled: &[String],
    caller: Option<&str>,
    out: &[(String, Option<f64>)],
) -> Result<Account, Refusal> {
    let asker = Asker {
        caller,
        model: "",
        caps: Caps::OWN,
    };
    pick_in(request, accounts, enabled, asker, out, &[], now_secs()).map(|(account, _)| account)
}

fn now_secs() -> f64 {
    crate::transcript::util::now_secs()
}

pub type Ranker<'a> = &'a dyn Fn(&[PoolAccount], Asker<'_>) -> pool::Ranking;

pub fn pick_in(
    request: &Request,
    accounts: &[Account],
    enabled: &[String],
    asker: Asker<'_>,
    out: &[(String, Option<f64>)],
    pool: &[PoolAccount],
    now: f64,
) -> Result<(Account, String), Refusal> {
    let known = (accounts, enabled, out, pool);
    pick_by(request, known, asker, None, now)
}

type Known<'a> = (
    &'a [Account],
    &'a [String],
    &'a [(String, Option<f64>)],
    &'a [PoolAccount],
);

pub fn pick_by(
    request: &Request,
    (accounts, enabled, out, pool): Known<'_>,
    asker: Asker<'_>,
    ranker: Option<Ranker<'_>>,
    now: f64,
) -> Result<(Account, String), Refusal> {
    let rank = |seats: &[PoolAccount]| match ranker {
        Some(rank) => rank(seats, asker),
        None => pool::rank_main_last(Tool::Claude, seats, asker, now),
    };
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
            let seat = seat_of(account, pool);
            if asker.caps.strict {
                if seat.signed_out || seat.login_failed {
                    return Err(Refusal::SignedOut(account.clone()));
                }
                let alone = std::slice::from_ref(&seat);
                let ranking = rank(alone);
                if is_out(&account.id) || ranking.best.is_none() {
                    return Err(Refusal::NoRoomForBots(account.clone()));
                }
            }
            Ok((account.clone(), seat.usage_text(Tool::Claude, asker.model)))
        }
        Request::Auto => {
            let turned_on = |a: &&Account| enabled.contains(&a.id) && !a.needs_login;
            let on: Vec<&Account> =
                in_settings_order(accounts.iter().filter(turned_on).collect(), enabled, |a| {
                    a.id.as_str()
                });
            let more = accounts
                .iter()
                .any(|a| !enabled.contains(&a.id) && !a.needs_login && !is_out(&a.id));
            let earliest = || {
                on.iter()
                    .filter_map(|a| {
                        out.iter()
                            .find(|(held, _)| *held == a.id)
                            .and_then(|(_, at)| *at)
                    })
                    .min_by(f64::total_cmp)
            };
            if on.is_empty() {
                return Err(if more {
                    Refusal::NoneOnMore
                } else {
                    Refusal::NoneOn
                });
            }
            let ready: Vec<&Account> = on.iter().filter(|a| !is_out(&a.id)).copied().collect();
            if ready.is_empty() {
                return Err(Refusal::AllOut {
                    earliest: earliest(),
                    more,
                });
            }
            let seats: Vec<PoolAccount> =
                ready.iter().map(|account| seat_of(account, pool)).collect();
            let ranking = rank(&seats);
            match ranking.best {
                Some(best) => {
                    let account = ready
                        .iter()
                        .find(|account| account.id == best.id)
                        .map(|account| (*account).clone())
                        .ok_or(Refusal::Busy { more })?;
                    Ok((account, best.reason))
                }
                None if ranking.capped => Err(Refusal::Busy { more }),
                None => {
                    let earliest = seats
                        .iter()
                        .all(|seat| seat.login_failed)
                        .then(earliest)
                        .flatten();
                    let signed_out = if asker.caps.strict {
                        on.iter().all(|account| seat_of(account, pool).login_failed)
                    } else {
                        earliest.is_none()
                    };
                    match seats.iter().position(|seat| seat.login_failed) {
                        Some(at) if signed_out => Err(Refusal::SignedOut(ready[at].clone())),
                        _ => {
                            let next = ranking.next_reset.filter(|_| ranker.is_some());
                            let earliest = earliest.or(next);
                            Err(Refusal::AllOut { earliest, more })
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "claude_account_tests.rs"]
mod tests;
