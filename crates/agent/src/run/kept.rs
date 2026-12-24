use super::compact::{shortened, SHORTEST};
use super::gate::GATE_SOURCE;
use super::network::NETWORK_SOURCE;

const HEAD: &str =
    "\n\nThe user's own messages from before this summary, word for word, oldest first:";
const LEAVING: &str = "\n\nThe user's earlier messages that are no longer kept word for word:";
const OPEN: &str = "\n<user_message>\n";
const CLOSE: &str = "\n</user_message>";
const MARKED: usize = 48;

pub(super) fn typed(id: &str, source: &str) -> bool {
    let shell = id
        .strip_prefix('s')
        .is_some_and(|number| number.parse::<u32>().is_ok());
    !shell && source != GATE_SOURCE && source != NETWORK_SOURCE
}

pub(super) fn budget(window: u64) -> usize {
    usize::try_from(window / 2).unwrap_or(usize::MAX)
}

fn wrapped(text: &str) -> String {
    format!("{OPEN}{text}{CLOSE}")
}

pub(super) fn latest(said: &[String], each: usize, limit: usize) -> (Vec<String>, String) {
    let mut typed = said.iter().filter(|text| !text.trim().is_empty());
    let Some(first) = typed.next() else {
        return (Vec::new(), String::new());
    };
    let wrap = OPEN.len() + CLOSE.len();
    let mut left = limit.saturating_sub(HEAD.len() + wrap);
    let half = limit / 2;
    let opening = if first.len() <= half.min(left) {
        first.clone()
    } else {
        let most = half.min(left.saturating_sub(MARKED));
        shortened(first, most.max(SHORTEST))
    };
    left = left.saturating_sub(opening.len());
    let mut kept = Vec::new();
    let mut shown = Vec::new();
    for text in typed.rev() {
        let Some(room) = left.checked_sub(wrap) else {
            break;
        };
        let short = if text.len() <= each.min(room) {
            text.clone()
        } else {
            let most = each.min(room.saturating_sub(MARKED));
            if most < SHORTEST {
                break;
            }
            shortened(text, most)
        };
        left = room.saturating_sub(short.len());
        shown.push(wrapped(&short));
        kept.push(text.clone());
    }
    kept.push(first.clone());
    shown.push(wrapped(&opening));
    kept.reverse();
    shown.reverse();
    (kept, format!("{HEAD}{}", shown.concat()))
}

pub(super) fn leaving(before: &[String], block: &str) -> String {
    let gone: Vec<String> = before
        .iter()
        .filter(|text| !text.trim().is_empty())
        .map(|text| wrapped(text))
        .filter(|whole| !block.contains(whole.as_str()))
        .collect();
    if gone.is_empty() {
        return String::new();
    }
    format!("{LEAVING}{}", gone.concat())
}
