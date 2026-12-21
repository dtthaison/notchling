use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use super::home::write_atomic;

pub const MIN_SHARE_LEN: usize = 8;
pub const READ_ONLY_DAYS: i64 = 90;
pub const CHANGES_DAYS: i64 = 14;
pub const DAY_MS: i64 = 86_400_000;
pub const WEEK_MS: i64 = 7 * DAY_MS;
pub const THIS_MAC: &str = "this-mac";
pub const MAX_USES_KEPT: usize = 500;
pub const MAX_PENDING: usize = 50;
pub const BOOK_FILE: &str = "secrets.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Owner {
    Personal,
    Bot { organization: String, bot: String },
    Organization { organization: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Initiator {
    Owner,
    Routine,
    Event,
    Agent,
    Bot,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UseRule {
    pub id: String,
    pub entry: String,
    pub organization: String,
    pub bot: String,
    pub connector: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    pub machines: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<i64>,
    pub card: String,
    pub owner_turns_only: bool,
    pub created_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_use_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uses: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tainted_run: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telegram: Option<crate::bots::channels::telegram::Pairing>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareRequest {
    pub id: String,
    pub entry: String,
    pub organization: String,
    pub bot: String,
    pub connector: String,
    pub days: i64,
    pub machines: Vec<String>,
    pub owner_turns_only: bool,
    pub at_ms: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretBook {
    #[serde(default)]
    pub owners: BTreeMap<String, Owner>,
    #[serde(default)]
    pub rules: Vec<UseRule>,
    #[serde(default)]
    pub pending: Vec<ShareRequest>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NoRule,
    Expired,
    OtherBot,
    OtherOrganization,
    OwnerTurnsOnly,
    Machine,
    Tool,
    TooShort,
    UnknownConnector,
    UnknownRequest,
    TooMany,
    Days,
}

impl Refusal {
    pub fn code(self) -> &'static str {
        match self {
            Refusal::NoRule => "secret_no_rule",
            Refusal::Expired => "secret_rule_ended",
            Refusal::OtherBot => "secret_of_other_bot",
            Refusal::OtherOrganization => "secret_of_other_organization",
            Refusal::OwnerTurnsOnly => "secret_owner_turns_only",
            Refusal::Machine => "secret_machine_not_allowed",
            Refusal::Tool => "secret_tool_not_allowed",
            Refusal::TooShort => "secret_too_short",
            Refusal::UnknownConnector => "connector_unknown",
            Refusal::UnknownRequest => "share_request_not_found",
            Refusal::TooMany => "share_requests_full",
            Refusal::Days => "share_days",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UseAsk<'a> {
    pub entry: &'a str,
    pub organization: &'a str,
    pub bot: &'a str,
    pub connector: &'a str,
    pub tool: Option<&'a str>,
    pub machine: &'a str,
    pub initiator: Initiator,
    pub tainted: bool,
    pub now_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UseRow {
    pub rule: String,
    pub organization: String,
    pub bot: String,
    pub connector: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    pub machines: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<i64>,
    pub owner_turns_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_use_ms: Option<i64>,
    pub uses_this_week: usize,
    pub tainted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tainted_run: Option<String>,
}

pub fn book_path(data: &Path) -> PathBuf {
    data.join("bots").join(BOOK_FILE)
}

pub fn default_days(read_only: bool) -> i64 {
    if read_only {
        READ_ONLY_DAYS
    } else {
        CHANGES_DAYS
    }
}

impl SecretBook {
    pub fn load(path: &Path) -> io::Result<SecretBook> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(SecretBook::default()),
            Err(e) => Err(e),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        write_atomic(path, &bytes)
    }

    pub fn owner(&self, entry: &str) -> Owner {
        self.owners.get(entry).cloned().unwrap_or(Owner::Personal)
    }

    pub fn own_for_bot(&mut self, entry: &str, organization: &str, bot: &str) {
        self.owners.insert(
            entry.to_string(),
            Owner::Bot {
                organization: organization.to_string(),
                bot: bot.to_string(),
            },
        );
    }

    pub fn may_share(&self, entry: &str, organization: &str, bot: &str) -> Result<(), Refusal> {
        match self.owner(entry) {
            Owner::Personal => Ok(()),
            Owner::Bot {
                organization: o,
                bot: b,
            } if o == organization && b == bot => Ok(()),
            Owner::Bot { .. } => Err(Refusal::OtherBot),
            Owner::Organization { organization: o } if o == organization => Ok(()),
            Owner::Organization { .. } => Err(Refusal::OtherOrganization),
        }
    }

    pub fn check(&self, ask: &UseAsk) -> Result<&UseRule, Refusal> {
        self.may_share(ask.entry, ask.organization, ask.bot)?;
        let mut found: Option<Refusal> = None;
        for rule in self.rules.iter().filter(|r| {
            r.entry == ask.entry
                && r.organization == ask.organization
                && r.bot == ask.bot
                && r.connector == ask.connector
        }) {
            let refusal = if rule.until_ms.is_some_and(|u| ask.now_ms >= u) {
                Some(Refusal::Expired)
            } else if rule.tool.as_deref().is_some_and(|t| Some(t) != ask.tool) {
                Some(Refusal::Tool)
            } else if !rule.machines.iter().any(|m| m == ask.machine) {
                Some(Refusal::Machine)
            } else if rule.owner_turns_only && (ask.initiator != Initiator::Owner || ask.tainted) {
                Some(Refusal::OwnerTurnsOnly)
            } else {
                None
            };
            match refusal {
                None => return Ok(rule),
                Some(r) => found = found.or(Some(r)),
            }
        }
        Err(found.unwrap_or(Refusal::NoRule))
    }

    pub fn request_share(&mut self, request: ShareRequest) -> Result<(), Refusal> {
        self.may_share(&request.entry, &request.organization, &request.bot)?;
        if request.days < 1 {
            return Err(Refusal::Days);
        }
        if self.pending.len() >= MAX_PENDING {
            return Err(Refusal::TooMany);
        }
        self.pending.retain(|p| {
            !(p.entry == request.entry
                && p.bot == request.bot
                && p.organization == request.organization
                && p.connector == request.connector)
        });
        self.pending.push(request);
        Ok(())
    }

    pub fn allow(
        &mut self,
        request: &str,
        card: &str,
        value_len: usize,
        max_days: i64,
        now_ms: i64,
    ) -> Result<UseRule, Refusal> {
        let pos = self
            .pending
            .iter()
            .position(|p| p.id == request)
            .ok_or(Refusal::UnknownRequest)?;
        let ask = self.pending[pos].clone();
        self.may_share(&ask.entry, &ask.organization, &ask.bot)?;
        if value_len < MIN_SHARE_LEN {
            return Err(Refusal::TooShort);
        }
        let days = ask.days.clamp(1, max_days.max(1));
        let own = matches!(self.owner(&ask.entry), Owner::Bot { .. });
        let rule = UseRule {
            id: format!("rule-{}", ask.id),
            entry: ask.entry.clone(),
            organization: ask.organization.clone(),
            bot: ask.bot.clone(),
            connector: ask.connector.clone(),
            tool: None,
            machines: if ask.machines.is_empty() {
                vec![THIS_MAC.to_string()]
            } else {
                ask.machines.clone()
            },
            until_ms: if own {
                None
            } else {
                Some(now_ms + days * DAY_MS)
            },
            card: card.to_string(),
            owner_turns_only: ask.owner_turns_only,
            created_ms: now_ms,
            last_use_ms: None,
            uses: Vec::new(),
            tainted_run: None,
            telegram: None,
        };
        self.pending.remove(pos);
        self.rules.retain(|r| {
            !(r.entry == rule.entry
                && r.bot == rule.bot
                && r.organization == rule.organization
                && r.connector == rule.connector)
        });
        self.rules.push(rule.clone());
        Ok(rule)
    }

    pub fn revoke(
        &mut self,
        organization: &str,
        bot: &str,
        entry: Option<&str>,
        machine: Option<&str>,
    ) -> Vec<UseRule> {
        let hit = |r: &UseRule| {
            r.organization == organization && r.bot == bot && entry.is_none_or(|e| r.entry == e)
        };
        let mut gone = Vec::new();
        let mut kept = Vec::new();
        for mut rule in std::mem::take(&mut self.rules) {
            if !hit(&rule) {
                kept.push(rule);
                continue;
            }
            match machine {
                Some(m) if rule.machines.iter().any(|x| x == m) && rule.machines.len() > 1 => {
                    rule.machines.retain(|x| x != m);
                    gone.push(UseRule {
                        machines: vec![m.to_string()],
                        ..rule.clone()
                    });
                    kept.push(rule);
                }
                Some(m) if !rule.machines.iter().any(|x| x == m) => kept.push(rule),
                _ => gone.push(rule),
            }
        }
        self.rules = kept;
        gone
    }

    pub fn revoke_entry(&mut self, entry: &str) -> Vec<UseRule> {
        let (gone, kept) = std::mem::take(&mut self.rules)
            .into_iter()
            .partition(|r| r.entry == entry);
        self.rules = kept;
        gone
    }

    pub fn remove_bot(&mut self, organization: &str, bot: &str, keep: bool) -> Vec<String> {
        self.rules
            .retain(|r| !(r.organization == organization && r.bot == bot));
        self.pending
            .retain(|p| !(p.organization == organization && p.bot == bot));
        let owned: Vec<String> = self
            .owners
            .iter()
            .filter(|(_, o)| {
                matches!(o, Owner::Bot { organization: oo, bot: b } if oo == organization && b == bot)
            })
            .map(|(e, _)| e.clone())
            .collect();
        for entry in &owned {
            if keep {
                self.owners.insert(entry.clone(), Owner::Personal);
            } else {
                self.owners.remove(entry);
            }
        }
        if keep {
            Vec::new()
        } else {
            owned
        }
    }

    pub fn record_use(&mut self, rule: &str, now_ms: i64, tainted_run: Option<&str>) -> bool {
        let Some(r) = self.rules.iter_mut().find(|r| r.id == rule) else {
            return false;
        };
        r.last_use_ms = Some(now_ms);
        r.uses.retain(|t| now_ms - *t < WEEK_MS);
        r.uses.push(now_ms);
        if r.uses.len() > MAX_USES_KEPT {
            let cut = r.uses.len() - MAX_USES_KEPT;
            r.uses.drain(..cut);
        }
        if let Some(run) = tainted_run {
            r.tainted_run = Some(run.to_string());
        }
        true
    }

    pub fn uses_of(&self, entry: &str, now_ms: i64) -> Vec<UseRow> {
        self.rules
            .iter()
            .filter(|r| r.entry == entry)
            .map(|r| row(r, now_ms))
            .collect()
    }

    pub fn rules_of(
        &self,
        organization: &str,
        bot: Option<&str>,
        now_ms: i64,
    ) -> Vec<(String, UseRow)> {
        self.rules
            .iter()
            .filter(|r| r.organization == organization && bot.is_none_or(|b| r.bot == b))
            .map(|r| (r.entry.clone(), row(r, now_ms)))
            .collect()
    }

    pub fn owned_by(&self, organization: &str, bot: &str) -> Vec<String> {
        self.owners
            .iter()
            .filter(|(_, o)| {
                matches!(o, Owner::Bot { organization: oo, bot: b } if oo == organization && b == bot)
            })
            .map(|(e, _)| e.clone())
            .collect()
    }

    pub fn ending_soon(&self, now_ms: i64, within_ms: i64) -> Vec<&UseRule> {
        self.rules
            .iter()
            .filter(|r| {
                r.until_ms
                    .is_some_and(|u| u > now_ms && u - now_ms <= within_ms)
            })
            .collect()
    }
}

fn row(r: &UseRule, now_ms: i64) -> UseRow {
    UseRow {
        rule: r.id.clone(),
        organization: r.organization.clone(),
        bot: r.bot.clone(),
        connector: r.connector.clone(),
        tool: r.tool.clone(),
        machines: r.machines.clone(),
        until_ms: r.until_ms,
        owner_turns_only: r.owner_turns_only,
        last_use_ms: r.last_use_ms,
        uses_this_week: r.uses.iter().filter(|t| now_ms - **t < WEEK_MS).count(),
        tainted: r.tainted_run.is_some(),
        tainted_run: r.tainted_run.clone(),
    }
}
