use crate::bots_recipe::CancelToken;
use crate::bots_review_ports::{Pick, ReviewError};
use crate::bots_review_real::{DEFAULT_WAIT_MS, MAX_WAIT_MS};
use crate::bots_verify::ReproError;
use crate::bots_verify_repro::ReproWriter;
use crate::delegate_claude_seat::{claim, Ask, ClaudeCall, Seat, Unseated};
use notchling_engine::catalog::roles::Roles;
use notchling_engine::delegate::deps::Deps;
use notchling_engine::delegate::role_models;
use notchling_engine::delegate::role_picks;
use notchling_engine::delegate::switches;
use notchling_engine::delegate::target::claims_account;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const REVIEWER_ROLES: [&str; 3] = ["review", "judge", "code"];
pub const WRITER_ROLES: [&str; 2] = ["code", "review"];
const MAX_WHY: usize = 200;

pub fn usable(found: impl IntoIterator<Item = Pick>, may: fn(&str) -> bool) -> Vec<Pick> {
    let mut picks: Vec<Pick> = Vec::new();
    for pick in found {
        if may(&pick.0) && !picks.iter().any(|p| p.0 == pick.0 && p.1 == pick.1) {
            picks.push(pick);
        }
    }
    picks
}

pub fn picks(order: &[&str], deps: &Deps, may: fn(&str) -> bool) -> Vec<Pick> {
    let roles = Roles::load(deps.catalog_file.as_deref());
    usable(
        order
            .iter()
            .flat_map(|role| role_models::find(role, &roles, deps).picks),
        may,
    )
}

pub fn every_tool(order: &[&str], deps: &Deps, may: fn(&str) -> bool) -> Vec<Pick> {
    let roles = Roles::load(deps.catalog_file.as_deref());
    let mut found = picks(order, deps, may);
    for tool in switches::TOOLS {
        if !may(tool.raw()) || found.iter().any(|pick| pick.0 == tool.raw()) {
            continue;
        }
        let own = order
            .iter()
            .map(|role| role_picks::of_tool(role, &roles, deps, tool))
            .find(|own| !own.is_empty());
        found.extend(own.into_iter().flatten().take(1));
    }
    found
}

#[derive(Default)]
pub struct Kept(pub(crate) Mutex<Option<(Instant, Vec<Pick>)>>);

impl Kept {
    pub fn get(&self, ttl: Duration, find: impl FnOnce() -> Vec<Pick>) -> Vec<Pick> {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, picks)) = kept.as_ref() {
            if at.elapsed() < ttl {
                return picks.clone();
            }
        }
        let picks = find();
        *kept = Some((Instant::now(), picks.clone()));
        picks
    }
}

pub fn seat(
    call: Option<&ClaudeCall>,
    (tool, model): (&str, &str),
    deps: &mut Deps,
    timeout: Duration,
) -> Result<Option<Seat>, Unseated> {
    let ask = Ask {
        model: Some(model),
        bot: true,
    };
    match call {
        Some(call) if claims_account(tool) => claim(call, deps, timeout, ask).map(Some),
        _ => Ok(None),
    }
}

pub fn refusal(unseated: Unseated, now: i64) -> (ReviewError, String) {
    let (error, why) = match unseated {
        Unseated::Limit { resets_at, why } => {
            let resets_at = resets_at.map_or(now + DEFAULT_WAIT_MS, |secs| {
                ((secs * 1000.0) as i64).min(now + MAX_WAIT_MS)
            });
            (ReviewError::Limit { resets_at }, why)
        }
        Unseated::Refused(why) => (ReviewError::Failed, why),
    };
    let why = crate::search_redact::mask(&why);
    (error, why.chars().take(MAX_WHY).collect())
}

pub struct FirstWriter {
    writers: Vec<Arc<dyn ReproWriter>>,
}

impl FirstWriter {
    pub fn new(writers: Vec<Arc<dyn ReproWriter>>) -> FirstWriter {
        FirstWriter { writers }
    }

    fn first(&self) -> Option<&Arc<dyn ReproWriter>> {
        self.writers.iter().find(|writer| writer.enforced())
    }
}

impl ReproWriter for FirstWriter {
    fn enforced(&self) -> bool {
        self.first().is_some()
    }

    fn write(
        &self,
        dir: &Path,
        test: &str,
        brief: &str,
        budget: Duration,
        cancel: &CancelToken,
    ) -> Result<(), ReproError> {
        let Some(writer) = self.first() else {
            return Err(ReproError::Unavailable);
        };
        writer.write(dir, test, brief, budget, cancel)
    }
}

#[cfg(test)]
#[path = "tool_free_tests.rs"]
mod tests;
