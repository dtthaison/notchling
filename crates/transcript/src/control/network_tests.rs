use super::*;
use crate::sessions::agent::sample;
use crate::sessions::testutil::TempDir;

fn job(id: &str, group: AgentGroup) -> Agent {
    let mut a = sample(AgentTarget::Job(format!("job-{id}")), None);
    a.id = id.into();
    a.group = group;
    a
}

fn cut(id: &str, at_ms: i64) -> Option<Cut> {
    Some(Cut {
        id: id.into(),
        at_ms,
        worked_at_ms: Some(at_ms),
    })
}

const LOST: &str = r#"{"type":"assistant","uuid":"u-lost","timestamp":"2026-12-23T04:00:00.000Z","apiError":"connection_failed","error":"server_error","isApiErrorMessage":true,"message":{"content":[{"type":"text","text":"API Error: Can't reach the API server"}]}}"#;
const FINE: &str =
    r#"{"type":"assistant","uuid":"u-ok","message":{"content":[{"type":"text","text":"done"}]}}"#;

#[test]
fn a_cut_off_job_goes_on_once_the_network_is_back_and_settled() {
    let mut r = NetworkResumer::default();
    let agents = [job("a", AgentGroup::Completed)];
    let mut lost = |_: &Agent| cut("c1", 1_000);
    assert!(r.check(&agents, 5_000, false, &mut lost).is_empty());
    assert!(r.check(&agents, 900_000, false, &mut lost).is_empty());
    assert!(r.check(&agents, 1_000_000, true, &mut lost).is_empty());
    assert!(r.check(&agents, 1_019_999, true, &mut lost).is_empty());
    let nudges = r.check(&agents, 1_020_000, true, &mut lost);
    assert_eq!(nudges.len(), 1);
    assert_eq!(
        (nudges[0].job_id.as_str(), nudges[0].text.as_str()),
        ("job-a", PROMPT)
    );
    assert!(
        r.check(&agents, 1_900_000, true, &mut lost).is_empty(),
        "once per cut"
    );
}

#[test]
fn each_new_cut_waits_longer_and_it_gives_up_in_the_end() {
    let mut r = NetworkResumer::default();
    let agents = [job("a", AgentGroup::Completed)];
    let mut now = 0;
    for (n, wait) in WAITS_MS.iter().enumerate() {
        let at = now;
        let mut lost = |_: &Agent| cut(&format!("c{n}"), at);
        assert!(r.check(&agents, at + wait - 1, true, &mut lost).is_empty());
        assert_eq!(r.check(&agents, at + wait, true, &mut lost).len(), 1);
        now = at + wait + 1;
    }
    let mut lost = |_: &Agent| cut("last", now);
    assert!(r
        .check(&agents, now + WINDOW_MS, true, &mut lost)
        .is_empty());
}

#[test]
fn ten_minutes_of_work_in_between_start_the_waits_over() {
    let mut r = NetworkResumer::default();
    let agents = [job("a", AgentGroup::Completed)];
    assert_eq!(
        r.check(&agents, WAITS_MS[0], true, &mut |_| cut("c1", 0))
            .len(),
        1
    );
    let soon = WAITS_MS[0] + 5_000;
    assert!(r
        .check(&agents, soon + WAITS_MS[0], true, &mut |_| cut("c2", soon))
        .is_empty());
    assert!(r.check(&agents, soon, true, &mut |_| None).is_empty());
    let at = WAITS_MS[0] + WORKED_MS;
    assert_eq!(
        r.check(&agents, at + WAITS_MS[0], true, &mut |_| cut("c3", at))
            .len(),
        1
    );
}

#[test]
fn a_turn_that_times_out_again_and_again_is_not_told_to_go_on_for_ever() {
    let mut r = NetworkResumer::default();
    let agents = [job("a", AgentGroup::Completed)];
    let (mut at, mut told) = (0, 0);
    while told < 40 {
        let mut lost = |_: &Agent| {
            cut(&format!("c{told}"), at).map(|cut| Cut {
                worked_at_ms: Some(0),
                ..cut
            })
        };
        let now = at + WAITS_MS[6];
        if r.check(&agents, now, true, &mut lost).is_empty() {
            break;
        }
        told += 1;
        at = now + WORKED_MS + 60_000;
    }
    assert_eq!(told, WAITS_MS.len());
}

