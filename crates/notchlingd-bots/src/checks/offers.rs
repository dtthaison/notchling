use super::setup::resolve_project;
use super::ChecksAsks;
use crate::checks_inherit::gone;
use crate::checks_mistakes::short_name;
use crate::checks_ops::ChecksOps;
use crate::inbox_ops::{InboxOps, Responder, Why};
use crate::setup_cards::shown;
use notchling_engine::consent::{Consent, State as ConsentState, CHECKS_APPROVE, CHECKS_SETUP};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State};
use notchling_engine::sessions::{Agent, AgentGroup};
use notchling_events::kinds::choices::AgentTool;
use notchling_local_api::{bind_identity, AgentIdentity, ApiError, Caller, ClientKind, Tier};
use notchling_locale as t;
use notchling_work::checks::config::{self, CONFIG_PATH};
use notchling_work::checks::draft::{draft_root_dir, root_stamp, RootStamp};
use notchling_work::checks::files::{probe_under, Probe};
use notchling_work::checks::repo::{main_root, place_in_main};
use notchling_work::checks::write_under;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

pub const OFFERS_FILE: &str = "checks/offers.json";
pub const OFFER_EVERY: Duration = Duration::from_secs(30);
pub const MAX_OFFERS: usize = 256;
pub const MAX_FOLDERS: usize = 64;
pub const MAX_CONFIG_BYTES: u64 = 1024 * 1024;
pub const ITEM_PREFIX: &str = "checks-offer:";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Mark {
    pub hash: String,
    pub item: String,
    pub at: i64,
    #[serde(default)]
    pub draft: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

impl Mark {
    fn place<'a>(&'a self, key: &'a str) -> &'a str {
        self.folder.as_deref().unwrap_or(key)
    }
}

pub(crate) fn offer_key(root: &Path) -> String {
    let place = place_in_main(root);
    place.as_deref().unwrap_or(root).display().to_string()
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Book {
    #[serde(default)]
    pub offered: BTreeMap<String, Mark>,
    #[serde(default)]
    pub declined: BTreeMap<String, Mark>,
    #[serde(default)]
    pub raised: u64,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn keep(map: &mut BTreeMap<String, Mark>, project: &str, mark: Mark) {
    if !map.contains_key(project) && map.len() >= MAX_OFFERS {
        if let Some(oldest) = map.iter().min_by_key(|(_, m)| m.at).map(|(k, _)| k.clone()) {
            map.remove(&oldest);
        }
    }
    map.insert(project.to_string(), mark);
}

fn save(path: &Path, book: &Book) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let bytes = serde_json::to_vec(book).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub fn default_temp_roots() -> Vec<PathBuf> {
    let mut roots = vec![std::env::temp_dir()];
    #[cfg(unix)]
    for raw in ["/tmp", "/private/tmp", "/var/tmp", "/private/var/tmp"] {
        let p = PathBuf::from(raw);
        if !roots.contains(&p) {
            roots.push(p);
        }
    }
    roots
}

pub fn is_excluded_folder(root: &Path, home: Option<&Path>, temp_roots: &[PathBuf]) -> bool {
    if root.parent().is_none() {
        return true;
    }
    let real_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    if let Some(home) = home {
        let real_home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
        if root == home || real_root == real_home {
            return true;
        }
    }
    temp_roots.iter().any(|temp| {
        let real_temp = std::fs::canonicalize(temp).unwrap_or_else(|_| temp.to_path_buf());
        root == temp
            || root.starts_with(temp)
            || real_root == real_temp
            || real_root.starts_with(&real_temp)
    })
}

pub struct Offers {
    file: Option<PathBuf>,
    book: Mutex<Book>,
    bound: Mutex<HashSet<String>>,
    temp_roots: Mutex<Vec<PathBuf>>,
    draft_cache: Mutex<HashMap<PathBuf, (RootStamp, Option<String>)>>,
}

impl Default for Offers {
    fn default() -> Self {
        Offers {
            file: None,
            book: Mutex::default(),
            bound: Mutex::default(),
            temp_roots: Mutex::new(default_temp_roots()),
            draft_cache: Mutex::default(),
        }
    }
}

impl Offers {
    pub fn new(data_dir: Option<&Path>) -> Offers {
        let file = data_dir.map(|d| d.join(OFFERS_FILE));
        let book = file
            .as_deref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Offers {
            file,
            book: Mutex::new(book),
            bound: Mutex::default(),
            temp_roots: Mutex::new(default_temp_roots()),
            draft_cache: Mutex::default(),
        }
    }

    pub fn draft_hash(&self, root: &Path) -> Option<String> {
        let stamp = root_stamp(root);
        {
            let cache = lock(&self.draft_cache);
            if let Some((old, hash)) = cache.get(root) {
                if *old == stamp {
                    return hash.clone();
                }
            }
        }
        let hash = draft_root_dir(root).ok().map(|d| d.sha256);
        let mut cache = lock(&self.draft_cache);
        if cache.len() >= MAX_OFFERS && !cache.contains_key(root) {
            cache.clear();
        }
        cache.insert(root.to_path_buf(), (stamp, hash.clone()));
        hash
    }

    #[cfg(test)]
    pub fn set_temp_roots(&self, roots: Vec<PathBuf>) {
        *lock(&self.temp_roots) = roots;
    }

    pub fn temp_roots(&self) -> Vec<PathBuf> {
        lock(&self.temp_roots).clone()
    }

    pub fn book(&self) -> Book {
        lock(&self.book).clone()
    }

    pub(crate) fn change(&self, edit: impl FnOnce(&mut Book)) {
        let mut book = lock(&self.book);
        edit(&mut book);
        if let Some(path) = &self.file {
            let _ = save(path, &book);
        }
    }
}

pub fn item_id(project: &str, hash: &str, raised: u64) -> String {
    format!(
        "{ITEM_PREFIX}{}:{}:{raised}",
        &config::sha256_hex(project.as_bytes())[..16],
        hash.get(..16).unwrap_or(hash)
    )
}

pub fn working_folders(agents: &[Agent]) -> Vec<PathBuf> {
    let mut seen = BTreeSet::new();
    agents
        .iter()
        .filter(|a| a.group == AgentGroup::Working && a.node.is_none())
        .map(|a| PathBuf::from(&a.cwd))
        .filter(|p| p.is_absolute())
        .filter(|p| seen.insert(p.clone()))
        .take(MAX_FOLDERS)
        .collect()
}

pub fn offer_item(project_name: &str, folder: &str, mark: &Mark) -> Item {
    let detail = if mark.draft {
        t::inbox::checks_offer_detail_draft_jobs()
    } else {
        t::inbox::checks_offer_detail_jobs()
    };
    let folder = t::inbox::checks_offer_folder(folder);
    Item {
        id: mark.item.clone(),
        kind: Kind::Notice,
        title: t::inbox::checks_offer_title(project_name),
        detail: format!("{folder}\n{detail}"),
        created_ms: mark.at,
        expires_ms: None,
        actions: vec![
            Action {
                id: ActionId::Choice1,
                label: t::inbox::checks_offer_set_up().to_string(),
                primary: true,
            },
            Action {
                id: ActionId::Choice2,
                label: t::inbox::checks_offer_not_now().to_string(),
                primary: false,
            },
        ],
        state: State::Open,
        ..Default::default()
    }
}

struct OfferAnswer {
    asks: Weak<ChecksAsks>,
    root: PathBuf,
    hash: String,
    why: Why,
}

impl Responder for OfferAnswer {
    fn answered(&self, item: &Item, action: ActionId) -> bool {
        let Some(asks) = self.asks.upgrade() else {
            return self.why.refuse(t::inbox::refused_stopping());
        };
        match action {
            ActionId::Choice1 => {
                if asks.offer_set_up(&self.root).is_ok() {
                    asks.mark_offer_handled(&self.root, &self.hash, &item.id);
                    return true;
                }
                let project = self.root.display().to_string();
                self.why
                    .refuse(t::inbox::refused_checks_setup(short_name(&project)))
            }
            ActionId::Choice2 => {
                asks.offer_not_now(&self.root, &self.hash, &item.id);
                true
            }
            _ => false,
        }
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
    }
}

impl ChecksOps {
    pub(crate) fn offer_tick(&self, rows: &dyn Fn() -> Vec<Agent>) {
        if !self.gate.link.get().is_some_and(|link| (link.acting)()) {
            return;
        }
        let Some(asks) = self.upgrades.asks.get().and_then(Weak::upgrade) else {
            return;
        };
        asks.offer_tick(&working_folders(&rows()));
    }

    pub(crate) fn offer_again(&self, root: &Path) {
        let project = offer_key(root);
        let items = self.gate.inbox.get().map(|inbox| inbox.items());
        let open: HashSet<String> = items
            .into_iter()
            .flatten()
            .filter(|item| item.state == State::Open)
            .map(|item| item.id)
            .collect();
        self.offers.change(|book| {
            book.declined.remove(&project);
            let closed = |mark: &Mark| !open.contains(&mark.item);
            if book.offered.get(&project).is_some_and(closed) {
                book.offered.remove(&project);
            }
        });
    }
}

impl ChecksAsks {
    fn open_offers(&self, inbox: &InboxOps) -> HashSet<String> {
        inbox
            .items()
            .into_iter()
            .filter(|i| i.state == State::Open && i.id.starts_with(ITEM_PREFIX))
            .map(|i| i.id)
            .collect()
    }

    fn open_setup(&self, project: &str, fits: impl Fn(&Consent) -> bool) -> Option<Consent> {
        let target = format!("{project}#setup");
        let now = self.consent.now();
        self.consent
            .store()
            .open_rows()
            .unwrap_or_default()
            .into_iter()
            .find(|r| {
                (r.kind == CHECKS_APPROVE || r.kind == CHECKS_SETUP)
                    && r.target == target
                    && r.state.open()
                    && r.expires_ms > now
                    && fits(r)
            })
    }

    fn set_up_already(&self, root: &Path) -> Option<bool> {
        let (loaded, _) = self.checks.nightly.configuration(root);
        self.missing(root, &loaded, None, None)
            .ok()
            .map(|m| m.is_empty())
    }

    pub(super) fn offer_target(&self, folder: &Path) -> Option<(PathBuf, String, bool)> {
        let home = self.checks.sets.home.as_deref();
        let temp_roots = self.checks.offers.temp_roots();
        let root = resolve_project(folder, home, &temp_roots)?;
        match probe_under(&root, CONFIG_PATH, MAX_CONFIG_BYTES as usize) {
            Probe::File(bytes) => Some((root, config::sha256_hex(&bytes), false)),
            Probe::Missing => {
                if !write_under::SUPPORTED
                    || is_excluded_folder(&root, home, &temp_roots)
                    || crate::checks_gate::project_of(folder).is_some()
                {
                    return None;
                }
                let hash = self.checks.offers.draft_hash(&root)?;
                Some((root, hash, true))
            }
            _ => None,
        }
    }

    pub(crate) fn offer_tick(&self, folders: &[PathBuf]) -> Vec<String> {
        let Some(inbox) = self.checks.gate.inbox.get() else {
            return Vec::new();
        };
        let mut targets: BTreeMap<String, (PathBuf, String, bool)> = BTreeMap::new();
        for f in folders {
            if let Some((root, hash, is_draft)) = self.offer_target(f.as_path()) {
                let key = offer_key(&root);
                targets.entry(key).or_insert((root, hash, is_draft));
            }
        }
        self.fold_worktrees(inbox, folders);
        let states: HashMap<String, State> = inbox
            .items()
            .into_iter()
            .filter(|i| i.id.starts_with(ITEM_PREFIX))
            .map(|i| (i.id, i.state))
            .collect();
        self.withdraw_gone(inbox, &states);
        targets
            .into_values()
            .filter_map(|(root, hash, is_draft)| {
                self.offer_one(inbox, &states, &root, hash, is_draft)
            })
            .collect()
    }

    fn offer_one(
        &self,
        inbox: &InboxOps,
        states: &HashMap<String, State>,
        root: &Path,
        hash: String,
        is_draft: bool,
    ) -> Option<String> {
        let project = offer_key(root);
        let folder = Some(root.display().to_string()).filter(|folder| *folder != project);
        let same = |m: &Mark| folder.is_some() || m.hash == hash;
        if !is_draft {
            self.checks.inherit(root);
        }
        let book = self.checks.offers.book();
        if book.declined.get(&project).is_some_and(same) {
            return None;
        }
        let earlier = book.offered.get(&project);
        let state = |m: &Mark| states.get(&m.item).copied();
        if let Some(mark) = earlier.filter(|m| same(m)) {
            match state(mark) {
                Some(State::Open) => {
                    if !is_draft && self.set_up_already(root)? {
                        inbox.withdraw(&mark.item);
                        self.offer_not_now(root, &hash, &mark.item);
                    } else if !lock(&self.checks.offers.bound).contains(&mark.item) {
                        self.raise_offer(inbox, Path::new(mark.place(&project)), mark);
                    }
                    return None;
                }
                Some(State::Answered) => return None,
                _ => {}
            }
        }
        if !is_draft && self.set_up_already(root)? {
            if let Some(mark) = earlier.filter(|m| same(m)) {
                self.offer_not_now(root, &hash, &mark.item);
            }
            return None;
        }
        let waiting = self.checks.pending_setup(root);
        if waiting.is_some_and(|pending| !pending.no_hook) {
            return None;
        }
        if self
            .open_setup(&root.display().to_string(), |_| true)
            .is_some()
        {
            return None;
        }
        if let Some(old) = earlier.filter(|m| state(m) == Some(State::Open)) {
            inbox.withdraw(&old.item);
        }
        let raised = book.raised.saturating_add(1);
        let mark = Mark {
            item: item_id(&project, &hash, raised),
            hash,
            at: (self.checks.clock)(),
            draft: is_draft,
            folder: folder.clone(),
        };
        let open = self.raise_offer(inbox, root, &mark);
        self.checks.offers.change(|b| {
            b.raised = b.raised.max(raised);
            if open {
                keep(&mut b.offered, &project, mark.clone());
            }
        });
        open.then_some(mark.item)
    }

    fn withdraw_gone(&self, inbox: &InboxOps, states: &HashMap<String, State>) {
        let book = self.checks.offers.book();
        let offered: Vec<(String, String)> = book
            .offered
            .iter()
            .filter(|(project, mark)| gone(mark.place(project)))
            .map(|(project, mark)| (project.clone(), mark.item.clone()))
            .collect();
        let declined: Vec<String> = book
            .declined
            .keys()
            .filter(|project| gone(project) && main_root(Path::new(project)).is_none())
            .cloned()
            .collect();
        for (_, item) in &offered {
            if states.get(item) == Some(&State::Open) {
                inbox.withdraw(item);
            }
        }
        if !offered.is_empty() || !declined.is_empty() {
            self.checks.offers.change(|b| {
                for (project, _) in &offered {
                    b.offered.remove(project);
                }
                for project in &declined {
                    b.declined.remove(project);
                }
            });
        }
        let now = self.consent.now();
        for row in self.consent.store().open_rows().unwrap_or_default() {
            let waiting = matches!(row.state, ConsentState::Waiting | ConsentState::Opened);
            let project = row.change["project"].as_str().unwrap_or_default();
            if (row.kind == CHECKS_APPROVE || row.kind == CHECKS_SETUP)
                && waiting
                && row.expires_ms > now
                && (gone(project) || crate::checks_fold::project_of_worktree(project).is_some())
            {
                self.consent.withdraw_use(&row);
            }
        }
        self.checks.forget_copies(gone);
        if let Some(store) = &self.checks.gate.pending {
            for project in store.keys() {
                if gone(&project) {
                    let _ = store.remove(&project);
                }
            }
        }
        lock(&self.checks.offers.draft_cache).retain(|root, _| !gone(&root.display().to_string()));
    }

    fn raise_offer(&self, inbox: &InboxOps, root: &Path, mark: &Mark) -> bool {
        let name = root
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| root.display().to_string());
        let responder = Arc::new(OfferAnswer {
            asks: self.me.clone(),
            root: root.to_path_buf(),
            hash: mark.hash.clone(),
            why: Why::default(),
        });
        let folder = root.display().to_string();
        inbox.raise(offer_item(&name, &folder, mark), Some(responder));
        let open = inbox
            .items()
            .iter()
            .any(|i| i.id == mark.item && i.state == State::Open);
        if open {
            lock(&self.checks.offers.bound).insert(mark.item.clone());
        }
        open
    }

    pub(crate) fn mark_offer_handled(&self, root: &Path, hash: &str, item: &str) {
        let project = offer_key(root);
        let mark = Mark {
            hash: hash.to_string(),
            item: item.to_string(),
            at: (self.checks.clock)(),
            draft: false,
            folder: None,
        };
        self.checks
            .offers
            .change(|b| keep(&mut b.declined, &project, mark));
    }

    pub(crate) fn offer_not_now(&self, root: &Path, hash: &str, item: &str) {
        self.checks.clear_pending_setup(root);
        self.mark_offer_handled(root, hash, item);
    }

    pub(crate) fn offer_set_up(&self, root: &Path) -> Result<Value, ApiError> {
        self.set_up_from(root, None)
    }

    pub(super) fn set_up_from(&self, root: &Path, lesson: Option<&str>) -> Result<Value, ApiError> {
        let project = root.display().to_string();
        let whole =
            |row: &Consent| row.change["action"] == "setup_parts" && row.change["narrowed"] != true;
        let starts_with_it = |row: &Consent| {
            let part = row.parts.as_ref().map(|parts| &parts[0]);
            let is_it = |id| part.is_some_and(|p| p["job"] == id && p["ticked"] == json!(true));
            lesson.is_none_or(is_it)
        };
        if let Some(row) = self.open_setup(&project, |row| whole(row) && starts_with_it(row)) {
            return Ok(shown(&self.consent, &row));
        }
        let target = format!("{project}#setup");
        let session = format!(
            "notchling-checks:{}",
            &config::sha256_hex(target.as_bytes())[..16]
        );
        let own = |row: &Consent| row.session.as_deref() == Some(session.as_str());
        let before = self.open_setup(&project, |row| whole(row) && own(row));
        let _own = bind_identity(Some(AgentIdentity {
            tool: AgentTool::Notchling,
            session: Some(session.clone()),
            verified: true,
            root: Some(project.clone()),
            folder: None,
            organization: None,
            cmd_hash: None,
            out_hash: None,
        }));
        let caller = Caller {
            tier: Tier::App,
            client: ClientKind::App,
            peer: None,
            pid: Some(std::process::id()),
        };
        let mut args = json!({"path": project, "withParts": true});
        if let Some(lesson) = lesson {
            args["lesson"] = json!(lesson);
        }
        let asked = self.setup_request(&caller, &args);
        if let Some(before) = before.filter(|_| asked.is_ok()) {
            self.consent.withdraw_use(&before);
        }
        match asked {
            Err(e)
                if e.data
                    .as_ref()
                    .is_some_and(|d| d["reason"] == "already_set_up") =>
            {
                Ok(json!({"setUp": true}))
            }
            other => other,
        }
    }

    pub(super) fn offers_list(&self, args: &Value) -> Result<Value, ApiError> {
        let only = crate::checks_ops::project_path(args)?.map(|p| offer_key(&p));
        let open = self
            .checks
            .gate
            .inbox
            .get()
            .map(|inbox| self.open_offers(inbox))
            .unwrap_or_default();
        let offers: Vec<Value> = self
            .checks
            .offers
            .book()
            .offered
            .into_iter()
            .filter(|(p, _)| only.as_deref().is_none_or(|o| o == p.as_str()))
            .filter(|(_, m)| open.contains(&m.item))
            .map(|(key, m)| {
                let root = PathBuf::from(m.place(&key));
                let (loaded, _) = self.checks.nightly.configuration(&root);
                let missing = if m.draft {
                    Some(json!({
                        "writeFile": true,
                        "sets": ["fast"],
                        "gate": true,
                        "hook": self.checks.hook_missing(),
                    }))
                } else {
                    self.missing(&root, &loaded, None, None).ok().map(|need| {
                        let sets: Vec<&str> = need.sets.iter().map(|(n, _)| n.as_str()).collect();
                        json!({"sets": sets, "gate": need.gate.is_some(), "hook": need.hook})
                    })
                };
                json!({
                    "project": m.place(&key),
                    "hash": m.hash,
                    "item": m.item,
                    "offeredMs": m.at,
                    "draft": m.draft,
                    "missing": missing,
                })
            })
            .collect();
        Ok(json!({"offers": offers}))
    }
}

#[cfg(test)]
#[path = "offers_tests.rs"]
mod checks_offers_tests;

#[cfg(all(test, unix))]
#[path = "one_project_tests.rs"]
mod checks_one_project_tests;
