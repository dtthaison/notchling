use crate::accounts_login::{Check, Why};
use crate::acting_ops::{now_ms, ActingOps, NoLog};
use crate::limits_ops::SYNC_EVERY;
use crate::providers_record::Recorder;
use crate::switches::SwitchFlag;
use notchling_engine::accounts::claude::{
    ClaudeAccounts, LoginSeat, SeatLogin, SeatState, SwitchWhy, UsageToken,
};
use notchling_engine::accounts::http::{HttpRequest, USAGE_URL};
use notchling_engine::accounts::Secret;
use notchling_engine::control::job_state_path;
use notchling_engine::limits::paused::Paused;
use notchling_engine::limits::renew::{self, Claim, Claims, LoginRenewer, RenewState, Seat};
use notchling_engine::limits::report::{Bar, BarKind, Group, UsageReport};
use notchling_engine::limits::sources::{
    stopped_in, AccountInfo, ClaudeSource, LaneInfo, LimitWhy, ProviderAccountInfo, ProviderSource,
    StoppedJob, StoppedJobs, SwitchRefusal,
};
use notchling_engine::limits::usage::{parse_usage, AccountUsage};

use notchling_engine::providers::usage::{Kind, UsageReport as ProviderReport};
use notchling_engine::providers::{AccountError, AccountProvider};

use notchling_engine::reply::plan as reply_plan;
use notchling_engine::sessions::AgentTarget;
use notchling_locale::accounts as words;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_secs() -> f64 {
    now_ms() as f64 / 1000.0
}

pub struct ClaudeLimits {
    accounts: Arc<SwitchFlag>,
    store: Arc<ClaudeAccounts>,
    usage: Mutex<HashMap<String, AccountUsage>>,
    errors: Mutex<HashMap<String, String>>,
    expired: Mutex<BTreeSet<String>>,
    unknown: Mutex<BTreeSet<String>>,
    renewal: Mutex<HashMap<String, (RenewState, f64)>>,
    asked_sign_in: Mutex<HashMap<String, f64>>,
    rechecks: Mutex<HashMap<String, Recheck>>,
    renewer: Option<Arc<dyn LoginRenewer>>,
    claims: Claims,
    jobs: Option<(
        PathBuf,
        Arc<dyn notchling_engine::delegate::claude_jobs::Pids>,
    )>,
    now: Arc<dyn Fn() -> f64 + Send + Sync>,
}

struct Failure {
    why: String,
    expired: bool,
    expired_in_use: bool,
    transient: bool,
    unknown: bool,
    token: Option<u64>,
    other: Option<Why>,
}

type Read = Result<Option<UsageToken>, notchling_engine::accounts::claude::AccountError>;

struct Recheck {
    hash: Option<u64>,
    wait: f64,
    next: f64,
}

const RECHECK_MIN: f64 = 10.0;
const RECHECK_MAX: f64 = 300.0;
const LOGIN_FAILED_FOR: f64 = 3600.0;

fn token_hash(token: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    token.hash(&mut hasher);
    hasher.finish()
}

impl Failure {
    fn new(why: &str) -> Failure {
        Failure {
            why: why.into(),
            expired: false,
            expired_in_use: false,
            transient: false,
            unknown: false,
            token: None,
            other: None,
        }
    }

    fn not_known(why: &str) -> Failure {
        Failure {
            transient: true,
            unknown: true,
            ..Failure::new(why)
        }
    }
}

impl ClaudeLimits {
    pub fn new(accounts: Arc<SwitchFlag>, store: Arc<ClaudeAccounts>) -> ClaudeLimits {
        ClaudeLimits {
            accounts,
            store,
            usage: Mutex::new(HashMap::new()),
            errors: Mutex::new(HashMap::new()),
            expired: Mutex::new(BTreeSet::new()),
            unknown: Mutex::new(BTreeSet::new()),
            renewal: Mutex::new(HashMap::new()),
            asked_sign_in: Mutex::new(HashMap::new()),
            rechecks: Mutex::new(HashMap::new()),
            renewer: None,
            claims: Claims::default(),
            jobs: None,
            now: Arc::new(now_secs),
        }
    }

    pub fn with_renewer(mut self, renewer: Arc<dyn LoginRenewer>) -> ClaudeLimits {
        self.renewer = Some(renewer);
        self
    }