#[test]
fn a_job_that_could_not_be_told_is_tried_again_later() {
    let mut r = NetworkResumer::default();
    let agents = [job("a", AgentGroup::Completed)];
    let mut lost = |_: &Agent| cut("c1", 0);
    assert_eq!(r.check(&agents, WAITS_MS[0], true, &mut lost).len(), 1);
    r.not_told("a");
    let again = WAITS_MS[0] + WAITS_MS[1];
    assert!(r.check(&agents, again - 1, true, &mut lost).is_empty());
    assert_eq!(r.check(&agents, again, true, &mut lost).len(), 1);
    assert!(r
        .check(&agents, again + WAITS_MS[2], true, &mut lost)
        .is_empty());
}

#[test]
fn an_old_cut_that_cannot_be_told_does_not_use_up_its_tries_at_once() {
    let mut r = NetworkResumer::default();
    let agents = [job("a", AgentGroup::Completed)];
    let mut lost = |_: &Agent| cut("c1", 0);
    let start = 40 * 60 * 1000;
    let mut tries = 0;
    for tick in 0..13 {
        tries += r
            .check(&agents, start + tick * 15_000, true, &mut lost)
            .len();
        r.not_told("a");
    }
    assert_eq!(tries, 3, "at once, after one minute and after two more");
}

#[test]
fn a_job_the_user_stopped_stays_stopped() {
    let state = serde_json::json!({"state": "stopped", "sessionId": "s"});
    let mut stopped = crate::sessions::jobs::agent_from_job(&state, "a", None, &|_| None);
    assert_eq!(stopped.label, STOPPED);
    stopped.group = AgentGroup::Completed;
    let mut r = NetworkResumer::default();
    assert!(r
        .check(&[stopped], 60_000, true, &mut |_| cut("c", 0))
        .is_empty());
}

#[test]
fn working_sessions_terminals_and_old_cuts_are_left_alone() {
    let mut r = NetworkResumer::default();
    let mut terminal = job("t", AgentGroup::Completed);
    terminal.target = AgentTarget::Process(7);
    let agents = [job("w", AgentGroup::Working), terminal];
    assert!(r
        .check(&agents, 60_000, true, &mut |_| cut("c", 0))
        .is_empty());
    let old = [job("o", AgentGroup::Completed)];
    assert!(r
        .check(&old, WINDOW_MS + 1, true, &mut |_| cut("c", 0))
        .is_empty());
}

#[test]
fn the_reader_sees_only_a_connection_error_that_is_still_the_last_word() {
    let tmp = TempDir::new("network-cut");
    let slept = LOST.replace("connection_failed", "computer_slept");
    let idle = LOST.replace("connection_failed", "stream_idle_timeout");
    let suspended = LOST.replace(
        r#""error":"server_error""#,
        r#""streamCutCause":"stream_suspended""#,
    );
    let limit = LOST.replace("connection_failed", "rate_limited");
    let now = i64::try_from(UNIX_EPOCH.elapsed().unwrap().as_millis()).unwrap();
    let mut reader = CutReader::default();
    for (name, text, found) in [
        ("lost", format!("{FINE}\n{LOST}\n"), true),
        ("idle", format!("{FINE}\n{idle}\n"), true),
        ("later", format!("{LOST}\n{FINE}\n"), false),
        ("slept", format!("{FINE}\n{slept}\n"), false),
        ("suspended", format!("{FINE}\n{suspended}\n"), true),
        ("limit", format!("{FINE}\n{limit}\n"), false),
    ] {
        let file = tmp.write(&format!("{name}.jsonl"), &text);
        let mut a = job("a", AgentGroup::Completed);
        a.transcript_path = Some(file.to_string_lossy().into_owned());
        let got = reader.cut_of(&a, now);
        assert_eq!(got.is_some(), found, "{name}");
        if let Some(got) = got {
            assert_eq!(got.id, "u-lost");
            assert_eq!(got.at_ms, 1_797_998_400_000);
            let slept = crate::control::wake::sleep_cut(&a);
            assert_eq!(slept, (name == "suspended").then_some(got.id), "{name}");
        }
        assert_eq!(
            reader.cut_of(&a, now + WINDOW_MS + 60_000),
            None,
            "{name} is old"
        );
    }
}

