use crate::bots_build::BUILT_SIZE;
use crate::bots_build_outside::{unread, PULL_CLOSED, STORE_UNREAD};
use crate::bots_plan_card::is_split;
use crate::bots_plan_card_port::{NoPlanCards, PlanCardInput, PlanCards};
use crate::bots_plan_notices::{Blocked, NoPlanNotices, PlanNotices};
use crate::bots_plan_session::{begin, FenceDir, Opened, PlanError, PlanSession, PlanStart};
use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, RunCtx};
use crate::bots_verify::post::queue::{QueuedIssue, StoreUnread};
use crate::bots_worktrees::PlanWorktrees;
use notchling_work::bots::dedupe::item_id;
use notchling_work::bots::outputs::{NewOutput, OutputStore, Trust};
use notchling_work::bots::plan_brief::{brief, BriefInput};
use notchling_work::bots::plan_reader::{commands_of, fence_tools, Grant};
use notchling_work::bots::preflight::{self, Preflight, Reason, QUEUED, STUCK};
use notchling_work::bots::publish_text::{branch_name, check_names};
use notchling_work::bots::reports::Report;
use notchling_work::bots::spec::{Plan as Planned, PlanInput, Spec, Tracked};
use notchling_work::bots::templates::{self, PLAN_QUEUE_RECIPE, PLAN_RECIPE};
use notchling_work::bots::worktrees::{Worktree, WorktreeError};
use notchling_work::bots::zone::{ZoneSet, ZONES_FILE};
use notchling_work::bots::{Actor, ItemEvent, State, WorkItem};
use notchling_work::github::{Error, GitHub, Issue, Page, Repo};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const MODEL: &str = "opus";
pub const EFFORT: &str = "xhigh";
pub const NONE_TOOL: &str = "none";
pub const RUN_LIMIT: Duration = Duration::from_secs(20 * 60);
pub const POLL: Duration = Duration::from_secs(2);
pub const FAILS_BEFORE_BLOCK: i64 = 2;
const MAX_NEW: usize = 20;
const GRACE_MS: i64 = 10 * 60_000;
const DAY_MS: i64 = 86_400_000;
const BAD_TITLE: &str = "bad_title";
pub(crate) const TOO_BIG: &str = "too_big";
const UNREAD: &str = "github_read";
const NO_REPOSITORY: &str = "no_repository";
const NO_REPORT: &str = "no_report";
const SPEC_KIND: &str = "spec";
const REPORT_KIND: &str = "report";
const REPORT_MIME: &str = "text/markdown";

fn kind_of(labels: &[String]) -> &'static str {
    let has = |name: &str| labels.iter().any(|l| l.eq_ignore_ascii_case(name));
    if has("bug") {
        "bug"
    } else if has("documentation") || has("docs") {
        "docs"
    } else {
        "feature"
    }
}

fn store_unread(ctx: &RunCtx) -> RecipeOutcome {
    ctx.keep_reason(STORE_UNREAD);
    RecipeOutcome::Offline
}

fn asks_the_user(reason: Reason) -> bool {
    !reason.closes() && reason != Reason::Stuck
}

pub(crate) fn needs_key(error: &Error) -> bool {
    matches!(
        unread(error),
        Some("vault_off" | "key_not_released" | "key_denied" | "key_invalid" | "no_app_id")
    )
}

fn tree_reason(error: WorktreeError) -> &'static str {
    match error {
        WorktreeError::Path => "worktree_path",
        WorktreeError::Clone => "worktree_clone",
        WorktreeError::Fetch => "worktree_fetch",
        WorktreeError::Base => "worktree_base",
        WorktreeError::Checkout => "worktree_checkout",
    }
}

fn waits_for_new_text(item: &WorkItem) -> bool {
    matches!(item.state, State::Blocked(_))
        && matches!(
            item.detail.as_deref(),
            Some("edited" | "renamed" | "text_changed" | BAD_TITLE | TOO_BIG)
        )
}

