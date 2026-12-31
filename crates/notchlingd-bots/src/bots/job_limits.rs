use crate::bots_ports::{NoAccount, Reading};
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::pool::{self, Asker, Caps, PoolAccount};

const FULL: f64 = 100.0;

fn reading_of(account: &PoolAccount, model: &str) -> Reading {
    Reading {
        usable: account.used_for(Tool::Claude, model).is_some(),
        five_hour: account.session,
        weekly: account.week_for(model),
        weekly_resets_at: None,
        five_hour_resets_at: None,
    }
}

fn without_room(least: &PoolAccount, model: &str) -> Reading {
    let mut reading = reading_of(least, model);
    if Caps::BOTS.leave_room(least, Tool::Claude, model) {
        reading.usable = true;
        reading.five_hour = Some(FULL);
    }
    reading
}

pub fn job_reading_of(
    accounts: &[PoolAccount],
    model: &str,
    now: f64,
) -> Result<Reading, NoAccount> {
    let used = |a: &PoolAccount| a.used_for(Tool::Claude, model).unwrap_or(FULL);
    let on: Vec<&PoolAccount> = accounts
        .iter()
        .filter(|a| a.reachable && !a.signed_out && !a.off)
        .collect();
    let least = on
        .iter()
        .copied()
        .min_by(|a, b| used(a).total_cmp(&used(b)))
        .ok_or(NoAccount)?;
    let asker = Asker {
        caller: accounts.iter().find(|a| a.active).map(|a| a.id.as_str()),
        model,
        caps: Caps::BOTS,
    };
    let picked = pool::rank_main_last(Tool::Claude, accounts, asker, now)
        .best
        .and_then(|seat| on.iter().copied().find(|a| a.id == seat.id));
    Ok(picked.map_or_else(
        || without_room(least, model),
        |account| reading_of(account, model),
    ))
}
