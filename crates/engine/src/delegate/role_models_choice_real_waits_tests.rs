use super::plans::median;
use super::*;
use crate::delegate::choice::replay::{Due, Plan, Refusal, Replayed, StillOpen, Waited};
use crate::delegate::choice::{Seen, Wait};
use std::collections::{BTreeMap, BTreeSet};

const ROLES: [&str; 4] = ["code", "read", REVIEW, IMAGE];
const OTHER: &str = "other";
const UP_TO: [f64; 3] = [1.0, 5.0, 24.0];
const SPANS: [&str; 5] = ["none", "under 1 h", "1 to 5 h", "5 to 24 h", "over a day"];

fn role_of(due: &Due) -> &'static str {
    let known = ROLES.iter().find(|role| **role == due.role);
    known.copied().unwrap_or(OTHER)
}

fn named(wait: Option<Wait>) -> &'static str {
    match wait {
        Some(Wait::Host) => "host",
        Some(Wait::JobEnds) => "job ends",
        Some(Wait::Reset(_)) => "reset",
        Some(Wait::Unknown) => "unknown",
        None => "nobody",
    }
}

fn rank(seen: Seen) -> (usize, &'static str) {
    match seen {
        Seen::Taken(_) => (0, "taken"),
        Seen::Fits => (1, "fits"),
        Seen::KeptBack { .. } => (2, "kept back"),
        Seen::Busy => (3, "busy"),
        Seen::Crowded => (4, "crowded"),
        Seen::SessionShort(_) => (5, "session short"),
        Seen::WeekShort(_) => (6, "week short"),
        Seen::Full(_) => (7, "full"),
        Seen::LimitHit(_) => (8, "limit hit"),
        Seen::TooBig => (9, "too big"),
        Seen::NotKnown => (10, "not known"),
        Seen::MayHaveWrittenIt => (11, "may have written it"),
        Seen::WroteIt => (12, "wrote it"),
        Seen::CannotDo => (13, "can't do"),
        Seen::SignedOut => (14, "signed out"),
        Seen::Off => (15, "off"),
    }
}

fn best<'a>(refused: &Refusal, plans: &'a [Plan]) -> Vec<(&'a str, &'static str)> {
    let mut of_tool: BTreeMap<&str, (usize, &'static str)> = BTreeMap::new();
    for (seat, seen) in &refused.seen {
        let own = rank(*seen);
        let tool = plans[*seat].seat.tool.as_str();
        let kept = of_tool.entry(tool).or_insert(own);
        *kept = own.min(*kept);
    }
    let named = of_tool.into_iter();
    named.map(|(tool, (_, seen))| (tool, seen)).collect()
}

fn hours(secs: &[f64]) -> [String; 2] {
    let longest = secs.iter().copied().fold(0.0, f64::max);
    let middle = median(secs.to_vec()).unwrap_or_default();
    [middle, longest].map(|secs| format!("{:.1}", secs / HOUR))
}

fn waits(waited: &[Waited], due: &[Due]) -> Vec<String> {
    let row = |name: &str, cells: &[String]| {
        let cells = cells.iter().map(|cell| format!("{cell:>12}"));
        format!("{name:<10}{}", cells.collect::<String>())
    };
    let heads = ["jobs"].iter().chain(&SPANS).chain(&["median", "longest"]);
    let heads: Vec<String> = heads.map(|head| head.to_string()).collect();
    let mut lines = vec![row("", &heads)];
    let all = ROLES.iter().chain(&[OTHER]).copied().map(Some);
    for role in all.chain([None]) {
        let own = waited
            .iter()
            .filter(|one| role.is_none_or(|role| role == role_of(&due[one.due])));
        let own: Vec<f64> = own.map(|one| one.secs).collect();
        if own.is_empty() {
            continue;
        }
        let mut spans = [0; SPANS.len()];
        for secs in &own {
            let at = UP_TO.iter().filter(|most| *secs > **most * HOUR).count();
            spans[if *secs > 0.0 { at + 1 } else { 0 }] += 1;
        }
        let long: Vec<f64> = own.iter().copied().filter(|secs| *secs > 0.0).collect();
        let counts = [own.len()].into_iter().chain(spans);
        let mut cells: Vec<String> = counts.map(|count| count.to_string()).collect();
        cells.extend(hours(&long));
        lines.push(row(role.unwrap_or("all"), &cells));
    }
    lines
}

fn refusals(waited: &[Waited]) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for first in waited.iter().filter_map(|one| one.refused.as_ref()) {
        *counts.entry(named(first.wait)).or_default() += 1;
    }
    let told = counts.iter().map(|(name, count)| format!("{name} {count}"));
    match counts.is_empty() {
        true => "none".to_string(),
        false => told.collect::<Vec<String>>().join(", "),
    }
}

