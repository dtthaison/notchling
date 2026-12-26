use super::agent::{AgentGroup, AgentTarget};
use super::jobs::*;
use super::lanes::Roots;
use super::testutil::TempDir;
use serde_json::{json, Value};

fn none(_: &str) -> Option<f64> {
    None
}

fn job(state: &str, extra: Value) -> Value {
    let mut v = json!({ "state": state, "sessionId": "sess-1", "name": "fix-hook", "cwd": "/Users/me/app" });
    if let (Some(base), Some(more)) = (v.as_object_mut(), extra.as_object()) {
        for (k, val) in more {
            base.insert(k.clone(), val.clone());
        }
    }
    v
}

#[test]
fn live_copy_first() {
    let old = json!({"createdAt": "2026-10-28T08:20:11.786Z", "updatedAt": "2026-11-02T08:21:06.159Z", "state": "stopped"});
    let moved = json!({"createdAt": "2026-11-02T08:21:08.279Z", "updatedAt": "2026-11-03T08:00:00.000Z", "state": "working"});
    let lane = Some("/lanes/b".to_string());
    assert_eq!(
        newest_first(&[(None, old.clone()), (lane.clone(), moved)]),
        vec![lane.clone(), None]
    );
    let woken = json!({"createdAt": "2026-10-28T08:20:11.786Z", "updatedAt": "2026-11-04T03:22:20.219Z", "state": "running"});
    let left = json!({"createdAt": "2026-11-02T08:21:08.279Z", "updatedAt": "2026-11-04T03:15:40.662Z", "state": "stopped"});
    assert_eq!(
        newest_first(&[(None, woken), (lane.clone(), left)]),
        vec![None, lane]
    );
}

#[test]
fn both_stopped_newest_update_first() {
    let a = json!({"updatedAt": "2026-11-02T08:21:06.159Z", "state": "stopped"});
    let b = json!({"updatedAt": "2026-11-04T03:15:40.662Z", "state": "stopped"});
    let lane = Some("/lanes/b".to_string());
    assert_eq!(
        newest_first(&[(None, a), (lane.clone(), b.clone())]),
        vec![lane.clone(), None]
    );
    assert_eq!(
        newest_first(&[(None, json!({})), (lane.clone(), b)]),
        vec![None, lane]
    );
}

#[test]
fn created_at_never_decides() {
    let a = json!({"createdAt": "2026-10-01T00:00:00Z", "updatedAt": "2026-11-05T00:00:00Z", "state": "working"});
    let b = json!({"createdAt": "2026-11-01T00:00:00Z", "updatedAt": "2026-11-02T00:00:00Z", "state": "working"});
    assert_eq!(
        newest_first(&[(Some("b".into()), b), (None, a)]),
        vec![None, Some("b".into())]
    );
}

#[test]
fn live_status_wins_over_state_json() {
    let live = json!({"status": "idle", "jobId": "ab12cd34"});
    let a = agent_from_job(&job("working", json!({})), "ab12cd34", Some(&live), &none);
    assert_eq!((a.group, a.label.as_str()), (AgentGroup::Completed, "Idle"));
    let busy = json!({"status": "busy"});
    let b = agent_from_job(&job("blocked", json!({})), "ab12cd34", Some(&busy), &none);
    assert_eq!(
        (b.group, b.label.as_str()),
        (AgentGroup::Working, "Working")
    );
}

