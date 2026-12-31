use crate::bots_publish::Keys;
use crate::bots_secret_notices::leak_item;
use crate::bots_verify::{AfterVerdict, Target, BOT};
use crate::bots_verify_repro::remote::project_organization;
use crate::inbox_ops::Responder;
use notchling_engine::forge::links;
use notchling_engine::forge::CheckRun;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State};
use notchling_locale as t;
use notchling_work::bots::publish::Failure;
use notchling_work::bots::publish_verdict::{github_failure, Move, VerdictPublisher, MISSING};
use notchling_work::bots::verdict_state::VerdictRow;
use notchling_work::bots::verify::Outcome;
use notchling_work::bots::verify_post::{draft, plan, Card, Draft, Plan, Posting};
use notchling_work::bots::verify_settings::VerifySettings;
use notchling_work::bots::verify_trust::{Confidence, Trust};
use notchling_work::bots::BotStore;
use notchling_work::github::issues::PlanningStatus;
use notchling_work::github::write::{repo_path, AppClient};
use notchling_work::github::{GitHub, Repo};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

pub const CARD_PREFIX: &str = "verify-post:";
pub const NOTICE_PREFIX: &str = "verify-post-notice:";
pub const DIGEST_PREFIX: &str = "verify-digest:";
const DIGEST_ROWS: u32 = 50;
pub const CARD_MS: i64 = 7 * DAY_MS;
pub const STATUS_MS: i64 = DAY_MS;
const DAY_MS: i64 = 86_400_000;
const MAY_ANSWER: [&str; 2] = ["mac", "phone"];
const CONNECTOR: &str = "github";

pub const POSTED: &str = "posted";
pub const CARD: &str = "card";
pub const HELD: &str = "held";
pub const SKIPPED: &str = "skipped";
pub const FAILED: &str = "failed";
pub const FAILS_TO_PAUSE: u32 = 3;

pub type Gate = Arc<dyn Fn() -> Result<(), Failure> + Send + Sync>;
pub type Leaks = Arc<dyn Fn(&str, &str) -> Vec<String> + Send + Sync>;
pub type Raise = Arc<dyn Fn(Item, Option<Arc<dyn Responder>>) + Send + Sync>;
pub type Withdraw = Arc<dyn Fn(&str) + Send + Sync>;
pub type Login = Arc<dyn Fn(&Target) -> Option<String> + Send + Sync>;
pub type Now = Arc<dyn Fn() -> i64 + Send + Sync>;

pub struct Ports {
    pub app: AppClient,
    pub keys: Arc<dyn Keys>,
    pub reads: Arc<dyn GitHub>,
    pub gate: Gate,
    pub login: Login,
    pub raise: Raise,
    pub withdraw: Withdraw,
    pub now: Now,
}

pub struct Poster {
    me: Weak<Poster>,
    store: Arc<BotStore>,
    ports: Ports,
    leaks: OnceLock<Leaks>,
    statuses: Mutex<HashMap<String, (i64, Vec<PlanningStatus>)>>,
    busy: Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn card_prefix(repo: &str, number: u64) -> String {
    format!("{CARD_PREFIX}{}#{number}@", repo.to_ascii_lowercase())
}

pub fn card_id(repo: &str, number: u64, asked_ms: i64) -> String {
    format!("{}{asked_ms}", card_prefix(repo, number))
}

fn held(reason: &str, now: i64) -> Posting {
    Posting {
        state: HELD.into(),
        reason: Some(reason.into()),
        changed_ms: now,
        ..Default::default()
    }
}

fn limit_word(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "comments" => t::bots::verify_limit_comments(),
        "status" => t::bots::verify_limit_status(),
        "cards" => t::bots::verify_limit_cards(),
        "labels" => t::bots::verify_limit_labels(),
        _ => return None,
    })
}

fn post_word(state: &str) -> &'static str {
    match state {
        POSTED => t::bots::verify_posted(),
        CARD => t::bots::verify_waiting(),
        SKIPPED => t::bots::verify_expired(),
        _ => t::bots::verify_held(),
    }
}

