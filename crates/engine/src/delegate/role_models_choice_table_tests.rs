use super::tests::*;
use super::*;
use crate::accounts::ids::AccountIds;
use crate::delegate::addresses::Keys;
use crate::delegate::choice::learn::End;
use crate::delegate::record::{self, PlanTime, PlanUse};
use crate::delegate::test_support::Rig;

fn used(seats: &mut [(Tool, PoolAccount)], tool: Tool, week: f64) {
    for (of, account) in seats.iter_mut() {
        if *of == tool {
            account.week = Some(week);
        }
    }
}

fn set(rig: &Rig, key: &str, value: Value) {
    let file = rig.deps.settings_file().unwrap();
    let mut store = crate::settings::Settings::open(&file).unwrap();
    store.set(key, value).unwrap();
}

fn row<'a>(v: &'a Value, account: &str, model: &str) -> &'a Value {
    v["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["account"] == account && c["model"] == model)
        .unwrap_or(&Value::Null)
}

#[test]
fn a_stand_in_waits_until_no_marked_model_has_room() {
    let mut seats = three();
    seats[2].1.week_resets_at = Some(NOW + 0.9 * DAY);
    let args = [
        "--for",
        "review",
        "--written-by",
        "claude:opus",
        "--explain",
    ];
    let (_, v) = ask(&rig(seats.clone()), &args);
    assert_eq!(v["picks"][0]["model"], "gemini-4-hydrogen", "{v}");
    let codex = |v: &Value| {
        let rows = v["candidates"].as_array().unwrap().clone();
        let own = rows.iter().find(|row| row["tool"] == "codex").unwrap();
        own["state"].as_str().unwrap().to_string()
    };
    assert_eq!(codex(&v), "fits", "{v}");
    used(&mut seats, Tool::Agy, 95.0);
    used(&mut seats, Tool::Claude, 95.0);
    let (_, v) = ask(&rig(seats), &args);
    assert_eq!(codex(&v), "taken", "{v}");
}

#[test]
fn a_tool_that_takes_no_account_is_one_seat_the_login_it_runs_on() {
    let mut active = account("active", 40.0, 5.0);
    active.active = true;
    let sooner = account("sooner", 10.0, 1.0);
    let seats = vec![(Tool::Codex, sooner), (Tool::Codex, active)];
    let seen = |seats: Vec<(Tool, PoolAccount)>| {
        let (_, v) = ask(&rig(seats), &["--for", "code", "--explain"]);
        let mut logins: Vec<String> = v["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["tool"] == "codex")
            .filter_map(|row| row["account"].as_str().map(String::from))
            .collect();
        logins.dedup();
        logins
    };
    assert_eq!(seen(seats.clone()), ["active"]);
    let mut full = seats;
    full[1].1.signed_out = true;
    assert_eq!(seen(full), ["sooner"], "the login the job would move to");
}

#[test]
fn the_share_for_the_chat_is_kept_on_the_tool_the_caller_chats_in() {
    let mut seats = three();
    seats[2].1.active = true;
    let mut rig = rig(seats);
    let chat = |rig: &Rig, account: &str, model: &str| {
        let (_, v) = ask(rig, &["--for", "code", "--explain"]);
        row(&v, account, model)["room"]["chat"].as_f64()
    };
    assert_eq!(chat(&rig, "main", "opus"), Some(30.0));
    assert_eq!(chat(&rig, "cx", "gpt-6-sol"), Some(0.0));
    rig.deps.caller_tool = Some(Tool::Codex);
    assert_eq!(chat(&rig, "main", "opus"), Some(0.0));
    assert_eq!(chat(&rig, "cx", "gpt-6-sol"), Some(30.0));
}

#[test]
fn an_image_without_a_named_model_spends_the_limit_of_its_plan() {
    let mut own = account("ag", 10.0, 3.0);
    own.active = true;
    own.pools = ["Gemini Models", "Claude and GPT models"]
        .map(|name| crate::delegate::pool::PoolUse {
            name: name.into(),
            session: Some(5.0),
            week: Some(if name.starts_with("Gemini") {
                60.0
            } else {
                10.0
            }),
            week_resets_at: Some(NOW + 3.0 * DAY),
            session_resets_at: Some(NOW + 3_600.0),
        })
        .to_vec();
    let rig = rig(vec![(Tool::Agy, own)]);
    set(&rig, "delegateCodex", json!(false));
    set(&rig, "delegateClaudeAccounts", json!([]));
    let (_, v) = ask(&rig, &["--for", "image", "--explain"]);
    assert_eq!(row(&v, "ag", "")["room"]["weekLeft"], json!(25.0), "{v}");
    let (_, v) = ask(&rig, &["--for", "code", "--explain"]);
    let code = row(&v, "ag", "gemini-4-hydrogen");
    assert_eq!(code["state"], "keptBack", "{v}");
    assert_eq!(code["room"]["needed"], json!(30.0), "{v}");
}

#[test]
fn a_writer_known_only_by_its_tool_bars_every_model_of_that_tool() {
    let rig = rig(three());
    let (_, v) = ask(
        &rig,
        &["--for", "review", "--written-by", "claude", "--explain"],
    );
    for model in ["opus", "sonnet"] {
        assert_eq!(row(&v, "second", model)["state"], "mayHaveWrittenIt", "{v}");
    }
}

#[test]
fn a_review_stays_with_the_writers_tool_when_no_other_has_room_in_time() {
    let mut seats = three();
    used(&mut seats, Tool::Codex, 95.0);
    used(&mut seats, Tool::Agy, 95.0);
    let by_claude = ["--for", "review", "--written-by", "claude"];
    let (code, v) = ask(&rig(seats), &by_claude);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["picks"][0]["tool"], "claude", "{v}");
    let reason = v["picks"][0]["reason"].as_str().unwrap();
    assert!(reason.contains(words::choice_why_no_other_maker()), "{v}");
}