#[test]
fn job_states_map_to_groups() {
    let cases = [
        ("working", AgentGroup::Working, "Working"),
        ("blocked", AgentGroup::NeedsInput, "Needs input"),
        ("running", AgentGroup::Completed, "Idle"),
        ("stopped", AgentGroup::Completed, "Stopped"),
        ("done", AgentGroup::Completed, "Done"),
        ("", AgentGroup::Completed, "Idle"),
    ];
    for (state, group, label) in cases {
        let a = agent_from_job(&job(state, json!({})), "ab", None, &none);
        assert_eq!(
            (a.group, a.label.as_str()),
            (group, label),
            "state {state:?}"
        );
    }
    let tempo = job("idle", json!({"tempo": "blocked"}));
    assert_eq!(
        agent_from_job(&tempo, "ab", None, &none).group,
        AgentGroup::NeedsInput
    );
    let active = job("idle", json!({"tempo": "active"}));
    assert_eq!(
        agent_from_job(&active, "ab", None, &none).group,
        AgentGroup::Working
    );
    let waiting = json!({"status": "waiting"});
    assert_eq!(
        agent_from_job(&job("working", json!({})), "ab", Some(&waiting), &none).group,
        AgentGroup::NeedsInput
    );
}

#[test]
fn a_new_job_waiting_for_its_first_prompt_is_idle() {
    let new = job(
        "working",
        json!({
            "tempo": "blocked",
            "needs": "send a prompt to start",
            "detail": "(idle — send a prompt to start)",
            "template": "bg",
            "firstTerminalAt": null
        }),
    );
    let idle = json!({"status": "idle", "kind": "bg"});
    for live in [Some(&idle), None] {
        let a = agent_from_job(&new, "ab12cd34", live, &none);
        assert_eq!((a.group, a.label.as_str()), (AgentGroup::Completed, "Idle"));
        assert_eq!(a.detail.as_deref(), Some("(idle — send a prompt to start)"));
        assert!(a.can_reply());
    }
    let busy = json!({"status": "busy"});
    assert_eq!(
        agent_from_job(&new, "ab12cd34", Some(&busy), &none).group,
        AgentGroup::Working
    );
    let asking = json!({"status": "waiting"});
    assert_eq!(
        agent_from_job(&new, "ab12cd34", Some(&asking), &none).group,
        AgentGroup::NeedsInput
    );
    let other = job(
        "working",
        json!({"tempo": "blocked", "needs": "Which db should the service use?"}),
    );
    assert_eq!(
        agent_from_job(&other, "ab", Some(&idle), &none).group,
        AgentGroup::NeedsInput,
        "any other need still needs you"
    );
    let stopped = job("stopped", json!({"needs": "send a prompt to start"}));
    assert_eq!(
        agent_from_job(&stopped, "ab", None, &none).label,
        "Stopped",
        "a job that is not up keeps its own state"
    );
}

#[test]
fn needs_input_shows_needs_over_detail() {
    let j = job(
        "blocked",
        json!({"needs": "answer: Which db? (a · b)", "detail": "editing"}),
    );
    let a = agent_from_job(&j, "ab", None, &none);
    assert_eq!(a.detail.as_deref(), Some("answer: Which db? (a · b)"));
    let w = job("working", json!({"needs": "x", "detail": "editing"}));
    assert_eq!(
        agent_from_job(&w, "ab", None, &none).detail.as_deref(),
        Some("editing")
    );
}

#[test]
fn a_question_closed_at_the_prompt_no_longer_needs_you() {
    let asked = |state: &str, extra: Value| {
        let mut j = job(state, extra);
        j["needs"] = json!("answer: Which db? (Postgres · SQLite)");
        j["updatedAt"] = json!("1970-01-01T00:00:05.000Z");
        j
    };
    let idle = json!({"status": "idle", "kind": "bg", "statusUpdatedAt": 10_000.0});
    for closed in [
        asked("blocked", json!({})),
        asked("working", json!({"tempo": "blocked"})),
    ] {
        let a = agent_from_job(&closed, "ab12cd34", Some(&idle), &none);
        assert_eq!((a.group, a.label.as_str()), (AgentGroup::Completed, "Idle"));
        assert!(a.at_prompt);
        assert!(a.takes_held_text());
        assert_ne!(
            a.detail.as_deref(),
            Some("answer: Which db? (Postgres · SQLite)")
        );
    }
    let waiting = json!({"status": "waiting"});
    let open = agent_from_job(&asked("blocked", json!({})), "ab", Some(&waiting), &none);
    assert_eq!(open.group, AgentGroup::NeedsInput);
    assert!(!open.at_prompt);
    assert_eq!(
        open.detail.as_deref(),
        Some("answer: Which db? (Postgres · SQLite)")
    );
    let unknown = agent_from_job(&asked("blocked", json!({})), "ab", None, &none);
    assert_eq!(
        unknown.group,
        AgentGroup::NeedsInput,
        "no live status to go by"
    );
    let text = agent_from_job(&text_ask(json!({})), "ab", Some(&idle), &none);
    assert_eq!(
        text.group,
        AgentGroup::NeedsInput,
        "a question asked in text stays"
    );
}

