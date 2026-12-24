use super::gates::{
    sweep, Changes, GatePost, GatePull, Gates, Memo, Open, Pass, Policy, Reserved, Seen, Standings,
    Under, MAX_POSTS, RECHECK_SECS,
};
use super::host::HostError;
use crate::delivery::autonomy::{Conditions, Level};
use crate::delivery::config::Config;
use crate::delivery::evidence::{Facts, Item};
use crate::delivery::model::FileChange;
use crate::delivery::shadow::{judge_pull, Judgement};
use crate::delivery::tier::{Rules, Tier};
use crate::github::Repo;
use std::collections::BTreeMap;
use std::sync::Mutex;

const MAIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const AT: u64 = 1_796_472_000;

#[derive(Default)]
struct World {
    pulls: Vec<GatePull>,
    seen: BTreeMap<u64, Seen>,
    files: BTreeMap<u64, Changes>,
    posts: Vec<GatePost>,
    standing_calls: u32,
    changes_calls: u32,
    open_down: bool,
    post_down: bool,
    facts: Option<Facts>,
    reserved: Vec<Reserved>,
}

struct Fake {
    world: Mutex<World>,
}

impl Fake {
    fn new(pulls: Vec<GatePull>) -> Fake {
        Fake {
            world: Mutex::new(World {
                pulls,
                ..World::default()
            }),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut World) -> R) -> R {
        f(&mut self.world.lock().expect("lock"))
    }
}

impl Gates for Fake {
    fn open(&self, _: &Repo, _: &Config) -> Result<Open, HostError> {
        self.with(|w| {
            if w.open_down {
                return Err(HostError::Unavailable("gh is down".into()));
            }
            Ok(Open {
                main: MAIN.to_string(),
                pulls: w.pulls.clone(),
            })
        })
    }

    fn standing(
        &self,
        _: &Repo,
        _: &Config,
        _: &str,
        pulls: &[GatePull],
    ) -> Result<Standings, HostError> {
        self.with(|w| {
            w.standing_calls += 1;
            Ok(pulls
                .iter()
                .map(|p| {
                    let seen = w
                        .seen
                        .get(&p.number)
                        .cloned()
                        .unwrap_or_else(|| Seen::Missing("gate_verdict_missing".into()));
                    (p.number, Ok(seen))
                })
                .collect())
        })
    }

    fn changes(&self, _: &Repo, number: u64, _: &str) -> Result<Changes, HostError> {
        self.with(|w| {
            w.changes_calls += 1;
            Ok(w.files.get(&number).cloned().unwrap_or_else(|| docs(1)))
        })
    }

    fn facts(
        &self,
        _: &Repo,
        _: &GatePull,
        main: &str,
        changes: &Changes,
        reserved: Reserved,
    ) -> Result<Facts, HostError> {
        Ok(self.with(|w| {
            w.reserved.push(reserved);
            w.facts.clone().map_or_else(
                || {
                    let paths: Vec<&str> = changes.files.iter().map(|f| f.path.as_str()).collect();
                    Facts {
                        trusted_author: true,
                        ..crate::delivery::evidence::wired(&paths)
                    }
                },
                |facts| Facts {
                    main: Some(main.to_string()),
                    ci_main: Some(main.to_string()),
                    ..facts
                },
            )
        }))
    }

    fn post(&self, _: &Repo, post: &GatePost) -> Result<(), HostError> {
        self.with(|w| {
            if w.post_down {
                return Err(HostError::Refused("the App cannot write checks".into()));
            }
            w.posts.push(post.clone());
            if post.merge {
                w.seen
                    .insert(post.number, Seen::Posted(post.tier.name().into()));
            } else {
                w.seen.remove(&post.number);
            }
            Ok(())
        })
    }
}

fn pull(number: u64, head: &str) -> GatePull {
    GatePull {
        number,
        head: head.to_string(),
        draft: false,
        branch: String::new(),
        author: String::new(),
        created: None,
    }
}

fn head(n: u64) -> String {
    format!("{n:040x}")
}

fn change(path: &str, lines: u64) -> FileChange {
    FileChange {
        path: path.to_string(),
        previous: None,
        added: false,
        removed: false,
        weakened: false,
        lines,
    }
}

fn docs(lines: u64) -> Changes {
    Changes {
        commits: 1,
        files: vec![change("docs/x.md", lines)],
        cut: false,
    }
}

fn code(lines: u64) -> Changes {
    Changes {
        commits: 1,
        files: vec![change("crates/app/src/x.rs", lines)],
        cut: false,
    }
}

