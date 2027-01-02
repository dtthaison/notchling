use crate::bots_first_asks::on_job;
use crate::checks_mistakes_build::{build_of, local_clone, Launcher, Unstarted};
use crate::checks_ops::{project_path, ChecksOps, Clock};
use crate::inbox_ops::{Responder, Why};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State as CardState};
use notchling_local_api::ApiError;
use notchling_locale as t;
use notchling_work::checks::config::sha256_hex;
use notchling_work::checks::ledger::{
    brief, card_detail, ci_step, failing_test, from_guard, from_train, generic, guard_rule,
    prints_of_run, review_finding, row_json, tool_code, BuildState, Example, Hit, Ledger, Print,
    Row, Source, State,
};
use notchling_work::checks::repo::{is_repo_key, repo_of};
use notchling_work::checks::runner::{RunResult, Verdict};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[path = "mistakes_place.rs"]
mod place;
pub use place::short_name;

pub const CARD_PREFIX: &str = "checks-rule:";
pub const BRIEFS: &str = "checks/briefs";
pub const MAP: &str = "docs/feature-map.md";
pub const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(600);
const CARD_DAYS_MS: i64 = 14 * 86_400_000;
const MAX_FIELD: usize = 400;

#[derive(Default)]
pub struct Mistakes {
    pub(crate) ledger: Option<Arc<Ledger>>,
    pub(crate) data_dir: Option<PathBuf>,
    pub(crate) launcher: Option<Arc<Launcher>>,
    pub(crate) rules: Option<Arc<notchling_work::checks::rules::RulesStore>>,
}

impl Mistakes {
    pub fn new(data_dir: Option<&Path>) -> Mistakes {
        let ledger = data_dir.map(|d| Arc::new(Ledger::new(d)));
        Mistakes {
            rules: data_dir.map(notchling_work::checks::rules::RulesStore::at),
            launcher: Some(Arc::new(Launcher::new(data_dir, ledger.clone()))),
            ledger,
            data_dir: data_dir.map(Path::to_path_buf),
        }
    }
}

pub fn card_id(project: &str, fingerprint: &str) -> String {
    let hash = sha256_hex(format!("{project}\u{1f}{fingerprint}").as_bytes());
    format!("{CARD_PREFIX}{}", &hash[..16])
}

pub fn card_item(row: &Row, now_ms: i64) -> Item {
    Item {
        id: card_id(&row.project, &row.fingerprint),
        kind: Kind::Notice,
        title: t::inbox::mistakes_title(&row.fingerprint),
        detail: card_detail(row, now_ms),
        created_ms: now_ms,
        expires_ms: Some(now_ms + CARD_DAYS_MS),
        actions: vec![
            Action {
                id: ActionId::Choice1,
                label: t::inbox::mistakes_write().to_string(),
                primary: true,
            },
            Action {
                id: ActionId::Choice2,
                label: t::inbox::mistakes_not_now().to_string(),
                primary: false,
            },
            Action {
                id: ActionId::Choice3,
                label: t::inbox::mistakes_never().to_string(),
                primary: false,
            },
        ],
        state: CardState::Open,
        ..Default::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Write,
    NotNow,
    Never,
}

impl Answer {
    pub fn parse(text: &str) -> Option<Answer> {
        match text {
            "write" => Some(Answer::Write),
            "not_now" | "not-now" | "decline" => Some(Answer::NotNow),
            "never" => Some(Answer::Never),
            _ => None,
        }
    }

    fn of_action(action: ActionId) -> Option<Answer> {
        match action {
            ActionId::Choice1 => Some(Answer::Write),
            ActionId::Choice2 => Some(Answer::NotNow),
            ActionId::Choice3 => Some(Answer::Never),
            _ => None,
        }
    }
}

pub fn log_off(data_dir: &Path, project: &str) -> bool {
    !notchling_work::checks::rules::RulesStore::at(data_dir).logs(project)
}

pub fn bot_place(store: &notchling_work::bots::BotStore, project: &str) -> String {
    let Some(linked) = store.project_repo(project).ok().flatten() else {
        return project.to_string();
    };
    if Path::new(&linked.root).is_absolute() {
        return linked.root;
    }
    if is_repo_key(&linked.repo) {
        return linked.repo;
    }
    project.to_string()
}

pub fn note_ejected(data_dir: &Path, project: &str, at: u64, pr: u64, reason: &str) {
    if log_off(data_dir, project) {
        return;
    }
    let event = notchling_work::delivery::train::history::Event {
        at,
        project: project.to_string(),
        kind: notchling_work::delivery::train::history::Kind::Ejected,
        prs: vec![pr],
        sha: None,
        reason: Some(reason.to_string()),
        waited: Vec::new(),
        lines: 0,
        unattended: false,
    };
    if let Some((print, hit)) = from_train(&event) {
        let _ = Ledger::new(data_dir).record_quiet(project, &print, hit);
    }
}

pub fn root_of_cwd(cwd: &Path) -> Option<PathBuf> {
    notchling_work::checks::repo::main_root(cwd)
}

pub fn ledger_key(project: &str) -> String {
    let path = Path::new(project);
    if !path.is_absolute() {
        return project.to_string();
    }
    root_of_cwd(path)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| project.to_string())
}