#[test]
fn an_idle_status_older_than_the_question_keeps_it_open() {
    let mut asked = job("blocked", json!({"updatedAt": "1970-01-01T00:00:05.000Z"}));
    asked["needs"] = json!("answer: Which db? (Postgres · SQLite)");
    let older = json!({"status": "idle", "statusUpdatedAt": 4_000.0});
    let a = agent_from_job(&asked, "ab12cd34", Some(&older), &none);
    assert_eq!(
        a.group,
        AgentGroup::NeedsInput,
        "the status lags the question"
    );
    let newer = json!({"status": "idle", "statusUpdatedAt": 6_000.0});
    let b = agent_from_job(&asked, "ab12cd34", Some(&newer), &none);
    assert_eq!((b.group, b.label.as_str()), (AgentGroup::Completed, "Idle"));
    let untimed = json!({"status": "idle"});
    let c = agent_from_job(&asked, "ab12cd34", Some(&untimed), &none);
    assert_eq!(c.group, AgentGroup::NeedsInput, "no status time");
    let mut undated = job("blocked", json!({}));
    undated["needs"] = json!("answer: Which db? (Postgres · SQLite)");
    let d = agent_from_job(&undated, "ab12cd34", Some(&newer), &none);
    assert_eq!(d.group, AgentGroup::NeedsInput, "no question time");
}

#[test]
fn since_is_the_later_of_update_and_live_status() {
    let j = job("working", json!({"updatedAt": "1970-01-01T00:00:10.000Z"}));
    assert_eq!(agent_from_job(&j, "ab", None, &none).since_ms, 10_000);
    let live = json!({"status": "busy", "statusUpdatedAt": 20_000.0});
    assert_eq!(
        agent_from_job(&j, "ab", Some(&live), &none).since_ms,
        20_000
    );
    let early = json!({"status": "busy", "statusUpdatedAt": 5_000.0});
    assert_eq!(
        agent_from_job(&j, "ab", Some(&early), &none).since_ms,
        10_000
    );
    assert_eq!(
        agent_from_job(&job("working", json!({})), "ab", None, &none).since_ms,
        0
    );
}

#[test]
fn exec_template_is_a_command_job() {
    let j = job(
        "working",
        json!({"template": "exec", "intent": "cd /p && make > run.log 2>&1"}),
    );
    let a = agent_from_job(&j, "ab", None, &none);
    assert_eq!(a.command.as_deref(), Some("cd /p && make > run.log 2>&1"));
    assert!(!a.can_reply());
    let no_intent = job("working", json!({"template": "exec"}));
    assert_eq!(
        agent_from_job(&no_intent, "ab", None, &none)
            .command
            .as_deref(),
        Some("")
    );
    assert_eq!(
        agent_from_job(&job("working", json!({})), "ab", None, &none).command,
        None
    );
}

#[test]
fn job_ids_names_and_target() {
    let a = agent_from_job(&job("working", json!({})), "ab12cd34", None, &none);
    assert_eq!(
        (a.id.as_str(), a.name.as_str(), a.project.as_str()),
        ("sess-1", "fix-hook", "app")
    );
    assert_eq!(a.target, AgentTarget::Job("ab12cd34".into()));
    assert_eq!(a.host, "Background");
    let bare = agent_from_job(&json!({"state": "working"}), "ab12cd34", None, &none);
    assert_eq!(
        (bare.id.as_str(), bare.name.as_str()),
        ("ab12cd34", "ab12cd34")
    );
}