fn config(phase: u8) -> Config {
    let mut c = Config::defaults();
    c.phase = phase;
    c.reviewer_app = Some("notchling-delivery[bot]".into());
    c
}

fn repo() -> Repo {
    Repo::parse("o/n").expect("repo")
}

fn run(fake: &Fake, memo: &mut Memo, phase: u8) -> Pass {
    sweep(
        fake,
        &repo(),
        &config(phase),
        None,
        &Policy::default(),
        memo,
        AT,
    )
}

fn met() -> Conditions {
    Conditions {
        gate_pinned: true,
        merge_switch_on: true,
        shadow_compared: true,
    }
}

fn full_facts() -> Facts {
    Facts {
        ci_green: true,
        author_model: Some("opus".into()),
        reviewer_model: Some("gemini".into()),
        reviewer_approved: true,
        repro_checked: true,
        smoke_on_m1: true,
        queued: true,
        auto_revert: true,
        verified_issue: true,
        trusted_author: true,
        caps_ok: true,
        budget_held: false,
        ..Facts::default()
    }
}

fn judge_with(fake: &Fake, policy: Policy, phase: u8, at: u64, memo: &mut Memo) -> Pass {
    sweep(fake, &repo(), &config(phase), None, &policy, memo, at)
}

fn at_tiered(conditions: Conditions) -> Policy {
    Policy {
        level: Level::Tiered,
        conditions,
    }
}

fn first_post(fake: &Fake) -> GatePost {
    fake.with(|w| w.posts[0].clone())
}

#[test]
fn each_pull_is_judged_with_the_mergeable_pulls_before_it_in_the_batch_reserved() {
    let fake = Fake::new(vec![
        pull(1, &head(1)),
        pull(2, &head(2)),
        pull(3, &head(3)),
    ]);
    fake.with(|w| {
        w.files.insert(1, docs(2));
        w.files.insert(2, docs(5));
        w.files.insert(3, docs(7));
        w.facts = Some(full_facts());
    });
    let full = Policy {
        level: Level::Full,
        conditions: met(),
    };
    judge_with(&fake, full, 3, AT, &mut Memo::default());
    let seen = fake.with(|w| w.reserved.clone());
    assert_eq!(
        seen,
        vec![
            Reserved::default(),
            Reserved {
                merges: 1,
                lines: 2
            },
            Reserved {
                merges: 2,
                lines: 7
            },
        ]
    );
}

#[test]
fn a_t0_path_change_with_the_merge_switch_off_is_waiting_never_success() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    fake.with(|w| {
        w.files.insert(1, docs(2));
        w.facts = Some(full_facts());
    });
    let mut off = met();
    off.merge_switch_on = false;
    let pass = judge_with(&fake, at_tiered(off), 3, AT, &mut Memo::default());
    let post = first_post(&fake);
    assert_eq!(post.tier, Tier::T0);
    assert!(!post.merge);
    assert!(post.summary.contains("The merge switch is off."));
    assert!(!pass.rows[0].merges);
}

#[test]
fn every_missing_condition_keeps_a_t0_change_from_success_and_is_named() {
    for (index, text) in [
        "not pinned to your GitHub App",
        "The merge switch is off.",
        "shadow week has not been compared",
    ]
    .into_iter()
    .enumerate()
    {
        let fake = Fake::new(vec![pull(1, &head(1))]);
        fake.with(|w| {
            w.files.insert(1, docs(2));
            w.facts = Some(full_facts());
        });
        let mut conditions = met();
        match index {
            0 => conditions.gate_pinned = false,
            1 => conditions.merge_switch_on = false,
            _ => conditions.shadow_compared = false,
        }
        judge_with(&fake, at_tiered(conditions), 3, AT, &mut Memo::default());
        let post = first_post(&fake);
        assert!(!post.merge, "{text}");
        assert!(post.summary.contains(text), "{text}: {}", post.summary);
    }
}

#[test]
fn missing_evidence_waits_and_names_each_item_without_failing() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    fake.with(|w| w.files.insert(1, docs(2)));
    judge_with(&fake, at_tiered(met()), 3, AT, &mut Memo::default());
    let post = first_post(&fake);
    assert!(!post.merge);
    assert!(post.summary.contains("Missing:"));
    assert!(post.summary.contains("never approves or merges"));
}

