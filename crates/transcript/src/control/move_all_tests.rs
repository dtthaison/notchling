use super::super::plan::{Command, Expect, Step};
use super::*;
use crate::sessions::agent::sample;
use crate::sessions::testutil::TempDir;

fn lane(name: &str, path: &str, account: &str) -> Lane {
    Lane {
        name: name.into(),
        path: path.into(),
        account_id: account.into(),
        email: format!("{name}@x.com"),
        folder: None,
        temporary: false,
    }
}

fn agent(id: &str, dir: Option<&str>, target: AgentTarget, label: &str) -> Agent {
    let mut a = sample(target, Some("/t/x.jsonl"));
    a.id = id.into();
    a.name = id.into();
    a.cwd = "/p".into();
    a.label = label.into();
    a.config_dir = dir.map(String::from);
    a
}

fn job(id: &str, dir: Option<&str>, job_id: &str) -> Agent {
    agent(id, dir, AgentTarget::Job(job_id.into()), "Working")
}

fn job_ids(plan: &MoveAllPlan) -> Vec<&str> {
    plan.jobs.iter().map(|j| j.job_id.as_str()).collect()
}

#[test]
fn account_in_a_lane() {
    let lanes = [
        lane("a", "/lanes/a", "acct-a"),
        lane("b", "/lanes/b", "acct-b"),
    ];
    let agents = [
        job("main-job", None, "m1"),
        job("a-job", Some("/lanes/a"), "a1"),
        agent(
            "a-stopped",
            Some("/lanes/a"),
            AgentTarget::Job("a2".into()),
            "Stopped",
        ),
        agent(
            "a-term",
            Some("/lanes/a"),
            AgentTarget::Process(42),
            "Working",
        ),
        job("b-job", Some("/lanes/b"), "b1"),
        agent(
            "b-term",
            Some("/lanes/b"),
            AgentTarget::Process(43),
            "Working",
        ),
    ];
    let plan = MoveAllPlan::make(&agents, &lanes, Some("main"), Some("acct-a"));
    assert_eq!(job_ids(&plan), ["a1", "b1"]);
    assert_eq!(plan.close_lane.as_deref(), Some("a"));
    assert_eq!(plan.switch_main.as_deref(), Some("acct-a"));
    assert_eq!(plan.signed_out, ["a-term"]);
}

#[test]
fn main_account_only_gathers_lane_sessions() {
    let lanes = [
        lane("a", "/lanes/a", "acct-a"),
        lane("b", "/lanes/b", "acct-b"),
    ];
    let agents = [job("b-job", Some("/lanes/b"), "b1")];
    let plan = MoveAllPlan::make(&agents, &lanes, Some("main"), Some("main"));
    assert_eq!(job_ids(&plan), ["b1"]);
    assert_eq!(plan.close_lane, None);
    assert_eq!(plan.switch_main, None);
}

#[test]
fn nothing_to_do() {
    let lanes = [lane("a", "/lanes/a", "acct-a")];
    let agents = [job("main-job", None, "m1")];
    assert!(MoveAllPlan::make(&agents, &lanes, Some("main"), None).is_empty());
    let free = MoveAllPlan::make(&agents, &lanes, Some("main"), Some("acct-free"));
    assert_eq!(free.switch_main.as_deref(), Some("acct-free"));
    assert_eq!(free.close_lane, None);
    assert!(free.jobs.is_empty());
}

#[test]
fn an_idle_session_moves_only_while_its_process_runs() {
    let lanes = [lane("b", "/lanes/b", "acct-b")];
    let idle = |label: &str, at_prompt: bool| {
        let mut a = agent("i", Some("/lanes/b"), AgentTarget::Job("i1".into()), label);
        a.at_prompt = at_prompt;
        let plan = MoveAllPlan::make(&[a], &lanes, Some("main"), Some("acct-b"));
        plan.jobs.len()
    };
    assert_eq!(idle("Idle", true), 1);
    assert_eq!(idle("Idle", false), 0);
    assert_eq!(idle("Done", false), 0);
    assert_eq!(idle("Needs input", false), 1);
}

#[test]
fn a_job_without_a_transcript_stays() {
    let lanes = [lane("b", "/lanes/b", "acct-b")];
    let mut no_transcript = job("b-job", Some("/lanes/b"), "b1");
    no_transcript.transcript_path = None;
    let plan = MoveAllPlan::make(&[no_transcript], &lanes, Some("main"), None);
    assert!(plan.jobs.is_empty());
}

