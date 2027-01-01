use crate::checks_asks::setup::resolve_project;
use crate::checks_asks::setup_parts::{job_title, job_why};
use crate::checks_mistakes_build::local_clone;
use crate::checks_ops::ChecksOps;
use crate::checks_upgrades::{card_id, root_arg};
use notchling_engine::lanes::quote;
use notchling_local_api::ApiError;
use notchling_locale as t;
use notchling_work::checks::ledger::BuildState;
use notchling_work::checks::lessons::{of_card, reason, unread, Lesson, Off, Offs, State};
use notchling_work::checks::model::{Scorecard, Stack};
use notchling_work::checks::repo;
use notchling_work::checks::setup_branch::Held;
use notchling_work::checks::upgrades::{job, Job, JobState, Row};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub(crate) fn off_error(job: &Job, off: &Off) -> ApiError {
    let because = match off.by_agent {
        true => t::settings::checks_lessons_by_agent(&off.reason),
        false => t::settings::checks_lessons_off_because(&off.reason),
    };
    let said = t::settings::checks_lessons_refused(&job_title(job), &because);
    ApiError::bad_request(said).with_reason("lesson_off")
}

pub(crate) fn with_was(text: String, was: Option<&Off>) -> String {
    let Some(off) = was else {
        return text;
    };
    let said = match off.by_agent {
        true => t::settings::checks_lessons_was_off_by_agent(&off.reason),
        false => t::settings::checks_lessons_was_off(&off.reason),
    };
    format!("{text} {said}")
}

pub(crate) fn was_json(off: &Off) -> Value {
    let mut out = json!({"reason": off.reason, "rev": off.rev});
    if off.by_agent {
        out["byAgent"] = json!(true);
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Work {
    Kept,
    Asked,
    Waiting,
    Ready,
    Running,
}

impl Work {
    fn word(self) -> Option<&'static str> {
        match self {
            Work::Kept | Work::Asked => None,
            Work::Waiting => Some("waiting"),
            Work::Ready => Some("filled"),
            Work::Running => Some("running"),
        }
    }
}

pub(crate) struct Asked {
    pub(crate) project: String,
    pub(crate) title: String,
    pub(crate) why: Option<String>,
    pub(crate) same: bool,
    pub(crate) ready: bool,
    pub(crate) carried: bool,
    pub(crate) now: Value,
    reason: Option<String>,
    seen: Seen,
}

struct Seen {
    card: Result<Scorecard, String>,
    stacks: Vec<Stack>,
}

impl Seen {
    fn lessons(&self, offs: &[Off]) -> Vec<Lesson> {
        match &self.card {
            Ok(card) => of_card(card, offs),
            Err(_) => unread(&self.stacks, offs),
        }
    }
}

struct AtWork {
    folder: String,
    job: String,
    state: Work,
    pull: Option<u64>,
    kept: Option<Held>,
    carried: bool,
}

fn kept(row: &Row) -> Option<Held> {
    let builder = row.builder.as_ref()?;
    let done = builder.state == BuildState::Done && row.state == JobState::Declined;
    row.held().filter(|_| done)
}

fn carried(rows: &[Row], row: &Row) -> bool {
    let on_it = |other: &Row| other.holds().iter().any(|held| row.is(held));
    rows.iter()
        .filter(|other| other.project == row.project && other.state == JobState::Filled)
        .any(on_it)
}

fn stopped_by(work: &[AtWork], job: &Job) -> Result<(), ApiError> {
    if work.iter().any(|work| work.state == Work::Running) {
        let said = t::settings::checks_upgrades_busy();
        return Err(ApiError::bad_request(said).with_reason("running"));
    }
    match work
        .iter()
        .find_map(|work| Some((&work.folder, work.pull?)))
    {
        Some((folder, pull)) => {
            let (title, number, path) = (job_title(job), pull.to_string(), quote(folder));
            let said =
                t::settings::checks_lessons_pull_open(&title, folder, &number, &job.id, &path);
            Err(ApiError::bad_request(said).with_reason("pull_open"))
        }
        None => Ok(()),
    }
}

fn now_json<'a>(
    state: Option<State>,
    job: Option<&Job>,
    off: Option<&Off>,
    mut work: impl Iterator<Item = &'a AtWork> + Clone,
) -> Value {
    let mut out = json!({
        "state": state,
        "rev": job.map(|job| job.rev),
        "offMs": off.map(|off| off.at_ms),
    });
    if state == Some(State::Off) {
        return out;
    }
    if work.clone().map(|work| work.state).max() == Some(Work::Ready) {
        out["job"] = json!(Work::Ready.word());
    }
    if work.any(|work| work.carried) {
        out["carried"] = json!(true);
    }
    out
}