#[test]
fn the_ask_level_and_a_phase_below_three_wait_even_with_full_evidence() {
    for (level, phase, text) in [
        (Level::Ask, 3, "Autonomy for this project is Ask."),
        (Level::Tiered, 1, "below phase 3"),
    ] {
        let fake = Fake::new(vec![pull(1, &head(1))]);
        fake.with(|w| {
            w.files.insert(1, docs(2));
            w.facts = Some(full_facts());
        });
        let policy = Policy {
            level,
            conditions: met(),
        };
        judge_with(&fake, policy, phase, AT, &mut Memo::default());
        let post = first_post(&fake);
        assert!(!post.merge);
        assert!(post.summary.contains(text), "{}", post.summary);
    }
}

#[test]
fn a_t2_change_waits_for_a_person_at_every_level() {
    for level in [Level::Tiered, Level::Full] {
        let fake = Fake::new(vec![pull(1, &head(1))]);
        fake.with(|w| {
            w.files.insert(
                1,
                Changes {
                    commits: 1,
                    files: vec![change(".github/workflows/x.yml", 3)],
                    cut: false,
                },
            );
            w.facts = Some(full_facts());
        });
        let policy = Policy {
            level,
            conditions: met(),
        };
        judge_with(&fake, policy, 3, AT, &mut Memo::default());
        let post = first_post(&fake);
        assert_eq!(post.tier, Tier::T2);
        assert!(!post.merge);
        let why = if level == Level::Full {
            "This change waits for a person at every level."
        } else {
            "T2 changes always wait for a person."
        };
        assert!(post.summary.contains(why), "{}", post.summary);
    }
}

#[test]
fn success_needs_the_verdict_the_level_all_conditions_and_the_full_evidence() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    fake.with(|w| {
        w.files.insert(1, docs(2));
        w.facts = Some(full_facts());
    });
    let pass = judge_with(&fake, at_tiered(met()), 3, AT, &mut Memo::default());
    let post = first_post(&fake);
    assert!(post.merge);
    assert!(post.summary.starts_with("T0"));
    assert!(pass.rows[0].merges);
}

#[test]
fn a_waiting_gate_is_not_posted_again_until_something_changes() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    let mut memo = Memo::default();
    judge_with(&fake, at_tiered(met()), 3, AT, &mut memo);
    let again = judge_with(&fake, at_tiered(met()), 3, AT + 5, &mut memo);
    assert_eq!(again.rows[0].reason, "already_posted");
    let later = judge_with(&fake, at_tiered(met()), 3, AT + RECHECK_SECS + 1, &mut memo);
    assert_eq!(later.rows[0].reason, "waiting_for_evidence");
    assert_eq!(fake.with(|w| w.posts.len()), 1);
    let mut off = met();
    off.merge_switch_on = false;
    let changed = judge_with(
        &fake,
        at_tiered(off),
        3,
        AT + 2 * RECHECK_SECS + 2,
        &mut memo,
    );
    assert_eq!(changed.rows[0].reason, "posted_now");
    assert_eq!(fake.with(|w| w.posts.len()), 2);
}

#[test]
fn nothing_is_posted_at_phase_zero() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    let pass = run(&fake, &mut Memo::default(), 0);
    assert!(pass.error.as_deref().is_some_and(|e| e.contains("phase 0")));
    assert!(fake.with(|w| w.posts.is_empty()));
    assert_eq!(fake.with(|w| w.standing_calls), 0);
}

#[test]
fn a_pull_with_no_verdict_gets_one_titled_with_the_tier_the_classifier_gives() {
    let fake = Fake::new(vec![pull(1, &head(1)), pull(2, &head(2))]);
    fake.with(|w| {
        w.files.insert(1, docs(10));
        w.files.insert(2, code(10));
    });
    let pass = run(&fake, &mut Memo::default(), 1);
    assert_eq!(pass.error, None);
    assert_eq!(pass.posted_now, 2);
    let posts = fake.with(|w| w.posts.clone());
    assert_eq!(posts[0].tier, Tier::T0);
    assert_eq!(posts[1].tier, Tier::T1);
    assert_eq!(posts[0].main, MAIN);
    assert_eq!(posts[0].branch, "main");
    assert!(posts[0].summary.starts_with("T0"));
    assert_eq!(pass.rows[0].tier.as_deref(), Some("T0"));
    assert!(pass
        .rows
        .iter()
        .all(|r| r.posted && r.reason == "posted_now"));
}

