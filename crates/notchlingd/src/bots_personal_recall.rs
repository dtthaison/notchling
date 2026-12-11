use std::sync::Arc;

use notchling_engine::bots::personal::episodes::Episodes;
use notchling_engine::bots::personal::journal::day_of;
use notchling_engine::bots::personal::recall::{
    self, core_docs, episode_doc, framed, render_auto, Recall, RecallEmbed, RecallError, SourceDoc,
};
use notchling_engine::bots::personal::threads::{self, ThreadError, Threads};
use notchling_engine::bots::personal::turns::Turn;
use notchling_engine::bots::personal::BotHome;
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, OpSpec};
use serde_json::{json, Value};

use super::{PersonalOps, Shared};
use crate::bots_ops::{bad, text_of};

pub type RecallSource = Arc<dyn Fn() -> Option<Arc<dyn RecallEmbed>> + Send + Sync>;

const SEARCH_USAGE: &str = "bots.memory.search takes {\"bot\": text, \"query\": text, \"since\": ms since 1970?, \"run\": text?, \"organization\": text?}";
const NOTES_USAGE: &str = "bots.memory.notes.set takes {\"bot\": text, \"text\": text, \"chat\": text?, \"organization\": text?}";

pub(super) fn spec(op: &str) -> Option<OpSpec> {
    match op {
        ops::BOTS_MEMORY_SEARCH | ops::BOTS_MEMORY_NOTES => Some(OpSpec::AGENT_READ),
        ops::BOTS_MEMORY_REBUILD | ops::BOTS_MEMORY_NOTES_SET => Some(OpSpec::AGENT_ACTS),
        _ => None,
    }
}

fn recall_refused(e: &RecallError) -> ApiError {
    match e {
        RecallError::Full => {
            ApiError::new(ErrorCode::Forbidden, "This bot's recall index is full.")
                .with_reason(e.code())
        }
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
    pub fn bind_recall(&self, source: RecallSource) {
        let _ = self.recall.set(source);
    }

    fn recall_embed(&self) -> Option<Arc<dyn RecallEmbed>> {
        self.recall.get().and_then(|f| f())
    }

    fn recall_docs(&self, home: &BotHome) -> Vec<SourceDoc> {
        let mut docs: Vec<SourceDoc> = Episodes::new(home).list().iter().map(episode_doc).collect();
        if let Ok(mem) = self.memory_of(home) {
            docs.extend(core_docs(&mem.store));
        }
        docs
    }

    fn recall_synced(
        &self,
        home: &BotHome,
        embed: Option<&dyn RecallEmbed>,
    ) -> Result<(Recall, usize), ApiError> {
        let r = Recall::new(home);
        let synced = r
            .sync(&self.recall_docs(home), embed)
            .map_err(|e| recall_refused(&e))?;
        Ok((r, synced.chunks))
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
            _ => Err(bad("unknown op")),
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

    fn memory_search(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let query = text_of(args, "query").ok_or_else(|| bad(SEARCH_USAGE))?;
        let since = args.get("since").and_then(Value::as_i64);
        let run = text_of(args, "run")
            .map(str::to_string)
            .or_else(|| self.running_turn(&home));
        let embed = self.recall_embed();
        let (r, _) = self.recall_synced(&home, embed.as_deref())?;
        if let Some(run) = &run {
            if r.searches(run) >= recall::MAX_SEARCHES {
                return Err(ApiError::new(
                    ErrorCode::Forbidden,
                    "This run used all its memory searches.",
                )
                .with_reason("cap_searches"));
            }
        }
        let found = r.search(query, since, embed.as_deref());
        if let Some(run) = &run {
            r.note_read(run, &found.marks, (self.now)())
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
            "run": run,
        }))
    }

    fn memory_rebuild(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        Recall::new(&home).clear().map_err(|e| recall_refused(&e))?;
        let embed = self.recall_embed();
        let (_, chunks) = self.recall_synced(&home, embed.as_deref())?;
        Ok(json!({"bot": home.bot(), "chunks": chunks, "mode": mode(embed.is_some())}))
    }

    fn notes(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let chat = match text_of(args, "chat") {
            Some(c) => c.to_string(),
            None => self.chat_now(&home)?,
        };
        let text = Threads::new(&home).get(&chat);
        Ok(json!({"bot": home.bot(), "chat": chat, "text": text, "max": threads::MAX_CHARS}))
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
        let kept = Threads::new(&home)
            .set(&chat, text)
            .map_err(|e| thread_refused(&e))?;
        Ok(json!({"bot": home.bot(), "chat": chat, "text": kept}))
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
        let Ok((r, _)) = self.recall_synced(home, embed.as_deref()) else {
            return turn;
        };
        let text = render_auto(&r.auto(&turn.text, embed.as_deref()), &day_of);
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
}