    pub fn with_clock(mut self, now: Arc<dyn Fn() -> f64 + Send + Sync>) -> ClaudeLimits {
        self.now = now;
        self
    }

    pub fn with_jobs(
        mut self,
        file: PathBuf,
        pids: Arc<dyn notchling_engine::delegate::claude_jobs::Pids>,
    ) -> ClaudeLimits {
        self.jobs = Some((file, pids));
        self
    }

    fn in_use(&self, id: &str) -> bool {
        self.store.snapshot().active.as_deref() == Some(id)
            || self.store.lanes().iter().any(|l| l.account_id == id)
    }

    fn expired_failure(&self, id: &str) -> Failure {
        if self.in_use(id) {
            Failure {
                expired: true,
                expired_in_use: true,
                ..Failure::new(
                    "Its login has expired. Claude Code renews it the next time it runs.",
                )
            }
        } else {
            Failure {
                expired: true,
                ..Failure::new("The saved login has expired. Add the account again to sign in.")
            }
        }
    }

    fn fetch(&self, id: &str, now: f64) -> Result<AccountUsage, Failure> {
        self.fetch_with(id, self.store.usage_token(id), now)
    }

    fn fetch_with(&self, id: &str, token: Read, now: f64) -> Result<AccountUsage, Failure> {
        let token = match token {
            Ok(Some(token)) => token,
            Ok(None) => return Err(self.expired_failure(id)),
            Err(_) => return Err(Failure::not_known("The login couldn't be read.")),
        };
        self.call(id, &token, now)
    }

    fn call(&self, id: &str, token: &UsageToken, now: f64) -> Result<AccountUsage, Failure> {
        let usage = self.ask(id, &token.secret, now)?;
        self.prove(id, token)?;
        Ok(usage)
    }

    fn prove(&self, id: &str, token: &UsageToken) -> Result<(), Failure> {
        let hash = Some(token_hash(token.secret.expose()));
        let whose = match token.in_seat {
            true => self.store.whose(id, &token.secret),
            false => self.store.whose_saved(id, &token.secret),
        };
        match whose {
            SeatLogin::Own => Ok(()),
            SeatLogin::Other { .. } if !token.in_seat => Err(self.expired_failure(id)),
            SeatLogin::Other { got, wanted } => {
                let why = words::login_other_account(&got, &wanted);
                Err(Failure {
                    expired_in_use: true,
                    token: hash,
                    other: Some(Why::other_account(&why)),
                    ..Failure::new(&why)
                })
            }
            _ => Err(Failure {
                token: hash,
                ..Failure::not_known(words::login_owner_unknown())
            }),
        }
    }

    fn ask(&self, id: &str, token: &Secret, now: f64) -> Result<AccountUsage, Failure> {
        let reply = self
            .store
            .env()
            .http
            .send(&HttpRequest::get(USAGE_URL, token));
        let turned_down = matches!(reply.status, 401 | 403);
        if turned_down || reply.status == 200 {
            self.store.token_answered(token, !turned_down);
        }
        match reply.json_ok() {
            Some(json) => Ok(parse_usage(&Value::Object(json), now)),
            None if reply.status == 0 => Err(Failure {
                transient: true,
                ..Failure::new("No answer from Anthropic. Try Refresh again.")
            }),
            None if turned_down => Err(Failure {
                token: Some(token_hash(token.expose())),
                ..self.expired_failure(id)
            }),
            None => Err(Failure {
                transient: reply.status == 429 || reply.status >= 500,
                ..Failure::new(&format!(
                    "Anthropic answered with an error ({}).",
                    reply.status
                ))
            }),
        }
    }

    fn read(&self, id: &str, now: f64) {
        let result = self.fetch(id, now);
        self.settle(id, now, result);
    }

    fn settle(&self, id: &str, now: f64, result: Result<AccountUsage, Failure>) {
        match result {
            Ok(usage) => {
                lock(&self.usage).insert(id.to_string(), usage);
                lock(&self.errors).remove(id);
                lock(&self.unknown).remove(id);
                lock(&self.asked_sign_in).remove(id);
                lock(&self.rechecks).remove(id);
                self.pause_for_places(id);
            }
            Err(failure) => {
                lock(&self.errors).insert(id.to_string(), failure.why);
                let mut expired = lock(&self.expired);
                if failure.expired_in_use {
                    expired.insert(id.to_string());
                } else if !failure.transient {
                    expired.remove(id);
                }
                drop(expired);
                if failure.unknown {
                    lock(&self.unknown).insert(id.to_string());
                } else {
                    lock(&self.unknown).remove(id);
                }
                match failure.token {
                    hash if hash.is_some() || failure.unknown => self.back_off(id, hash, now),
                    None if !failure.transient => {
                        lock(&self.rechecks).remove(id);
                    }
                    _ => {}
                }
            }
        }
    }