#[test]
fn a_floor_file_is_t2() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    fake.with(|w| {
        w.files.insert(
            1,
            Changes {
                commits: 1,
                files: vec![change(".github/workflows/x.yml", 3)],
                cut: false,
            },
        )
    });
    run(&fake, &mut Memo::default(), 1);
    assert_eq!(fake.with(|w| w.posts[0].tier), Tier::T2);
}

#[test]
fn a_cut_file_list_is_judged_at_the_highest_tier() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    fake.with(|w| {
        w.files.insert(
            1,
            Changes {
                commits: 1,
                files: vec![change("docs/x.md", 1)],
                cut: true,
            },
        )
    });
    run(&fake, &mut Memo::default(), 1);
    let post = fake.with(|w| w.posts[0].clone());
    assert_eq!(post.tier, Tier::T2);
    assert!(post.summary.contains("cut"));
}

#[test]
fn a_head_already_posted_is_skipped_without_asking_the_host_again() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    let mut memo = Memo::default();
    run(&fake, &mut memo, 1);
    let again = run(&fake, &mut memo, 1);
    assert_eq!(again.posted_now, 0);
    assert_eq!(again.rows[0].reason, "already_posted");
    assert!(again.rows[0].posted);
    assert_eq!(fake.with(|w| w.standing_calls), 1);
    assert_eq!(fake.with(|w| w.changes_calls), 1);
    assert_eq!(fake.with(|w| w.posts.len()), 1);
}

#[test]
fn a_verdict_the_host_already_has_is_remembered_and_not_posted_again() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    fake.with(|w| {
        w.files.insert(1, docs(2));
        w.facts = Some(full_facts());
        w.seen.insert(1, Seen::Posted("T0".into()));
    });
    let mut memo = Memo::default();
    let pass = judge_with(&fake, at_tiered(met()), 3, AT, &mut memo);
    assert_eq!(pass.rows[0].reason, "posted");
    assert_eq!(pass.rows[0].tier.as_deref(), Some("T0"));
    judge_with(&fake, at_tiered(met()), 3, AT + 5, &mut memo);
    assert_eq!(fake.with(|w| w.standing_calls), 1);
    assert!(fake.with(|w| w.posts.is_empty()));
}

#[test]
fn a_new_head_or_a_new_main_is_looked_at_again() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    let mut memo = Memo::default();
    run(&fake, &mut memo, 1);
    fake.with(|w| w.pulls[0].head = head(9));
    fake.with(|w| w.seen.clear());
    let pass = run(&fake, &mut memo, 1);
    assert_eq!(pass.posted_now, 1);
    assert_eq!(fake.with(|w| w.posts.len()), 2);
}

#[test]
fn a_closed_pull_leaves_the_memory() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    let mut memo = Memo::default();
    run(&fake, &mut memo, 1);
    fake.with(|w| w.pulls.clear());
    run(&fake, &mut memo, 1);
    fake.with(|w| w.pulls.push(pull(1, &head(1))));
    fake.with(|w| w.seen.clear());
    run(&fake, &mut memo, 1);
    assert_eq!(fake.with(|w| w.posts.len()), 2);
}

#[test]
fn drafts_a_missing_gate_app_and_a_failed_verdict_are_not_posted() {
    let mut draft = pull(1, &head(1));
    draft.draft = true;
    let fake = Fake::new(vec![draft, pull(2, &head(2)), pull(3, &head(3))]);
    fake.with(|w| {
        w.seen.insert(2, Seen::Missing("gate_app_not_set".into()));
        w.seen
            .insert(3, Seen::Missing("gate_verdict_not_passed".into()));
    });
    let pass = run(&fake, &mut Memo::default(), 1);
    assert!(fake.with(|w| w.posts.is_empty()));
    let reasons: Vec<&str> = pass.rows.iter().map(|r| r.reason.as_str()).collect();
    assert_eq!(
        reasons,
        vec!["draft", "gate_app_not_set", "gate_verdict_not_passed"]
    );
    assert!(pass.rows.iter().all(|r| !r.posted));
}

#[test]
fn a_stale_verdict_is_posted_again() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    fake.with(|w| w.seen.insert(1, Seen::Missing("gate_rules_changed".into())));
    let pass = run(&fake, &mut Memo::default(), 1);
    assert_eq!(pass.posted_now, 1);
}

