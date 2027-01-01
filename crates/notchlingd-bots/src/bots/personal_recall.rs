use std::sync::{Arc, Mutex, OnceLock};

use notchling_engine::consent::BotChangeAction;
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, OpSpec, Tier};
use notchling_work::bots::personal::episodes::{Episode, Episodes};
use notchling_work::bots::personal::journal::{self, day_of};
use notchling_work::bots::personal::recall::{
    self, core_docs, episode_doc, framed, render_auto, Chunk, Recall, RecallEmbed, RecallError,
    SourceDoc,
};
use notchling_work::bots::personal::taint::RunMarks;
use notchling_work::bots::personal::threads::{self, ThreadError, Threads};
use notchling_work::bots::personal::turns::Turn;
use notchling_work::bots::personal::BotHome;
use serde_json::{json, Value};

use super::{PersonalOps, Shared};
use crate::bots_fence::{self, BotRunFence};
use crate::bots_ops::{bad, text_of};
use crate::setup_cards::shown;
use notchling_locale as t;

pub type RecallSource = Arc<dyn Fn() -> Option<Arc<dyn RecallEmbed>> + Send + Sync>;

const EMBED_BACKOFF_MS: i64 = 600_000;

pub struct RecallState {
    source: OnceLock<RecallSource>,
    fence: OnceLock<BotRunFence>,
    boot: String,
    searching: Mutex<()>,
    embed_after: Mutex<i64>,
}

impl Default for RecallState {
    fn default() -> RecallState {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        RecallState {
            source: OnceLock::new(),
            fence: OnceLock::new(),
            boot: format!("{}-{nanos}", std::process::id()),
            searching: Mutex::new(()),
            embed_after: Mutex::new(0),
        }
    }
}

const SEARCH_USAGE: &str = "bots.memory.search takes {\"bot\": text, \"query\": text, \"since\": ms since 1970?, \"run\": text?, \"organization\": text?}";
const NOTES_USAGE: &str = "bots.memory.notes.set takes {\"bot\": text, \"text\": text, \"chat\": text?, \"organization\": text?}";
const FORGET_USAGE: &str = "bots.memory.forget takes {\"bot\": text, \"about\": text} or {\"bot\": text, \"all\": true}, with \"dryRun\": bool? and \"organization\": text?";

pub(super) fn spec(op: &str) -> Option<OpSpec> {
    match op {
        ops::BOTS_MEMORY_SEARCH | ops::BOTS_MEMORY_NOTES => Some(OpSpec::AGENT_READ),
        ops::BOTS_MEMORY_REBUILD | ops::BOTS_MEMORY_NOTES_SET | ops::BOTS_MEMORY_FORGET => {
            Some(OpSpec::AGENT_ACTS)
        }
        _ => super::secrets_ops::spec(op).or_else(|| super::media_ops::spec(op)),
    }
}

fn recall_refused(e: &RecallError) -> ApiError {
    match e {
        RecallError::Full => ApiError::new(ErrorCode::Forbidden, t::bots::assistant_recall_full())
            .with_reason(e.code()),
        RecallError::Io(m) => ApiError::internal(m.clone()),
    }
}

fn thread_refused(e: &ThreadError) -> ApiError {
    match e {
        ThreadError::Io(m) => ApiError::internal(m.clone()),
        ThreadError::BadChat => {
            bad("This bot has no conversation with that id.").with_reason(e.code())
        }
        ThreadError::TooLong => bad(&format!(
            "Conversation notes hold at most {} characters.",
            threads::MAX_CHARS
        ))
        .with_reason(e.code()),
    }
}

fn mode(hybrid: bool) -> &'static str {
    if hybrid {
        "hybrid"
    } else {
        "keyword"
    }
}

impl PersonalOps {
    #[cfg(test)]
    pub(crate) fn bind_fence(&self, fence: BotRunFence) {
        let _ = self.recall_state.fence.set(fence);
    }

    pub(super) fn reader(&self, caller: &Caller) -> Option<(String, String)> {
        if caller.tier == Tier::App {
            return None;
        }
        match self.recall_state.fence.get() {
            Some(fence) => fence.bot_of(caller.pid?),
            None => bots_fence::bot_of(caller),
        }
    }

    pub fn bind_recall(&self, source: RecallSource) {
        let _ = self.recall_state.source.set(source);
    }

    fn recall_embed(&self) -> Option<Arc<dyn RecallEmbed>> {
        let after = self
            .recall_state
            .embed_after
            .lock()
            .map(|a| *a)
            .unwrap_or(0);
        if (self.now)() < after {
            return None;
        }
        self.recall_state.source.get().and_then(|f| f())
    }

