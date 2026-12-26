use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::delegate::options::{Options, Tool as DelegateTool};
use crate::sessions::testutil::TempDir;

fn job(
    tool: DelegateTool,
    parent: &str,
    session: Option<&str>,
    started: f64,
    pid: u32,
) -> Delegation {
    let options = Options {
        tool,
        prompt: "Review the diff\nthen say so".into(),
        model: Some("gpt-5.5".into()),
        effort: Some("high".into()),
        folder: "/work".into(),
        out: None,
        write: false,
        session: None,
        timeout: Duration::from_secs(30),
        commands: Vec::new(),
        map: false,
    };
    let mut d = Delegation::new(parent, "/work", &options, started, pid);
    d.session = session.map(str::to_owned);
    d
}

fn finished(mut d: Delegation, end: End) -> Delegation {
    d.ended = Some(d.started + 5.0);
    d.outcome = Some(end);
    d
}

fn roots(dir: &TempDir) -> Roots {
    Roots {
        codex_sessions: dir.path("codex/sessions"),
        antigravity: dir.path("agy"),
        claude_projects: vec![
            ClaudeProjects::new(dir.path("main/projects"), None),
            ClaudeProjects::new(dir.path("lane/projects"), Some("work@example.com")),
        ],
        ..Roots::default()
    }
}

fn parent(id: &str) -> SessionRef {
    SessionRef {
        id: id.into(),
        tool: Tool::Claude,
        transcript: None,
        name: String::new(),
        finished: Arc::default(),
        session: id.into(),
    }
}

fn alive(_: u32) -> bool {
    true
}

fn dead(_: u32) -> bool {
    false
}

#[test]
fn only_the_jobs_a_session_handed_over_are_its_subagents() {
    let dir = TempDir::new("jobs-parent");
    let records = vec![
        job(DelegateTool::Codex, "mine", Some("c1"), 100.0, 1),
        job(DelegateTool::Agy, "other", Some("a1"), 110.0, 2),
        job(DelegateTool::Agy, "mine", Some("a2"), 120.0, 3),
    ];
    let list = subagents(
        &Jobs::of(&records),
        &parent("mine"),
        &roots(&dir),
        130.0,
        &alive,
    );
    let seen: Vec<_> = list.iter().map(|a| (a.origin, a.started)).collect();
    assert_eq!(
        seen,
        [
            (Origin::delegated(Tool::Codex), 100.0),
            (Origin::delegated(Tool::Antigravity), 120.0)
        ]
    );
    assert!(list
        .iter()
        .all(|a| a.id.starts_with("job:") && a.parent == "mine"));
    assert!(subagents(
        &Jobs::of(&records),
        &parent("nobody"),
        &roots(&dir),
        130.0,
        &alive
    )
    .is_empty());
}

#[test]
fn a_job_and_its_followups_are_one_subagent_with_the_first_description_and_the_latest_status() {
    let dir = TempDir::new("jobs-chain");
    let mut first = finished(
        job(DelegateTool::Codex, "mine", Some("c1"), 100.0, 1),
        End::Ok,
    );
    first.description = "The first job".into();
    let mut again = finished(
        job(DelegateTool::Codex, "mine", Some("c2"), 120.0, 2),
        End::Failed,
    );
    again.description = "Fix the test".into();
    again.followup_of = Some("c1".into());
    let other = job(DelegateTool::Agy, "mine", Some("a1"), 125.0, 3);
    let records = vec![first, again, other];
    let list = subagents(
        &Jobs::of(&records),
        &parent("mine"),
        &roots(&dir),
        130.0,
        &alive,
    );
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].description, "The first job");
    assert_eq!(list[0].started, 100.0);
    assert_eq!(list[0].status, Status::Failed);
    assert_eq!(list[1].origin, Origin::delegated(Tool::Antigravity));
}

