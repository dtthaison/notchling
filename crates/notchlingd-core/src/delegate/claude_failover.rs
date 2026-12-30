use crate::delegate_claude_cli::{MAX_TRIES, MIN_RETRY_SECS};
use notchling_engine::delegate::deps::ClaudeTarget;
use std::time::Duration;

pub(crate) enum NoSeat<F> {
    Full(F),
    Other,
}

pub(crate) trait Seats {
    type Full;

    fn at_limit(&mut self) -> Option<ClaudeTarget>;
    fn claim(&mut self, left: Duration) -> Result<ClaudeTarget, NoSeat<Self::Full>>;
    fn give_back(&mut self, unused: ClaudeTarget);
    fn run(&mut self, from: &ClaudeTarget, to: ClaudeTarget, left: Duration) -> i32;
}

pub(crate) fn follow<S: Seats>(
    seats: &mut S,
    first: i32,
    left: &dyn Fn() -> Duration,
) -> Result<i32, S::Full> {
    let mut code = first;
    let mut tried: Vec<String> = Vec::new();
    for _ in 1..MAX_TRIES {
        let Some(from) = seats.at_limit() else {
            break;
        };
        tried.push(from.account.clone());
        let left = left();
        if left.as_secs() < MIN_RETRY_SECS {
            break;
        }
        let to = match seats.claim(left) {
            Ok(to) if !tried.contains(&to.account) => to,
            Ok(to) => {
                seats.give_back(to);
                break;
            }
            Err(NoSeat::Full(full)) => return Err(full),
            Err(NoSeat::Other) => break,
        };
        code = seats.run(&from, to, left);
    }
    Ok(code)
}
