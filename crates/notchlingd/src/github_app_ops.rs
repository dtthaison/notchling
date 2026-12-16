use crate::github_app_receiver::{code_from_address, Outcome, Receiver};
use crate::op_group::OpGroup;
use notchling_engine::github::installs::{self, Row};
use notchling_engine::github::manifest::{
    self, app_info, convert, install_url, installations, new_app_url, new_state, permissions_url,
    AppInfo, OwnerKind,
};
use notchling_engine::github::needs::{self, Feature, ManifestInput, Missing, STARTING};
use notchling_engine::github::write::WriteTransport;
use notchling_engine::github::Error as GhError;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State};
use notchling_engine::organizations::github_app::{
    valid_app_id, valid_key_entry, MADE_BY_MANIFEST,
};
use notchling_engine::organizations::{GithubApp, Organizations, PERSONAL_ID};
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, OpSpec, Tier};
use notchling_locale as t;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;
use zeroize::Zeroizing;

pub const CARD_PREFIX: &str = "github-app-missing:";
pub const EXTRA_PREFIX: &str = "github-app-extra:";
const ENTRY_TRIES: usize = 20;
pub const REFRESH_EVERY_MS: i64 = 60 * 60 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Linked,
    Ended,
    Open,
}
const HOMEPAGE: &str = "https://github.com/dtthaison/notchling";

pub trait KeyVault: Send + Sync {
    fn ready(&self) -> bool;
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
    extra_seen: Mutex<HashSet<String>>,
    resume: std::sync::OnceLock<Resume>,
    scope: std::sync::RwLock<Option<Scope>>,
    me: Weak<GithubAppOps>,
}

pub type Scope = Arc<dyn Fn(&Caller) -> Option<String> + Send + Sync>;

pub type Resume = Arc<dyn Fn(&str) -> usize + Send + Sync>;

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

fn has_app_error() -> ApiError {
    failed("This organization already has a bot: forget it first.").with_reason("has_app")
}

fn vault_off() -> ApiError {
    failed("Turn on the Secret Vault first: the bot's key is kept there.").with_reason("vault_off")
}

