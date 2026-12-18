use crate::permission::{Request, Verdict};
use crate::secrets::Masker;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const BY_CARD: &str = "card";
pub const CARD_NOTE: &str = "ask_card";
pub const TIMEOUT_DEFAULT: u64 = 600;
pub const TIMEOUT_MAX: u64 = 3600;
const SUMMARY_MAX: usize = 300;
const REASON_MAX: usize = 300;

static NEXT_KEY: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub key: String,
    pub tool: String,
    pub summary: String,
    pub folder: String,
    pub reason: Option<String>,
    pub limit: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    Allow,
    Deny,
    Timeout,
}

pub trait Cards: Send + Sync {
    fn open(&self, card: &Card) -> Result<String, String>;
    fn wait(&self, id: &str, limit: Duration, cancel: &AtomicBool) -> Result<Reply, String>;
}

#[derive(Clone)]
pub struct CardAsk {
    pub cards: Arc<dyn Cards>,
    pub limit: Duration,
    pub cancel: Arc<AtomicBool>,
}

pub fn parse_timeout(text: &str) -> Result<u64, String> {
    text.trim()
        .parse::<u64>()
        .ok()
        .filter(|n| *n > 0)
        .map(|n| n.min(TIMEOUT_MAX))
        .ok_or_else(|| "--ask-timeout needs a whole number of seconds above 0".to_string())
}

pub fn waiting_line(id: &str) -> String {
    format!("Asked on a Notchling card ({id}). Waiting for the answer.")
}

fn cut(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &flat[..at]),
        None => flat,
    }
}

fn fresh_key() -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let n = NEXT_KEY.fetch_add(1, Ordering::SeqCst);
    format!("agent-card-{ms}-{n}")
}

pub(crate) fn card_for(
    req: &Request,
    masker: &Masker,
    why: Option<&str>,
    folder: &str,
    limit: Duration,
) -> Card {
    Card {
        key: fresh_key(),
        tool: req.tool.to_string(),
        summary: cut(&masker.mask(req.detail), SUMMARY_MAX),
        folder: folder.to_string(),
        reason: why
            .map(|w| cut(&masker.mask(w), REASON_MAX))
            .filter(|w| !w.is_empty()),
        limit,
    }
}

fn refuse(note: &mut dyn FnMut(&str, &str, Option<&str>), reason: String) -> Verdict {
    note("deny", BY_CARD, Some(&reason));
    Verdict::Refused(reason)
}

pub(crate) fn decide(
    ask: &CardAsk,
    card: &Card,
    note: &mut dyn FnMut(&str, &str, Option<&str>),
) -> Verdict {
    let id = match ask.cards.open(card) {
        Ok(id) => id,
        Err(error) => {
            return refuse(
                note,
                format!(
                    "{} needs the user's approval and Notchling couldn't ask on a card ({error}). Skipped; go on without it.",
                    card.tool
                ),
            )
        }
    };
    note("waiting", BY_CARD, Some(&id));
    match ask.cards.wait(&id, card.limit, &ask.cancel) {
        Ok(Reply::Allow) => {
            note("allow", BY_CARD, None);
            Verdict::Run
        }
        Ok(Reply::Deny) => refuse(
            note,
            "The user denied this on the Notchling card. Go on without it.".to_string(),
        ),
        Ok(Reply::Timeout) => refuse(
            note,
            format!(
                "No answer on the Notchling card within {} seconds, so this was refused. Go on without it.",
                card.limit.as_secs()
            ),
        ),
        Err(error) => refuse(
            note,
            format!("The Notchling card couldn't be read ({error}), so this was refused. Go on without it."),
        ),
    }
}

#[cfg(test)]
#[path = "ask_card_tests.rs"]
mod tests;
