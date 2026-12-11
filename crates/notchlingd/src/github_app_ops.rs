use crate::github_app_receiver::{code_from_address, Outcome, Receiver};
use crate::op_group::OpGroup;
use notchling_engine::github::installs::{self, Row};
use notchling_engine::github::manifest::{
    self, convert, install_url, installations, new_app_url, new_state, permissions_url, OwnerKind,
};
use notchling_engine::github::needs::{self, Feature, ManifestInput, Missing, STARTING};
use notchling_engine::github::write::WriteTransport;
use notchling_engine::github::Error as GhError;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State};
use notchling_engine::organizations::github_app::{
    valid_app_id, valid_key_entry, MADE_BY_MANIFEST,
};
use notchling_engine::organizations::{GithubApp, Organizations, PERSONAL_ID};
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, OpSpec};
use notchling_locale as t;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;
use zeroize::Zeroizing;

pub const CARD_PREFIX: &str = "github-app-missing:";
pub const REFRESH_EVERY_MS: i64 = 60 * 60 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Linked,
    Ended,
    Open,
}
const HOMEPAGE: &str = "https://github.com/dtthaison/notchling";

pub trait KeyVault: Send + Sync {
    fn has(&self, org: &str, entry: &str) -> bool;
    fn save(&self, org: &str, entry: &str, pem: &Zeroizing<String>) -> Result<(), String>;
    fn read(&self, org: &str, entry: &str) -> Result<Zeroizing<String>, String>;
    fn remove(&self, org: &str, entry: &str) -> Result<(), String>;
}

pub trait Cards: Send + Sync {
    fn raise(&self, item: Item);
}

pub type Signer = Arc<dyn Fn(&str, &str) -> Result<Zeroizing<String>, GhError> + Send + Sync>;
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Phase {
    Waiting,
    Done(String),
    Failed(&'static str),
    Expired,
}

impl Phase {
    fn json(&self) -> Value {
        match self {
            Phase::Waiting => json!({"state": "waiting"}),
            Phase::Done(login) => json!({"state": "done", "login": login}),
            Phase::Failed(why) => json!({"state": "failed", "reason": why}),
            Phase::Expired => json!({"state": "expired"}),
        }
    }
}

struct Pending {
    state: Zeroizing<String>,
    phase: Phase,
    stop: Arc<AtomicBool>,
    features: Vec<Feature>,
}

pub struct GithubAppOps {
    orgs: Organizations,
    data_dir: PathBuf,
    vault: Arc<dyn KeyVault>,
    transport: Arc<dyn WriteTransport>,
    cards: Arc<dyn Cards>,
    signer: Signer,
    clock: Clock,
    pending: Mutex<HashMap<String, Pending>>,
    last_refresh: AtomicI64,
    me: Weak<GithubAppOps>,
}

fn bad(text: impl Into<String>) -> ApiError {
    ApiError::bad_request(text)
}

fn failed(text: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Failed, text)
}

fn gh_reason(e: &GhError) -> &'static str {
    match e {
        GhError::NotFound => "not_found",
        GhError::Status(401) => "unauthorized",
        GhError::Status(_) => "github_status",
        GhError::RateLimited(_) => "rate_limited",
        GhError::Unavailable(_) => "unavailable",
        _ => "unreadable",
    }
}

fn key_entry_for(org: &str) -> String {
    let clean: String = org
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .take(40)
        .collect();
    format!("github-{}-app-key", clean.trim_matches('-'))
}

fn features_of(app: &GithubApp) -> Vec<Feature> {
    let list: Vec<Feature> = app
        .extra
        .get("features")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|v| Feature::parse(v.as_str()?))
                .collect()
        })
        .unwrap_or_default();
    if list.is_empty() {
        STARTING.to_vec()
    } else {
        list
    }
}

fn feature_word(feature: Feature) -> &'static str {
    match feature {
        Feature::Core => t::github::app_feature_core(),
        Feature::Verifier => t::github::app_feature_verifier(),
        Feature::WorkStatus => t::github::app_feature_work_status(),
        Feature::Reviewer => t::github::app_feature_reviewer(),
        Feature::MergeCards => t::github::app_feature_merge_cards(),
        Feature::Builder => t::github::app_feature_builder(),
    }
}

