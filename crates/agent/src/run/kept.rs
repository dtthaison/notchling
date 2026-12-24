use super::compact::{shortened, SHORTEST};
use super::gate::GATE_SOURCE;
use super::network::NETWORK_SOURCE;

const HEAD: &str = "The user's own messages from before this summary, word for word, oldest first:";

pub(super) fn typed(id: &str, source: &str) -> bool {
    let shell = id
        .strip_prefix('s')
        .is_some_and(|number| number.parse::<u32>().is_ok());
    !shell && source != GATE_SOURCE && source != NETWORK_SOURCE
}

pub(super) fn budget(window: u64) -> usize {
    usize::try_from(window / 2).unwrap_or(usize::MAX)
}

pub(super) fn latest(said: &[String], budget: usize) -> (Vec<String>, String) {
    let mut left = budget;
    let mut kept = Vec::new();
    let mut shown = Vec::new();
    for text in said.iter().rev().filter(|text| !text.trim().is_empty()) {
        let mut most = (budget / 2).min(left);
        if kept.is_empty() {
            most = most.max(SHORTEST);
        }
        if text.len() > most && most < SHORTEST {
            break;
        }
        let short = shortened(text, most);
        left = left.saturating_sub(short.len());
        shown.push(format!("\n<user_message>\n{short}\n</user_message>"));
        kept.push(text.clone());
    }
    if kept.is_empty() {
        return (kept, String::new());
    }
    kept.reverse();
    shown.reverse();
    (kept, format!("\n\n{HEAD}{}", shown.concat()))
}