    fn pause_for_places(&self, id: &str) {
        match self.store.refused_somewhere(id) {
            Ok(true) => {
                lock(&self.expired).insert(id.to_string());
            }
            Ok(false) => {
                lock(&self.expired).remove(id);
                lock(&self.renewal).remove(id);
            }
            Err(_) => {}
        }
    }

    fn back_off(&self, id: &str, hash: Option<u64>, now: f64) {
        let mut rechecks = lock(&self.rechecks);
        let wait = match rechecks.get(id) {
            Some(last) if last.hash == hash => (last.wait * 2.0).min(RECHECK_MAX),
            _ => RECHECK_MIN,
        };
        rechecks.insert(
            id.to_string(),
            Recheck {
                hash,
                wait,
                next: now + wait,
            },
        );
    }

    fn due(&self, id: &str, hash: u64, now: f64) -> bool {
        lock(&self.rechecks)
            .get(id)
            .is_none_or(|last| last.hash != Some(hash) || now >= last.next)
    }

    fn unread_waits(&self, id: &str, now: f64) -> bool {
        lock(&self.rechecks)
            .get(id)
            .is_some_and(|last| last.hash.is_none() && now < last.next)
    }

    pub fn read_login(&self, id: &str, seat: &LoginSeat) -> Check {
        if let Err(off) = self.accounts.check() {
            return Check::Unreadable(Why::plain(&off.message));
        }
        let _ = self.store.sync();
        if let Some(why) = self.moved(id, seat) {
            return Check::NotHere(why);
        }
        let now = (self.now)();
        let token = self.store.seat_token(id, seat);
        let usage = match self.fetch_with(id, token, now) {
            Ok(usage) => usage,
            Err(failure) => {
                let said = match &failure.other {
                    Some(why) => Check::NotHere(why.clone()),
                    None if failure.expired => Check::Expired,
                    None => Check::Unreadable(Why::plain(&failure.why)),
                };
                self.settle(id, now, Err(failure));
                return said;
            }
        };
        match self.store.seat_login(id, seat) {
            Ok(SeatLogin::Own) => {
                self.settle(id, now, Ok(usage));
                self.login_worked(id);
                Check::Good
            }
            Ok(SeatLogin::SignedOut) => Check::Expired,
            Ok(SeatLogin::Other { got, wanted }) => Check::NotHere(Why::other_account(
                &words::login_other_account(&got, &wanted),
            )),
            Ok(SeatLogin::Moved) => Check::NotHere(Why::plain(words::login_moved())),
            Ok(SeatLogin::Unknown) => Check::Unreadable(Why::plain(words::login_owner_unknown())),
            Err(why) => Check::Unreadable(Why::private(&why.0)),
        }
    }

    fn moved(&self, id: &str, seat: &LoginSeat) -> Option<Why> {
        if let LoginSeat::Lane(name) = seat {
            let lanes = self.store.lanes();
            let held = lanes.iter().any(|l| l.account_id == id && l.name == *name);
            return (!held).then(|| Why::plain(words::login_moved()));
        }
        let snap = self.store.snapshot();
        let active = snap.active.filter(|active| active != id)?;
        let email = |id: &str| {
            let saved = snap.accounts.iter().find(|a| a.id == id);
            saved.map(|a| a.email.clone()).unwrap_or_default()
        };
        let (got, wanted) = (email(&active), email(id));
        Some(Why::other_account(&words::login_other_account(
            &got, &wanted,
        )))
    }

    pub fn claim(&self, config_dir: Option<&str>) -> Option<Claim> {
        self.claims.take(config_dir)
    }

    pub fn seat_busy(&self, config_dir: Option<&str>) -> bool {
        self.renewer
            .as_deref()
            .is_none_or(|renewer| renewer.busy(config_dir))
            || self.store.login_shared(config_dir).unwrap_or(true)
    }

