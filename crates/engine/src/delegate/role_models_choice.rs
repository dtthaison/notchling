use super::*;
use crate::delegate::choice::{self, Decision, Host, Job, Looked, Offer, Seat as Place, Writer};
use crate::words::delegate as words;

#[path = "role_models_choice_log.rs"]
mod log;
#[path = "role_models_choice_say.rs"]
mod say;
#[path = "role_models_choice_seats.rs"]
mod table;
pub use say::why as why_chosen;
pub(super) use say::{add_json, lines, Explained};
use table::Table;

pub const SWITCH: &str = "NOTCHLING_DELEGATE_CHOICE";
const SWITCH_ON: &str = "new";
const REVIEW: &str = "review";
const IMAGE: &str = "image";
const WRITE: &str = "write";

pub fn new_choice_is_on() -> bool {
    std::env::var(SWITCH).is_ok_and(|value| value.trim() == SWITCH_ON)
}

#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub authors: Vec<String>,
    pub written_by: Vec<Writer>,
    pub urgent: bool,
    pub explain: bool,
}

impl Ask {
    pub fn by(authors: &[String]) -> Ask {
        Ask {
            authors: authors.to_vec(),
            ..Ask::default()
        }
    }

    fn models(&self) -> Vec<String> {
        let named = self.written_by.iter().filter_map(|w| w.model.clone());
        self.authors.iter().cloned().chain(named).collect()
    }
}

pub(super) fn writer_of(text: &str) -> Option<Writer> {
    let (tool, model) = match text.split_once(':') {
        Some((tool, model)) => (tool.trim(), Some(model.trim())),
        None => (text.trim(), None),
    };
    let maker = match Tool::from_name(tool) {
        Some(tool) => tool.raw(),
        None if crate::delegate::target::is_agent(tool) => {
            crate::delegate::agent_target::AgentCli::NAME
        }
        None => return None,
    };
    if model.is_some_and(str::is_empty) {
        return None;
    }
    Some(Writer {
        maker: model
            .and_then(crate::delegate::target::maker_of)
            .unwrap_or(maker)
            .to_string(),
        model: model.map(str::to_string),
    })
}

fn special(role: &str) -> bool {
    is_review(role) || role == IMAGE
}

fn needs_of(role: &str) -> Vec<String> {
    let need = match ProfileRole::parse(role) {
        Some(ProfileRole::Image) => IMAGE,
        Some(ProfileRole::Code | ProfileRole::Fix | ProfileRole::Hardest) => WRITE,
        _ => return Vec::new(),
    };
    vec![need.to_string()]
}

fn code_model(maker: &str, deps: &Deps) -> Option<String> {
    let tool = crate::delegate::target::of(Tool::from_name(maker)?).catalog_tool();
    let profile = Profile::load(&deps.settings_file()?);
    profile.cell(ProfileRole::Code, tool)?.model
}

fn writers(role: &str, ask: &Ask, deps: &Deps, table: &Table) -> Vec<Writer> {
    if !is_review(role) {
        return Vec::new();
    }
    let named = ask.authors.iter().filter_map(|author| {
        let author = author.trim();
        Some(Writer {
            maker: crate::delegate::target::maker_of(author)?.to_string(),
            model: Some(author.to_string()),
        })
    });
    let mut given: Vec<Writer> = named.chain(ask.written_by.iter().cloned()).collect();
    if given.is_empty() {
        given.extend(deps.caller_tool.map(|tool| Writer {
            maker: tool.raw().to_string(),
            model: None,
        }));
    }
    let mut writers: Vec<Writer> = Vec::new();
    for writer in given {
        let model = writer.model.or_else(|| code_model(&writer.maker, deps));
        let same: Vec<String> = model
            .iter()
            .flat_map(|author| table.models_like(author))
            .collect();
        writers.extend(same.into_iter().map(|model| Writer {
            maker: writer.maker.clone(),
            model: Some(model),
        }));
        writers.push(Writer { model, ..writer });
    }
    writers
}