fn has_new_text(item: &WorkItem, text_sha: &str) -> bool {
    !matches!(item.detail.as_deref(), Some(BAD_TITLE | TOO_BIG))
        || item.pinned_sha.as_deref() != Some(text_sha)
}

pub struct PlanQueue {
    github: Arc<dyn GitHub>,
    notices: Arc<dyn PlanNotices>,
    cards: Arc<dyn PlanCards>,
}

impl PlanQueue {
    pub fn new(github: Arc<dyn GitHub>) -> PlanQueue {
        PlanQueue {
            github,
            notices: Arc::new(NoPlanNotices),
            cards: Arc::new(NoPlanCards),
        }
    }

    pub fn with_cards(mut self, cards: Arc<dyn PlanCards>) -> PlanQueue {
        self.cards = cards;
        self
    }

    pub fn with_notices(mut self, notices: Arc<dyn PlanNotices>) -> PlanQueue {
        self.notices = notices;
        self
    }

    fn open_pull<'a>(
        &self,
        ctx: &RunCtx,
        repo: &Repo,
        earlier: &[&'a WorkItem],
    ) -> Result<Option<(&'a WorkItem, u64)>, String> {
        let mut branches = Vec::new();
        for &item in earlier {
            let built = ctx.store.build_state(&item.id).map_err(|e| e.to_string())?;
            let Some(number) = built.pr.and_then(|n| u64::try_from(n).ok()) else {
                branches.extend(built.branch.map(|branch| (branch, item)));
                continue;
            };
            match self.github.pull(repo, number, None) {
                Ok(Page::Fresh { value, .. }) if value.closed => {}
                Ok(Page::Fresh { .. }) => return Ok(Some((item, number))),
                Ok(_) => return Err(UNREAD.to_string()),
                Err(Error::NotFound) => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        if branches.is_empty() {
            return Ok(None);
        }
        let pulls = match self.github.open_pulls(repo, None) {
            Ok(Page::Fresh { value, .. }) => value,
            Ok(_) => return Err(UNREAD.to_string()),
            Err(error) => return Err(error.to_string()),
        };
        let own = repo.full();
        let ours = |full: &String| full.eq_ignore_ascii_case(&own);
        Ok(pulls
            .iter()
            .filter(|p| p.head_repo.as_ref().is_none_or(ours))
            .find_map(|p| {
                let (_, item) = branches.iter().find(|(branch, _)| *branch == p.head_ref)?;
                Some((*item, p.number))
            }))
    }

    fn leaves(&self, project: &str, issue: &Issue, reason: Reason) {
        let key = format!(
            "issue:{}:{}:{}",
            issue.number, issue.title_hash, issue.body_hash
        );
        let id = item_id(project, &key, 0);
        let item = WorkItem::new(&id, project, kind_of(&issue.labels), "", 0);
        self.notices
            .blocked(&item, Blocked::Refused(issue.number, reason));
    }

    fn cannot_look(&self, project: &str, error: &Error, now: i64) {
        let (name, why) = match error {
            Error::Forbidden | Error::NotFound => ("access", Blocked::Access),
            error if needs_key(error) => ("key", Blocked::Key),
            _ => return,
        };
        let day = now.div_euclid(DAY_MS);
        let id = item_id(project, &format!("{name}:{day}"), 0);
        let item = WorkItem::new(&id, project, "feature", "", 0);
        self.notices.blocked(&item, why);
    }

    fn pull_closed(&self, ctx: &RunCtx, repo: &Repo, item: &WorkItem) -> Result<bool, String> {
        let unread = |_| STORE_UNREAD.to_string();
        let built = ctx.store.build_state(&item.id).map_err(unread)?;
        let Some(number) = built.pr.and_then(|n| u64::try_from(n).ok()) else {
            let ended = ctx
                .store
                .builds_ended_for(&item.id, &ctx.run.id, PULL_CLOSED);
            return Ok(ended.map_err(unread)? > 0);
        };
        match self.github.pull(repo, number, None) {
            Ok(Page::Fresh { value, .. }) => Ok(value.closed && !value.merged),
            Ok(_) => Err(UNREAD.to_string()),
            Err(Error::NotFound) => Ok(true),
            Err(error) => Err(error.to_string()),
        }
    }

    fn close_gone(&self, ctx: &RunCtx, repo: &Repo, items: &[WorkItem], queued: &HashSet<u64>) {
        for item in items {
            let Some(number) = item.issue.and_then(|n| u64::try_from(n).ok()) else {
                continue;
            };
            let settled = matches!(
                item.state,
                State::Review | State::WaitingForYou(notchling_work::bots::Ask::Merge)
            );
            if item.state.is_terminal() || settled || item.origin != "issue" {
                continue;
            }
            if queued.contains(&number) {
                continue;
            }
            let Ok(Page::Fresh { value, .. }) = self.github.issue(repo, number, None) else {
                continue;
            };
            let kept = value.has_label(QUEUED) || item.state == State::Stuck;
            if value.state == "open" && kept {
                continue;
            }
            let closed = ctx.store.apply_by(
                &item.id,
                ItemEvent::Closed,
                ctx.clock.now_ms(),
                Some(&ctx.run.id),
                &Actor::code().detail("unqueued"),
            );
            if closed.is_ok() {
                self.cards.withdraw(&item.id);
            }
        }
    }
}

impl Recipe for PlanQueue {
    fn name(&self) -> &str {
        PLAN_QUEUE_RECIPE
    }

    fn tool(&self) -> String {
        NONE_TOOL.to_string()
    }

    fn run(&self, ctx: RunCtx, cancel: CancelToken) -> RecipeOutcome {
        let project = ctx.instance.project.clone();
        let Ok(mapped) = ctx.store.project_repo(&project) else {
            return store_unread(&ctx);
        };
        let Some(repo) = mapped.and_then(|m| Repo::parse(&m.repo).ok()) else {
            ctx.keep_reason(NO_REPOSITORY);
            return RecipeOutcome::Blocked;
        };
        if ctx
            .store
            .reconcile_filed_issues(Some(&project), ctx.clock.now_ms())
            .is_err()
        {
            return RecipeOutcome::Failed;
        }
        let issues = match self.github.issues_with_label(&repo, QUEUED, None) {
            Ok(Page::Fresh { value, .. }) => value,
            Ok(_) => return RecipeOutcome::Failed,
            Err(error) => {
                self.cannot_look(&project, &error, ctx.clock.now_ms());
                return ctx.failed(&error.to_string());
            }
        };
        let Ok(items) = ctx.store.list_items(Some(&project), None) else {
            return RecipeOutcome::Failed;
        };
        let queued: HashSet<u64> = issues.iter().map(|i| i.number).collect();
        self.close_gone(&ctx, &repo, &items, &queued);
        let known: HashSet<i64> = items
            .iter()
            .filter(|i| !i.state.is_terminal() && i.state != State::Stuck && !waits_for_new_text(i))
            .filter_map(|i| i.issue)
            .collect();
        let mut earlier: HashMap<i64, Vec<&WorkItem>> = HashMap::new();
        for item in &items {
            if let Some(number) = item.issue {
                earlier.entry(number).or_default().push(item);
            }
        }
        let mut last_closed: HashMap<i64, i64> = HashMap::new();
        for item in items.iter().filter(|i| i.state.is_terminal()) {
            if let Some(number) = item.issue {
                let at = item.closed.unwrap_or(item.updated);
                let slot = last_closed.entry(number).or_insert(at);
                *slot = (*slot).max(at);
            }
        }
        let mut made = 0usize;
        let mut failed = false;
        for issue in issues.iter().filter(|i| !i.is_pull_request) {
            if cancel.is_cancelled() {
                return RecipeOutcome::Failed;
            }
            if made >= MAX_NEW {
                break;
            }
            let number = i64::try_from(issue.number).ok();
            if number.is_some_and(|n| known.contains(&n)) {
                continue;
            }
            let earlier = number
                .and_then(|n| earlier.get(&n))
                .map_or(&[][..], Vec::as_slice);
            let old = earlier.iter().find(|i| !i.state.is_terminal()).copied();
            if old.is_some() && issue.has_label(STUCK) {
                continue;
            }
            let queued = QueuedIssue {
                store: &ctx.store,
                organization: &ctx.instance.organization,
                project: &project,
                repo: &repo,
                number: issue.number,
            };
            match queued.check(&*self.github, None) {
                Ok(Preflight::Ready(checked)) => {
                    let labeled_ms = i64::try_from(checked.labeled_at)
                        .unwrap_or(i64::MAX)
                        .saturating_mul(1000);
                    if number
                        .and_then(|n| last_closed.get(&n))
                        .is_some_and(|closed| *closed >= labeled_ms)
                    {
                        continue;
                    }
                    let now = ctx.clock.now_ms();
                    let run = Some(ctx.run.id.as_str());
                    if let Some(item) = old {
                        let again = if item.state == State::Stuck {
                            labeled_ms > item.since
                        } else {
                            has_new_text(item, &checked.sha256)
                        };
                        if !again {
                            continue;
                        }
                        let by = Actor::code();
                        let same = item.state == State::Stuck
                            && item.pinned_sha.as_deref() == Some(checked.sha256.as_str());
                        let closed = if same {
                            self.pull_closed(&ctx, &repo, item)
                        } else {
                            Ok(false)
                        };
                        let (store, id, pinned) = (&ctx.store, &item.id, &checked.sha256);
                        let again = match closed {
                            Ok(true) => store.queue_on_a_new_branch(id, pinned, now, run, &by),
                            Ok(false) => store.queue_again(id, pinned, now, run, &by),
                            Err(reason) => {
                                ctx.keep_reason(&reason);
                                failed = true;
                                continue;
                            }
                        };
                        match again {
                            Ok(true) => {
                                made += 1;
                                continue;
                            }
                            Ok(false) => {}
                            Err(_) => {
                                failed = true;
                                continue;
                            }
                        }
                    }
                    match self.open_pull(&ctx, &repo, earlier) {
                        Ok(None) => {}
                        Ok(Some((item, number))) => {
                            self.notices.blocked(item, Blocked::PullOpen(number));
                            continue;
                        }
                        Err(reason) => {
                            ctx.keep_reason(&reason);
                            failed = true;
                            continue;
                        }
                    }
                    let key = format!("issue:{}", issue.number);
                    let id = item_id(&project, &key, now);
                    let mut item = WorkItem::new(
                        &id,
                        &project,
                        kind_of(&checked.labels),
                        checked.title.expose(),
                        now,
                    );
                    item.state = State::Queued;
                    item.organization = ctx.instance.organization.clone();
                    item.origin = "issue".to_string();
                    item.issue = i64::try_from(issue.number).ok();
                    item.pinned_sha = Some(checked.sha256.clone());
                    item.dedupe_key = Some(key);
                    let started = match old {
                        Some(old) => {
                            let by = Actor::code().detail("unqueued");
                            ctx.store
                                .replace_item(&old.id, &item, run, &by)
                                .map(|()| true)
                        }
                        None => ctx.store.insert_item(&item).map(|i| i.fresh),
                    };
                    match started {
                        Ok(true) => made += 1,
                        Ok(false) => {}
                        Err(_) => failed = true,
                    }
                }
                Err(StoreUnread) => {
                    ctx.keep_reason(STORE_UNREAD);
                    failed = true;
                }
                Ok(Preflight::Refused(reason)) => {
                    if !failed {
                        ctx.keep_reason(&format!("#{} {}", issue.number, reason.code()));
                    }
                    if old.is_none() && asks_the_user(reason) {
                        self.leaves(&project, issue, reason);
                    }
                }
                Ok(Preflight::Failed(error)) => {
                    ctx.keep_reason(&error.to_string());
                    failed = true;
                }
            }
        }
        if failed && made == 0 {
            RecipeOutcome::Failed
        } else {
            RecipeOutcome::Pass
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PlanTiming {
    pub limit: Duration,
    pub poll: Duration,
}

impl Default for PlanTiming {
    fn default() -> PlanTiming {
        PlanTiming {
            limit: RUN_LIMIT,
            poll: POLL,
        }
    }
}

pub struct PlanParts {
    pub github: Arc<dyn GitHub>,
    pub session: Arc<dyn PlanSession>,
    pub fences: Arc<FenceDir>,
    pub outputs: Arc<OutputStore>,
    pub cards: Arc<dyn PlanCards>,
    pub notices: Arc<dyn PlanNotices>,
    pub worktrees: Arc<dyn PlanWorktrees>,
    pub hook_command: String,
}

pub struct PlanRecipe {
    parts: PlanParts,
    timing: PlanTiming,
}

enum Wait {
    Report(Report),
    Cancelled,
    Gone,
    Timeout,
}

impl PlanRecipe {
    pub fn new(parts: PlanParts) -> PlanRecipe {
        PlanRecipe {
            parts,
            timing: PlanTiming::default(),
        }
    }

    pub fn with_timing(mut self, timing: PlanTiming) -> PlanRecipe {
        self.timing = timing;
        self
    }

    fn refuse(&self, ctx: &RunCtx, item: &WorkItem, reason: Reason) -> RecipeOutcome {
        let event = if reason.closes() {
            ItemEvent::Closed
        } else {
            ItemEvent::Refused
        };
        let refused = ctx.store.apply_by(
            &item.id,
            event,
            ctx.clock.now_ms(),
            Some(&ctx.run.id),
            &Actor::by(&ctx.instance.bot).detail(reason.code()),
        );
        let number = item.issue.and_then(|n| u64::try_from(n).ok());
        if let Some(number) = number.filter(|_| refused.is_ok() && asks_the_user(reason)) {
            self.parts
                .notices
                .blocked(item, Blocked::Refused(number, reason));
        }
        RecipeOutcome::Blocked
    }

    fn ask(
        &self,
        ctx: &RunCtx,
        item: &WorkItem,
        detail: &'static str,
        told: Blocked,
    ) -> RecipeOutcome {
        let now = ctx.clock.now_ms();
        let by = Actor::by(&ctx.instance.bot);
        if item.state == State::Queued {
            let _ = ctx
                .store
                .apply_by(&item.id, ItemEvent::Started, now, Some(&ctx.run.id), &by);
        }
        let blocked = ctx.store.apply_by(
            &item.id,
            ItemEvent::Question,
            now,
            Some(&ctx.run.id),
            &by.detail(detail),
        );
        if blocked.is_ok() {
            self.parts.notices.blocked(item, told);
        }
        RecipeOutcome::Blocked
    }

    fn failed(&self, ctx: &RunCtx, item: &WorkItem, why: &str) -> RecipeOutcome {
        ctx.keep_reason(why);
        self.failed_with_reason(ctx, item, None)
    }

    fn failed_with_reason(
        &self,
        ctx: &RunCtx,
        item: &WorkItem,
        reason: Option<String>,
    ) -> RecipeOutcome {
        let before = ctx
            .store
            .plan_attempts(&item.id)
            .map(|a| a.failed)
            .unwrap_or(0);
        if (before + 1) % FAILS_BEFORE_BLOCK == 0 {
            let now = ctx.clock.now_ms();
            let by = Actor::by(&ctx.instance.bot);
            if ctx
                .store
                .get_item(&item.id)
                .ok()
                .flatten()
                .is_some_and(|i| i.state == State::Queued)
            {
                let _ =
                    ctx.store
                        .apply_by(&item.id, ItemEvent::Started, now, Some(&ctx.run.id), &by);
            }
            let blocked = ctx.store.apply_by(
                &item.id,
                ItemEvent::Question,
                now,
                Some(&ctx.run.id),
                &by.detail("failed"),
            );
            if blocked.is_ok() {
                self.parts
                    .notices
                    .blocked(item, reason.map_or(Blocked::Failed, Blocked::Settings));
            }
        }
        RecipeOutcome::Failed
    }

    fn report_of(&self, ctx: &RunCtx, item: &str) -> Option<Report> {
        ctx.store
            .reports(item)
            .ok()?
            .into_iter()
            .find(|r| r.run == ctx.run.id)
    }

    fn wait(&self, ctx: &RunCtx, item: &str, opened: &Opened, cancel: &CancelToken) -> Wait {
        let deadline = Instant::now() + self.timing.limit;
        loop {
            let alive = self.parts.session.alive(opened);
            if cancel.is_cancelled() {
                return Wait::Cancelled;
            }
            if let Some(report) = self.report_of(ctx, item) {
                return Wait::Report(report);
            }
            if !alive {
                return Wait::Gone;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Wait::Timeout;
            }
            cancel.wait(self.timing.poll.min(left));
        }
    }

    fn start_of(&self, ctx: &RunCtx, item: &WorkItem, root: &Path) -> PlanStart {
        let planner = templates::planner();
        let grant = Grant {
            tools: planner.tools,
            commands: planner.commands,
        };
        PlanStart {
            run: ctx.run.id.clone(),
            item: item.id.clone(),
            folder: root.to_path_buf(),
            model: MODEL.to_string(),
            effort: EFFORT.to_string(),
            tools: fence_tools(&grant),
            commands: commands_of(&grant),
            hook_command: self.parts.hook_command.clone(),
            expires_at: ctx.clock.now_ms() + self.timing.limit.as_millis() as i64 + GRACE_MS,
            write: false,
        }
    }

    fn finish(
        &self,
        ctx: &RunCtx,
        item: &WorkItem,
        report: &Report,
        (repo, tree, number): (&Repo, &Worktree, u64),
        checked: &preflight::Checked,
    ) -> RecipeOutcome {
        let now = ctx.clock.now_ms();
        let by = Actor::by(&ctx.instance.bot);
        if report.outcome == "blocked" {
            let asked = ctx.store.apply_by(
                &item.id,
                ItemEvent::Question,
                now,
                Some(&ctx.run.id),
                &by.detail("question"),
            );
            if asked.is_ok() {
                self.parts.notices.blocked(item, Blocked::Question);
            }
            return RecipeOutcome::Blocked;
        }
        let plan = match self.read_plan(report, (repo, tree, number), checked) {
            Ok(plan) => plan,
            Err(why) => return self.failed(ctx, item, &why),
        };
        let mut json = plan.to_json();
        json["base"] = serde_json::json!(tree.base);
        let size = plan.spec.size.as_str();
        if ctx
            .store
            .set_spec(&item.id, Some(&json.to_string()), Some(size), now)
            .is_err()
        {
            return self.failed(ctx, item, STORE_UNREAD);
        }
        let new = NewOutput {
            kind: REPORT_KIND,
            mime: REPORT_MIME,
            run: &ctx.run.id,
            item: Some(&item.id),
            bot: &ctx.instance.bot,
            project: &item.project,
            trust: Trust::Bot,
            created_ms: now,
        };
        let _ = self
            .parts
            .outputs
            .put(&ctx.store, &new, plan.markdown().as_bytes());
        if plan.outside {
            let _ = ctx.store.set_item_outputs_trust(
                &item.id,
                &[SPEC_KIND, REPORT_KIND],
                Trust::Outside,
            );
        }
        if !is_split(&json) && size != BUILT_SIZE {
            let run = Some(ctx.run.id.as_str());
            let by = by.detail(TOO_BIG);
            return match ctx
                .store
                .apply_by(&item.id, ItemEvent::Question, now, run, &by)
            {
                Ok(_) => {
                    let why = Blocked::TooBig(plan.issue_number);
                    self.parts.notices.blocked(item, why);
                    RecipeOutcome::Blocked
                }
                Err(_) => self.failed(ctx, item, STORE_UNREAD),
            };
        }
        if ctx
            .store
            .apply_by(&item.id, ItemEvent::PlanReady, now, Some(&ctx.run.id), &by)
            .is_err()
        {
            return self.failed(ctx, item, STORE_UNREAD);
        }
        let Some(fresh) = ctx.store.get_item(&item.id).ok().flatten() else {
            return self.failed(ctx, item, STORE_UNREAD);
        };
        if self.shortcut(ctx, &item.project, &json) {
            let approved = ctx.store.apply_by(
                &item.id,
                ItemEvent::PlanApproved,
                now,
                Some(&ctx.run.id),
                &Actor::code().detail("shortcut"),
            );
            if approved.is_ok() {
                let _ = ctx.store.set_latest_item_outputs_trust(
                    &item.id,
                    &[SPEC_KIND, REPORT_KIND],
                    Trust::Owner,
                );
                return RecipeOutcome::Pass;
            }
        }
        let input = PlanCardInput {
            project: item.project.clone(),
            issue: plan.issue_number,
            issue_sha: plan.issue_sha256.clone(),
            spec: json,
            outside: plan.outside,
        };
        if self.parts.cards.open(&fresh, &input).is_err() {
            let _ =
                ctx.store
                    .apply_by(&item.id, ItemEvent::PlanEdited, now, Some(&ctx.run.id), &by);
            return self.failed(ctx, item, "plan_card");
        }
        RecipeOutcome::Pass
    }

    fn shortcut(&self, ctx: &RunCtx, project: &str, spec: &serde_json::Value) -> bool {
        let on = ctx.store.plan_shortcut(project).unwrap_or(false);
        notchling_work::bots::grants::plan_shortcut_applies(on, spec)
    }

    fn read_plan(
        &self,
        report: &Report,
        (repo, tree, number): (&Repo, &Worktree, u64),
        checked: &preflight::Checked,
    ) -> Result<Planned, String> {
        let sha = report
            .result_sha
            .as_deref()
            .filter(|_| report.outcome == "pass")
            .ok_or(NO_REPORT)?;
        let bytes = self.parts.outputs.read(sha).map_err(|_| "plan_unread")?;
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|_| "bad_plan: shape")?;
        let files = self.parts.worktrees.tracked(tree).ok_or("worktree_files")?;
        let tracked = Tracked::from_files(files.iter().map(String::as_str));
        let spec = Spec::parse(&value, &tracked).map_err(|e| format!("bad_plan: {}", e.code()))?;
        let zones_file = tree.root.join(ZONES_FILE);
        let zones = std::fs::canonicalize(&zones_file)
            .ok()
            .filter(|path| path == &zones_file && path.is_file())
            .and_then(|_| ZoneSet::load(&tree.root));
        Ok(Planned::build(
            spec,
            &PlanInput {
                zones: zones.as_ref(),
                tracked: &tracked,
                issue_number: number,
                issue_sha256: &checked.sha256,
                author: &checked.author,
                maintainer: repo.owner(),
            },
        ))
    }
}

impl Recipe for PlanRecipe {
    fn name(&self) -> &str {
        PLAN_RECIPE
    }

    fn model(&self) -> &str {
        MODEL
    }

    fn run(&self, ctx: RunCtx, cancel: CancelToken) -> RecipeOutcome {
        let Some(id) = ctx.run.item.clone() else {
            return RecipeOutcome::Failed;
        };
        let Ok(found) = ctx.store.get_item(&id) else {
            return store_unread(&ctx);
        };
        let Some(item) = found else {
            return RecipeOutcome::Failed;
        };
        if !matches!(item.state, State::Queued | State::Planning) {
            return RecipeOutcome::Pass;
        }
        let Some(number) = item.issue.and_then(|n| u64::try_from(n).ok()) else {
            return self.ask(&ctx, &item, "no_issue", Blocked::Question);
        };
        let Ok(mapped) = ctx.store.project_repo(&item.project) else {
            return store_unread(&ctx);
        };
        let Some(repo) = mapped.and_then(|m| Repo::parse(&m.repo).ok()) else {
            ctx.keep_reason(NO_REPOSITORY);
            return RecipeOutcome::Blocked;
        };
        let queued = QueuedIssue {
            store: &ctx.store,
            organization: &item.organization,
            project: &item.project,
            repo: &repo,
            number,
        };
        let checked = match queued.check(&*self.parts.github, item.pinned_sha.as_deref()) {
            Ok(Preflight::Ready(checked)) => checked,
            Err(StoreUnread) => return store_unread(&ctx),
            Ok(Preflight::Refused(reason)) => return self.refuse(&ctx, &item, reason),
            Ok(Preflight::Failed(error)) if offline(&error) => return RecipeOutcome::Offline,
            Ok(Preflight::Failed(error)) => return self.failed(&ctx, &item, &error.to_string()),
        };
        let title = checked.title.expose();
        if check_names(&branch_name(number, title), number, title).is_err() {
            return self.ask(&ctx, &item, BAD_TITLE, Blocked::Title);
        }
        let by = Actor::by(&ctx.instance.bot);
        if item.state == State::Queued {
            let started = ctx.store.apply_by(
                &item.id,
                ItemEvent::Started,
                ctx.clock.now_ms(),
                Some(&ctx.run.id),
                &by,
            );
            if started.is_err() {
                return RecipeOutcome::Failed;
            }
        }
        let notes: Vec<String> = ctx
            .store
            .use_steers(&item.id, &ctx.instance.bot, ctx.run.started)
            .unwrap_or_default()
            .into_iter()
            .map(|n| n.text)
            .collect();
        let full = repo.full();
        let Some(text) = brief(&BriefInput {
            item: &item.id,
            repo: &full,
            number,
            title: checked.title.expose(),
            body: checked.body.expose(),
            notes: &notes,
        }) else {
            return self.failed(&ctx, &item, "brief");
        };
        let Ok(base) = ctx.store.plan_base(&item.id) else {
            return self.failed(&ctx, &item, STORE_UNREAD);
        };
        let record = |tree: &Worktree| {
            ctx.store
                .record_plan_worktree(&item.id, tree)
                .is_ok_and(|recorded| recorded)
        };
        let prepared = self.parts.worktrees.prepare(
            &item.organization,
            &repo,
            &item.id,
            base.as_deref(),
            &record,
        );
        let tree = match prepared {
            Ok(tree) => tree,
            Err(error) => return self.failed(&ctx, &item, tree_reason(error)),
        };
        let start = self.start_of(&ctx, &item, &tree.root);
        let bind = |session: &str, tool: &str, pid: Option<u32>| ctx.bind(session, tool, pid);
        let opened = match begin(
            &*self.parts.session,
            &self.parts.fences,
            &bind,
            &start,
            &text,
            &cancel,
        ) {
            Ok(opened) => opened,
            Err(PlanError::Cancelled) => return RecipeOutcome::Blocked,
            Err(PlanError::Limit { resets_at }) => return RecipeOutcome::LimitHit { resets_at },
            Err(PlanError::Failed { reason }) => {
                ctx.keep_reason(reason.as_deref().unwrap_or("session_start"));
                return self.failed_with_reason(&ctx, &item, reason);
            }
            Err(PlanError::NoSession) => return self.failed(&ctx, &item, "no_session"),
            Err(PlanError::Refused) => return self.failed(&ctx, &item, "session_refused"),
        };
        let waited = self.wait(&ctx, &item.id, &opened, &cancel);
        let limit = match waited {
            Wait::Gone | Wait::Timeout => self.parts.session.limit_hit(&opened),
            _ => None,
        };
        let why = match waited {
            Wait::Timeout => "out_of_time",
            _ => NO_REPORT,
        };
        self.parts.session.stop(&opened);
        match waited {
            Wait::Report(report) => {
                self.finish(&ctx, &item, &report, (&repo, &tree, number), &checked)
            }
            Wait::Cancelled => RecipeOutcome::Blocked,
            Wait::Gone | Wait::Timeout => match limit {
                Some(resets_at) => RecipeOutcome::LimitHit { resets_at },
                None => self.failed(&ctx, &item, why),
            },
        }
    }
}

fn offline(error: &Error) -> bool {
    matches!(
        error,
        Error::Timeout | Error::Unavailable(_) | Error::Server(_) | Error::RateLimited(_)
    )
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