    pub fn renew_seat(&self, config_dir: Option<&str>) {
        if let Some(renewer) = self.renewer.as_deref() {
            let _ = renewer.renew(config_dir);
        }
    }

    fn seats(&self) -> Vec<Seat> {
        let main = self.store.snapshot().active.map(|account| Seat {
            account,
            config_dir: None,
        });
        let lanes = self.store.lanes().into_iter().map(|l| Seat {
            account: l.account_id,
            config_dir: Some(l.path),
        });
        main.into_iter().chain(lanes).collect()
    }

    fn seat_state(&self, seat: &Seat) -> Option<SeatState> {
        let place = self.login_seat(seat)?;
        self.store.seat_state(&seat.account, &place).ok().flatten()
    }

    fn login_seat(&self, seat: &Seat) -> Option<LoginSeat> {
        let Some(path) = &seat.config_dir else {
            return Some(LoginSeat::Main);
        };
        let lanes = self.store.lanes();
        let lane = lanes.into_iter().find(|lane| lane.path == *path)?;
        Some(LoginSeat::Lane(lane.name))
    }

    fn renew_expired(&self) {
        let Some(renewer) = self.renewer.as_deref() else {
            return;
        };
        let expired = lock(&self.expired).clone();
        let broken = |seat: &Seat| match self.seat_state(seat) {
            Some(SeatState::Expired | SeatState::Refused) => true,
            Some(SeatState::Others) => expired.contains(&seat.account),
            Some(SeatState::Works) | None => false,
        };
        let mut picked: BTreeMap<String, Vec<(Seat, Claim)>> = BTreeMap::new();
        for seat in renew::targets(&self.seats(), broken, |dir| self.seat_busy(dir)) {
            let dir = seat.config_dir.as_deref();
            let Some(claim) = self.claim(dir) else {
                continue;
            };
            if !self.seat_busy(dir) {
                let account = seat.account.clone();
                picked.entry(account).or_default().push((seat, claim));
            }
        }
        if picked.is_empty() {
            return;
        }
        lock(&self.renewal).extend(
            picked
                .keys()
                .map(|account| (account.clone(), (RenewState::Renewing, 0.0))),
        );
        std::thread::scope(|scope| {
            for (account, seats) in picked {
                scope.spawn(move || self.renew_places(renewer, &account, &seats));
            }
        });
    }

    fn renew_places(&self, renewer: &dyn LoginRenewer, account: &str, seats: &[(Seat, Claim)]) {
        let mut ran = true;
        for (seat, _) in seats {
            ran &= renewer.renew(seat.config_dir.as_deref()).is_ok();
        }
        self.read(account, (self.now)());
        let read_failed = lock(&self.errors).contains_key(account);
        let mut stuck = false;
        for (seat, _) in seats.iter().filter(|_| !read_failed) {
            if self.seat_state(seat) != Some(SeatState::Expired) {
                continue;
            }
            if let Some(place) = self.login_seat(seat) {
                stuck |= self.store.refuse_seat(account, &place).is_ok();
            }
        }
        if stuck {
            self.pause_for_places(account);
        }
        let at = (self.now)();
        let still_expired = lock(&self.expired).contains(account);
        let mut renewal = lock(&self.renewal);
        if stuck || (read_failed && (!ran || still_expired)) {
            renewal.insert(account.to_string(), (RenewState::Failed, at));
        } else {
            renewal.remove(account);
        }
    }

    fn recheck_expired(&self) {
        if !self.accounts.is_on() {
            return;
        }
        let expired = lock(&self.expired).clone();
        let mut unknown = lock(&self.unknown).clone();
        if !unknown.is_empty() {
            let listed: BTreeSet<String> =
                self.store.saved_list().into_iter().map(|a| a.id).collect();
            unknown.retain(|id| listed.contains(id));
        }
        for id in expired.union(&unknown) {
            let now = (self.now)();
            let asked = unknown.contains(id);
            if !asked && !lock(&self.errors).contains_key(id) {
                self.pause_for_places(id);
                continue;
            }
            if self.unread_waits(id, now) {
                continue;
            }
            match self.store.usage_token(id) {
                Ok(None) if !asked => continue,
                Ok(Some(token)) if !self.due(id, token_hash(token.secret.expose()), now) => {
                    continue
                }
                _ => {}
            }
            if asked {
                let _ = self.store.sync();
            }
            self.read(id, now);
        }
    }

