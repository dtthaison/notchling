use crate::delegate_claude_ops::SETTINGS_FILE;
use crate::delegate_pool_ops::{account as pool_account, Row};
use crate::{account_ids::AccountIds, switches::SwitchFlag};
use notchling_engine::delegate::claude_account;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::pool::PoolAccount;
use notchling_engine::delegate::quota_switch::{Progress, Report};
use notchling_engine::delegate::record;
use notchling_engine::delegate::record_cache;
use notchling_engine::limits::delegate_quota::DelegateQuota;
use notchling_engine::limits::mode::{LimitConfig, LimitMode, ANTIGRAVITY, CODEX};
use notchling_engine::limits::sources::ProviderSource;
use notchling_engine::providers::ProviderId;
use notchling_engine::settings::keys::{DELEGATE_AGY_ACCOUNTS, DELEGATE_CODEX_ACCOUNTS};
use notchling_local_api::{ApiError, ErrorCode};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[path = "../limits/recheck.rs"]
mod recheck;

pub(crate) struct AccountReport {
    pub id: String,
    pub email: String,
    pub active: bool,
    pub off: bool,
    pub reachable: bool,
    pub signed_out: bool,
    pub report: Option<notchling_engine::limits::report::UsageReport>,
}

#[derive(Default)]
pub(crate) struct QuotaOps {
    data_dir: Option<PathBuf>,
    ids: Option<AccountIds>,
    codex_scope: Option<String>,
    pub(crate) codex_store: std::sync::OnceLock<Arc<notchling_engine::accounts::codex::CodexStore>>,
    sources: Mutex<Vec<(Tool, Arc<ProviderQuota>)>>,
}

struct ProviderQuota {
    source: Arc<dyn ProviderSource>,
    quota: Arc<DelegateQuota>,
}

impl QuotaOps {
    pub fn open(data_dir: PathBuf, codex_home: &Path) -> Self {
        Self {
            ids: Some(AccountIds::in_dir(&data_dir.join("daemon"))),
            codex_scope: Some(codex_scope(codex_home)),
            data_dir: Some(data_dir),
            ..Self::default()
        }
    }

    pub fn register(
        &self,
        tool: Tool,
        source: Arc<dyn ProviderSource>,
    ) -> (Arc<DelegateQuota>, Option<PathBuf>) {
        let quota = Arc::new(
            self.data_dir
                .as_ref()
                .map_or_else(DelegateQuota::default, |dir| DelegateQuota::open(dir, tool)),
        );
        let mut sources = self.sources.lock().unwrap_or_else(|e| e.into_inner());
        sources.retain(|(registered, _)| *registered != tool);
        sources.push((
            tool,
            Arc::new(ProviderQuota {
                source,
                quota: quota.clone(),
            }),
        ));
        let gate = self
            .data_dir
            .as_ref()
            .map(|dir| dir.join("daemon").join("accounts"));
        (quota, gate)
    }