pub fn note_guard(
    data_dir: &Path,
    rows: &[notchling_engine::guard::spool::Logged],
    cwd_of: &dyn Fn(&str) -> Option<String>,
) {
    let ledger = Ledger::new(data_dir);
    for row in rows {
        let Some((print, hit)) = from_guard(row) else {
            continue;
        };
        let Some(root) = cwd_of(&row.session).and_then(|c| root_of_cwd(Path::new(&c))) else {
            continue;
        };
        let root = root.display().to_string();
        if log_off(data_dir, &root) {
            continue;
        }
        let _ = ledger.record_quiet(&root, &print, hit);
    }
}

pub fn note_landed(data_dir: &Path, project: &str, members: &[(u64, String)]) -> Vec<Row> {
    let ledger = Ledger::new(data_dir);
    let mut ruled = Vec::new();
    for row in ledger.rows(None) {
        if matches!(row.state, State::Ruled | State::Never) {
            continue;
        }
        let Some(head) = row.builder.as_ref().and_then(|b| b.head.clone()) else {
            continue;
        };
        let same =
            row.project == project || repo_of(Path::new(&row.project)).as_deref() == Some(project);
        let Some(number) = members
            .iter()
            .find(|(_, h)| same && h.len() >= 7 && head.starts_with(h.as_str()))
            .map(|(n, _)| *n)
        else {
            continue;
        };
        let done = ledger.update(&row.project, &row.fingerprint, |row| {
            row.state = State::Ruled;
            row.rule = Some(format!("pr-{number}"));
            if let Some(builder) = row.builder.as_mut() {
                builder.pull = Some(number);
            }
            Ok(())
        });
        if let Ok(row) = done {
            ruled.push(row);
        }
    }
    ruled
}

pub fn note_review(
    data_dir: &Path,
    project: &str,
    session: &str,
    run: &str,
    at_ms: i64,
    found: &notchling_work::bots::review::Findings,
) {
    note_review_at(data_dir, project, project, session, run, at_ms, found);
}

pub fn note_review_at(
    data_dir: &Path,
    place: &str,
    project: &str,
    session: &str,
    run: &str,
    at_ms: i64,
    found: &notchling_work::bots::review::Findings,
) {
    if project.trim().is_empty() || found.findings.is_empty() || log_off(data_dir, place) {
        return;
    }
    let ledger = Ledger::new(data_dir);
    for finding in &found.findings {
        let print = review_finding(finding.severity.as_str(), None, Some(&finding.file));
        let hit = Hit {
            at_ms,
            session: session.to_string(),
            source: Source::Review,
            example: Example {
                run: Some(run.to_string()).filter(|r| !r.is_empty()),
                file: Some(finding.file.clone()).filter(|f| !f.is_empty()),
                line: Some(finding.line).filter(|l| *l > 0),
            },
        };
        let _ = ledger.record_quiet(project, &print, hit);
    }
}

pub fn map_of(project: &str) -> Option<String> {
    let path = Path::new(project).join(MAP);
    path.is_file().then(|| path.display().to_string())
}

pub struct Want<'a> {
    pub project: &'a str,
    pub root: &'a str,
    pub fingerprint: &'a str,
    pub answer: Answer,
    pub tool: Option<&'a str>,
}

fn not_accepted(ledger: &Ledger, row: &Row, before: Option<State>, error: Option<String>) {
    let _ = ledger.update(&row.project, &row.fingerprint, |kept| {
        let branch = |row: &Row| row.builder.as_ref().map(|builder| builder.branch.clone());
        if branch(kept) != branch(row) {
            return Ok(());
        }
        if let (Some(builder), Some(error)) = (kept.builder.as_mut(), error) {
            builder.state = BuildState::Failed;
            builder.error = Some(error);
        }
        if let (State::Accepted, Some(before)) = (kept.state, before) {
            kept.state = before;
        }
        Ok(())
    });
}

