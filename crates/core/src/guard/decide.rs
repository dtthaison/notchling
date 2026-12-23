use super::event::{Event, Kind};
use super::rules::{stateless, Action, Limits, Rule, Would};
use super::state::with_session;
use std::path::Path;

pub struct Env<'a> {
    pub now: f64,
    pub dir: &'a Path,
    pub limits: Limits,
    pub size_of: &'a dyn Fn(&Path) -> Option<u64>,
}

pub fn file_size(path: &Path) -> Option<u64> {
    let meta = std::fs::metadata(path).ok()?;
    meta.is_file().then_some(meta.len())
}

fn stateful(event: &Event, env: &Env, blocked: bool) -> Option<Vec<Would>> {
    let spawn = event.spawns().then(|| event.tool_use_id.clone()).flatten();
    if spawn.is_none() && event.agent.is_none() {
        return Some(Vec::new());
    }
    let limits = env.limits;
    with_session(env.dir, &event.session, |held| {
        let mut found = Vec::new();
        if let Some(id) = &spawn {
            let over = if limits.block {
                let over = held.at_cap(id, env.now, limits.cap);
                if !blocked && !over {
                    held.reserve(id, env.now, limits.cap);
                }
                over
            } else {
                held.reserve(id, env.now, limits.cap)
            };
            if over {
                found.push(Would {
                    rule: Rule::Cap,
                    action: Action::Block,
                    reason: "builders-at-cap",
                });
            }
        }
        if let Some(agent) = &event.agent {
            if held.count(agent, env.now) == limits.size_calls + 1 {
                found.push(Would {
                    rule: Rule::Size,
                    action: Action::Note,
                    reason: "helper-long-run",
                });
            }
        }
        found
    })
}

pub fn decide(event: &Event, env: &Env) -> Vec<Would> {
    match event.kind {
        Kind::Pre => {
            let mut out = stateless(event, &env.limits, env.size_of);
            let blocked = out.iter().any(|w| w.action == Action::Block);
            match stateful(event, env, blocked) {
                Some(found) => out.extend(found),
                None if env.limits.block => out.clear(),
                None => {}
            }
            out
        }
        Kind::SubagentStart => {
            if let Some(agent) = &event.agent {
                let id = event.tool_use_id.as_deref();
                with_session(env.dir, &event.session, |held| {
                    held.claim(agent, env.now, id)
                });
            }
            Vec::new()
        }
        Kind::SubagentStop => {
            if let Some(agent) = &event.agent {
                with_session(env.dir, &event.session, |held| held.release(agent));
            }
            Vec::new()
        }
    }
}

pub fn record(input: &[u8], dir: &Path, now: f64) -> Vec<Would> {
    record_with_policy(input, dir, now).map_or_else(Vec::new, |(_, woulds)| woulds)
}

pub fn record_with_policy(input: &[u8], dir: &Path, now: f64) -> Option<(Limits, Vec<Would>)> {
    let limits = super::policy::read(dir)?;
    let event = super::event::parse(input)?;
    let env = Env {
        now,
        dir,
        limits,
        size_of: &file_size,
    };
    let woulds = decide(&event, &env);
    let recorded = super::spool::append(dir, now, &event, &woulds);
    (recorded || !limits.block).then_some((limits, woulds))
}