#[test]
fn only_a_few_are_posted_in_one_pass_and_the_rest_wait() {
    let many: Vec<GatePull> = (1..=(MAX_POSTS as u64 + 3))
        .map(|n| pull(n, &head(n)))
        .collect();
    let fake = Fake::new(many);
    let mut memo = Memo::default();
    let first = run(&fake, &mut memo, 1);
    assert_eq!(first.posted_now, MAX_POSTS);
    assert_eq!(
        first.rows.iter().filter(|r| r.reason == "queued").count(),
        3
    );
    let second = run(&fake, &mut memo, 1);
    assert_eq!(second.posted_now, 3);
    assert_eq!(fake.with(|w| w.posts.len()), MAX_POSTS + 3);
}

#[test]
fn a_host_that_is_down_posts_nothing_and_says_why() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    fake.with(|w| w.open_down = true);
    let pass = run(&fake, &mut Memo::default(), 1);
    assert_eq!(pass.error.as_deref(), Some("gh is down"));
    assert!(pass.rows.is_empty());
}

#[test]
fn a_refused_post_stops_the_pass_and_marks_the_rest_waiting() {
    let fake = Fake::new(vec![pull(1, &head(1)), pull(2, &head(2))]);
    fake.with(|w| w.post_down = true);
    let pass = run(&fake, &mut Memo::default(), 1);
    assert!(pass.error.is_some());
    assert_eq!(pass.rows[0].reason, "unavailable");
    assert_eq!(pass.rows[1].reason, "waiting");
    assert!(pass.rows.iter().all(|r| !r.posted));
    fake.with(|w| w.post_down = false);
    let mut memo = Memo::default();
    let ok = run(&fake, &mut memo, 1);
    assert_eq!(ok.posted_now, 2);
}

#[test]
fn a_success_is_checked_again_and_goes_back_to_pending_when_the_switch_is_revoked() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    fake.with(|w| {
        w.files.insert(1, docs(2));
        w.facts = Some(full_facts());
    });
    let mut memo = Memo::default();
    let first = judge_with(&fake, at_tiered(met()), 3, AT, &mut memo);
    assert!(first.rows[0].merges);
    assert!(fake.with(|w| matches!(w.seen.get(&1), Some(Seen::Posted(_)))));
    let soon = judge_with(&fake, at_tiered(met()), 3, AT + 5, &mut memo);
    assert_eq!(soon.rows[0].reason, "already_posted");
    let mut off = met();
    off.merge_switch_on = false;
    let later = judge_with(&fake, at_tiered(off), 3, AT + RECHECK_SECS + 1, &mut memo);
    assert!(!later.rows[0].merges);
    assert_eq!(later.rows[0].reason, "posted_now");
    let last = fake.with(|w| w.posts.last().cloned()).expect("post");
    assert!(!last.merge);
    assert!(last.summary.contains("The merge switch is off."));
    assert!(fake.with(|w| !w.seen.contains_key(&1)));
}

#[test]
fn a_success_the_host_already_has_is_posted_again_as_waiting_when_something_is_missing() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    fake.with(|w| {
        w.files.insert(1, docs(2));
        w.facts = Some(full_facts());
        w.seen.insert(1, Seen::Posted("T0".into()));
    });
    let mut off = met();
    off.merge_switch_on = false;
    let pass = judge_with(&fake, at_tiered(off), 3, AT, &mut Memo::default());
    assert_eq!(pass.rows[0].reason, "posted_now");
    assert!(!pass.rows[0].merges);
    assert!(fake.with(|w| !w.seen.contains_key(&1)));
}

#[test]
fn a_pull_from_an_outside_author_takes_the_strict_path_at_t2() {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    fake.with(|w| {
        w.files.insert(1, docs(2));
        w.facts = Some(Facts {
            trusted_author: false,
            ..full_facts()
        });
    });
    let full = Policy {
        level: Level::Full,
        conditions: met(),
    };
    judge_with(&fake, full, 3, AT, &mut Memo::default());
    let post = first_post(&fake);
    assert_eq!(post.tier, Tier::T2);
    assert!(!post.merge);
}

#[test]
fn a_pull_with_no_verified_issue_or_caps_reached_is_waiting() {
    for (which, text) in [(0, "verified issue"), (1, "merge caps")] {
        let fake = Fake::new(vec![pull(1, &head(1))]);
        let mut facts = full_facts();
        match which {
            0 => facts.verified_issue = false,
            _ => facts.caps_ok = false,
        }
        fake.with(|w| {
            w.files.insert(1, docs(2));
            w.facts = Some(facts);
        });
        judge_with(&fake, at_tiered(met()), 3, AT, &mut Memo::default());
        let post = first_post(&fake);
        assert!(!post.merge, "{text}");
        assert!(post.summary.contains(text), "{text}: {}", post.summary);
    }
}