fn in_main(project: &Path) -> Option<PathBuf> {
    let has_git = |dir: &&Path| std::fs::symlink_metadata(dir.join(".git")).is_ok();
    let top = project.ancestors().find(has_git)?;
    let main = repo::main_root(top)?;
    let main = std::fs::canonicalize(&main).unwrap_or(main);
    let inside = project.strip_prefix(top).ok()?;
    let same: PathBuf = main.components().chain(inside.components()).collect();
    Some(same).filter(|same| same.is_dir())
}

fn unknown(id: &str) -> ApiError {
    ApiError::bad_request(t::settings::checks_lessons_no_id(id)).with_reason("unknown_lesson")
}

fn lesson_json(lesson: &Lesson, offs: &[Off], work: &[AtWork]) -> Value {
    let job = lesson.job;
    let work = work.iter().filter(|work| work.job == job.id);
    let pull = work.clone().find_map(|work| work.pull);
    let at_work = work.clone().map(|work| work.state).max();
    let off = offs.iter().find(|off| off.lesson == job.id);
    let mut out = json!({
        "id": job.id,
        "stack": job.stack,
        "item": job.item,
        "title": job_title(job),
        "why": job_why(job),
        "size": job.size,
        "rev": job.rev,
        "state": lesson.state,
        "expected": now_json(Some(lesson.state), Some(job), off, work.clone()),
    });
    if let Some(at_work) = at_work.and_then(Work::word) {
        out["job"] = json!(at_work);
    }
    if let Some(pull) = pull {
        out["pull"] = json!(pull);
    }
    if work.clone().any(|work| work.carried) {
        out["carried"] = json!(true);
    }
    let kept = work.clone().find_map(|work| work.kept.as_ref());
    if let Some(kept) = kept.filter(|_| lesson.state != State::On) {
        out["keptBranch"] = json!(kept.branch);
    }
    if let Some(file) = &lesson.unread {
        out["unread"] = json!(file);
    }
    match &lesson.off {
        Some(off) if lesson.state == State::Off => {
            out["reason"] = json!(off.reason);
            out["offMs"] = json!(off.at_ms);
            out["offRev"] = json!(off.rev);
            if off.by_agent {
                out["byAgent"] = json!(true);
            }
        }
        Some(off) => out["was"] = was_json(off),
        None => {}
    }
    out
}

impl ChecksOps {
    pub(crate) fn lesson_project(&self, root: &Path) -> String {
        let temp_roots = self.offers.temp_roots();
        let project = resolve_project(root, self.sets.home.as_deref(), &temp_roots);
        let project = project.unwrap_or_else(|| root.to_path_buf());
        in_main(&project).unwrap_or(project).display().to_string()
    }

    pub(crate) fn lesson_offs(&self, root: &str) -> Result<Vec<Off>, String> {
        match &self.upgrades.offs {
            Some(offs) => offs.of(&self.lesson_project(Path::new(root))),
            None => Ok(Vec::new()),
        }
    }

    pub(crate) fn lesson_off(&self, root: &str, job: &Job) -> Result<Option<Off>, String> {
        let offs = self.lesson_offs(root)?;
        Ok(offs
            .into_iter()
            .find(|off| off.lesson == job.id && off.holds(job)))
    }

    pub(crate) fn lesson_refusal(&self, root: &str, job: &Job) -> Option<ApiError> {
        match self.lesson_off(root, job) {
            Ok(off) => off.map(|off| off_error(job, &off)),
            Err(why) => Some(ApiError::internal(why)),
        }
    }