#[test]
fn each_job_stops_in_its_lane_and_resumes_on_the_main_login_with_its_flags() {
    let tmp = TempDir::new("moveall");
    let lane_dir = tmp.path("lane-b");
    let lane_path = lane_dir.to_string_lossy().into_owned();
    tmp.write(
        "data/lanes.json",
        &format!(
            r#"[{{"name":"b","path":{},"accountID":"acct-b","email":"b@x.com"}}]"#,
            serde_json::to_string(&lane_path).expect("json")
        ),
    );
    tmp.write(
        "lane-b/jobs/b1/state.json",
        r#"{"state":"working","respawnFlags":["--model","opus","--bg","--resume","old"]}"#,
    );
    let roots = Roots::new(&tmp.path("home"), &tmp.path("data"));
    let plan = MoveAllPlan {
        jobs: vec![MoveJob {
            agent_id: "b-job".into(),
            job_id: "b1".into(),
            name: "fix".into(),
            cwd: "/work".into(),
            transcript: "/h/.claude/projects/p/1f2e-uuid.jsonl".into(),
            lane: lane_path.clone(),
            closing: false,
        }],
        ..MoveAllPlan::default()
    };
    let moves = plan_move_all_jobs(&plan, &roots);
    assert_eq!(moves.len(), 1);
    let Step::Run(stop) = &moves[0].stop.steps[0] else {
        panic!("a run step");
    };
    assert_eq!(stop.command.argv, ["claude", "stop", "b1"]);
    assert_eq!(
        stop.command.env.get("CLAUDE_CONFIG_DIR"),
        Some(&Some(lane_path.clone()))
    );
    let Step::Run(resume) = &moves[0].resume.steps[0] else {
        panic!("a run step");
    };
    assert_eq!(
        resume.command,
        Command::new(&["claude", "--model", "opus", "--bg", "--resume", "1f2e-uuid"])
            .in_dir("/work")
            .for_config_dir(None)
    );
    assert_eq!(resume.expect, Expect::JobId);
    let Step::Run(back) = &moves[0].back.steps[0] else {
        panic!("a run step");
    };
    assert_eq!(
        back.command,
        Command::new(&["claude", "--bg", "--resume", "1f2e-uuid"])
            .in_dir("/work")
            .for_config_dir(Some(&lane_path)),
        "its lane still has the job, so it goes on there without flags"
    );
}

#[test]
fn a_going_job_the_plan_cannot_move_is_left_behind_only_in_the_closing_lane() {
    let tmp = TempDir::new("moveall-left");
    let (a, b) = (tmp.path("lane-a"), tmp.path("lane-b"));
    let lanes = [
        lane("a", &a.to_string_lossy(), "acct-a"),
        lane("b", &b.to_string_lossy(), "acct-b"),
    ];
    for (job, state) in [
        ("lane-a/jobs/a1", r#"{"state":"working"}"#),
        ("lane-a/jobs/a2", r#"{"state":"working","name":"two"}"#),
        ("lane-a/jobs/a3", r#"{"state":"stopped"}"#),
        ("lane-b/jobs/b1", r#"{"state":"working"}"#),
    ] {
        tmp.write(&format!("{job}/state.json"), state);
    }
    let mut no_transcript = job("b-job", Some(&lanes[1].path), "b1");
    no_transcript.transcript_path = None;
    let agents = [job("a-job", Some(&lanes[0].path), "a1"), no_transcript];
    for (dir, pid, job) in [("lane-a", 71, "a2"), ("lane-b", 72, "b1")] {
        tmp.write(
            &format!("{dir}/sessions/{pid}.json"),
            &format!(r#"{{"pid":{pid},"sessionId":"s","jobId":"{job}"}}"#),
        );
    }
    let runs = Process::Ours {
        started_ms: None,
        ticks: None,
    };
    let left = |target: &str, process: Process| {
        MoveAllPlan::make(&agents, &lanes, Some("main"), Some(target))
            .left_behind(&agents, &lanes, &tmp.path("home/.claude"), &|_| process)
            .expect("read")
    };
    assert_eq!(left("acct-a", runs), ["two"]);
    assert_eq!(left("acct-b", runs), ["b-job"]);
    assert!(left("main", runs).is_empty());
    for target in ["acct-a", "acct-b"] {
        assert!(left(target, Process::Gone).is_empty(), "{target}");
    }
}