    fn source(&self, tool: Tool) -> Option<Arc<ProviderQuota>> {
        self.sources
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(registered, _)| *registered == tool)
            .map(|(_, provider)| provider.clone())
    }

    pub(crate) fn record_hit(
        &self,
        tool: Tool,
        report: notchling_engine::delegate::quota_switch::Report,
        now: f64,
    ) {
        if let Some(provider) = self.source(tool) {
            provider.quota.record(tool, report, now);
        }
    }

    pub(crate) fn hits(
        &self,
        tool: Tool,
        now: f64,
    ) -> Vec<notchling_engine::limits::delegate_quota::Entry> {
        self.source(tool)
            .map(|provider| provider.quota.hits(now))
            .unwrap_or_default()
    }

    pub(crate) fn hidden(&self, tool: Tool) -> Vec<String> {
        let allowed = self.allowed(tool);
        let Some(provider) = self.source(tool).filter(|_| !allowed.is_empty()) else {
            return Vec::new();
        };
        provider
            .source
            .accounts()
            .into_iter()
            .filter_map(|info| {
                let id = self.account_ref(tool, &info.id)?;
                let on = allowed.iter().any(|name| *name == info.id || *name == id);
                (!on).then_some(id)
            })
            .collect()
    }

    pub(crate) fn account_ref(&self, tool: Tool, account: &str) -> Option<String> {
        match &self.ids {
            Some(ids) => ids.id(
                match tool {
                    Tool::Codex => CODEX.id,
                    Tool::Agy => ANTIGRAVITY.id,
                    Tool::Claude => ProviderId::CLAUDE_CODE,
                },
                account,
            ),
            None => Some(account.to_owned()),
        }
    }

    fn public_progress(&self, tool: Tool, progress: Progress) -> Progress {
        match progress {
            Progress::Switched { account } => self
                .account_ref(tool, &account)
                .map_or(Progress::Ignored, |account| Progress::Switched { account }),
            Progress::NoRoom { tried } => Progress::NoRoom {
                tried: tried
                    .iter()
                    .filter_map(|account| self.account_ref(tool, account))
                    .collect(),
            },
            progress => progress,
        }
    }

    pub fn pool(
        &self,
        tool: Tool,
        accounts: &SwitchFlag,
        config: &LimitConfig,
        scope: Option<&str>,
        now: f64,
    ) -> Vec<PoolAccount> {
        self.rows(tool, accounts, config, scope, now)
            .into_iter()
            .map(|(_, row)| row)
            .collect()
    }

    fn rows(
        &self,
        tool: Tool,
        accounts: &SwitchFlag,
        config: &LimitConfig,
        scope: Option<&str>,
        now: f64,
    ) -> Vec<(String, PoolAccount)> {
        let mode = config.mode(&match tool {
            Tool::Codex => CODEX,
            Tool::Agy => ANTIGRAVITY,
            Tool::Claude => return Vec::new(),
        });
        let Some(provider) = self
            .scope_matches(tool, scope)
            .then(|| self.source(tool))
            .flatten()
            .filter(|_| accounts.is_on())
        else {
            return Vec::new();
        };
        let active = provider.source.active_id();
        let allowed = self.allowed(tool);
        let live = self.live_jobs(tool, now);
        provider
            .source
            .accounts()
            .into_iter()
            .filter_map(|info| {
                let id = self.account_ref(tool, &info.id)?;
                let off = !allowed.is_empty()
                    && !allowed.iter().any(|name| *name == info.id || *name == id);
                let is_active = active.as_deref() == Some(info.id.as_str());
                let mut report = provider.source.usage_report(&info.id);
                let mut hits = provider.quota.snapshot(info.id.clone(), now).hits;
                let reached = tool == Tool::Codex && provider.source.quota_reached(&info.id);
                if tool == Tool::Codex {
                    if let Some(report) = &mut report {
                        for group in &mut report.groups {
                            group
                                .bars
                                .retain(|bar| bar.resets_at.is_none_or(|at| at > now));
                        }
                        if !reached {
                            hits.retain(|hit| {
                                !notchling_engine::limits::delegate_quota::cleared_by_reading(
                                    tool,
                                    Some(report),
                                    hit,
                                    now,
                                )
                            });
                        }
                    }
                }
                let mine = live.iter().filter(|(who, _)| *who == id);
                let mut account = pool_account(Row {
                    jobs: mine.clone().count() as u32,
                    gemini_jobs: mine.filter(|(_, gemini)| *gemini).count() as u32,
                    id,
                    label: &info.email,
                    active: is_active,
                    reachable: is_active || (mode == LimitMode::NotifyAndSwitch && info.switchable),
                    signed_out: info.needs_login,
                    report: report.as_ref(),
                    hits,
                });
                if reached {
                    account.session = Some(100.0);
                }
                account.off = off;
                Some((info.id, account))
            })
            .collect()
    }

    pub(crate) fn seat_rows(
        &self,
        tool: Tool,
        accounts: &SwitchFlag,
        config: &LimitConfig,
        now: f64,
    ) -> Vec<(String, PoolAccount)> {
        self.rows(tool, accounts, config, None, now)
    }

    pub(crate) fn catalog_file(&self) -> Option<PathBuf> {
        let dir = self.data_dir.as_ref()?;
        Some(dir.join(crate::delegate_claude_ops::CATALOG_FILE))
    }

    pub(crate) fn codex_scope(&self) -> Option<&str> {
        self.codex_scope.as_deref()
    }

    fn scope_matches(&self, tool: Tool, scope: Option<&str>) -> bool {
        tool != Tool::Codex
            || self
                .codex_scope
                .as_ref()
                .is_none_or(|own| scope == Some(own.as_str()))
    }

    pub(crate) fn reports(
        &self,
        tool: Tool,
        config: &LimitConfig,
        scope: Option<&str>,
    ) -> Vec<AccountReport> {
        let mode = config.mode(&match tool {
            Tool::Codex => CODEX,
            Tool::Agy => ANTIGRAVITY,
            Tool::Claude => return Vec::new(),
        });
        let Some(provider) = self
            .scope_matches(tool, scope)
            .then(|| self.source(tool))
            .flatten()
        else {
            return Vec::new();
        };
        let active = provider.source.active_id();
        let allowed = self.allowed(tool);
        provider
            .source
            .accounts()
            .into_iter()
            .map(|info| {
                let is_active = active.as_deref() == Some(info.id.as_str());
                let off = !allowed.is_empty()
                    && !allowed.iter().any(|name| {
                        *name == info.id
                            || self.account_ref(tool, &info.id).as_deref() == Some(name)
                    });
                AccountReport {
                    active: is_active,
                    off,
                    reachable: is_active || (mode == LimitMode::NotifyAndSwitch && info.switchable),
                    report: provider.source.usage_report(&info.id),
                    id: info.id,
                    email: info.email,
                    signed_out: info.needs_login,
                }
            })
            .collect()
    }

    fn allowed(&self, tool: Tool) -> Vec<String> {
        let key = match tool {
            Tool::Codex => DELEGATE_CODEX_ACCOUNTS,
            Tool::Agy => DELEGATE_AGY_ACCOUNTS,
            Tool::Claude => return Vec::new(),
        };
        let file = self.data_dir.as_ref().map(|dir| dir.join(SETTINGS_FILE));
        claude_account::enabled_in(file.as_deref(), key)
    }

    pub(crate) fn live_jobs(&self, tool: Tool, now: f64) -> Vec<(String, bool)> {
        let Some(dir) = &self.data_dir else {
            return Vec::new();
        };
        record_cache::read_now(&dir.join(record::FOLDER))
            .list
            .iter()
            .filter(|job| job.tool == tool.raw() && job.machine.is_none())
            .filter(|job| job.state(now, &record::pid_alive) == record::State::Running)
            .filter_map(|job| {
                let gemini = tool == Tool::Agy
                    && job
                        .model
                        .as_deref()
                        .is_none_or(|m| m.to_ascii_lowercase().starts_with("gemini"));
                job.account.clone().map(|account| (account, gemini))
            })
            .collect()
    }

    pub fn call(
        &self,
        op: &str,
        args: &Value,
        accounts: &SwitchFlag,
        config: &LimitConfig,
        now: f64,
    ) -> Result<Value, ApiError> {
        use notchling_local_api::wire::ops::{DELEGATE_QUOTA, DELEGATE_QUOTA_STATUS};
        let tool = args
            .get("tool")
            .and_then(Value::as_str)
            .and_then(Tool::from_name)
            .ok_or_else(bad_report)?;
        let mode = config.mode(&match tool {
            Tool::Codex => CODEX,
            Tool::Agy => ANTIGRAVITY,
            Tool::Claude => return Err(bad_report()),
        });
        let scope_matches = tool != Tool::Codex
            || self.codex_scope.as_ref().is_none_or(|scope| {
                args.get("scope").and_then(Value::as_str) == Some(scope.as_str())
            });
        let provider = scope_matches.then(|| self.source(tool)).flatten();
        match op {
            DELEGATE_QUOTA => {
                if let Some(action) = args.get("codexHome") {
                    let public = args["account"].as_str().ok_or_else(bad_report)?;
                    let Some(provider) =
                        provider.filter(|_| tool == Tool::Codex && accounts.is_on())
                    else {
                        return Ok(json!({"ok": false}));
                    };
                    let Some(store) = self.codex_store.get() else {
                        return Ok(json!({"ok": false}));
                    };
                    let Some(account) = provider
                        .source
                        .accounts()
                        .into_iter()
                        .find(|a| self.account_ref(tool, &a.id).as_deref() == Some(public))
                    else {
                        return Ok(json!({"ok": false}));
                    };
                    let action = action.as_str().ok_or_else(bad_report)?;
                    if action == "prepare" {
                        let allowed = self
                            .pool(tool, accounts, config, args["scope"].as_str(), now)
                            .into_iter()
                            .any(|a| a.id == public && !a.active && a.reachable && !a.off);
                        if !allowed {
                            return Ok(json!({"ok": false}));
                        }
                    }
                    let ok = store
                        .delegate_request(
                            &account.id,
                            public,
                            action,
                            args["nonce"].as_str().unwrap_or_default(),
                        )
                        .is_some();
                    return Ok(json!({"ok": ok}));
                }
                if args["cleared"] == true || args["unmoved"] == true {
                    let account = args
                        .get("account")
                        .and_then(Value::as_str)
                        .ok_or_else(bad_report)?;
                    let model = match args.get("model") {
                        None | Some(Value::Null) => "",
                        Some(Value::String(model)) => model.as_str(),
                        Some(_) => return Err(bad_report()),
                    };
                    let Some(provider) = provider.filter(|_| accounts.is_on()) else {
                        return Ok(json!({"progress": Progress::Ignored}));
                    };
                    let found = provider
                        .source
                        .accounts()
                        .into_iter()
                        .find(|a| self.account_ref(tool, &a.id).as_deref() == Some(account));
                    if args["unmoved"] == true {
                        let noted =
                            found.is_some_and(|a| provider.quota.unmoved(&a.id, tool, model, now));
                        return Ok(json!({"progress": Progress::Ignored, "unmoved": noted}));
                    }
                    let removed =
                        found.is_some_and(|a| provider.quota.clear(&a.id, tool, model, now));
                    return Ok(json!({"progress": Progress::Ignored, "cleared": removed}));
                }
                let mut report: Report =
                    serde_json::from_value(args.clone()).map_err(|_| bad_report())?;
                validate(&report)?;
                let Some(provider) =
                    provider.filter(|_| accounts.is_on() && mode != LimitMode::Off)
                else {
                    return Ok(json!({"progress": Progress::Ignored}));
                };
                let Some(account) =
                    provider.source.accounts().into_iter().find(|a| {
                        self.account_ref(tool, &a.id).as_deref() == Some(&report.account)
                    })
                else {
                    return Ok(json!({"progress": Progress::Ignored}));
                };
                report.account = account.id;
                let entry = provider.quota.record(tool, report, now);
                let progress = if mode == LimitMode::Notify {
                    Progress::Ignored
                } else {
                    let rows: Vec<_> = self
                        .rows(tool, accounts, config, args["scope"].as_str(), now)
                        .into_iter()
                        .map(|(id, row)| PoolAccount { id, ..row })
                        .collect();
                    let progress = notchling_engine::delegate::pool::seat_progress(
                        tool,
                        &rows,
                        entry.requested_model.as_deref().unwrap_or_default(),
                        now,
                    );
                    provider.quota.finish(entry.id, progress.clone());
                    progress
                };
                Ok(json!({"id": entry.id, "progress": self.public_progress(tool, progress)}))
            }
            DELEGATE_QUOTA_STATUS => {
                if let Some(id) = args.get("id") {
                    let id = id.as_u64().ok_or_else(bad_report)?;
                    let progress = provider
                        .filter(|_| accounts.is_on() && mode == LimitMode::NotifyAndSwitch)
                        .map_or(Progress::Ignored, |provider| provider.quota.status(id, now));
                    return Ok(json!(self.public_progress(tool, progress)));
                }
                let snapshot = provider.filter(|_| accounts.is_on()).and_then(|provider| {
                    let id = provider.source.active_id()?;
                    let mut quota = provider.quota.snapshot(id.clone(), now);
                    quota.account = self.account_ref(tool, &id)?;
                    Some(quota)
                });
                Ok(json!(snapshot))
            }
            _ => Err(ApiError::new(ErrorCode::UnknownOp, op)),
        }
    }
}

pub fn codex_scope(home: &Path) -> String {
    use sha2::{Digest, Sha256};
    let path = home.canonicalize().unwrap_or_else(|_| home.to_owned());
    format!("{:x}", Sha256::digest(path.as_os_str().as_encoded_bytes()))
}

fn validate(report: &Report) -> Result<(), ApiError> {
    let valid_model = report.model.as_ref().is_none_or(|model| {
        !model.is_empty()
            && model.len() <= 128
            && model
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
    });
    let label = &report.hit.label;
    let valid_label =
        !label.is_empty() && label.len() <= 32 && label.bytes().all(|b| b.is_ascii_lowercase());
    let valid_reset = report
        .hit
        .resets_in
        .is_none_or(|seconds| (0.0..=31_622_400.0).contains(&seconds));
    if valid_model && valid_label && valid_reset {
        Ok(())
    } else {
        Err(bad_report())
    }
}

fn bad_report() -> ApiError {
    ApiError::bad_request(notchling_locale::delegate::QUOTA_INVALID.get())
}
