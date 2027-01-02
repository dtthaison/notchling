use crate::bots_dispatch::check_reading;
use crate::bots_first_asks::{Decided, JobKey, Said};
use crate::bots_ports::LimitsGate;
use crate::bots_recipe::CancelToken;
use crate::bots_review_ports::{Pick, ReviewError};
use crate::bots_review_real::{DEFAULT_WAIT_MS, MAX_WAIT_MS};
use crate::bots_verify::ReproError;
use crate::bots_verify_repro::ReproWriter;
use crate::delegate_claude_seat::{claim, Ask, ClaudeCall, Seat, Unseated};
use notchling_engine::catalog::roles::Roles;
use notchling_engine::cost_profile::model::{KEY_PICKS, KEY_PRESET, KEY_TOOLS};
use notchling_engine::delegate::claude_account;
use notchling_engine::delegate::deps::Deps;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::outcome;
use notchling_engine::delegate::role_models::Found;
use notchling_engine::delegate::role_picks;
use notchling_engine::delegate::switches;
use notchling_engine::delegate::target::claims_account;
use notchling_engine::settings::Settings;
use notchling_locale as t;
use std::borrow::Borrow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const REVIEWER_ROLES: [&str; 3] = ["review", "judge", "code"];
pub const WRITER_ROLES: [&str; 2] = ["code", "review"];
const MAX_WHY: usize = 200;

impl Borrow<Pick> for Decided {
    fn borrow(&self) -> &Pick {
        &self.pick
    }
}

pub fn usable<T: Borrow<Pick>>(
    found: impl IntoIterator<Item = T>,
    may: fn(&str) -> bool,
) -> Vec<T> {
    let mut picks: Vec<T> = Vec::new();
    for one in found {
        let pick = one.borrow();
        let known = |own: &T| own.borrow().0 == pick.0 && own.borrow().1 == pick.1;
        if may(&pick.0) && !picks.iter().any(known) {
            picks.push(one);
        }
    }
    picks
}

pub fn picks(order: &[&str], deps: &Deps, may: fn(&str) -> bool) -> Said {
    let roles = Roles::load(deps.catalog_file.as_deref());
    let found = order.iter().map(|role| {
        let found = role_picks::of_tools(role, &roles, deps, may);
        Said::of(role, deps, found)
    });
    let said: Vec<Said> = found.collect();
    Said {
        waits: said.iter().any(|said| said.waits),
        picks: usable(said.into_iter().flat_map(|said| said.picks), may),
    }
}

fn asking_once(deps: &Deps) -> Deps {
    let capture = deps.capture.clone();
    let asked: Mutex<HashMap<(PathBuf, String), Option<String>>> = Mutex::default();
    let mut deps = deps.clone();
    deps.capture = Arc::new(move |program, args| {
        let key = (program.to_path_buf(), args.join("\n"));
        let mut asked = asked.lock().unwrap_or_else(|e| e.into_inner());
        asked
            .entry(key)
            .or_insert_with(|| capture(program, args))
            .clone()
    });
    deps
}

pub fn every_tool(order: &[&str], deps: &Deps, may: fn(&str) -> bool) -> Said {
    let deps = &asking_once(deps);
    let roles = Roles::load(deps.catalog_file.as_deref());
    let mut said = picks(order, deps, may);
    if deps.new_choice && said.picks.is_empty() {
        return said;
    }
    for tool in switches::TOOLS {
        let known = |one: &Decided| one.pick.0 == tool.raw();
        if !may(tool.raw()) || said.picks.iter().any(known) {
            continue;
        }
        let own = order.iter().map(|role| {
            let mut found = Found::default();
            found.picks = role_picks::of_tool(role, &roles, deps, tool);
            Said::of(role, deps, found).picks
        });
        let own = own.into_iter().find(|own| !own.is_empty());
        said.picks.extend(own.into_iter().flatten().take(1));
    }
    said
}

#[derive(Default)]
pub struct Kept(pub(crate) Mutex<Option<(Instant, Said, JobKey)>>);

pub fn start_check(limits: Option<&Arc<dyn LimitsGate>>, pick: &Pick) -> Result<(), String> {
    let Some(limits) = limits else {
        return Ok(());
    };
    check_reading(limits.reading_for(&pick.0, &pick.1, true)).map_err(|why| why.plain().to_string())
}

pub struct CantDo {
    pub confine: &'static str,
    pub model: &'static str,
}