fn one_file(file: FileChange) -> Changes {
    Changes {
        commits: 1,
        files: vec![file],
        cut: false,
    }
}

fn gate_and_shadow(changes: &Changes, facts: &Facts, level: Level) -> (GatePost, Judgement) {
    let fake = Fake::new(vec![pull(1, &head(1))]);
    fake.with(|w| {
        w.files.insert(1, changes.clone());
        w.facts = Some(facts.clone());
    });
    let policy = Policy {
        level,
        conditions: met(),
    };
    let phase = if level == Level::Full { 4 } else { 3 };
    judge_with(&fake, policy, phase, AT, &mut Memo::default());
    let rules = Rules::from_text(None);
    let repository = repo();
    let config = config(phase);
    let under = Under {
        gates: &fake,
        repo: &repository,
        config: &config,
        rules: &rules,
        main: MAIN,
    };
    let judgement = judge_pull(&under, &pull(1, &head(1))).expect("judged");
    (first_post(&fake), judgement)
}

#[test]
fn a_t2_change_with_full_evidence_waits_at_tiered_and_lands_at_full() {
    let changes = one_file(change("crates/engine/src/vault/a.rs", 3));
    let (tiered, shadow) = gate_and_shadow(&changes, &full_facts(), Level::Tiered);
    assert_eq!(tiered.tier, Tier::T2);
    assert!(!tiered.merge);
    assert!(!shadow.tiered.would_merge && shadow.tiered.waits);
    assert!(shadow.full.would_merge && !shadow.full.waits);
    let (full, _) = gate_and_shadow(&changes, &full_facts(), Level::Full);
    assert!(full.merge, "{}", full.summary);
}

#[test]
fn what_always_waits_does_so_at_full_too() {
    let removed = FileChange {
        removed: true,
        ..change("crates/engine/src/a_tests.rs", 3)
    };
    let cut = Changes {
        cut: true,
        ..docs(2)
    };
    let outside = Facts {
        trusted_author: false,
        ..full_facts()
    };
    for (changes, facts) in [
        (
            one_file(change("crates/work/src/delivery/gate.rs", 3)),
            full_facts(),
        ),
        (one_file(removed), full_facts()),
        (cut, full_facts()),
        (docs(2), outside),
    ] {
        for level in [Level::Tiered, Level::Full] {
            let (post, shadow) = gate_and_shadow(&changes, &facts, level);
            assert!(!post.merge, "{level:?} {}", post.summary);
            assert!(shadow.tiered.waits && shadow.full.waits, "{changes:?}");
            assert!(!shadow.tiered.would_merge && !shadow.full.would_merge);
        }
    }
}

#[test]
fn a_change_with_all_but_the_smoke_run_is_pending_in_the_shadow_and_missing_at_the_gate() {
    let facts = Facts {
        app_change: true,
        smoke_on_m1: false,
        ..full_facts()
    };
    let (post, shadow) = gate_and_shadow(&code(3), &facts, Level::Tiered);
    assert_eq!(post.tier, Tier::T1);
    assert!(!post.merge);
    assert!(
        post.summary.contains(Item::SmokeOnM1.title()),
        "{}",
        post.summary
    );
    assert!(shadow.tiered.would_merge && shadow.full.would_merge);
    assert_eq!(shadow.pending, vec![Item::SmokeOnM1]);
}

#[test]
fn a_bug_fix_has_the_verifiers_pass_only_with_a_test_in_the_change() {
    let facts = Facts {
        fixes_a_bug: true,
        ..full_facts()
    };
    let beside = |test: FileChange| Changes {
        files: code(3).files.into_iter().chain([test]).collect(),
        ..code(3)
    };
    let renamed = FileChange {
        previous: Some("crates/app/src/old_tests.rs".into()),
        ..change("crates/app/src/a_tests.rs", 0)
    };
    for changes in [code(3), beside(renamed)] {
        let (post, shadow) = gate_and_shadow(&changes, &facts, Level::Tiered);
        assert!(!post.merge);
        let named = post.summary.contains(Item::VerifierRepro.title());
        assert!(named, "{}", post.summary);
        assert!(!shadow.tiered.would_merge && !shadow.full.would_merge);
    }
    let tested = beside(change("crates/app/src/a_tests.rs", 4));
    let (post, _) = gate_and_shadow(&tested, &facts, Level::Tiered);
    assert!(post.merge, "{}", post.summary);
}