pub fn apply(
    ledger: &Ledger,
    data_dir: Option<&Path>,
    launcher: Option<&Launcher>,
    clock: &Clock,
    want: Want<'_>,
) -> Result<(Row, Option<String>, Option<Unstarted>), String> {
    let (project, fingerprint, now_ms, answer) =
        (want.project, want.fingerprint, clock(), want.answer);
    match answer {
        Answer::NotNow => Ok((ledger.decline(project, fingerprint, now_ms)?, None, None)),
        Answer::Never => Ok((ledger.never(project, fingerprint)?, None, None)),
        Answer::Write => {
            let _job = on_job(build_of(project, fingerprint));
            if launcher.is_some_and(Launcher::ready) && local_clone(Path::new(want.root)).is_none()
            {
                return Err(crate::checks_mistakes_build::no_clone(project));
            }
            let pick = launcher.map(|l| l.pick_with_room(want.tool));
            let started_ms = clock();
            let before = ledger.get(project, fingerprint).map(|row| row.state);
            let row = ledger.accept_with(project, fingerprint, |row| {
                launcher
                    .zip(pick.as_ref())
                    .map(|(l, p)| l.builder_for(row, p, want.tool, started_ms))
            })?;
            let text = brief(&row, map_of(want.root).as_deref(), now_ms);
            let saved = data_dir
                .ok_or_else(|| "checks has no data folder".to_string())
                .and_then(|dir| save_brief(dir, &row, &text));
            let saved = match saved {
                Ok(saved) => saved,
                Err(error) => {
                    not_accepted(ledger, &row, before, launcher.map(|_| error.clone()));
                    return Err(error);
                }
            };
            let failed = match (launcher, pick.as_ref()) {
                (Some(launcher), Some(Ok(pick))) => launcher
                    .start(&row, Path::new(want.root), Path::new(&saved), pick)
                    .err()
                    .map(|(why, error)| (why, Some(error))),
                (Some(_), Some(Err(_))) => Some((Unstarted::NoTool, None)),
                _ => None,
            };
            let ready = launcher.is_some_and(Launcher::ready);
            let unstarted = failed.and_then(|(why, error)| {
                not_accepted(ledger, &row, before.filter(|_| ready), error);
                ready.then_some(why)
            });
            let row = ledger.get(project, fingerprint).unwrap_or(row);
            Ok((row, Some(saved), unstarted))
        }
    }
}

fn save_brief(data_dir: &Path, row: &Row, text: &str) -> Result<String, String> {
    let dir = data_dir.join(BRIEFS);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = card_id(&row.project, &row.fingerprint).replace(':', "-");
    let path = dir.join(format!("{name}.md"));
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

struct CardAnswer {
    ledger: Arc<Ledger>,
    root: String,
    data_dir: Option<PathBuf>,
    launcher: Option<Arc<Launcher>>,
    project: String,
    fingerprint: String,
    clock: Clock,
    why: Why,
}

impl CardAnswer {
    fn not_started(&self, why: Unstarted) -> String {
        match why {
            Unstarted::NoTool => t::inbox::refused_no_tool().to_string(),
            Unstarted::NoWorktree => t::inbox::refused_worktree(short_name(&self.project)),
            Unstarted::Busy(limit) => t::inbox::refused_builders(limit),
            Unstarted::Other => t::inbox::refused_not_started().to_string(),
        }
    }

    fn refusal(&self, answer: Answer) -> String {
        let Some(row) = self.ledger.get(&self.project, &self.fingerprint) else {
            return t::inbox::refused_gone().to_string();
        };
        if answer != Answer::Write {
            return t::inbox::refused_not_saved().to_string();
        }
        let building = row
            .builder
            .as_ref()
            .is_some_and(|builder| builder.state == BuildState::Running);
        if matches!(row.state, State::Never | State::Ruled) {
            t::inbox::refused_settled().to_string()
        } else if building {
            t::inbox::refused_building().to_string()
        } else if local_clone(Path::new(&self.root)).is_none() {
            t::inbox::refused_no_clone(short_name(&self.project))
        } else {
            t::inbox::refused_not_saved().to_string()
        }
    }
}

impl Responder for CardAnswer {
    fn answered(&self, _item: &Item, action: ActionId) -> bool {
        let Some(answer) = Answer::of_action(action) else {
            return false;
        };
        let row = self.ledger.get(&self.project, &self.fingerprint);
        if answer != Answer::Write && row.is_none() {
            if answer == Answer::Never && self.ledger.load().is_err() {
                return self.why.refuse(t::inbox::refused_not_saved().to_string());
            }
            return true;
        }
        let applied = apply(
            &self.ledger,
            self.data_dir.as_deref(),
            self.launcher.as_deref(),
            &self.clock,
            Want {
                project: &self.project,
                root: &self.root,
                fingerprint: &self.fingerprint,
                answer,
                tool: None,
            },
        );
        match applied {
            Ok((_, _, None)) => true,
            Ok((_, _, Some(why))) => self.why.refuse(self.not_started(why)),
            Err(_) => self.why.refuse(self.refusal(answer)),
        }
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
    }
}

fn text_arg<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, ApiError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() && s.len() <= MAX_FIELD => {
            Ok(Some(s.trim()))
        }
        Some(_) => Err(ApiError::bad_request(format!(
            "{key} must be text of at most {MAX_FIELD} characters"
        ))),
    }
}