fn still_open(open: &[StillOpen], plans: &[Plan], due: &[Due]) -> Vec<String> {
    let mut groups: BTreeMap<(&str, String), Vec<f64>> = BTreeMap::new();
    let mut add = |role: &'static str, what: String, age: f64| {
        groups.entry((role, what)).or_default().push(age);
    };
    for one in open {
        let role = role_of(&due[one.due]);
        let Some(refused) = &one.refused else {
            let what = match one.runs {
                true => "still runs",
                false => "came after the last step",
            };
            add(role, what.to_string(), one.age);
            continue;
        };
        add(role, "waits".to_string(), one.age);
        let decision = format!("waits, decision: {}", named(refused.wait));
        add(role, decision, one.age);
        let unnamed = due[one.due].maker.is_some() && due[one.due].author.is_none();
        if unnamed {
            add(role, "waits, writer's model not known".to_string(), one.age);
        }
        for (tool, seen) in best(refused, plans) {
            add(role, format!("waits, best of {tool}: {seen}"), one.age);
        }
    }
    let told = groups.iter().map(|((role, what), ages)| {
        let [middle, longest] = hours(ages);
        format!(
            "{role}, {what}: {} (asked {middle} h ago, the oldest {longest} h)",
            ages.len()
        )
    });
    told.collect()
}

pub(super) fn of(replayed: &Replayed, plans: &[Plan], due: &[Due]) -> Vec<String> {
    let mut lines = waits(&replayed.waited, due);
    lines.push(format!(
        "refused when first asked: {}",
        refusals(&replayed.waited)
    ));
    lines.push(format!("open at the end: {}", replayed.open.len()));
    lines.extend(still_open(&replayed.open, plans, due));
    lines
}

fn due_of(role: &str, author: Option<&str>) -> Due {
    Due {
        at: START,
        role: role.into(),
        needs: Vec::new(),
        special: role == REVIEW,
        urgent: false,
        maker: (role == REVIEW).then(|| "claude".to_string()),
        author: author.map(str::to_string),
        takes: 600.0,
        work: 1.0,
    }
}

fn plan_of(tool: &str) -> Plan {
    Plan {
        seat: Place {
            id: MAIL.into(),
            key: OTHER_MAIL.into(),
            tool: tool.into(),
            ..Place::default()
        },
        session_work: 1.0,
        week_work: 1.0,
        week_used: 0.0,
        week_resets_at: SPAN.1,
        later_resets: Vec::new(),
        chat: Vec::new(),
    }
}

#[test]
fn the_waits_are_told_by_role_and_the_open_jobs_by_what_stands_in_their_way() {
    let due = [
        due_of("code", None),
        due_of(REVIEW, None),
        due_of(REVIEW, Some("opus")),
        due_of(PROMPT, None),
    ];
    let plans = ["claude", "agy", "agy"].map(plan_of);
    let refused = Refusal {
        wait: Some(Wait::Reset(SPAN.1)),
        seen: vec![
            (0, Seen::MayHaveWrittenIt),
            (1, Seen::Full(None)),
            (2, Seen::WeekShort(None)),
        ],
        ..Refusal::default()
    };
    let waited = |due: usize, hours: f64| Waited {
        due,
        secs: hours * HOUR,
        refused: (hours > 0.0).then(|| refused.clone()),
    };
    let open = |due: usize, hours: f64, refused: Option<Refusal>| StillOpen {
        due,
        age: hours * HOUR,
        runs: due == 3,
        refused,
    };
    let replayed = Replayed {
        waited: vec![
            waited(0, 0.0),
            waited(1, 30.0),
            waited(2, 5.0),
            waited(3, 0.5),
        ],
        open: vec![
            open(1, 30.0, Some(refused.clone())),
            open(3, 1.0, None),
            open(0, 0.1, None),
        ],
        ..Replayed::default()
    };
    let text = of(&replayed, &plans, &due).join("\n");
    says_nothing_private(&text);
    let cells = |name: &str| -> Vec<String> {
        let line = text.lines().find(|line| line.starts_with(name)).unwrap();
        line.split_whitespace().map(str::to_string).collect()
    };
    let none = ["code", "1", "1", "0", "0", "0", "0", "0.0", "0.0"];
    assert_eq!(cells("code"), none, "{text}");
    let reviews = ["review", "2", "0", "0", "1", "0", "1", "17.5", "30.0"];
    assert_eq!(cells("review "), reviews, "{text}");
    let others = ["other", "1", "0", "1", "0", "0", "0", "0.5", "0.5"];
    assert_eq!(cells("other "), others, "{text}");
    for line in [
        "refused when first asked: reset 3",
        "open at the end: 3",
        "code, came after the last step: 1 (",
        "review, waits: 1 (asked 30.0 h ago, the oldest 30.0 h)",
        "review, waits, decision: reset: 1 (",
        "review, waits, writer's model not known: 1 (",
        "review, waits, best of claude: may have written it: 1 (",
        "review, waits, best of agy: week short: 1 (",
        "other, still runs: 1 (",
    ] {
        assert!(text.contains(line), "{line} in {text}");
    }
    let tools: BTreeSet<&str> = plans.iter().map(|plan| plan.seat.tool.as_str()).collect();
    assert_eq!(text.matches("best of").count(), tools.len(), "{text}");
}