#[test]
fn only_a_tool_that_ran_or_a_finished_reply_counts_as_work() {
    let tmp = TempDir::new("network-work");
    let now = i64::try_from(UNIX_EPOCH.elapsed().unwrap().as_millis()).unwrap();
    let said = |kind: &str, more: &str, second: u32| {
        format!(
            r#"{{"type":"{kind}","uuid":"u-{second}","timestamp":"2026-12-23T03:00:{second:02}.000Z",{more}}}"#
        )
    };
    let at = |second: i64| Some(1_797_994_800_000 + second * 1000);
    let asked = |second| said("user", r#""message":{"content":"Continue"}"#, second);
    let reply = |second| {
        said(
            "assistant",
            r#""message":{"stop_reason":"end_turn","content":[{"type":"text","text":"Half"}]}"#,
            second,
        )
    };
    let result = |error: bool, second| {
        let content = format!(
            r#""message":{{"content":[{{"type":"tool_result","tool_use_id":"t","is_error":{error}}}]}}"#
        );
        said("user", &content, second)
    };
    let call = |second| {
        said(
            "assistant",
            r#""message":{"stop_reason":"tool_use","content":[{"type":"tool_use","id":"t","name":"Read"}]}"#,
            second,
        )
    };
    let long = |second, size: usize| {
        let content = format!(
            r#""message":{{"content":[{{"type":"tool_result","tool_use_id":"t","content":"{}"}}]}}"#,
            "x".repeat(size)
        );
        said("user", &content, second)
    };
    let quiet = said(
        "assistant",
        r#""message":{"model":"<synthetic>","content":[{"type":"text","text":"No response requested."}]}"#,
        5,
    );
    let helper = said(
        "assistant",
        r#""isSidechain":true,"message":{"content":[{"type":"text","text":"Done"}]}"#,
        5,
    );
    for (name, before, worked_at) in [
        ("nothing", vec![asked(1)], None),
        ("a tool ran", vec![asked(1), result(false, 2)], at(2)),
        (
            "a tool failed",
            vec![asked(1), call(2), result(true, 3)],
            None,
        ),
        (
            "a reply after a tool failed",
            vec![asked(1), call(2), result(true, 3), reply(4), asked(5)],
            at(4),
        ),
        (
            "a long result",
            vec![asked(1), call(2), long(3, 150_000)],
            at(3),
        ),
        (
            "a huge result",
            vec![asked(1), call(2), long(3, 900_000)],
            at(3),
        ),
        ("half a reply", vec![asked(1), reply(2), reply(3)], None),
        ("a whole reply", vec![asked(1), reply(2), asked(3)], at(2)),
        (
            "half a reply, cut twice",
            vec![asked(1), reply(2), LOST.to_string(), asked(4)],
            None,
        ),
        (
            "work before two cuts",
            vec![result(false, 1), LOST.to_string(), asked(4)],
            at(1),
        ),
        ("not a real reply", vec![asked(1), quiet, asked(6)], None),
        ("a subagent's reply", vec![asked(1), helper, asked(6)], None),
    ] {
        let last = LOST.replace("u-lost", "u-again");
        let text = format!("{}\n{last}\n", before.join("\n"));
        let file = tmp.write(&format!("{}.jsonl", name.replace(' ', "-")), &text);
        let mut a = job("a", AgentGroup::Completed);
        a.transcript_path = Some(file.to_string_lossy().into_owned());
        let got = CutReader::default().cut_of(&a, now).unwrap();
        assert_eq!(
            (got.id.as_str(), got.worked_at_ms),
            ("u-again", worked_at),
            "{name}"
        );
    }
}

#[test]
fn a_cut_the_sleep_loop_told_is_not_told_again() {
    let mut r = NetworkResumer::default();
    let agents = [job("a", AgentGroup::Completed)];
    r.told_after_sleep("c1");
    let late = WAITS_MS[6];
    assert!(r
        .check(&agents, late, true, &mut |_| cut("c1", 0))
        .is_empty());
    assert_eq!(r.check(&agents, late, true, &mut |_| cut("c2", 0)).len(), 1);
}

#[test]
fn after_clear_the_new_conversation_is_the_one_that_is_read() {
    let tmp = TempDir::new("network-cut-cleared");
    let old = tmp.write("old.jsonl", &format!("{LOST}\n"));
    let mut a = job("a", AgentGroup::Completed);
    a.name = "build".into();
    a.transcript_path = Some(old.to_string_lossy().into_owned());
    let now = i64::try_from(UNIX_EPOCH.elapsed().unwrap().as_millis()).unwrap();
    assert!(CutReader::default().cut_of(&a, now).is_some());
    std::thread::sleep(std::time::Duration::from_millis(30));
    let head = r#"{"type":"agent-name","agentName":"build","hookName":"SessionStart:clear"}"#;
    tmp.write("new.jsonl", &format!("{head}\n{FINE}\n"));
    assert_eq!(CutReader::default().cut_of(&a, now), None);
}
