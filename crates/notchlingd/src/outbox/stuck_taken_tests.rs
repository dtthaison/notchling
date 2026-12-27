use super::world::{Said, Way, EDITED, WAYS};
use super::*;
use notchling_engine::outbox::HOLD_LEASE_MS;

const BEING_SENT: &str = "It's being sent.";
const NOTHING_QUEUED: &str = "nothing is queued";
const WAKES: [&str; 3] = ["done", "failed", "working"];

fn landed(way: Way) -> &'static [&'static str] {
    match way {
        Way::Remove | Way::TakeBack => &[SECOND],
        Way::Edit => &[EDITED, SECOND],
        Way::Hold => &[FIRST, SECOND],
    }
}

fn wrong_texts(w: &World, want: &[&str]) -> Option<String> {
    let ran = w.all_ran().join("\n\n");
    let once = |text: &&str| ran.matches(*text).count() == usize::from(want.contains(text));
    let right = [FIRST, SECOND, EDITED].iter().all(once);
    (!right).then(|| format!("ran {ran:?}, not {want:?} once each"))
}

fn empties(w: &mut World, for_ms: i64) -> Option<String> {
    let end = w.now() + for_ms;
    runs_until(w, end, |w| w.rows().is_empty());
    let left = w.rows();
    (!left.is_empty()).then(|| format!("left: {left:?}"))
}