#[cfg(unix)]
#[test]
fn a_job_reads_as_a_subagent_with_the_tools_name_model_and_status() {
    let dir = TempDir::new("jobs-row");
    let rollout = dir.write(
        "codex/sessions/2026/11/12/rollout-2026-11-12T09-00-00-c1.jsonl",
        "{}\n",
    );
    let at = |d: &Delegation| subagent(d, &parent("m"), &roots(&dir), 130.0, &alive);
    let running = at(&job(DelegateTool::Codex, "m", Some("c1"), 100.0, 1));
    assert_eq!(running.status, Status::Running);
    assert_eq!(running.agent_type, "Codex");
    assert_eq!(running.description, "Review the diff");
    assert_eq!(running.model.as_deref(), Some("gpt-5.5"));
    assert_eq!(running.path, rollout.to_string_lossy());
    assert_eq!(running.origin, Origin::delegated(Tool::Codex));
    let done = finished(job(DelegateTool::Codex, "m", Some("c1"), 100.0, 1), End::Ok);
    assert_eq!(at(&done).status, Status::Completed);
    let failed = finished(job(DelegateTool::Codex, "m", None, 100.0, 1), End::Failed);
    assert_eq!(at(&failed).status, Status::Failed);
    assert_eq!(at(&failed).path, "", "no session yet, no transcript yet");
    let stopped = finished(job(DelegateTool::Codex, "m", None, 100.0, 1), End::Stopped);
    assert_eq!(at(&stopped).status, Status::Stopped);
}

#[test]
fn a_job_done_with_checks_left_reads_as_needs_checks_and_a_crash_as_failed() {
    let dir = TempDir::new("jobs-needs-checks");
    let at = |d: &Delegation| subagent(d, &parent("m"), &roots(&dir), 130.0, &alive);
    let mut left = finished(job(DelegateTool::Claude, "m", None, 100.0, 1), End::Ok);
    left.needs_checks = true;
    assert_eq!(at(&left).status, Status::NeedsChecks);
    let text = serde_json::to_string(&left).unwrap();
    assert!(text.contains("\"needsChecks\":true"));
    let back: Delegation = serde_json::from_str(&text).unwrap();
    assert!(back.needs_checks);
    let plain = finished(job(DelegateTool::Claude, "m", None, 100.0, 1), End::Ok);
    assert!(!serde_json::to_string(&plain)
        .unwrap()
        .contains("needsChecks"));
    let crashed = finished(job(DelegateTool::Claude, "m", None, 100.0, 1), End::Failed);
    assert_eq!(at(&crashed).status, Status::Failed);
}

#[test]
fn a_job_whose_command_died_without_saying_so_is_not_running() {
    let dir = TempDir::new("jobs-dead");
    let orphan = subagent(
        &job(DelegateTool::Agy, "m", Some("a1"), 100.0, 9),
        &parent("m"),
        &roots(&dir),
        130.0,
        &dead,
    );
    assert_eq!(orphan.status, Status::Stopped);
}

#[cfg(unix)]
#[test]
fn an_antigravity_job_reads_its_log_once_it_exists() {
    let dir = TempDir::new("jobs-agy");
    let record = job(DelegateTool::Agy, "m", Some("a1"), 100.0, 1);
    let at = || subagent(&record, &parent("m"), &roots(&dir), 130.0, &alive);
    assert_eq!(at().path, "");
    let log = dir.write("agy/brain/a1/.system_generated/logs/transcript.jsonl", "");
    assert_eq!(at().path, log.to_string_lossy());
    assert_eq!(at().agent_type, "Antigravity CLI");
}