    fn work_on(&self, project: &str) -> Result<Vec<AtWork>, String> {
        let mut out: Vec<AtWork> = Vec::new();
        if let Some(queue) = &self.upgrades.setup_queue {
            let waiting = queue.waiting(None)?.into_iter();
            out.extend(waiting.map(|row| AtWork {
                folder: row.project,
                job: row.job,
                state: Work::Waiting,
                pull: None,
                kept: None,
                carried: false,
            }));
        }
        let rows = match &self.upgrades.jobs {
            Some(store) => store.read(None)?,
            None => Vec::new(),
        };
        out.extend(rows.iter().filter_map(|row| {
            let kept = kept(row);
            let state = match row.state {
                JobState::Asked => Work::Asked,
                JobState::Filled => Work::Ready,
                _ if row.busy() => Work::Running,
                _ if kept.is_some() => Work::Kept,
                _ => return None,
            };
            let ready = state == Work::Ready;
            Some(AtWork {
                folder: row.project.clone(),
                job: row.job.clone(),
                state,
                pull: ready.then(|| self.pull_of(&rows, row)).flatten(),
                kept,
                carried: ready && carried(&rows, row),
            })
        }));
        let mut ours: BTreeMap<String, bool> = BTreeMap::new();
        out.retain(|work| {
            let same = || {
                work.folder == project || self.lesson_project(Path::new(&work.folder)) == project
            };
            *ours.entry(work.folder.clone()).or_insert_with(same)
        });
        Ok(out)
    }

    fn look_at(&self, project: &str) -> Seen {
        let card = self.base_card(Path::new(project));
        let kept = match &card {
            Ok(_) => None,
            Err(_) => self.kept_card(project),
        };
        Seen {
            card,
            stacks: kept.map(|card| card.stacks).unwrap_or_default(),
        }
    }

    fn still_there(&self, folder: &str, kept: &Held) -> bool {
        let launcher = self.mistakes.launcher.as_ref();
        let trees = launcher.and_then(|l| l.worktrees.get());
        let clone = local_clone(Path::new(folder));
        trees.zip(clone).is_some_and(|(trees, clone)| {
            trees.carries(&clone, &kept.branch, &kept.head, None) == Ok(true)
        })
    }

    fn lesson_rows(&self, project: &str, seen: &Seen) -> Result<Vec<Value>, ApiError> {
        let offs = self.lesson_offs(project).map_err(ApiError::internal)?;
        let mut work = self.work_on(project).map_err(ApiError::internal)?;
        work.retain(|work| {
            let kept = work.kept.as_ref();
            kept.is_none_or(|kept| self.still_there(&work.folder, kept))
        });
        let lessons = seen.lessons(&offs);
        let row = |lesson: &Lesson| lesson_json(lesson, &offs, &work);
        Ok(lessons.iter().map(row).collect())
    }

    pub(crate) fn lessons_list(&self, args: &Value) -> Result<Value, ApiError> {
        let root = root_arg(args, "checks.lessons.list")?;
        let project = self.lesson_project(Path::new(&root));
        let seen = self.look_at(&project);
        let rows = self.lesson_rows(&project, &seen)?;
        let mut reply = json!({"project": project, "lessons": rows});
        match &seen.card {
            Err(why) => reply["unread"] = json!(why),
            Ok(card) if card.files_cut => reply["filesCut"] = json!(true),
            Ok(_) => {}
        }
        Ok(reply)
    }

    pub(crate) fn lesson_folder(&self, args: &Value) -> Result<String, ApiError> {
        let root = root_arg(args, "checks.lessons.set")?;
        Ok(self.lesson_project(Path::new(&root)))
    }

    pub(crate) fn lesson_asked(&self, args: &Value) -> Result<Asked, ApiError> {
        let project = self.lesson_folder(args)?;
        let id = args["lesson"].as_str().unwrap_or_default();
        let on = args["on"]
            .as_bool()
            .ok_or_else(|| ApiError::bad_request("on is true or false").with_reason("bad_value"))?;
        let job = job(id);
        let this = |off: &&Off| off.lesson == id;
        let offs = self.lesson_offs(&project).map_err(ApiError::internal)?;
        if job.is_none() && (!on || !offs.iter().any(|off| this(&off))) {
            return Err(unknown(id));
        }
        let seen = self.look_at(&project);
        let offs = self.lesson_offs(&project).map_err(ApiError::internal)?;
        let off = offs.iter().find(this);
        let lessons = seen.lessons(&offs);
        let found = lessons.iter().find(|lesson| lesson.job.id == id);
        let work = self.at_work_on(&project, id)?;
        let reason = match (on, job) {
            (false, Some(job)) => {
                let reason = may_turn_off(job, found, &args["reason"])?;
                stopped_by(&work, job)?;
                Some(reason)
            }
            _ => None,
        };
        let state = found.map(|lesson| lesson.state);
        Ok(Asked {
            title: job.map_or_else(|| id.to_string(), job_title),
            why: job.map(job_why),
            same: match on {
                true => off.is_none(),
                false => state == Some(State::Off),
            },
            ready: !on && work.iter().any(|work| work.state == Work::Ready),
            carried: !on && work.iter().any(|work| work.carried),
            now: now_json(state, job, off, work.iter()),
            project,
            reason,
            seen,
        })
    }

