use super::{
    input, notes, pull_quota_who, read_rules, Key, Outcome, Pass, ReviewHeads, RulesRead, Step,
    MAX_WALLS, PULL_DAILY_CAP, PULL_QUOTA_KIND, QUOTA_KIND, REVIEW_DAILY_CAP,
};
use crate::bots_review_ports::{ReviewError, ReviewRequest, Reviewed};
use crate::bots_review_post::{Done, PENDING};
use notchling_locale as t;
use notchling_work::bots::outputs::sha_of;
use notchling_work::bots::review::{PartOf, Verdict, PROMPT_VERSION};
use notchling_work::bots::review_parts::{
    join, report_in_parts, split, too_large_in_parts, LeftOut, LeftReason, Part, Split,
    MAX_HUNK_LINES,
};
use notchling_work::bots::review_post::PostRecord;
use notchling_work::delivery::check_names::DELIVERY_FILE;
use notchling_work::delivery::tier::{listed_generated, Listed};
use notchling_work::github::{Diff, Pull, MAX_DIFF};

const VERDICT_PARTIAL: &str = "partial";
const MAX_KEPT: usize = 16;
const MAX_RETRIES: u32 = 2;

pub(super) fn part_verdict(verdict: Verdict, unread: bool) -> &'static str {
    if unread && verdict == Verdict::Merge {
        VERDICT_PARTIAL
    } else {
        verdict.as_str()
    }
}

pub(super) struct Whole<'a> {
    pub diff: &'a str,
    pub bytes: &'a [u8],
    pub done: &'a Reviewed,
    pub read: &'a RulesRead,
    pub rules_file: &'a str,
    pub left: &'a [String],
    pub cut: bool,
    pub unread: bool,
    pub outcome: Outcome,
}

struct Reserved {
    project: String,
    pull: String,
    at: i64,
}

fn why_left(reason: LeftReason, count: usize) -> String {
    let number = count as u64;
    let text = count.to_string();
    match reason {
        LeftReason::Lockfile => t::bots::review_why_lock_file(number),
        LeftReason::Generated => t::bots::review_why_generated(&text),
        LeftReason::Binary | LeftReason::Asset => t::bots::review_why_binary(&text),
        LeftReason::Rename => t::bots::review_why_rename(&text),
        LeftReason::TooLarge => t::bots::review_why_too_large(&text),
        LeftReason::NoRoom => t::bots::review_why_no_room(&text),
        LeftReason::Cut => t::bots::review_why_cut(&text),
        LeftReason::NoAnswer => t::bots::review_why_no_answer(&text),
    }
}

fn parts_note(number: u64, parts: usize, left: &[LeftOut]) -> Option<[String; 3]> {
    let pull = number.to_string();
    let count = parts.to_string();
    if left.is_empty() {
        return (parts > 1).then(|| {
            let note = t::bots::review_run_parts(&pull, &count);
            [note.clone(), note.clone(), note]
        });
    }
    let why: Vec<String> = [
        LeftReason::Lockfile,
        LeftReason::Generated,
        LeftReason::Binary,
        LeftReason::Rename,
        LeftReason::TooLarge,
        LeftReason::NoRoom,
        LeftReason::Cut,
        LeftReason::NoAnswer,
    ]
    .into_iter()
    .filter_map(|reason| {
        let found = left
            .iter()
            .filter(|l| l.reason.code() == reason.code())
            .count();
        (found > 0).then(|| why_left(reason, found))
    })
    .collect();
    let noted = |files: String| {
        if parts > 1 {
            t::bots::review_run_parts_left(&pull, &count, &files)
        } else {
            t::bots::review_run_left(&pull, &files)
        }
    };
    let number = left.len() as u64;
    let listed = noted(t::bots::review_run_files(number, &why.join(", ")));
    let counted = noted(t::bots::review_run_files_count(number));
    Some([listed, counted.clone(), counted])
}

fn part_mark(
    pick: &Option<(String, String)>,
    pull: &Pull,
    rules: Option<&str>,
    diff: &str,
) -> String {
    let asked = (
        PROMPT_VERSION,
        pick,
        pull.title.expose(),
        pull.body.expose(),
        rules,
        diff,
    );
    sha_of(&serde_json::to_vec(&asked).unwrap_or_default())
}

impl ReviewHeads {
    pub(super) fn has_kept(&self, key: &Key) -> bool {
        self.tally().kept.iter().any(|(kept, _)| kept == key)
    }