#[cfg(unix)]
#[test]
fn a_claude_job_reads_its_transcript_from_any_config_folder() {
    let dir = TempDir::new("jobs-claude");
    let record = job(DelegateTool::Claude, "m", Some("s1"), 100.0, 1);
    let at = |d: &Delegation| subagent(d, &parent("m"), &roots(&dir), 130.0, &alive);
    let transcript = dir.write("lane/projects/-work/s1.jsonl", "{}\n");
    let row = at(&record);
    assert_eq!(row.origin, Origin::delegated(Tool::Claude));
    assert_eq!(row.agent_type, "Claude Code");
    assert_eq!(row.path, transcript.to_string_lossy());
    assert_eq!(row.status, Status::Running);
    let done = finished(record, End::Ok);
    assert_eq!(at(&done).status, Status::Completed);
    assert_eq!(at(&done).path, transcript.to_string_lossy());
}

#[test]
fn a_claude_job_is_titled_with_its_account_unless_it_has_none() {
    let dir = TempDir::new("jobs-claude-title");
    let at = |d: &Delegation| subagent(d, &parent("m"), &roots(&dir), 130.0, &alive);
    let mut record = job(DelegateTool::Claude, "m", None, 100.0, 1);
    assert_eq!(at(&record).agent_type, "Claude Code");
    record.account = Some(String::new());
    assert_eq!(at(&record).agent_type, "Claude Code");
    record.account = Some("work@example.com".into());
    assert_eq!(at(&record).agent_type, "Claude Code · work@example.com");
    record.account = Some("acct-1".into());
    record.account_label = Some("w***@e***.com".into());
    assert_eq!(at(&record).agent_type, "Claude Code · w***@e***.com");
}

#[cfg(unix)]
#[test]
fn a_claude_job_prefers_the_folder_of_its_own_account() {
    let dir = TempDir::new("jobs-claude-prefer");
    let main = dir.write("main/projects/-work/s2.jsonl", "{}\n");
    let lane = dir.write("lane/projects/-work/s2.jsonl", "{}\n");
    let at = |d: &Delegation| subagent(d, &parent("m"), &roots(&dir), 130.0, &alive);
    let mut record = job(DelegateTool::Claude, "m", Some("s2"), 100.0, 1);
    assert_eq!(at(&record).path, main.to_string_lossy());
    record.account = Some("Work@Example.com".into());
    assert_eq!(at(&record).path, lane.to_string_lossy());
    record.account = Some("other@example.com".into());
    assert_eq!(at(&record).path, main.to_string_lossy());
}

#[cfg(unix)]
#[test]
fn a_projects_folder_linked_from_two_config_folders_counts_once() {
    let dir = TempDir::new("jobs-claude-distinct");
    dir.write("main/projects/-work/s3.jsonl", "{}\n");
    std::fs::create_dir_all(dir.path("lane")).expect("mkdir");
    std::os::unix::fs::symlink(dir.path("main/projects"), dir.path("lane/projects"))
        .expect("symlink");
    let list = ClaudeProjects::distinct(vec![
        ClaudeProjects::new(dir.path("main/projects"), None),
        ClaudeProjects::new(dir.path("lane/projects"), Some("work@example.com")),
        ClaudeProjects::new(dir.path("gone/projects"), None),
    ]);
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].dir, dir.path("main/projects"));
    assert!(list[0].is_for("WORK@example.com"));
}

#[cfg(unix)]
#[test]
fn a_transcript_search_is_cached_and_a_miss_waits_before_trying_again() {
    let dir = TempDir::new("jobs-claude-cache");
    let projects = dir.path("p");
    let cache = std::sync::Mutex::new(TranscriptCache::default());
    assert_eq!(lookup(&cache, &projects, "s", "/work", 100.0), None);
    let file = dir.write("p/-work/s.jsonl", "{}\n");
    let text = file.to_string_lossy().into_owned();
    assert_eq!(lookup(&cache, &projects, "s", "/work", 110.0), None);
    assert_eq!(
        lookup(&cache, &projects, "s", "/work", 131.0),
        Some(text.clone())
    );
    assert_eq!(lookup(&cache, &projects, "s", "/work", 132.0), Some(text));
    std::fs::remove_file(&file).expect("remove");
    assert_eq!(lookup(&cache, &projects, "s", "/work", 133.0), None);
    dir.write("p/-work/s.jsonl", "{}\n");
    assert_eq!(lookup(&cache, &projects, "s", "/work", 140.0), None);
}