pub fn print_of(args: &Value) -> Result<(Print, Source), ApiError> {
    let source = match text_arg(args, "source")? {
        Some(s) => Source::parse(s)
            .ok_or_else(|| ApiError::bad_request("source is one of gate, ci, review, guard"))?,
        None => Source::Review,
    };
    let tool = text_arg(args, "tool")?;
    let print = if let (Some(tool), Some(code)) = (tool, text_arg(args, "code")?) {
        tool_code(tool, code)
    } else if let Some(test) = text_arg(args, "test")? {
        failing_test(tool.unwrap_or("test"), test)
    } else if let Some(job) = text_arg(args, "job")? {
        ci_step(job, text_arg(args, "step")?)
    } else if let Some(rule) = text_arg(args, "guardRule")? {
        guard_rule(rule)
    } else if let Some(category) = text_arg(args, "category")? {
        review_finding(category, text_arg(args, "rule")?, text_arg(args, "file")?)
    } else if let Some(line) = text_arg(args, "line")? {
        generic(text_arg(args, "step")?.unwrap_or("check"), line)
    } else {
        return Err(ApiError::bad_request(
            "checks.mistakes.record takes {tool, code}, {test}, {job, step?}, {guardRule}, {category, rule?, file?} or {line}",
        ));
    };
    Ok((print, source))
}

fn example_of(args: &Value) -> Result<Example, ApiError> {
    Ok(Example {
        run: text_arg(args, "run")?.map(str::to_string),
        file: text_arg(args, "file")?.map(str::to_string),
        line: args
            .get("fileLine")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok()),
    })
}

fn required_project(args: &Value, op: &str) -> Result<String, ApiError> {
    project_path(args)?
        .map(|p| p.display().to_string())
        .ok_or_else(|| {
            ApiError::bad_request(format!(
                "{op} takes {{\"path\": an absolute project folder}}"
            ))
        })
}

fn fingerprint_arg(args: &Value, op: &str) -> Result<String, ApiError> {
    text_arg(args, "fingerprint")?
        .map(str::to_string)
        .ok_or_else(|| ApiError::bad_request(format!("{op} takes a fingerprint")))
}

impl ChecksOps {
    fn ledger(&self) -> Result<&Arc<Ledger>, ApiError> {
        self.mistakes
            .ledger
            .as_ref()
            .ok_or_else(|| ApiError::internal("checks has no data folder"))
    }

    pub(crate) fn raise_rule(&self, row: &Row) -> Option<String> {
        let ledger = self.mistakes.ledger.clone()?;
        let Some(root) = self.buildable_root(&row.project) else {
            self.give_up(row);
            return None;
        };
        let now = (self.clock)();
        let mut item = card_item(row, now);
        let mount = place::mount_of(Path::new(&root), place::device)
            .map(|mount| mount.display().to_string());
        item.open = Some(json!({"folder": root, "mount": mount}));
        let id = item.id.clone();
        if let Some(inbox) = self.gate.inbox.get() {
            if inbox
                .own_item(&id)
                .is_some_and(|old| old.state == CardState::Withdrawn)
            {
                inbox.remove(&id);
            }
            inbox.raise(
                item,
                Some(Arc::new(CardAnswer {
                    ledger: ledger.clone(),
                    root,
                    data_dir: self.mistakes.data_dir.clone(),
                    launcher: self.mistakes.launcher.clone(),
                    project: row.project.clone(),
                    fingerprint: row.fingerprint.clone(),
                    clock: self.clock.clone(),
                    why: Why::default(),
                })),
            );
        }
        ledger.set_card(&row.project, &row.fingerprint, &id).ok();
        Some(id)
    }

