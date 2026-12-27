use super::*;
use crate::sessions::agent::{sample, AgentTarget};
use crate::sessions::later::reads;
use crate::sessions::testutil::TempDir;
use serde_json::json;

struct World {
    dir: TempDir,
    roots: Roots,
}

struct Job<'a> {
    short: &'a str,
    conversation: &'a str,
    day: u32,
    more: Value,
}

fn world(tag: &str) -> World {
    let dir = TempDir::new(tag);
    let lane = dir.path("lanes/b").to_string_lossy().into_owned();
    let lanes = json!([{"name": "b", "path": lane, "accountID": "a", "email": "b@example.com"}]);
    dir.write("lanes.json", &lanes.to_string());
    let roots = Roots {
        main_dir: dir.path("claude"),
        lanes_file: dir.path("lanes.json"),
    };
    World { dir, roots }
}

impl World {
    fn job(&self, base: &str, short: &str, conversation: &str, day: u32, more: Value) -> Agent {
        self.write(
            base,
            &Job {
                short,
                conversation,
                day,
                more,
            },
        )
    }

    fn write(&self, base: &str, job: &Job) -> Agent {
        let file = self.file(base, job.conversation);
        let mut record = json!({
            "state": "stopped", "sessionId": job.conversation, "name": job.short, "cwd": "/w",
            "linkScanPath": file, "updatedAt": format!("2026-12-{:02}T08:00:00.000Z", job.day)
        });
        for (key, value) in job.more.as_object().into_iter().flatten() {
            record[key] = value.clone();
        }
        let path = format!("{base}/jobs/{}/state.json", job.short);
        self.dir.write(&path, &record.to_string());
        let mut agent = sample(AgentTarget::Job(job.short.into()), None);
        agent.id = job.conversation.into();
        agent.transcript_path = Some(file);
        agent
    }

    fn file(&self, base: &str, conversation: &str) -> String {
        let path = self
            .dir
            .path(&format!("{base}/projects/-w/{conversation}.jsonl"));
        path.to_string_lossy().into_owned()
    }

    fn went_on(&self, base: &str, from: &str, to: &str) {
        let line = json!({
            "type": "continued-in", "sessionId": from, "continuedInSessionId": to
        });
        let path = format!("{base}/projects/-w/{from}.jsonl");
        self.dir.write(&path, &format!("{line}\n"));
    }

    fn over(&self, agents: &[Agent]) -> Vec<Option<Over>> {
        let look = Look {
            process: &|_| Process::Gone,
            settled: &|_| true,
        };
        jobs_over(&self.roots, &look, agents)
    }
}

fn later(id: &str, name: &str) -> Option<Over> {
    Some(Over::Continued(Later {
        id: id.into(),
        name: name.into(),
    }))
}

#[test]
fn a_job_that_went_on_as_another_is_over_for_good() {
    let w = world("later-moved");
    let old = w.job("claude", "old", "conv-a", 1, json!({}));
    assert_eq!(w.over(std::slice::from_ref(&old)), [Some(Over::Stopped)]);
    let from = json!({"movedFromSessionId": "conv-a"});
    let new = w.job("lanes/b", "new", "conv-b", 2, from);
    let both = [old, new];
    assert_eq!(
        w.over(&both),
        [later("conv-b", "new"), Some(Over::Stopped)],
        "moved to a lane"
    );
    assert!(!Over::ended(&w.over(&both)[0].clone().unwrap()));
    assert!(!Over::offered(&w.over(&both)[0].clone().unwrap()));

    let w = world("later-record");
    let old = w.job("claude", "old", "conv-a", 1, json!({}));
    w.went_on("claude", "conv-a", "conv-b");
    let same = json!({"resumeSessionId": "conv-a"});
    w.job("claude", "new", "conv-b", 2, same);
    assert_eq!(w.over(&[old]), [later("conv-b", "new")], "its own record");
}

#[test]
fn the_last_one_of_a_chain_is_named_and_may_resume() {
    let w = world("later-chain");
    let rows = [
        w.job("claude", "one", "conv-a", 1, json!({})),
        w.job(
            "lanes/b",
            "two",
            "conv-b",
            2,
            json!({"movedFromSessionId": "conv-a"}),
        ),
        w.job("claude", "three", "conv-c", 3, json!({})),
    ];
    w.went_on("lanes/b", "conv-b", "conv-c");
    assert_eq!(
        w.over(&rows),
        [
            later("conv-c", "three"),
            later("conv-c", "three"),
            Some(Over::Stopped)
        ]
    );
}

#[test]
fn of_two_that_went_on_in_each_other_the_newest_may_resume() {
    for (first, second) in [(1, 2), (2, 1)] {
        let w = world(&format!("later-loop-{first}"));
        let rows = [
            w.job("claude", "one", "conv-a", first, json!({})),
            w.job("lanes/b", "two", "conv-b", second, json!({})),
        ];
        w.went_on("claude", "conv-a", "conv-b");
        w.went_on("lanes/b", "conv-b", "conv-a");
        let wanted = match first < second {
            true => [later("conv-b", "two"), Some(Over::Stopped)],
            false => [Some(Over::Stopped), later("conv-a", "one")],
        };
        assert_eq!(w.over(&rows), wanted, "{first} and {second}");
    }
}

#[test]
fn a_conversation_that_went_on_in_a_terminal_counts_only_while_its_file_is_there() {
    let w = world("later-past");
    let old = w.job("claude", "old", "conv-a", 1, json!({}));
    w.went_on("claude", "conv-a", "conv-t");
    let row = std::slice::from_ref(&old);
    assert_eq!(w.over(row), [Some(Over::Stopped)], "nothing to go on in");
    w.dir.write(
        "claude/projects/-w/conv-t.jsonl",
        "{\"type\":\"user\",\"cwd\":\"/w\",\"message\":{\"role\":\"user\",\"content\":\"fix the notch\"}}\n",
    );
    assert_eq!(w.over(row), [later("conv-t", "fix the notch")]);
}

#[test]
fn a_list_of_jobs_reads_the_links_once_and_only_for_an_ended_one() {
    let w = world("later-once");
    let rows: Vec<Agent> = (1..=4)
        .map(|n| {
            let (short, id) = (format!("job-{n}"), format!("conv-{n}"));
            let from = json!({"movedFromSessionId": format!("conv-{}", n - 1)});
            w.job("claude", &short, &id, n, from)
        })
        .collect();
    let before = reads();
    let over = w.over(&rows);
    assert_eq!(over[..3], [(); 3].map(|()| later("conv-4", "job-4")));
    assert_eq!(over[3], Some(Over::Stopped));
    assert_eq!(reads(), before + 1);
    let works = w.job("claude", "job-9", "conv-9", 9, json!({"state": "working"}));
    assert_eq!(w.over(&[works]), [Some(Over::Unsure)]);
    assert_eq!(reads(), before + 1);
}