fn picks_wanted(role: &str, roles: &Roles) -> usize {
    if !is_review(role) {
        return 1;
    }
    [Tool::Codex, Tool::Agy]
        .iter()
        .map(|tool| roles.tool(catalog_name(*tool)).picks_for(role).len())
        .sum::<usize>()
        .max(1)
}

fn no_room(role: &str, host: Host, decision: Decision, now: f64) -> String {
    match decision {
        Decision::Wait {
            host_full: true, ..
        } => words::choice_wait_mac(&host.running.to_string()),
        Decision::Wait {
            until: Some(at), ..
        } => words::choice_wait(role, &say::clock_at(at, now)),
        Decision::Wait { until: None, .. } => words::choice_wait_job(role),
        _ => format!("no model for {role}; run delegate-models"),
    }
}

pub(super) fn find(
    role: &str,
    roles: &Roles,
    deps: &Deps,
    (away, listed): (&[Tool], bool),
    ask: &Ask,
) -> Found {
    let role = role.to_lowercase();
    let now = deps
        .quota
        .as_ref()
        .map_or_else(crate::transcript::util::now_secs, |source| source.now());
    let mut lives = Lives {
        off: switches::off_tools(deps)
            .into_iter()
            .chain(away.iter().copied())
            .collect(),
        ..Lives::default()
    };
    let mut found = Found::default();
    let mut table = Table::of(&role, roles, deps, &mut lives, now);
    let mut host = Host {
        running: table.running,
        ..Host::default()
    };
    let base = Job {
        role: role.clone(),
        needs: needs_of(&role),
        special: special(&role),
        urgent: ask.urgent,
        known_only: false,
        written_by: writers(&role, ask, deps, &table),
        usual: Vec::new(),
    };
    let mut job = table.learned.job(base, &table.places);
    let mut rows: Vec<Looked> = Vec::new();
    let mut until = None;
    for turn in 0..picks_wanted(&role, roles) {
        let chosen = choice::choose(&job, &table.places, host, now);
        if turn == 0 {
            rows.clone_from(&chosen.looked);
        }
        let Decision::Take { seat, offer, why } = chosen.decision else {
            if turn > 0 {
                found.notes.push(words::choice_no_second(&role));
                break;
            }
            if let Decision::Wait { until: at, .. } = chosen.decision {
                until = at;
            }
            let error = no_room(&role, host, chosen.decision, now);
            found.room.refuse(error.clone());
            found.error = Some(error);
            break;
        };
        let taken = chosen
            .looked
            .iter()
            .find(|one| (one.seat, one.offer) == (seat, offer));
        for row in &mut rows {
            if let Some(taken) = taken.filter(|t| (t.seat, t.offer) == (row.seat, row.offer)) {
                *row = taken.clone();
            }
        }
        table.pick(&mut found, (seat, offer), why, now);
        let picked = table.places[seat].offers[offer].clone();
        let usual = table.learned.usual(&role, &picked.model);
        table.places[seat].take(&usual);
        host.running += 1;
        job.written_by.push(Writer {
            maker: picked.maker,
            model: Some(picked.model),
        });
    }
    if !table.marked {
        found.error = Some(unmarked(&role, roles));
    }
    found.explained = Some(say::explain(&role, &table, &rows, until, ask.explain, now));
    if listed {
        match agent_first(&role, deps, &mut found) {
            Ok(true) => found.error = None,
            Ok(false) => {}
            Err(gone) => found.notes.push(gone),
        }
    }
    found.notes.extend(
        lives
            .off
            .iter()
            .filter(|tool| !away.contains(tool))
            .map(|tool| switches::note(*tool)),
    );
    found
}

pub(super) fn asked(role: &str, roles: &Roles, deps: &Deps, ask: &Ask) -> Found {
    if deps.new_choice {
        return find(role, roles, deps, (&[], true), ask);
    }
    let mut found = find_in_order(role, roles, deps, &[], Some(&ask.models()));
    if ask.explain {
        found.explained = find(role, roles, deps, (&[], true), ask)
            .explained
            .map(Explained::only_shown);
    }
    found
}

#[cfg(test)]
#[path = "role_models_choice_tests.rs"]
mod tests;