#[test]
fn a_review_waits_for_another_tool_only_until_it_is_told_to_ask_urgently() {
    let mut seats = three();
    used(&mut seats, Tool::Codex, 95.0);
    for (_, account) in seats.iter_mut().filter(|(tool, _)| *tool == Tool::Agy) {
        account.session = Some(84.0);
    }
    let rig = rig(seats);
    let soon = NOW + 3.0 * 3_600.0;
    let by_claude = ["--for", "review", "--written-by", "claude"];
    let (code, v) = ask(&rig, &by_claude);
    assert_eq!((code, &v["tryAgainAt"]), (1, &json!(soon)), "{v}");
    assert_eq!(v["urgentFrom"], json!(NOW + 5.0 * 3_600.0), "{v}");
    assert_eq!(v["waitingSince"], json!(NOW as i64), "{v}");
    let (_, said) = text(&rig, &by_claude);
    let to_copy = format!("--waiting-since {NOW:.0}");
    for line in [words::choice_urgent_hint_writer(), to_copy.as_str()] {
        assert!(said.contains(line), "{line} in {said}");
    }
    assert!(!said.contains(words::choice_urgent_hint()), "{said}");
    let urgent = ["--for", "review", "--written-by", "claude", "--urgent"];
    let (code, said) = text(&rig, &urgent);
    assert_eq!(code, 0, "{said}");
    assert!(said.starts_with("claude "), "{said}");
}

#[test]
fn an_answer_that_waits_for_a_job_names_the_urgent_time_of_the_first_ask() {
    let mut seats = three();
    used(&mut seats, Tool::Codex, 95.0);
    used(&mut seats, Tool::Agy, 72.0);
    for (_, account) in seats.iter_mut().filter(|(tool, _)| *tool == Tool::Agy) {
        account.jobs = 1;
    }
    let rig = rig(seats);
    let with = |since: &str| {
        let by_claude = ["--for", "review", "--written-by", "claude"];
        let args = [&by_claude[..], &["--waiting-since", since]].concat();
        (ask(&rig, &args), text(&rig, &args))
    };
    let first = NOW - 2.0 * 3_600.0;
    let since = format!("{first:.0}");
    let ((code, v), _) = with(&since);
    assert_eq!(code, 1, "{v}");
    assert_eq!(v["error"], words::choice_wait_job("review"), "{v}");
    assert!(v.get("tryAgainAt").is_none(), "{v}");
    assert_eq!(v["urgentFrom"], json!(first + 5.0 * 3_600.0), "{v}");
    assert_eq!(v["waitingSince"].to_string(), since, "{v}");
    let since = format!("{:.0}", NOW - 5.0 * 3_600.0);
    let (_, (code, said)) = with(&since);
    assert_eq!(code, 0, "{said}");
    let line = said.lines().next().unwrap();
    let to_claim = format!(" --for review --waiting-since {since}");
    assert!(
        line.ends_with(&to_claim),
        "the claim has to know it: {line}"
    );
    let urgent = ["--for", "review", "--written-by", "claude", "--urgent"];
    let (_, urgent) = text(&rig, &urgent);
    let as_urgent = line.replace(&format!("--waiting-since {since}"), "--urgent");
    assert_eq!(urgent.lines().next(), Some(as_urgent.as_str()));
    for wrong in ["soon", "", "NaN", "-5"] {
        let (_, (code, said)) = with(wrong);
        assert_eq!(code, 2, "{wrong}");
        assert!(said.contains("--waiting-since"), "{said}");
    }
}