    fn recall_docs(&self, home: &BotHome) -> Vec<SourceDoc> {
        let mut docs: Vec<SourceDoc> = Episodes::new(home).list().iter().map(episode_doc).collect();
        if let Ok(mem) = self.memory_of(home) {
            docs.extend(core_docs(&mem.store));
        }
        docs
    }

    fn recall_view(&self, home: &BotHome) -> Vec<Chunk> {
        Recall::new(home).view(&self.recall_docs(home))
    }

    fn recall_sync(&self, home: &BotHome) -> Result<usize, ApiError> {
        let embed = self.recall_embed();
        let synced = Recall::new(home)
            .sync(&self.recall_docs(home), embed.as_deref())
            .map_err(|e| recall_refused(&e))?;
        if synced.failed {
            if let Ok(mut after) = self.recall_state.embed_after.lock() {
                *after = (self.now)() + EMBED_BACKOFF_MS;
            }
        }
        Ok(synced.chunks)
    }

    pub(super) fn recall_tick(&self, home: &BotHome) {
        let _ = self.recall_sync(home);
    }

    pub(super) fn live_runs(&self, home: &BotHome) -> Vec<String> {
        let mut runs: Vec<String> = self.running_turn(home).into_iter().collect();
        runs.extend(Recall::new(home).active_runs(&self.recall_state.boot));
        runs.sort();
        runs.dedup();
        runs
    }

    pub fn mark_live_runs(&self, organization: &str, bot: &str, marks: RunMarks) -> bool {
        let Ok(home) = BotHome::new(&self.data, organization, bot) else {
            return false;
        };
        let r = Recall::new(&home);
        let marks = marks.marks();
        self.live_runs(&home)
            .iter()
            .all(|run| r.note_read(run, &marks, (self.now)()).is_ok())
    }

    pub(super) fn begin_routine_run(&self, home: &BotHome, run: &str) {
        let _ = Recall::new(home).begin_run(run, &self.recall_state.boot);
    }

    pub(super) fn end_routine_run(&self, home: &BotHome, run: &str) -> Vec<String> {
        let r = Recall::new(home);
        let marks = r.read_marks(&[run]);
        let _ = r.end_run(run);
        let _ = r.forget_reads(&[run]);
        let _ = r.forget_searches(&[run]);
        marks
    }

    pub(super) fn runs_killed(&self, home: &BotHome) {
        let _ = Recall::new(home).end_runs();
    }

