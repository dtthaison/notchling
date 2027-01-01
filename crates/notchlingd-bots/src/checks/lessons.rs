use crate::checks_asks::setup::resolve_project;
use crate::checks_asks::setup_parts::{job_title, job_why};
use crate::checks_ops::ChecksOps;
use crate::checks_upgrades::{card_id, root_arg};
use notchling_local_api::ApiError;
use notchling_locale as t;
use notchling_work::checks::lessons::{of_card, reason, unread, Lesson, Off, Offs, State};
use notchling_work::checks::repo;
use notchling_work::checks::upgrades::{job, Job, JobState};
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
    Asked,
    Waiting,
    Ready,
    Running,
}

impl Work {
    fn word(self) -> Option<&'static str> {
        match self {
            Work::Asked => None,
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
    pub(crate) now: Value,
    reason: Option<String>,
}

struct AtWork {
    folder: String,
    job: String,
    state: Work,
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

fn lesson_json(lesson: &Lesson, at_work: Option<&Work>) -> Value {
    let job = lesson.job;
    let mut out = json!({
        "id": job.id,
        "stack": job.stack,
        "item": job.item,
        "title": job_title(job),
        "why": job_why(job),
        "size": job.size,
        "rev": job.rev,
        "state": lesson.state,
    });
    if let Some(at_work) = at_work.and_then(|work| work.word()) {
        out["job"] = json!(at_work);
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
            }));
        }
        let rows = match &self.upgrades.jobs {
            Some(store) => store.read(None)?,
            None => Vec::new(),
        };
        out.extend(rows.into_iter().filter_map(|row| {
            let state = match row.state {
                JobState::Asked => Work::Asked,
                JobState::Filled => Work::Ready,
                JobState::Running => Work::Running,
                _ => return None,
            };
            Some(AtWork {
                folder: row.project,
                job: row.job,
                state,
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

    fn jobs_at_work(&self, project: &str) -> Result<BTreeMap<String, Work>, String> {
        let mut out: BTreeMap<String, Work> = BTreeMap::new();
        for work in self.work_on(project)? {
            let state = out.entry(work.job).or_insert(work.state);
            *state = (*state).max(work.state);
        }
        Ok(out)
    }

    fn lessons_of(&self, project: &str) -> Result<(Vec<Lesson>, Option<String>, bool), ApiError> {
        let offs = self.lesson_offs(project).map_err(ApiError::internal)?;
        Ok(match self.base_card(Path::new(project)) {
            Ok(card) => (of_card(&card, &offs), None, card.files_cut),
            Err(why) => {
                let stacks = self.usable(project).map(|card| card.stacks);
                (unread(&stacks.unwrap_or_default(), &offs), Some(why), false)
            }
        })
    }

    pub(crate) fn lessons_list(&self, args: &Value) -> Result<Value, ApiError> {
        let root = root_arg(args, "checks.lessons.list")?;
        let project = self.lesson_project(Path::new(&root));
        let (lessons, unread, cut) = self.lessons_of(&project)?;
        let at_work = self.jobs_at_work(&project).map_err(ApiError::internal)?;
        let rows: Vec<Value> = lessons
            .iter()
            .map(|lesson| lesson_json(lesson, at_work.get(&lesson.job.id)))
            .collect();
        let mut reply = json!({"project": project, "lessons": rows});
        if let Some(why) = unread {
            reply["unread"] = json!(why);
        }
        if cut {
            reply["filesCut"] = json!(true);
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
        let offs = self.lesson_offs(&project).map_err(ApiError::internal)?;
        let off = offs.iter().find(|off| off.lesson == id);
        if job.is_none() && (!on || off.is_none()) {
            return Err(unknown(id));
        }
        let (lessons, ..) = self.lessons_of(&project)?;
        let found = lessons.iter().find(|lesson| lesson.job.id == id);
        let reason = match (on, job) {
            (false, Some(job)) => Some(self.may_turn_off(&project, job, found, &args["reason"])?),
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
            now: json!({
                "state": state,
                "rev": job.map(|job| job.rev),
                "offMs": off.map(|off| off.at_ms),
            }),
            project,
            reason,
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
        let (lessons, ..) = self.lessons_of(&project)?;
        let at_work = self.jobs_at_work(&project).map_err(ApiError::internal)?;
        let lesson = lessons
            .iter()
            .find(|lesson| lesson.job.id == id)
            .map(|lesson| lesson_json(lesson, at_work.get(id)));
        Ok(json!({"project": project, "id": id, "lesson": lesson}))
    }

    fn at_work_on(&self, project: &str, id: &str) -> Result<Vec<AtWork>, ApiError> {
        let mut work = self.work_on(project).map_err(ApiError::internal)?;
        work.retain(|work| work.job == id);
        Ok(work)
    }

    fn may_turn_off(
        &self,
        project: &str,
        job: &Job,
        found: Option<&Lesson>,
        why: &Value,
    ) -> Result<String, ApiError> {
        let refuse =
            |said: String, reason: &str| Err(ApiError::bad_request(said).with_reason(reason));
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
        let work = self.at_work_on(project, &job.id)?;
        match work.iter().map(|work| work.state).max() {
            Some(Work::Running) => {
                refuse(t::settings::checks_upgrades_busy().to_string(), "running")
            }
            Some(Work::Ready) => {
                refuse(t::settings::checks_lessons_ready(&job_title(job)), "ready")
            }
            _ => Ok(reason),
        }
    }

    fn turn_off(&self, offs: &Offs, off: Off) -> Result<(), ApiError> {
        let work = self.at_work_on(&off.project, &off.lesson)?;
        let job = job(&off.lesson).ok_or_else(|| unknown(&off.lesson))?;
        offs.set(off).map_err(ApiError::internal)?;
        let folders: BTreeSet<String> = work.into_iter().map(|work| work.folder).collect();
        for folder in folders {
            let _ = self.decline_job(&folder, job);
            if let Some(inbox) = self.gate.inbox.get() {
                inbox.withdraw(&card_id(&folder, &job.id));
            }
        }
        Ok(())
    }
}