#[test]
fn transcript_follows_the_session_into_its_worktree() {
    let start = "/h/.claude/projects/-Users-me-app/sess-1.jsonl";
    let moved = "/h/.claude/projects/-Users-me-app--claude-worktrees-music/sess-1.jsonl";
    let j = job(
        "working",
        json!({"linkScanPath": start, "worktreePath": "/Users/me/app/.claude/worktrees/music"}),
    );
    let at = |p: &str| (p == moved).then_some(5.0);
    assert_eq!(
        agent_from_job(&j, "ab", None, &at)
            .transcript_path
            .as_deref(),
        Some(moved)
    );
    assert_eq!(
        agent_from_job(&j, "ab", None, &none)
            .transcript_path
            .as_deref(),
        Some(start)
    );
}

#[test]
fn equal_modification_times_keep_the_recorded_path() {
    let start = "/h/.claude/projects/-Users-me-app/sess-1.jsonl";
    let moved = "/h/.claude/projects/-Users-me-app--claude-worktrees-music/sess-1.jsonl";
    let j = job(
        "working",
        json!({"linkScanPath": start, "worktreePath": "/Users/me/app/.claude/worktrees/music"}),
    );
    let same = |_: &str| Some(5.0);
    let found = agent_from_job(&j, "ab", None, &same).transcript_path;
    assert_eq!(found.as_deref(), Some(start), "not {moved}");
}

#[test]
fn resume_session_id_is_read() {
    let j = job("working", json!({"resumeSessionId": "old-conv"}));
    let a = agent_from_job(&j, "ab", None, &none);
    assert_eq!(a.resume_session_id.as_deref(), Some("old-conv"));
}

#[test]
fn sdk_cli_sessions_are_headless() {
    let s = json!({"sessionId": "s", "pid": 4242, "status": "busy", "cwd": "/w/app", "entrypoint": "sdk-cli"});
    let host = |_: u32| Some("iTerm".to_string());
    let a = agent_from_session(&s, &host).expect("session");
    assert!(a.headless);
    assert_eq!(a.host, "claude -p");
    assert_eq!(a.target, AgentTarget::Process(4242));
    assert_eq!(
        (a.group, a.label.as_str()),
        (AgentGroup::Working, "Working")
    );
    let tty = json!({"sessionId": "s", "pid": 7, "status": "waiting", "cwd": "/w/app"});
    let b = agent_from_session(&tty, &host).expect("session");
    assert!(!b.headless);
    assert_eq!(
        (b.host.as_str(), b.group, b.name.as_str()),
        ("iTerm", AgentGroup::NeedsInput, "app")
    );
    assert_eq!(agent_from_session(&json!({"pid": 7}), &host), None);
    assert_eq!(agent_from_session(&json!({"sessionId": "s"}), &host), None);
    let fallback = agent_from_session(&tty, &|_| None).expect("session");
    assert_eq!(fallback.host, "Terminal");
}