fn owner_kind(app: &GithubApp) -> OwnerKind {
    app.owner_kind
        .as_deref()
        .and_then(OwnerKind::parse)
        .unwrap_or(OwnerKind::User)
}

fn grant_url(app: &GithubApp) -> Option<String> {
    let slug = app.slug.as_deref()?;
    Some(permissions_url(
        slug,
        app.owner.as_deref().unwrap_or_default(),
        owner_kind(app),
    ))
}

fn missing_json(gap: &Missing, grant: &Option<String>) -> Value {
    json!({
        "feature": gap.feature.id(),
        "permission": gap.permission,
        "access": gap.access.name(),
        "blocksReads": gap.blocks_reads(),
        "grantUrl": grant,
    })
}

fn org_of(args: &Value) -> &str {
    args.get("org")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(PERSONAL_ID)
}

impl GithubAppOps {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        orgs: Organizations,
        data_dir: PathBuf,
        vault: Arc<dyn KeyVault>,
        transport: Arc<dyn WriteTransport>,
        cards: Arc<dyn Cards>,
        signer: Signer,
        clock: Clock,
    ) -> Arc<GithubAppOps> {
        Arc::new_cyclic(|me| GithubAppOps {
            orgs,
            data_dir,
            vault,
            transport,
            cards,
            signer,
            clock,
            pending: Mutex::default(),
            last_refresh: AtomicI64::new(i64::MIN / 2),
            me: me.clone(),
        })
    }

    fn pending(&self) -> std::sync::MutexGuard<'_, HashMap<String, Pending>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn app(&self, org: &str) -> Result<Option<GithubApp>, ApiError> {
        let view = self.orgs.view();
        let found = view
            .document()
            .find(org)
            .ok_or_else(|| bad(format!("There is no organization {org}")))?;
        Ok(found.github_app.clone())
    }

    pub fn has_app(&self, org: &str) -> Result<bool, ApiError> {
        Ok(self.app(org)?.is_some())
    }

    pub fn flow(&self, org: &str) -> Flow {
        if matches!(self.app(org), Ok(Some(_))) {
            return Flow::Linked;
        }
        match self.pending().get(org).map(|p| &p.phase) {
            Some(Phase::Failed(_) | Phase::Expired) => Flow::Ended,
            _ => Flow::Open,
        }
    }

    pub fn refresh_due(&self, now_ms: i64) -> bool {
        let last = self.last_refresh.load(Ordering::Relaxed);
        if now_ms.saturating_sub(last) < REFRESH_EVERY_MS {
            return false;
        }
        self.last_refresh
            .compare_exchange(last, now_ms, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    }

    pub fn refresh_all(&self) -> usize {
        let apps: Vec<(String, GithubApp)> = self
            .orgs
            .view()
            .document()
            .organizations
            .iter()
            .filter_map(|o| o.github_app.clone().map(|app| (o.id.clone(), app)))
            .collect();
        apps.iter()
            .filter(|(org, app)| {
                self.list_with(&app.app_id, org, &app.key_entry)
                    .and_then(|found| self.store(org, app, &found))
                    .is_ok()
            })
            .count()
    }

    fn installation_json(&self, row: &Row, app: &GithubApp) -> Value {
        let grant = grant_url(app);
        let gaps = installs::missing_for(row, &features_of(app));
        json!({
            "installationId": row.installation_id,
            "account": row.account,
            "accountKind": row.account_kind,
            "allRepos": row.all_repos,
            "permissions": row.permissions,
            "suspended": row.suspended,
            "checkedMs": row.checked_ms,
            "missing": gaps.iter().map(|g| missing_json(g, &grant)).collect::<Vec<_>>(),
        })
    }

    pub fn get(&self, args: &Value) -> Result<Value, ApiError> {
        let org = org_of(args);
        let app = self.app(org)?;
        let pending = self.pending().get(org).map(|p| p.phase.json());
        let Some(app) = app else {
            return Ok(json!({"org": org, "app": null, "installations": [], "pending": pending}));
        };
        let rows = installs::rows(&self.data_dir, org);
        let features: Vec<&str> = features_of(&app).iter().map(|f| f.id()).collect();
        Ok(json!({
            "org": org,
            "app": {
                "appId": app.app_id,
                "slug": app.slug,
                "login": app.login,
                "owner": app.owner,
                "ownerKind": app.owner_kind,
                "keyEntry": app.key_entry,
                "madeBy": app.made_by,
                "createdMs": app.created_ms,
                "features": features,
                "installUrl": app.slug.as_deref().map(install_url),
                "permissionsUrl": grant_url(&app),
            },
            "installations": rows.iter().map(|r| self.installation_json(r, &app)).collect::<Vec<_>>(),
            "pending": pending,
        }))
    }

    fn permissions(&self, args: &Value) -> Result<Value, ApiError> {
        let org = org_of(args);
        let Some(app) = self.app(org)? else {
            return Ok(json!({"org": org, "app": null, "needed": {}, "installations": []}));
        };
        let features = features_of(&app);
        let needed: serde_json::Map<String, Value> = needs::needed(&features)
            .into_iter()
            .map(|(k, v)| (k.to_string(), json!(v.name())))
            .collect();
        let rows = installs::rows(&self.data_dir, org);
        Ok(json!({
            "org": org,
            "features": features.iter().map(|f| f.id()).collect::<Vec<_>>(),
            "needed": needed,
            "installations": rows.iter().map(|r| self.installation_json(r, &app)).collect::<Vec<_>>(),
        }))
    }

    fn list_with(
        &self,
        app_id: &str,
        org: &str,
        entry: &str,
    ) -> Result<Vec<manifest::Installation>, ApiError> {
        if !self.vault.has(org, entry) {
            return Err(failed("The key isn't in this organization's Vault.").with_reason("no_key"));
        }
        let key = self.vault.read(org, entry).map_err(|_| {
            failed("The key couldn't be read from the Vault.").with_reason("no_key")
        })?;
        let jwt = (self.signer)(app_id, &key)
            .map_err(|_| failed("The key couldn't sign for the App.").with_reason("bad_key"))?;
        drop(key);
        installations(self.transport.as_ref(), &jwt).map_err(|e| {
            failed("GitHub didn't list the App's installations.").with_reason(gh_reason(&e))
        })
    }

    fn check(&self, args: &Value) -> Result<Value, ApiError> {
        let org = org_of(args);
        let app = self
            .app(org)?
            .ok_or_else(|| failed("This organization has no bot.").with_reason("no_app"))?;
        let found = self.list_with(&app.app_id, org, &app.key_entry)?;
        self.store(org, &app, &found)?;
        self.get(args)
    }

    fn store(
        &self,
        org: &str,
        app: &GithubApp,
        found: &[manifest::Installation],
    ) -> Result<(), ApiError> {
        let out = installs::refresh(
            &self.data_dir,
            org,
            found,
            &features_of(app),
            (self.clock)(),
        )
        .map_err(|_| ApiError::internal("The installations couldn't be saved."))?;
        let grant = grant_url(app);
        for (id, account, gap) in out.new_missing {
            let mut actions = Vec::new();
            if grant.is_some() {
                actions.push(Action {
                    id: ActionId::Open,
                    label: t::github::app_grant().to_string(),
                    primary: true,
                });
            }
            self.cards.raise(Item {
                id: format!("{CARD_PREFIX}{org}:{id}:{}", gap.key()),
                kind: Kind::Notice,
                title: t::github::app_missing_title(
                    feature_word(gap.feature),
                    gap.permission,
                    gap.access.name(),
                    &account,
                ),
                detail: t::github::app_missing_detail(&account),
                created_ms: (self.clock)(),
                actions,
                state: State::Open,
                open: grant.as_ref().map(|url| json!({"url": url})),
                ..Default::default()
            });
        }
        Ok(())
    }

    fn link(&self, args: &Value) -> Result<Value, ApiError> {
        let org = org_of(args);
        let app_id = args
            .get("appId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let entry = args
            .get("keyEntry")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !valid_app_id(app_id) {
            return Err(bad("appId must be the App's number"));
        }
        if !valid_key_entry(entry) {
            return Err(bad("keyEntry must be a Secret Vault entry name"));
        }
        self.app(org)?;
        let found = self.list_with(app_id, org, entry)?;
        let app = GithubApp::existing(app_id, entry, (self.clock)());
        self.orgs
            .set_github_app(org, Some(app.clone()))
            .map_err(crate::organizations_ops::fail)?;
        self.store(org, &app, &found)?;
        self.get(args)
    }

    fn forget(&self, args: &Value) -> Result<Value, ApiError> {
        let org = org_of(args);
        let keep = args.get("keepKey").and_then(Value::as_bool).unwrap_or(true);
        let app = self
            .app(org)?
            .ok_or_else(|| failed("This organization has no bot.").with_reason("no_app"))?;
        self.orgs
            .set_github_app(org, None)
            .map_err(crate::organizations_ops::fail)?;
        installs::forget(&self.data_dir, org)
            .map_err(|_| ApiError::internal("The installations couldn't be removed."))?;
        let removed = !keep && self.vault.remove(org, &app.key_entry).is_ok();
        Ok(json!({"org": org, "keyRemoved": removed}))
    }

    fn create(&self, args: &Value) -> Result<Value, ApiError> {
        let org = org_of(args).to_string();
        if self.app(&org)?.is_some() {
            return Err(
                failed("This organization already has a bot: forget it first.")
                    .with_reason("has_app"),
            );
        }
        let owner = args
            .get("owner")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let kind = match args.get("ownerKind").and_then(Value::as_str) {
            None => OwnerKind::User,
            Some(text) => {
                OwnerKind::parse(text).ok_or_else(|| bad("ownerKind is user or organization"))?
            }
        };
        let features = match args.get("features").and_then(Value::as_str) {
            None => STARTING.to_vec(),
            Some(list) => needs::parse_features(list).map_err(bad)?,
        };
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("{}-notchling", org));
        let state = Zeroizing::new(new_state().ok_or_else(|| ApiError::internal("no randomness"))?);
        let action =
            new_app_url(owner, kind, &state).map_err(|_| bad("owner is not a GitHub login"))?;
        let mut receiver = Receiver::open(
            &state,
            String::new(),
            t::github::app_receiver_done().to_string(),
            Instant::now(),
        )
        .map_err(|_| ApiError::internal("The loopback receiver couldn't open."))?;
        let redirect = receiver
            .redirect_url()
            .map_err(|_| ApiError::internal("The loopback receiver has no port."))?;
        let manifest = needs::manifest(&ManifestInput {
            name: &name,
            url: HOMEPAGE,
            redirect_url: &redirect,
            features: &features,
        })
        .map_err(bad)?;
        needs::checked(&manifest).map_err(bad)?;
        receiver.set_page(manifest::form_page(
            &action,
            &manifest,
            t::github::app_receiver_title(),
            t::github::app_receiver_continue(),
        ));
        let start = receiver
            .start_url()
            .map_err(|_| ApiError::internal("The loopback receiver has no port."))?;
        let stop = Arc::new(AtomicBool::new(false));
        if let Some(old) = self.pending().insert(
            org.clone(),
            Pending {
                state: state.clone(),
                phase: Phase::Waiting,
                stop: stop.clone(),
                features,
            },
        ) {
            old.stop.store(true, Ordering::Relaxed);
        }
        let me = self
            .me
            .upgrade()
            .ok_or_else(|| ApiError::internal("stopping"))?;
        let deadline = receiver.deadline();
        std::thread::Builder::new()
            .name("github-app-receiver".into())
            .spawn(move || {
                let outcome = receiver.run(&Instant::now, &|| stop.load(Ordering::Relaxed));
                match outcome {
                    Outcome::Code(code) => me.finish(&org, &code),
                    Outcome::Expired => me.expire(&org, &stop),
                }
            })
            .map_err(|_| ApiError::internal("The loopback receiver couldn't start."))?;
        let left = deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as i64;
        Ok(json!({"org": org_of(args), "startUrl": start, "expiresMs": (self.clock)() + left}))
    }

    fn expire(&self, org: &str, stop: &Arc<AtomicBool>) {
        let mut pending = self.pending();
        if let Some(p) = pending.get_mut(org) {
            if Arc::ptr_eq(&p.stop, stop) && p.phase == Phase::Waiting {
                p.phase = Phase::Expired;
            }
        }
    }

    fn paste(&self, args: &Value) -> Result<Value, ApiError> {
        let org = org_of(args).to_string();
        let address = args
            .get("address")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let code = {
            let pending = self.pending();
            let p = pending
                .get(&org)
                .filter(|p| p.phase == Phase::Waiting)
                .ok_or_else(|| {
                    failed("Nothing is waiting for GitHub.").with_reason("not_waiting")
                })?;
            let code = code_from_address(address, &p.state).map_err(|why| {
                failed("That address isn't the one GitHub ended on.").with_reason(why)
            })?;
            p.stop.store(true, Ordering::Relaxed);
            code
        };
        self.finish(&org, &code);
        self.get(args)
    }

    fn finish(&self, org: &str, code: &Zeroizing<String>) {
        let phase = match self.convert_and_save(org, code) {
            Ok(login) => Phase::Done(login),
            Err(why) => Phase::Failed(why),
        };
        if let Some(p) = self.pending().get_mut(org) {
            p.phase = phase;
        }
    }

    fn convert_and_save(
        &self,
        org: &str,
        code: &Zeroizing<String>,
    ) -> Result<String, &'static str> {
        let features = self
            .pending()
            .get(org)
            .map(|p| p.features.clone())
            .unwrap_or_else(|| STARTING.to_vec());
        let converted = convert(self.transport.as_ref(), code).map_err(|e| gh_reason(&e))?;
        let entry = key_entry_for(org);
        self.vault
            .save(org, &entry, &converted.pem)
            .map_err(|_| "vault")?;
        let login = format!("{}[bot]", converted.slug);
        let mut app = GithubApp {
            slug: Some(converted.slug.clone()),
            login: Some(login.clone()),
            owner: Some(converted.owner.clone()),
            owner_kind: Some(converted.owner_kind.name().into()),
            made_by: MADE_BY_MANIFEST.into(),
            ..GithubApp::existing(&converted.id, &entry, (self.clock)())
        };
        app.extra.insert(
            "features".into(),
            json!(features.iter().map(|f| f.id()).collect::<Vec<_>>()),
        );
        drop(converted);
        self.orgs
            .set_github_app(org, Some(app))
            .map_err(|_| "organization")?;
        Ok(login)
    }
}

impl OpGroup for GithubAppOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::GITHUB_APP_GET | ops::GITHUB_PERMISSIONS => Some(OpSpec::AGENT_READ),
            ops::GITHUB_APP_CHECK => Some(OpSpec::AGENT_ACTS),
            ops::GITHUB_APP_CREATE
            | ops::GITHUB_APP_CREATE_PASTE
            | ops::GITHUB_APP_LINK
            | ops::GITHUB_APP_FORGET => Some(OpSpec::APP),
            _ => None,
        }
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::GITHUB_APP_GET => self.get(args),
            ops::GITHUB_PERMISSIONS => self.permissions(args),
            ops::GITHUB_APP_CHECK => self.check(args),
            ops::GITHUB_APP_CREATE => self.create(args),
            ops::GITHUB_APP_CREATE_PASTE => self.paste(args),
            ops::GITHUB_APP_LINK => self.link(args),
            ops::GITHUB_APP_FORGET => self.forget(args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "github_app_ops_tests.rs"]
pub(crate) mod tests;