fn wrong_while_waking(
    (way, left): (Way, &'static str),
    folder: &Folder,
    name: &str,
) -> Option<String> {
    let mut w = World::new(Tool::Claude, folder, name);
    w.at(DIES);
    w.session_dies(left);
    let said = w.is_pulled_while_waking(way);
    seconds_until(&mut w, WAKE_AFTER_MS + MINUTE, |w| w.respawns() == 1);
    wrong_once_pulled(&mut w, way, &said)
}

fn wrong_once_pulled(w: &mut World, way: Way, said: &Said) -> Option<String> {
    let (pulled_at, respawns) = (w.now(), w.respawns());
    match said.lock().unwrap().take() {
        Some(Ok(_)) => {}
        other => return Some(format!("not pulled back: {other:?}")),
    }
    if w.handed(FIRST) != 0 {
        return Some("typed after it was pulled back".into());
    }
    if way == Way::Hold {
        passes(w, HOLD_LEASE_MS - MINUTE);
        if w.handed(FIRST) + w.handed(SECOND) != 0 {
            return Some("typed while it was held".into());
        }
    }
    let most_ms = if way == Way::Hold { HOUR } else { MINUTE };
    if let Some(left) = empties(w, most_ms) {
        return Some(left);
    }
    let moved_on = way == Way::Hold || w.now() - pulled_at <= MINUTE;
    if !moved_on || w.respawns() != respawns {
        return Some(format!("{} respawns, moved on: {moved_on}", w.respawns()));
    }
    wrong_texts(w, landed(way))
}

#[test]
fn a_message_can_be_pulled_back_while_resume_and_send_starts_its_session() {
    let held_by_notchling = [Way::Remove, Way::Edit, Way::Hold];
    all_wrong("pressed", &held_by_notchling, |way, folder, name| {
        let mut w = World::new(Tool::Claude, folder, name);
        parks(&mut w, Head::Stopped);
        let said = w.is_pulled_while_waking(*way);
        let pressed = w.resumes_and_sends(&w.first).map_err(|e| e.message);
        let again = pressed.is_err_and(|why| why == "The message changed; try again.");
        if *way == Way::Edit && !again {
            return Some("the press sent the old words".into());
        }
        wrong_once_pulled(&mut w, *way, &said)
    });
}

#[test]
fn a_message_can_be_pulled_back_while_its_session_is_being_woken_and_is_not_typed() {
    let cells: Vec<(Way, &str)> = WAYS
        .into_iter()
        .flat_map(|way| WAKES.map(|left| (way, left)))
        .collect();
    all_wrong("pulled", &cells, |cell, folder, name| {
        wrong_while_waking(*cell, folder, name)
    });
}

#[test]
fn once_the_text_is_typed_the_message_is_being_sent_and_goes_in_once() {
    all_wrong("typed", &WAYS, |way, folder, name| {
        let mut w = World::new(Tool::Claude, folder, name);
        w.at(DIES);
        w.session_dies("done");
        let said = w.is_pulled_once_typed(*way);
        w.pass();
        let said = said.lock().unwrap().take();
        if said != Some(Err(BEING_SENT.to_string())) {
            return Some(format!("answered {said:?}"));
        }
        empties(&mut w, MINUTE).or_else(|| wrong_texts(&w, &[FIRST, SECOND]))
    });
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Head {
    Lost,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Which {
    Head,
    Behind,
    Alone,
}

fn parks(w: &mut World, head: Head) {
    match head {
        Head::Lost => {
            queues_the_first(w);
            w.at(DIES);
            w.session_dies("failed");
            let lost = Some((State::Unsure, Some(Why::Lost)));
            seconds_until(w, KNOWN_WAIT_MS, |w| w.shows(&w.first) == lost);
        }
        Head::Stopped => {
            w.at(DIES);
            w.is_stopped(StoppedBy::Client(ClientKind::App), "stopped");
            w.pass();
            assert_eq!(w.shows(&w.first), Some((State::Stopped, None)));
        }
    }
}

fn answer_for(head: Head, which: Which, way: Way) -> Result<(), &'static str> {
    match (which, way, head) {
        (Which::Alone, Way::TakeBack, _) => Err(NOTHING_QUEUED),
        (Which::Head | Which::Alone, Way::Edit | Way::Hold, Head::Lost) => Err(BEING_SENT),
        _ => Ok(()),
    }
}

fn runs_after(head: Head, which: Which, way: Way) -> Vec<&'static str> {
    let own = match (head, which, way) {
        (Head::Lost, _, _) | (_, Which::Head | Which::Alone, Way::Remove) => None,
        (Head::Stopped, Which::Head | Which::Alone, Way::Edit) => Some(EDITED),
        (Head::Stopped, _, _) => Some(FIRST),
    };
    let next = match (which, way) {
        (Which::Alone, _) | (_, Way::TakeBack) | (Which::Behind, Way::Remove) => None,
        (Which::Behind, Way::Edit) => Some(EDITED),
        _ => Some(SECOND),
    };
    own.into_iter().chain(next).collect()
}

fn wrong_when_parked(
    (tool, head, which, way): (Tool, Head, Which, Way),
    folder: &Folder,
    name: &str,
) -> Option<String> {
    let mut w = World::new(tool, folder, name);
    parks(&mut w, head);
    if which != Which::Alone {
        w.sends_the_second();
    }
    let id = match which {
        Which::Head | Which::Alone => w.first.clone(),
        Which::Behind => w.second.clone(),
    };
    let respawns = w.respawns();
    let before = w.keys_and_attaches();
    let said = w.pulls(way, &id).map(|_| ()).map_err(|e| e.message);
    let want = answer_for(head, which, way).map_err(str::to_string);
    if said != want {
        return Some(format!("answered {said:?}, not {want:?}"));
    }
    if w.keys_and_attaches() != before {
        return Some("it attached to a session with no process".into());
    }
    if head == Head::Stopped {
        let end = w.now() + KNOWN_WAIT_MS;
        runs_until(&mut w, end, |_| false);
        if w.respawns() != respawns {
            return Some("it woke a session the user stopped".into());
        }
        if let Some(row) = w.rows().first().cloned() {
            if row.state != State::Stopped {
                return Some(format!("the next one isn't at the press: {row:?}"));
            }
            w.resumes_and_sends(&row.id).unwrap();
        }
    }
    let end = w.now() + HOUR;
    let lost = |w: &World| match w.row(&w.first) {
        Some(row) => row.state == State::Unsure && w.rows().len() == 1,
        None => w.rows().is_empty(),
    };
    runs_until(&mut w, end, lost);
    if !lost(&w) {
        return Some(format!("stuck: {:?}", w.rows()));
    }
    let stays = head == Head::Lost && !(which != Which::Behind && way == Way::Remove);
    if w.row(&w.first).is_some() != stays {
        return Some(format!("the first: {:?}", w.shows(&w.first)));
    }
    wrong_texts(&w, &runs_after(head, which, way))
}

#[test]
fn a_lost_a_stopped_and_a_held_back_message_do_what_the_button_says() {
    let mut cells = Vec::new();
    for tool in Tool::ALL.iter().filter(|tool| has_a_queue(**tool)) {
        for head in [Head::Lost, Head::Stopped] {
            if head == Head::Stopped && !is_woken(*tool) {
                continue;
            }
            for which in [Which::Head, Which::Behind, Which::Alone] {
                let reads_its_queue = |way| which == Which::Alone && way == Way::TakeBack;
                let ways = WAYS.into_iter();
                let ways = ways.filter(|way| !(is_woken(*tool) && reads_its_queue(*way)));
                cells.extend(ways.map(|way| (*tool, head, which, way)));
            }
        }
    }
    all_wrong("parked", &cells, |cell, folder, name| {
        wrong_when_parked(*cell, folder, name)
    });
}