#[test]
fn with_the_switch_off_the_waiting_time_changes_nothing() {
    let mut rig = rig(three());
    rig.deps.new_choice = false;
    for role in ["code", "review"] {
        let plain = ["--for", role];
        let with = ["--for", role, "--waiting-since", "1798000000"];
        assert_eq!(text(&rig, &plain), text(&rig, &with));
        assert_eq!(ask(&rig, &plain), ask(&rig, &with));
    }
}

#[test]
fn a_pick_in_json_carries_the_flags_of_its_line() {
    let mut rig = rig(three());
    let since = format!("{:.0}", NOW - 3_600.0);
    let waited = ["--waiting-since", since.as_str()];
    let both = ["--waiting-since", since.as_str(), "--urgent"];
    let flags = |rig: &Rig, role: &str, more: &[&str]| {
        let (code, v) = ask(rig, &[&["--for", role], more].concat());
        assert_eq!(code, 0, "{v}");
        ["role", "urgent", "waitingSince"].map(|key| v["picks"][0][key].clone())
    };
    let none = || Value::Null;
    let at = json!(NOW as i64 - 3_600);
    for (role, more, wanted) in [
        ("code", &[][..], [none(), none(), none()]),
        ("code", &["--urgent"], [none(), json!(true), none()]),
        ("Review", &waited, [json!("review"), none(), at]),
        ("image", &both, [json!("image"), json!(true), none()]),
    ] {
        assert_eq!(flags(&rig, role, more), wanted, "{role} {more:?}");
    }
    rig.deps.new_choice = false;
    let off = flags(&rig, "review", &both);
    assert_eq!(off, [none(), none(), none()]);
}

#[test]
fn a_second_reviewer_is_never_of_the_tool_that_wrote_the_code() {
    let mut seats = three();
    used(&mut seats, Tool::Codex, 95.0);
    used(&mut seats, Tool::Agy, 83.0);
    let by_claude = ["--for", "review-secrets", "--written-by", "claude"];
    let (code, v) = ask(&rig(seats), &by_claude);
    assert_eq!(code, 0, "{v}");
    let picks = v["picks"].as_array().unwrap();
    assert!(picks.iter().all(|pick| pick["tool"] != "claude"), "{v}");
    let missing = words::choice_no_second("review-secrets");
    assert!(v["notes"].to_string().contains(&missing), "{v}");
}

#[test]
fn with_every_tool_off_the_bots_get_an_empty_list() {
    let rig = rig(three());
    for key in ["delegateCodex", "delegateAgy", "delegateClaude"] {
        set(&rig, key, json!(false));
    }
    let picks = room::with_room("code", &Roles::load(None), &rig.deps);
    assert_eq!(picks, Ok(Vec::new()));
}

#[test]
fn explain_never_shows_an_email_or_a_whole_id() {
    let mut seats = three();
    let id = "0f3c9a77-1b2d-4e5f-8a90-b1c2d3e4f5a6";
    seats[1].1.id = id.into();
    seats[3].1.id = "someone@example.com".into();
    let mut rig = rig(seats);
    set(&rig, "delegateClaudeAccounts", json!(["main", id]));
    for new_choice in [true, false] {
        rig.deps.new_choice = new_choice;
        let (_, v) = ask(&rig, &["--for", "code", "--explain"]);
        let rows = v["candidates"].to_string();
        assert!(!rows.contains("example.com"), "{rows}");
        assert!(!rows.contains(id), "{rows}");
        assert_eq!(row(&v, "0f3c9a77", "opus")["accountLabel"], "s***@e***.com");
        let pick = &v["picks"][0];
        let named = [&pick["accountLabel"], &pick["reason"]].map(ToString::to_string);
        let shown = named.iter().any(|said| said.contains("example.com"));
        assert_eq!(shown, !new_choice, "{pick}");
        let (_, said) = text(&rig, &["--for", "code", "--explain"]);
        let listed = said.split("Looked at").nth(1).unwrap();
        assert!(!listed.contains("example.com"), "{listed}");
        assert!(!listed.contains(id), "{listed}");
        assert!(listed.contains("s***@e***.com"), "{listed}");
    }
}