fn outcome_word(outcome: &str) -> &'static str {
    match Outcome::parse(outcome) {
        Some(Outcome::Duplicate) => t::bots::verify_outcome_duplicate(),
        Some(Outcome::Reproduced) => t::bots::verify_outcome_reproduced(),
        Some(Outcome::NotReproduced) => t::bots::verify_outcome_not_reproduced(),
        Some(Outcome::NeedsDetails) => t::bots::verify_outcome_needs_details(),
        Some(Outcome::NeedsMaintainer) => t::bots::verify_outcome_needs_maintainer(),
        Some(Outcome::Unverified) => t::bots::verify_outcome_unverified(),
        Some(Outcome::Fits) => t::bots::verify_outcome_fits(),
        Some(Outcome::NoFit) => t::bots::verify_outcome_no_fit(),
        Some(Outcome::Other) => t::bots::verify_outcome_other(),
        Some(Outcome::Failed) | None => t::bots::verify_outcome_failed(),
    }
}

fn rank(category: Option<&str>) -> u8 {
    match category {
        None | Some("backlog" | "triage") => 0,
        Some("planned" | "unstarted") => 1,
        Some("in_progress" | "started") => 2,
        Some(_) => 3,
    }
}

fn notice(id: String, title: String, detail: &str, now: i64) -> Item {
    Item {
        id,
        kind: Kind::Notice,
        title,
        detail: detail.to_string(),
        created_ms: now,
        expires_ms: Some(now + DAY_MS),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

impl Poster {
    pub fn new(store: Arc<BotStore>, ports: Ports) -> Arc<Poster> {
        Arc::new_cyclic(|me| Poster {
            me: me.clone(),
            store,
            ports,
            leaks: OnceLock::new(),
            statuses: Mutex::new(HashMap::new()),
            busy: Mutex::new(()),
        })
    }

    pub fn issue_status(
        &self,
        target: &Target,
        number: u64,
    ) -> Result<notchling_work::github::issues::IssueStatus, notchling_work::github::Error> {
        self.ports.reads.issue_status(&target.repo, number, false)
    }

    pub fn ports(&self) -> &Ports {
        &self.ports
    }

    pub fn bind_leaks(&self, leaks: Leaks) {
        let _ = self.leaks.set(leaks);
    }

    pub fn checks_leaks(&self) -> bool {
        self.leaks.get().is_some()
    }

    fn now(&self) -> i64 {
        (self.ports.now)()
    }

    fn settings(&self, project: &str) -> VerifySettings {
        self.store.verify_settings(project).unwrap_or_default()
    }

    fn open_cards(&self, project: &str) -> usize {
        self.store
            .verdict_cards()
            .unwrap_or_default()
            .iter()
            .filter(|r| r.project == project && r.posting.state == CARD)
            .count()
    }

    fn tell_limit(&self, target: &Target, reason: &str) {
        let Some(detail) = limit_word(reason) else {
            return;
        };
        let now = self.now();
        let id = format!(
            "{NOTICE_PREFIX}{}:{reason}:{}",
            target.repo.full().to_ascii_lowercase(),
            now / DAY_MS
        );
        let title = t::bots::verify_limit(&target.repo.full());
        (self.ports.raise)(notice(id, title, detail, now), None);
    }

    fn count_failure(&self, target: &Target) {
        let Ok(fails) = self.store.count_post_failure(&target.project) else {
            return;
        };
        if fails < FAILS_TO_PAUSE {
            return;
        }
        let _ = self.store.clear_post_failures(&target.project);
        if !self
            .store
            .set_bot_paused(BOT, &target.project)
            .unwrap_or(false)
        {
            return;
        }
        let now = self.now();
        let repo = target.repo.full();
        let id = format!("{NOTICE_PREFIX}{}:paused:{now}", repo.to_ascii_lowercase());
        let title = t::bots::verify_paused(&repo);
        (self.ports.raise)(notice(id, title, t::bots::verify_check_app(), now), None);
    }

    fn tell_missing(&self, target: &Target) {
        let now = self.now();
        let repo = target.repo.full();
        let id = format!("{NOTICE_PREFIX}{}:permission", repo.to_ascii_lowercase());
        let title = t::bots::verify_missing_permission(&repo);
        (self.ports.raise)(notice(id, title, t::bots::verify_check_app(), now), None);
    }

    fn planned(&self, target: &Target, before: Option<&VerdictRow>, row: &VerdictRow) -> Posting {
        let now = self.now();
        if let Some(old) = before.filter(|b| {
            let new_text = b.issue_hash != row.issue_hash;
            let asked_again = b.posting.state == CARD
                || (b.posting.allowed && row.outcome == Outcome::Fits.as_str());
            b.outcome == row.outcome
                && matches!(b.posting.state.as_str(), POSTED | CARD | SKIPPED)
                && !(new_text && asked_again)
        }) {
            return old.posting.clone();
        }
        let settings = self.settings(&target.project);
        let Some(outcome) = Outcome::parse(&row.outcome) else {
            return held("digest", now);
        };
        let trust = row
            .trust
            .as_deref()
            .and_then(Trust::parse)
            .unwrap_or(Trust::Stranger);
        let confidence = row
            .confidence
            .as_deref()
            .and_then(Confidence::parse)
            .unwrap_or(Confidence::Low);
        let decided = plan(settings.post, trust, confidence, outcome);
        if decided == Plan::Hold {
            return held(
                if settings.post.as_str() == "off" {
                    "off"
                } else {
                    "digest"
                },
                now,
            );
        }
        let Some(login) = (self.ports.login)(target) else {
            return held("no_app", now);
        };
        let Some(text) = draft(row, &login, None) else {
            return held("no_draft", now);
        };
        if decided == Plan::Auto {
            if self.store.paused(BOT, &target.project).unwrap_or(true) {
                return held("paused", now);
            }
            return self.send(target, row, &text);
        }
        if self.open_cards(&target.project) >= settings.cap("cards") as usize {
            self.tell_limit(target, "cards");
            return held("cards", now);
        }
        Posting {
            base: row.posting.base.clone(),
            state: CARD.into(),
            card: Some(Card {
                id: before
                    .filter(|b| b.posting.state == CARD && b.issue_hash == row.issue_hash)
                    .and_then(|b| b.posting.card.as_ref())
                    .filter(|c| c.expires_ms > now)
                    .map_or_else(|| card_id(&row.repo, row.number, now), |c| c.id.clone()),
                organization: project_organization(&self.store, &target.project),
                root: target.root.clone(),
                login,
                draft: text,
                expires_ms: now + CARD_MS,
                queueable: self.card_queueable(target, row),
            }),
            changed_ms: now,
            ..Default::default()
        }
    }

    pub fn send(&self, target: &Target, row: &VerdictRow, text: &Draft) -> Posting {
        let _busy = lock(&self.busy);
        let now = self.now();
        let organization = project_organization(&self.store, &target.project);
        let Some(leaks) = self.leaks.get() else {
            return held("no_leak_check", now);
        };
        let found = leaks(&organization, &text.body);
        if !found.is_empty() {
            for entry in found {
                (self.ports.raise)(leak_item(BOT, &entry, CONNECTOR, now), None);
            }
            return held("secret_in_body", now);
        }
        match self.write(target, &organization, row, text) {
            Ok(posting) => {
                if posting.state == POSTED {
                    let _ = self.store.clear_post_failures(&target.project);
                }
                posting
            }
            Err(failure) => {
                let reason = failure.reason();
                if failure == MISSING {
                    self.tell_missing(target);
                    return held(reason, now);
                }
                if limit_word(reason).is_some() {
                    self.tell_limit(target, reason);
                    return held(reason, now);
                }
                self.count_failure(target);
                Posting {
                    base: row.posting.base.clone(),
                    state: FAILED.into(),
                    reason: Some(reason.into()),
                    changed_ms: now,
                    ..Default::default()
                }
            }
        }
    }

    fn project_of(&self, repo: &Repo) -> Option<String> {
        let full = repo.full();
        self.store
            .list_instances(None, None)
            .ok()?
            .into_iter()
            .filter(|i| i.bot == BOT)
            .map(|i| i.project)
            .find(|project| {
                self.store
                    .project_repo(project)
                    .ok()
                    .flatten()
                    .is_some_and(|row| row.repo.eq_ignore_ascii_case(&full))
            })
    }

    pub fn post_check_run(&self, repo: &Repo, run: &CheckRun) -> Result<(), Failure> {
        let project = self
            .project_of(repo)
            .ok_or(Failure::Refused("no_project"))?;
        let organization = project_organization(&self.store, &project);
        let repo_text = repo.full();
        let item = format!("{}@{}", repo_text.to_ascii_lowercase(), run.head_sha);
        let gate = || (self.ports.gate)();
        let token = self.ports.app.token_for::<Failure>(
            &organization,
            repo,
            Duration::ZERO,
            || self.ports.keys.jwt(&project, &item, &repo_text, "write"),
            gate,
        )?;
        let mut body = json!({
            "name": run.name,
            "head_sha": run.head_sha,
            "status": "completed",
            "conclusion": run.conclusion.as_str(),
            "output": {"title": run.title, "summary": run.summary},
        });
        if run.details_url.starts_with("https://") {
            body["details_url"] = json!(run.details_url);
        }
        let path = repo_path(repo, "/check-runs");
        self.ports
            .app
            .request(&token, "POST", &path, Some(&body))
            .map_err(github_failure)?;
        Ok(())
    }

    fn write(
        &self,
        target: &Target,
        organization: &str,
        row: &VerdictRow,
        text: &Draft,
    ) -> Result<Posting, Failure> {
        let repo = &target.repo;
        let repo_text = repo.full();
        let item = format!("{}#{}", repo_text.to_ascii_lowercase(), row.number);
        let gate = || (self.ports.gate)();
        let token = self.ports.app.token_for::<Failure>(
            organization,
            repo,
            Duration::ZERO,
            || {
                self.ports
                    .keys
                    .jwt(&target.project, &item, &repo_text, "write")
            },
            gate,
        )?;
        let login = (self.ports.login)(target).ok_or(Failure::Refused("no_app"))?;
        let settings = self.settings(&target.project);
        let publisher = VerdictPublisher {
            store: &self.store,
            app: &self.ports.app,
            token: &token,
            reads: self.ports.reads.as_ref(),
            organization,
            login: &login,
            repo,
            verdict: row,
            settings: &settings,
            now: self.now(),
            gate: &gate,
        };
        let comment = publisher.comment_verdict(text)?;
        let moved = match text.status.as_deref() {
            Some(name) => self.move_status(&publisher, repo, row.number, name, text.duplicate),
            None => Ok(None),
        };
        let label = self.queue_label(target, &publisher, row, &settings);
        let (status, reason) = match moved {
            Ok(status) => (status, None),
            Err(failure) => {
                if limit_word(failure.reason()).is_some() {
                    self.tell_limit(target, failure.reason());
                }
                (None, Some(format!("status_{}", failure.reason())))
            }
        };
        Ok(Posting {
            base: row.posting.base.clone(),
            state: POSTED.into(),
            reason,
            comment_url: comment.url,
            status,
            label_by: (label.as_deref() == Some(queue::ADDED)).then(|| login.clone()),
            label,
            changed_ms: self.now(),
            ..Default::default()
        })
    }

    fn move_status(
        &self,
        publisher: &VerdictPublisher<'_>,
        repo: &Repo,
        number: u64,
        name: &str,
        duplicate: Option<u64>,
    ) -> Result<Option<String>, Failure> {
        let key = repo.full().to_ascii_lowercase();
        let now = self.now();
        let cached = lock(&self.statuses)
            .get(&key)
            .filter(|(at, _)| now.saturating_sub(*at) < STATUS_MS)
            .map(|(_, list)| list.clone());
        let reads = self.ports.reads.as_ref();
        let current = reads
            .issue_status(repo, number, cached.is_none())
            .map_err(github_failure)?;
        let statuses = match cached {
            Some(list) => list,
            None => {
                lock(&self.statuses).insert(key, (now, current.statuses.clone()));
                current.statuses.clone()
            }
        };
        let Some(to) = statuses.iter().find(|s| s.matches(name)) else {
            return Ok(Some(t::bots::verify_unavailable().to_string()));
        };
        if !current.open || rank(current.category.as_deref()) >= rank(Some(&to.category)) {
            return Ok(current.name);
        }
        let duplicate_id = match duplicate {
            Some(other) => Some(
                reads
                    .issue_status(repo, other, false)
                    .map_err(github_failure)?
                    .id,
            ),
            None => None,
        };
        publisher.set_status(Move {
            issue_id: &current.id,
            status_id: &to.id,
            duplicate_id: duplicate_id.as_deref(),
            name,
        })?;
        Ok(Some(to.name.clone()))
    }

    fn card_item(&self, row: &VerdictRow, card: &Card) -> Item {
        let number = row.number.to_string();
        let close = row.outcome == Outcome::NoFit.as_str();
        let fits = row.outcome == Outcome::Fits.as_str();
        let title = if close {
            t::bots::verify_close_title(&row.repo, &number)
        } else if fits {
            t::bots::verify_fits_title(&row.repo, &number)
        } else {
            t::bots::verify_post_title(&row.repo, &number)
        };
        let status = match card.draft.status.as_deref() {
            Some(name) => t::bots::verify_move(name),
            None => t::bots::verify_unchanged().to_string(),
        };
        let send = if close {
            t::bots::verify_close()
        } else {
            t::bots::verify_send()
        };
        let url = links::issue_page(&row.repo, row.number);
        let mut detail = format!("{}\n\n{status}", card.draft.body);
        if fits {
            detail = format!("{}\n\n{detail}", t::bots::verify_fits_counts());
        }
        Item {
            id: card.id.clone(),
            kind: Kind::Consent,
            title,
            detail,
            created_ms: row.posting.changed_ms,
            expires_ms: Some(card.expires_ms),
            actions: vec![
                Action {
                    id: ActionId::Send,
                    label: send.to_string(),
                    primary: true,
                },
                Action {
                    id: ActionId::Discard,
                    label: t::bots::verify_skip().to_string(),
                    primary: false,
                },
            ],
            state: State::Open,
            open: Some(json!({
                "url": url,
                "edit": {"op": "bots.verdict.edit", "repo": row.repo, "number": row.number},
                "verdict": {
                    "repo": row.repo,
                    "number": row.number,
                    "url": url,
                    "outcome": row.outcome,
                    "trust": row.trust,
                    "confidence": row.confidence,
                    "comment": card.draft.body,
                    "slot": card.draft.slot,
                    "status": card.draft.status,
                    "label": self.label_hint(row, card),
                    "closes": close,
                    "editable": card.draft.slot.is_some(),
                },
            })),
            ..Default::default()
        }
    }

    fn raise_card(&self, row: &VerdictRow) {
        let Some(card) = row.posting.card.as_ref() else {
            return;
        };
        let answer = CardAnswer {
            poster: self.me.clone(),
            repo: row.repo.clone(),
            number: row.number,
            id: card.id.clone(),
            note: Mutex::new(None),
        };
        (self.ports.raise)(self.card_item(row, card), Some(Arc::new(answer)));
    }

    pub fn refresh_cards(&self, project: &str) {
        self.expire();
        for row in self.store.verdict_cards().unwrap_or_default() {
            if row.project == project && row.posting.state == CARD {
                self.raise_card(&row);
            }
        }
    }

    pub fn restore(&self) {
        self.expire();
        for row in self.store.verdict_cards().unwrap_or_default() {
            if row.posting.state == CARD {
                self.raise_card(&row);
            }
        }
    }

    pub fn expire(&self) {
        let now = self.now();
        for row in self.store.verdict_cards().unwrap_or_default() {
            let old = row
                .posting
                .card
                .as_ref()
                .is_some_and(|c| c.expires_ms <= now);
            if row.posting.state == CARD && old {
                let mut after = row.posting.clone();
                after.state = SKIPPED.into();
                after.reason = Some("expired".into());
                after.changed_ms = now;
                if let Ok(true) = self.store.change_post(&row, &after) {
                    if let Some(card) = &row.posting.card {
                        (self.ports.withdraw)(&card.id);
                    }
                }
            }
        }
    }

    fn current(&self, repo: &str, number: u64, id: &str) -> Option<VerdictRow> {
        self.store.verdict(repo, number).ok().flatten().filter(|r| {
            r.posting.state == CARD && r.posting.card.as_ref().is_some_and(|c| c.id == id)
        })
    }

    fn target_of(&self, row: &VerdictRow, card: &Card) -> Option<Target> {
        Some(Target {
            project: row.project.clone(),
            repo: Repo::parse(&row.repo).ok()?,
            root: card.root.clone(),
        })
    }

    pub fn answer(&self, repo: &str, number: u64, id: &str, send: bool) -> Option<Posting> {
        let row = self.current(repo, number, id)?;
        let card = row.posting.card.clone()?;
        let now = self.now();
        if card.expires_ms <= now {
            self.expire();
            return None;
        }
        let mut after = if send {
            let target = self.target_of(&row, &card)?;
            let sent = self.send(&target, &row, &card.draft);
            if sent.state == FAILED {
                return Some(sent);
            }
            sent
        } else {
            Posting {
                state: SKIPPED.into(),
                changed_ms: now,
                ..Default::default()
            }
        };
        after.base = row.posting.base.clone();
        after.allowed = send;
        let changed = self.store.change_post(&row, &after).ok()?;
        self.digest(&row.project, &row.repo);
        changed.then_some(after)
    }

    pub fn digest(&self, project: &str, repo: &str) {
        let now = self.now();
        let day = now / DAY_MS;
        let rows = self
            .store
            .latest_verdicts(project, DIGEST_ROWS)
            .unwrap_or_default();
        let lines: Vec<String> = rows
            .iter()
            .filter(|r| r.created_ms / DAY_MS == day || r.posting.changed_ms / DAY_MS == day)
            .map(|r| {
                t::bots::verify_digest_line(
                    &r.number.to_string(),
                    outcome_word(&r.outcome),
                    post_word(&r.posting.state),
                )
            })
            .collect();
        if lines.is_empty() {
            return;
        }
        let id = format!("{DIGEST_PREFIX}{}:{day}", repo.to_ascii_lowercase());
        let title = t::bots::verify_digest(repo);
        (self.ports.raise)(notice(id, title, &lines.join("\n"), now), None);
    }

    pub fn edit(&self, repo: &str, number: u64, text: &str) -> Result<Posting, &'static str> {
        self.expire();
        let row = self
            .store
            .verdict(repo, number)
            .ok()
            .flatten()
            .ok_or("no_verdict")?;
        let card = row
            .posting
            .card
            .clone()
            .filter(|_| row.posting.state == CARD)
            .ok_or("no_card")?;
        let redrafted = draft(&row, &card.login, Some(text)).ok_or("bad_text")?;
        let mut after = row.posting.clone();
        after.card = Some(Card {
            draft: redrafted,
            ..card
        });
        after.changed_ms = self.now();
        if !self.store.change_post(&row, &after).map_err(|_| "store")? {
            return Err("changed");
        }
        let mut shown = row.clone();
        shown.posting = after.clone();
        self.raise_card(&shown);
        Ok(after)
    }

    pub fn edit_item(&self, item_id: &str, text: &str) -> Result<Posting, &'static str> {
        self.expire();
        let row = self
            .store
            .verdict_cards()
            .map_err(|_| "store")?
            .into_iter()
            .find(|r| {
                r.posting.state == CARD && r.posting.card.as_ref().is_some_and(|c| c.id == item_id)
            })
            .ok_or("no_card")?;
        self.edit(&row.repo, row.number, text)
    }

    pub fn request(&self, target: &Target, number: u64) -> Result<Posting, &'static str> {
        self.expire();
        let row = self
            .store
            .verdict(&target.repo.full(), number)
            .ok()
            .flatten()
            .ok_or("no_verdict")?;
        if row.posting.state == CARD {
            self.raise_card(&row);
            return Ok(row.posting);
        }
        if !matches!(row.posting.state.as_str(), HELD | FAILED | SKIPPED | "") {
            return Err("not_held");
        }
        let login = (self.ports.login)(target).ok_or("no_app")?;
        let text = draft(&row, &login, None).ok_or("no_draft")?;
        if self.open_cards(&target.project) >= self.settings(&target.project).cap("cards") as usize
        {
            return Err("cards");
        }
        let now = self.now();
        if let Some(old) = &row.posting.card {
            (self.ports.withdraw)(&old.id);
        }
        let after = Posting {
            base: row.posting.base.clone(),
            state: CARD.into(),
            card: Some(Card {
                id: card_id(&row.repo, row.number, now),
                organization: project_organization(&self.store, &target.project),
                root: target.root.clone(),
                login,
                draft: text,
                expires_ms: now + CARD_MS,
                queueable: self.card_queueable(target, &row),
            }),
            changed_ms: now,
            ..Default::default()
        };
        if !self.store.change_post(&row, &after).map_err(|_| "store")? {
            return Err("changed");
        }
        let mut shown = row;
        shown.posting = after.clone();
        self.raise_card(&shown);
        Ok(after)
    }
}