    fn sync_with(&self, force: bool) {
        if !self.accounts.is_on() {
            return;
        }
        let _ = self.store.sync();
        let now = (self.now)();
        if force {
            lock(&self.renewal).clear();
        }
        for account in self.store.saved_list() {
            if !self.accounts.is_on() {
                return;
            }
            if account.needs_login {
                lock(&self.usage).remove(&account.id);
                lock(&self.errors).remove(&account.id);
                lock(&self.expired).remove(&account.id);
                lock(&self.unknown).remove(&account.id);
                lock(&self.renewal).remove(&account.id);
                lock(&self.asked_sign_in).remove(&account.id);
                continue;
            }
            let due = force
                || lock(&self.usage)
                    .get(&account.id)
                    .is_none_or(|u| now - u.fetched >= SYNC_EVERY);
            if due {
                self.read(&account.id, now);
            }
        }
        if force {
            self.renew_expired();
        }
    }
}

impl ClaudeSource for ClaudeLimits {
    fn events(&self) -> &dyn notchling_events::Emit {
        self.store.env().events.as_ref()
    }

    fn sync_usage(&self) {
        self.sync_with(false);
    }

    fn sync_usage_now(&self) {
        self.sync_with(true);
    }

    fn recheck_logins(&self) {
        self.recheck_expired();
    }

    fn usage_error(&self, id: &str) -> Option<String> {
        lock(&self.errors).get(id).cloned()
    }

    fn renewal(&self, id: &str) -> Option<RenewState> {
        let now = (self.now)();
        let holds = |at: f64| now - at < LOGIN_FAILED_FOR;
        if lock(&self.asked_sign_in)
            .get(id)
            .is_some_and(|at| holds(*at))
        {
            return Some(RenewState::Failed);
        }
        lock(&self.renewal)
            .get(id)
            .filter(|(state, at)| *state != RenewState::Failed || holds(*at))
            .map(|(state, _)| *state)
    }

    fn sign_in_failed(&self, id: &str) {
        let at = (self.now)();
        lock(&self.asked_sign_in).insert(id.to_string(), at);
    }

    fn login_worked(&self, id: &str) {
        lock(&self.asked_sign_in).remove(id);
        let mut renewal = lock(&self.renewal);
        if matches!(renewal.get(id), Some((RenewState::Failed, _))) {
            renewal.remove(id);
        }
    }

    fn paused(&self, id: &str) -> Option<Paused> {
        if !lock(&self.expired).contains(id) {
            return None;
        }
        let fetched = lock(&self.usage).get(id).map(|u| u.fetched);
        Some(Paused::login_expired(fetched))
    }

    fn accounts(&self) -> Vec<AccountInfo> {
        self.store
            .saved_list()
            .into_iter()
            .map(|a| AccountInfo {
                id: a.id,
                email: a.email,
                needs_login: a.needs_login,
            })
            .collect()
    }

    fn active_id(&self) -> Option<String> {
        self.store.snapshot().active
    }

    fn usage(&self, id: &str) -> Option<AccountUsage> {
        lock(&self.usage).get(id).cloned()
    }

    fn lanes(&self) -> Vec<LaneInfo> {
        self.store
            .lanes()
            .into_iter()
            .map(|l| LaneInfo {
                name: l.name,
                path: l.path,
                account_id: l.account_id,
                email: l.email,
                temporary: l.temporary,
            })
            .collect()
    }

    fn switch_to(&self, id: &str) -> Result<(), String> {
        self.accounts.check().map_err(|e| e.message)?;
        self.store.switch_to(id).map(|_| ()).map_err(|e| e.0)
    }

    fn switch_for_limit(&self, id: &str, why: &LimitWhy) -> Result<(), String> {
        self.accounts.check().map_err(|e| e.message)?;
        self.store
            .switch_for(id, &SwitchWhy::limit(why.window, why.used_pct))
            .map(|_| ())
            .map_err(|e| e.0)
    }

    fn switch_lane(&self, lane: &str, to: &str) -> Result<(), String> {
        self.accounts.check().map_err(|e| e.message)?;
        self.store
            .switch_lane_for_limit(lane, to)
            .map(|_| ())
            .map_err(|e| e.0)
    }