#[test]
fn the_hint_for_urgent_shows_only_where_it_helps() {
    let mut seats = three();
    seats[0].1.week = Some(60.0);
    used(&mut seats[1..], Tool::Claude, 95.0);
    used(&mut seats, Tool::Codex, 95.0);
    used(&mut seats, Tool::Agy, 95.0);
    let hint = words::choice_urgent_hint();
    let kept = rig(seats.clone());
    let (code, said) = text(&kept, &["--for", "code"]);
    assert_eq!(code, 1, "{said}");
    assert!(said.contains(hint), "{said}");
    let (code, said) = text(&kept, &["--for", "code", "--urgent"]);
    assert_eq!(code, 0, "{said}");
    assert!(!said.contains(hint), "{said}");
    let first = said.lines().next().unwrap();
    assert_eq!(
        first,
        "claude --model opus --effort high --account auto --urgent"
    );
    seats[0].1.week = Some(95.0);
    let (code, said) = text(&rig(seats), &["--for", "code"]);
    assert_eq!(code, 1, "{said}");
    assert!(!said.contains(hint), "{said}");
}

#[test]
fn without_a_known_time_the_answer_says_so() {
    let mut seats = three();
    for (_, account) in &mut seats {
        account.held = true;
    }
    let (code, v) = ask(&rig(seats), &["--for", "code"]);
    assert_eq!(code, 1, "{v}");
    assert_eq!(v["error"], words::choice_wait_unknown("code"), "{v}");
    assert!(v.get("tryAgainAt").is_none(), "{v}");
}

fn asked_in_a_row(seats: &mut [(Tool, PoolAccount)], jobs: usize) -> (Vec<String>, Vec<String>) {
    let (mut given, mut refused) = (Vec::new(), Vec::new());
    for _ in 0..jobs {
        let (code, v) = ask(&rig(seats.to_vec()), &["--for", "code"]);
        if code != 0 {
            refused.push(v["error"].as_str().unwrap().to_string());
            continue;
        }
        let id = v["picks"][0]["account"].as_str().unwrap().to_string();
        let own = seats.iter_mut().find(|(_, own)| own.id == id).unwrap();
        own.1.jobs += 1;
        given.push(id);
    }
    (given, refused)
}

#[test]
fn eight_jobs_asked_in_a_row_all_find_room_and_each_counts_the_ones_before_it() {
    let mut seats = three();
    let (given, refused) = asked_in_a_row(&mut seats, 8);
    assert!(refused.is_empty(), "{given:?} {refused:?}");
    let on = |id: &str| given.iter().filter(|own| *own == id).count();
    assert_eq!((on("main"), on("second")), (2, 6), "{given:?}");
}

#[test]
fn only_what_the_accounts_hold_ends_the_row_of_jobs() {
    let mut seats = three();
    for (_, other) in &mut seats[2..] {
        other.off = true;
    }
    let (given, refused) = asked_in_a_row(&mut seats, 12);
    assert_eq!(given.len(), 9, "{given:?}");
    let told = words::choice_wait_job("code");
    assert!(refused.iter().all(|said| *said == told), "{refused:?}");
}

#[test]
fn a_logged_job_gives_its_readings_unless_the_person_chats_there() {
    let seen = |session: f64, chat: bool| {
        Some(PlanUse {
            account: "second".into(),
            session: Some(session),
            week: Some(3.0),
            chat,
            read_at: Some(session),
            ..PlanUse::default()
        })
    };
    let mut plain = job(1.0, "opus", true, record::End::Ok);
    plain.account = Some("second@example.com".into());
    plain.use_at_start = seen(10.0, false);
    plain.use_at_end = seen(14.0, false);
    let mut chatting = plain.clone();
    chatting.use_at_end = seen(14.0, true);
    let mut moved = plain.clone();
    moved.use_at_end = seen(14.0, false).map(|seen| PlanUse {
        account: "main".into(),
        ..seen
    });
    let mut untimed = plain.clone();
    for read in [&mut untimed.use_at_start, &mut untimed.use_at_end] {
        read.as_mut().unwrap().read_at = None;
    }
    let old = job(5.0, "opus", true, record::End::Ok);
    let rows = |job: &record::Delegation| {
        let whole = (&Keys::default(), NOW);
        log::rows_of(std::slice::from_ref(job), &Default::default(), &[], whole)
    };
    let kept = rows(&plain);
    assert_eq!(kept.jobs[0].account, "second");
    assert_eq!(kept.readings.len(), 2);
    assert_eq!(kept.readings[0].at, 10.0, "when it was read");
    assert_eq!(kept.readings[1].at, 14.0);
    assert!(!kept.jobs[0].beside_chat && rows(&chatting).jobs[0].beside_chat);
    for job in [chatting, moved, untimed, old] {
        let rows = rows(&job);
        assert_eq!((rows.jobs.len(), rows.readings.len()), (1, 0));
    }
}