    pub fn link_builder(
        &self,
        runner: Arc<dyn crate::cluster_dispatch_delegate::DelegateRunner>,
        worktrees: Arc<dyn crate::checks_mistakes_build::Worktrees>,
        picker: Arc<dyn crate::checks_mistakes_build::Picker>,
    ) {
        if let Some(launcher) = &self.mistakes.launcher {
            let _ = launcher.runner.set(runner);
            let _ = launcher.worktrees.set(worktrees);
            let _ = launcher.picker.set(picker);
            if let Some(ledger) = &self.mistakes.ledger {
                let _ = ledger.stop_running("the daemon restarted while it ran");
            }
            if let Some(store) = &self.evals.store {
                let _ = store.stop_running("the daemon restarted while it ran");
            }
            if let Some(jobs) = &self.upgrades.jobs {
                let _ = jobs.stop_running("the daemon restarted while it ran");
            }
        }
    }

    pub fn sweep(&self) {
        let Some(ledger) = self.mistakes.ledger.clone() else {
            return;
        };
        self.withdraw_unbuildable(&ledger);
        for row in ledger.sweep((self.clock)()).unwrap_or_default() {
            self.raise_rule(&row);
        }
    }

    pub(crate) fn feed_gate(&self, project: &str, session: &str, result: &RunResult) {
        if result.verdict != Verdict::Fail {
            return;
        }
        let Some(ledger) = self.mistakes.ledger.clone() else {
            return;
        };
        if let Some(dir) = self.mistakes.data_dir.as_deref() {
            if log_off(dir, project) {
                return;
            }
        }
        let now = (self.clock)();
        let project = ledger_key(project);
        for (print, example) in prints_of_run(result) {
            let hit = Hit {
                at_ms: now,
                session: session.to_string(),
                source: Source::Gate,
                example,
            };
            if let Ok(Some(row)) = ledger.record(&project, &print, hit, now) {
                self.raise_rule(&row);
            }
        }
        self.sweep();
    }

    pub(crate) fn mistakes_list(&self, args: &Value) -> Result<Value, ApiError> {
        let ledger = self.ledger()?;
        let now = (self.clock)();
        let given = project_path(args)?.map(|p| p.display().to_string());
        let project = given.as_deref().map(ledger_key);
        if let Some(fingerprint) = text_arg(args, "fingerprint")? {
            let project = project
                .ok_or_else(|| ApiError::bad_request("a fingerprint needs the project's path"))?;
            let project = self.key_for(&project, fingerprint);
            let row = ledger
                .get(&project, fingerprint)
                .ok_or_else(|| ApiError::bad_request("no such fingerprint in the ledger"))?;
            let mut out = row_json(&row, now);
            out["brief"] = json!(brief(&row, map_of(&project).as_deref(), now));
            return Ok(json!({"mistakes": [out]}));
        }
        let source = crate::checks_corrections::source_filter(args)?;
        let mut rows = ledger.rows(None);
        let repos = self.repo_map(project.as_deref(), &rows);
        rows.sort_by_key(|r| std::cmp::Reverse(r.tally(now).count));
        let mut list: Vec<Value> = Vec::new();
        for row in &rows {
            if source.is_some_and(|s| !row.hits.iter().any(|h| h.source == s)) {
                continue;
            }
            let local = if is_repo_key(&row.project) {
                repos.get(&row.project).cloned()
            } else {
                Some(row.project.clone())
            };
            if project.is_some() && local != project && local != given {
                continue;
            }
            let mut out = row_json(row, now);
            if let Some(local) = local.filter(|l| *l != row.project) {
                out["repo"] = json!(row.project);
                out["project"] = json!(local);
            }
            list.push(out);
        }
        Ok(json!({"mistakes": list}))
    }

    fn local_projects(
        &self,
        project: Option<&str>,
        rows: &[Row],
    ) -> std::collections::BTreeSet<String> {
        let mut locals: std::collections::BTreeSet<String> = rows
            .iter()
            .filter(|r| !is_repo_key(&r.project))
            .map(|r| r.project.clone())
            .collect();
        locals.extend(project.map(str::to_string));
        locals.extend(self.kept_projects());
        if let Some(settings) = &self.gate.settings {
            locals.extend(settings.all().into_keys());
        }
        locals
    }