pub fn why_none_can(
    file: &Path,
    picks: &[Pick],
    may: fn(&str) -> bool,
    allowed: impl Fn(&Pick) -> Result<(), String>,
    cant: CantDo,
) -> Option<String> {
    let listed = picks.iter().filter_map(|pick| Tool::from_name(&pick.0));
    let mut tools: Vec<Tool> = Vec::new();
    for tool in listed.chain(switches::TOOLS) {
        if !tools.contains(&tool) {
            tools.push(tool);
        }
    }
    let mut said = Vec::new();
    for tool in tools {
        let why = if switches::is_off(Some(file), tool) {
            t::bots::review_held_off().to_string()
        } else if !may(tool.raw()) {
            cant.confine.to_string()
        } else {
            let own = picks.iter().filter(|pick| pick.0 == tool.raw());
            let verdicts: Vec<_> = own.map(&allowed).collect();
            if verdicts.iter().any(Result::is_ok) {
                return None;
            }
            verdicts
                .into_iter()
                .find_map(Result::err)
                .unwrap_or_else(|| cant.model.to_string())
        };
        said.push(t::bots::review_held_tool(switches::name_of(tool), &why));
    }
    Some(said.join(" "))
}

pub fn settings_key(file: &Path) -> String {
    let off = switches::TOOLS.map(|tool| switches::is_off(Some(file), tool));
    let costs = Settings::open(file).ok().map(|settings| {
        KEY_TOOLS
            .iter()
            .chain([&KEY_PICKS, &KEY_PRESET])
            .map(|key| settings.get(key))
            .collect::<Vec<_>>()
    });
    format!(
        "{off:?} {:?} {costs:?}",
        claude_account::enabled(Some(file))
    )
}

pub fn drop_on_new_settings(kept: &Kept, under: &Mutex<Option<String>>, file: &Path) {
    let now = settings_key(file);
    let mut under = under.lock().unwrap_or_else(|e| e.into_inner());
    if under.as_ref().is_some_and(|under| *under != now) {
        *kept.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    *under = Some(now);
}

impl Kept {
    pub fn get(
        &self,
        ttl: Duration,
        job: impl Fn() -> JobKey,
        find: impl FnOnce() -> Said,
    ) -> Said {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, picks, of)) = kept.as_ref() {
            if at.elapsed() < ttl && *of == job() {
                return picks.clone();
            }
        }
        let picks = find();
        *kept = Some((Instant::now(), picks.clone(), job()));
        picks
    }
}

pub fn seat(
    call: Option<&ClaudeCall>,
    decided: &Decided,
    deps: &mut Deps,
    timeout: Duration,
) -> Result<Option<Seat>, Unseated> {
    let (tool, model, _) = &decided.pick;
    let ask = Ask {
        model: Some(model),
        bot: true,
        write: false,
        told: &decided.asked,
    };
    match call {
        Some(call) if claims_account(tool) => claim(call, deps, timeout, ask).map(Some),
        _ => Ok(None),
    }
}

pub fn never_started(out: &[u8]) -> bool {
    let out = String::from_utf8_lossy(out);
    let claim = serde_json::from_str::<serde_json::Value>(out.trim()).unwrap_or_default();
    let refused = claim["error"]["reason"].is_string() && claim["result"].is_null();
    refused || outcome::from_json(&out).is_some_and(|outcome| outcome.never_started())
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
        let mut enforced = self.writers.iter().filter(|writer| writer.enforced());
        let first = enforced.clone().next();
        enforced.find(|writer| writer.held().is_none()).or(first)
    }
}

impl ReproWriter for FirstWriter {
    fn enforced(&self) -> bool {
        self.first().is_some()
    }

    fn held(&self) -> Option<String> {
        self.first().and_then(|writer| writer.held())
    }

    fn write(
        &self,
        dir: &Path,
        test: &str,
        brief: &str,
        budget: Duration,
        cancel: &CancelToken,
    ) -> Result<(), ReproError> {
        let mut open: Vec<_> = self.writers.iter().collect();
        open.retain(|writer| writer.enforced() && writer.held().is_none());
        if open.is_empty() {
            open.extend(self.first());
        }
        let started = Instant::now();
        let mut failed = ReproError::Unavailable;
        for writer in open {
            let left = budget.saturating_sub(started.elapsed());
            if left.is_zero() {
                return Err(ReproError::Failed);
            }
            match writer.write(dir, test, brief, left, cancel) {
                Ok(()) => return Ok(()),
                Err(ReproError::Cancelled) => return Err(ReproError::Cancelled),
                Err(ReproError::Unavailable) => {}
                Err(ReproError::NoRoom) if failed != ReproError::Unavailable => {}
                Err(ReproError::Limited) if failed == ReproError::Failed => {}
                Err(error) => failed = error,
            }
        }
        Err(failed)
    }
}

#[cfg(test)]
#[path = "tool_free_tests.rs"]
mod tests;