#[test]
fn a_logged_image_becomes_an_image_row() {
    let mut drawn = job(1.0, "gpt-6-sol", false, record::End::Ok);
    drawn.image = true;
    drawn.model = None;
    let reviewers = ["gpt-6-sol".to_string()];
    let whole = (&Keys::default(), NOW);
    let rows = log::rows_of(&[drawn], &Default::default(), &reviewers, whole);
    let row = &rows.jobs[0];
    assert_eq!((row.role.as_str(), row.special), (IMAGE, true));
    assert_eq!((row.model.as_str(), row.maker.as_str()), ("", "codex"));
}

#[test]
fn a_job_that_still_runs_is_seen_beside_the_others() {
    let mut running = job(NOW - 600.0, "opus", true, record::End::Ok);
    (running.ended, running.outcome) = (None, None);
    running.account = Some("second".into());
    let mut unnamed = running.clone();
    (unnamed.model, unnamed.started) = (None, NOW - 30.0 * DAY);
    let whole = (&Keys::default(), NOW);
    let rows = log::rows_of(&[running, unnamed], &Default::default(), &[], whole).jobs;
    let seen: Vec<(f64, End, f64)> = rows
        .iter()
        .map(|row| (row.ended - row.began, row.end, row.part))
        .collect();
    assert_eq!(seen, [(600.0, End::Stopped, 0.0), (DAY, End::Stopped, 0.0)]);
    assert!(rows.iter().all(|row| row.account == "second"));
}

#[test]
fn a_moved_job_is_a_row_on_each_of_its_plans() {
    let seen = |account: &str, at: f64| {
        Some(PlanUse {
            account: account.into(),
            session: Some(at / 100.0),
            read_at: Some(at),
            ..PlanUse::default()
        })
    };
    let mut moved = job(1_000.0, "opus", true, record::End::Ok);
    let left = |account: &str, began: f64, ended: f64| PlanTime {
        account: account.into(),
        began,
        ended,
        start: seen(account, began),
        end: seen(account, ended),
    };
    moved.earlier_plans = vec![left("old", 100.0, 200.0), left("first", 1_000.0, 1_015.0)];
    moved.use_at_start = seen("second", 1_015.0);
    moved.use_at_end = seen("second", 1_060.0);
    let costs = [("s-1000".to_string(), 8.0)].into_iter().collect();
    let whole = (&Keys::default(), NOW);
    let rows = log::rows_of(&[moved], &costs, &[], whole);
    let on: Vec<(&str, f64, Option<f64>, End)> = rows
        .jobs
        .iter()
        .map(|row| (row.account.as_str(), row.part, row.work, row.end))
        .collect();
    assert_eq!(
        on,
        [
            ("old", 0.0, None, End::Stopped),
            ("first", 0.25, Some(2.0), End::Well),
            ("second", 0.75, Some(6.0), End::Well),
        ]
    );
    let at: Vec<f64> = rows.readings.iter().map(|one| one.at).collect();
    assert_eq!(at, [100.0, 200.0, 1_000.0, 1_015.0, 1_015.0, 1_060.0]);
}

#[test]
fn an_old_row_is_matched_to_its_account_when_that_is_certain() {
    let rig = rig(three());
    let ids = AccountIds::in_dir(&rig.root.join("daemon"));
    let key = ids.id(crate::providers::ProviderId::CLAUDE_CODE, "acc-1");
    let saved = |id: &str, email: &str| json!({"id": id, "email": email, "plan": "max"});
    let list = json!([
        saved("acc-1", "one@example.com"),
        saved("acc-2", "two@example.com"),
        saved("acc-3", "two@example.com"),
    ]);
    std::fs::write(rig.root.join("daemon/accounts.json"), list.to_string()).unwrap();
    let mut old = job(1.0, "opus", true, record::End::Ok);
    old.tool = "claude".into();
    let of = |name: &str| {
        old.account = Some(name.into());
        let whole = (&Keys::with_emails(&rig.root), NOW);
        let rows = log::rows_of(std::slice::from_ref(&old), &Default::default(), &[], whole);
        Some(rows.jobs[0].account.clone())
    };
    let seen = ["acc-1", "one@example.com", "two@example.com"].map(of);
    assert_eq!(seen, [key.clone(), key, Some(String::new())]);
}