    fn repo_map(
        &self,
        project: Option<&str>,
        rows: &[Row],
    ) -> std::collections::BTreeMap<String, String> {
        let mut map = std::collections::BTreeMap::new();
        for local in self.local_projects(project, rows) {
            if let Some(repo) = repo_of(Path::new(&local)) {
                map.entry(repo).or_insert(local);
            }
        }
        map
    }

    fn key_for(&self, local: &str, fingerprint: &str) -> String {
        let Some(ledger) = &self.mistakes.ledger else {
            return local.to_string();
        };
        if ledger.get(local, fingerprint).is_some() {
            return local.to_string();
        }
        let main = ledger_key(local);
        if ledger.get(&main, fingerprint).is_some() {
            return main;
        }
        repo_of(Path::new(local))
            .filter(|repo| ledger.get(repo, fingerprint).is_some())
            .unwrap_or(main)
    }

    pub(crate) fn mistakes_propose(&self, args: &Value) -> Result<Value, ApiError> {
        let op = "checks.mistakes.propose";
        let project = required_project(args, op)?;
        let fingerprint = fingerprint_arg(args, op)?;
        let project = self.key_for(&project, &fingerprint);
        let row = self
            .ledger()?
            .propose(&project, &fingerprint, (self.clock)())
            .map_err(ApiError::bad_request)?;
        let Some(card) = self.raise_rule(&row) else {
            return Err(ApiError::bad_request(t::inbox::refused_not_buildable(
                short_name(&project),
            )));
        };
        Ok(json!({"mistake": row_json(&row, (self.clock)()), "card": card}))
    }

    pub(crate) fn mistakes_record(&self, args: &Value) -> Result<Value, ApiError> {
        let project = ledger_key(&required_project(args, "checks.mistakes.record")?);
        let (print, source) = print_of(args)?;
        let session = text_arg(args, "session")?
            .unwrap_or(source.as_str())
            .to_string();
        let now = (self.clock)();
        let hit = Hit {
            at_ms: now,
            session,
            source,
            example: example_of(args)?,
        };
        let ledger = self.ledger()?;
        let raised = ledger
            .record(&project, &print, hit, now)
            .map_err(ApiError::internal)?;
        let card = raised.as_ref().and_then(|row| self.raise_rule(row));
        self.sweep();
        let row = ledger
            .get(&project, &print.key)
            .ok_or_else(|| ApiError::internal("the ledger lost the row"))?;
        Ok(json!({"mistake": row_json(&row, now), "card": card}))
    }

    pub(crate) fn mistakes_answer(&self, args: &Value) -> Result<Value, ApiError> {
        let op = "checks.mistakes.answer";
        let project = required_project(args, op)?;
        let fingerprint = fingerprint_arg(args, op)?;
        let root = ledger_key(&project);
        let project = self.key_for(&project, &fingerprint);
        let ledger = self.ledger()?;
        let now = (self.clock)();
        let answer = text_arg(args, "answer")?.unwrap_or("");
        if answer == "ruled" {
            let rule = text_arg(args, "rule")?
                .ok_or_else(|| ApiError::bad_request("ruled takes the rule id"))?;
            let row = ledger
                .ruled(&project, &fingerprint, rule)
                .map_err(ApiError::bad_request)?;
            return Ok(json!({"mistake": row_json(&row, now)}));
        }
        let answer = Answer::parse(answer).ok_or_else(|| {
            ApiError::bad_request("answer is one of write, not_now, never, ruled")
        })?;
        let tool = text_arg(args, "tool")?;
        let (row, brief, unstarted) = apply(
            ledger,
            self.mistakes.data_dir.as_deref(),
            self.mistakes.launcher.as_deref(),
            &self.clock,
            Want {
                project: &project,
                root: &root,
                fingerprint: &fingerprint,
                answer,
                tool,
            },
        )
        .map_err(ApiError::bad_request)?;
        let card = row.card.as_deref().filter(|_| unstarted.is_none());
        if let (Some(inbox), Some(card)) = (self.gate.inbox.get(), card) {
            inbox.withdraw(card);
        }
        let mut out = json!({"mistake": row_json(&row, now)});
        if row.state == State::Accepted {
            out["brief"] = json!(brief);
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "mistakes_tests.rs"]
mod checks_mistakes_tests;