#[test]
fn a_missing_rollout_of_an_ended_job_waits_before_the_folders_are_read_again() {
    let dir = TempDir::new("jobs-codex-miss");
    let sessions = dir.path("codex/sessions");
    let cache = std::sync::Mutex::new(TranscriptCache::default());
    let at = |over: bool, now: f64| codex_rollout(&cache, ("c7", over), &sessions, now);
    let (running, over) = (false, true);
    assert_eq!(at(over, 110.0), None);
    let file = dir.write(
        "codex/sessions/2026/11/12/rollout-2026-11-12T09-00-00-c7.jsonl",
        "{}\n",
    );
    let text = file.to_string_lossy().into_owned();
    assert_eq!(at(over, 120.0), None);
    assert_eq!(at(running, 120.0), Some(text.clone()));
    assert_eq!(at(over, 141.0), Some(text));
}

#[test]
fn a_codex_job_whose_process_is_gone_counts_as_over_for_its_missing_file() {
    let dir = TempDir::new("jobs-codex-gone");
    let record = job(DelegateTool::Codex, "m", Some("c8-gone"), 100.0, 1);
    let at = |now: f64, alive: bool| {
        subagent(&record, &parent("m"), &roots(&dir), now, &move |_| alive).path
    };
    assert_eq!(at(110.0, false), "");
    let file = dir.write(
        "codex/sessions/2026/11/12/rollout-2026-11-12T09-00-00-c8-gone.jsonl",
        "{}\n",
    );
    assert_eq!(at(120.0, false), "", "looked for half a minute ago at most");
    assert_eq!(at(120.0, true), file.to_string_lossy(), "a running one is");
}

#[test]
fn a_claude_job_without_a_transcript_still_has_a_row() {
    let dir = TempDir::new("jobs-claude-none");
    let at = |d: &Delegation| subagent(d, &parent("m"), &roots(&dir), 130.0, &alive);
    let waiting = at(&job(DelegateTool::Claude, "m", Some("s1"), 100.0, 1));
    assert_eq!(waiting.path, "");
    assert_eq!(waiting.origin, Origin::delegated(Tool::Claude));
    assert_eq!(waiting.status, Status::Running);
    let unnamed = at(&job(DelegateTool::Claude, "m", None, 100.0, 1));
    assert_eq!(unnamed.path, "");
}

#[test]
fn the_job_keeps_its_id_when_its_session_gets_one() {
    let dir = TempDir::new("jobs-id");
    let at = |d: &Delegation| subagent(d, &parent("m"), &roots(&dir), 101.0, &alive);
    let before = at(&job(DelegateTool::Codex, "m", None, 100.0, 5));
    let after = at(&job(DelegateTool::Codex, "m", Some("c9"), 100.0, 5));
    assert_eq!(before.id, after.id);
}

#[test]
fn jobs_of_several_parents_come_once_and_in_the_order_of_the_list() {
    let mut resumed = job(DelegateTool::Codex, "before", Some("c1"), 400.0, 4);
    resumed.followup_of = Some("c1".into());
    let records = [
        job(DelegateTool::Codex, "before", Some("c1"), 100.0, 1),
        job(DelegateTool::Agy, "other", Some("a1"), 200.0, 2),
        job(DelegateTool::Claude, "mine", Some("s1"), 300.0, 3),
        resumed,
        job(DelegateTool::Codex, "before", Some("c2"), 500.0, 5),
    ];
    let jobs = Jobs::of(&records);
    let found = |parents: &[&str]| -> Vec<(f64, u32)> {
        let parents: Vec<String> = parents.iter().map(|p| (*p).to_owned()).collect();
        let jobs = jobs.under(&parents);
        jobs.iter().map(|d| (d.started, d.followups)).collect()
    };
    let both = [(100.0, 1), (300.0, 0), (500.0, 0)];
    assert_eq!(found(&["mine", "before", "mine"]), both);
    assert_eq!(found(&["other"]), [(200.0, 0)]);
    assert!(found(&["nobody"]).is_empty());
    assert!(
        std::ptr::eq(jobs.under(&["mine".into()])[0], &records[2]),
        "a job without a follow-up isn't copied"
    );
}

