use crate::checks_asks::setup::resolve_project;
use crate::checks_asks::setup_parts::{job_title, job_why};
use crate::checks_ops::ChecksOps;
use crate::checks_upgrades::{card_id, root_arg};
use notchling_local_api::ApiError;
use notchling_locale as t;
use notchling_work::checks::lessons::{of_card, reason, unread, Lesson, Off, Offs, State};
use notchling_work::checks::upgrades::{job, Job, JobState};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) fn off_error(job: &Job, off: &Off) -> ApiError {
    let said = t::settings::checks_lessons_refused(&job_title(job), &off.reason);
    ApiError::bad_request(said).with_reason("lesson_off")
}

pub(crate) fn why_again(job: &Job, offs: &[Off]) -> String {
    let why = job_why(job);
    match offs.iter().find(|off| off.lesson == job.id) {
        Some(off) => format!("{why} {}", t::settings::checks_lessons_was_off(&off.reason)),
        None => why,
    }
}

fn lesson_json(lesson: &Lesson, at_work: Option<&&'static str>) -> Value {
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
    if let Some(at_work) = at_work {
        out["job"] = json!(at_work);
    }
    match &lesson.off {
        Some(off) if lesson.state == State::Off => {
            out["reason"] = json!(off.reason);
            out["offMs"] = json!(off.at_ms);
            out["offRev"] = json!(off.rev);
        }
        Some(off) => out["was"] = json!({"reason": off.reason, "rev": off.rev}),
        None => {}
    }
    out
}

impl ChecksOps {
    fn lesson_project(&self, root: &Path) -> String {
        let temp_roots = self.offers.temp_roots();
        resolve_project(root, self.sets.home.as_deref(), &temp_roots)
            .unwrap_or_else(|| root.to_path_buf())
            .display()
            .to_string()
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

    fn jobs_at_work(&self, project: &str) -> Result<BTreeMap<String, &'static str>, String> {
        let mut out = BTreeMap::new();
        if let Some(queue) = &self.upgrades.setup_queue {
            let waiting = queue.queued_jobs(project)?.into_iter();
            out.extend(waiting.map(|job| (job, "waiting")));
        }
        let rows = match &self.upgrades.jobs {
            Some(store) => store.read(Some(project))?,
            None => Vec::new(),
        };
        for row in rows {
            match row.state {
                JobState::Running | JobState::Filled => out.insert(row.job, row.state.as_str()),
                _ => None,
            };
        }
        Ok(out)
    }

    fn lessons_of(&self, project: &str) -> Result<(Vec<Lesson>, Option<String>), ApiError> {
        let offs = self.lesson_offs(project).map_err(ApiError::internal)?;
        Ok(match self.base_card(Path::new(project)) {
            Ok(card) => (of_card(&card, &offs), None),
            Err(why) => {
                let stacks = self.usable(project).map(|card| card.stacks);
                (unread(&stacks.unwrap_or_default(), &offs), Some(why))
            }
        })
    }

    pub(crate) fn lessons_list(&self, args: &Value) -> Result<Value, ApiError> {
        let root = root_arg(args, "checks.lessons.list")?;
        let project = self.lesson_project(Path::new(&root));
        let (lessons, unread) = self.lessons_of(&project)?;
        let at_work = self.jobs_at_work(&project).map_err(ApiError::internal)?;
        let rows: Vec<Value> = lessons
            .iter()
            .map(|lesson| lesson_json(lesson, at_work.get(&lesson.job.id)))
            .collect();
        let mut reply = json!({"project": project, "lessons": rows});
        if let Some(why) = unread {
            reply["unread"] = json!(why);
        }
        Ok(reply)
    }

    pub(crate) fn lessons_set(&self, args: &Value) -> Result<Value, ApiError> {
        let root = root_arg(args, "checks.lessons.set")?;
        let id = args["lesson"].as_str().unwrap_or_default();
        let job = job(id).ok_or_else(|| {
            ApiError::bad_request(t::settings::checks_lessons_no_id(id))
                .with_reason("unknown_lesson")
        })?;
        let on = args["on"]
            .as_bool()
            .ok_or_else(|| ApiError::bad_request("on is true or false").with_reason("bad_value"))?;
        let offs = self.upgrades.offs.as_ref();
        let offs =
            offs.ok_or_else(|| ApiError::internal(t::settings::checks_upgrades_no_data()))?;
        let project = self.lesson_project(Path::new(&root));
        match on {
            true => drop(offs.remove(&project, &job.id).map_err(ApiError::internal)?),
            false => self.turn_off(offs, &project, job, &args["reason"])?,
        }
        let (lessons, _) = self.lessons_of(&project)?;
        let at_work = self.jobs_at_work(&project).map_err(ApiError::internal)?;
        let lesson = lessons
            .iter()
            .find(|lesson| lesson.job.id == job.id)
            .map(|lesson| lesson_json(lesson, at_work.get(&job.id)));
        Ok(json!({"project": project, "lesson": lesson}))
    }

    fn turn_off(
        &self,
        offs: &Offs,
        project: &str,
        job: &'static Job,
        why: &Value,
    ) -> Result<(), ApiError> {
        let refuse =
            |said: String, reason: &str| Err(ApiError::bad_request(said).with_reason(reason));
        let Some(reason) = why.as_str().and_then(reason) else {
            let said = t::settings::checks_lessons_needs_reason().to_string();
            return refuse(said, "reason_required");
        };
        let (lessons, _) = self.lessons_of(project)?;
        match lessons.iter().find(|lesson| lesson.job.id == job.id) {
            None => {
                let said = t::settings::checks_upgrades_no_fit(&job.id);
                return refuse(said, "does_not_fit");
            }
            Some(lesson) if lesson.state == State::On => {
                let said = t::settings::checks_lessons_has_it(&job_title(job));
                return refuse(said, "already_on");
            }
            Some(_) => {}
        }
        let rows = self.upgrade_jobs()?.read(Some(project));
        let row = rows.map_err(ApiError::internal)?;
        let row = row.into_iter().find(|row| row.job == job.id);
        let state = row.map(|row| row.state);
        if state == Some(JobState::Running) {
            return refuse(t::settings::checks_upgrades_busy().to_string(), "running");
        }
        offs.set(Off {
            project: project.to_string(),
            lesson: job.id.clone(),
            rev: job.rev,
            reason,
            at_ms: (self.clock)(),
        })
        .map_err(ApiError::internal)?;
        let queue = self.upgrades.setup_queue.as_ref();
        let waits = queue
            .and_then(|queue| queue.queued_jobs(project).ok())
            .is_some_and(|waiting| waiting.contains(&job.id));
        if waits || state == Some(JobState::Asked) {
            let _ = self.decline_job(project, job);
            if let Some(inbox) = self.gate.inbox.get() {
                inbox.withdraw(&card_id(project, &job.id));
            }
        }
        Ok(())
    }
}
