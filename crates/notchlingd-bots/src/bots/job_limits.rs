use crate::bots_ports::{NoAccount, Reading};
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::pool::{self, PoolAccount};

const FULL: f64 = 100.0;

fn reading_of(account: &PoolAccount) -> Reading {
    Reading {
        usable: account.used().is_some(),
        five_hour: account.session,
        weekly: account.week,
        weekly_resets_at: None,
        five_hour_resets_at: None,
    }
}

fn without_room(least: &PoolAccount) -> Reading {
    let mut reading = reading_of(least);
    if least.used().is_none_or(|used| used < pool::BUSY_AT) {
        reading.usable = true;
        reading.five_hour = Some(FULL);
    }
    reading
}

pub fn job_reading_of(accounts: &[PoolAccount], now: f64) -> Result<Reading, NoAccount> {
    let on: Vec<&PoolAccount> = accounts
        .iter()
        .filter(|a| a.reachable && !a.signed_out && !a.off)
        .collect();
    let least = on
        .iter()
        .copied()
        .min_by(|a, b| {
            a.used()
                .unwrap_or(FULL)
                .total_cmp(&b.used().unwrap_or(FULL))
        })
        .ok_or(NoAccount)?;
    let caller = accounts.iter().find(|a| a.active).map(|a| a.id.as_str());
    let picked = pool::rank_main_last(Tool::Claude, "", accounts, caller, now)
        .best
        .and_then(|seat| on.iter().copied().find(|a| a.id == seat.id));
    Ok(picked.map_or_else(|| without_room(least), reading_of))
}