    fn sync_lane_login(&self, id: &str) -> Result<bool, String> {
        self.accounts.check().map_err(|e| e.message)?;
        self.store.sync_lane_login(id).map_err(|e| e.0)
    }

    fn acting(&self) -> bool {
        self.accounts.check().is_ok()
    }

    fn open_temporary_lane(&self, id: &str) -> Result<LaneInfo, String> {
        self.accounts.check().map_err(|e| e.message)?;
        self.store
            .open_temporary_lane(id)
            .map(|l| LaneInfo {
                name: l.name,
                path: l.path,
                account_id: l.account_id,
                email: l.email,
                temporary: l.temporary,
            })
            .map_err(|e| e.0)
    }

    fn close_temporary_lane(&self, name: &str) -> Result<bool, String> {
        self.accounts.check().map_err(|e| e.message)?;
        self.store.close_temporary_lane(name).map_err(|e| e.0)
    }

    fn mark_temporary_lane(&self, name: &str, account: &str) -> Result<bool, String> {
        self.accounts.check().map_err(|e| e.message)?;
        self.store
            .mark_lane_temporary(name, account)
            .map_err(|e| e.0)
    }

    fn main_login_busy(&self) -> bool {
        self.jobs.as_ref().is_some_and(|(file, pids)| {
            notchling_engine::delegate::claude_jobs::main_login_busy(
                file,
                (self.now)(),
                pids.as_ref(),
            )
        })
    }
}

pub struct ProviderLimits {
    accounts: Arc<SwitchFlag>,
    provider: Arc<dyn AccountProvider>,
    switch: Option<SwitchFn>,
    recorder: Option<Arc<Recorder>>,
}

type SwitchFn = Box<dyn Fn(&str) -> Result<(), AccountError> + Send + Sync>;

impl ProviderLimits {
    pub fn new(accounts: Arc<SwitchFlag>, provider: Arc<dyn AccountProvider>) -> ProviderLimits {
        ProviderLimits {
            accounts,
            provider,
            switch: None,
            recorder: None,
        }
    }

    pub fn recording(mut self, recorder: Arc<Recorder>) -> ProviderLimits {
        self.recorder = Some(recorder);
        self
    }

    fn synced(&self) {
        if let Some(recorder) = &self.recorder {
            recorder.noticed(self.provider.as_ref());
        }
    }

    fn switch_as(&self, id: &str, why: SwitchWhy) -> Result<(), AccountError> {
        let work = || match &self.switch {
            Some(switch) => switch(id),
            None => self.provider.switch_for(id, &why),
        };
        match &self.recorder {
            Some(recorder) => recorder.switch(self.provider.as_ref(), id, why, work),
            None => work(),
        }
    }

    fn switch_refused(&self, id: &str, why: SwitchWhy) -> Result<(), SwitchRefusal> {
        self.accounts.check().map_err(|e| SwitchRefusal {
            message: e.message,
            busy: false,
        })?;
        self.switch_as(id, why).map_err(|e| SwitchRefusal {
            message: e.message().to_string(),
            busy: e.is_busy(),
        })
    }

    pub fn with_switch(mut self, switch: SwitchFn) -> ProviderLimits {
        self.switch = Some(switch);
        self
    }
}

pub fn report_of(report: &ProviderReport) -> UsageReport {
    let kind = |k: Kind| match k {
        Kind::Session => BarKind::Session,
        Kind::Week => BarKind::Week,
        Kind::Other => BarKind::Other,
    };
    UsageReport {
        groups: report
            .groups
            .iter()
            .map(|g| Group {
                name: g.name.clone(),
                bars: g
                    .bars
                    .iter()
                    .map(|b| Bar {
                        label: b.label.clone(),
                        kind: kind(b.kind),
                        percent: b.percent,
                        resets_at: b.resets_at,
                        projected: b.projected,
                    })
                    .collect(),
            })
            .collect(),
        fetched: report.fetched,
    }
}

impl ProviderSource for ProviderLimits {
    fn sync_usage(&self) {
        if self.accounts.is_on() {
            self.provider.sync(false);
            self.synced();
        }
    }

    fn sync_usage_now(&self) {
        if self.accounts.is_on() {
            self.provider.sync(true);
            self.synced();
        }
    }

    fn follow_up(&self) {
        if self.accounts.is_on() {
            self.provider.follow_up();
        }
    }