fn with_info(mut app: GithubApp, info: &AppInfo) -> GithubApp {
    app.slug = Some(info.slug.clone());
    app.login = Some(format!("{}[bot]", info.slug));
    app.owner = Some(info.owner.clone());
    app.owner_kind = Some(info.owner_kind.name().into());
    app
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
            extra_seen: Mutex::default(),
            resume: std::sync::OnceLock::new(),
            scope: std::sync::RwLock::new(None),
            me: me.clone(),
        })
    }

    pub fn bind_scope(&self, scope: Scope) {
        *self.scope.write().unwrap_or_else(|e| e.into_inner()) = Some(scope);
    }

    pub(crate) fn caller_organization(&self, caller: &Caller) -> Result<Option<String>, ApiError> {
        if caller.tier == Tier::App {
            return Ok(None);
        }
        self.org_for(caller, &json!({})).map(Some)
    }

    fn org_for(&self, caller: &Caller, args: &Value) -> Result<String, ApiError> {
        let asked = args
            .get("org")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        if caller.tier == Tier::App {
            return Ok(asked.unwrap_or(PERSONAL_ID).to_string());
        }
        let scope = self.scope.read().unwrap_or_else(|e| e.into_inner()).clone();
        let own = scope.and_then(|scope| scope(caller)).ok_or_else(|| {
            ApiError::new(ErrorCode::Forbidden, t::github::app_no_organization())
                .with_reason("no_organization")
        })?;
        match asked {
            Some(asked) if asked != own => {
                Err(bad(t::github::app_other_organization()).with_reason("no_organization"))
            }
            _ => Ok(own),
        }
    }

    fn scoped(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let org = self.org_for(caller, args)?;
        let mut out = args.clone();
        if let Some(map) = out.as_object_mut() {
            map.insert("org".into(), json!(org));
        } else {
            out = json!({"org": org});
        }
        Ok(out)
    }

    pub fn linked_app_id(&self, org: &str) -> Option<String> {
        self.app(org).ok().flatten().map(|app| app.app_id)
    }

    pub fn root_organization(&self, root: &std::path::Path) -> String {
        let home = self
            .orgs
            .home()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("/"));
        crate::github_app_wiring::organization_of(&self.orgs, &home, root)
    }

    pub fn bind_resume(&self, resume: Resume) {
        let _ = self.resume.set(resume);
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
            .filter(|(org, app)| self.live(org, app).is_ok())
            .count()
    }

    fn live(&self, org: &str, app: &GithubApp) -> Result<(), ApiError> {
        let want = app.slug.is_none() || app.owner.is_none() || app.owner_kind.is_none();
        let (found, info) = self.lookup(&app.app_id, org, &app.key_entry, want)?;
        let app = match info {
            Some(info) => {
                let filled = with_info(app.clone(), &info);
                match self.orgs.fill_github_app(org, filled.clone()) {
                    Ok(true) => filled,
                    _ => app.clone(),
                }
            }
            None => app.clone(),
        };
        self.store(org, &app, &found)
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

    fn jwt_for(&self, app_id: &str, org: &str, entry: &str) -> Result<Zeroizing<String>, ApiError> {
        if !self.vault.has(org, entry) {
            return Err(failed("The key isn't in this organization's Vault.").with_reason("no_key"));
        }
        let key = self.vault.read(org, entry).map_err(|_| {
            failed("The key couldn't be read from the Vault.").with_reason("no_key")
        })?;
        (self.signer)(app_id, &key)
            .map_err(|_| failed("The key couldn't sign for the App.").with_reason("bad_key"))
    }

    fn lookup(
        &self,
        app_id: &str,
        org: &str,
        entry: &str,
        want_info: bool,
    ) -> Result<(Vec<manifest::Installation>, Option<AppInfo>), ApiError> {
        let jwt = self.jwt_for(app_id, org, entry)?;
        let info = if want_info {
            app_info(self.transport.as_ref(), &jwt).ok()
        } else {
            None
        };
        let found = installations(self.transport.as_ref(), &jwt).map_err(|e| {
            failed("GitHub didn't list the App's installations.").with_reason(gh_reason(&e))
        })?;
        Ok((found, info))
    }

    fn check(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let org = org_of(args);
        let app = self
            .app(org)?
            .ok_or_else(|| failed("This organization has no bot.").with_reason("no_app"))?;
        let live = caller.tier == Tier::App;
        let mut resumed = 0;
        if live {
            self.live(org, &app)?;
            resumed = self.resume.get().map_or(0, |resume| resume(org));
        }
        let mut view = self.get(args)?;
        view["live"] = json!(live);
        view["resumed"] = json!(resumed);
        Ok(view)
    }

    fn extra(&self, org: &str, app: &GithubApp, scope: &str, owner: &str, permissions: &Value) {
        let grant = grant_url(app);
        for permission in needs::extra_grants(permissions) {
            let id = format!("{EXTRA_PREFIX}{org}:{scope}:{permission}");
            if !self
                .extra_seen
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id.clone())
            {
                continue;
            }
            let actions = grant
                .iter()
                .map(|_| Action {
                    id: ActionId::Open,
                    label: t::github::app_extra_open().to_string(),
                    primary: true,
                })
                .collect();
            self.cards.raise(Item {
                id,
                kind: Kind::Notice,
                title: t::github::app_extra_title(&permission, owner),
                detail: t::github::app_extra_detail().to_string(),
                created_ms: (self.clock)(),
                actions,
                state: State::Open,
                open: grant.as_ref().map(|url| json!({"url": url})),
                ..Default::default()
            });
        }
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
        for inst in found {
            self.extra(
                org,
                app,
                &inst.id.to_string(),
                &inst.account,
                &inst.permissions,
            );
        }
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
        if self.app(org)?.is_some() {
            return Err(has_app_error());
        }
        if !self.vault.ready() {
            return Err(vault_off());
        }
        let (found, info) = self.lookup(app_id, org, entry, true)?;
        let mut app = GithubApp::existing(app_id, entry, (self.clock)());
        if let Some(info) = &info {
            app = with_info(app, info);
        }
        let set = self
            .orgs
            .set_github_app_if_none(org, app.clone())
            .map_err(crate::organizations_ops::fail)?;
        if !set {
            return Err(has_app_error());
        }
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
            return Err(has_app_error());
        }
        if !self.vault.ready() {
            return Err(vault_off());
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
        if !matches!(self.app(org), Ok(None)) {
            return Err("has_app");
        }
        let converted = convert(self.transport.as_ref(), code).map_err(|e| gh_reason(&e))?;
        if !matches!(self.app(org), Ok(None)) {
            return Err("has_app");
        }
        let entry = self.save_free(org, &converted.pem)?;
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
        let permissions = converted.permissions.clone();
        let owner = converted.owner.clone();
        drop(converted);
        match self.orgs.set_github_app_if_none(org, app.clone()) {
            Ok(true) => {}
            Ok(false) => {
                let _ = self.vault.remove(org, &entry);
                return Err("has_app");
            }
            Err(_) => return Err("organization"),
        }
        self.extra(org, &app, "app", &owner, &permissions);
        Ok(login)
    }

    fn save_free(&self, org: &str, pem: &Zeroizing<String>) -> Result<String, &'static str> {
        let base = key_entry_for(org);
        for n in 1..=ENTRY_TRIES {
            let entry = if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            };
            match self.vault.save(org, &entry, pem) {
                Ok(()) => return Ok(entry),
                Err(why) if why == "exists" => continue,
                Err(_) => return Err("vault"),
            }
        }
        Err("vault")
    }
}

impl OpGroup for GithubAppOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::GITHUB_APP_GET
            | ops::GITHUB_PERMISSIONS
            | ops::GITHUB_REPOS
            | ops::GITHUB_GRANTS => Some(OpSpec::AGENT_READ),
            ops::GITHUB_APP_CHECK => Some(OpSpec::AGENT_ACTS),
            ops::GITHUB_APP_CREATE
            | ops::GITHUB_APP_CREATE_PASTE
            | ops::GITHUB_APP_LINK
            | ops::GITHUB_APP_FORGET => Some(OpSpec::APP),
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::GITHUB_APP_GET => self.get(&self.scoped(caller, args)?),
            ops::GITHUB_PERMISSIONS => self.permissions(&self.scoped(caller, args)?),
            ops::GITHUB_REPOS => self.repos(caller, args),
            ops::GITHUB_GRANTS => self.grants(caller, args),
            ops::GITHUB_APP_CHECK => self.check(caller, &self.scoped(caller, args)?),
            ops::GITHUB_APP_CREATE => self.create(args),
            ops::GITHUB_APP_CREATE_PASTE => self.paste(args),
            ops::GITHUB_APP_LINK => self.link(args),
            ops::GITHUB_APP_FORGET => self.forget(args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[path = "github_app_repos.rs"]
mod repos_ops;

#[cfg(test)]
#[path = "github_app_ops_tests.rs"]
pub(crate) mod tests;
