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
    let signed_in: Vec<&PoolAccount> = on.iter().copied().filter(|a| !a.login_failed).collect();
    let none = if on.is_empty() {
        NoAccount::Free
    } else {
        NoAccount::SignIn
    };
    let least = signed_in
        .iter()
        .copied()
        .min_by(|a, b| used(a).total_cmp(&used(b)))
        .ok_or(none)?;
    let caller = accounts.iter().find(|a| a.active).map(|a| a.id.as_str());
    let taken_under = |caps: Caps| {
        let asker = Asker {
            caller,
            model,
            caps,
        };
        pool::rank_main_last(Tool::Claude, accounts, asker, now)
            .best
            .and_then(|seat| on.iter().copied().find(|a| a.id == seat.id))
    };
    if let Some(account) = taken_under(Caps::BOTS) {
        return Ok(reading_of(account, model));
    }
    let hit = signed_in
        .iter()
        .any(|a| a.hits.iter().any(|h| h.expires_at > now));
    let unread = least.used_for(Tool::Claude, model).is_none();
    if hit && (unread || Caps::BOTS.leave_room(least, Tool::Claude, model)) {
        return Err(NoAccount::Hit);
    }
    let next = taken_under(Caps::OWN).filter(|a| a.used_for(Tool::Claude, model).is_some());
    Ok(without_room(next.unwrap_or(least), model))
}