    pub(crate) fn kept_part(&self, key: &Key, mark: &str) -> Option<Option<Reviewed>> {
        let tally = self.tally();
        let (_, parts) = tally.kept.iter().find(|(kept, _)| kept == key)?;
        parts.get(mark).cloned()
    }

    pub(crate) fn keep_part(&self, key: &Key, mark: &str, done: &Reviewed) {
        self.keep(key, mark, Some(done.clone()));
    }

    fn keep(&self, key: &Key, mark: &str, answer: Option<Reviewed>) {
        let mut tally = self.tally();
        let at = match tally.kept.iter().position(|(kept, _)| kept == key) {
            Some(at) => at,
            None => {
                if tally.kept.len() >= MAX_KEPT {
                    let claimed = &tally.claimed;
                    let oldest = tally
                        .kept
                        .iter()
                        .position(|(kept, _)| !claimed.contains(kept));
                    if let Some(oldest) = oldest {
                        tally.kept.remove(oldest);
                    }
                }
                tally.kept.push((key.clone(), Default::default()));
                tally.kept.len() - 1
            }
        };
        tally.kept[at].1.insert(mark.to_string(), answer);
    }
}

impl Pass<'_> {
    pub(super) fn request(
        &self,
        pull: &Pull,
        repo: &str,
        diff: &str,
        truncated: bool,
        rules: Option<String>,
        part: Option<PartOf>,
    ) -> ReviewRequest {
        ReviewRequest {
            repo: repo.to_string(),
            number: pull.number,
            head_sha: pull.head_sha.clone(),
            base_ref: pull.base_ref.clone(),
            title: pull.title.expose().to_string(),
            body: pull.body.expose().to_string(),
            diff: diff.to_string(),
            truncated,
            rules,
            part,
        }
    }

    fn mark_pending(&self, repo: &str, pull: &Pull) {
        if self.recipe.after.get().is_none() {
            return;
        }
        let pending = PostRecord {
            state: PENDING.into(),
            changed_ms: self.ctx.clock.now_ms(),
            ..Default::default()
        };
        let _ = self.ctx.store.put_review_post(
            &self.instance().project,
            repo,
            pull.number,
            &pull.head_sha,
            &pending,
        );
    }

    pub(super) fn finish(&self, pull: &Pull, repo: &str, whole: Whole<'_>) -> Step {
        self.mark_pending(repo, pull);
        let step = self.save(pull, repo, whole.bytes, Some(whole.done), whole.outcome);
        let (rules_missing, rules_unreadable) = whole.read.notes(whole.rules_file);
        if let (Step::Saved { .. }, Some(after)) = (&step, self.recipe.after.get()) {
            after.reviewed(&Done {
                project: &self.instance().project,
                organization: &self.instance().organization,
                root: &self.root,
                repo: &self.repo,
                number: pull.number,
                head_sha: &pull.head_sha,
                diff: whole.diff,
                findings: &whole.done.findings,
                model: &whole.done.model,
                rules_missing,
                rules_unreadable,
                left_out: whole.left,
                cut: whole.cut,
                unread: whole.unread,
            });
        }
        step
    }

    pub(super) fn review_failed(
        &self,
        key: &Key,
        pull: &Pull,
        repo: &str,
        error: ReviewError,
        note: Option<String>,
    ) -> Step {
        let note = note.as_deref();
        match error {
            ReviewError::Limit { resets_at } => {
                self.say(note.unwrap_or("Usage limit reached."));
                Step::Limit { resets_at }
            }
            ReviewError::ReplyLimit { resets_at } => {
                let why = note.unwrap_or("Usage limit reached.");
                if self.recipe.failed_once(key) < MAX_WALLS {
                    self.say(why);
                    Step::Limit { resets_at }
                } else {
                    self.give_up(key, pull, repo, true, why)
                }
            }
            ReviewError::Cancelled => {
                self.say(note.unwrap_or("Cancelled."));
                Step::Stopped
            }
            ReviewError::NoPick => {
                self.recipe.back_off(key, self.ctx.clock.now_ms());
                self.skip(note.unwrap_or("No model is available to review with."))
            }
            ReviewError::Unparsable => self.give_up(
                key,
                pull,
                repo,
                true,
                note.unwrap_or("The model reply could not be read."),
            ),
            ReviewError::Failed => self.give_up(
                key,
                pull,
                repo,
                false,
                note.unwrap_or("The review did not finish."),
            ),
        }
    }

    fn generated(&self, base: &str) -> Listed {
        let text = self
            .recipe
            .github
            .file_at(&self.repo, DELIVERY_FILE, base)
            .ok()
            .flatten();
        listed_generated(text.as_deref())
    }

    fn name_the_rest(&self, split: &mut Split, number: u64) {
        let page = self.recipe.github.pull_files(&self.repo, number, None);
        let Some(files) = page.ok().and_then(|page| page.fresh()) else {
            return;
        };
        for file in files {
            let seen = split.parts.iter().any(|p| p.files.contains(&file.path))
                || split.left_out.iter().any(|l| l.file == file.path);
            if !seen {
                split.leave(&file.path, LeftReason::Cut);
            }
        }
    }

    fn reserve(
        &self,
        pull: &Pull,
        repo: &str,
        wanted: usize,
        pull_cap: u32,
    ) -> Result<Reserved, Step> {
        let reserved = Reserved {
            project: format!("project:{}", self.instance().project),
            pull: pull_quota_who(&self.instance().project, repo, pull.number),
            at: self.ctx.clock.now_ms(),
        };
        let mut wants = vec![(reserved.project.as_str(), QUOTA_KIND, REVIEW_DAILY_CAP); wanted];
        wants.extend(vec![
            (reserved.pull.as_str(), PULL_QUOTA_KIND, pull_cap);
            wanted
        ]);
        match self.ctx.store.take_quotas(&wants, reserved.at) {
            Ok(None) => Ok(reserved),
            Ok(Some(_)) => {
                let used = self
                    .ctx
                    .store
                    .quota_used(&reserved.project, QUOTA_KIND, reserved.at);
                if used.is_ok_and(|used| used >= REVIEW_DAILY_CAP) {
                    self.say(notes::DAILY_CAP_NOTE);
                    return Err(Step::Capped);
                }
                self.say(&t::bots::review_run_no_room(
                    &pull.number.to_string(),
                    &wanted.to_string(),
                ));
                Err(Step::Short)
            }
            Err(_) => Err(self.skip("Could not reserve daily review limit.")),
        }
    }

    fn give_back(&self, reserved: &Reserved, count: usize) {
        for _ in 0..count {
            let store = &self.ctx.store;
            let _ = store.give_quota(&reserved.project, QUOTA_KIND, reserved.at);
            let _ = store.give_quota(&reserved.pull, PULL_QUOTA_KIND, reserved.at);
        }
    }

    pub(super) fn in_parts(
        &self,
        key: &Key,
        pull: &Pull,
        repo: &str,
        diff: &Diff,
        lines: usize,
    ) -> Step {
        let text = diff.text.expose();
        let generated = self.generated(&pull.base_ref);
        let mut split = split(text, diff.truncated, &|path| generated.has(path));
        if diff.truncated {
            self.name_the_rest(&mut split, pull.number);
        }
        if split.parts.is_empty() {
            let long = split
                .left_out
                .iter()
                .any(|l| matches!(l.reason, LeftReason::TooLarge | LeftReason::Generated));
            let why = if long {
                t::bots::review_run_change_too_large(
                    &pull.number.to_string(),
                    &MAX_HUNK_LINES.to_string(),
                    &MAX_DIFF.to_string(),
                )
            } else {
                let known = (!diff.truncated).then_some(lines);
                notes::too_large_note(pull.number, known)
            };
            self.said.add_too_large(self.ctx, pull.number, &why);
            let bytes = too_large_in_parts(&input(repo, pull, "", diff.truncated), &split.left_out);
            return self.save(pull, repo, &bytes, None, Outcome::TooLarge);
        }
        if self.cancel.is_cancelled() {
            self.say("Cancelled.");
            return Step::Stopped;
        }
        let settings = self
            .ctx
            .store
            .review_settings(&self.instance().project)
            .unwrap_or_default();
        let read = read_rules(
            self.recipe.github.as_ref(),
            &self.repo,
            &settings.rules_file,
            &pull.base_ref,
        );
        let rules = read.text();
        let count = split.parts.len();
        let limit = PULL_DAILY_CAP.max(count as u32 + MAX_RETRIES);
        let pick = self.recipe.reviewer.pick();
        let marks: Vec<String> = split
            .parts
            .iter()
            .map(|p| part_mark(&pick, pull, rules.as_deref(), &p.diff))
            .collect();
        let mut found: Vec<Option<Option<Reviewed>>> = marks
            .iter()
            .map(|mark| self.recipe.kept_part(key, mark))
            .collect();
        let wanted = found.iter().filter(|f| f.is_none()).count();
        let pull_cap = if found.iter().any(Option::is_some) {
            limit
        } else {
            PULL_DAILY_CAP.max(wanted as u32)
        };
        let reserved = match self.reserve(pull, repo, wanted, pull_cap) {
            Ok(reserved) => reserved,
            Err(step) => return step,
        };
        let mut calls = 0;
        let mut retries = 0;
        let mut garbled: Option<String> = None;
        let mut remarks: Vec<String> = Vec::new();
        for (at, part) in split.parts.iter().enumerate() {
            if found[at].is_some() {
                continue;
            }
            if self.cancel.is_cancelled() {
                self.give_back(&reserved, wanted - calls);
                self.say("Cancelled.");
                return Step::Stopped;
            }
            if calls > 0 && self.moved(pull) {
                self.give_back(&reserved, wanted - calls);
                return Step::Moved;
            }
            let named = (count > 1).then(|| PartOf {
                number: at + 1,
                of: count,
                others: split.others(at),
            });
            let request =
                self.request(pull, repo, &part.diff, diff.truncated, rules.clone(), named);
            calls += 1;
            let mut result = self.recipe.reviewer.review(&request, self.cancel);
            let mut note = self.recipe.reviewer.take_note();
            if matches!(result, Err(ReviewError::Unparsable))
                && retries < MAX_RETRIES
                && !self.cancel.is_cancelled()
            {
                if let Err(step) = self.reserve(pull, repo, 1, limit) {
                    self.give_back(&reserved, wanted - calls);
                    return step;
                }
                retries += 1;
                result = self.recipe.reviewer.review(&request, self.cancel);
                note = self.recipe.reviewer.take_note();
            }
            if matches!(result, Err(ReviewError::Unparsable)) && self.cancel.is_cancelled() {
                self.give_back(&reserved, wanted - calls);
                self.say("Cancelled.");
                return Step::Stopped;
            }
            match result {
                Ok(done) => {
                    self.recipe.keep_part(key, &marks[at], &done);
                    found[at] = Some(Some(done));
                    remarks.extend(note.filter(|note| !remarks.contains(note)));
                }
                Err(ReviewError::Unparsable) => {
                    self.recipe.keep(key, &marks[at], None);
                    found[at] = Some(None);
                    garbled = note;
                }
                Err(error) => {
                    self.give_back(&reserved, wanted - calls);
                    return self.review_failed(key, pull, repo, error, note);
                }
            }
        }
        let read_parts: Vec<(&Part, &Reviewed)> = split
            .parts
            .iter()
            .zip(&found)
            .filter_map(|(part, answer)| Some((part, answer.as_ref()?.as_ref()?)))
            .collect();
        if read_parts.is_empty() {
            return self.review_failed(key, pull, repo, ReviewError::Unparsable, garbled);
        }
        let answers: Vec<_> = read_parts
            .iter()
            .map(|(part, done)| (*part, &done.findings))
            .collect();
        let mut models: Vec<&str> = Vec::new();
        for (_, done) in &read_parts {
            if !models.contains(&done.model.as_str()) {
                models.push(&done.model);
            }
        }
        let done = Reviewed {
            findings: join(&answers),
            model: models.join(", "),
        };
        let unanswered: Vec<String> = split
            .parts
            .iter()
            .zip(&found)
            .filter(|(_, answer)| matches!(answer, Some(None)))
            .flat_map(|(part, _)| part.files.clone())
            .collect();
        for file in &unanswered {
            split.leave(file, LeftReason::NoAnswer);
        }
        let bytes = report_in_parts(
            &input(repo, pull, &done.model, diff.truncated),
            &done.findings,
            count,
            &split.left_out,
        );
        let left: Vec<String> = split.left_out.iter().map(|l| l.file.clone()).collect();
        let step = self.finish(
            pull,
            repo,
            Whole {
                diff: text,
                bytes: &bytes,
                done: &done,
                read: &read,
                rules_file: &settings.rules_file,
                left: &left,
                cut: diff.truncated,
                unread: split.unread(),
                outcome: Outcome::InParts {
                    unread: split.unread(),
                    mixed: models.len() > 1,
                },
            },
        );
        if let Step::Saved { .. } = step {
            if let Some(note) = parts_note(pull.number, count, &split.left_out) {
                self.said.add(self.ctx, note);
            }
            for remark in &remarks {
                self.said.add_remark(self.ctx, remark);
            }
        }
        step
    }
}
