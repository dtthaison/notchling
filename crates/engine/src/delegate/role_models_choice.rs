use super::*;
use crate::delegate::choice::{
    self, Again, Choice, Decision, Host, Job, Looked, Offer, Seat as Place, Seen, Wait, Why, Writer,
};
use crate::words::delegate as words;

#[path = "role_models_choice_claim.rs"]
mod claim;
#[path = "role_models_choice_log.rs"]
mod log;
#[path = "role_models_choice_say.rs"]
mod say;
#[path = "role_models_choice_seats.rs"]
mod table;
pub use claim::Claim;
pub use say::why as why_chosen;
pub(super) use say::{add_json, lines, Explained};
pub(in crate::delegate) use table::chat_tool;
use table::Table;

pub const SWITCH: &str = "NOTCHLING_DELEGATE_CHOICE";
pub const NEW_CHOICE: &str = "new";
const REVIEW: &str = "review";
const IMAGE: &str = "image";
const WRITE: &str = "write";

pub fn new_choice_is_on() -> bool {
    std::env::var(SWITCH).is_ok_and(|value| value.trim() == NEW_CHOICE)
}

#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub authors: Vec<String>,
    pub written_by: Vec<Writer>,
    pub urgent: bool,
    pub waiting_since: Option<f64>,
    pub another_maker: bool,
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

pub(super) fn told(role: &str, ask: &Ask) -> String {
    let role = role.to_lowercase();
    let mut told = String::new();
    if !needs_of(&role).iter().any(|need| need == WRITE) {
        told = format!(" --for {role}");
    }
    if ask.urgent {
        told.push_str(" --urgent");
    } else if let Some(since) = ask.waiting_since {
        told.push_str(&format!(" --waiting-since {since}"));
    }
    told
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
        given.extend(chat_tool(deps).map(|tool| Writer {
            maker: tool.raw().to_string(),
            model: None,
        }));
    }
    let mut writers: Vec<Writer> = Vec::new();
    for writer in given {
        let same: Vec<String> = writer
            .model
            .iter()
            .flat_map(|author| table.models_like(author))
            .collect();
        writers.extend(same.into_iter().map(|model| Writer {
            maker: writer.maker.clone(),
            model: Some(model),
        }));
        writers.push(writer);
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
        Decision::Wait(Wait::Host) => words::choice_wait_mac(&host.running.to_string()),
        Decision::Wait(Wait::JobEnds) => words::choice_wait_job(role),
        Decision::Wait(Wait::Reset(at)) => words::choice_wait(role, &say::clock_at(at, now)),
        Decision::Wait(Wait::Unknown) => words::choice_wait_unknown(role),
        _ => format!("no model for {role}; run delegate-models"),
    }
}

fn refusal(
    role: &str,
    host: Host,
    chosen: &Choice,
    again: Again,
    now: f64,
) -> (String, Vec<String>) {
    let reset = again.at.map(|at| Decision::Wait(Wait::Reset(at)));
    let error = no_room(role, host, reset.unwrap_or(chosen.decision), now);
    let since = again.waiting_since.map(|since| format!("{since:.0}"));
    let Some(from) = again.urgent_from else {
        let note = since.map(|since| words::choice_waiting_since(&since));
        return (error, note.into_iter().collect());
    };
    let by_tool = |one: &Looked| one.seen == Seen::MayHaveWrittenIt;
    let hint = match chosen.looked.iter().any(by_tool) {
        true => words::choice_urgent_hint_writer(),
        false => words::choice_urgent_hint(),
    };
    let from = say::clock_at(from, now);
    let note = since.map(|since| words::choice_waiting_since_urgent(&since, &from));
    (error, [hint.to_string()].into_iter().chain(note).collect())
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
        waiting_since: ask.waiting_since,
        known_only: false,
        written_by: writers(&role, ask, deps, &table),
        usual: Vec::new(),
    };
    let mut job = table.learned.job(base, &mut table.places);
    let mut rows: Vec<Looked> = Vec::new();
    let mut told = Again::default();
    for turn in 0..picks_wanted(&role, roles) {
        let chosen = choice::choose(&job, &table.places, host, now);
        if turn == 0 {
            rows.clone_from(&chosen.looked);
        }
        let taken = match chosen.decision {
            Decision::Take {
                why: Why::NoOtherMaker,
                ..
            } if turn > 0 || ask.another_maker => None,
            Decision::Take { seat, offer, why } => Some((seat, offer, why)),
            _ => None,
        };
        let Some((seat, offer, why)) = taken else {
            if turn > 0 {
                found.notes.push(words::choice_no_second(&role));
                break;
            }
            let again = choice::ask_again(&job, &table.places, host, now, &chosen);
            told = again;
            let (error, notes) = refusal(&role, host, &chosen, again, now);
            if !chosen.looked.is_empty() {
                found.room.refuse(error.clone());
            }
            found.error = Some(error);
            found.notes.extend(notes);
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
        let plan = table.places[seat].plan();
        let usual = table.learned.usual_on(&role, &picked.model, plan);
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
    found.explained = Some(say::explain(&role, &table, &rows, told, ask.explain, now));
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

#[cfg(test)]
#[path = "role_models_choice_table_tests.rs"]
mod table_tests;

#[cfg(test)]
#[path = "role_models_choice_log_tests.rs"]
mod log_tests;