    pub(crate) fn lessons_set(&self, args: &Value) -> Result<Value, ApiError> {
        let id = args["lesson"].as_str().unwrap_or_default();
        let offs = self.upgrades.offs.as_ref();
        let offs =
            offs.ok_or_else(|| ApiError::internal(t::settings::checks_upgrades_no_data()))?;
        let asked = self.lesson_asked(args)?;
        if args.get("expected").is_some_and(|was| *was != asked.now) {
            let said = t::settings::checks_lessons_changed();
            return Err(ApiError::bad_request(said).with_reason("stale"));
        }
        let project = asked.project;
        match asked.reason {
            Some(reason) => {
                let off = Off {
                    project: project.clone(),
                    lesson: id.to_string(),
                    rev: job(id).map_or(1, |job| job.rev),
                    reason,
                    at_ms: (self.clock)(),
                    by_agent: args["byAgent"] == json!(true),
                };
                self.turn_off(offs, off)?;
            }
            None => drop(offs.remove(&project, id).map_err(ApiError::internal)?),
        }
        let rows = self.lesson_rows(&project, &asked.seen)?;
        let lesson = rows.into_iter().find(|row| row["id"] == id);
        Ok(json!({"project": project, "id": id, "lesson": lesson}))
    }

    fn at_work_on(&self, project: &str, id: &str) -> Result<Vec<AtWork>, ApiError> {
        let mut work = self.work_on(project).map_err(ApiError::internal)?;
        work.retain(|work| work.job == id);
        Ok(work)
    }

    pub(crate) fn turn_off(&self, offs: &Offs, off: Off) -> Result<(), ApiError> {
        let job = job(&off.lesson).ok_or_else(|| unknown(&off.lesson))?;
        let project = off.project.clone();
        let before = offs.set(off).map_err(ApiError::internal)?;
        let put = self.put_work_aside(&project, job);
        if put.is_err() {
            let back = match before {
                Some(before) => offs.set(before),
                None => offs.remove(&project, &job.id),
            };
            back.map_err(ApiError::internal)?;
        }
        put
    }

    fn put_work_aside(&self, project: &str, job: &Job) -> Result<(), ApiError> {
        let folders: Vec<String>;
        {
            let opening = self.opening();
            let work = self.at_work_on(project, &job.id)?;
            stopped_by(&work, job)?;
            let opens = |work: &AtWork| work.state == Work::Ready && opening.contains(&work.folder);
            if work.iter().any(opens) {
                let said = t::settings::checks_lessons_busy();
                return Err(ApiError::bad_request(said).with_reason("running"));
            }
            let work = work.into_iter().filter(|work| work.state != Work::Kept);
            let once: BTreeSet<String> = work.map(|work| work.folder).collect();
            folders = once.into_iter().collect();
            self.put_aside(&folders, job)?;
        }
        for folder in &folders {
            if let Some(inbox) = self.gate.inbox.get() {
                inbox.withdraw(&card_id(folder, &job.id));
            }
            self.close_pull_cards(folder, &job.id, None);
        }
        Ok(())
    }
}

fn may_turn_off(job: &Job, found: Option<&Lesson>, why: &Value) -> Result<String, ApiError> {
    let refuse = |said: String, reason: &str| Err(ApiError::bad_request(said).with_reason(reason));
    let Some(reason) = why.as_str().and_then(reason) else {
        let said = t::settings::checks_lessons_needs_reason().to_string();
        return refuse(said, "reason_required");
    };
    let Some(found) = found else {
        let said = t::settings::checks_upgrades_no_fit(&job.id);
        return refuse(said, "does_not_fit");
    };
    if found.state == State::On {
        let said = t::settings::checks_lessons_has_it(&job_title(job));
        return refuse(said, "already_on");
    }
    Ok(reason)
}