#[test]
fn reads_jobs_and_live_sessions_from_a_folder() {
    let tmp = TempDir::new("jobs");
    tmp.write("c/jobs/aa11bb22/state.json", r#"{"state":"working"}"#);
    tmp.write("c/jobs/cc33dd44/state.json", "{ broken");
    tmp.write("c/jobs/ee55ff66/other.txt", "x");
    tmp.write("c/sessions/100.json", r#"{"sessionId":"s1","pid":100}"#);
    tmp.write("c/sessions/200.json", r#"{"sessionId":"s2","pid":200}"#);
    tmp.write("c/sessions/notes.txt", "nope");
    let jobs = read_jobs(&tmp.path("c"));
    assert_eq!(jobs.keys().collect::<Vec<_>>(), vec!["aa11bb22"]);
    let sessions = read_sessions(&tmp.path("c"), &|pid| pid == 100);
    assert_eq!(sessions.len(), 1);
    assert!(read_jobs(&tmp.path("missing")).is_empty());
}

#[cfg(unix)]
#[test]
fn finds_the_current_lane_of_a_moved_job() {
    let tmp = TempDir::new("jobdirs");
    let lane = tmp.path("lanes/b");
    tmp.write(
        "data/lanes.json",
        &format!(
            r#"[{{"name":"b","path":"{}","accountID":"a","email":"e"}}]"#,
            lane.display()
        ),
    );
    tmp.write(
        "home/.claude/jobs/ab12cd34/state.json",
        r#"{"state":"stopped","updatedAt":"2026-11-02T08:21:06.159Z"}"#,
    );
    tmp.write(
        "lanes/b/jobs/ab12cd34/state.json",
        r#"{"state":"working","updatedAt":"2026-11-03T08:00:00.000Z"}"#,
    );
    let roots = Roots::new(&tmp.path("home"), &tmp.path("data"));
    let dirs = job_dirs(&roots, "ab12cd34");
    assert_eq!(dirs, vec![Some(lane.display().to_string()), None]);
    assert_eq!(
        config_dir_for_job(&roots, "ab12cd34"),
        Some(lane.display().to_string())
    );
    assert_eq!(config_dir_for_job(&roots, "ffffffff"), None);
}

#[test]
fn launch_flags_drop_resume_and_background() {
    let j = json!({"respawnFlags": ["--name", "x", "--resume", "abc", "--bg", "-r", "def", "--model", "opus", "--background"]});
    assert_eq!(
        launch_flags(&j, "x"),
        vec!["--name", "x", "--model", "opus"]
    );
    assert_eq!(
        launch_flags(&json!({}), "fix-hook"),
        vec!["--name", "fix-hook"]
    );
}

#[test]
fn launch_flags_keep_the_chrome_choice() {
    let j = json!({"respawnFlags": ["--name", "x", "--chrome", "--model", "opus", "--bg"]});
    assert_eq!(
        launch_flags(&j, "x"),
        vec!["--name", "x", "--chrome", "--model", "opus"]
    );
    let off = json!({"respawnFlags": ["--no-chrome", "--resume", "abc"]});
    assert_eq!(launch_flags(&off, "x"), vec!["--no-chrome"]);
}

#[test]
fn resume_flags_only_when_no_job_to_continue() {
    let flags = vec!["--name".to_string(), "x".to_string()];
    assert_eq!(
        resume_arguments("conv", false, &flags),
        vec!["--name", "x", "--bg", "--resume", "conv"]
    );
    assert_eq!(
        resume_arguments("conv", true, &flags),
        vec!["--bg", "--resume", "conv"]
    );
}

#[test]
fn job_worktree_path_reaches_agent() {
    let j = job(
        "working",
        json!({"worktreePath": "/Users/me/app/.claude/worktrees/music"}),
    );
    let a = agent_from_job(&j, "ab", None, &none);
    assert_eq!(
        a.worktree_path.as_deref(),
        Some("/Users/me/app/.claude/worktrees/music")
    );
    assert_eq!(a.cwd, "/Users/me/app");
}

#[test]
fn empty_worktree_path_is_none() {
    let j = job("working", json!({"worktreePath": ""}));
    assert_eq!(agent_from_job(&j, "ab", None, &none).worktree_path, None);
    let bare = job("working", json!({}));
    assert_eq!(agent_from_job(&bare, "ab", None, &none).worktree_path, None);
}

#[test]
fn a_busy_status_older_than_the_turn_end_is_stale() {
    let live = json!({"status": "busy", "statusUpdatedAt": 1_000.0});
    let done = job(
        "done",
        json!({"tempo": "idle", "updatedAt": "1970-01-01T00:05:01.000Z"}),
    );
    let a = agent_from_job(&done, "ab12cd34", Some(&live), &none);
    assert_eq!((a.group, a.label.as_str()), (AgentGroup::Completed, "Done"));
    assert!(a.takes_held_text());
    let blocked = job("blocked", json!({"updatedAt": "1970-01-01T00:05:01.000Z"}));
    let b = agent_from_job(&blocked, "ab12cd34", Some(&live), &none);
    assert_eq!(b.group, AgentGroup::NeedsInput);
}

#[test]
fn a_busy_status_newer_than_the_job_still_wins() {
    let newer = json!({"status": "busy", "statusUpdatedAt": 301_000.0});
    let done = job(
        "done",
        json!({"tempo": "idle", "updatedAt": "1970-01-01T00:00:10.000Z"}),
    );
    assert_eq!(
        agent_from_job(&done, "ab", Some(&newer), &none).group,
        AgentGroup::Working
    );
    let older = json!({"status": "busy", "statusUpdatedAt": 1_000.0});
    let working = job("working", json!({"updatedAt": "1970-01-01T00:05:01.000Z"}));
    assert_eq!(
        agent_from_job(&working, "ab", Some(&older), &none).group,
        AgentGroup::Working
    );
    let busy = json!({"status": "busy"});
    let bare = job("done", json!({"updatedAt": "1970-01-01T00:05:01.000Z"}));
    assert_eq!(
        agent_from_job(&bare, "ab", Some(&busy), &none).group,
        AgentGroup::Working
    );
    let recent = json!({"status": "busy", "statusUpdatedAt": 2_000.0});
    let just_done = job(
        "done",
        json!({"tempo": "idle", "updatedAt": "1970-01-01T00:05:01.000Z"}),
    );
    assert_eq!(
        agent_from_job(&just_done, "ab", Some(&recent), &none).group,
        AgentGroup::Working
    );
    let tasks = job(
        "done",
        json!({"tempo": "idle", "updatedAt": "1970-01-01T00:05:01.000Z", "inFlight": {"tasks": 2}}),
    );
    let a = agent_from_job(&tasks, "ab", Some(&older), &none);
    assert_eq!(a.group, AgentGroup::Working);
    assert!(a.at_prompt);
    let active = job(
        "done",
        json!({"tempo": "active", "updatedAt": "1970-01-01T00:05:01.000Z"}),
    );
    assert_eq!(
        agent_from_job(&active, "ab", Some(&older), &none).group,
        AgentGroup::Working
    );
    let idle_tempo = job(
        "working",
        json!({"tempo": "idle", "updatedAt": "1970-01-01T00:05:01.000Z"}),
    );
    let b = agent_from_job(&idle_tempo, "ab", Some(&older), &none);
    assert_eq!(b.group, AgentGroup::Working);
    assert!(!b.at_prompt);
}

#[test]
fn an_idle_job_carries_the_suggested_reply_from_its_state_file() {
    let tmp = TempDir::new("suggest");
    tmp.write(
        "c/jobs/aa11bb22/state.json",
        r#"{"state":"running","sessionId":"s1","suggestedReply":"  send me the steps  "}"#,
    );
    let jobs = read_jobs(&tmp.path("c"));
    let live = json!({"status": "idle"});
    let a = agent_from_job(&jobs["aa11bb22"], "aa11bb22", Some(&live), &none);
    assert_eq!(a.group, AgentGroup::Completed);
    assert_eq!(a.suggested_reply.as_deref(), Some("send me the steps"));
}

#[test]
fn no_suggestion_while_a_turn_runs_or_when_the_job_has_none() {
    let with = json!({"suggestedReply": "next step"});
    let busy = json!({"status": "busy"});
    let a = agent_from_job(
        &job("working", with.clone()),
        "ab12cd34",
        Some(&busy),
        &none,
    );
    assert_eq!(a.suggested_reply, None);
    let running = agent_from_job(&job("running", with), "ab12cd34", Some(&busy), &none);
    assert_eq!(running.suggested_reply, None);
    let idle = json!({"status": "idle"});
    let none_set = agent_from_job(&job("running", json!({})), "ab12cd34", Some(&idle), &none);
    assert_eq!(none_set.suggested_reply, None);
    let blank = job("running", json!({"suggestedReply": "   "}));
    let b = agent_from_job(&blank, "ab12cd34", Some(&idle), &none);
    assert_eq!(b.suggested_reply, None);
}

#[test]
fn the_suggestion_reaches_the_sessions_json_as_suggested_reply() {
    let idle = json!({"status": "idle"});
    let with = job("running", json!({"suggestedReply": "next step"}));
    let a = agent_from_job(&with, "ab12cd34", Some(&idle), &none);
    assert_eq!(
        serde_json::to_value(&a).unwrap()["suggestedReply"],
        "next step"
    );
    let b = agent_from_job(&job("running", json!({})), "ab12cd34", Some(&idle), &none);
    assert_eq!(
        serde_json::to_value(&b).unwrap()["suggestedReply"],
        Value::Null
    );
}

#[test]
fn an_ended_job_never_carries_a_suggestion() {
    let with = json!({"suggestedReply": "next step"});
    for state in ["done", "failed", "stopped", "error", "exited"] {
        let a = agent_from_job(&job(state, with.clone()), "ab12cd34", None, &none);
        assert_eq!(a.suggested_reply, None, "{state}");
        let idle = json!({"status": "idle"});
        let b = agent_from_job(&job(state, with.clone()), "ab12cd34", Some(&idle), &none);
        assert_eq!(b.suggested_reply, None, "{state} with a stale idle status");
    }
    let idle = json!({"status": "idle"});
    let ok = agent_from_job(&job("running", with), "ab12cd34", Some(&idle), &none);
    assert_eq!(ok.suggested_reply.as_deref(), Some("next step"));
}

fn text_ask(extra: Value) -> Value {
    let mut base = json!({
        "tempo": "blocked",
        "needs": "Which database should the service use?",
        "suggestedReply": "use SQLite",
    });
    for (k, v) in extra.as_object().cloned().unwrap_or_default() {
        base[k] = v;
    }
    job("blocked", base)
}

#[test]
fn a_blocked_job_that_asked_in_text_keeps_its_suggestion_while_idle() {
    let idle = json!({"status": "idle"});
    let a = agent_from_job(&text_ask(json!({})), "ab12cd34", Some(&idle), &none);
    assert_eq!(a.group, AgentGroup::NeedsInput);
    assert_eq!(a.suggested_reply.as_deref(), Some("use SQLite"));
    let no_live = agent_from_job(&text_ask(json!({})), "ab12cd34", None, &none);
    assert_eq!(no_live.suggested_reply.as_deref(), Some("use SQLite"));
}

#[test]
fn a_copy_cut_short_is_not_a_job() {
    let tmp = TempDir::new("jobs-part");
    let record = job("stopped", json!({})).to_string();
    tmp.write("c/jobs/.5e55a0de.part/state.json", &record);
    tmp.write("c/jobs/5e55a0de/state.json", &record);
    let jobs = read_jobs(&tmp.path("c"));
    assert_eq!(jobs.keys().collect::<Vec<_>>(), ["5e55a0de"]);
}

#[test]
fn a_waiting_dialog_or_a_running_turn_never_offers_the_suggestion() {
    let waiting = json!({"status": "waiting"});
    let a = agent_from_job(&text_ask(json!({})), "ab12cd34", Some(&waiting), &none);
    assert_eq!(a.suggested_reply, None);
    let attach = text_ask(json!({"needs": "Trust this folder? — attach to respond"}));
    let idle = json!({"status": "idle"});
    let b = agent_from_job(&attach, "ab12cd34", Some(&idle), &none);
    assert!(b.blocker.is_some());
    assert_eq!(b.suggested_reply, None);
    let busy = json!({"status": "busy"});
    let c = agent_from_job(&text_ask(json!({})), "ab12cd34", Some(&busy), &none);
    assert_eq!(c.suggested_reply, None);
    let working = job(
        "working",
        json!({"tempo": "active", "suggestedReply": "use SQLite"}),
    );
    let d = agent_from_job(&working, "ab12cd34", None, &none);
    assert_eq!(d.suggested_reply, None);
}
