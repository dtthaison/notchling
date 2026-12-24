use std::time::Duration;

const MONEY: &[&str] = &["billing", "credit", "credits", "balance"];
const CLEARS: &[&str] = &["per min", "per sec", "try again in", "retry in"];

#[derive(Clone, Debug)]
pub struct BusyWaits {
    pub delays: Vec<Duration>,
    pub shortest: Duration,
    pub longest: Duration,
    pub in_all: Duration,
    pub say_after: Duration,
}

impl Default for BusyWaits {
    fn default() -> BusyWaits {
        BusyWaits {
            delays: [2, 5, 10, 15, 25, 30].map(Duration::from_secs).to_vec(),
            shortest: Duration::from_secs(1),
            longest: Duration::from_secs(60),
            in_all: Duration::from_secs(120),
            say_after: Duration::from_secs(3),
        }
    }
}

impl BusyWaits {
    pub(super) fn short(delays: &[Duration]) -> BusyWaits {
        BusyWaits {
            delays: delays.to_vec(),
            shortest: Duration::ZERO,
            longest: Duration::MAX,
            in_all: delays.iter().sum(),
            say_after: Duration::MAX,
        }
    }

    pub(super) fn next(
        &self,
        tries: usize,
        waited: Duration,
        asked: Option<Duration>,
    ) -> Option<Duration> {
        let wait = match asked {
            Some(asked) => asked.min(self.longest).max(self.shortest),
            None => *self.delays.get(tries)?,
        };
        (waited.saturating_add(wait) <= self.in_all).then_some(wait)
    }
}

pub(super) fn gone_for_good(body: &str) -> bool {
    let said = body.to_lowercase();
    if said.contains("insufficient_quota") {
        return true;
    }
    !CLEARS.iter().any(|sign| said.contains(sign))
        && said
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| MONEY.contains(&word))
}