#[test]
fn a_session_is_matched_by_its_transcripts_id_and_by_those_its_clears_ended() {
    let dir = TempDir::new("jobs-clear");
    let named = |a: &str| format!(r#"{{"type":"agent-name","agentName":"{a}"}}"#) + "\n";
    dir.write("p/old-id.jsonl", &named("worker"));
    std::thread::sleep(Duration::from_millis(50));
    let new = dir.write(
        "p/new-id.jsonl",
        &(r#"{"type":"system","agentName":"worker","content":"SessionStart:clear"}"#.to_owned()
            + "\n"),
    );
    let ids = parent_ids(&new.to_string_lossy(), "worker");
    assert_eq!(ids, ["new-id", "old-id"]);
    let mut top = parent("new-id");
    top.transcript = Some(new);
    top.name = "worker".into();
    assert_eq!(parents_of(&top), ids);
    let records = vec![
        job(DelegateTool::Codex, "old-id", Some("c1"), 100.0, 1),
        job(DelegateTool::Codex, "new-id", Some("c2"), 200.0, 2),
        job(DelegateTool::Codex, "unrelated", Some("c3"), 150.0, 3),
    ];
    assert_eq!(
        subagents(&Jobs::of(&records), &top, &roots(&dir), 300.0, &alive).len(),
        2
    );
}

#[test]
fn the_sessions_of_jobs_are_hidden_and_records_come_from_the_folder() {
    let dir = TempDir::new("jobs-hidden");
    let records = vec![
        job(DelegateTool::Codex, "m", Some("c1"), 1.0, 1),
        job(DelegateTool::Agy, "m", Some("a1"), 2.0, 2),
        job(DelegateTool::Codex, "m", None, 3.0, 3),
    ];
    let hidden = hidden(&records);
    assert!(hidden.contains("codex:c1") && hidden.contains("agy:a1"));
    assert_eq!(hidden.len(), 2);
    assert!(read(dir.root()).is_empty());
    record::write(&folder(dir.root()), &records[0]).unwrap();
    assert_eq!(read(dir.root()).len(), 1);
}

#[test]
fn a_job_stays_hidden_after_its_record_is_pruned() {
    let dir = TempDir::new("jobs-pruned");
    let mut old = job(DelegateTool::Codex, "m", Some("c1"), 1.0, 1);
    old.ended = Some(2.0);
    record::write(&folder(dir.root()), &old).unwrap();
    record::write(
        &folder(dir.root()),
        &job(
            DelegateTool::Agy,
            "m",
            Some("a1"),
            3.0 * record::KEEP_SECS,
            2,
        ),
    )
    .unwrap();
    record::prune(&folder(dir.root()), 3.0 * record::KEEP_SECS, &|_| true);
    assert_eq!(record::read_all(&folder(dir.root())).len(), 1);
    let hidden = hidden_in(dir.root());
    assert!(hidden.contains("codex:c1") && hidden.contains("agy:a1"));
    assert_eq!(hidden.len(), 2);
}

#[cfg(unix)]
#[test]
fn a_claude_job_never_shows_another_accounts_copy_of_its_session() {
    let dir = TempDir::new("jobs-claude-own-only");
    dir.write("main/projects/-work/s4.jsonl", "{}\n");
    let mut record = job(DelegateTool::Claude, "m", Some("s4"), 100.0, 1);
    record.account = Some("work@example.com".into());
    let row = subagent(&record, &parent("m"), &roots(&dir), 130.0, &alive);
    assert_eq!(row.path, "");
}

#[cfg(unix)]
#[test]
fn a_cached_transcript_belongs_to_the_folder_it_was_looked_up_for() {
    let dir = TempDir::new("jobs-claude-cache-cwd");
    let projects = dir.path("p");
    let a = dir.write("p/-work-a/s.jsonl", "{}\n");
    let b = dir.write("p/-work-b/s.jsonl", "{}\n");
    let cache = std::sync::Mutex::new(TranscriptCache::default());
    assert_eq!(
        lookup(&cache, &projects, "s", "/work/a", 100.0),
        Some(a.to_string_lossy().into_owned())
    );
    assert_eq!(
        lookup(&cache, &projects, "s", "/work/b", 101.0),
        Some(b.to_string_lossy().into_owned())
    );
}

#[test]
fn a_job_an_agent_started_shows_the_user_the_address_and_opens_in_its_lane() {
    use crate::accounts::ids::AccountIds;
    let dir = TempDir::new("jobs-address");
    let data = dir.path("data");
    let ids = AccountIds::in_dir(&data.join("daemon"));
    let id = ids.id(crate::providers::ProviderId::CLAUDE_CODE, "acc-work");
    dir.write("main/projects/-work/s1.jsonl", "{}\n");
    dir.write("lane/projects/-work/s1.jsonl", "{}\n");
    let mut saved = finished(job(DelegateTool::Claude, "p", Some("s1"), 1.0, 1), End::Ok);
    saved.account = id.clone();
    saved.account_label = Some("w***@e***.com".into());
    std::fs::create_dir_all(folder(&data)).unwrap();
    record::write(&folder(&data), &saved).unwrap();
    let row = |records: &[Delegation]| {
        subagent(&records[0], &parent("p"), &roots(&dir), 10.0, &|_| false)
    };
    let masked = read(&data);
    assert_eq!(masked[0].account, id);
    assert_eq!(
        row(&masked).agent_type,
        crate::words::chat::delegated_claude("w***@e***.com")
    );
    dir.write(
        "data/daemon/accounts.json",
        r#"[{"id":"acc-home","email":"home@example.com","plan":"max"},{"id":"acc-work","email":"work@example.com","plan":"max"}]"#,
    );
    saved.model = Some("another-model".into());
    record::write(&folder(&data), &saved).unwrap();
    let shown = read(&data);
    assert_eq!(shown[0].account.as_deref(), Some("work@example.com"));
    let row = row(&shown);
    assert_eq!(
        row.agent_type,
        crate::words::chat::delegated_claude("work@example.com")
    );
    let lane = dir.path("lane").join("projects");
    assert!(
        std::path::Path::new(&row.path).starts_with(lane),
        "{}",
        row.path
    );
    assert!(Arc::ptr_eq(&shown, &read(&data)));
    assert_eq!(record::read_all(&folder(&data))[0].account, id);
}

#[test]
fn an_unknown_account_id_does_not_read_the_list_again_at_each_call() {
    use crate::accounts::ids::AccountIds;
    let dir = TempDir::new("jobs-address-unknown");
    let data = dir.path("data");
    let ids = AccountIds::in_dir(&data.join("daemon"));
    let id = ids.id(crate::providers::ProviderId::CLAUDE_CODE, "acc-late");
    let mut saved = finished(job(DelegateTool::Claude, "p", Some("s1"), 1.0, 1), End::Ok);
    saved.account = id.clone();
    saved.account_label = Some("w***@e***.com".into());
    std::fs::create_dir_all(folder(&data)).unwrap();
    record::write(&folder(&data), &saved).unwrap();
    dir.write("data/daemon/accounts.json", "[]");
    let first = read(&data);
    assert_eq!(first[0].account, id);
    dir.write(
        "data/daemon/accounts.json",
        r#"[{"id":"acc-late","email":"late@example.com","plan":"max"}]"#,
    );
    assert!(Arc::ptr_eq(&first, &read(&data)));
}