    pub(super) fn call_recall(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_MEMORY_SEARCH => self.memory_search(caller, args),
            ops::BOTS_MEMORY_REBUILD => self.memory_rebuild(caller, args),
            ops::BOTS_MEMORY_NOTES => self.notes(caller, args),
            ops::BOTS_MEMORY_NOTES_SET => self.notes_set(caller, args),
            ops::BOTS_MEMORY_FORGET => self.memory_forget(caller, args),
            _ if super::secrets_ops::spec(op).is_some() => self.call_secrets(caller, op, args),
            _ => self.call_media(caller, op, args),
        }
    }

    fn running_turn(&self, home: &BotHome) -> Option<String> {
        let conv = self.conversation(home).ok()?;
        let c = conv.lock().ok()?;
        c.running().map(|t| t.id.clone())
    }

    fn chat_now(&self, home: &BotHome) -> Result<String, ApiError> {
        let conv = self.conversation(home)?;
        let c = conv.lock().map_err(|_| ApiError::internal("lock"))?;
        if let Some(t) = c.running() {
            return Ok(c.chat_of(t));
        }
        c.current((self.now)())
            .first()
            .map(|t| t.id.clone())
            .ok_or_else(|| bad("This bot has no conversation now.").with_reason("chat_not_found"))
    }

    fn reader_home(&self, caller: &Caller) -> Option<BotHome> {
        let (organization, bot) = self.reader(caller)?;
        BotHome::new(&self.data, &organization, &bot).ok()
    }

    fn memory_search(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let query = text_of(args, "query").ok_or_else(|| bad(SEARCH_USAGE))?;
        let since = args.get("since").and_then(Value::as_i64);
        let (reader, runs) = match (text_of(args, "run"), self.reader_home(caller)) {
            (Some(run), _) if caller.tier == Tier::App => (home.clone(), vec![run.to_string()]),
            (_, Some(reader)) => {
                let runs = self.live_runs(&reader);
                (reader, runs)
            }
            _ => (home.clone(), Vec::new()),
        };
        let _held = self
            .recall_state
            .searching
            .lock()
            .map_err(|_| ApiError::internal("lock"))?;
        let r = Recall::new(&reader);
        if runs
            .iter()
            .any(|run| r.searches(run) >= recall::MAX_SEARCHES)
        {
            return Err(
                ApiError::new(ErrorCode::Forbidden, t::bots::assistant_recall_cap())
                    .with_reason("cap_searches"),
            );
        }
        let embed = self.recall_embed();
        let found = Recall::search_in(self.recall_view(&home), query, since, embed.as_deref());
        self.marks_given(caller, RunMarks::from_marks(&found.marks))?;
        for run in &runs {
            r.note_read(run, &found.marks, (self.now)())
                .map_err(|e| recall_refused(&e))?;
            r.count_search(run, (self.now)())
                .map_err(|e| recall_refused(&e))?;
        }
        let hits: Vec<Value> = found
            .hits
            .iter()
            .map(|h| {
                json!({
                    "kind": h.kind,
                    "source": h.source,
                    "when": h.when,
                    "day": day_of(h.when),
                    "marks": h.marks,
                    "text": framed(h),
                })
            })
            .collect();
        Ok(json!({
            "bot": home.bot(),
            "hits": hits,
            "marks": found.marks,
            "mode": mode(found.hybrid),
            "runs": runs,
        }))
    }

    fn memory_rebuild(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        Recall::new(&home).clear().map_err(|e| recall_refused(&e))?;
        let chunks = self.recall_sync(&home)?;
        Ok(
            json!({"bot": home.bot(), "chunks": chunks, "mode": mode(self.recall_embed().is_some())}),
        )
    }

    fn notes(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let chat = match text_of(args, "chat") {
            Some(c) => c.to_string(),
            None => self.chat_now(&home)?,
        };
        let threads = Threads::new(&home);
        let text = threads.get(&chat);
        let marks = threads.marks(&chat);
        Ok(
            json!({"bot": home.bot(), "chat": chat, "text": recall::frame_marked(&text, &marks),
            "marks": marks, "max": threads::MAX_CHARS}),
        )
    }

    fn notes_set(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let text = args
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| bad(NOTES_USAGE))?;
        let chat = match text_of(args, "chat") {
            Some(c) => c.to_string(),
            None => self.chat_now(&home)?,
        };
        let marks: Vec<String> = if caller.tier == Tier::App {
            args.get("marks")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        } else {
            self.written_with(caller, &home)
        };
        if caller.tier != Tier::App && !marks.is_empty() {
            let apply = json!({"op": ops::BOTS_MEMORY_NOTES_SET, "args": {
                "bot": home.bot(), "organization": home.organization(), "chat": chat,
                "text": text, "marks": marks}});
            let title: String = text.chars().take(120).collect();
            let row = self.card(
                caller,
                args,
                BotChangeAction::Notes,
                (home.organization(), home.bot()),
                apply.clone(),
                apply,
                &title,
            )?;
            return Ok(json!({"applied": false, "card": shown(self.consent()?, &row)}));
        }
        let kept = Threads::new(&home)
            .set_marked(&chat, text, &marks)
            .map_err(|e| thread_refused(&e))?;
        Ok(json!({"bot": home.bot(), "chat": chat, "text": kept, "marks": marks}))
    }

    pub(super) fn written_with(&self, caller: &Caller, home: &BotHome) -> Vec<String> {
        match self.reader_home(caller) {
            _ if caller.tier == Tier::App => Vec::new(),
            Some(writer) => self.run_marks(&writer),
            None => self.run_marks(home),
        }
    }

    fn run_marks(&self, home: &BotHome) -> Vec<String> {
        let runs = self.live_runs(home);
        let ids: Vec<&str> = runs.iter().map(String::as_str).collect();
        let mut marks = Recall::new(home).read_marks(&ids);
        if let Some(broker) = self.broker.get() {
            marks.extend(broker.turn_marks(home.organization(), home.bot()).marks());
        }
        if let Ok(conv) = self.conversation(home) {
            if let Ok(c) = conv.lock() {
                if let Some(t) = c.running() {
                    marks.extend(super::runner::marks_of(
                        self.fetched.get(),
                        home,
                        std::slice::from_ref(t),
                    ));
                    marks.extend(Threads::new(home).marks(&c.chat_of(t)));
                }
            }
        }
        marks.sort();
        marks.dedup();
        marks
    }

    pub(super) fn auto_recall(&self, home: &BotHome, conv: &Shared, turn: Turn) -> Turn {
        let first = conv
            .lock()
            .map(|c| c.chat_of(&turn) == turn.id)
            .unwrap_or(false);
        if !first {
            return turn;
        }
        let embed = self.recall_embed();
        let hits = Recall::auto_in(self.recall_view(home), &turn.text, embed.as_deref());
        let text = render_auto(&hits, &day_of);
        if text.is_empty() {
            return turn;
        }
        match conv.lock() {
            Ok(mut c) => c.preface(&turn.id, &text).unwrap_or(turn),
            Err(_) => turn,
        }
    }

    pub(super) fn forget_recall(&self, home: &BotHome, episode: &str, source: &str) {
        let _ = Recall::new(home).remove(recall::KIND_EPISODE, episode);
        if let Some(first) = source.strip_prefix("chat:") {
            let _ = Threads::new(home).forget(first);
        }
    }

    pub(super) fn drop_episode(&self, home: &BotHome, ep: &Episode) -> Result<usize, ApiError> {
        let mut forgotten = 0;
        if let Some(first) = ep.source.strip_prefix("chat:") {
            let conv = self.conversation(home)?;
            let mut c = conv.lock().map_err(|_| ApiError::internal("lock"))?;
            forgotten = c
                .forget_turns(first, ep.turns)
                .map_err(|e| super::turn_refused(&e))?;
        }
        Episodes::new(home)
            .forget(&ep.id)
            .map_err(|e| ApiError::internal(format!("{e:?}")))?;
        self.forget_recall(home, &ep.id, &ep.source);
        Ok(forgotten)
    }

    fn memory_forget(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
        let about = text_of(args, "about").map(str::to_lowercase);
        let about = match (all, about) {
            (true, None) => None,
            (false, Some(a)) if !a.trim().is_empty() => Some(a),
            _ => return Err(bad(FORGET_USAGE)),
        };
        let hit = |text: &str| {
            about
                .as_ref()
                .is_none_or(|a| text.to_lowercase().contains(a.as_str()))
        };
        let dry = args.get("dryRun").and_then(Value::as_bool).unwrap_or(false);
        let mut mem = self.memory_of(&home)?;
        let entries: Vec<String> = mem
            .store
            .entries
            .iter()
            .filter(|e| hit(&e.text))
            .map(|e| e.id.clone())
            .collect();
        let archived = mem.store.archive.iter().filter(|e| hit(&e.text)).count();
        let eps: Vec<Episode> = Episodes::new(&home)
            .list()
            .into_iter()
            .filter(|e| hit(&e.summary))
            .collect();
        let threads = Threads::new(&home);
        let notes: Vec<String> = threads
            .chats()
            .into_iter()
            .filter(|c| hit(&threads.get(c)))
            .collect();
        let listed = json!({
            "bot": home.bot(),
            "entries": entries,
            "archived": archived,
            "episodes": eps.iter().map(|e| e.id.clone()).collect::<Vec<_>>(),
            "notes": notes,
        });
        if dry {
            return Ok(json!({"applied": false, "dryRun": true, "found": listed}));
        }
        if caller.tier != Tier::App {
            let mut apply_args = json!({"bot": home.bot(), "organization": home.organization()});
            let (action, title) = match &about {
                Some(_) => {
                    apply_args["about"] = json!(text_of(args, "about"));
                    (
                        BotChangeAction::ForgetAbout,
                        text_of(args, "about")
                            .unwrap_or_default()
                            .chars()
                            .take(120)
                            .collect::<String>(),
                    )
                }
                None => {
                    apply_args["all"] = json!(true);
                    (BotChangeAction::ForgetAll, String::new())
                }
            };
            let apply = json!({"op": ops::BOTS_MEMORY_FORGET, "args": apply_args});
            let row = self.card(
                caller,
                args,
                action,
                (home.organization(), home.bot()),
                apply.clone(),
                apply,
                &title,
            )?;
            return Ok(
                json!({"applied": false, "card": shown(self.consent()?, &row), "found": listed}),
            );
        }
        let gone = self.forget_parts(&home, &mut mem, &hit, &entries, &eps, &notes);
        if about.is_none() {
            let _ = Recall::new(&home).clear();
        }
        let chunks = self.recall_sync(&home);
        let turns = gone?;
        let chunks = chunks?;
        Ok(json!({"applied": true, "found": listed, "turnsForgotten": turns, "chunks": chunks}))
    }

    #[allow(clippy::too_many_arguments)]
    fn forget_parts(
        &self,
        home: &BotHome,
        mem: &mut notchling_work::bots::personal::memory::Memory,
        hit: &dyn Fn(&str) -> bool,
        entries: &[String],
        eps: &[Episode],
        notes: &[String],
    ) -> Result<usize, ApiError> {
        let now = (self.now)();
        for id in entries {
            mem.forget(id, now).map_err(|e| super::mem_refused(&e))?;
        }
        mem.scrub(hit).map_err(|e| super::mem_refused(&e))?;
        journal::scrub(home, hit).map_err(|e| ApiError::internal(e.to_string()))?;
        let mut turns = 0;
        for ep in eps {
            turns += self.drop_episode(home, ep)?;
        }
        {
            let conv = self.conversation(home)?;
            let mut c = conv.lock().map_err(|_| ApiError::internal("lock"))?;
            turns += c.scrub(hit).map_err(|e| super::turn_refused(&e))?;
        }
        let threads = Threads::new(home);
        for chat in notes {
            threads.forget(chat).map_err(|e| thread_refused(&e))?;
        }
        Ok(turns)
    }
}