    fn accounts(&self) -> Vec<ProviderAccountInfo> {
        self.provider
            .state()
            .accounts
            .into_iter()
            .map(|a| ProviderAccountInfo {
                id: a.id,
                email: a.email,
                needs_login: a.needs_login,
                switchable: a.switchable,
            })
            .collect()
    }

    fn active_id(&self) -> Option<String> {
        self.provider.state().active_id
    }

    fn usage_report(&self, id: &str) -> Option<UsageReport> {
        self.provider.usage_report(id).as_ref().map(report_of)
    }

    fn quota_reached(&self, id: &str) -> bool {
        self.provider
            .standing(id)
            .is_some_and(|s| s.reached.is_some())
    }

    fn switch_to(&self, id: &str) -> Result<(), String> {
        self.accounts.check().map_err(|e| e.message)?;
        self.switch_as(id, SwitchWhy::USER)
            .map_err(|e| e.message().to_string())
    }

    fn switch_checked(&self, id: &str) -> Result<(), SwitchRefusal> {
        self.switch_refused(id, SwitchWhy::USER)
    }

    fn switch_for_limit(&self, id: &str, why: &LimitWhy) -> Result<(), SwitchRefusal> {
        self.switch_refused(id, SwitchWhy::limit(why.window, why.used_pct))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct NudgeTiming {
    pub respawn_wait: Duration,
    pub poll: Duration,
    pub settle: Duration,
}

impl Default for NudgeTiming {
    fn default() -> Self {
        NudgeTiming {
            respawn_wait: Duration::from_secs(60),
            poll: Duration::from_secs(2),
            settle: Duration::from_secs(6),
        }
    }
}

pub struct SessionJobs {
    acting: Arc<ActingOps>,
    working: Arc<Mutex<HashSet<String>>>,
    timing: NudgeTiming,
}

impl SessionJobs {
    pub fn new(acting: Arc<ActingOps>) -> SessionJobs {
        SessionJobs {
            acting,
            working: Arc::new(Mutex::new(HashSet::new())),
            timing: NudgeTiming::default(),
        }
    }

    pub fn with_timing(mut self, timing: NudgeTiming) -> SessionJobs {
        self.timing = timing;
        self
    }

    fn restart(acting: &ActingOps, job_id: &str, text: &str, timing: NudgeTiming) {
        let state = job_state_path(&acting.roots, job_id);
        let stamp = || std::fs::metadata(&state).and_then(|m| m.modified()).ok();
        let before: Option<SystemTime> = stamp();
        if !acting.is_on() || acting.respawn(job_id).is_err() {
            return;
        }
        let deadline = std::time::Instant::now() + timing.respawn_wait;
        while std::time::Instant::now() < deadline && stamp() == before {
            std::thread::sleep(timing.poll);
        }
        std::thread::sleep(timing.settle);
        if !acting.is_on() {
            return;
        }
        let agent = acting
            .agents_now()
            .into_iter()
            .find(|a| matches!(&a.target, AgentTarget::Job(id) if id == job_id));
        if let Some(agent) = agent {
            let _ = acting.play(&agent, &reply_plan::reply(text), &mut NoLog);
        }
    }
}

impl StoppedJobs for SessionJobs {
    fn stopped(&self) -> Vec<StoppedJob> {
        stopped_in(&self.acting.agents_now())
    }

    fn nudge(&self, job_id: &str, text: &str) -> bool {
        if !self.acting.is_on() || !lock(&self.working).insert(job_id.to_string()) {
            return false;
        }
        let (acting, working, timing) = (self.acting.clone(), self.working.clone(), self.timing);
        let (job, text) = (job_id.to_string(), text.to_string());
        let spawned = std::thread::Builder::new()
            .name("limits-nudge".into())
            .spawn(move || {
                SessionJobs::restart(&acting, &job, &text, timing);
                lock(&working).remove(&job);
            });
        if spawned.is_err() {
            lock(&self.working).remove(job_id);
            return false;
        }
        true
    }
}

#[cfg(test)]
#[path = "owner_tests.rs"]
mod owner_tests;
#[cfg(test)]
#[path = "places_tests.rs"]
mod places_tests;
#[cfg(test)]
#[path = "renew_tests.rs"]
mod renew_tests;
#[cfg(test)]
#[path = "sources_tests.rs"]
mod tests;