impl AfterVerdict for Poster {
    fn verdict(&self, target: &Target, before: Option<&VerdictRow>, row: &VerdictRow) {
        self.expire();
        let posting = self.planned(target, before, row);
        let mut stored = row.clone();
        let Ok(true) = self.store.change_post(row, &posting) else {
            return;
        };
        stored.posting = posting;
        let fresh = before.is_none_or(|b| b.posting.card != stored.posting.card);
        if stored.posting.state == CARD && fresh {
            self.raise_card(&stored);
        }
        let stale = before.and_then(|b| b.posting.card.as_ref()).filter(|old| {
            stored
                .posting
                .card
                .as_ref()
                .is_none_or(|new| new.id != old.id)
        });
        if let Some(card) = stale {
            (self.ports.withdraw)(&card.id);
        }
        self.digest(&row.project, &row.repo);
    }
}

pub struct CardAnswer {
    poster: Weak<Poster>,
    repo: String,
    number: u64,
    id: String,
    note: Mutex<Option<String>>,
}

impl Responder for CardAnswer {
    fn answered(&self, _item: &Item, _action: ActionId) -> bool {
        false
    }

    fn answered_by(&self, _item: &Item, action: ActionId, by: &str) -> bool {
        *lock(&self.note) = None;
        if !matches!(action, ActionId::Send | ActionId::Discard) {
            return false;
        }
        let refuse = |why: &str| {
            *lock(&self.note) = Some(why.to_string());
            false
        };
        if !MAY_ANSWER.contains(&by) {
            return refuse(t::inbox::refused_mac_only());
        }
        let Some(poster) = self.poster.upgrade() else {
            return refuse(t::inbox::refused_stopping());
        };
        let Some(after) =
            poster.answer(&self.repo, self.number, &self.id, action == ActionId::Send)
        else {
            return refuse(t::inbox::refused_comment_gone());
        };
        if after.state == FAILED {
            return refuse(match after.reason.as_deref() {
                Some("switch_off" | "vault_off") => t::bots::verify_not_sent_off(),
                _ => t::bots::verify_not_sent(),
            });
        }
        true
    }

    fn refusal_note(&self) -> Option<String> {
        lock(&self.note).clone()
    }
}

#[path = "verify_queue.rs"]
pub mod queue;

#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "verify_post_tests.rs"]
pub mod tests;
